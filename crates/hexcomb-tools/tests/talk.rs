//! Talks with a pretend tool, which this very program plays when it is started again, and with the real ones.
//!
//! `HEXCOMB_TOOLS=folder cargo test -p hexcomb-tools -- --ignored` uses the real ones. The folder has `typescript/` and `python/`,
//! each with what its makers publish, unpacked.
use hexcomb_text::Language;
use hexcomb_tools::{Change, Client, Found, Tool, Weight, Whose, old_settings};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

static NO: AtomicBool = AtomicBool::new(false);

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn folder(name: &str, files: &[(&str, &str)]) -> Folder {
    let d = std::env::temp_dir().join(format!("hexcomb talk ä {name}-{}", std::process::id()));
    for (p, t) in files {
        let f = d.join(p);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, t).unwrap()
    }
    fs::create_dir_all(&d).unwrap();
    let real = fs::canonicalize(&d).unwrap();
    Folder(if cfg!(windows) { PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\")) } else { real })
}

// ---- The pretend tool -----------------------------------------------------------------------------------------------------

/// Not a test. A tool for Python is started with the word `server`, which makes this program run just this.
#[test]
fn server() {
    let Ok(way) = std::env::var("HEXCOMB_PRETEND") else { return };
    let (mut from, mut to) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut say = |v: Value| {
        let t = v.to_string();
        let _ = write!(to, "Content-Length: {}\r\n\r\n{t}", t.len()).and_then(|()| to.flush());
    };
    let (mut texts, mut asked, mut seen) = (std::collections::HashMap::<String, String>::new(), 0, vec![]);
    loop {
        let mut size = 0;
        loop {
            let mut l = String::new();
            if from.read_line(&mut l).unwrap_or(0) == 0 {
                return;
            }
            match l.split_once(": ") {
                Some((_, n)) => size = n.trim().parse().unwrap(),
                None => break,
            }
        }
        let mut b = vec![0; size];
        from.read_exact(&mut b).unwrap();
        let m: Value = serde_json::from_slice(&b).unwrap();
        let (id, p) = (m["id"].clone(), m["params"].clone());
        let answer = |r: Value| json!({ "jsonrpc": "2.0", "id": id, "result": r });
        let uri = p["textDocument"]["uri"].as_str().unwrap_or("").to_string();
        match m["method"].as_str().unwrap_or("an answer") {
            "initialize" => {
                assert!(p["rootUri"].as_str().unwrap().contains("%20"));
                say(json!({ "jsonrpc": "2.0", "method": "window/logMessage", "params": { "message": "x".repeat(200_000) } }));
                say(json!({ "jsonrpc": "2.0", "id": "mine", "method": "workspace/configuration", "params": { "items": [{}, {}] } }));
                let mut can = json!({ "diagnosticProvider": {}, "definitionProvider": true, "referencesProvider": true });
                if way == "old" {
                    can["diagnosticProvider"] = Value::Null
                }
                say(answer(json!({ "capabilities": can })))
            }
            "an answer" => assert_eq!(m, json!({ "jsonrpc": "2.0", "id": "mine", "result": [null, null] })),
            "textDocument/didOpen" => drop(texts.insert(uri, p["textDocument"]["text"].as_str().unwrap().into())),
            "textDocument/didChange" => drop(texts.insert(uri, p["contentChanges"][0]["text"].as_str().unwrap().into())),
            "textDocument/didClose" => drop(texts.remove(&uri)),
            "workspace/didChangeWatchedFiles" => seen.push(p["changes"].clone()),
            "textDocument/diagnostic" => {
                asked += 1;
                match way.as_str() {
                    "crash" => std::process::exit(3),
                    "silent" => continue,
                    "busy" if asked < 3 => {
                        say(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32801, "message": "content modified" } }));
                        continue;
                    }
                    "sorry" => {
                        say(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": 1, "message": "I can't" } }));
                        continue;
                    }
                    _ => {}
                }
                // Says what it knows, so the test can see that.
                let at = |l: u32, a: u32, b: u32| json!({ "start": { "line": l, "character": a }, "end": { "line": l, "character": b } });
                let item =
                    |r: Value, s: u32, m: String, tags: Value| json!({ "range": r, "severity": s, "code": 7, "message": m, "tags": tags });
                let long = json!({ "start": { "line": 0, "character": 2 }, "end": { "line": 5, "character": 1 } });
                say(answer(json!({ "kind": "full", "items": [
                    item(at(1, 0, 2), 4, "unused".into(), json!([1])),
                    item(long, 1, texts.get(&uri).cloned().unwrap_or("closed".into()), Value::Null),
                    item(at(1, 0, 2), 3, "only a remark".into(), Value::Null),
                    item(at(0, 0, 1), 2, json!(seen).to_string(), Value::Null),
                ] })))
            }
            "textDocument/definition" => {
                let place = p["position"].clone();
                let at = json!({ "start": place, "end": { "line": place["line"], "character": place["character"].as_u64().unwrap() + 1 } });
                let outside = if cfg!(windows) { "file:///c%3A/lib/x.pyi" } else { "file:///lib/x.pyi" };
                say(answer(json!([{ "uri": uri, "range": at }, { "targetUri": outside, "targetRange": at, "targetSelectionRange": at }])))
            }
            "textDocument/references" => say(answer(Value::Null)),
            "shutdown" if way == "stubborn" => thread::sleep(Duration::from_secs(60)),
            "exit" => return,
            _ => {}
        }
    }
}
fn pretend(way: &str, root: &Path) -> Result<Client, String> {
    let program = std::env::current_exe().unwrap();
    let settings = vec![("HEXCOMB_PRETEND".into(), way.into())];
    Client::start(
        Tool::Python,
        &Found { program, version: "1".into(), whose: Whose::Computer, settings, args: vec![], options: Default::default() },
        root,
        &NO,
    )
}

