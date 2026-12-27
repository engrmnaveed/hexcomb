//! The program itself, with its options, as people and plugins start it.
#[path = "../../hexcomb-tui/tests/desk/mod.rs"]
mod desk;
use desk::{Folder, init, put, save};

#[cfg(unix)]
use std::{io::Read, sync::Mutex};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

/// A project with a change on a branch, and a home without any settings.
struct Place {
    top: Arc<Folder>,
}
impl Place {
    fn new() -> Place {
        let top = Folder::new("program");
        let home = top.join("project");
        init(&home);
        put(&home, "src/tree.rs", "fn one() {}\n\nfn two() {}\n\nfn three() {}\n");
        save(&home, "Start");
        put(&home, "src/tree.rs", "fn one() {}\n\nfn two(n: u8) {}\n\nfn three() {}\n");
        std::fs::create_dir(top.join("home")).unwrap();
        Place { top }
    }
    /// The program, with nothing of the user's in reach.
    fn hexcomb(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexcomb"));
        // Windows can't start programs without some of its own variables.
        let keep = ["PATH", "SYSTEMROOT", "SYSTEMDRIVE", "TEMP", "TMP", "TMPDIR", "PATHEXT", "COMSPEC"];
        c.env_clear().envs(std::env::vars_os().filter(|v| keep.contains(&v.0.to_string_lossy().to_uppercase().as_str())));
        let home = self.top.join("home");
        for name in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            c.env(name, &home);
        }
        c.env("HEXCOMB_STATE_DIR", self.top.join("notes")).env("GIT_CONFIG_GLOBAL", "/dev/null");
        c.current_dir(self.top.join("project")).args(args);
        c
    }
    fn run(&self, args: &[&str]) -> (bool, String) {
        let mut c = self.hexcomb(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // If it waited for somebody, all tests would wait with it.
        let t = Instant::now();
        while c.try_wait().unwrap().is_none() {
            if t.elapsed() > Duration::from_secs(60) {
                let _ = c.kill();
                panic!("it doesn't end: {args:?}")
            }
            std::thread::sleep(Duration::from_millis(5))
        }
        said(c.wait_with_output().unwrap())
    }
}
fn said(o: Output) -> (bool, String) {
    let text = if o.status.success() { &o.stdout } else { &o.stderr };
    (o.status.success(), String::from_utf8(text.clone()).unwrap().trim_end().to_string())
}
fn json(p: &Place, args: &[&str]) -> serde_json::Value {
    let (good, text) = p.run(args);
    assert!(good, "{text}");
    serde_json::from_str(&text).unwrap()
}

/// Git tells its hooks with variables where they run. Whoever starts Hexcomb from one still means the folder they name.
#[test]
fn the_variables_of_a_hook_lead_nowhere_else() {
    let p = Place::new();
    let other = p.top.join("other");
    init(&other);
    put(&other, "x", "x");
    save(&other, "Other");
    let plain = json(&p, &["--status"]);
    assert_eq!((plain["branch"].as_str(), plain["files"].as_u64()), (Some("main"), Some(1)), "{plain}");
    let own = |name: &str| other.join(name).to_string_lossy().into_owned();
    let all = [
        ("GIT_DIR", own(".git")),
        ("GIT_WORK_TREE", own("")),
        ("GIT_INDEX_FILE", own(".git/index")),
        ("GIT_COMMON_DIR", own(".git")),
        ("GIT_OBJECT_DIRECTORY", own(".git/objects")),
        ("GIT_PREFIX", "src/".into()),
        ("GIT_NAMESPACE", "other".into()),
    ];
    for some in all.iter().map(std::slice::from_ref).chain([&all[..2], &all[..]]) {
        let o = p.hexcomb(&["--status"]).envs(some.iter().map(|v| (v.0, &v.1))).output().unwrap();
        let (good, text) = said(o);
        assert!(good, "{some:?}: {text}");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap(), plain, "{some:?}");
    }
}

