//! How the files of a C or C++ project are compiled. clangd can't know what is wrong without that. CMake, Meson and others write it
//! into a file called `compile_commands.json`, mostly in a folder for the build.
//!
//! clangd would keep its notes beside that file, in the project. So it gets a copy in a folder of ours.
use crate::watch::folders;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

const NAME: &str = "compile_commands.json";

/// Whether a file is a header. These aren't compiled themselves, only as part of others.
pub fn is_header(path: &str) -> bool {
    path.rsplit('.').next().is_some_and(|e| matches!(e, "h" | "hh" | "hpp" | "hxx"))
}

/// Every such file in a project, the newest first.
pub fn build_lists(root: &Path) -> Vec<PathBuf> {
    let builds = |d: &Path| {
        let n = d.file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
        n.contains("build") || matches!(n.as_str(), "out" | "debug" | "release")
    };
    let mut places = vec![];
    for d in folders(root) {
        let deeper = folders(&d).into_iter().skip(1);
        places.extend(deeper.filter(|e| builds(&d) || builds(e)));
        places.push(d)
    }
    let mut seen = HashSet::new();
    let mut all: Vec<(SystemTime, PathBuf)> = vec![];
    for f in places.into_iter().map(|d| d.join(NAME)) {
        // Many projects have a link to the real one at the top.
        if let Some(real) = fs::canonicalize(&f).ok().filter(|r| seen.insert(r.clone())) {
            all.push((fs::metadata(&real).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), f))
        }
    }
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|a| a.1).collect()
}

/// Puts what a folder's files need to be compiled into `to`, and says which files these are. An agent's folder has no build of its
/// own, so it gets the one of the project's `main` folder, with the paths changed.
pub fn gather(root: &Path, main: &Path, to: &Path) -> io::Result<HashSet<String>> {
    let own = build_lists(root);
    let (lists, from) = if own.is_empty() && root != main { (build_lists(main), main) } else { (own, root) };
    let (mut out, mut files) = (vec![], HashSet::new());
    for l in lists {
        let Ok(Value::Array(all)) = serde_json::from_slice(&fs::read(&l)?) else { continue };
        for mut e in all {
            let Some(file) = place(&mut e, from, root) else { continue };
            // The newest build knows best.
            if files.insert(file) {
                out.push(e)
            }
        }
    }
    fs::write(to.join(NAME), Value::Array(out).to_string())?;
    Ok(files)
}

/// Makes an entry fit for a folder, and returns its file within that. `None` if it belongs elsewhere or can't be moved.
fn place(e: &mut Value, from: &Path, root: &Path) -> Option<String> {
    let dir = tidy(&from.join(e["directory"].as_str()?));
    let file = tidy(&dir.join(e["file"].as_str()?));
    let inside = file.strip_prefix(from).ok()?.to_string_lossy().replace('\\', "/");
    if from != root {
        // The build's own folder stays where it is, because only that one has the headers which the build has written.
        let build = dir.strip_prefix(from).ok().filter(|d| !d.as_os_str().is_empty()).map(|_| dir.clone());
        let args: Vec<&str> = match (&e["arguments"], &e["command"]) {
            (Value::Array(a), _) => a.iter().filter_map(Value::as_str).collect(),
            (_, Value::String(c)) => c.split_whitespace().collect(),
            _ => return None,
        };
        // These would lead to the headers of the other folder.
        if build.is_some() && args.iter().enumerate().any(|(i, a)| is_relative_include(a, args.get(i + 1).copied())) {
            return None;
        }
        for k in ["command", "arguments", "output"] {
            // Asking for one that isn't there would add it, and clangd takes nothing with an empty one.
            if let Some(v) = e.get_mut(k) {
                each_text(v, &mut |t| *t = moved(t, from, root, build.as_deref()))
            }
        }
        if build.is_none() {
            e["directory"] = tidy(&root.join(dir.strip_prefix(from).unwrap_or(&dir))).to_string_lossy().into()
        }
    } else {
        e["directory"] = dir.to_string_lossy().into()
    }
    e["file"] = root.join(&inside).to_string_lossy().into();
    Some(inside)
}
fn each_text(v: &mut Value, f: &mut impl FnMut(&mut String)) {
    match v {
        Value::String(t) => f(t),
        Value::Array(a) => a.iter_mut().for_each(|v| each_text(v, f)),
        _ => {}
    }
}
fn is_relative_include(a: &str, next: Option<&str>) -> bool {
    let a = a.trim_matches('"');
    ["-I", "/I", "-iquote", "-isystem", "-include"].iter().any(|i| {
        let Some(rest) = a.strip_prefix(i) else { return false };
        let path = if rest.is_empty() { next.unwrap_or("") } else { rest };
        !Path::new(path.trim_matches('"')).is_absolute()
    })
}

