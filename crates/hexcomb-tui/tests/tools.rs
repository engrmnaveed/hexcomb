//! The languages' own tools: the offer, the answers to it, getting a tool, and everything that can go wrong on the way.
//!
//! The last tests get the real tools from their makers and use them: `cargo test -p hexcomb-tui --test tools -- --ignored`
mod server;
use server::Server;

use hexcomb_app::{
    App, Body, Checked, Doings, Mode, Order, Target, Toolbox,
    fetch::Makers,
    git::{Repo, real},
    jobs::{Bench, Event, Job, Runner},
    keys::{Cmd, Key, Keymap, Press, Terminal},
    langs::{Found, Problem, Rust, Tool, Weight, Whose, find, go},
};
use hexcomb_tui::draw;
use ratatui::{Terminal as Screen, backend::TestBackend, style::Color};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// A project with files, and Hexcomb working on it with its real threads.
struct Desk {
    top: PathBuf,
    app: App,
    /// Only some tests let the jobs run. The others play the part of the background themselves.
    runner: Option<Runner>,
    rx: Receiver<Event>,
}
impl Drop for Desk {
    fn drop(&mut self) {
        self.runner = None;
        self.app.toolbox = Arc::new(Toolbox::new(None, Makers::default(), PathBuf::new(), false));
        for _ in 0..50 {
            if fs::remove_dir_all(&self.top).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}
fn git(at: &Path, args: &[&str]) {
    let mut c = Command::new("git");
    c.current_dir(at).args(["-c", "user.name=Sam", "-c", "user.email=dev@example.com", "-c", "commit.gpgsign=false"]);
    let o = c.args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr))
}
const MAIN: &str = "import { plant, gone } from \"./tree\";\nimport \"./style.css\";\nexport const t = plant(\"apple\");\nexport const n: number = t.kind;\ngone;\n";
const TREE: &str = "export interface Tree {\n  kind: string;\n}\nexport function plant(kind: string): Tree {\n  return { kind };\n}\n";
const FILES: [(&str, &str); 10] = [
    ("composer.json", "{ \"autoload\": { \"psr-4\": { \"Orchard\\\\\": \"shop/\" } } }\n"),
    (
        "shop/main.php",
        "<?php\nnamespace Orchard;\n\nfunction main(): int\n{\n    $t = new Tree();\n    echo $missing;\n    return $t->grow(1);\n}\n",
    ),
    (
        "shop/Tree.php",
        "<?php\nnamespace Orchard;\n\nclass Tree\n{\n    public function grow(int $by): int\n    {\n        return $by;\n    }\n}\n",
    ),
    ("node_modules/.package-lock.json", "{}\n"),
    ("package.json", "{ \"devDependencies\": { \"typescript\": \"^5.4.0\" } }\n"),
    ("src/main.ts", MAIN),
    ("src/tree.ts", TREE),
    ("tsconfig.json", "{ \"compilerOptions\": { \"strict\": true, \"noEmit\": true }, \"include\": [\"src\"] }\n"),
    ("tools/main.py", "from tree import plant, gone\n\nn: int = plant(\"apple\")\n"),
    ("tools/tree.py", "def plant(kind: str) -> str:\n    return kind\n"),
];
impl Desk {
    fn open(makers: Makers, work: bool) -> Desk {
        Desk::with(&FILES, makers, work)
    }
    fn with(files: &[(&str, &str)], makers: Makers, work: bool) -> Desk {
        static N: AtomicU32 = AtomicU32::new(0);
        let top = std::env::temp_dir().join(format!("hexcomb-tools-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        for (p, t) in files {
            let p = top.join("project").join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap()
        }
        let home = top.join("project");
        git(&home, &["init", "-q", "-b", "main"]);
        git(&home, &["add", "-A"]);
        git(&home, &["commit", "-qm", "Start"]);
        Desk::again(real(&top).unwrap(), makers, work)
    }
    fn again(top: PathBuf, makers: Makers, work: bool) -> Desk {
        let home = top.join("project");
        let term = Terminal { every_key: true, ..Terminal::default() };
        let repo = Repo::open(&home).unwrap();
        let mut app = App::new(home.clone(), Some(repo.clone()), Some(top.join("notes")), term, Keymap::default());
        app.size = (150, 40);
        app.toolbox = Arc::new(Toolbox::new(Some(top.join("notes/tools")), makers, home.clone(), true));
        let (tx, rx) = channel();
        let runner = work.then(|| Runner::new(home, Some(repo), app.grammars.clone(), app.toolbox.clone(), move |e| drop(tx.send(e))));
        Desk { top, app, runner, rx }
    }
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(&self.app) {
            if t.elapsed() > Duration::from_secs(300) {
                let screen = self.screen();
                panic!("waited too long for {what}: {:?}\n{screen}", self.app.tools)
            }
            for j in self.app.jobs.drain(..) {
                self.runner.as_ref().unwrap().submit(j)
            }
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(10)) {
                self.app.take(e)
            }
            if self.app.next_tick() <= Instant::now() {
                self.app.tick()
            }
        }
    }
    fn screen(&mut self) -> String {
        let (w, h) = self.app.size;
        let mut s = Screen::new(TestBackend::new(w, h)).unwrap();
        s.draw(|f| draw(f, &mut self.app)).unwrap();
        let b = s.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }
    /// The colour of some text on the screen.
    fn colour(&mut self, what: &str) -> Color {
        let (w, h) = self.app.size;
        let mut s = Screen::new(TestBackend::new(w, h)).unwrap();
        s.draw(|f| draw(f, &mut self.app)).unwrap();
        let b = s.backend().buffer();
        for y in 0..h {
            let line: Vec<&str> = (0..w).map(|x| b[(x, y)].symbol()).collect();
            let all = line.concat();
            if let Some(i) = all.find(what) {
                let x = all[..i].chars().count() as u16;
                return b[(x, y)].fg;
            }
        }
        panic!("{what} is not on the screen")
    }
    fn top_line(&mut self) -> String {
        self.screen().lines().next().unwrap().to_string()
    }
    fn note(&self) -> &str {
        self.app.note.as_deref().unwrap_or("")
    }
    fn keys(&mut self, all: &str) {
        all.split(' ').for_each(|k| self.app.press(Press::parse(k).unwrap()))
    }
    fn trust(&mut self) {
        self.keys("Enter");
        assert!(self.app.trusted());
    }
    /// The orders for tools that the background would get now.
    fn orders(&mut self) -> Vec<Order> {
        self.app.jobs.drain(..).filter_map(|j| if let Job::Tool(o) = j { Some(o) } else { None }).collect()
    }
    fn state(&self, t: Tool) -> &Doings {
        &self.app.tool(t).unwrap().now
    }
}
fn there(version: &str) -> Option<Found> {
    Some(Found {
        program: "tool".into(),
        version: version.into(),
        whose: Whose::Computer,
        settings: vec![],
        args: vec![],
        options: Default::default(),
    })
}
fn problem(line: usize, at: std::ops::Range<usize>, weight: Weight, what: &str) -> Problem {
    Problem { line, at, weight, what: what.into(), code: "1".into() }
}