#[test]
fn options_that_make_no_sense_are_explained() {
    let p = Place::new();
    assert_eq!(p.run(&["--version"]), (true, format!("hexcomb {}", env!("CARGO_PKG_VERSION"))));
    assert!(p.run(&["--help"]).1.contains("Usage: hexcomb [folder or file[:line]]"));
    for (args, says) in [
        (&["--nonsense"][..], "There is no option --nonsense"),
        (&["one", "two"], "one project at a time"),
        (&["--from"], "--from needs something after it"),
        (&["--agent", "sleeping"], "one of working, waiting, done or gone"),
        (&["--agent", "working", "--for", "ever"], "--for needs a number of minutes"),
        (&["--sent", "one"], "--sent needs numbers"),
        (&["--connect", "vim"], "--connect knows claude and codex"),
        (&["nobody.rs:3"], "There is nothing at"),
        (&["--status", "../home"], "This is not a Git project"),
        // Nobody could see it, so it doesn't begin.
        (&["."], "Hexcomb needs a terminal to run in"),
    ] {
        let (good, text) = p.run(args);
        assert!(!good && text.contains(says), "{args:?}: {good} {text}");
    }
}

#[test]
fn a_plugin_says_what_its_agent_does_and_takes_the_comments_once() {
    use hexcomb_app::notes::{Comment, Notes, agents};
    let p = Place::new();
    let (notes, project) = (p.top.join("notes"), p.top.join("project"));
    let known = || agents::all(&notes, 0).into_iter().map(|a| (a.who, a.state, a.why)).collect::<Vec<_>>();
    let say = |args: &[&str]| assert_eq!(p.run(args), (true, String::new()));
    say(&["--agent", "waiting", "--from", "Claude", "--session", "1", "--why", "it asks for permission", "--for", "10"]);
    assert_eq!(known(), [("Claude".into(), agents::State::Waiting, "it asks for permission".into())]);
    say(&["--agent", "done", "--from", "Claude", "--session", "1", "."]);
    assert_eq!(known(), [("Claude".into(), agents::State::Done, String::new())]);
    say(&["--agent", "gone", "--from", "Claude", "--session", "1"]);
    assert_eq!(known(), []);

    let mut n = Notes::open(&notes, &project.join(".git"));
    for (line, text) in [(3, "Why a number?"), (5, "Rename this")] {
        let (branch, path, code) = ("main".into(), "src/tree.rs".into(), "fn two(n: u8) {}".into());
        n.comment(Comment { id: 0, branch, path, old: false, line, code, row: String::new(), text: text.into(), time: 0, sent: false })
            .unwrap()
    }
    let s = json(&p, &["--status"]);
    assert_eq!(s["comments"], serde_json::json!([1, 2]));
    assert!(s["text"].as_str().unwrap().contains("Why a number?"));
    say(&["--sent", "1", "."]);
    let s = json(&p, &["--status"]);
    assert_eq!(s["comments"], serde_json::json!([2]));
    say(&["--sent", "2"]);
    assert_eq!(json(&p, &["--status"])["text"], "");
}

/// Whatever goes wrong in a hook must not get in the agent's way.
#[test]
fn a_hook_answers_or_stays_quiet_but_never_fails() {
    let p = Place::new();
    let hook = |event: &str| {
        let mut c = p.hexcomb(&["--hook", "--from", "Codex"]);
        let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(event.as_bytes()).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success(), "{event}");
        [o.stdout, o.stderr].map(|t| String::from_utf8(t).unwrap())
    };
    let event = |name: &str| {
        let folder = p.top.join("project");
        serde_json::json!({ "session_id": "1", "cwd": folder, "hook_event_name": name, "prompt": "Go on", "model": "x" }).to_string()
    };
    assert_eq!(hook(&event("SessionStart")), ["", ""]);
    assert_eq!(hook(&event("UserPromptSubmit")), ["", ""]);
    let [answer, _] = hook(&event("Stop"));
    assert!(serde_json::from_str::<serde_json::Value>(&answer).is_ok(), "{answer}");
    let [answer, trouble] = hook("not an event");
    assert!(answer.is_empty() && !trouble.is_empty());
}