#[test]
fn questions_and_answers() {
    let d = folder("answers", &[]);
    let c = pretend("well", &d.0).unwrap();
    let text = "ä漢😀 = 1\nxy\n";
    c.show("a b.py", Language::Python, text);
    c.changed(&[("new.py".into(), Change::Created)]);
    let p = c.problems("a b.py", text, &NO).unwrap();
    let short: Vec<_> = p.iter().map(|p| (p.line, p.at.clone(), p.weight)).collect();
    // This tool counts in UTF-16, where the third character takes two units.
    assert_eq!(short, [(0, 0..2, Weight::Warning), (0, 5..13, Weight::Error), (1, 0..2, Weight::Unused)]);
    assert!(p[0].what.contains("new.py") && p[0].what.contains("\"type\":1"), "{}", p[0].what);
    assert_eq!((p[1].what.as_str(), p[1].code.as_str()), (text, "7"));
    // The place that is asked about comes back as it was.
    let s = c.definition("a b.py", text, 0, 9, Duration::from_secs(60), &NO).unwrap();
    let here = s.iter().find(|s| s.path.is_some()).unwrap();
    assert_eq!((here.path.as_deref(), here.line, here.at.clone()), (Some("a b.py"), 0, 9..10));
    assert!(s.iter().any(|s| s.path.is_none() && s.file.ends_with("x.pyi")));
    assert_eq!(c.usages("a b.py", text, 0, 0, Duration::from_secs(60), &NO).unwrap(), []);
    c.show("a b.py", Language::Python, "other");
    assert_eq!(c.problems("a b.py", "other", &NO).unwrap()[1].what, "other");
    c.keep_only(&[]);
    assert_eq!(c.problems("a b.py", "other", &NO).unwrap()[1].what, "closed");
    assert!(c.memory().is_some_and(|m| m > 1 << 20) && !c.gone());
}

