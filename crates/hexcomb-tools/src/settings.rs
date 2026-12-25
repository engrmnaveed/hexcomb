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
    path::{Path, PathBuf},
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
        let above: Vec<PathBuf> = match &v["extends"] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        }
        .into_iter()
        .filter_map(|e| extended(dir, e))
        .collect();
        // Settings further down win, so defaults belong into the file that everything else builds on.
        let lowest = v["extends"].is_null() && first;
        todo.extend(above.into_iter().enumerate().map(|(i, f)| (f, first && i == 0)));
        if translate(&mut v, lowest && version < 6) {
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
        return file(dir.join(name));
    }
    dir.ancestors().find_map(|d| file(d.join("node_modules").join(name)))
}

/// Writes the old meaning out. Returns false if there was nothing to do.
fn translate(v: &mut Value, defaults: bool) -> bool {
    let Some(all) = v.as_object_mut() else { return false };
    let o = all.entry("compilerOptions").or_insert_with(|| Value::Object(Map::new()));
    let Some(o) = o.as_object_mut() else { return false };
    let before = o.clone();
    if defaults {
        for (k, old) in [("strict", json!(false)), ("types", json!(["*"])), ("noUncheckedSideEffectImports", json!(false))] {
            o.entry(k).or_insert(old);
        }
    }
    // Names of modules could start at this folder. Today, each kind of name says where it is.
    if let Some(Value::String(base)) = o.remove("baseUrl") {
        let base = base.trim_start_matches("./").trim_end_matches('/').to_string();
        let from_base = |t: &str| {
            let t = t.trim_start_matches("./");
            let free = Path::new(t).is_absolute() || t.starts_with("${");
            if free {
                t.to_string()
            } else if base.is_empty() || base == "." {
                format!("./{t}")
            } else {
                format!("./{base}/{t}")
            }
        };
        let paths = o.entry("paths").or_insert_with(|| Value::Object(Map::new()));
        if let Some(p) = paths.as_object_mut() {
            for t in p.values_mut().filter_map(Value::as_array_mut).flatten() {
                if let Some(s) = t.as_str() {
                    *t = Value::String(from_base(s))
                }
            }
            p.entry("*").or_insert_with(|| json!([from_base("*")]));
        }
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
        let mut v = json!({ "compilerOptions": { "baseUrl": "./src/", "paths": { "@u/*": ["util/*", "./x/*", "../y/*"] } } });
        assert!(translate(&mut v, false));
        let paths = json!({ "@u/*": ["./src/util/*", "./src/x/*", "./src/../y/*"], "*": ["./src/*"] });
        assert_eq!(v, json!({ "compilerOptions": { "paths": paths } }));
        let mut v = json!({ "compilerOptions": { "baseUrl": ".", "paths": { "*": ["lib/*"] } } });
        assert!(translate(&mut v, false));
        assert_eq!(v["compilerOptions"], json!({ "paths": { "*": ["./lib/*"] } }));
        assert!(!translate(&mut json!({ "compilerOptions": { "strict": true } }), false));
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
        assert_eq!(get("~6.0").iter().map(|o| o.0.as_str()).collect::<Vec<_>>(), ["node_modules/shared/tsconfig.json"]);
        let old = get(">=5.4 <6");
        let of = |n: &str| old.iter().find(|o| o.0 == n).map(|o| serde_json::from_str::<Value>(&o.1).unwrap()["compilerOptions"].clone());
        let defaults = json!({ "strict": true, "types": ["*"], "noUncheckedSideEffectImports": false });
        assert_eq!(of("conf/base.json"), Some(defaults), "what the project says stays");
        assert_eq!(of("web/tsconfig.app.json").unwrap()["strict"], false);
        assert_eq!(of("node_modules/shared/tsconfig.json"), Some(json!({ "paths": { "*": ["./*"] } })), "it must not undo the first");
        assert_eq!(of("tsconfig.json"), None);
        // The installed version counts more than the one that is asked for.
        put("node_modules/typescript/package.json", r#"{ "version": "7.1.0" }"#);
        assert_eq!(get("^5.0.0"), []);
        fs::remove_dir_all(&d).unwrap();
    }
}