// ---- In a terminal -------------------------------------------------------------------------------------------------------
/// The program in a terminal of its own, which remembers all that it was told to show.
#[cfg(unix)]
struct Window {
    child: std::process::Child,
    keys: std::fs::File,
    shown: Arc<Mutex<Vec<u8>>>,
}
#[cfg(unix)]
impl Window {
    #[allow(unsafe_code)]
    fn open(mut c: Command) -> Window {
        use std::os::{fd::FromRawFd, unix::process::CommandExt};
        let (mut ours, mut theirs) = (0, 0);
        let mut size = libc::winsize { ws_row: 40, ws_col: 150, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY: the system fills in two numbers that we own, and each of them becomes a file exactly once.
        let (ours, theirs) = unsafe {
            assert_eq!(libc::openpty(&mut ours, &mut theirs, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut size), 0);
            (std::fs::File::from_raw_fd(ours), std::fs::File::from_raw_fd(theirs))
        };
        c.stdin(theirs.try_clone().unwrap()).stdout(theirs.try_clone().unwrap()).stderr(theirs).env("TERM", "xterm-256color");
        // SAFETY: both are plain system calls, and the terminal is the program's standard input by then.
        unsafe {
            c.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = c.spawn().unwrap();
        // Our own copies have to go, or the end would never be seen.
        drop(c);
        let shown: Arc<Mutex<Vec<u8>>> = Arc::default();
        let (all, mut from, mut keys) = (shown.clone(), ours.try_clone().unwrap(), ours.try_clone().unwrap());
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut b) {
                // The question what kind of terminal this is.
                if b[..n].windows(3).any(|w| w == b"\x1b[c") {
                    let _ = keys.write_all(b"\x1b[?62;c");
                }
                all.lock().unwrap().extend(&b[..n])
            }
        });
        Window { child, keys: ours, shown }
    }
    /// The words on the screen so far, without what moves and colours them.
    fn text(&self) -> String {
        let all = String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned();
        let mut out = String::new();
        let mut rest = all.chars().peekable();
        while let Some(c) = rest.next() {
            if c != '\x1b' {
                out.push(c)
            } else if rest.next_if_eq(&'[').is_some() {
                while rest.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
        }
        out
    }
    fn until(&self, what: &str) {
        let t = Instant::now();
        while !self.text().contains(what) {
            assert!(t.elapsed() < Duration::from_secs(30), "waited too long for {what:?} in {:?}", self.text());
            std::thread::sleep(Duration::from_millis(20))
        }
    }
    /// Presses a key until it has an effect, because what comes too early is no answer.
    fn insist(&mut self, key: &str, what: &str) {
        let t = Instant::now();
        while !self.text().contains(what) {
            assert!(t.elapsed() < Duration::from_secs(30), "{key} leads to no {what:?} in {:?}", self.text());
            self.press(key);
            std::thread::sleep(Duration::from_millis(200))
        }
    }
    fn press(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap()
    }
    /// Waits for the program to end, and says what it left.
    fn end(mut self) -> (bool, String) {
        let t = Instant::now();
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                std::thread::sleep(Duration::from_millis(100));
                return (s.success(), String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned());
            }
            if t.elapsed() > Duration::from_secs(30) {
                let _ = self.child.kill();
                panic!("it doesn't end: {:?}", self.text())
            }
            std::thread::sleep(Duration::from_millis(20))
        }
    }
}

#[test]
#[cfg(unix)]
fn a_file_opens_at_its_line_and_the_terminal_is_given_back() {
    let p = Place::new();
    // From inside a folder, and the tab still shows the place in the project.
    let mut c = p.hexcomb(&["tree.rs:3"]);
    c.current_dir(p.top.join("project/src"));
    let mut w = Window::open(c);
    w.until("Trust project?");
    w.press("\r");
    w.until("fn two(n: u8) {}");
    w.until("3:1");
    w.press("\x11");
    let (good, all) = w.end();
    assert!(good);
    let (on, off) = (all.rfind("\x1b[?1049h").unwrap(), all.rfind("\x1b[?1049l").unwrap());
    assert!(on < off && all.rfind("\x1b[?1000l").unwrap() > on && all.rfind("\x1b[?25h").unwrap() > on, "{:?}", &all[all.len() - 200..]);
}