#[test]
fn tools_that_misbehave() {
    let d = folder("trouble", &[]);
    assert!(pretend("old", &d.0).err().unwrap().contains("can't be asked for errors"));
    let ask = |way: &str| {
        let c = pretend(way, &d.0).unwrap();
        let r = c.problems("a.py", "", &NO);
        (c, r)
    };
    assert_eq!(ask("busy").1.unwrap().len(), 3, "it is asked again when the project changes in between");
    assert_eq!(ask("sorry").1.unwrap_err(), "I can't");
    let (c, r) = ask("crash");
    assert_eq!((r.unwrap_err().as_str(), c.gone()), ("it has ended", true));
    // An answer that never comes can be given up.
    let c = pretend("silent", &d.0).unwrap();
    let stop = AtomicBool::new(false);
    let t = Instant::now();
    thread::scope(|s| {
        s.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            stop.store(true, std::sync::atomic::Ordering::Relaxed)
        });
        assert_eq!(c.problems("a.py", "", &stop).unwrap_err(), "stopped");
    });
    assert!(t.elapsed() < Duration::from_secs(5));
    let c = pretend("stubborn", &d.0).unwrap();
    let t = Instant::now();
    drop(c);
    assert!(t.elapsed() < Duration::from_secs(5), "it is made to end");
    let nothing = Found {
        program: d.0.join("nothing"),
        version: String::new(),
        whose: Whose::Hexcomb,
        settings: vec![],
        args: vec![],
        options: Default::default(),
    };
    assert!(Client::start(Tool::Python, &nothing, &d.0, &NO).err().unwrap().contains("could not be started"));
}

// ---- The real ones --------------------------------------------------------------------------------------------------------

