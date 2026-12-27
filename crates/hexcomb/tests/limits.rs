//! The memory limits from docs/architecture/decisions.md, checked on projects of a known size.
//!
//! Each test measures its whole process, so run them one at a time and optimised:
//! `cargo test --release -p hexcomb --test limits -- --ignored --test-threads=1 <name>`
use hexcomb_app::{
    App,
    git::Repo,
    jobs::Runner,
    keys::{Key, Keymap, Press, Terminal},
};
use ratatui::{Terminal as Screen, backend::TestBackend};
use std::{
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// The most memory this process has used so far, in megabytes.
///
/// `getrusage` won't do on Linux: a program there starts with the peak of whatever started it, which here is Cargo.
#[cfg(target_os = "linux")]
fn peak() -> f64 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap();
    line.trim().trim_end_matches("kB").trim().parse::<f64>().unwrap() / 1024.0
}

/// The most memory this process has used so far, in megabytes.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn peak() -> f64 {
    // SAFETY: `getrusage` fills in a plain struct that we own.
    let u = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    u.ru_maxrss as f64 / 1_048_576.0
}

/// The most memory this process has used so far, in megabytes.
#[cfg(windows)]
#[allow(unsafe_code)]
fn peak() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        rest: [usize; 7],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, out: *mut Counters, size: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut c = Counters { size, ..Counters::default() };
    // SAFETY: Windows fills in a plain struct that we own, and knows its size.
    assert!(unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size) } != 0);
    c.peak as f64 / 1_048_576.0
}

