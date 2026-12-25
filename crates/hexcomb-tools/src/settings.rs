//! Old settings for a new TypeScript.
//!
//! The tool is TypeScript 7. Many projects still use an older version, which had other defaults and some settings that are gone now.
//! Without help, the tool would find errors in code that is fine for the project's own compiler. So it is given such settings files as
//! if they were open in an editor, with the old meaning written out. The files on the disk stay as they are.
use crate::watch::folders;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    sync::atomic::AtomicBool,
};

/// The settings files of a project that mean something else today, and what the tool should read instead.
pub fn old_settings(root: &Path, main: &Path, stop: &AtomicBool) -> Vec<(String, String)> {
    let version = [root, main].into_iter().flat_map(folders).filter_map(|d| version(&d)).min();
    let Some(version) = version.filter(|v| *v < 7) else { return vec![] };
    let names = hexcomb_search::files(root, stop);
    let mut todo: Vec<(PathBuf, bool)> = names.iter().filter(|n| is_settings(n)).take(300).map(|n| (root.join(n), true)).collect();
    let (mut seen, mut out) = (HashSet::new(), vec![]);
    while let Some((file, first)) = todo.pop() {
        if !seen.insert(file.clone()) {
            continue;
        }
        let Some(mut v) = fs::read_to_string(&file).ok().and_then(|t| read(&t)) else { continue };
        let dir = file.parent().unwrap_or(root);
        let above = above(&v, dir);
        // Settings further down win, so defaults belong into the file that everything else builds on.
        let lowest = v["extends"].is_null() && first;
        todo.extend(above.into_iter().enumerate().map(|(i, f)| (f, first && i == 0)));
        if translate(&mut v, lowest && version < 6, base_of(&file)) {
            let name = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            out.push((name, v.to_string()))
        }
    }
    out.sort();
    out
}

/// Whether a file has settings for TypeScript, or decides which version a project uses.
pub fn is_settings(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".json") && (name.starts_with("tsconfig") || name.starts_with("jsconfig"))
}

/// The version of TypeScript that a folder uses: the installed one, or the one that it asks for.
fn version(dir: &Path) -> Option<u32> {
    let read = |p: &str| serde_json::from_slice::<Value>(&fs::read(dir.join(p)).ok()?).ok();
    let number = |s: &str| s.trim_start_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
    if let Some(v) = read("node_modules/typescript/package.json") {
        return number(v["version"].as_str()?);
    }
    let v = read("package.json")?;
    ["devDependencies", "dependencies"].iter().find_map(|k| number(v[k]["typescript"].as_str()?))
}

/// The file that `extends` names.
fn extended(dir: &Path, name: &str) -> Option<PathBuf> {
    let file = |p: PathBuf| {
        let with = PathBuf::from(format!("{}.json", p.to_string_lossy()));
        [p.clone(), with, p.join("tsconfig.json")].into_iter().find(|p| p.is_file())
    };
    if name.starts_with('.') || Path::new(name).is_absolute() {
        return file(tidy(&dir.join(name)));
    }
    dir.ancestors().find_map(|d| file(d.join("node_modules").join(name)))
}

