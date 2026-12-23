//! Whole pieces of work, from keys to results, in real Git repositories.
use hexcomb_app::{
    App, Area, Body, DiffLine, Effect, Left, Mode, Pane, ReviewRow, Tick,
    git::Repo,
    jobs::{Bench, Runner},
    keys::{Cmd, Key, Keymap, Press, Terminal},
    menu,
};
use hexcomb_tui::draw;
use ratatui::{Terminal as Screen, backend::TestBackend};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::channel,
    },
    time::{Duration, Instant},
};

const ARROWS: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A project, a place for Hexcomb's notes, and the app working on them. Removed when the test ends.
struct Desk {
    top: PathBuf,
    home: PathBuf,
    app: App,
    bench: Bench,
}
impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.top);
    }
}

const TREE: &str = "use std::fs;\n\nfn one() {\n    plant(1);\n}\n\nfn two() {\n    plant(2);\n}\n\nfn three() {\n    plant(3);\n}\n";

impl Desk {
    /// `main` plus two agents in folders of their own. The first one changed two places in one file and added another.
    fn new() -> Desk {
        static N: AtomicU32 = AtomicU32::new(0);
        let top = std::env::temp_dir().join(format!("hexcomb-flow-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let home = top.join("project");
        fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        let top = home.parent().unwrap().to_path_buf();
        git(&home, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Test"), ("user.email", "t@example.com"), ("commit.gpgsign", "false")] {
            git(&home, &["config", k, v]);
        }
        put(&home, "src/tree.rs", TREE);
        put(&home, "README.md", "# Trees\n");
        put(&home, ".gitignore", "/build\n");
        put(&home, "build/x", "x");
        save(&home, "Start");
        for (name, branch) in [("a", "agent/a"), ("b", "agent/b")] {
            git(&home, &["worktree", "add", "-q", "-b", branch, top.join(name).to_str().unwrap()]);
        }
        put(&top.join("a"), "src/tree.rs", &TREE.replace("plant(1)", "plant(10)").replace("plant(3)", "plant(30)"));
        put(&top.join("a"), "src/new.rs", "fn new() {}\n");
        save(&top.join("a"), "Plant more");
        put(&top.join("b"), "README.md", "# Many trees\n");
        put(&home, "log.txt", "one\n");
        save(&home, "Add a log");
        Desk::open(top, home, true)
    }
    fn open(top: PathBuf, home: PathBuf, trust: bool) -> Desk {
        let repo = Repo::open(&home).unwrap();
        let mut app = App::new(
            home.clone(),
            Some(repo.clone()),
            Some(top.join("notes")),
            Terminal { every_key: true, ..Terminal::default() },
            Keymap::default(),
        );
        app.size = (200, 56);
        let mut d = Desk { bench: Bench::new(home.clone(), Some(repo)), top, home, app };
        if trust && d.app.dialog.is_some() {
            d.keys("Enter")
        }
        d.settle();
        d
    }
    fn agent(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }
    fn settle(&mut self) {
        loop {
            if self.app.jobs.is_empty() {
                if self.app.next_tick() > Instant::now() {
                    return;
                }
                self.app.tick();
                if self.app.jobs.is_empty() {
                    return;
                }
            }
            for j in std::mem::take(&mut self.app.jobs) {
                let out = Mutex::new(vec![]);
                self.bench.run(j, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
                out.into_inner().unwrap().into_iter().for_each(|e| self.app.take(e))
            }
        }
    }
    fn press(&mut self, p: Press) {
        self.app.press(p);
        self.settle()
    }
    /// Presses keys written as in the menus, separated by spaces.
    fn keys(&mut self, all: &str) {
        for k in all.split(' ') {
            self.press(Press::parse(k).unwrap_or_else(|| panic!("no key called {k}")))
        }
    }
    fn write(&mut self, t: &str) {
        for c in t.chars() {
            self.press(Key::Char(c).into())
        }
    }
    /// Looks for changes made outside, without waiting for the clock.
    fn look(&mut self) {
        self.app.run(Cmd::Reload);
        self.app.tick();
        self.settle()
    }
    fn left(&self, branch: &str) -> usize {
        let w = self.app.review.works.iter().find(|w| w.branch == branch).unwrap_or_else(|| panic!("no work on {branch}"));
        self.app.work_todo(w).1
    }
    fn choose_work(&mut self, branch: &str) {
        self.app.go(Pane::Review);
        let i = self
            .app
            .review
            .rows
            .iter()
            .position(|r| matches!(r, ReviewRow::Work(w) if self.app.review.works[*w].branch == branch))
            .unwrap();
        self.app.review.list.sel = i
    }
    fn note(&self) -> &str {
        self.app.note.as_deref().unwrap_or("")
    }
    fn asked(&self) -> String {
        self.app.dialog.as_ref().map_or(String::new(), |d| format!("{}\n{}", d.title, d.body.join("\n")))
    }
    fn screen(&mut self) -> String {
        let (w, h) = self.app.size;
        let mut s = Screen::new(TestBackend::new(w, h)).unwrap();
        s.draw(|f| draw(f, &mut self.app)).unwrap();
        let b = s.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }
}
fn put(d: &Path, path: &str, text: &str) {
    let p = d.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap()
}
fn save(d: &Path, message: &str) {
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", message]);
}

// ---- Moving around -----------------------------------------------------------------------------------------------------

#[test]
fn navigation_points_then_enters_or_cancels() {
    for nav in ["Ctrl+N", "F6"] {
        let mut d = Desk::new();
        d.app.go(Pane::Log);
        d.keys(nav);
        d.keys("Up");
        assert!(matches!(d.app.mode, Mode::Nav { at: Pane::Editor }) && d.app.focus == Pane::Log);
        d.keys("Esc");
        assert!(matches!(d.app.mode, Mode::Work) && d.app.focus == Pane::Log);
        d.keys(nav);
        d.keys("Up Left Enter");
        assert_eq!(d.app.focus.area(), Area::Left);
        d.keys(nav);
        d.keys("9");
        assert_eq!(d.app.focus, Pane::Log);
        d.keys(nav);
        d.keys(nav);
        assert!(matches!(d.app.mode, Mode::Work));
    }
}

#[test]
fn every_menu_key_opens_it_and_right_goes_all_the_way_round() {
    let mut d = Desk::new();
    for open in ["Ctrl+M", "F10", "Alt+\\"] {
        d.keys(open);
        assert!(matches!(d.app.mode, Mode::Menu { .. }));
        d.keys("Esc");
        assert!(matches!(d.app.mode, Mode::Work));
    }
    d.keys("Ctrl+N m");
    let mut seen = vec![];
    for _ in 0..menu::MENUS.len() {
        let Mode::Menu { root: hexcomb_app::Root::Bar(i), .. } = d.app.mode else { panic!() };
        seen.push(i);
        d.keys("Right")
    }
    assert_eq!(seen, (0..menu::MENUS.len()).collect::<Vec<_>>());
    d.keys("Esc Ctrl+M Right Right Down Right");
    assert!(d.screen().contains("Review"));
    d.keys("Enter");
    assert_eq!(d.app.focus, Pane::Project);
}

#[test]
fn arrows_reach_every_window_from_every_other_at_every_size() {
    let mut d = Desk::new();
    for left in [Left::Project, Left::Review, Left::Commit] {
        for w in (40..=260).step_by(20) {
            for h in (12..=80).step_by(9) {
                for from in Pane::ALL {
                    if from.left().is_some_and(|l| l != left) {
                        continue;
                    }
                    d.app.left = Some(left);
                    d.app.last_left = left;
                    d.app.size = (w, h);
                    let (mut seen, mut todo) = (HashSet::from([from]), vec![from]);
                    while let Some(p) = todo.pop() {
                        for k in ARROWS {
                            d.app.mode = Mode::Nav { at: p };
                            d.app.press(k.into());
                            let Mode::Nav { at } = d.app.mode else { panic!() };
                            assert!(d.app.layout().iter().any(|x| x.0 == at), "{at:?} is hidden at {w}x{h}");
                            if seen.insert(at) {
                                todo.push(at)
                            }
                        }
                    }
                    assert_eq!(seen.len(), if left == Left::Commit { 7 } else { 6 }, "from {from:?} at {w}x{h} only {seen:?}");
                }
            }
        }
    }
}

#[test]
fn escape_always_leads_out() {
    for p in Pane::ALL {
        let mut d = Desk::new();
        d.app.go(p);
        d.app.max = Some(p.area());
        if p != Pane::Editor && p != Pane::Message {
            d.app.find = "x".into()
        }
        let mut n = 0;
        while !matches!(d.app.mode, Mode::Nav { .. }) {
            d.keys("Esc");
            n += 1;
            assert!(n <= 4, "stuck in {p:?}")
        }
    }
}

#[test]
fn every_action_can_be_found_by_name() {
    let mut d = Desk::new();
    for (_, c) in menu::actions() {
        d.keys("Ctrl+N a");
        d.write(c.name());
        let Mode::Pick { hits, .. } = &d.app.mode else { panic!() };
        assert_eq!(menu::actions()[hits[0]].1, c, "{}", c.name());
        d.keys("Esc")
    }
}

#[test]
fn everything_works_with_only_the_keys_an_old_mac_terminal_can_send() {
    // From review to merge, without one key that such a terminal would swallow.
    let mut d = Desk::new();
    d.app.term = Terminal { every_key: false, mac: true, zellij: false };
    let t = d.app.term.clone();
    let go = |d: &mut Desk, keys: &str| {
        for k in keys.split(' ') {
            assert!(t.passes(Press::parse(k).unwrap()), "{k} would not arrive");
            d.keys(k)
        }
    };
    d.choose_work("agent/a");
    go(&mut d, "F8 Space Space Space");
    assert_eq!(d.left("agent/a"), 0);
    d.choose_work("agent/a");
    go(&mut d, "Shift+F10 Up Enter");
    assert!(d.asked().starts_with("Merge agent/a into main?"), "{}", d.asked());
    go(&mut d, "Enter");
    assert!(d.note().contains("Merged"), "{}", d.note());
    go(&mut d, "Ctrl+N 1");
    assert_eq!(d.app.focus, Pane::Project);
    go(&mut d, "Ctrl+N m Right Down Esc Ctrl+N / Esc Ctrl+N f Esc Ctrl+N 0");
    assert_eq!(d.app.focus, Pane::Commit);
}

// ---- Reviewing ---------------------------------------------------------------------------------------------------------

#[test]
fn review_goes_change_by_change_and_only_edits_come_back() {
    let mut d = Desk::new();
    assert_eq!((d.app.focus, d.left("agent/a"), d.left("agent/b"), d.left("main")), (Pane::Review, 3, 1, 0));
    d.choose_work("agent/a");
    d.keys("F8");
    assert_eq!(d.app.tab().unwrap().path, "src/new.rs");
    d.keys("Space");
    assert_eq!(d.app.tab().unwrap().path, "src/tree.rs");
    d.keys("Space Space");
    assert_eq!(d.left("agent/a"), 0);
    assert!(d.app.tab().unwrap().path.contains("README"), "goes on to the next work");
    // The agent moves everything down and changes one of the two places again.
    put(&d.agent("a"), "src/tree.rs", &format!("// Trees\n{}", TREE.replace("plant(1)", "plant(10)").replace("plant(3)", "plant(31)")));
    d.look();
    assert_eq!(d.left("agent/a"), 2, "the new first line and the edited place, but not the one that only moved");
    // Marks survive closing Hexcomb.
    let (top, home) = (d.top.clone(), d.home.clone());
    let again = Desk::open(top, home, false);
    assert!(again.app.dialog.is_none(), "trust is remembered");
    assert_eq!(again.left("agent/a"), 2);
    std::mem::forget(again)
}

#[test]
fn an_open_comparison_follows_the_agent() {
    let mut d = Desk::new();
    d.choose_work("agent/b");
    d.keys("Right Down Enter");
    let text = |d: &Desk| d.app.tab().unwrap().diff().unwrap().data.new.raw().to_string();
    assert_eq!(text(&d), "# Many trees\n");
    put(&d.agent("b"), "README.md", "# Very many trees\n");
    d.look();
    assert_eq!(text(&d), "# Very many trees\n");
}

#[test]
fn comments_stay_with_their_line_and_reach_the_agent() {
    let mut d = Desk::new();
    d.choose_work("agent/a");
    d.keys("Right Down Down Enter");
    d.keys("c");
    d.write("Why ten?");
    d.keys("Ctrl+J");
    d.write("Say so.");
    d.keys("Enter");
    let notes = |d: &Desk| {
        d.app
            .tab()
            .unwrap()
            .diff()
            .unwrap()
            .lines
            .iter()
            .filter_map(|l| if let DiffLine::Note { text, .. } = l { Some(text.clone()) } else { None })
            .collect::<Vec<_>>()
    };
    assert_eq!(notes(&d), ["Why ten?", "Say so."]);
    assert!(d.screen().contains("Why ten?"));
    put(&d.agent("a"), "src/tree.rs", &format!("//\n//\n{}", TREE.replace("plant(1)", "plant(10)")));
    d.look();
    assert_eq!(notes(&d).len(), 2);
    put(&d.agent("a"), "src/tree.rs", "empty now\n");
    d.look();
    assert!(notes(&d)[0].contains("Why ten?") && notes(&d).join(" ").contains("about a line that is gone"), "{:?}", notes(&d));
    d.app.run(Cmd::CopyComments);
    let Some(Effect::Copy(t)) = d.app.effects.pop() else { panic!() };
    assert!(t.contains("`agent/a`") && t.contains("Why ten?\nSay so.") && t.contains("src/tree.rs, line"), "{t}");
    d.app.run(Cmd::ClearComments);
    d.keys("Esc");
    assert!(!notes(&d).is_empty(), "Esc changes nothing");
    d.app.run(Cmd::ClearComments);
    d.keys("Left Enter");
    assert!(notes(&d).is_empty());
}

#[test]
fn merging_warns_first_and_refuses_conflicts() {
    let mut d = Desk::new();
    let main = |d: &Desk| git(&d.home, &["rev-parse", "main"]);
    let before = main(&d);
    d.choose_work("agent/b");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    assert!(d.note().contains("nothing committed yet"), "{}", d.note());
    save(&d.agent("b"), "Rename");
    put(&d.home, "README.md", "# Other\n");
    save(&d.home, "Clash");
    d.look();
    let before2 = main(&d);
    assert_ne!(before, before2);
    d.choose_work("agent/b");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    assert!(d.asked().contains("conflicts with main") && d.asked().contains("README.md"));
    d.keys("Enter");
    assert_eq!(main(&d), before2);
    put(&d.agent("a"), "loose.txt", "x");
    d.look();
    d.choose_work("agent/a");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    let q = d.asked();
    assert!(q.contains("4 changes are not reviewed") && q.contains("1 file is not committed"), "{q}");
    d.keys("Enter");
    assert_eq!(main(&d), before2, "with warnings, a quick Enter cancels");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    d.keys("Left Enter");
    assert_ne!(main(&d), before2);
    assert!(d.home.join("src/new.rs").exists() && !d.home.join("loose.txt").exists());
}

// ---- Editing and committing --------------------------------------------------------------------------------------------

#[test]
fn edit_save_and_never_lose_someone_elses_change() {
    let mut d = Desk::new();
    d.keys("Ctrl+Shift+N");
    d.write("tree:4");
    d.keys("Enter");
    assert_eq!(d.app.focus, Pane::Editor);
    d.keys("End");
    d.write(" // hi");
    assert!(d.app.tab().unwrap().dirty() && d.screen().contains("tree.rs ●"));
    d.keys("Ctrl+S");
    let p = d.home.join("src/tree.rs");
    assert!(fs::read_to_string(&p).unwrap().contains("plant(1); // hi\n"));
    assert!(!d.app.tab().unwrap().dirty());
    fs::write(&p, "agent was here\n").unwrap();
    d.look();
    let line = |d: &Desk| {
        let Body::File(f) = &d.app.tab().unwrap().body else { panic!() };
        f.buffer.lines()[0].clone()
    };
    assert_eq!(line(&d), "agent was here", "unedited files follow the disk");
    d.keys("Ctrl+Home");
    d.write("X");
    fs::write(&p, "agent again\n").unwrap();
    d.look();
    assert_eq!(line(&d), "Xagent was here", "edits are never replaced");
    d.keys("Ctrl+S");
    assert!(d.asked().contains("changed on disk"));
    d.keys("Enter");
    assert_eq!(fs::read_to_string(&p).unwrap(), "agent again\n", "a quick Enter cancels");
    d.keys("Ctrl+Q");
    assert!(d.asked().contains("Save your changes?") && !d.app.quit);
    d.keys("Esc Ctrl+S Left Left Enter");
    assert!(fs::read_to_string(&p).unwrap().starts_with("Xagent"));
    d.keys("Ctrl+Q");
    assert!(d.app.quit);
}

#[test]
fn commit_one_change_out_of_two() {
    let mut d = Desk::new();
    put(&d.home, "src/tree.rs", &TREE.replace("plant(1)", "plant(7)").replace("plant(3)", "plant(9)"));
    put(&d.home, "other.txt", "x\n");
    d.look();
    d.keys("Ctrl+K Down Enter Space");
    assert_eq!(d.app.tab().unwrap().path, "src/tree.rs");
    let i = d.app.commit.rows.iter().position(|r| r.leaf && r.label == "tree.rs").unwrap();
    assert_eq!(d.app.tick_of(&d.app.commit.rows[i].files), Tick::Part);
    d.app.go(Pane::Commit);
    d.keys("Tab");
    d.write("Plant seven");
    d.keys("Tab Tab Enter");
    assert_eq!(d.note(), "Committed", "{}", d.asked());
    assert_eq!(git(&d.home, &["show", "--format=%s", "--numstat"]), "Plant seven\n\n1\t1\tsrc/tree.rs\n");
    assert!(git(&d.home, &["show", "HEAD:src/tree.rs"]).contains("plant(7)"));
    assert!(fs::read_to_string(d.home.join("src/tree.rs")).unwrap().contains("plant(9)"), "the other change is still in the folder");
    assert_eq!(d.app.commit_at(0).unwrap().subject, "Plant seven", "the log shows it at once");
}

#[test]
fn your_own_commit_comes_first_when_an_agent_commits_in_the_same_second() {
    let mut d = Desk::new();
    let same = format!("@{} +0000", git(&d.home, &["show", "-s", "--format=%ct", "main"]).trim());
    let amend = ["commit", "-q", "--amend", "--no-edit"];
    assert!(Command::new("git").arg("-C").arg(d.agent("a")).args(amend).env("GIT_COMMITTER_DATE", same).status().unwrap().success());
    assert_eq!(git(&d.home, &["show", "-s", "--format=%ct", "main"]), git(&d.home, &["show", "-s", "--format=%ct", "agent/a"]));
    d.look();
    assert_eq!(d.app.commit_at(0).unwrap().subject, "Add a log");
    assert_eq!(d.app.commit_at(1).unwrap().subject, "Plant more");
}

#[cfg(unix)]
#[test]
fn a_failing_hook_keeps_the_message() {
    let mut d = Desk::new();
    put(&d.home, ".git/hooks/pre-commit", "#!/bin/sh\necho 'Tests failed' >&2\nexit 1\n");
    fs::set_permissions(d.home.join(".git/hooks/pre-commit"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    put(&d.home, "x.txt", "x");
    d.look();
    d.keys("Ctrl+K Space Tab");
    d.write("Try");
    d.keys("Ctrl+Enter");
    assert!(d.asked().contains("Tests failed"), "{} {}", d.asked(), d.note());
    assert_eq!(d.app.commit.message.text(), "Try");
    d.keys("Enter Ctrl+Q");
    let (top, home) = (d.top.clone(), d.home.clone());
    let again = Desk::open(top, home, false);
    assert_eq!(again.app.commit.message.text(), "Try", "an unused message is kept for next time");
    std::mem::forget(again)
}

#[test]
fn rolling_back_keeps_a_copy() {
    let mut d = Desk::new();
    put(&d.home, "README.md", "precious\n");
    put(&d.home, "new.txt", "also precious\n");
    d.look();
    d.app.go(Pane::Commit);
    for _ in 0..2 {
        d.app.commit.list.sel = 0;
        d.app.run(Cmd::Rollback);
        d.keys("Enter");
        assert_eq!(d.app.commit.status.len(), 2, "a quick Enter cancels")
    }
    for _ in 0..2 {
        d.app.commit.list.sel = 0;
        d.app.run(Cmd::Rollback);
        d.keys("Left Enter")
    }
    assert_eq!(fs::read_to_string(d.home.join("README.md")).unwrap(), "# Trees\n");
    assert!(!d.home.join("new.txt").exists());
    fn all(p: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            if e.path().is_dir() { all(&e.path(), out) } else { out.push(fs::read_to_string(e.path()).unwrap()) }
        }
    }
    let mut kept = vec![];
    all(&d.top.join("notes/rolled-back"), &mut kept);
    kept.sort();
    assert_eq!(kept, ["also precious\n", "precious\n"]);
}

// ---- Finding things ----------------------------------------------------------------------------------------------------

#[test]
fn find_in_files_and_in_history() {
    let mut d = Desk::new();
    d.keys("Ctrl+Shift+F");
    d.write("plant(2");
    assert_eq!(d.app.finder.hits.len(), 1);
    assert!(d.screen().contains("1 match in 1 file"));
    d.keys("Enter");
    let Body::File(f) = &d.app.tab().unwrap().body else { panic!() };
    assert_eq!(f.buffer.caret.line, 7);
    d.app.go(Pane::Log);
    let all = d.app.log.graph.len();
    assert_eq!(all, 3);
    d.keys("Ctrl+F");
    d.write("plant more");
    d.keys("Enter");
    assert_eq!(d.app.log.graph.len(), 1);
    assert!(d.screen().contains("Text: plant more"));
    let id = d.app.selected_commit().unwrap().id.to_string();
    d.app.run(Cmd::FilterClear);
    assert_eq!(
        (d.app.log.graph.len(), d.app.selected_commit().unwrap().id.to_string()),
        (all, id.clone()),
        "the same commit stays selected"
    );
    d.keys("Ctrl+F");
    d.write(&id[..8]);
    d.keys("Enter");
    assert_eq!(d.app.log.graph.len(), 1, "commit ids work too");
    d.app.run(Cmd::FilterClear);
    d.app.run(Cmd::FilterPath);
    d.write("log.txt");
    d.keys("Enter");
    assert_eq!(d.app.log.graph.len(), 1);
    d.app.run(Cmd::FilterClear);
    d.keys("Home");
    d.write("start");
    assert_eq!(d.app.selected_commit().unwrap().subject, "Start");
}

#[test]
fn from_a_commit_to_its_differences_with_enter_alone() {
    let mut d = Desk::new();
    d.app.go(Pane::Log);
    d.write("Plant more");
    d.keys("Enter");
    assert_eq!(d.app.focus, Pane::Files);
    assert_eq!(d.app.file_rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["src", "new.rs", "tree.rs"]);
    d.keys("Down Enter");
    assert!(d.app.tab().unwrap().title.starts_with("tree.rs ("));
    d.keys("F7");
    assert!(d.screen().contains("plant(30)"));
    d.keys("u");
    assert!(d.app.tab().unwrap().diff().unwrap().unified);
    d.screen();
    d.keys("F4");
    assert!(d.app.tab().unwrap().file().is_some());
}

#[test]
fn branches_can_be_made_and_switched() {
    let mut d = Desk::new();
    d.app.go(Pane::Log);
    d.app.run(Cmd::NewBranch);
    d.write("try/this");
    d.keys("Enter");
    assert_eq!(d.app.log.head.branch.as_deref(), Some("try/this"), "{}", d.asked());
    d.app.run(Cmd::Branches);
    d.write("main");
    d.keys("Enter");
    assert_eq!(d.app.log.head.branch.as_deref(), Some("main"));
    d.app.run(Cmd::NewBranch);
    d.write("bad..name");
    d.keys("Enter");
    assert!(d.asked().contains("can't be used"));
    d.keys("Esc");
    d.app.run(Cmd::Branches);
    d.write("agent/a");
    d.keys("Enter");
    assert!(d.asked().contains("Could not switch"), "a branch in use elsewhere: {}", d.asked());
}

// ---- Safety ------------------------------------------------------------------------------------------------------------

#[test]
fn a_new_project_is_not_trusted_until_the_user_says_so() {
    let d = Desk::new();
    let (top, home) = (d.top.clone(), d.home.clone());
    fs::remove_dir_all(top.join("notes")).unwrap();
    let mut s = Desk::open(top, home.clone(), false);
    assert!(s.asked().starts_with("Trust project?"));
    s.keys("Right Enter");
    assert!(!s.app.trusted() && s.screen().contains("Safe mode"));
    assert_eq!(s.left("agent/a"), 3, "reading still works");
    put(&home, "x", "x");
    s.look();
    s.keys("Ctrl+K Space");
    assert!(s.asked().starts_with("Trust project?"), "changes ask first");
    s.keys("Enter");
    assert!(!s.app.trusted(), "a quick Enter does not give trust away");
    s.keys("Space");
    assert_eq!(git(&home, &["diff", "--cached", "--name-only"]), "");
    s.keys("Left Enter");
    assert!(s.app.trusted());
    s.keys("Space");
    assert_eq!(git(&home, &["diff", "--cached", "--name-only"]), "x\n");
    std::mem::forget(s)
}

#[test]
fn text_from_files_and_commits_cannot_control_the_terminal() {
    let mut d = Desk::new();
    let evil = "\x1b[2J\x1b]0;owned\x07\u{202e}";
    put(&d.home, "evil.txt", &format!("{evil}\nx\n"));
    git(&d.home, &["add", "-A"]);
    git(&d.home, &["commit", "-qm", &format!("msg {evil}"), "--author", &format!("A{evil} <a@b>")]);
    d.look();
    d.app.open_file("evil.txt", None);
    let bad = |t: String| assert!(!t.chars().any(|c| (c.is_control() && c != '\n') || c == '\u{202e}'));
    bad(d.screen());
    d.app.go(Pane::Log);
    d.keys("Home Enter Enter");
    bad(d.screen());
    d.keys("Ctrl+Shift+F");
    d.write("owned");
    assert_eq!(d.app.finder.hits.len(), 1);
    bad(d.screen());
}

/// Presses tens of thousands of keys in no sensible order, at changing sizes, and draws after each one.
fn random_keys(part: u64, trust: bool) {
    let mut d = Desk::new();
    if !trust {
        let (top, home) = (d.top.clone(), d.home.clone());
        fs::remove_dir_all(top.join("notes")).unwrap();
        d = {
            std::mem::forget(d);
            Desk::open(top, home, false)
        };
        d.keys("Right Enter")
    }
    let mut seed = 0x9e37_79b9 * (part + 1);
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let keys = [
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Enter,
        Key::Enter,
        Key::Esc,
        Key::Tab,
        Key::Backspace,
        Key::Delete,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
        Key::F(1),
        Key::F(4),
        Key::F(6),
        Key::F(7),
        Key::F(8),
        Key::F(10),
        Key::F(12),
    ];
    let chars: Vec<char> = "abcefikmnpuwxyz/?+-0129 .é漢".chars().collect();
    let refs = git(&d.home, &["for-each-ref"]);
    'all: for _ in 0..12 {
        let (w, h) = if next(3) == 0 { (45, 16) } else { (240, 70) };
        d.app.size = (next(w) as u16 + 1, next(h) as u16 + 1);
        let mut s = Screen::new(TestBackend::new(d.app.size.0, d.app.size.1)).unwrap();
        for _ in 0..350 {
            let key = if next(3) == 0 { Key::Char(chars[next(chars.len())]) } else { keys[next(keys.len())] };
            let p = Press { key, ctrl: next(7) == 0, alt: next(12) == 0, shift: next(6) == 0 };
            if p.ctrl && key == Key::Char('s') {
                continue;
            }
            d.press(p);
            // The keys may find the way to give trust. Up to that moment, nothing may have changed.
            if !trust && d.app.trusted() {
                break 'all;
            }
            if next(40) == 0 {
                d.app.paste("two\nlines\t漢")
            }
            d.app.quit = false;
            s.draw(|f| draw(f, &mut d.app)).unwrap();
        }
    }
    if !trust {
        assert_eq!(
            (git(&d.home, &["for-each-ref"]), git(&d.home, &["diff", "--cached", "--name-only"])),
            (refs, String::new()),
            "safe mode must never change the repository"
        );
    }
}
#[test]
fn random_keys_never_break_it_1() {
    random_keys(1, true)
}
#[test]
fn random_keys_never_break_it_2() {
    random_keys(2, true)
}
#[test]
fn random_keys_never_break_it_3() {
    random_keys(3, true)
}
#[test]
fn random_keys_never_break_it_4() {
    random_keys(4, true)
}
#[test]
fn random_keys_in_safe_mode_change_nothing_1() {
    random_keys(5, false)
}
#[test]
fn random_keys_in_safe_mode_change_nothing_2() {
    random_keys(6, false)
}

/// A longer search for trouble, worth running after changes to drawing or keys:
/// `cargo test -p hexcomb-tui --test flows -- --ignored`
#[test]
#[ignore = "takes a minute or so"]
fn random_keys_for_much_longer() {
    std::thread::scope(|s| {
        for t in 0..6 {
            s.spawn(move || (0..5).for_each(|n| random_keys(100 + t * 10 + n, n % 2 == 0)));
        }
    });
}

/// The same app with its real threads, where answers arrive in any order.
#[test]
fn threads_deliver_everything_and_stop_when_asked() {
    let d = Desk::new();
    let repo = Repo::open(&d.home).unwrap();
    let mut app = App::new(d.home.clone(), Some(repo.clone()), Some(d.top.join("notes")), Terminal::default(), Keymap::default());
    app.size = (200, 56);
    let (tx, rx) = channel();
    let runner = Runner::new(d.home.clone(), Some(repo), move |e| drop(tx.send(e)));
    let started = Instant::now();
    let mut n = 0;
    let done = |a: &App| {
        a.log.loaded
            && a.log.history.complete
            && a.review.loaded
            && a.commit.loaded
            && a.names_ready
            && a.tabs.iter().any(|t| t.diff().is_some_and(|d| d.ready && !d.new_colours.line(0).is_empty()))
            && !a.finder.hits.is_empty()
            && !a.finder.busy
    };
    while !done(&app) {
        assert!(started.elapsed() < Duration::from_secs(30), "something never arrived");
        for j in app.jobs.drain(..) {
            runner.submit(j)
        }
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(100)) {
            app.take(e)
        }
        if app.review.loaded && n == 0 {
            n = 1;
            app.run(Cmd::NextToReview);
            app.run(Cmd::FindInFiles);
            for c in "plant".chars() {
                app.press(Key::Char(c).into())
            }
        }
    }
    drop(runner);
    while let Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(Duration::from_millis(50)) {
        assert!(started.elapsed() < Duration::from_secs(40), "threads must stop")
    }
}