/// Shows where memory goes, so a failure on another machine can be understood from its log.
fn note(step: &str) {
    println!("  {:>4.0} MB after {step}", peak())
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A project with this many files and commits, made quickly through Git's own import format.
fn project(name: &str, files: usize, commits: usize) -> Temp {
    let d = std::env::temp_dir().join(format!("hexcomb-limit-{name}-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&d).args(args).stdin(Stdio::null()).status().unwrap().success());
    git(&["init", "-q", "-b", "main"]);
    let mut c = Command::new("git").arg("-C").arg(&d).args(["fast-import", "--quiet"]).stdin(Stdio::piped()).spawn().unwrap();
    {
        let mut i = std::io::BufWriter::new(c.stdin.take().unwrap());
        let body: String = (0..40).fold(String::new(), |mut s, i| {
            let _ = writeln!(s, "pub fn handler_{i}(x: u32) -> u32 {{\n    let value = compute(x, {i});\n    value + {i}\n}}\n");
            s
        });
        write!(i, "blob\nmark :1\ndata {}\n{body}\n", body.len()).unwrap();
        for n in 1..=commits {
            let (m, t) = (n + 1, 1_600_000_000 + n * 60);
            let side = n % 7 == 3;
            let msg = format!("Change number {n}: adjust module {}", n % 977);
            write!(
                i,
                "commit refs/heads/{}\nmark :{m}\ncommitter A Dev <a@example.com> {t} +0000\ndata {}\n{msg}\n",
                if side { "side" } else { "main" },
                msg.len()
            )
            .unwrap();
            if n > 1 {
                let from = if n % 7 == 4 { m - 2 } else { m - 1 };
                writeln!(i, "from :{from}").unwrap();
                if n % 7 == 5 {
                    writeln!(i, "merge :{}", m - 2).unwrap()
                }
            }
            if n == 1 {
                for f in 0..files {
                    writeln!(i, "M 100644 :1 mod{}/file{f}.rs", f / 100).unwrap()
                }
            }
            writeln!(i).unwrap()
        }
    }
    assert!(c.wait().unwrap().success());
    git(&["reset", "-q", "--hard"]);
    git(&["gc", "-q"]);
    Temp(hexcomb_app::git::real(&d).unwrap())
}

struct Desk {
    app: App,
    runner: Runner,
    rx: Receiver<hexcomb_app::jobs::Event>,
    screen: Screen<TestBackend>,
}
impl Desk {
    fn open(d: &Path) -> Desk {
        let repo = Repo::open(d).unwrap();
        let mut app = App::new(
            d.into(),
            Some(repo.clone()),
            Some(d.join(".git/notes-for-test")),
            Terminal { every_key: true, ..Terminal::default() },
            Keymap::default(),
        );
        app.size = (220, 60);
        app.press(Key::Enter.into());
        let (tx, rx) = channel();
        let runner = Runner::new(d.into(), Some(repo), app.grammars.clone(), app.toolbox.clone(), move |e| drop(tx.send(e)));
        Desk { app, runner, rx, screen: Screen::new(TestBackend::new(220, 60)).unwrap() }
    }
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) -> Duration {
        let t = Instant::now();
        while !done(&self.app) {
            assert!(t.elapsed() < Duration::from_secs(120), "waited too long for {what}");
            for j in self.app.jobs.drain(..) {
                self.runner.submit(j)
            }
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(20)) {
                self.app.take(e)
            }
            self.draw()
        }
        t.elapsed()
    }
    fn draw(&mut self) {
        self.screen.draw(|f| hexcomb_tui::draw(f, &mut self.app)).unwrap();
    }
    fn key(&mut self, k: &str) -> Duration {
        let t = Instant::now();
        self.app.press(Press::parse(k).unwrap());
        self.draw();
        t.elapsed()
    }
}
fn within(what: &str, limit: f64) {
    let p = peak();
    println!("{what}: {p:.0} MB, limit {limit:.0} MB");
    assert!(p <= limit, "{what} used {p:.0} MB, more than the limit of {limit:.0} MB")
}

#[test]
#[ignore = "measures the whole process, so it runs on its own"]
fn a_typical_project_fits_in_50_mb() {
    let p = project("typical", 1000, 3000);
    note("making the project");
    let mut d = Desk::open(&p.0);
    let first = d.until("the first commits", |a| a.log.loaded);
    d.until("everything", |a| a.log.history.complete && a.review.loaded && a.names_ready && a.commit.loaded);
    note("loading everything");
    d.app.open_file("mod0/file1.rs", None);
    d.until("colours", |a| a.tab().unwrap().file().unwrap().colours.line(0).len() > 1);
    println!("first commits after {first:?}");
    within("A typical project", 50.0)
}

#[test]
#[ignore = "measures the whole process, so it runs on its own"]
fn a_huge_project_fits_in_150_mb() {
    let p = project("huge", 50_000, 300_000);
    note("making the project");
    let mut d = Desk::open(&p.0);
    let first = d.until("the first commits", |a| a.log.loaded);
    let all = d.until("the whole history", |a| a.log.history.complete);
    assert_eq!(d.app.log.graph.len(), 300_000);
    d.until("file names", |a| a.names_ready);
    note("loading history and file names");
    println!("first commits after {first:?}, all of them {all:?} later");
    for i in 0..10 {
        d.app.open_file(&format!("mod{i}/file{}.rs", i * 100 + 1), None)
    }
    d.until("colours", |a| a.tabs.iter().all(|t| t.file().unwrap().colours.line(0).len() > 1));
    note("opening ten files");
    d.app.run(hexcomb_app::keys::Cmd::FindInFiles);
    let t = Instant::now();
    for c in "handler_7(".chars() {
        d.app.press(Key::Char(c).into())
    }
    let hits = d.until("the first match", |a| !a.finder.hits.is_empty());
    d.until("the search", |a| !a.finder.busy);
    note("searching");
    println!("first match after {hits:?}, search done after {:?}", t.elapsed());
    d.key("Esc");
    // A name that every file defines, and one that none does.
    for (name, at) in [("handler_7", 28), ("compute", 1)] {
        d.app.open_file("mod3/file301.rs", Some(at));
        d.app.find_text(name, true, false);
        for usages in [false, true] {
            let t = Instant::now();
            d.app.run(if usages { hexcomb_app::keys::Cmd::Usages } else { hexcomb_app::keys::Cmd::Definition });
            d.until("the name", |a| a.tasks.iter().all(|t| t.what != hexcomb_app::Doing::Ask));
            println!("{} of {name}: {:?}, {} places", if usages { "usages" } else { "definition" }, t.elapsed(), d.app.leads.places.len());
            d.key("Esc");
        }
    }
    note("following names");
    d.app.go(hexcomb_app::Pane::Log);
    let mut slow = Duration::ZERO;
    for _ in 0..300 {
        slow = slow.max(d.key("Page Down"))
    }
    println!("slowest of 300 pages through the log: {slow:?}");
    d.key("End");
    within("A huge project", 150.0)
}