/// A path without `.` and `..`, as the tool writes it.
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in p.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(out.pop()),
            part => out.push(part),
        }
    }
    out
}
fn slashes(p: &Path) -> String {
    let p = p.to_string_lossy();
    if cfg!(windows) { p.trim_start_matches(r"\\?\").replace('\\', "/") } else { p.into_owned() }
}

/// The base folder that counts for a settings file, and the paths that start there. Each can come from any file it builds on.
fn base_of(file: &Path) -> Option<(PathBuf, Map<String, Value>)> {
    fn look(file: &Path, deep: usize) -> (Option<PathBuf>, Option<Map<String, Value>>) {
        let Some(v) = fs::read_to_string(file).ok().and_then(|t| read(&t)).filter(|_| deep < 20) else { return (None, None) };
        let dir = file.parent().unwrap_or(file);
        let o = &v["compilerOptions"];
        let mut base = o["baseUrl"].as_str().map(|b| tidy(&dir.join(b)));
        let mut paths = o["paths"].as_object().cloned();
        // The last one that is named wins.
        for above in above(&v, dir).iter().rev() {
            if base.is_some() && paths.is_some() {
                break;
            }
            let (b, p) = look(above, deep + 1);
            (base, paths) = (base.or(b), paths.or(p))
        }
        (base, paths)
    }
    let (base, paths) = look(file, 0);
    Some((base?, paths.unwrap_or_default()))
}
/// The files that a settings file builds on.
fn above(v: &Value, dir: &Path) -> Vec<PathBuf> {
    let names: Vec<&str> = match &v["extends"] {
        Value::String(s) => vec![s],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    names.into_iter().filter_map(|e| extended(dir, e)).collect()
}

/// Writes the old meaning out. Returns false if there was nothing to do.
fn translate(v: &mut Value, defaults: bool, base: Option<(PathBuf, Map<String, Value>)>) -> bool {
    let Some(all) = v.as_object_mut() else { return false };
    let o = all.entry("compilerOptions").or_insert_with(|| Value::Object(Map::new()));
    let Some(o) = o.as_object_mut() else { return false };
    let before = o.clone();
    if defaults {
        for (k, old) in [("strict", json!(false)), ("types", json!(["*"])), ("noUncheckedSideEffectImports", json!(false))] {
            o.entry(k).or_insert(old);
        }
    }
    // Names of modules could start at a base folder, set here or in a file further down. Today, each kind of name says where it is.
    o.remove("baseUrl");
    if let Some((base, paths)) = base {
        let whole = |t: &str| {
            if t.starts_with("${") { t.to_string() } else { slashes(&tidy(&base.join(t))) }
        };
        let mut all = paths;
        for t in all.values_mut().filter_map(Value::as_array_mut).flatten() {
            if let Some(s) = t.as_str() {
                *t = Value::String(whole(s))
            }
        }
        all.entry("*").or_insert_with(|| json!([whole("*")]));
        o.insert("paths".into(), Value::Object(all));
    }
    *o != before
}

/// Reads JSON as TypeScript does: with remarks, and with commas after the last item.
fn read(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('"', _) => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            ('/', Some('/')) => while chars.next_if(|c| *c != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c
                }
            }
            (']' | '}', _) => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1)
                }
                out.push(c)
            }
            _ => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_with_remarks_and_loose_commas() {
        let v = read("\u{feff}{ // one\n \"a\": [1, 2, /* , */ ], \"b\": \"// no /* remark */ \\\" ,}\",\n}").unwrap();
        assert_eq!(v, json!({ "a": [1, 2], "b": "// no /* remark */ \" ,}" }));
    }

    #[test]
    fn a_base_folder_is_written_in_the_new_way() {
        let d = std::env::temp_dir().join(format!("hexcomb-base-{}", std::process::id()));
        let put = |p: &str, t: &str| {
            fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
            fs::write(d.join(p), t).unwrap()
        };
        put("package.json", r#"{ "devDependencies": { "typescript": "~6.0" } }"#);
        put("config/base.json", r#"{ "compilerOptions": { "baseUrl": ".." } }"#);
        put(
            "app/tsconfig.json",
            r#"{ "extends": "../config/base.json", "compilerOptions": { "paths": { "@/*": ["app/src/*", "./x/*"] } } }"#,
        );
        put("lib/tsconfig.json", r#"{ "compilerOptions": { "strict": true } }"#);
        let all = old_settings(&d, &d, &AtomicBool::new(false));
        let paths = |n: &str| serde_json::from_str::<Value>(&all.iter().find(|o| o.0 == n).unwrap().1).unwrap()["compilerOptions"].clone();
        let at = |p: &str| slashes(&d.join(p));
        // The base folder stands in one file and the paths in another one.
        let own = json!({ "@/*": [at("app/src/*"), at("x/*")], "*": [at("*")] });
        assert_eq!(paths("app/tsconfig.json"), json!({ "paths": own }));
        assert_eq!(paths("config/base.json"), json!({ "paths": { "*": [at("*")] } }), "and its name has no dots in it");
        assert_eq!(all.len(), 2, "{all:?}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_older_projects_get_old_defaults() {
        let d = std::env::temp_dir().join(format!("hexcomb-settings-{}", std::process::id()));
        let put = |p: &str, t: &str| {
            fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
            fs::write(d.join(p), t).unwrap()
        };
        put("tsconfig.json", r#"{ "extends": ["./conf/base", "shared/tsconfig.json"], }"#);
        put("conf/base.json", r#"{ "compilerOptions": { "strict": true } }"#);
        put("node_modules/shared/tsconfig.json", r#"{ "compilerOptions": { "baseUrl": "." } }"#);
        put("web/tsconfig.app.json", "{}");
        let get = |v: &str| {
            put("package.json", &format!(r#"{{ "devDependencies": {{ "typescript": "{v}" }} }}"#));
            old_settings(&d, &d, &AtomicBool::new(false))
        };
        assert_eq!(get("^7.0.2"), []);
        assert_eq!(get("~6.0").iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), ["node_modules/shared/tsconfig.json", "tsconfig.json"]);
        let old = get(">=5.4 <6");
        let of = |n: &str| old.iter().find(|o| o.0 == n).map(|o| serde_json::from_str::<Value>(&o.1).unwrap()["compilerOptions"].clone());
        let defaults = json!({ "strict": true, "types": ["*"], "noUncheckedSideEffectImports": false });
        assert_eq!(of("conf/base.json"), Some(defaults), "what the project says stays");
        assert_eq!(of("web/tsconfig.app.json").unwrap()["strict"], false);
        assert_eq!(
            of("node_modules/shared/tsconfig.json"),
            Some(json!({ "paths": { "*": [slashes(&d.join("node_modules/shared/*"))] } })),
            "it must not undo the first"
        );
        let last = json!({ "paths": { "*": [slashes(&d.join("node_modules/shared/*"))] } });
        assert_eq!(of("tsconfig.json"), Some(last), "the base folder comes from the second");
        // The installed version counts more than the one that is asked for.
        put("node_modules/typescript/package.json", r#"{ "version": "7.1.0" }"#);
        assert_eq!(get("^5.0.0"), []);
        fs::remove_dir_all(&d).unwrap();
    }
}