/// Changes every path below `from` into one below `to`, except those below `stays`.
fn moved(text: &str, from: &Path, to: &Path, stays: Option<&Path>) -> String {
    let forms = |p: &Path| {
        let p = p.to_string_lossy().into_owned();
        [p.replace('\\', "/"), p.clone(), p.replace('\\', "\\\\")]
    };
    let (from, to, stays) = (forms(from), forms(to), stays.map(forms));
    let ends = |t: &str| t.chars().next().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'text: while let Some(c) = rest.chars().next() {
        for i in 0..3 {
            let Some(after) = rest.strip_prefix(from[i].as_str()).filter(|t| ends(t)) else { continue };
            let keep = stays.as_ref().and_then(|s| rest.strip_prefix(s[i].as_str())).filter(|t| ends(t));
            match keep {
                Some(after) => {
                    out.push_str(&rest[..rest.len() - after.len()]);
                    rest = after
                }
                None => {
                    out.push_str(&to[i]);
                    rest = after
                }
            }
            continue 'text;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..]
    }
    out
}

/// A path without `.` and `..`.
pub(crate) fn tidy(p: &Path) -> PathBuf {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_agents_folder_gets_the_build_of_the_project() {
        let top = std::env::temp_dir().join(format!("hexcomb-cpp-{}", std::process::id()));
        fs::create_dir_all(top.join("main/build/deep")).unwrap();
        fs::create_dir_all(top.join("agent")).unwrap();
        let top = fs::canonicalize(top).unwrap();
        let (main, agent) = (top.join("main"), top.join("agent"));
        assert!(build_lists(&main).is_empty());
        let (m, a) = (main.to_string_lossy(), agent.to_string_lossy());
        let list = json!([
            { "directory": format!("{m}/build"), "file": format!("{m}/src/a.c"),
              "command": format!("cc -I{m}/src -I{m}/build/made -I{m}-old/x -DDIR=\\\"{m}/etc\\\" -c {m}/src/a.c") },
            { "directory": m, "file": "b.c", "arguments": ["cc", "-Iinc", "-c", "b.c"] },
            { "directory": format!("{m}/build"), "file": "../c.c", "arguments": ["cc", "-I", "../inc", "-c", "../c.c"] },
            { "directory": "/usr/src", "file": "other.c", "command": "cc -c other.c" },
        ]);
        fs::write(main.join("build/compile_commands.json"), list.to_string()).unwrap();
        fs::write(main.join("build/deep/compile_commands.json"), "[]").unwrap();
        assert_eq!(build_lists(&main).len(), 2);
        let read = || serde_json::from_slice::<Value>(&fs::read(top.join(NAME)).unwrap()).unwrap();

        let mut files: Vec<_> = gather(&main, &main, &top).unwrap().into_iter().collect();
        files.sort();
        assert_eq!(files, ["b.c", "c.c", "src/a.c"]);
        assert!(read()[0]["command"].as_str().unwrap().contains(&format!("-I{m}/src")));

        let mut files: Vec<_> = gather(&agent, &main, &top).unwrap().into_iter().collect();
        files.sort();
        assert_eq!(files, ["b.c", "src/a.c"], "c.c would find the headers of the other folder");
        let r = read();
        let want = format!("cc -I{a}/src -I{m}/build/made -I{m}-old/x -DDIR=\\\"{a}/etc\\\" -c {a}/src/a.c");
        assert_eq!((r[0]["command"].as_str().unwrap(), r[0]["directory"].as_str().unwrap()), (&want[..], &format!("{m}/build")[..]));
        assert_eq!((r[1]["directory"].as_str().unwrap(), r[1]["file"].as_str().unwrap()), (&a[..], &format!("{a}/b.c")[..]));
        assert!(r.as_array().unwrap().iter().all(|e| e.as_object().unwrap().values().all(|v| !v.is_null())), "{r}");
        fs::remove_dir_all(&top).unwrap();
    }
}