// ---- What the user sees and decides -------------------------------------------------------------------------------------

/// A project where both tools were found on the computer, and the offer is on the screen.
fn offered() -> Desk {
    let mut d = Desk::open(Makers::default(), false);
    d.trust();
    d.app.take(Event::Files(hexcomb_app::search::files(&d.app.root, &false.into()), vec![], vec![Tool::TypeScript, Tool::Python]));
    assert!(matches!(d.orders()[..], [Order::Seek(ref t)] if t.len() == 2));
    d.app.take(Event::Sought(vec![(Tool::TypeScript, there("7.1.2"), None), (Tool::Python, there("1.5.0"), None)], Some(16 << 30)));
    d
}

#[test]
fn only_languages_that_matter_get_an_offer() {
    let names = |all: &[&str]| hexcomb_app::search::Names::new(all.iter().map(|n| n.to_string()));
    let many: Vec<String> = (0..60).map(|i| format!("src/{i}.rs")).collect();
    let mut all: Vec<&str> = many.iter().map(String::as_str).collect();
    all.push("eslint.config.js");
    assert_eq!(Toolbox::wanted(&names(&all)), [], "one file with settings is no reason");
    assert_eq!(Toolbox::wanted(&names(&["a.py", "b.rs", "README.md"])), [Tool::Python]);
    assert_eq!(Toolbox::wanted(&names(&["a.tsx", "b.py"])), [Tool::TypeScript, Tool::Python]);
    assert_eq!(Toolbox::wanted(&names(&["a.rs", "Cargo.toml"])), [Tool::Rust]);
    assert_eq!(Toolbox::wanted(&names(&["a.go", "b.swift"])), [], "nothing says what belongs together");
    assert_eq!(Toolbox::wanted(&names(&["api/go.mod", "api/a.go", "Package.swift"])), [Tool::Go, Tool::Swift]);
}

#[test]
fn the_offer_blocks_nobody_and_the_answer_is_kept() {
    let mut d = offered();
    let s = d.screen();
    assert!(s.contains("Exact answers for TypeScript and Python? ") && s.contains("ty 1.5.0 by Astral, already on this computer"), "{s}");
    assert!(d.top_line().contains("◇ Exact answers for TypeScript and Python?"));
    // Everything else goes on under it.
    d.app.open_file("src/main.ts", None);
    d.keys("Down End");
    assert!(d.screen().contains("╭ Exact answers") && d.orders().is_empty(), "nothing starts without a yes");
    d.keys("Esc");
    assert!(!d.screen().contains("╭ Exact answers") && d.top_line().contains("◇ Exact answers"), "the word at the top stays");
    // TypeScript yes, Python no.
    d.keys("Ctrl+N l");
    let s = d.screen();
    assert!(s.contains("Language Tools") && s.contains("not decided yet") && s.contains("160 to 390 MB of memory"), "{s}");
    d.keys("Enter");
    assert!(matches!(&d.orders()[..], [Order::Start(Tool::TypeScript, root, _)] if *root == d.app.root));
    d.keys("n");
    assert!(matches!(d.app.mode, Mode::Work));
    assert!(d.top_line().contains("TypeScript tool: starting   Python tool: off"), "{}", d.top_line());
    // The next time, nobody is asked again.
    let top = d.top.clone();
    std::mem::forget(d);
    let mut d = Desk::again(top, Makers::default(), false);
    d.app.take(Event::Files(Default::default(), vec![], vec![Tool::TypeScript, Tool::Python]));
    d.app.take(Event::Sought(vec![(Tool::TypeScript, there("7.1.2"), None), (Tool::Python, there("1.5.0"), None)], None));
    assert!(!d.app.offering() && d.top_line().contains("TypeScript tool: on   Python tool: off"), "{}", d.top_line());
    // A click on the word brings everything back.
    let r = d.app.pointer.place(Target::Run(Cmd::Tools)).unwrap();
    d.app.mouse(hexcomb_app::Mouse::Press, r.x + 4, r.y, false);
    assert!(matches!(d.app.mode, Mode::Tools { .. }));
}

