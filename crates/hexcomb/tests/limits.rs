//! The memory limits from docs/architecture/decisions.md, checked on projects of a known size.
//!
//! Each test measures its whole process, so run them one at a time and optimised:
//! `cargo test --release -p hexcomb --test limits -- --ignored --test-threads=1 <name>`
#[path = "../../hexcomb-tui/tests/desk/mod.rs"]
mod desk;
use desk::{Desk, Folder, How, command, git, init};

use hexcomb_app::keys::Key;
#[cfg(target_os = "linux")]
use std::fs;
use std::{
    fmt::Write as _,
    io::Write as _,
    process::Stdio,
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

/// A project with this many files and commits, made quickly through Git's own import format.
fn project(name: &str, files: usize, commits: usize) -> Desk {
    let top = Folder::new(name);
    let d = top.join("project");
    init(&d);
    let mut c = command(&d).args(["fast-import", "--quiet"]).stdin(Stdio::piped()).spawn().unwrap();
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
    git(&d, &["reset", "-q", "--hard"]);
    git(&d, &["gc", "-q"]);
    note("making the project");
    let mut d = Desk::at(&top, &d, How::Threads, |a| {
        a.windows.size = (220, 60);
        a.press(Key::Enter.into())
    });
    (d.draws, d.patience) = (true, Duration::from_secs(120));
    d
}

/// How long it takes from a key to the new picture.
fn key(d: &mut Desk, k: &str) -> Duration {
    let t = Instant::now();
    d.keys(k);
    t.elapsed()
}
fn within(what: &str, limit: f64) {
    let p = peak();
    println!("{what}: {p:.0} MB, limit {limit:.0} MB");
    assert!(p <= limit, "{what} used {p:.0} MB, more than the limit of {limit:.0} MB")
}

#[test]
#[ignore = "measures the whole process, so it runs on its own"]
fn a_typical_project_fits_in_50_mb() {
    let mut d = project("typical", 1000, 3000);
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
    let mut d = project("huge", 50_000, 300_000);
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
    key(&mut d, "Esc");
    // A name that every file defines, and one that none does.
    for (name, at) in [("handler_7", 28), ("compute", 1)] {
        d.app.open_file("mod3/file301.rs", Some(at));
        d.app.find_text(name, true, false);
        for usages in [false, true] {
            let t = Instant::now();
            d.app.run(if usages { hexcomb_app::keys::Cmd::Usages } else { hexcomb_app::keys::Cmd::Definition });
            d.until("the name", |a| a.tasks.iter().all(|t| t.what != hexcomb_app::Doing::Ask));
            println!("{} of {name}: {:?}, {} places", if usages { "usages" } else { "definition" }, t.elapsed(), d.app.leads.places.len());
            key(&mut d, "Esc");
        }
    }
    note("following names");
    d.app.go(hexcomb_app::Pane::Log);
    let mut slow = Duration::ZERO;
    for _ in 0..300 {
        slow = slow.max(key(&mut d, "Page_Down"))
    }
    println!("slowest of 300 pages through the log: {slow:?}");
    key(&mut d, "End");
    within("A huge project", 150.0)
}