/// The keys could come from the terminal, but nobody would see what they do.
#[test]
#[cfg(unix)]
fn a_picture_that_goes_into_a_file_is_not_drawn() {
    let p = Place::new();
    let own = p.hexcomb(&[]);
    let mut c = Command::new("/bin/sh");
    c.env_clear().envs(own.get_envs().filter_map(|(k, v)| Some((k, v?)))).current_dir(own.get_current_dir().unwrap());
    c.args(["-c", "\"$0\" . >\"$HOME/picture\""]).arg(own.get_program());
    let (good, all) = Window::open(c).end();
    assert!(!good && all.contains("Hexcomb needs a terminal to run in"), "{all:?}");
    assert_eq!(std::fs::read(p.top.join("home/picture")).unwrap(), b"");
}

/// A script in the place of Claude. It notes what it was asked to do, and keeps the list of plugins as Claude does.
#[cfg(unix)]
fn claude(p: &Place) {
    use std::os::unix::fs::PermissionsExt;
    let script = "#!/bin/sh\necho \"$@\" >>\"$HOME/asked\"\ncase \"$1 $2\" in\n\
        'plugin install') echo '{\"enabledPlugins\":{\"hexcomb@hexcomb\":true}}' >\"$HOME/.claude/settings.json\" ;;\n\
        'plugin uninstall') echo '{\"enabledPlugins\":{}}' >\"$HOME/.claude/settings.json\" ;;\nesac\n";
    let home = p.top.join("home");
    put(&home, ".local/bin/claude", script);
    put(&home, ".claude/settings.json", "{}");
    std::fs::set_permissions(home.join(".local/bin/claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    // This computer may have the real Codex, and nobody here wants to talk to it.
    put(&p.top.join("notes"), "settings.json", "{\"asked\":[\"Codex\"]}");
}

#[test]
#[cfg(unix)]
fn the_installer_asks_once_and_the_plugin_can_be_taken_out_again() {
    let p = Place::new();
    claude(&p);
    let start = |args: &[&str]| {
        let mut c = p.hexcomb(args);
        c.env("PATH", "/usr/bin:/bin");
        c
    };
    let asked = || std::fs::read_to_string(p.top.join("home/asked")).unwrap_or_default();
    // Without anybody to answer, there is no question.
    assert_eq!(said(start(&["--offer"]).output().unwrap()), (true, String::new()));
    let mut w = Window::open(start(&["--offer"]));
    w.until("You use Claude. Add Hexcomb to it?");
    // Only y and n are answers, and what came before the question isn't one.
    w.press("x\r");
    w.until("Press y for yes or n for no:");
    std::thread::sleep(Duration::from_millis(600));
    w.press("q ");
    w.insist("y", "Hexcomb is in Claude now");
    assert!(w.end().0);
    assert!(asked().lines().any(|l| l.starts_with("plugin install hexcomb")), "{}", asked());
    let (good, all) = Window::open(start(&["--offer"])).end();
    assert!(good && !all.contains("Add Hexcomb"), "once is enough: {all:?}");

    assert!(said(start(&["--connect", "claude"]).output().unwrap()).1.contains("Hexcomb is in Claude already"));
    assert!(said(start(&["--disconnect", "claude"]).output().unwrap()).1.contains("Hexcomb is no longer in Claude"));
    let last: Vec<String> = asked().lines().rev().take(2).map(String::from).collect();
    assert_eq!(last, ["plugin marketplace remove hexcomb", "plugin uninstall hexcomb@hexcomb"]);
    assert_eq!(said(start(&["--disconnect", "claude"]).output().unwrap()), (true, String::new()), "nothing to take out is fine");
}

#[test]
#[cfg(unix)]
fn a_no_to_the_installer_changes_nothing() {
    let p = Place::new();
    claude(&p);
    let mut c = p.hexcomb(&["--offer"]);
    c.env("PATH", "/usr/bin:/bin");
    let mut w = Window::open(c);
    w.until("Press y for yes or n for no:");
    w.insist("n", "If you change your mind: hexcomb --connect");
    assert!(w.end().0 && !p.top.join("home/asked").exists());
}