#[test]
fn nothing_happens_in_a_project_that_is_not_trusted() {
    let mut d = Desk::open(Makers::default(), false);
    d.keys("Esc");
    assert!(!d.app.trusted());
    d.app.take(Event::Files(Default::default(), vec![], vec![Tool::Python]));
    assert!(d.orders().is_empty() && !d.app.offering() && !d.top_line().contains("Exact answers"));
    d.keys("Ctrl+N l");
    assert!(d.note().contains("must be trusted first"), "{}", d.note());
    // This time, trust is not the first choice, so it takes two keys.
    d.app.run(Cmd::Trust);
    d.keys("Left");
    d.trust();
    assert!(matches!(d.orders()[..], [Order::Seek(_)]));
}

/// TypeScript runs and has said something about the open file.
fn running() -> Desk {
    let mut d = offered();
    d.app.open_file("src/main.ts", None);
    d.keys("Ctrl+N l Enter Esc");
    d.orders();
    let root = d.app.root.clone();
    d.app.take(Event::Started(Tool::TypeScript, root, Ok(there("7.1.2").unwrap())));
    assert!(matches!(&d.orders()[..], [Order::Check(c)] if c.path == "src/main.ts" && *c.text == MAIN));
    d
}
fn say(d: &mut Desk, problems: Vec<Problem>) {
    let t = d.app.tab().unwrap();
    let about = (t.id, t.file().unwrap().buffer.version);
    d.app.take(Event::Checked(Box::new(Checked {
        tool: Tool::TypeScript,
        about,
        problems: Some(problems),
        without_packages: false,
        memory: 48 << 20,
        busy: false,
        trouble: None,
    })))
}

#[test]
fn what_a_tool_says_is_shown_in_three_strengths() {
    let mut d = running();
    let all = vec![
        problem(0, 16..20, Weight::Unused, "'gone' is never read."),
        problem(2, 17..22, Weight::Warning, "Old"),
        problem(3, 13..14, Weight::Error, "Type 'string' is not assignable to type 'number'.\n  More"),
    ];
    say(&mut d, all);
    assert!(d.top_line().contains("TypeScript ✓ 48 MB"));
    let s = d.screen();
    assert!(s.contains("✗ 1 error F2") && s.contains("4 ✗export const n") && s.contains("3 !export const t"), "{s}");
    let [red, honey, dim] = [d.colour("n: number"), d.colour("plant(\"apple\")"), d.colour("gone } from")];
    assert!(red != honey && honey != dim && red != dim);
    d.keys("F2");
    let wrong = d.app.mistake_here().unwrap();
    assert_eq!((wrong.what.as_str(), wrong.weight), ("Type 'string' is not assignable to type 'number'", Weight::Error));
    assert_eq!(d.app.tab().unwrap().file().unwrap().buffer.caret.at, 13);
    // While the next answer is on its way, marks move with their lines. An answer about an older text is ignored.
    let old = d.app.tab().unwrap().file().unwrap().buffer.version;
    d.keys("Ctrl+Home Enter");
    let line = |d: &Desk| d.app.tab().unwrap().file().unwrap().problems.as_ref().unwrap().last().unwrap().line;
    assert_eq!(line(&d), 4);
    assert!(matches!(&d.orders()[..], [Order::Check(c)] if c.text.starts_with('\n')), "every change is checked");
    let id = d.app.tab().unwrap().id;
    let late = Checked {
        tool: Tool::TypeScript,
        about: (id, old),
        problems: Some(vec![]),
        without_packages: false,
        memory: 1,
        busy: false,
        trouble: None,
    };
    d.app.take(Event::Checked(Box::new(late)));
    assert_eq!(line(&d), 4);
    // Without errors, F2 goes to warnings. Without a tool, only syntax errors are left.
    d.orders();
    say(&mut d, vec![problem(3, 0..1, Weight::Warning, "Old")]);
    d.keys("F2");
    assert_eq!(d.app.tab().unwrap().file().unwrap().buffer.caret.line, 3);
    d.keys("Ctrl+N l Up Enter Esc");
    assert!(d.orders().iter().any(|o| matches!(o, Order::Stop(Tool::TypeScript))));
    assert!(d.app.tab().unwrap().file().unwrap().problems.is_none() && d.top_line().contains("TypeScript tool: off"));
}

