//! Grammars that aren't part of Hexcomb: getting them, using them, and everything that can go wrong on the way.
//!
//! A small server takes the place of our releases. With `HEXCOMB_PACKS` set to a folder that `scripts/grammars.sh` has
//! filled, the last test uses the real ones: `cargo test -p hexcomb-tui --test grammars -- --ignored`
mod server;
use server::Server;

use hexcomb_app::{
    App, Body, Mode, Target,
    fetch::Shop,
    git::real,
    jobs::{Event, Runner},
    keys::{Cmd, Key, Keymap, Press, Terminal},
    text::{Class, Pack},
};
use hexcomb_tui::draw;
use ratatui::{Terminal as Screen, backend::TestBackend};
use sha2::{Digest, Sha256};
use std::{
    fs,
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

trait Shelf {
    fn offer(&self, pack: Pack, program: &[u8], sum: Option<&str>) -> String;
    fn offer_packed(&self, pack: Pack, packed: Vec<u8>, unpacked: usize, sum: Option<&str>) -> String;
    fn shop(&self, entries: &[String]) -> Arc<Shop>;
}
impl Shelf for Server {
    /// Offers a program under the name of a pack, and says so in the list for Hexcomb. `sum` can be wrong on purpose.
    fn offer(&self, pack: Pack, program: &[u8], sum: Option<&str>) -> String {
        let mut packed = vec![0; program.len() + 1000];
        let gzip = zlib_rs::DeflateConfig { window_bits: 16 + 15, ..Default::default() };
        let n = zlib_rs::compress_slice(&mut packed, program, gzip).0.len();
        packed.truncate(n);
        self.offer_packed(pack, packed, program.len(), sum)
    }
    fn offer_packed(&self, pack: Pack, packed: Vec<u8>, unpacked: usize, sum: Option<&str>) -> String {
        let name = format!("{}-{}-{}.gz", pack.id(), std::env::consts::OS, std::env::consts::ARCH);
        let real: String = Sha256::digest(&packed).iter().map(|b| format!("{b:02x}")).collect();
        let entry =
            format!("\"{name}\": {{\"size\": {}, \"unpacked\": {unpacked}, \"sha256\": \"{}\"}}", packed.len(), sum.unwrap_or(&real));
        self.files.lock().unwrap().insert(name, packed);
        entry
    }
    fn shop(&self, entries: &[String]) -> Arc<Shop> {
        Arc::new(serde_json::from_str(&format!("{{\"from\": \"{}\", \"files\": {{{}}}}}", self.at, entries.join(","))).unwrap())
    }
}

/// A folder with files, and Hexcomb working on it with its real threads.
struct Desk {
    top: PathBuf,
    app: App,
    runner: Runner,
    rx: Receiver<Event>,
}
impl Drop for Desk {
    fn drop(&mut self) {
        for _ in 0..50 {
            if fs::remove_dir_all(&self.top).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}
const FARM: &str = "class Farm {\n    val age = 1\n    fun grow(by: Int) = by + age\n}\n";
impl Desk {
    fn open(shop: Arc<Shop>, files: &[(&str, &str)]) -> Desk {
        static N: AtomicU32 = AtomicU32::new(0);
        let top = std::env::temp_dir().join(format!("hexcomb-grammars-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        for (p, t) in files {
            let p = top.join("project").join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, t).unwrap()
        }
        let top = real(&top).unwrap();
        Desk::again(top, shop)
    }
    fn again(top: PathBuf, shop: Arc<Shop>) -> Desk {
        let home = top.join("project");
        let term = Terminal { every_key: true, ..Terminal::default() };
        let mut app = App::new(home.clone(), None, Some(top.join("notes")), term, Keymap::default());
        app.size = (160, 40);
        app.shop = shop;
        let (tx, rx) = channel();
        let runner = Runner::new(home, None, app.grammars.clone(), app.toolbox.clone(), move |e| drop(tx.send(e)));
        Desk { top, app, runner, rx }
    }
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(&self.app) {
            assert!(t.elapsed() < Duration::from_secs(40), "waited too long for {what}\n{}", self.screen());
            for j in self.app.jobs.drain(..) {
                self.runner.submit(j)
            }
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(10)) {
                self.app.take(e)
            }
        }
    }
    fn rest(&mut self) {
        self.until("everything", |a| a.jobs.is_empty() && a.names_ready && a.tasks.iter().all(|t| t.failed.is_some()));
    }
    fn screen(&mut self) -> String {
        let (w, h) = self.app.size;
        let mut s = Screen::new(TestBackend::new(w, h)).unwrap();
        s.draw(|f| draw(f, &mut self.app)).unwrap();
        let b = s.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }
    fn note(&self) -> &str {
        self.app.note.as_deref().unwrap_or("")
    }
    fn programs(&self) -> Vec<String> {
        let mut all: Vec<_> = fs::read_dir(self.app.grammars.folder().unwrap())
            .map(|d| d.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        all.sort();
        all
    }
    fn key(&mut self, k: &str) {
        self.app.press(Press::parse(k).unwrap())
    }
}

#[test]
fn the_list_that_hexcomb_is_made_with_can_be_read() {
    for (what, version) in [("grammars", hexcomb_app::code::VERSION), ("reader", hexcomb_app::reader::VERSION)] {
        let text = fs::read_to_string(format!("{}/../hexcomb-app/{what}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let release = format!("https://github.com/engrmnaveed/hexcomb/releases/download/{what}-{version}/");
        assert_eq!(v["from"], release);
        serde_json::from_str::<Shop>(&text).unwrap();
    }
    assert!(Shop::ours().size(Pack::Kotlin).is_some() && Shop::ours().size(Pack::Reader).is_some());
    assert_eq!(Pack::Reader.file(), format!("reader-{}", hexcomb_app::reader::VERSION));
}

#[test]
fn a_grammar_comes_by_itself_and_only_once() {
    let s = Server::start();
    s.slow.store(true, Relaxed);
    // As large as a real one, and just as hard to make smaller.
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..1_400_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        })
        .collect();
    let shop = s.shop(&[s.offer(Pack::Kotlin, &noise, None)]);
    let mut d = Desk::open(shop.clone(), &[("src/Farm.kt", FARM), ("a.rs", "fn a() {}\n")]);
    fs::create_dir_all(d.app.grammars.folder().unwrap().with_file_name("0")).unwrap();
    d.app.open_file("src/Farm.kt", None);
    assert!(d.screen().contains("class Farm {"), "the file is there at once");
    d.until("some of it", |a| a.tasks.iter().any(|t| t.done.is_some_and(|d| d.0 > 0)) && a.loading().len() == 1);
    let s1 = d.screen();
    assert!(s1.contains("⟳ Getting Kotlin, ") && s1.contains("% of 1.4 MB"), "{s1}");
    d.rest();
    assert!(d.note().contains("Kotlin is ready"), "{}", d.note());
    let name = format!("kotlin{}", std::env::consts::EXE_SUFFIX);
    assert_eq!(d.programs(), [name], "and nothing else is left behind");
    assert!(!d.app.grammars.folder().unwrap().with_file_name("0").exists(), "older ones are gone");
    assert_eq!(s.asked.load(Relaxed), 1);
    // This one isn't a program. Hexcomb gives up on it and shows the file as it is.
    d.app.open_file("a.rs", None);
    d.app.open_file("src/Farm.kt", None);
    d.key("End");
    d.app.press(Key::Char('x').into());
    d.rest();
    assert!(d.screen().contains("class Farm {x"));
    let top = d.top.clone();
    std::mem::forget(d);
    let mut d = Desk::again(top, shop);
    d.rest();
    assert_eq!(s.asked.load(Relaxed), 1, "it stays for the next time");
}

#[test]
fn nothing_is_fetched_without_need_or_against_the_users_will() {
    let s = Server::start();
    let shop = s.shop(&[s.offer(Pack::Kotlin, b"x", None), s.offer(Pack::Queries, b"y", None)]);
    let mut d = Desk::open(shop.clone(), &[("a.rs", "fn a() {}\n"), ("b.kt.txt", "")]);
    d.rest();
    assert_eq!(s.asked.load(Relaxed), 0);
    let mut d = Desk::open(shop, &[("a.kt", FARM), ("b.sql", "SELECT 1;\n")]);
    d.app.downloads = false;
    d.rest();
    assert_eq!((s.asked.load(Relaxed), d.app.tasks.len()), (0, 0));
    d.app.open_file("a.kt", None);
    d.key("Ctrl+B");
    assert!(d.note().contains("The grammar for Kotlin isn't here yet"), "{}", d.note());
    // Turning it on gets what the project needs, and the choice is remembered.
    d.app.run(Cmd::Downloads);
    d.until("both", |a| a.grammars.has(Pack::Kotlin) && a.grammars.has(Pack::Queries));
    d.app.run(Cmd::Downloads);
    let kept = fs::read_to_string(d.top.join("notes/settings.json")).unwrap();
    assert!(kept.contains("\"downloads\":false"), "{kept}");
}

#[test]
fn what_goes_wrong_is_said_once_and_can_be_tried_again() {
    let s = Server::start();
    let wrong = "0".repeat(64);
    let bad = s.offer(Pack::Kotlin, b"changed on the way", Some(&wrong));
    let mut d = Desk::open(s.shop(&[bad]), &[("a.kt", FARM)]);
    d.rest();
    assert!(d.note().contains("Kotlin files stay plain for now") && d.note().contains("not what we published"), "{}", d.note());
    assert_eq!(d.programs(), [""; 0], "it must never be kept");
    d.app.open_file("a.kt", None);
    d.rest();
    assert_eq!(s.asked.load(Relaxed), 1, "it doesn't try all the time");
    assert!(d.app.loading().is_empty(), "nothing is loading any more");
    // The list says why, and tries again: first in vain, because the file is gone, then with success.
    let good = s.offer(Pack::Kotlin, b"fine", None);
    s.files.lock().unwrap().clear();
    d.app.shop = s.shop(&[good]);
    d.app.run(Cmd::Tasks);
    let list = d.screen();
    assert!(list.contains("✗ Getting Kotlin: what arrived is not what we published") && list.contains("R tries it again"), "{list}");
    d.app.press(Key::Char('r').into());
    assert!(matches!(d.app.mode, Mode::Tasks { .. }));
    d.rest();
    assert!(d.note().contains("it isn't there"), "{}", d.note());
    let good = s.offer(Pack::Kotlin, b"fine", None);
    d.app.shop = s.shop(&[good]);
    d.screen();
    let r = d.app.pointer.place(Target::Button(0)).unwrap();
    d.app.mouse(hexcomb_app::Mouse::Press, r.x, r.y, false);
    d.rest();
    assert_eq!((d.app.grammars.has(Pack::Kotlin), d.app.tasks.len()), (true, 0));
}

/// A helper can crash, for example because the computer has no memory left. What it didn't say must not count as “no errors”.
#[test]
#[cfg(unix)]
fn a_review_asks_again_after_a_helper_crashed() {
    use hexcomb_app::{
        git::Repo,
        jobs::{Bench, Job},
    };
    use std::{
        process::Command,
        sync::{Mutex, atomic::AtomicBool},
    };
    let s = Server::start();
    let shop = s.shop(&[s.offer(Pack::Kotlin, b"x", None)]);
    let d = Desk::open(shop, &[("a.kt", "fun a() {}\n")]);
    let (home, g) = (d.app.root.clone(), d.app.grammars.clone());
    let git = |args: &[&str]| {
        let set = ["-c", "user.name=Sam", "-c", "user.email=dev@example.com", "-c", "commit.gpgsign=false"];
        assert!(Command::new("git").current_dir(&home).args(set).args(args).output().unwrap().status.success())
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "Start"]);
    fs::write(home.join("a.kt"), "fun a() {\n").unwrap();
    // It crashes once. After that, it finds one mistake in the new text and none in the old one.
    let answer = |t: &str| format!("printf '\\{:03o}\\000\\000\\000%s' '{t}'", t.len());
    let mistake = answer("[{\"line\":0,\"at\":{\"start\":8,\"end\":9},\"what\":\"Never closed\"}]");
    let script = format!(
        "#!/bin/sh\nd=$(dirname \"$0\")\n[ -e \"$d/crashed\" ] || {{ : >\"$d/crashed\"; exit 1; }}\nq=$(dd bs=1 count=4 2>/dev/null | od -An -tu1 | awk '{{print $1 + 256 * $2}}')\ncase $(dd bs=1 count=$q 2>/dev/null) in *'{{}}'*) {} ;; *) {mistake} ;; esac\n",
        answer("[]")
    );
    let program = g.program(Pack::Kotlin).unwrap();
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let repo = Repo::open(&home).unwrap();
    let mut b = Bench::new(home.clone(), Some(repo), g, d.app.toolbox.clone());
    let mut look = || {
        let out = Mutex::new(vec![]);
        b.run(Job::Pulse { seen: 1, status: false, review: true }, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
        let all = out.into_inner().unwrap();
        all.into_iter().find_map(|e| if let Event::Review(Ok(r)) = e { Some(r.1[0].broken.get("a.kt").copied()) } else { None }).unwrap()
    };
    assert_eq!(look(), None, "it has just crashed");
    assert_eq!((look(), look()), (Some(1), Some(1)), "the next look finds it");
}

#[test]
fn without_a_connection_files_stay_plain() {
    let s = Server::start();
    let entry = s.offer(Pack::Queries, b"x", None);
    // Nobody listens here any more.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let shop = serde_json::from_str(&format!("{{\"from\": \"http://127.0.0.1:{port}/\", \"files\": {{{entry}}}}}")).unwrap();
    let mut d = Desk::open(Arc::new(shop), &[("a.sql", "SELECT 1;\n")]);
    d.app.open_file("a.sql", None);
    d.rest();
    assert!(d.note().contains("SQL and other queries files stay plain for now"), "{}", d.note());
    assert!(d.screen().contains("SELECT 1;"));
}

#[test]
fn a_download_can_be_stopped() {
    let s = Server::start();
    s.slow.store(true, Relaxed);
    let shop = s.shop(&[s.offer(Pack::Kotlin, b"slowly", None)]);
    let mut d = Desk::open(shop, &[("a.kt", FARM)]);
    d.until("the start", |a| a.tasks.iter().any(|t| t.name == "Getting Kotlin"));
    d.until("the request", |_| s.asked.load(Relaxed) > 0);
    d.app.run(Cmd::Tasks);
    let i = d.app.tasks.iter().position(|t| t.name == "Getting Kotlin").unwrap();
    (0..i).for_each(|_| d.key("Down"));
    d.app.press(Key::Char('x').into());
    d.key("Esc");
    d.app.note = None;
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(3500) {
        if let Ok(e) = d.rx.recv_timeout(Duration::from_millis(50)) {
            d.app.take(e)
        }
    }
    assert_eq!((d.programs().len(), d.app.tasks.len(), d.note()), (0, 0, ""), "nothing is kept, and nothing is said");
    d.app.open_file("a.kt", None);
    d.rest();
    assert_eq!(s.asked.load(Relaxed), 1, "stopped means stopped");
}

/// The real programs, as they will be published for this computer.
#[test]
#[ignore = "needs the folder that scripts/grammars.sh fills"]
fn the_real_ones_work() {
    let from = PathBuf::from(std::env::var("HEXCOMB_PACKS").expect("HEXCOMB_PACKS says where they are"));
    let list: serde_json::Value = serde_json::from_slice(&fs::read(from.join("grammars.json")).unwrap()).unwrap();
    let s = Server::start();
    let mut entries = vec![];
    for p in Pack::ALL {
        let name = format!("{}-{}-{}.gz", p.id(), std::env::consts::OS, std::env::consts::ARCH);
        let f = &list["files"][&name];
        let packed = fs::read(from.join(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        entries.push(s.offer_packed(p, packed, f["unpacked"].as_u64().unwrap() as usize, f["sha256"].as_str()));
    }
    let files = [
        ("src/Farm.kt", "package a\nimport a.b.Tree\n\nclass Farm {\n    val age = 1\n    fun grow(by: Int) = Tree(by + age)\n}\n"),
        ("src/a/b/Tree.kt", "package a.b\n\nclass Tree(val age: Int)\n"),
        ("db/1.sql", "CREATE TABLE trees (id INT);\n"),
        ("db/2.sql", "SELECT id FROM trees;\n"),
        ("A.scala", "object A { def f(x: Int): Int = x }\n"),
        ("A.cs", "class A { int F(int x) { return x; } }\n"),
        ("a.rb", "def f(x)\n  x\nend\n"),
        ("a.dart", "int f(int x) { return x; }\n"),
    ];
    let mut d = Desk::open(s.shop(&entries), &files);
    d.until("all of them", |a| Pack::ALL.iter().all(|p| a.grammars.has(*p)));
    d.rest();
    let at = |a: &App| {
        let t = a.tab().unwrap();
        (t.path.clone(), t.file().unwrap().buffer.caret.line + 1)
    };
    for (p, _) in files {
        d.app.open_file(p, None);
        d.until(p, |a| {
            let f = a.tab().unwrap().file().unwrap();
            (0..f.buffer.lines().len()).any(|l| f.colours.line(l).iter().any(|c| c.1 != Class::Plain))
        });
        d.until(p, |a| !a.tab().unwrap().file().unwrap().items.is_empty() || p.ends_with("2.sql"));
    }
    // Names lead from file to file, through the helpers.
    for (from, line, col, to) in [("src/Farm.kt", 6, 24, ("src/a/b/Tree.kt", 3)), ("db/2.sql", 1, 15, ("db/1.sql", 1))] {
        d.app.open_file(from, None);
        let Body::File(f) = &mut d.app.tab_mut().unwrap().body else { panic!() };
        f.buffer.go_to(line - 1, col);
        d.app.run(Cmd::Definition);
        d.until(from, |a| a.tasks.is_empty());
        let screen = d.screen();
        assert_eq!(at(&d.app), (to.0.to_string(), to.1), "{:?}\n{screen}", d.app.note);
    }
}