fn real(tool: Tool, root: &Path) -> Client {
    let from = PathBuf::from(std::env::var("HEXCOMB_TOOLS").expect("HEXCOMB_TOOLS says where they are"));
    let from = fs::canonicalize(from).unwrap();
    let mut program = from.join(tool.id()).join(tool.inside());
    if !program.is_file() {
        // Some makers put everything into a folder of its own.
        let first = fs::read_dir(from.join(tool.id())).unwrap().flatten().find(|e| e.path().is_dir()).unwrap();
        program = first.path().join(tool.inside())
    }
    let f = Found { program, version: String::new(), whose: Whose::Hexcomb, settings: vec![], args: vec![], options: Default::default() };
    Client::start(tool, &f, root, &NO).unwrap()
}
/// Goes through everything that Hexcomb asks. `◂` stands before the definition of `plant`.
fn check(tool: Tool, l: Language, main: (&str, &str), other: (&str, &str), errors: &[(usize, &str)], fix: &str) {
    let d = folder(tool.id(), &[main, other, ("tsconfig.json", r#"{ "compilerOptions": { "strict": true }, "include": ["."] }"#)]);
    let c = real(tool, &d.0);
    let (path, text) = main;
    c.show(path, l, text);
    let words = |t: &str| {
        let p = c.problems(path, t, &NO).unwrap();
        let line = |n: usize| t.lines().nth(n).unwrap().to_string();
        p.into_iter().filter(|p| p.weight == Weight::Error).map(|p| (p.line, line(p.line)[p.at].to_string())).collect::<Vec<_>>()
    };
    let expected: Vec<_> = errors.iter().map(|e| (e.0, e.1.to_string())).collect();
    assert_eq!(words(text), expected);
    let (line, l0) = text.lines().enumerate().find(|l| l.1.contains("= plant(")).unwrap();
    let at = l0.find("plant(").unwrap();
    let spots = c.definition(path, text, line, at + 1, Duration::from_secs(60), &NO).unwrap();
    let first = other.1.lines().position(|l| l.contains("plant(")).unwrap();
    assert_eq!((spots.len(), spots[0].path.as_deref(), spots[0].line), (1, Some(other.0), first));
    assert_eq!(other.1.lines().nth(first).unwrap()[spots[0].at.clone()], *"plant");
    let u = c.usages(path, text, line, at + 1, Duration::from_secs(60), &NO).unwrap();
    assert_eq!(u.len(), 3, "the definition, the import and the call: {u:?}");
    // Someone changes the other file on the disk.
    fs::write(d.0.join(other.0), format!("{}{fix}", other.1)).unwrap();
    c.changed(&[(other.0.into(), Change::Changed)]);
    assert_eq!(words(text), expected[1..]);
    // And the user changes this one without saving it.
    let fixed = text.lines().enumerate().filter(|(i, _)| errors.iter().all(|e| e.0 != *i || e.0 == errors[0].0));
    let fixed: String = fixed.map(|l| format!("{}\n", l.1)).collect();
    c.show(path, l, &fixed);
    assert_eq!(words(&fixed), []);
    let m = c.memory().unwrap() >> 20;
    assert!((10..600).contains(&m), "{m} MB");
}

#[test]
#[ignore = "needs the real tools"]
fn typescript() {
    check(
        Tool::TypeScript,
        Language::TypeScript,
        (
            "src/main.ts",
            "import { plant, gone } from \"./tree\";\nconst ä = \"漢😀\"; export const t = plant(\"apple\");\nexport const n: number = t.kind;\nt.nope;\ngone; ä;\n",
        ),
        ("src/tree.ts", "export interface Tree { kind: string }\nexport function plant(kind: string): Tree {\n  return { kind };\n}\n"),
        &[(0, "gone"), (2, "n"), (3, "nope")],
        "export const gone = 1;\n",
    )
}

#[test]
#[ignore = "needs the real tools"]
fn python() {
    check(
        Tool::Python,
        Language::Python,
        ("main.py", "from orchard.tree import plant, gone\nä = \"漢😀\"; t = plant(\"apple\")\nn: int = t.kind\nt.nope\nprint(gone, ä)\n"),
        ("orchard/tree.py", "class Tree:\n    kind: str = \"\"\n\n\ndef plant(kind: str) -> Tree:\n    return Tree()\n"),
        &[(0, "gone"), (2, "t.kind"), (3, "t.nope")],
        "\n\ngone = 1\n",
    )
}

/// Code that is fine for the version of TypeScript that a project uses must be fine here too.
#[test]
#[ignore = "needs the real tools"]
fn an_older_project_is_judged_by_its_own_rules() {
    let text = "import \"./x.css\";\nimport { u } from \"util/x\";\nimport { left } from \"left\";\nfunction f(a) { return a.b; }\nlet s: string = null;\nexport const e = process.env, n = u + left;\nexport const bad: number = \"real\";\nf(s);\n";
    let d = folder(
        "old",
        &[
            ("package.json", r#"{ "devDependencies": { "typescript": "^5.4.0" } }"#),
            (
                "tsconfig.json",
                "{\n  // no word about strictness\n  \"compilerOptions\": { \"module\": \"esnext\", \"moduleResolution\": \"node\", \"baseUrl\": \"src\", },\n}",
            ),
            ("src/util/x.ts", "export const u = 1;\n"),
            ("src/a.ts", text),
            ("node_modules/left/index.d.ts", "export declare const left: number;\n"),
            ("node_modules/@types/node/index.d.ts", "declare var process: { env: unknown };\n"),
        ],
    );
    let c = real(Tool::TypeScript, &d.0);
    let errors = |c: &Client| {
        c.problems("src/a.ts", text, &NO).unwrap().into_iter().filter(|p| p.weight == Weight::Error).map(|p| p.line).collect::<Vec<_>>()
    };
    c.show("src/a.ts", Language::TypeScript, text);
    assert!(errors(&c).len() > 4, "this is why the old meaning is written out: {:?}", errors(&c));
    let old = old_settings(&d.0, &d.0, &NO);
    c.use_settings(&old);
    c.keep_only(&["src/a.ts"]);
    assert_eq!(errors(&c), [6], "only the real mistake: {:?}", c.problems("src/a.ts", text, &NO));
    assert!(fs::read_to_string(d.0.join("tsconfig.json")).unwrap().contains("no word"), "the file itself stays as it is");
}