/// An agent goes on writing while someone looks at its work.
#[test]
fn a_comparison_never_shows_what_was_said_about_an_older_text() {
    let mut d = running();
    let repo = d.app.repo.clone().unwrap();
    let mut bench = Bench::new(d.app.root.clone(), Some(repo.clone()), d.app.grammars.clone(), d.app.toolbox.clone());
    // Does everything but what is for a tool, and returns that.
    let mut work = |d: &mut Desk, text: &str| {
        fs::write(d.app.root.join("src/main.ts"), text).unwrap();
        d.app.take(Event::Status(repo.status(repo.root()).map_err(|e| e.0)));
        d.app.run(Cmd::CommitWindow);
        d.keys("Home Down Enter");
        let mut checks = vec![];
        while let Some(j) = d.app.jobs.pop() {
            match j {
                Job::Tool(Order::Check(c)) => checks.push(c.about),
                Job::Compare { .. } => {
                    let out = Mutex::new(vec![]);
                    bench.run(j, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
                    out.into_inner().unwrap().into_iter().for_each(|e| d.app.take(e))
                }
                _ => {}
            }
        }
        checks
    };
    let said = |about| {
        let problems = Some(vec![problem(1, 0..1, Weight::Error, "Wrong")]);
        let c = Checked { tool: Tool::TypeScript, about, problems, without_packages: false, memory: 1 << 20, busy: false, trouble: None };
        Event::Checked(Box::new(c))
    };
    let shown = |d: &Desk| d.app.tab().unwrap().diff().unwrap().problems.as_ref().map(Vec::len);
    d.app.take(said((0, 0)));
    let first = *work(&mut d, "gone;\n").last().unwrap();
    d.app.take(said(first));
    assert_eq!(shown(&d), Some(1));
    let second = *work(&mut d, "one;\ntwo;\n").last().unwrap_or(&first);
    assert_eq!(shown(&d), None, "the text is another one now");
    d.app.take(said(first));
    assert_eq!(shown(&d), None, "this comes too late");
    assert_ne!(first, second);
    d.app.take(said(second));
    assert_eq!(shown(&d), Some(1));
}

#[test]
fn a_tool_that_fails_or_takes_too_much_is_left_alone() {
    let mut d = running();
    let started = |d: &mut Desk| {
        let root = d.app.root.clone();
        d.app.take(Event::Started(Tool::TypeScript, root, Ok(there("7.1.2").unwrap())));
        d.orders()
    };
    for _ in 0..2 {
        d.app.take(Event::Lost(Tool::TypeScript, "it ended by itself".into()));
        assert!(d.orders().iter().any(|o| matches!(o, Order::Start(..))), "it gets another chance");
        started(&mut d);
    }
    d.app.take(Event::Lost(Tool::TypeScript, "it ended by itself".into()));
    assert!(matches!(d.state(Tool::TypeScript), Doings::Failed(_)) && d.note().contains("doesn't work, because it ended by itself"));
    assert!(!d.orders().iter().any(|o| matches!(o, Order::Start(..))));
    assert!(d.top_line().contains("TypeScript tool: failed"));
    d.keys("Ctrl+N l");
    assert!(d.screen().contains("Enter tries it again"));
    d.keys("Enter Esc");
    d.orders();
    started(&mut d);
    assert_eq!(*d.state(Tool::TypeScript), Doings::Ready);
    // Half of the memory of this computer is too much.
    let id = (d.app.tab().unwrap().id, 0);
    let c = Checked {
        tool: Tool::TypeScript,
        about: id,
        problems: Some(vec![]),
        without_packages: false,
        memory: 9 << 30,
        busy: false,
        trouble: None,
    };
    d.app.take(Event::Checked(Box::new(c)));
    assert!(d.note().contains("more than half of this computer's memory"), "{}", d.note());
    assert!(d.orders().iter().any(|o| matches!(o, Order::Stop(_))));
}

#[test]
fn the_tool_follows_the_user_from_folder_to_folder() {
    let mut d = running();
    say(&mut d, vec![]);
    let agent = d.top.join("agent");
    git(&d.app.root.clone(), &["worktree", "add", "-q", "-b", "agent", agent.to_str().unwrap()]);
    let repo = d.app.repo.clone().unwrap();
    let mut bench = hexcomb_app::jobs::Bench::new(d.app.root.clone(), Some(repo), d.app.grammars.clone(), d.app.toolbox.clone());
    let out = std::sync::Mutex::new(vec![]);
    bench.run(Job::Pulse { seen: 0, status: true, review: true }, &false.into(), &|e| out.lock().unwrap().push(e));
    out.into_inner().unwrap().into_iter().for_each(|e| d.app.take(e));
    d.orders();
    d.app.open_file(agent.join("src/main.ts").to_str().unwrap(), None);
    d.keys("Down");
    assert!(matches!(&d.orders()[..], [Order::Start(Tool::TypeScript, root, _)] if *root == agent), "one tool, for the folder in view");
    // An answer for the old folder comes too late.
    let root = d.app.root.clone();
    d.app.take(Event::Started(Tool::TypeScript, root, Err("late".into())));
    assert_eq!(*d.state(Tool::TypeScript), Doings::Starting);
}

// ---- Getting one ------------------------------------------------------------------------------------------------------------

/// A list that offers one archive for Python on this computer.
fn makers(s: &Server, archive: Vec<u8>, sum: Option<&str>) -> Makers {
    let sum = sum.map_or_else(|| Sha256::digest(&archive).iter().map(|b| format!("{b:02x}")).collect(), String::from);
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let file = serde_json::json!({ "url": format!("{}ty.tar.gz", s.at), "size": archive.len(), "sum": format!("sha256:{sum}") });
    s.files.lock().unwrap().insert("ty.tar.gz".into(), archive);
    serde_json::from_value(serde_json::json!({ "python": { "version": "9.9.9", "files": { system: file } } })).unwrap()
}
/// Something that looks like the tool from the outside, but can't do anything.
fn archive() -> Vec<u8> {
    let d = std::env::temp_dir().join(format!("hexcomb-archive-{}-{:?}", std::process::id(), thread::current().id()));
    fs::create_dir_all(d.join("ty-9.9.9")).unwrap();
    fs::write(d.join("ty-9.9.9").join(Tool::Python.inside()), "nothing useful").unwrap();
    assert!(Command::new("tar").current_dir(&d).args(["-czf", "out.tar.gz", "ty-9.9.9"]).status().unwrap().success());
    let b = fs::read(d.join("out.tar.gz")).unwrap();
    fs::remove_dir_all(d).unwrap();
    b
}
fn is_settled(a: &App) -> bool {
    a.tool(Tool::Python).is_some_and(|v| matches!(v.now, Doings::Failed(_)) || v.found.is_some())
}

#[test]
fn the_download_is_one_that_runs_on_this_system() {
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let here = std::env::current_exe().unwrap();
    let list = |usual: &Path, other: &Path| -> Makers {
        let file = |size: u32, needs: &Path| serde_json::json!({ "url": "x", "size": size, "sum": "", "needs": needs });
        let files = serde_json::json!({ &system: file(1, usual), format!("{system}-musl"): file(2, other) });
        serde_json::from_value(serde_json::json!({ "rust": { "version": "1", "files": files } })).unwrap()
    };
    let gone = Path::new("/no/such/loader");
    assert_eq!(list(&here, &here).size(Tool::Rust), Some(1));
    assert_eq!(list(gone, &here).size(Tool::Rust), Some(2));
    assert_eq!(list(gone, gone).size(Tool::Rust), None);
}

#[test]
fn a_tool_is_downloaded_after_a_yes_and_unpacked() {
    let s = Server::start();
    let mut d = Desk::open(makers(&s, archive(), None), true);
    d.trust();
    d.until("the offer", |a| a.offering());
    if d.app.tool(Tool::Python).unwrap().found.is_some() {
        return; // This computer has the real one, which comes first.
    }
    assert!(d.screen().contains("ty 9.9.9 by Astral, 0.0 MB to download"), "{}", d.screen());
    assert_eq!(s.asked.load(Relaxed), 0);
    fs::create_dir_all(d.top.join("notes/tools/python-1.0.0")).unwrap();
    // What is left of an earlier download, without the program.
    fs::create_dir_all(d.top.join("notes/tools/python-9.9.9/rest")).unwrap();
    d.app.run(Cmd::Tools);
    d.keys("y Esc");
    d.until("the tool", is_settled);
    let f = d.app.tool(Tool::Python).unwrap().found.clone().unwrap();
    assert_eq!((f.whose, f.version.as_str()), (Whose::Hexcomb, "9.9.9"));
    let left: Vec<_> = fs::read_dir(d.top.join("notes/tools")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["python-9.9.9"], "no older version, and nothing unfinished");
    assert_eq!(s.asked.load(Relaxed), 1);
    // It isn't a program, so it fails as soon as a file needs it.
    d.app.open_file("tools/main.py", None);
    d.keys("Down");
    d.until("the failure", |a| matches!(a.tool(Tool::Python).unwrap().now, Doings::Failed(_)));
    assert!(d.top_line().contains("Python tool: failed"));
}

#[test]
fn a_wrong_or_missing_download_is_never_used() {
    let s = Server::start();
    for (sum, gone, why) in [(Some("0".repeat(64)), false, "not what its makers published"), (None, true, "it isn't there")] {
        let m = makers(&s, archive(), sum.as_deref());
        if gone {
            s.files.lock().unwrap().clear()
        }
        let mut d = Desk::open(m, true);
        d.trust();
        d.until("the offer", |a| a.offering());
        if d.app.tool(Tool::Python).unwrap().found.is_some() {
            return;
        }
        d.app.run(Cmd::Tools);
        d.keys("y Esc");
        d.until("the failure", is_settled);
        assert!(matches!(d.state(Tool::Python), Doings::Failed(w) if w.contains(why)), "{:?}", d.state(Tool::Python));
        assert_eq!(fs::read_dir(d.top.join("notes/tools")).unwrap().count(), 0, "nothing is kept");
    }
}

// ---- The real ones ----------------------------------------------------------------------------------------------------------

/// From the first look at a project to exact answers, with the tools that their makers publish.
fn whole_way(tool: Tool, main: &str, tree: &str, wrong: usize, call: (usize, usize), grown: &str) {
    go_through(Desk::open(Makers::ours(), true), tool, main, tree, wrong, call, grown)
}
fn go_through(mut d: Desk, tool: Tool, main: &str, tree: &str, wrong: usize, call: (usize, usize), grown: &str) {
    d.trust();
    d.until("the offer", |a| a.offering());
    d.app.run(Cmd::Tools);
    d.keys("y Esc");
    d.app.open_file(main, None);
    d.until("the first errors", |a| a.tab().unwrap().file().unwrap().problems.is_some());
    let name = tool.name();
    d.until("it to know the whole project", move |a| !a.tool(tool).unwrap().reads());
    assert!(d.top_line().contains(&format!("{name} ✓ ")), "{}", d.top_line());
    let errors = |a: &App| {
        let p = a.tab().unwrap().file().unwrap().problems.as_ref();
        p.map_or(vec![], |p| p.iter().filter(|p| p.weight == Weight::Error).map(|p| p.line).collect::<Vec<_>>())
    };
    assert!(errors(&d.app).contains(&wrong), "{:?}", d.app.tab().unwrap().file().unwrap().problems);
    // The definition, and every usage.
    let go = |d: &mut Desk, line, col| {
        d.app.open_file(main, None);
        let Body::File(f) = &mut d.app.tab_mut().unwrap().body else { panic!() };
        f.buffer.go_to(line, col)
    };
    go(&mut d, call.0, call.1);
    d.app.run(Cmd::Definition);
    let there = tree.to_string();
    d.until("the definition", move |a| a.tab().unwrap().path == there);
    // Go and Swift don't know every place before they have read the whole project. Until then, names have to do.
    let version = d.app.tool(tool).unwrap().found.as_ref().unwrap().version.clone();
    println!("{name} tool {version}");
    // Swift 6.1 never lists them. The ones found by name are the same here.
    let number = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    let lists = tool != Tool::Swift || number(&version) >= vec![6, 4];
    let t = Instant::now();
    loop {
        go(&mut d, call.0, call.1);
        d.app.run(Cmd::Usages);
        d.until("the usages", |a| matches!(a.mode, Mode::Leads) && !a.leads.busy);
        if d.app.leads.exact || !lists || t.elapsed() > Duration::from_secs(120) {
            break;
        }
        assert!(tool.needs().is_some() || tool == Tool::Cpp, "{tool:?} knows at once");
        d.keys("Esc");
        thread::sleep(Duration::from_millis(300))
    }
    assert!(d.app.leads.exact == lists && d.app.leads.places.len() == 3, "{:?}", d.app.leads.places);
    let says = if lists { "3 places in 2 files ─" } else { "3 places in 2 files. Found by name" };
    assert!(d.app.leads.places[0].defines.is_some() && d.screen().contains(says), "{}", d.screen());
    d.keys("Esc");
    // An agent changes the other file, and the marks here follow without a key.
    d.app.open_file(main, None);
    fs::write(d.app.root.join(tree), grown).unwrap();
    d.until("the errors to go", |a| {
        a.tab().unwrap().file().unwrap().problems.as_ref().is_some_and(|p| p.iter().all(|p| p.weight != Weight::Error))
    });
    // Typing brings one back, before anything is saved.
    d.keys("Ctrl+End");
    "oops(".chars().for_each(|c| d.app.press(Key::Char(c).into()));
    d.until("the new error", move |a| !errors(a).is_empty());
    d.app.run(Cmd::Tools);
    let i = d.app.tools.iter().position(|v| v.tool == tool).unwrap();
    (0..i).for_each(|_| d.keys("Down"));
    d.keys("Enter Esc");
    assert_eq!(*d.state(tool), Doings::Off);
}

#[test]
#[ignore = "downloads the tool from its makers"]
fn typescript_the_whole_way() {
    let grown = "export interface Tree {\n  kind: number;\n}\nexport function plant(kind: string): Tree {\n  return { kind: kind.length };\n}\nexport const gone = 1;\n";
    whole_way(Tool::TypeScript, "src/main.ts", "src/tree.ts", 3, (2, 18), grown)
}

#[test]
#[ignore = "downloads the tool from its makers"]
fn python_the_whole_way() {
    let grown = "def plant(kind: str) -> int:\n    return len(kind)\n\n\ngone = 1\n";
    whole_way(Tool::Python, "tools/main.py", "tools/tree.py", 0, (2, 10), grown)
}

#[test]
#[ignore = "downloads the tool from its makers"]
fn php_the_whole_way() {
    let mut d = Desk::open(Makers::ours(), true);
    d.trust();
    d.until("the offer", |a| a.offering());
    assert!(d.top_line().contains("Exact answers for TypeScript, Python and PHP?"), "{}", d.top_line());
    d.app.run(Cmd::Tools);
    d.keys("Down Down Enter Esc");
    d.app.open_file("shop/main.php", None);
    let errors = |a: &App| {
        let p = a.tab().unwrap().file().unwrap().problems.as_ref();
        p.map_or(vec![], |p| p.iter().filter(|p| p.weight == Weight::Error).map(|p| p.line).collect::<Vec<_>>())
    };
    d.until("the unknown variable", move |a| errors(a) == [6]);
    let go = |d: &mut Desk, line, col| {
        d.app.open_file("shop/main.php", None);
        let Body::File(f) = &mut d.app.tab_mut().unwrap().body else { panic!() };
        f.buffer.go_to(line, col)
    };
    go(&mut d, 7, 16);
    d.app.run(Cmd::Definition);
    d.until("the definition", |a| a.tab().unwrap().path == "shop/Tree.php");
    d.app.run(Cmd::Usages);
    d.until("the usages", |a| matches!(a.mode, Mode::Leads) && !a.leads.busy);
    assert!(d.app.leads.exact && d.app.leads.places.len() == 2, "{:?}", d.app.leads.places);
    d.keys("Esc");
    go(&mut d, 6, 18);
    " echo $other;".chars().for_each(|c| d.app.press(Key::Char(c).into()));
    d.until("the new error", move |a| errors(a).len() == 2);
}

#[test]
#[ignore = "lets Go download and build the tool"]
fn go_the_whole_way() {
    if go().is_none() {
        return println!("Go isn't installed here");
    }
    let files = [
        ("go.mod", "module example.com/orchard\n\ngo 1.24\n"),
        (
            "cmd/main.go",
            "package main\n\nimport \"example.com/orchard/trees\"\n\nfunc main() {\n\tt := trees.Plant(\"apple\")\n\tvar n int = trees.Plant(\"pear\")\n\tprintln(t, n, trees.Gone)\n}\n",
        ),
        ("trees/tree.go", "package trees\n\nfunc Plant(kind string) string { return kind }\n"),
    ];
    let grown = "package trees\n\nfunc Plant(kind string) int { return len(kind) }\n\nconst Gone = 1\n";
    let d = Desk::with(&files, Makers::ours(), true);
    let tools = d.top.join("notes/tools");
    go_through(d, Tool::Go, "cmd/main.go", "trees/tree.go", 6, (5, 17), grown);
    assert!(!tools.exists());
}

#[test]
#[ignore = "builds a package with Swift's own tool"]
fn swift_the_whole_way() {
    let files = [
        (
            "Package.swift",
            "// swift-tools-version:5.9\nimport PackageDescription\nlet package = Package(name: \"Orchard\", targets: [.executableTarget(name: \"Orchard\")])\n",
        ),
        ("Sources/Orchard/main.swift", "let t = plant(\"apple\")\nlet n: Int = plant(\"pear\")\nprint(t, n, gone)\n"),
        ("Sources/Orchard/Tree.swift", "func plant(_ kind: String) -> String { kind }\n"),
    ];
    let d = Desk::with(&files, Makers::ours(), true);
    let home = d.top.join("project");
    if find(Tool::Swift, &home, &home, true, None).is_none() {
        return println!("Swift isn't installed here");
    }
    let grown = "func plant(_ kind: String) -> Int { kind.count }\nlet gone = 1\n";
    let top = d.top.clone();
    // While it works, nothing new may appear in the project.
    let (over, dirty) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (stop, seen) = (over.clone(), dirty.clone());
    let look = thread::spawn(move || {
        while stop.load(Relaxed) == 0 {
            seen.fetch_max(u32::from(top.join("project/.build").exists()), Relaxed);
            thread::sleep(Duration::from_millis(50))
        }
    });
    go_through(d, Tool::Swift, "Sources/Orchard/main.swift", "Sources/Orchard/Tree.swift", 1, (0, 10), grown);
    over.store(1, Relaxed);
    look.join().unwrap();
    assert_eq!(dirty.load(Relaxed), 0, "the project stays as it is")
}

#[test]
fn a_tool_that_cannot_work_says_why() {
    let mut d = running();
    let t = d.app.tab().unwrap();
    let about = (t.id, t.file().unwrap().buffer.version);
    let trouble = Some("packages can't be looked up\nand more".to_string());
    let c = Checked { tool: Tool::TypeScript, about, problems: None, without_packages: false, memory: 1, busy: false, trouble };
    d.app.take(Event::Checked(Box::new(c)));
    d.app.run(Cmd::Tools);
    d.keys("Up");
    let s = d.screen();
    assert!(s.contains("It shows no errors now, because packages can't be looked up.") && !s.contains("and more"), "{s}");
}

#[test]
fn what_is_missing_beside_a_tool_is_offered_with_its_size() {
    let mut d = Desk::open(Makers::ours(), false);
    d.trust();
    d.app.take(Event::Files(Default::default(), vec![], vec![Tool::Rust]));
    let size = |get| vec![(Tool::Rust, there("1.100.0"), get)];
    d.app.take(Event::Sought(size(Some(9_600_000)), None));
    d.app.run(Cmd::Tools);
    let s = d.screen();
    assert!(s.contains("Rust's own source code is missing. That is 9.6 MB to download."), "{s}");
    d.orders();
    d.keys("Enter");
    assert!(d.orders().iter().any(|o| matches!(o, Order::Seek(_))), "it looks once more first");
    d.app.take(Event::Sought(size(Some(9_600_000)), None));
    assert!(matches!(&d.orders()[..], [Order::Get(Tool::Rust, _)]));
    d.app.take(Event::Got(Tool::Rust, Ok(())));
    d.app.take(Event::Sought(size(None), None));
    assert!(!d.orders().iter().any(|o| matches!(o, Order::Get(..))), "once is enough");
}

#[test]
fn a_tool_that_still_reads_says_so() {
    let mut d = running();
    let t = d.app.tab().unwrap();
    let about = (t.id, t.file().unwrap().buffer.version);
    assert!(d.top_line().contains("TypeScript tool: reading the project"), "{}", d.top_line());
    for (busy, says) in [(true, "TypeScript tool: reading the project"), (false, "TypeScript ✓ 5 MB")] {
        let c = Checked { tool: Tool::TypeScript, about, problems: None, without_packages: false, memory: 5 << 20, busy, trouble: None };
        d.app.take(Event::Checked(Box::new(c)));
        assert!(d.top_line().contains(says), "{}", d.top_line());
    }
}

#[test]
#[ignore = "downloads the tool and Rust's source code from their makers"]
fn rust_the_whole_way() {
    let files = [
        ("Cargo.toml", "[package]\nname = \"orchard\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        (
            "src/main.rs",
            "mod tree;\nfn main() {\n    let t = tree::plant(\"apple\");\n    let n: usize = tree::plant(\"pear\");\n    println!(\"{t} {n} {}\", tree::GONE);\n}\n",
        ),
        ("src/tree.rs", "pub fn plant(kind: &str) -> String {\n    kind.to_string()\n}\n"),
    ];
    let d = Desk::with(&files, Makers::ours(), true);
    let home = d.top.join("project");
    let before = Rust::of(&home);
    println!("{before:?}");
    // Someone has to look while it runs, because the folder is gone afterwards.
    let (over, dirty) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (stop, seen, at) = (over.clone(), dirty.clone(), home.clone());
    let look = thread::spawn(move || {
        while stop.load(Relaxed) == 0 {
            let new = at.join("Cargo.lock").exists() || at.join("target").exists();
            seen.fetch_max(u32::from(new), Relaxed);
            thread::sleep(Duration::from_millis(50))
        }
    });
    let grown = "pub fn plant(kind: &str) -> usize {\n    kind.len()\n}\npub const GONE: usize = 1;\n";
    go_through(d, Tool::Rust, "src/main.rs", "src/tree.rs", 3, (2, 20), grown);
    over.store(1, Relaxed);
    look.join().unwrap();
    assert_eq!(dirty.load(Relaxed), 0, "the project stays as it is");
    assert_eq!(Rust::of(&std::env::temp_dir()), before, "and so does the user's Rust");
}

#[test]
#[ignore = "downloads the tool from its makers, unless it is here already"]
fn cpp_the_whole_way() {
    let files = [
        (".gitignore", "/build/\n"),
        ("src/tree.h", "#pragma once\ninline const char* plant(const char* kind) { return kind; }\n"),
        (
            "src/main.cpp",
            "#include \"tree.h\"\nint main() {\n    auto t = plant(\"apple\");\n    int n = plant(\"pear\");\n    return t ? n : gone;\n}\n",
        ),
    ];
    let d = Desk::with(&files, Makers::ours(), true);
    let home = d.top.join("project");
    let list = serde_json::json!([{ "directory": home.join("build"), "file": home.join("src/main.cpp"),
        "arguments": ["c++", "-c", home.join("src/main.cpp")] }]);
    fs::create_dir_all(home.join("build")).unwrap();
    fs::write(home.join("build/compile_commands.json"), list.to_string()).unwrap();
    if find(Tool::Cpp, &home, &home, true, None).is_none() && Makers::ours().size(Tool::Cpp).is_none() {
        return println!("clangd isn't installed here, and there is none for this system");
    }
    let (over, dirty) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (stop, seen) = (over.clone(), dirty.clone());
    let look = thread::spawn(move || {
        while stop.load(Relaxed) == 0 {
            seen.fetch_max(u32::from(home.join(".cache").exists() || home.join("build/.cache").exists()), Relaxed);
            thread::sleep(Duration::from_millis(50))
        }
    });
    let grown = "#pragma once\ninline int plant(const char* kind) { return kind[0]; }\nconst int gone = 1;\n";
    go_through(d, Tool::Cpp, "src/main.cpp", "src/tree.h", 3, (2, 15), grown);
    over.store(1, Relaxed);
    look.join().unwrap();
    assert_eq!(dirty.load(Relaxed), 0, "the project stays as it is");
}

// ---- Found in a review --------------------------------------------------------------------------------------------------------

#[test]
fn off_means_off_also_for_a_download_or_a_question_under_way() {
    let mut d = Desk::open(makers(&Server::start(), archive(), None), false);
    d.trust();
    d.app.take(Event::Files(Default::default(), vec![], vec![Tool::Python]));
    d.app.take(Event::Sought(vec![(Tool::Python, None, Some(1000))], None));
    d.app.run(Cmd::Tools);
    d.keys("Enter");
    d.app.take(Event::Sought(vec![(Tool::Python, None, Some(1000))], None));
    let get = d.orders().into_iter().find_map(|o| if let Order::Get(_, stop) = o { Some(stop) } else { None }).unwrap();
    d.keys("Enter");
    assert!(get.load(Relaxed) && *d.state(Tool::Python) == Doings::Off);

    let mut d = running();
    say(&mut d, vec![]);
    d.keys("End");
    d.app.press(Key::Char('x').into());
    let check = d.orders().into_iter().find_map(|o| if let Order::Check(c) = o { Some(c.stop.clone()) } else { None }).unwrap();
    assert!(!check.load(Relaxed));
    d.keys("Ctrl+N l Up Enter");
    assert!(check.load(Relaxed));
}

#[test]
fn a_check_brings_unsaved_text_from_other_tabs() {
    let mut d = running();
    say(&mut d, vec![]);
    d.app.open_file("src/tree.ts", None);
    d.app.press(Key::Char('x').into());
    d.orders();
    let t = d.app.tab().unwrap();
    let about = (t.id, t.file().unwrap().buffer.version);
    let c =
        Checked { tool: Tool::TypeScript, about: (0, 0), problems: None, without_packages: false, memory: 1, busy: false, trouble: None };
    d.app.take(Event::Checked(Box::new(Checked { about, ..c })));
    d.app.open_file("src/main.ts", None);
    d.keys("Down");
    let orders = d.orders();
    let [Order::Check(c)] = &orders[..] else { panic!("{orders:?}") };
    assert_eq!((c.path.as_str(), c.edited.len()), ("src/main.ts", 1));
    assert!(c.edited[0].0 == "src/tree.ts" && c.edited[0].2.starts_with('x'));
}

#[test]
fn no_answer_is_not_the_same_as_no_errors() {
    let mut d = running();
    let t = d.app.tab().unwrap();
    let about = (t.id, t.file().unwrap().buffer.version);
    d.app.take(Event::Checked(Box::new(Checked {
        tool: Tool::TypeScript,
        about,
        problems: None,
        without_packages: false,
        memory: 1,
        busy: false,
        trouble: None,
    })));
    assert!(d.app.tab().unwrap().file().unwrap().problems.is_none(), "syntax errors still count");
}
