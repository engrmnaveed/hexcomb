//! The program itself, with its options, as people and plugins start it.
#[path = "../../hexcomb-tui/tests/desk/mod.rs"]
mod desk;
use desk::{Folder, init, put, save};

use std::{
    process::{Command, Output},
    sync::Arc,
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
        said(self.hexcomb(args).output().unwrap())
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
