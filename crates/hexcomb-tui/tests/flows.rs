//! Whole pieces of work, from keys and clicks to results, in real Git repositories.
use hexcomb_app::{
    App, Area, Body, DiffLine, Edge, Effect, Left, MergeLine, MergeView, Mode, Mouse, NONE, Pane, ReviewRow, Root, Spot, Target, Tick,
    beside,
    diff::Side,
    git::Repo,
    jobs::{Bench, Event, Runner},
    keys::{Cmd, Key, Keymap, Press, Terminal},
    menu,
};
use hexcomb_tui::{State, draw};
use ratatui::{Terminal as Screen, backend::TestBackend};
use std::{
    cell::Cell,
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
        let home = hexcomb_app::git::real(&home).unwrap();
        let top = home.parent().unwrap().to_path_buf();
        git(&home, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Test"), ("user.email", "t@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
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
        let mut d = Desk { bench: Bench::new(home.clone(), Some(repo), app.grammars.clone(), app.toolbox.clone()), top, home, app };
        if trust && d.app.dialog.is_some() {
            d.keys("Enter")
        }
        d.settle();
        d
    }
    fn agent(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }
    /// Hexcomb started by an agent's program, in that agent's folder. It shares the notes, but the project stays `of`'s to remove.
    fn beside(of: &Desk, name: &str, who: Option<&str>) -> Desk {
        let mut d = Desk::open(of.top.clone(), of.agent(name), true);
        let (home, repo) = (d.home.clone(), Repo::open(&d.home).unwrap());
        d.app =
            App::new(home, Some(repo), Some(of.top.join("notes")), Terminal { every_key: true, ..Terminal::default() }, Keymap::default());
        d.app.size = (200, 56);
        d.app.start_with_review(who);
        d.settle();
        d.top = of.top.join("nothing to remove");
        d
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
// ---- The mouse ---------------------------------------------------------------------------------------------------------
impl Desk {
    /// Where something is on screen right now.
    fn find(&mut self, t: Target) -> hexcomb_app::Rect {
        self.screen();
        self.app.pointer.place(t).unwrap_or_else(|| panic!("{t:?} is not on screen"))
    }
    fn mouse(&mut self, m: Mouse, x: u16, y: u16) {
        self.app.mouse(m, x, y, false);
        self.settle()
    }
    fn click(&mut self, t: Target) {
        let r = self.find(t);
        self.mouse(Mouse::Press, r.x, r.y);
        self.mouse(Mouse::Release, r.x, r.y)
    }
    /// Background work waits until after the second click, so a busy computer can't pull the two apart.
    fn twice(&mut self, t: Target) {
        for _ in 0..2 {
            let r = self.find(t);
            self.app.mouse(Mouse::Press, r.x, r.y, false);
            self.app.mouse(Mouse::Release, r.x, r.y, false)
        }
        self.settle()
    }
    fn button(&mut self, name: &str) {
        let i = self.app.dialog.as_ref().unwrap().buttons.iter().position(|b| b.0 == name).unwrap_or_else(|| panic!("no button {name}"));
        self.click(Target::Button(i))
    }
    /// Chooses an item in the open menu.
    fn item(&mut self, c: Cmd) {
        let Mode::Menu { root, path } = &self.app.mode else { panic!("no menu is open") };
        let i = menu::level(root.items(), path).iter().position(|i| matches!(i, menu::Item::Run(x) if *x == c)).unwrap();
        let depth = path.len();
        self.click(Target::Item(depth, i))
    }
    fn work_row(&self, branch: &str) -> usize {
        let r = &self.app.review;
        r.rows.iter().position(|x| matches!(x, ReviewRow::Work(w) if r.works[*w].branch == branch)).unwrap()
    }
    fn text_at(&mut self, r: hexcomb_app::Rect) -> String {
        self.screen().lines().nth(r.y as usize).unwrap().chars().skip(r.x as usize).take(r.w as usize).collect()
    }
}

#[test]
fn review_and_merge_with_the_mouse_alone() {
    let mut d = Desk::new();
    d.click(Target::Icon(Pane::Project));
    d.click(Target::Icon(Pane::Review));
    assert_eq!(d.app.focus, Pane::Review);
    let row = d.work_row("agent/a");
    if !d.app.review.open.contains("agent/a") {
        d.click(Target::Fold(Pane::Review, row))
    }
    let left = d.left("agent/a");
    assert_eq!(left, 3);
    for file in ["src/new.rs", "src/tree.rs"] {
        let i = d
            .app
            .review
            .rows
            .iter()
            .position(|r| matches!(r, ReviewRow::File(w, f) if d.app.review.works[*w].branch == "agent/a" && d.app.review.works[*w].files[*f].0.path == file))
            .unwrap();
        d.twice(Target::Row(Pane::Review, i));
        let t = d.app.tab().unwrap();
        assert_eq!(t.path, file);
        let mut seen = HashSet::new();
        let lines: Vec<usize> = (t.diff().unwrap().lines.iter().enumerate())
            .filter_map(|(k, l)| matches!(l, DiffLine::Code(r) if r.change.is_some_and(|c| seen.insert(c))).then_some(k))
            .collect();
        for k in lines {
            let before = d.left("agent/a");
            d.click(Target::Mark(k));
            assert_eq!(d.left("agent/a"), before - 1);
            assert_eq!((d.app.tab().unwrap().path.as_str(), d.app.tab().unwrap().diff().unwrap().sel), (file, k), "the view stays put");
        }
    }
    assert_eq!(d.left("agent/a"), 0);
    let row = d.work_row("agent/a");
    let r = d.find(Target::Row(Pane::Review, row));
    d.mouse(Mouse::Menu, r.x + 9, r.y);
    d.item(Cmd::MergeReviewed);
    assert!(d.asked().contains("no conflicts"), "{}", d.asked());
    d.button("Merge");
    assert!(git(&d.home, &["branch", "--merged", "main"]).contains("agent/a"));
}

#[test]
fn a_double_click_cannot_answer_the_question_it_opened() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    d.write("X");
    // Put the tab's close button exactly where the question's second button will be.
    d.app.run(Cmd::CloseTab);
    let r = d.find(Target::Button(1));
    d.app.dialog = None;
    d.app.pointer.hot(r, Target::CloseTab(0));
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    d.screen();
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    assert!(d.app.dialog.is_some() && d.app.tabs.len() == 1, "nothing is thrown away by a double click");
    std::thread::sleep(Duration::from_millis(550));
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    assert!(d.app.tabs.is_empty(), "a separate click does answer");
}

#[test]
fn a_double_click_stays_with_what_it_first_hit() {
    let mut d = Desk::new();
    d.app.size = (120, 30);
    // Going to the log makes it taller, which moves its rows away from under the pointer.
    d.app.go(Pane::Review);
    let first = d.find(Target::Row(Pane::Log, 0));
    let r = d.find(Target::Row(Pane::Log, 1));
    assert!(d.text_at(r).contains("Plant more") || d.text_at(r).contains("Start"), "{}", d.text_at(r));
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    d.app.mouse(Mouse::Release, r.x, r.y, false);
    assert_eq!((d.app.focus, d.app.list_of(Pane::Log).sel), (Pane::Log, 1));
    assert_ne!(d.find(Target::Row(Pane::Log, 0)), first, "the log has grown");
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    assert_eq!((d.app.focus, d.app.list_of(Pane::Log).sel), (Pane::Files, 1), "opens the commit that was clicked first");
}

#[test]
fn commit_with_the_mouse() {
    let mut d = Desk::new();
    put(&d.home, "src/tree.rs", &TREE.replace("plant(1)", "plant(7)"));
    put(&d.home, "other.txt", "x\n");
    d.look();
    d.click(Target::Icon(Pane::Commit));
    let i = d.app.commit.rows.iter().position(|r| r.leaf && r.label == "tree.rs").unwrap();
    d.click(Target::Fold(Pane::Commit, i));
    assert_eq!(d.app.tick_of(&d.app.commit.rows[i].files), Tick::On);
    d.click(Target::Text(Pane::Message, 0, 0));
    d.write("Plant seven");
    d.click(Target::Control(Spot::Commit));
    assert_eq!(d.note(), "Committed", "{}", d.asked());
    assert_eq!(git(&d.home, &["show", "--format=%s", "--numstat"]), "Plant seven\n\n1\t1\tsrc/tree.rs\n");
}

#[test]
fn every_border_can_be_dragged_and_stays_there() {
    let mut d = Desk::new();
    d.keys("Alt+0");
    for (e, by) in [
        (Edge::Left, 9i32),
        (Edge::Git, -6),
        (Edge::Branches, 5),
        (Edge::Files, -7),
        (Edge::Message, -3),
        (Edge::Details, 4),
        (Edge::Left, -5),
        (Edge::Git, 3),
    ] {
        let up = e.upright();
        let place = |d: &Desk| d.app.edges().into_iter().find(|x| x.1 == e).unwrap().0;
        let r = place(&d);
        // Somewhere along the border where nothing else sits on top.
        let (x, y) = (r.x..r.x + r.w)
            .flat_map(|x| (r.y..r.y + r.h).map(move |y| (x, y)))
            .find(|(x, y)| {
                d.screen();
                d.app.pointer.under(*x, *y).map(|t| t.1) == Some(Target::Edge(e))
            })
            .unwrap();
        let to = |by: i32| if up { ((x as i32 + by) as u16, y) } else { (x, (y as i32 + by).max(0) as u16) };
        let now = |d: &Desk| if up { place(d).x } else { place(d).y } as i32;
        let start = now(&d);
        d.mouse(Mouse::Press, x, y);
        for step in [by / 2, by, 500, by] {
            let (x, y) = to(step);
            d.mouse(Mouse::Drag, x, y);
        }
        d.mouse(Mouse::Release, 0, 0);
        assert_eq!(now(&d), start + by, "{e:?} follows the pointer, even after going too far");
        let all = d.app.layout();
        assert_eq!(all.len(), 7, "every window is still there: {all:?}");
    }
    let before = d.app.layout();
    let (top, home) = (d.top.clone(), d.home.clone());
    std::mem::forget(d);
    let mut d = Desk::open(top, home, false);
    d.keys("Alt+0");
    assert_eq!(d.app.layout(), before, "sizes are remembered");
    d.keys("Shift+F12");
    assert_ne!(d.app.layout(), before);
}

#[test]
fn every_window_can_be_resized_with_the_keyboard_alone() {
    let mut d = Desk::new();
    d.keys("Alt+0");
    let size = |d: &Desk, p: Pane| d.app.layout().into_iter().find(|x| x.0 == p).map(|x| (x.1.w, x.1.h)).unwrap();
    for (p, wide) in [
        (Pane::Commit, true),
        (Pane::Message, false),
        (Pane::Editor, false),
        (Pane::Log, false),
        (Pane::Branches, true),
        (Pane::Files, true),
        (Pane::Details, false),
    ] {
        d.app.go(p);
        let before = size(&d, p);
        let more = |n: u16| if wide { (before.0 + n, before.1) } else { (before.0, before.1 + n) };
        d.keys("Ctrl+N + + Esc");
        assert_eq!(size(&d, p), more(4), "{p:?} grows");
        d.keys("Ctrl+N - - Esc");
        assert_eq!(size(&d, p), before, "{p:?} shrinks again");
    }
}

#[test]
fn the_wheel_scrolls_without_choosing() {
    let mut d = Desk::new();
    put(&d.home, "long.txt", &(1..=300).map(|n| format!("line {n}\n")).collect::<String>());
    for i in 0..60 {
        git(&d.home, &["commit", "-q", "--allow-empty", "-m", &format!("Step {i}")]);
    }
    d.look();
    d.app.go(Pane::Log);
    d.keys("Home");
    let r = d.find(Target::Row(Pane::Log, 5));
    let sel = d.app.log.list.sel;
    (0..4).for_each(|_| d.mouse(Mouse::Wheel(3), r.x + 30, r.y));
    // Which commit that is depends on the clock, because an agent's commit may fall in the same second.
    let (top, first) = (d.find(Target::Row(Pane::Log, 12)), d.app.commit_at(12).unwrap().subject.clone());
    assert_eq!(top.y, r.y - 5, "row 12 is the first one now");
    assert!(d.text_at(top).contains(&first), "{first}");
    assert_eq!((d.app.log.list.sel, d.app.log.list.top), (sel, 12), "the same commit stays chosen");
    (0..90).for_each(|_| d.mouse(Mouse::Wheel(3), r.x + 30, r.y));
    assert!(d.screen().contains("Start"), "it stops at the end");
    d.keys("Down");
    d.screen();
    assert_eq!((d.app.log.list.sel, d.app.log.list.top), (1, 1), "the keyboard brings the chosen commit back");

    d.app.open_file("long.txt", None);
    d.settle();
    d.keys("Alt+9");
    let r = d.find(Target::Text(Pane::Editor, 3, 0));
    (0..10).for_each(|_| d.mouse(Mouse::Wheel(3), r.x, r.y));
    assert_eq!(d.app.focus, Pane::Log, "scrolling doesn't change the window in use");
    assert!(d.screen().contains("line 31"));
    d.click(Target::Text(Pane::Editor, 35, 0));
    d.write("X");
    let Body::File(f) = &d.app.tab().unwrap().body else { panic!() };
    assert_eq!(f.buffer.lines()[35], "Xline 36", "a click lands on the line that was seen");
}

#[test]
fn text_can_be_chosen_with_the_mouse() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    let picked = |d: &Desk| d.app.tab().unwrap().file().unwrap().buffer.selected();
    let r = d.find(Target::Text(Pane::Editor, 2, 0));
    d.mouse(Mouse::Press, r.x + 3, r.y);
    d.mouse(Mouse::Drag, r.x + 4, r.y);
    d.mouse(Mouse::Drag, r.x + 6, r.y);
    d.mouse(Mouse::Release, r.x + 6, r.y);
    assert_eq!(picked(&d).as_deref(), Some("one"));
    d.keys("Ctrl+C");
    assert_eq!(d.app.clipboard(), "one");
    std::thread::sleep(Duration::from_millis(550));
    for want in [None, Some("plant"), Some("    plant(2);\n")] {
        let r = d.find(Target::Text(Pane::Editor, 7, 0));
        d.app.mouse(Mouse::Press, r.x + 6, r.y, false);
        d.app.mouse(Mouse::Release, r.x + 6, r.y, false);
        assert_eq!(picked(&d).as_deref(), want);
    }
    // Upwards and out of the window, then a right click, which keeps the selection.
    d.mouse(Mouse::Press, r.x, r.y + 2);
    d.mouse(Mouse::Drag, r.x, r.y);
    assert_eq!(picked(&d).as_deref(), Some("fn one() {\n    plant(1);\n"));
    d.mouse(Mouse::Menu, r.x + 1, r.y + 1);
    d.item(Cmd::Copy);
    assert_eq!(d.app.clipboard(), "fn one() {\n    plant(1);\n");
}

#[test]
fn text_that_goes_away_during_a_drag_does_no_harm() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    for change in ["Ctrl+A Backspace", "Ctrl+W Esc Right Enter"] {
        d.app.open_file("README.md", None);
        d.app.open_file("src/tree.rs", None);
        let r = d.find(Target::Text(Pane::Editor, 9, 0));
        d.mouse(Mouse::Press, r.x + 5, r.y);
        d.keys(change);
        d.screen();
        d.mouse(Mouse::Drag, r.x + 2, r.y - 8);
        d.screen();
        d.keys("Ctrl+C");
        d.app.run(Cmd::Undo)
    }
}

#[test]
fn windows_tabs_and_menus_answer_to_clicks() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.app.open_file("README.md", None);
    d.settle();
    assert!(!d.screen().contains('×'), "nobody sees mouse buttons before using a mouse");
    d.click(Target::Tab(0));
    assert_eq!(d.app.tab().unwrap().path, "src/tree.rs");
    let r = d.find(Target::CloseTab(0));
    assert_eq!(d.text_at(r), "× ");
    d.write("X");
    d.click(Target::CloseTab(0));
    assert!(d.asked().contains("tree.rs"), "unsaved work is asked about");
    d.mouse(Mouse::Press, 1, 1);
    assert!(d.app.dialog.is_some(), "a click elsewhere doesn't answer a question");
    d.button("Cancel");
    d.click(Target::CloseTab(1));
    assert_eq!(d.app.tabs.len(), 1);

    d.click(Target::Icon(Pane::Review));
    assert_eq!(d.app.left, None, "a click on an open window's icon hides it");
    d.click(Target::Icon(Pane::Project));
    assert_eq!((d.app.left, d.app.focus), (Some(Left::Project), Pane::Project));
    d.click(Target::Hide(Area::Git));
    assert!(!d.app.show_git);
    d.click(Target::Icon(Pane::Log));
    assert!(d.app.show_git);
    d.twice(Target::Title(Pane::Log));
    assert_eq!(d.app.max, Some(Area::Git));
    d.twice(Target::Title(Pane::Log));
    assert_eq!(d.app.max, None);

    d.click(Target::Run(Cmd::Menu));
    for (i, (name, _)) in menu::MENUS.iter().enumerate().skip(1) {
        let r = d.find(Target::Bar(i));
        assert_eq!(d.text_at(r).trim(), *name, "a menu's name is where a click finds it");
        d.click(Target::Bar(i));
        assert!(matches!(&d.app.mode, Mode::Menu { root: Root::Bar(x), path } if *x == i && path == &[NONE]));
    }
    d.item(Cmd::Help);
    assert!(matches!(d.app.mode, Mode::Help { .. }));
    d.mouse(Mouse::Press, 0, 20);
    assert!(matches!(d.app.mode, Mode::Work), "a click outside closes it");
    d.keys("Ctrl+P");
    d.write("tree");
    d.click(Target::Choice(0));
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.app.focus), ("src/tree.rs", Pane::Editor));
    d.keys("Ctrl+N");
    d.click(Target::Title(Pane::Log));
    assert_eq!(d.app.focus, Pane::Log, "a click also chooses in navigation mode");

    d.app.run(Cmd::Mouse);
    assert!(!d.app.mouse && !d.screen().contains('×'));
    let (top, home) = (d.top.clone(), d.home.clone());
    std::mem::forget(d);
    assert!(!Desk::open(top, home, false).app.mouse, "the choice is remembered");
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
    d.app.term = Terminal { mac: true, ..Terminal::default() };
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

/// How a plugin for a coding agent asks Hexcomb, in the first agent's folder.
fn status(d: &Desk) -> beside::Status {
    beside::status(&d.agent("a"), Some(d.top.join("notes"))).unwrap()
}

#[test]
fn a_program_beside_hexcomb_learns_what_waits_and_takes_the_comments_once() {
    let mut d = Desk::new();
    let s = status(&d);
    assert_eq!((s.branch.as_str(), s.files, s.changes, s.to_review), ("agent/a", 2, 3, 3), "{s:?}");
    assert!(s.comments.is_empty() && s.text.is_empty());
    d.choose_work("agent/a");
    d.keys("Right Down Down Enter Space");
    let marked = status(&d);
    assert_eq!((marked.changes, marked.to_review, &marked.print), (3, 2, &s.print), "a mark is no new change");
    d.keys("c");
    d.write("Why ten?");
    d.keys("Enter");
    let s = status(&d);
    assert!(s.comments.len() == 1 && s.text.contains("Why ten?"), "{s:?}");
    // The agent takes it, and the window that is open notices.
    beside::sent(&d.agent("a"), Some(d.top.join("notes")), &s.comments).unwrap();
    assert!(status(&d).text.is_empty(), "nothing is offered twice");
    d.look();
    assert!(d.screen().contains("Why ten?  ✓ sent"), "{}", d.screen());
    assert_eq!(status(&d).to_review, marked.to_review, "marks stay");
    // Who changes a comment wants to say something new.
    d.app.run(Cmd::NextDiff);
    put(&d.agent("a"), "src/new.rs", "fn newer() {}\n");
    let now = status(&d);
    assert_ne!(now.print, s.print, "another change is news");
    assert!(beside::status(&d.top, None).is_err(), "no Git project, no answer");
    // A comparison that Git refuses is not the same as no changes.
    git(&d.home, &["config", "diff.renameLimit", "many"]);
    let no = beside::status(&d.agent("a"), Some(d.top.join("notes"))).unwrap_err();
    assert!(no.contains("many"), "{no}");
}

#[test]
fn the_review_window_shows_what_each_agent_is_doing() {
    let mut d = Desk::new();
    let place = Some(d.top.join("notes"));
    // As when the clock comes round.
    let look = |d: &mut Desk| {
        d.app.run(Cmd::Reload);
        d.app.note = None;
        d.app.tick();
        d.settle()
    };
    let tell = |d: &mut Desk, name: &str, session: &str, state: Option<State>, why: &str| {
        beside::tell(&d.agent(name), place.clone(), ("Claude", session), state, why, None).unwrap();
        look(d)
    };
    d.choose_work("agent/a");
    let row = |d: &mut Desk, branch: &str| d.screen().lines().find(|l| l.contains(branch)).unwrap().to_string();
    assert!(row(&mut d, "agent/a").contains("◆ agent/a"));
    tell(&mut d, "a", "1", Some(State::Working), "");
    assert!(row(&mut d, "agent/a").contains("▶ agent/a") && row(&mut d, "agent/a").contains("3 to review"));
    assert!(row(&mut d, "agent/b").contains("◆ agent/b"), "the other one says nothing");
    assert!(d.screen().contains("Claude is working") && !d.app.is_awaited(), "{}", d.screen());
    // One that waits is news wherever the user is, but only once.
    d.app.go(Pane::Project);
    tell(&mut d, "b", "2", Some(State::Waiting), "it asks for permission");
    assert_eq!(d.note(), "agent/b: Claude waits for you: it asks for permission");
    assert!(d.app.is_awaited() && d.screen().contains("2 ◎!"), "{}", d.screen());
    d.app.go(Pane::Review);
    assert!(row(&mut d, "agent/b").contains("! agent/b") && row(&mut d, "agent/b").contains("waits for you"), "{}", d.screen());
    look(&mut d);
    assert!(d.app.note.is_none());
    // The news goes when the user has answered, and nothing else does.
    tell(&mut d, "b", "2", Some(State::Waiting), "");
    assert!(d.app.note.is_none(), "it is the same wait");
    tell(&mut d, "b", "2", Some(State::Working), "");
    tell(&mut d, "b", "2", Some(State::Waiting), "it has a question");
    let news = d.app.note.clone();
    assert!(news.as_ref().is_some_and(|n| n.contains("it has a question")));
    beside::tell(&d.agent("b"), Some(d.top.join("notes")), ("Claude", "2"), Some(State::Working), "", None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    d.app.tick();
    d.settle();
    assert!(d.app.note.is_none(), "{:?}", d.app.note);
    tell(&mut d, "b", "2", Some(State::Waiting), "");
    // In a narrow window, the name stays whole and the words get shorter.
    d.app.size = (110, 40);
    d.app.go(Pane::Review);
    assert!(
        row(&mut d, "agent/b").contains("! agent/b") && d.screen().contains(" waits ") && d.screen().contains("agent/a"),
        "{}",
        d.screen()
    );
    d.app.size = (200, 56);
    // A second session in the same folder doesn't hide the one that waits.
    tell(&mut d, "b", "3", Some(State::Working), "");
    assert!(d.app.is_awaited());
    tell(&mut d, "b", "2", None, "");
    assert!(!d.app.is_awaited() && row(&mut d, "agent/b").contains("▶ agent/b"));
    // While its changes are open, it is good to know that more may come.
    d.choose_work("agent/b");
    d.keys("Right Down Enter");
    assert!(d.app.focus == Pane::Editor && d.screen().contains("README.md   Claude is working"), "{}", d.screen());
    tell(&mut d, "b", "3", Some(State::Done), "");
    assert!(!d.screen().contains("Claude is working"));
    d.app.go(Pane::Review);
    assert!(d.screen().contains("Claude has just finished"));
    // An agent in another project is none of our business.
    beside::tell(&d.agent("a"), place.clone(), ("Codex\u{1b}[31m", "9"), Some(State::Waiting), "", None).unwrap();
    look(&mut d);
    assert!(d.screen().contains("waits for you") && !d.app.note.clone().unwrap().contains('\u{1b}'));
    assert!(beside::tell(&d.top, place, ("Claude", "1"), None, "", None).is_err());
}

#[test]
fn an_agents_own_hooks_bring_comments_only_when_asked() {
    let mut d = Desk::new();
    let (top, folder) = (d.top.clone(), d.agent("a"));
    let hear = |name: &str, prompt: &str| {
        let e = serde_json::json!({"session_id": "s", "cwd": folder, "hook_event_name": name, "prompt": prompt, "model": "x"});
        beside::hear(Some(top.join("notes")), "Codex", &e.to_string()).unwrap()
    };
    let state = || hexcomb_app::notes::agents::all(&top.join("notes"), 0).first().map(|a| a.state);
    assert_eq!((hear("SessionStart", ""), state()), (None, None), "a session that has done nothing is no news");
    assert_eq!((hear("UserPromptSubmit", "Plant more"), state()), (None, Some(State::Working)));
    assert_eq!((hear("PermissionRequest", ""), state()), (None, Some(State::Waiting)));
    assert_eq!((hear("PostToolUse", ""), state()), (None, Some(State::Working)));
    assert_eq!((hear("Stop", ""), state()), (Some("{}".into()), Some(State::Done)), "it only talked");
    hear("UserPromptSubmit", "Go on");
    put(&folder, "src/more.rs", "fn more() {}\n");
    assert!(hear("Stop", "").unwrap().contains("4 changes to review in 3 files"));
    assert_eq!(hear("Stop", ""), Some("{}".into()), "it is said once");
    d.look();
    d.choose_work("agent/a");
    d.keys("Right Down Down Enter c");
    d.write("Why ten?");
    d.keys("Enter");
    assert!(hear("Stop", "").unwrap().contains("1 comment from your review: type $hexcomb"));
    assert_eq!(hear("UserPromptSubmit", "What is hexcomb, or $hexcombs?"), None, "nobody asked for them");
    assert!(hear("UserPromptSubmit", "Please do $hexcomb.").is_some_and(|a| a.contains("Why ten?") && a.contains("additionalContext")));
    for asked in ["$hexcomb", "[$hexcomb](/skills/hexcomb/SKILL.md) please", "$hexcomb:hexcomb"] {
        assert!(hear("UserPromptSubmit", asked).unwrap().contains("no new review comments"), "{asked}");
    }
    assert_eq!((hear("Interrupt", ""), state()), (None, Some(State::Done)));
    assert_eq!((hear("SessionEnd", ""), state()), (None, None));
    assert!(beside::hear(None, "Codex", "{").is_err());
}

/// A computer on which somebody uses Claude. Its own command for plugins writes down what it was asked, and can fail.
#[cfg(unix)]
fn computer(d: &Desk, ending: &str) -> hexcomb_app::connect::Places {
    use std::os::unix::fs::PermissionsExt;
    let home = d.top.join("person");
    put(&home, ".claude/settings.json", "{}");
    put(&home, ".local/bin/claude", &format!("#!/bin/sh\necho \"$*\" >> \"{}/log\"\n{ending}\n", home.display()));
    fs::set_permissions(home.join(".local/bin/claude"), fs::Permissions::from_mode(0o755)).unwrap();
    let at = |p: &str| home.join(p);
    hexcomb_app::connect::Places {
        claude: at(".claude"),
        codex: at(".codex"),
        app: at("app"),
        codex_apps: vec![],
        path: false,
        home: home.clone(),
    }
}

#[cfg(unix)]
#[test]
fn the_plugin_is_offered_once_and_only_added_after_a_yes() {
    let mut d = Desk::new();
    let places = computer(&d, "exit 0");
    let log = || fs::read_to_string(places.home.join("log")).unwrap_or_default();
    let start = |d: &mut Desk| {
        d.app.places = Some(places.clone());
        d.app.find_hosts(false);
        d.settle();
    };
    // Right after a key, nothing gets in the way.
    d.keys("Down");
    start(&mut d);
    assert!(d.app.dialog.is_none());
    std::thread::sleep(Duration::from_millis(2100));
    d.app.tick();
    assert!(
        d.asked().contains("Use Hexcomb beside Claude?") && d.asked().contains("GitHub") && !d.asked().contains("Codex"),
        "{}",
        d.asked()
    );
    assert!(d.screen().contains("Add to Claude") && d.screen().contains("Not Now"));
    // A quick Enter changes nothing.
    d.keys("Enter");
    assert!(d.app.dialog.is_none() && log().is_empty());
    std::thread::sleep(Duration::from_millis(2100));
    start(&mut d);
    assert!(d.app.dialog.is_none(), "nobody is asked twice");
    // Not even after Hexcomb was started again. In the menu, it is there at any time.
    let first = d;
    let mut d = Desk::open(first.top.clone(), first.home.clone(), true);
    d.top = first.top.join("nothing to remove");
    std::thread::sleep(Duration::from_millis(2100));
    start(&mut d);
    assert!(d.app.dialog.is_none());
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.asked().contains("Use Hexcomb beside Claude?"));
    d.keys("Enter");
    assert_eq!(log(), "plugin marketplace add engrmnaveed/hexcomb\nplugin install hexcomb@hexcomb\n");
    assert!(d.asked().contains("Hexcomb is ready beside your agent") && d.asked().contains("/hexcomb"), "{}", d.asked());
    d.keys("Enter");
    put(&places.home, ".claude/settings.json", "{\"enabledPlugins\": {\"hexcomb@hexcomb\": true}}");
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.app.dialog.is_none() && d.note().contains("in Claude already"), "{}", d.note());
    // Codex has it as well, but the user hasn't allowed it there, and Codex doesn't say so.
    put(&places.home, ".codex/config.toml", "[plugins.\"hexcomb@hexcomb\"]\nenabled = true\n");
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.asked().contains("Codex doesn't run the plugin yet") && d.asked().contains("Settings › Hooks"), "{}", d.asked());
}

/// Whatever a test does, and whichever keys it presses, it must never find the programs of the person who runs it.
#[test]
fn no_test_reaches_the_users_own_programs() {
    let mut d = Desk::new();
    assert!(d.app.places.is_none());
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.app.dialog.is_none() && d.note().contains("no home folder"), "{}", d.note());
}

#[cfg(unix)]
#[test]
fn whoever_uses_both_can_choose_one() {
    use std::os::unix::fs::PermissionsExt;
    let mut d = Desk::new();
    let mut places = computer(&d, "exit 0");
    put(&places.home, ".codex/config.toml", "");
    put(&places.home, "ChatGPT.app/codex", &format!("#!/bin/sh\necho \"codex $*\" >> \"{}/log\"\n", places.home.display()));
    let codex = places.home.join("ChatGPT.app/codex");
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).unwrap();
    places.codex_apps = vec![codex];
    d.app.places = Some(places.clone());
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.asked().contains("beside Claude and Codex?") && d.asked().contains("beside them"), "{}", d.asked());
    let names: Vec<String> = d.app.dialog.as_ref().unwrap().buttons.iter().map(|b| b.0.clone()).collect();
    assert_eq!(names, ["Add to Both", "Only Claude", "Only Codex", "Not Now"]);
    d.keys("Right Right Enter");
    let log = fs::read_to_string(places.home.join("log")).unwrap();
    assert_eq!(log, "codex plugin marketplace add engrmnaveed/hexcomb\ncodex plugin add hexcomb@hexcomb\n");
    assert!(d.asked().contains("trust Hexcomb") && !d.asked().contains("in Claude now"), "{}", d.asked());
}

#[cfg(unix)]
#[test]
fn a_plugin_that_cannot_be_added_says_what_to_do() {
    let mut d = Desk::new();
    d.app.places = Some(computer(&d, "echo 'No network' >&2; exit 1"));
    d.app.run(Cmd::Connect);
    d.settle();
    d.keys("Enter");
    assert!(
        d.asked().contains("No network") && d.asked().contains("by hand") && d.asked().contains("https://github.com/"),
        "{}",
        d.asked()
    );
    // Nobody is here who has any of these programs.
    let gone = d.top.join("nobody");
    d.keys("Enter");
    d.app.places = Some(hexcomb_app::connect::Places {
        claude: gone.join("a"),
        codex: gone.join("b"),
        app: gone.join("c"),
        codex_apps: vec![],
        path: false,
        home: gone,
    });
    d.app.run(Cmd::Connect);
    d.settle();
    assert!(d.note().contains("Neither Claude nor Codex"));
}

#[test]
fn work_that_the_server_has_already_is_no_news() {
    let mut d = Desk::new();
    // The user's own main stays where it is, while the server's went on. The agent starts from there.
    let c = d.top.join("c");
    git(&d.home, &["worktree", "add", "-q", "-b", "agent/c", c.to_str().unwrap(), "main"]);
    put(&c, "merged.txt", "long finished\n");
    save(&c, "Merged on the server");
    git(&d.home, &["update-ref", "refs/remotes/origin/main", "agent/c"]);
    put(&c, "README.md", "# New trees\n");
    save(&c, "The agent's own work");
    d.look();
    let files = |d: &Desk| {
        let w = d.app.review.works.iter().find(|w| w.branch == "agent/c").unwrap();
        (w.files.iter().map(|f| f.0.path.clone()).collect::<Vec<_>>(), w.commits)
    };
    assert_eq!(files(&d), (vec!["README.md".to_string()], 1));
    assert_eq!(d.left("agent/a"), 3, "work from an older start is as before");
    // Commits that only the user's own main has count as finished too.
    git(&d.home, &["merge", "-q", "agent/c"]);
    d.look();
    assert_eq!(files(&d), (vec![], 0));
}

#[test]
fn opening_beside_an_agent_starts_with_its_first_change() {
    let d = Desk::new();
    let mut a = Desk::beside(&d, "a", Some("Claude"));
    assert!(a.note().contains("a comment for Claude"), "{}", a.note());
    let at = a.app.tab().and_then(|t| t.diff()).map(|d| d.file.path.clone());
    assert!(at.is_some_and(|p| p.starts_with("src/")) && a.app.focus == Pane::Editor, "{}", a.screen());
    assert_eq!(a.app.review.open.iter().next().map(String::as_str), Some("agent/a"));
    // Once everything is reviewed, only the window opens.
    a.app.run(Cmd::MarkAll);
    a.keys("Left Enter");
    let b = Desk::beside(&d, "a", None);
    assert!(b.app.tab().is_none() && b.app.focus == Pane::Review, "{:?}", b.app.focus);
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
    d.keys("Esc");
    assert_eq!((main(&d), d.app.unfinished.is_none()), (before2.clone(), true), "looking changes nothing");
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

// ---- Resolving conflicts -----------------------------------------------------------------------------------------------

const OURS: &str = "use std::fs;\n\nfn one() {\n    plant(11);\n}\n\nfn two() {\n    plant(2);\n}\n\nfn three() {\n    plant(33);\n}\n";

impl Desk {
    /// `agent/a` and `main` both changed `one` and `three` in the same file, and both added `notes.md`.
    fn torn() -> Desk {
        let mut d = Desk::new();
        put(&d.agent("a"), "notes.md", "theirs\n");
        save(&d.agent("a"), "Notes");
        put(&d.home, "src/tree.rs", OURS);
        put(&d.home, "notes.md", "ours\n");
        save(&d.home, "Plant differently");
        d.look();
        d
    }
    /// Merges `agent/a` as far as the first conflict.
    fn start_merge(&mut self) {
        self.choose_work("agent/a");
        self.app.run(Cmd::MergeReviewed);
        self.settle();
        assert!(self.asked().contains("notes.md") && self.asked().contains("src/tree.rs"), "{}", self.asked());
        let i = self.app.dialog.as_ref().unwrap().buttons.iter().position(|b| b.0 == "Merge and Resolve").unwrap();
        self.app.dialog.as_mut().unwrap().at = i;
        self.keys("Enter");
        assert!(self.app.dialog.is_none(), "{}", self.asked())
    }
    fn merge(&self) -> &MergeView {
        self.app.tab().and_then(|t| t.merge()).unwrap_or_else(|| panic!("no merge window: {} {:?}", self.asked(), self.app.note))
    }
    fn on_disk(&self, f: &str) -> String {
        fs::read_to_string(self.home.join(f)).unwrap()
    }
}

#[test]
fn conflicts_are_resolved_with_single_keys() {
    let mut d = Desk::torn();
    d.start_merge();
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.merge().merge.open()), ("notes.md", 1));
    let s = d.screen();
    assert!(s.contains("main · yours") && s.contains("agent/a · theirs") && s.contains("Result · 1 conflict left"), "{s}");
    assert!(s.contains("Merging agent/a · 2 files to resolve"), "{s}");
    d.keys("B");
    assert!(d.asked().contains("Every conflict in notes.md has an answer"));
    d.keys("Enter");
    assert_eq!(d.on_disk("notes.md"), "ours\ntheirs\n");
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.merge().merge.open()), ("src/tree.rs", 2), "the next file opens by itself");
    d.keys("T");
    assert_eq!(d.merge().merge.open(), 1);
    d.keys("Y Enter");
    assert_eq!(d.on_disk("src/tree.rs"), OURS.replace("plant(11)", "plant(10)"));
    assert!(d.asked().contains("Finish merging agent/a into main?"), "{}", d.asked());
    d.keys("Enter");
    assert!(d.note().contains("Merged agent/a into main"), "{}", d.note());
    assert_eq!((d.app.unfinished.is_none(), d.app.tabs.iter().any(|t| t.merge().is_some())), (true, false));
    assert_eq!(git(&d.home, &["log", "-1", "--format=%s %P"]).split_whitespace().count(), 5, "a merge has two parents");
    assert_eq!(git(&d.home, &["status", "--porcelain"]), "");
    assert!(d.home.join("src/new.rs").exists(), "what had no conflict came along");
}

#[test]
fn conflicts_are_resolved_with_the_mouse_alone() {
    let mut d = Desk::torn();
    d.app.go(Pane::Review);
    let row = d.work_row("agent/a");
    let r = d.find(Target::Row(Pane::Review, row));
    d.mouse(Mouse::Menu, r.x + 4, r.y);
    d.item(Cmd::MergeReviewed);
    d.button("Merge and Resolve");
    let first = |d: &Desk| d.merge().merge.takes.iter().position(|t| *t == hexcomb_app::diff::Take::Open).unwrap();
    let c = first(&d);
    d.click(Target::Take(c, Side::Theirs));
    d.button("Save the Result");
    assert_eq!(d.on_disk("notes.md"), "theirs\n");
    for side in [Side::Ours, Side::Theirs] {
        let c = first(&d);
        d.click(Target::Take(c, side))
    }
    d.button("Save the Result");
    assert_eq!(d.on_disk("src/tree.rs"), OURS.replace("plant(33)", "plant(30)"));
    d.button("Finish the Merge");
    assert!(d.app.unfinished.is_none() && d.note().contains("Merged"), "{}", d.note());
}

#[test]
fn an_answer_can_be_changed_undone_and_written_by_hand() {
    let mut d = Desk::torn();
    d.start_merge();
    d.keys("Y Esc");
    assert_eq!(d.merge().merge.open(), 0, "Esc only closes the question");
    assert!(d.app.tab().unwrap().dirty());
    d.keys("Y");
    assert_eq!(d.merge().merge.open(), 1, "the same key again takes the answer back");
    d.keys("Ctrl+S");
    assert!(d.note().contains("1 conflict still needs an answer"), "{}", d.note());
    assert!(d.on_disk("notes.md").contains("<<<<<<<"), "nothing is saved until everything has an answer");
    d.keys("Ctrl+Z");
    assert_eq!(d.merge().merge.result().as_deref(), Some("ours\n"));
    d.keys("Ctrl+Z");
    assert_eq!(d.merge().merge.open(), 1);
    d.keys("Ctrl+R");
    assert_eq!(d.merge().merge.result().as_deref(), Some("ours\n"));
    d.keys("Ctrl+Z B Esc");
    assert_eq!(d.merge().merge.result().as_deref(), Some("ours\ntheirs\n"));
    d.keys("B");
    assert_eq!(d.merge().merge.result().as_deref(), Some("theirs\nours\n"), "again turns the order round");
    d.keys("B");
    assert_eq!(d.merge().merge.open(), 1, "and once more takes the answer back");
    d.keys("E");
    let s = d.screen();
    assert!(s.contains("Write this part yourself") && s.contains("Ctrl+S uses this text"), "{s}");
    d.keys("Ctrl+A");
    d.write("one");
    d.keys("Enter");
    d.write("two");
    d.keys("Ctrl+S");
    assert_eq!(d.merge().merge.result().as_deref(), Some("one\ntwo\n"));
    d.keys("Esc Ctrl+S");
    assert_eq!(d.on_disk("notes.md"), "one\ntwo\n");
}

#[test]
fn a_merge_can_be_cancelled_and_everything_is_as_before() {
    let mut d = Desk::torn();
    put(&d.home, "log.txt", "loose\n");
    let before = git(&d.home, &["rev-parse", "HEAD"]);
    d.start_merge();
    d.keys("Y Enter");
    d.app.run(Cmd::CancelMerge);
    assert!(d.asked().contains("Cancel merging agent/a?") && d.asked().contains("copies of the 1 file"), "{}", d.asked());
    d.keys("Enter");
    assert!(d.app.unfinished.is_some(), "a quick Enter goes on merging");
    d.app.run(Cmd::CancelMerge);
    d.keys("Left Enter");
    assert_eq!((git(&d.home, &["rev-parse", "HEAD"]), d.app.unfinished.is_none()), (before, true));
    assert_eq!((d.on_disk("notes.md"), d.on_disk("src/tree.rs")), ("ours\n".into(), OURS.into()));
    assert_eq!(d.on_disk("log.txt"), "loose\n", "work that had nothing to do with it stays");
    assert_eq!(d.app.max, None, "the other windows are back");
    assert!(!d.app.tabs.iter().any(|t| t.merge().is_some()));
    let kept = d.top.join("notes/rolled-back");
    assert_eq!(fs::read_dir(&kept).unwrap().count(), 1, "the resolved file was kept");
}

/// Answers come from several threads, so one that was asked for earlier can arrive after the merge moved on.
#[test]
fn an_old_answer_does_not_lead_back_to_a_resolved_file() {
    let mut d = Desk::torn();
    // Does only what the user asked for, and then lets an older answer in.
    let act = |d: &mut Desk, old: Vec<Event>| {
        for j in std::mem::take(&mut d.app.jobs) {
            let out = Mutex::new(vec![]);
            d.bench.run(j, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
            out.into_inner().unwrap().into_iter().for_each(|e| d.app.take(e))
        }
        old.into_iter().for_each(|e| d.app.take(e));
        d.settle()
    };
    d.choose_work("agent/a");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    let before = d.app.commit.status.clone();
    let i = d.app.dialog.as_ref().unwrap().buttons.iter().position(|b| b.0 == "Merge and Resolve").unwrap();
    d.app.dialog.as_mut().unwrap().at = i;
    d.app.press(Key::Enter.into());
    act(&mut d, vec![Event::Unfinished(None), Event::Status(Ok(before))]);
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.merge().merge.open()), ("notes.md", 1));
    let (during, merging) = (d.app.commit.status.clone(), d.app.unfinished.clone());
    d.app.press(Press::parse("Y").unwrap());
    d.app.press(Key::Enter.into());
    act(&mut d, vec![Event::Unfinished(merging), Event::Status(Ok(during))]);
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.merge().merge.open()), ("src/tree.rs", 2));
}

#[test]
fn a_merge_started_elsewhere_is_picked_up_and_handwork_is_kept() {
    let mut d = Desk::torn();
    let _ = Command::new("git").arg("-C").arg(&d.home).args(["merge", "-q", "agent/a"]).output();
    let by_hand = d.on_disk("src/tree.rs").replace("use std::fs;", "use std::fs; // looked at by hand");
    put(&d.home, "src/tree.rs", &by_hand);
    put(&d.home, "notes.md", "settled\n");
    d.look();
    assert!(d.note().contains("A merge is waiting for you: 2 files with conflicts"), "{}", d.note());
    d.keys("Ctrl+K");
    assert!(d.screen().contains("[!]"));
    let c = &mut d.app.commit;
    c.list.sel = c.rows.iter().position(|r| r.leaf && c.status[r.files[0]].path == "notes.md").unwrap();
    d.keys("Space");
    assert!(d.note().contains("Resolve the conflicts first"), "{}", d.note());
    d.keys("Enter");
    assert!(d.asked().contains("may be resolved already"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!(git(&d.home, &["show", ":notes.md"]), "settled\n");
    assert_eq!(d.app.tab().unwrap().path, "src/tree.rs", "and on to the next file");
    d.keys("Y T Enter");
    assert!(d.note().contains("by hand") || d.asked().contains("Finish"), "{} {}", d.note(), d.asked());
    let kept = d.top.join("notes/rolled-back");
    let copy = fs::read_dir(&kept).unwrap().next().unwrap().unwrap().path().join("src/tree.rs");
    assert_eq!(fs::read_to_string(copy).unwrap(), by_hand);
    d.keys("Enter");
    assert!(d.app.unfinished.is_none());
}

#[test]
fn deleted_and_binary_files_are_kept_or_taken_whole() {
    let mut d = Desk::new();
    let a = d.agent("a");
    fs::write(a.join("log.txt"), "x").unwrap();
    fs::write(a.join("picture"), [0, 1, 2]).unwrap();
    fs::remove_file(a.join("README.md")).unwrap();
    save(&a, "Theirs");
    fs::write(d.home.join("picture"), [0, 9, 9, 9]).unwrap();
    put(&d.home, "README.md", "# Trees and more\n");
    save(&d.home, "Ours");
    d.look();
    d.choose_work("agent/a");
    d.app.run(Cmd::MergeReviewed);
    d.settle();
    d.keys("Left Enter");
    let mut seen = vec![];
    while !d.asked().contains("All conflicts are resolved") {
        let q = d.asked();
        let answer = if q.contains("README.md") && q.contains("agent/a deleted this file, and main changed it") {
            "Keep It"
        } else if q.contains("picture") && q.contains("binary file") {
            "Take Theirs"
        } else {
            assert_eq!(d.merge().merge.open(), 1, "{q}");
            d.keys("T Enter");
            continue;
        };
        seen.push(answer);
        assert_eq!(d.app.dialog.as_ref().unwrap().at, 2, "a quick Enter must not decide anything: {q}");
        d.button(answer)
    }
    assert_eq!(seen, ["Keep It", "Take Theirs"]);
    assert_eq!(d.on_disk("README.md"), "# Trees and more\n");
    assert_eq!(fs::read(d.home.join("picture")).unwrap(), [0, 1, 2]);
    d.button("Finish the Merge");
    assert!(d.app.unfinished.is_none(), "{}", d.asked());
}

#[test]
fn a_narrow_window_shows_both_versions_below_each_other() {
    let mut d = Desk::torn();
    d.app.size = (80, 30);
    d.start_merge();
    let s = d.screen();
    let at = |t: &str| s.lines().position(|l| l.contains(t)).unwrap_or_else(|| panic!("{t} is missing\n{s}"));
    assert!(at("» main · yours") < at("1  ours") && at("1  ours") < at("» agent/a · theirs"), "{s}");
    assert!(d.merge().lines.iter().any(|l| matches!(l, MergeLine::Head { .. })));
    let c = d.merge().chunk().unwrap();
    d.click(Target::Take(c, Side::Theirs));
    d.keys("Esc");
    let s = d.screen();
    assert!(s.contains("✓ Taken: agent/a · theirs"), "{s}");
    d.keys("U");
    d.app.size = (200, 50);
    d.screen();
    assert!(d.merge().narrow, "one column stays when the user asked for it");
    d.keys("U");
    d.screen();
    assert!(!d.merge().narrow);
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

/// With this setting, which is usual on Windows, files on disk have other line endings than in Git.
#[test]
fn windows_line_endings_are_not_changes() {
    let mut d = Desk::new();
    git(&d.home, &["config", "core.autocrlf", "true"]);
    let on_disk = |t: &str| t.replace('\n', "\r\n");
    put(&d.home, "src/tree.rs", &on_disk(&TREE.replace("plant(1)", "plant(7)").replace("plant(3)", "plant(9)")));
    d.look();
    d.keys("Ctrl+K Down Enter");
    let v = d.app.tab().unwrap().diff().unwrap();
    assert_eq!((v.file.path.as_str(), v.data.changes.len()), ("src/tree.rs", 2), "only the two lines that differ");
    d.keys("Space");
    d.app.go(Pane::Message);
    d.write("Plant seven");
    d.keys("Ctrl+Enter");
    assert_eq!(d.note(), "Committed", "{}", d.asked());
    assert_eq!(git(&d.home, &["show", "HEAD:src/tree.rs"]), TREE.replace("plant(1)", "plant(7)"), "Git keeps its own line endings");
    let left = fs::read_to_string(d.home.join("src/tree.rs")).unwrap();
    assert_eq!(left, on_disk(&TREE.replace("plant(1)", "plant(7)").replace("plant(3)", "plant(9)")), "the file on disk is untouched");
    d.app.open_file("src/tree.rs", None);
    d.settle();
    d.keys("Ctrl+Home");
    d.write("X");
    d.keys("Ctrl+S");
    assert_eq!(fs::read_to_string(d.home.join("src/tree.rs")).unwrap(), format!("X{left}"), "an edit keeps the file's line endings");
}

#[test]
fn a_failing_hook_keeps_the_message() {
    let mut d = Desk::new();
    put(&d.home, ".git/hooks/pre-commit", "#!/bin/sh\necho 'Tests failed' >&2\nexit 1\n");
    #[cfg(unix)]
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

// ---- Finding the way in code -------------------------------------------------------------------------------------------

/// The usual project, where `plant` is defined in two places and used in others.
fn garden() -> Desk {
    let mut d = Desk::new();
    put(&d.home, "src/bed.rs", "/// Plants some.\npub fn plant(n: u8) {\n    water(n)\n}\n\nfn water(n: u8) {}\n");
    put(&d.home, "src/pot.rs", "pub fn plant(n: u8) {}\n");
    put(&d.home, "src/main.rs", "use crate::bed::plant;\n\nfn main() {\n    let n = 3;\n    plant(n); // plant\n}\n");
    save(&d.home, "A garden");
    d.look();
    d
}
impl Desk {
    /// The open file and the line and column of the caret, counted from 1.
    fn place(&self) -> (String, usize, usize) {
        let t = self.app.tab().unwrap();
        let c = t.file().unwrap().buffer.caret;
        (t.path.clone(), c.line + 1, c.at + 1)
    }
    fn caret(&mut self, path: &str, line: usize, col: usize) {
        self.app.open_file(path, None);
        let Body::File(f) = &mut self.app.tab_mut().unwrap().body else { panic!() };
        f.buffer.go_to(line - 1, col - 1);
        self.settle()
    }
}

#[test]
fn a_long_line_is_moved_so_that_the_match_can_be_seen() {
    let mut d = garden();
    let long = format!("fn far() {{ let words = \"{}\"; water(words) }}\n", "very ".repeat(24));
    put(&d.home, "src/bed.rs", &format!("fn water(n: u8) {{}}\n{long}"));
    d.look();
    d.caret("src/bed.rs", 1, 5);
    d.keys("Ctrl+U");
    let list = d.screen();
    assert!(list.contains("…") && list.contains("water(words)"), "{list}");
    assert!(list.contains("fn water(n: u8)"), "short lines start at their beginning\n{list}");
    d.keys("Esc Ctrl+Shift+F");
    d.write("water(w");
    let list = d.screen();
    assert!(list.contains("water(words)"), "{list}");
}

#[test]
fn a_name_leads_to_its_definition_and_back_again() {
    let mut d = garden();
    d.caret("src/main.rs", 5, 6);
    d.keys("Ctrl+B");
    assert_eq!(d.place(), ("src/bed.rs".into(), 2, 8), "the import says which of the two");
    d.keys("Down");
    d.keys("Right");
    d.keys("F12");
    assert_eq!(d.place(), ("src/bed.rs".into(), 6, 4));
    d.keys("Ctrl+O");
    assert_eq!(d.place(), ("src/bed.rs".into(), 3, 9));
    d.keys("Ctrl+Alt+Left");
    assert_eq!(d.place(), ("src/main.rs".into(), 5, 6));
    d.keys("Ctrl+]");
    assert_eq!(d.place().0, "src/bed.rs");
    // A variable stays in its file.
    d.caret("src/main.rs", 5, 11);
    d.keys("Ctrl+B");
    assert_eq!(d.place(), ("src/main.rs".into(), 4, 9));
    // Away from any name, the next one on the line counts. Here that is a module, and so a file.
    d.caret("src/main.rs", 1, 1);
    d.keys("Ctrl+B");
    assert_eq!(d.place(), ("src/bed.rs".into(), 1, 1));
    d.caret("src/main.rs", 2, 1);
    d.keys("Ctrl+B");
    assert!(d.note().contains("no name here"), "{}", d.note());
}

#[test]
fn what_is_not_saved_yet_counts() {
    let mut d = garden();
    d.caret("src/main.rs", 6, 2);
    d.keys("Enter");
    d.write("fn dig() {}");
    d.keys("Enter");
    d.write("fn b() { dig");
    d.keys("Ctrl+B");
    assert_eq!(d.place(), ("src/main.rs".into(), 7, 4));
}

#[test]
fn several_definitions_can_be_chosen_by_typing_or_with_the_mouse() {
    let mut d = garden();
    d.caret("src/tree.rs", 4, 5);
    d.keys("Ctrl+B");
    assert!(matches!(d.app.mode, Mode::Leads) && d.screen().contains("Which Definition of plant"), "{}", d.screen());
    assert_eq!(d.app.leads.shown.len(), 2);
    d.write("pot");
    assert_eq!(d.app.leads.shown.len(), 1);
    d.keys("Enter");
    assert_eq!(d.place(), ("src/pot.rs".into(), 1, 8));
    d.keys("Ctrl+O Ctrl+B");
    d.click(Target::Choice(1));
    assert_eq!(d.place().0, "src/pot.rs");
    d.keys("Ctrl+O Ctrl+B Esc");
    assert_eq!((d.place(), matches!(d.app.mode, Mode::Work)), (("src/tree.rs".into(), 4, 5), true));
}

#[test]
fn usages_are_listed_and_lead_there() {
    let mut d = garden();
    d.caret("src/bed.rs", 2, 9);
    // On a definition, the same key shows who uses it.
    for keys in ["Alt+F7", "Ctrl+U", "Ctrl+B"] {
        d.keys(keys);
        let l = &d.app.leads;
        let all: Vec<_> =
            l.shown.iter().map(|i| (l.places[*i].path.as_str(), l.places[*i].line + 1, l.places[*i].defines.is_some())).collect();
        assert_eq!(
            all,
            [
                ("src/bed.rs", 2, true),
                ("src/pot.rs", 1, true),
                ("src/main.rs", 1, false),
                ("src/main.rs", 5, false),
                ("src/tree.rs", 4, false),
                ("src/tree.rs", 8, false),
                ("src/tree.rs", 12, false)
            ],
            "the word in the remark is no usage"
        );
        assert!(d.screen().contains("Usages of plant") && d.screen().contains("7 places in 4 files"));
        d.keys("Esc")
    }
    d.keys("Alt+F7 Down Down Down Enter");
    assert_eq!(d.place(), ("src/main.rs".into(), 5, 5));
    d.caret("src/main.rs", 4, 9);
    d.keys("Alt+F7");
    assert_eq!(d.app.leads.places.len(), 2, "a variable is only used in its function");
}

#[test]
fn names_can_be_followed_while_reviewing() {
    let mut d = garden();
    // The agent moves the function and changes what it is called with.
    let a = d.agent("a");
    put(&a, "src/shed.rs", "\n\npub fn plant(n: u8) {}\n");
    save(&a, "A shed");
    d.look();
    d.choose_work("agent/a");
    let file = |d: &Desk, path: &str| {
        let r = &d.app.review;
        r.rows
            .iter()
            .position(|x| matches!(x, ReviewRow::File(w, f) if r.works[*w].files[*f].0.path == path && r.works[*w].branch == "agent/a"))
    };
    if file(&d, "src/tree.rs").is_none() {
        d.keys("Enter")
    }
    d.app.review.list.sel = file(&d, "src/tree.rs").unwrap();
    d.keys("Enter");
    // Its line has only one name that isn't a number.
    d.keys("Ctrl+B");
    let (path, line, _) = d.place();
    assert_eq!((Path::new(&path), line), (a.join("src/shed.rs").as_path(), 3), "the agent's folder counts, not ours");
    d.keys("Ctrl+O");
    let t = d.app.tab().unwrap();
    assert_eq!((t.path.as_str(), t.diff().is_some()), ("src/tree.rs", true));
    // A line with several names asks which one.
    d.app.review.list.sel = file(&d, "src/shed.rs").unwrap();
    d.app.go(Pane::Review);
    d.keys("Enter");
    let k = d.app.tab().unwrap().diff().unwrap().data.new.lines() - 1;
    let at = d.app.tab().unwrap().diff().unwrap().lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.new == Some(k))).unwrap();
    d.app.go(Pane::Editor);
    let Body::Diff(v) = &mut d.app.tab_mut().unwrap().body else { panic!() };
    v.sel = at;
    d.keys("Alt+F7");
    assert!(d.screen().contains("Which Name?"), "{}", d.screen());
    d.keys("Enter");
    assert_eq!(d.app.leads.name, "plant");
    assert_eq!(d.app.leads.places.len(), 4, "the definition and three uses in the agent's folder");
}

#[test]
fn names_can_be_followed_in_a_branch_that_is_nowhere_on_disk() {
    let mut d = garden();
    git(&d.home, &["switch", "-q", "-c", "loose"]);
    put(&d.home, "src/far.rs", "\n\npub fn dig() {}\n");
    put(&d.home, "src/pot.rs", "pub fn plant(n: u8) {\n    dig()\n}\n");
    save(&d.home, "Dig first");
    git(&d.home, &["switch", "-q", "main"]);
    d.look();
    let w = d.app.review.works.iter().position(|w| w.branch == "loose").unwrap();
    assert!(d.app.review.works[w].folder.is_none());
    d.choose_work("loose");
    let file = |d: &Desk| {
        d.app
            .review
            .rows
            .iter()
            .position(|x| matches!(x, ReviewRow::File(v, f) if *v == w && d.app.review.works[w].files[*f].0.path == "src/pot.rs"))
    };
    if file(&d).is_none() {
        d.keys("Enter")
    }
    d.app.review.list.sel = file(&d).unwrap();
    d.keys("Enter");
    let Body::Diff(v) = &mut d.app.tab_mut().unwrap().body else { panic!() };
    v.sel = v.lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.new == Some(1))).unwrap();
    d.keys("Ctrl+B");
    let t = d.app.tab().unwrap();
    let v = t.diff().expect("there is no file, so a comparison opens");
    assert_eq!(t.path, "src/far.rs");
    assert!(matches!(v.lines[v.sel], DiffLine::Code(r) if r.new == Some(2)));
    assert!(!d.home.join("src/far.rs").exists());
}

#[test]
fn a_click_with_ctrl_follows_a_name() {
    let mut d = garden();
    d.caret("src/main.rs", 1, 1);
    let r = d.find(Target::Text(Pane::Editor, 4, 0));
    d.mouse(Mouse::Follow, r.x + 6, r.y);
    assert_eq!(d.place(), ("src/bed.rs".into(), 2, 8));
    // In a comparison, a click chooses the word, and the menu follows it.
    put(&d.home, "src/main.rs", "use crate::bed::plant;\n\nfn main() {\n    let n = 3;\n    plant(n + 1);\n}\n");
    d.look();
    d.keys("Alt+0");
    d.app.commit.list.sel = d.app.commit.rows.iter().position(|r| r.leaf).unwrap();
    d.keys("Enter");
    let k = d.app.tab().unwrap().diff().unwrap().lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.new == Some(4))).unwrap();
    let r = d.find(Target::Code(k, false, 0));
    d.mouse(Mouse::Menu, r.x + 5, r.y);
    d.item(Cmd::Definition);
    assert_eq!(d.place(), ("src/bed.rs".into(), 2, 8));
}

#[test]
fn a_clicked_word_does_not_outlive_its_line() {
    let mut d = garden();
    put(&d.home, "src/main.rs", "use crate::bed::plant as sow;\n}\nfn a_much_longer_line() {}\n");
    git(&d.home, &["add", "-A"]);
    git(&d.home, &["commit", "-qm", "Shorter"]);
    put(&d.home, "src/main.rs", "use crate::bed::plant;\n}\nfn a_much_longer_line() {}\n");
    d.look();
    d.keys("Alt+0");
    d.app.commit.list.sel = d.app.commit.rows.iter().position(|r| r.leaf).unwrap();
    d.keys("Enter");
    let r = d.find(Target::Code(2, false, 0));
    d.mouse(Mouse::Press, r.x + 10, r.y);
    d.mouse(Mouse::Release, r.x + 10, r.y);
    // In one column, the short line takes the place of the long one.
    d.keys("U");
    assert!(d.screen().contains("a_much_longer_line"));
    d.keys("U");
    assert!(d.app.tab().unwrap().diff().unwrap().word.is_none())
}

#[test]
fn the_structure_of_a_file_opens_where_you_are() {
    let mut d = garden();
    d.caret("src/tree.rs", 8, 1);
    for keys in ["Ctrl+F12", "Ctrl+L", "Ctrl+N s"] {
        d.keys(keys);
        assert!(matches!(d.app.mode, Mode::Pick { sel: 1, .. }), "{keys}: the function around the caret is chosen");
        assert!(d.screen().contains("File Structure") && d.screen().contains("function, line 7"));
        d.keys("Esc")
    }
    d.keys("Ctrl+L");
    d.write("thr");
    d.keys("Enter");
    assert_eq!(d.place(), ("src/tree.rs".into(), 11, 4));
    d.keys("Ctrl+O");
    assert_eq!(d.place(), ("src/tree.rs".into(), 8, 1));
    d.app.open_file("README.md", None);
    d.settle();
    d.keys("Ctrl+L");
    assert!(d.screen().contains("heading, line 1"), "prose has an outline too");
}

#[test]
fn syntax_errors_show_up_while_typing_and_old_ones_step_back() {
    let mut d = garden();
    d.caret("src/tree.rs", 4, 13);
    assert_eq!(d.app.mistakes(), 0);
    d.keys("Backspace");
    assert_eq!((d.app.mistakes(), d.app.mistake_here().map(|w| w.what).as_deref()), (1, Some("This “(” is never closed")));
    assert!(d.screen().contains("✗ 1 error F2") && d.screen().contains("✗ This “(” is never closed"), "{}", d.screen());
    d.keys("Ctrl+Home F2");
    assert_eq!(d.place(), ("src/tree.rs".into(), 4, 10));
    d.keys("Right Right");
    d.write(")");
    assert_eq!((d.app.mistakes(), d.app.mistake_here()), (0, None));
    // What was committed like this is most likely something that Hexcomb doesn't know.
    put(&d.home, "src/odd.rs", "fn a() {\n    b(;\n}\n");
    save(&d.home, "Odd");
    d.look();
    d.caret("src/odd.rs", 2, 1);
    assert_eq!(d.app.mistakes(), 0);
    assert!(d.app.mistake_here().unwrap().what.contains("in the last commit"));
    d.keys("Ctrl+Home F2");
    assert_eq!(d.place().1, 2, "but it can still be found");
}

#[test]
fn a_file_that_an_agent_broke_stands_out() {
    let mut d = garden();
    let a = d.agent("a");
    put(&a, "src/new.rs", "fn new() {\n    if ready {\n        go()\n}\n");
    save(&a, "Almost done");
    d.look();
    let w = d.app.review.works.iter().find(|w| w.branch == "agent/a").unwrap();
    assert_eq!(w.broken.iter().collect::<Vec<_>>(), [(&"src/new.rs".to_string(), &1)]);
    d.choose_work("agent/a");
    assert!(d.screen().contains("✗1"), "{}", d.screen());
    d.app.run(Cmd::NextToReview);
    d.settle();
    while d.app.tab().unwrap().path != "src/new.rs" {
        d.keys("F8")
    }
    d.keys("Home F2");
    assert_eq!(d.app.mistake_here().map(|w| w.what).as_deref(), Some("This “{” is never closed"));
    assert!(d.screen().contains("✗ This “{” is never closed"));
}

#[test]
fn everything_that_loads_is_listed_and_can_be_stopped() {
    let mut d = garden();
    d.caret("src/main.rs", 5, 6);
    // The jobs are held back, so everything stays under way.
    d.app.run(Cmd::Reload);
    d.app.run(Cmd::Fetch);
    d.app.press(Press::parse("Alt+F7").unwrap());
    let quick: Vec<_> = d.app.loading().iter().map(|t| t.name.clone()).collect();
    assert_eq!(quick, ["Fetching…"], "what may be done in a moment isn't shown yet");
    assert!(d.app.next_tick() <= Instant::now() + Duration::from_millis(300), "the screen is drawn again when it is");
    std::thread::sleep(Duration::from_millis(320));
    assert_eq!(d.app.loading().len(), 4);
    assert!(d.screen().contains("⟳ Reading the names of all files, and 3 more"), "{}", d.screen());
    let r = d.find(Target::Run(Cmd::Tasks));
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    let s = d.screen();
    for t in ["Reading the names of all files", "Reading the history", "Fetching…", "Looking for usages"] {
        assert!(s.contains(t), "{t}\n{s}")
    }
    let i = d.app.tasks.iter().position(|t| t.can_stop()).unwrap();
    d.app.press(Key::Char('x').into());
    assert!(d.note().contains("can't be stopped"));
    let r = d.find(Target::Button(i));
    d.app.mouse(Mouse::Press, r.x, r.y, false);
    assert_eq!(d.app.tasks.len(), 3);
    d.keys("Esc");
    assert!(d.app.tasks.is_empty() && d.app.leads.places.is_empty(), "the rest finishes, and the stopped one stays silent");
    d.keys("Ctrl+N t");
    assert!(d.screen().contains("Nothing is loading"));
}

/// A history where a branch starts early, waits for a long time, and is merged late. Newest first:
/// the merge, 50 commits on main, the branch's only commit, and the commit that both come from.
fn long_lines() -> Desk {
    let mut d = Desk::new();
    let mut s = String::from("blob\nmark :900\ndata 1\nx\n");
    for i in 1..=53 {
        let (name, from) = match i {
            1 => ("Plant the first tree".to_string(), String::new()),
            2 => ("Draw a map".into(), "from :1\n".into()),
            3 => ("Water number 3".into(), "from :1\n".into()),
            53 => ("Merge the map".into(), "from :52\nmerge :2\n".into()),
            _ => (format!("Water number {i}"), format!("from :{}\n", i - 1)),
        };
        let r = if i == 2 { "map" } else { "main" };
        s += &format!(
            "commit refs/heads/{r}\nmark :{i}\ncommitter Sam <s@example.com> {} +0000\ndata {}\n{name}\n{from}M 100644 :900 f{i}\n\n",
            1_700_000_000 + i * 60,
            name.len()
        );
    }
    let far = d.top.join("far");
    fs::create_dir_all(&far).unwrap();
    git(&far, &["init", "-q", "-b", "main"]);
    let mut c =
        Command::new("git").arg("-C").arg(&far).args(["fast-import", "--quiet"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut c.stdin.take().unwrap(), s.as_bytes()).unwrap();
    assert!(c.wait().unwrap().success());
    git(&far, &["reset", "-q", "--hard"]);
    let far = hexcomb_app::git::real(&far).unwrap();
    let repo = Repo::open(&far).unwrap();
    let term = Terminal { every_key: true, ..Terminal::default() };
    d.app = App::new(far.clone(), Some(repo.clone()), Some(d.top.join("far-notes")), term, Keymap::default());
    d.app.size = (160, 40);
    d.bench = Bench::new(far, Some(repo), d.app.grammars.clone(), d.app.toolbox.clone());
    if d.app.dialog.is_some() {
        d.keys("Enter")
    }
    d.settle();
    d.app.go(Pane::Log);
    d
}

#[test]
fn long_lines_in_the_log_can_be_followed_with_keys() {
    let mut d = long_lines();
    let here = |d: &Desk| d.app.selected_commit().unwrap().subject.clone();
    assert_eq!((d.app.log.graph.len(), here(&d).as_str()), (53, "Merge the map"));
    assert!(d.screen().contains("↓ Draw a map · Sam"), "the bottom line says where the arrow leads");
    d.keys("Shift+Right");
    assert_eq!(here(&d), "Draw a map");
    assert!(d.screen().contains("↑ Merge the map · Sam"));
    d.keys("Backspace");
    assert_eq!(here(&d), "Merge the map");
    d.keys("Right");
    assert_eq!(here(&d), "Water number 52", "the first parent is the commit before");
    d.keys("Shift+Right");
    assert_eq!((here(&d).as_str(), d.note()), ("Water number 52", "This commit isn't a merge"));
    d.keys("Left");
    assert_eq!(here(&d), "Merge the map");
    // From the oldest commit up again: its line goes on in the branch or in main, and both lead to the top.
    d.keys("End");
    assert_eq!(here(&d), "Plant the first tree");
    d.keys("Right");
    assert_eq!((here(&d).as_str(), d.note()), ("Plant the first tree", "This is where the history starts"));
    d.keys("Left Left");
    assert!(["Merge the map", "Water number 4"].contains(&here(&d).as_str()), "{}", here(&d));
    d.keys("Home Left");
    assert_eq!((here(&d).as_str(), d.note()), ("Merge the map", "Nothing newer was made from this commit"));
    // While searching, Backspace belongs to the search.
    d.write("wate");
    let at = here(&d);
    d.keys("Backspace");
    assert_eq!((d.app.find.as_str(), here(&d)), ("wat", at));
    d.keys("Esc");
    // All jumps can be taken back, and then it says so.
    for _ in 0..12 {
        d.keys("Backspace")
    }
    assert_eq!(d.note(), "There is no jump to go back to");
}

#[test]
fn long_lines_in_the_log_can_be_followed_with_a_click() {
    let mut d = long_lines();
    let here = |d: &Desk| d.app.selected_commit().unwrap().subject.clone();
    let s = d.screen();
    assert!(s.contains('↓') && !s.contains('↑'), "{s}");
    let branch = d.app.log.graph.len() - 2;
    d.click(Target::Jump(0, branch as u32));
    assert_eq!(here(&d), "Draw a map");
    assert!(d.screen().contains('↑'), "the other end of the line is in view");
    d.click(Target::Jump(branch, 0));
    assert_eq!(here(&d), "Merge the map");
    // A filter leaves out most commits. What is close together then needs no arrow.
    d.app.run(Cmd::FilterPath);
    d.write("f2");
    d.keys("Enter");
    assert_eq!((d.app.log.graph.len(), here(&d).as_str()), (1, "Draw a map"));
    d.keys("Right");
    assert_eq!(d.note(), "The commit before this one isn't in the filtered list");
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

// ---- Changing a file in the middle of a comparison ----------------------------------------------------------------------------
const BEDS: &str = "one = 1\n\ntwo = 2\n\nthree = 3\n\nfour = 4\n";
impl Desk {
    /// A comparison of the working folder with three changed places in one file.
    fn beds() -> Desk {
        let d = Desk::new();
        put(&d.home, "beds.toml", BEDS);
        save(&d.home, "Beds");
        put(&d.home, "beds.toml", &BEDS.replace("= 1", "= 10").replace("= 2", "= 20").replace("= 4", "= 40"));
        d.compared("beds.toml")
    }
    /// Opens the comparison of a file from the Commit window.
    fn compared(mut self, path: &str) -> Desk {
        self.look();
        self.app.go(Pane::Commit);
        let at = |a: &App| a.commit.rows.iter().position(|r| r.leaf && a.commit.status[r.files[0]].path == path);
        self.app.commit.list.sel = at(&self.app).unwrap();
        self.keys("Enter");
        self
    }
    fn diff(&self) -> &hexcomb_app::DiffView {
        self.app.tab().unwrap().diff().unwrap()
    }
}

#[test]
fn your_own_side_of_a_comparison_can_be_edited() {
    let mut d = Desk::beds();
    d.keys("x");
    assert_eq!(d.note(), "Press E or Enter to edit this file here");
    d.keys("F7 Enter End");
    // Letters that otherwise mean something are just letters now, and so is Space.
    d.write(" u r e c");
    assert_eq!(d.diff().data.new.line(2), "two = 20 u r e c");
    let s = d.screen();
    assert!(s.contains("two = 20 u r e c") && s.contains("Not saved") && s.contains("3:17"), "{s}");
    assert!(d.on_disk("beds.toml").contains("two = 20\n"), "nothing is saved behind the user's back");
    // A place without a change becomes one, and one that is put right disappears.
    d.keys("Down Down End Backspace");
    d.write("33");
    assert_eq!(d.diff().data.changes.len(), 4);
    d.keys("Backspace Backspace");
    d.write("3");
    assert_eq!(d.diff().data.changes.len(), 3);
    d.keys("Ctrl+S");
    assert!(d.on_disk("beds.toml").contains("two = 20 u r e c\n\nthree = 3\n") && !d.app.tab().unwrap().dirty());
    // F7 takes the caret along. After Esc, single keys mean what they always mean.
    d.keys("F7");
    d.write("# ");
    assert_eq!(d.diff().data.new.line(6), "# four = 40");
    d.keys("Ctrl+Z Ctrl+Z Esc U");
    assert!(d.diff().unified && !d.diff().writes());
    // Below the last line there is room for one more.
    d.keys("U Ctrl+End");
    d.app.tab_mut().unwrap();
    d.keys("End Enter Ctrl+End");
    d.write("five = 5");
    d.keys("Ctrl+S");
    assert!(d.on_disk("beds.toml").ends_with("four = 40\nfive = 5"));
    assert_eq!(d.diff().data.staged, [false; 3]);
}

#[test]
fn a_single_change_can_be_rolled_back() {
    let mut d = Desk::beds();
    let text = |a, b, c| BEDS.replace("= 1", a).replace("= 2", b).replace("= 4", c);
    d.keys("F7 R");
    assert_eq!(d.on_disk("beds.toml"), text("= 10", "= 2", "= 40"));
    assert_eq!(d.note(), "Rolled back this change. Ctrl+Z brings it back");
    d.keys("Ctrl+Z");
    assert_eq!((d.on_disk("beds.toml"), d.note()), (text("= 10", "= 20", "= 40"), "The change is back"));
    d.keys("Ctrl+Shift+Z");
    assert_eq!(d.on_disk("beds.toml"), text("= 10", "= 2", "= 40"));
    // By clicking its arrow, wherever the cursor is.
    assert!(d.screen().contains('»'));
    d.click(Target::Back(1));
    assert_eq!(d.on_disk("beds.toml"), text("= 10", "= 2", "= 4"));
    d.keys("Shift+F7 Ctrl+Alt+Z");
    assert_eq!(d.on_disk("beds.toml"), BEDS);
    assert!(d.screen().contains("There is nothing left to compare."));
    assert_eq!(git(&d.home, &["status", "--porcelain"]), "");
    d.keys("R");
    assert!(d.note().starts_with("Move to a change first"), "{}", d.note());
    // The way back works as long as the comparison is open.
    d.keys("Ctrl+Z Ctrl+Z Ctrl+Z Ctrl+Z");
    assert_eq!((d.on_disk("beds.toml"), d.note()), (text("= 10", "= 20", "= 40"), "There is nothing to undo here"));
}

#[test]
fn rolling_back_a_ticked_change_unticks_it() {
    let mut d = Desk::beds();
    // Space ticks a change and goes to the next one.
    d.keys("Space Space");
    assert_eq!(d.diff().data.staged, [true, true, false]);
    d.keys("Shift+F7 R");
    assert_eq!((d.diff().data.staged.clone(), d.diff().data.mixed), (vec![true, false], false));
    let ready = git(&d.home, &["show", ":beds.toml"]);
    assert!(ready.contains("one = 10") && ready.contains("two = 2\n") && ready.contains("four = 4\n"), "{ready}");
    // Ticking saves first, because Git takes what is on the disk.
    d.keys("F7 E End");
    d.write("0");
    d.keys("Esc Space");
    assert!(d.on_disk("beds.toml").contains("four = 400"));
    assert!(git(&d.home, &["show", ":beds.toml"]).contains("four = 400"));
}

#[test]
fn only_files_that_exist_can_be_edited_in_a_comparison() {
    let mut d = Desk::new();
    put(&d.home, "new.toml", "a = 1\n");
    fs::remove_file(d.home.join("log.txt")).unwrap();
    d = d.compared("new.toml");
    assert!(!d.screen().contains('»'), "all of it is one change");
    d.keys("R");
    assert_eq!(d.note(), "All of this file is new. Roll it back in the Commit window to remove it");
    d.keys("E End");
    d.write("0");
    d.keys("Ctrl+S");
    assert_eq!(d.on_disk("new.toml"), "a = 10\n");
    d = d.compared("log.txt");
    d.keys("E");
    assert_eq!(d.note(), "This file was deleted, so there is nothing to change");
    // History stays as it was.
    d.keys("Alt+9");
    d.app.go(Pane::Log);
    d.keys("Enter Enter E");
    assert_eq!(d.note(), "This is history. F4 opens the file as it is now");
    assert!(!d.screen().contains('»'));
    // An agent's folder can be changed like one's own, but a click there only chooses a line.
    d.app.go(Pane::Review);
    d.settle();
    let tree = |a: &App, r: &ReviewRow| matches!(r, ReviewRow::File(w, f) if a.review.works[*w].files[*f].0.path == "src/tree.rs");
    d.app.review.list.sel = d.app.review.rows.iter().position(|r| tree(&d.app, r)).unwrap();
    d.keys("Enter");
    assert_eq!(d.diff().file.path, "src/tree.rs");
    let r = d.find(Target::Code(3, false, 0));
    d.mouse(Mouse::Press, r.x + 5, r.y);
    d.mouse(Mouse::Release, r.x + 5, r.y);
    assert!(!d.diff().writes());
    d.keys("R");
    let theirs = fs::read_to_string(d.agent("a").join("src/tree.rs")).unwrap();
    assert!(theirs.contains("plant(1)") && theirs.contains("plant(30)"), "{theirs}");
}

#[test]
fn an_edited_comparison_never_loses_anything() {
    let mut d = Desk::beds();
    // Someone else changes the file while it is only looked at. That comes first.
    put(&d.home, "beds.toml", &BEDS.replace("= 3", "= 30"));
    d.keys("R");
    assert_eq!(d.note(), "This file has just changed. Look at it again first");
    assert_eq!((d.on_disk("beds.toml"), d.diff().data.changes.len()), (BEDS.replace("= 3", "= 30"), 1));
    d.keys("F7 E End");
    d.write("0");
    // Now it changes with something unsaved here. Hexcomb asks which one to keep.
    std::thread::sleep(std::time::Duration::from_millis(20));
    put(&d.home, "beds.toml", &BEDS.replace("= 3", "= 31 # agent"));
    d.look();
    assert!(d.screen().contains("three = 300"), "what was typed is still there");
    d.keys("Ctrl+S");
    assert!(d.asked().contains("This file changed on disk"));
    d.keys("Esc");
    // Another comparison doesn't take the place of this one, and closing asks.
    put(&d.home, "README.md", "# More trees\n");
    d = d.compared("README.md");
    assert_eq!(d.app.tabs.len(), 2);
    let i = d.app.tabs.iter().position(|t| t.path == "beds.toml").unwrap();
    d.app.tab = i;
    d.keys("Ctrl+W");
    assert!(d.asked().contains("Save beds.toml"), "{}", d.asked());
    d.keys("Esc Ctrl+Q");
    assert!(d.asked().contains("beds.toml"), "{}", d.asked());
    d.keys("Esc Esc");
    // The same file in a tab of its own knows that there is something unsaved elsewhere only when it is saved.
    d.app.open_file("README.md", None);
    d.keys("End");
    d.write("!");
    d.app.tab = d.app.tabs.iter().position(|t| t.path == "README.md" && t.diff().is_some()).unwrap();
    d.keys("E");
    assert!(d.note().starts_with("This file has changes in a tab of its own"), "{}", d.note());
}

#[test]
fn a_click_puts_the_caret_into_your_own_side() {
    let mut d = Desk::beds();
    let r = d.find(Target::Code(2, false, 0));
    d.mouse(Mouse::Press, r.x + 6, r.y);
    d.mouse(Mouse::Release, r.x + 6, r.y);
    d.write("1");
    assert_eq!(d.diff().data.new.line(2), "two = 120");
    // Dragging selects, and typing replaces that.
    let (a, b) = (d.find(Target::Code(2, false, 0)), d.find(Target::Code(4, false, 0)));
    d.mouse(Mouse::Press, a.x, a.y);
    d.mouse(Mouse::Drag, b.x + 5, b.y);
    d.mouse(Mouse::Release, b.x + 5, b.y);
    d.write("X");
    assert_eq!(d.diff().data.new.line(2), "X = 3");
    d.keys("Ctrl+Z");
    assert_eq!(d.diff().data.new.line(2), "two = 120");
    // A click on the other side ends it.
    let r = d.find(Target::Code(2, true, 0));
    d.mouse(Mouse::Press, r.x + 2, r.y);
    d.mouse(Mouse::Release, r.x + 2, r.y);
    assert!(!d.diff().writes() && d.app.tab().unwrap().dirty());
    d.keys("Ctrl+S");
    assert!(d.on_disk("beds.toml").contains("two = 120"));
}

/// Edits, rolls back, undoes, ticks and saves in any order, while someone else changes the file too. What is on the screen, in
/// memory and on the disk must always fit together.
fn random_edits_in_a_comparison(part: u64) {
    let mut seed = 0x6a09_e667 * (part + 1);
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let keys = "E E Enter Enter Esc Esc R R Ctrl+Z Ctrl+Z Ctrl+Shift+Z Space F7 F7 Shift+F7 U Up Down Down Left Right Home End Ctrl+Home Ctrl+End \
        PageUp Shift+Down Shift+Right Ctrl+A Ctrl+X Ctrl+D Ctrl+Y Ctrl+/ Ctrl+S Tab Shift+Tab Backspace Delete a 漢 { Ctrl+Alt+Z Ctrl+C F2 F3 Alt+0";
    let keys: Vec<Press> = keys.split_whitespace().filter(|k| *k != "PageUp").map(|k| Press::parse(k).unwrap()).collect();
    let mut d = Desk::beds();
    let endings = if part.is_multiple_of(2) { "\n" } else { "\r\n" };
    for round in 0..5 {
        d.app.size = (next(180) as u16 + 20, next(40) as u16 + 10);
        for step in 0..160 {
            if next(5) == 0 {
                let m = [Mouse::Press, Mouse::Press, Mouse::Press, Mouse::Drag, Mouse::Release, Mouse::Wheel(3), Mouse::Wheel(-3)][next(7)];
                let (x, y) = (next(d.app.size.0 as usize) as u16, next(d.app.size.1 as usize) as u16);
                d.app.mouse(m, x, y, next(5) == 0);
                d.settle()
            } else {
                d.press(keys[next(keys.len())])
            }
            if next(40) == 0 {
                let t = BEDS.replace("= 3", &format!("= {round}{step}")).replace('\n', endings);
                put(&d.home, "beds.toml", &t);
                d.app.tick();
                d.settle()
            }
            (d.app.quit, d.app.dialog) = (false, None);
            if !matches!(d.app.mode, Mode::Work) {
                d.app.mode = Mode::Work
            }
            d.screen();
            let Some(i) = d.app.tabs.iter().position(|t| t.path == "beds.toml" && t.diff().is_some()) else {
                d.app.tabs.clear();
                put(&d.home, "beds.toml", &BEDS.replace("= 1", "= 11"));
                d = d.compared("beds.toml");
                continue;
            };
            d.app.tab = i;
            d.app.focus = Pane::Editor;
            let (dirty, x) = (d.app.tabs[i].dirty(), d.diff());
            let Some(e) = &x.edit else { continue };
            let plain = |t: &str| t.replace("\r\n", "\n");
            assert_eq!(plain(&e.buffer.text()), plain(x.data.new.raw()));
            assert_eq!(x.data.changes, hexcomb_app::diff::changes(&x.data.old, &x.data.new));
            assert_eq!(x.data.staged.len(), x.data.changes.len());
            if x.writes() {
                let DiffLine::Code(r) = x.lines[x.sel] else { panic!("the caret is on a comment") };
                assert_eq!(r.new, Some(e.buffer.caret.line));
            }
            if !dirty && !e.clash {
                // Someone else's change may be a moment old.
                let there = d.on_disk("beds.toml");
                if there != d.diff().edit.as_ref().unwrap().buffer.text() {
                    d.look();
                    assert_eq!(d.diff().edit.as_ref().map(|e| e.buffer.text()), Some(d.on_disk("beds.toml")));
                }
            }
        }
    }
}
#[test]
fn random_edits_always_fit_together_1() {
    (0..3).for_each(random_edits_in_a_comparison)
}
#[test]
fn random_edits_always_fit_together_2() {
    (3..6).for_each(random_edits_in_a_comparison)
}

/// Git says whether a file is really back to what it was, whatever its line endings are and in whatever order it happens.
#[test]
fn rolling_back_every_change_gives_the_committed_file() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut d = Desk::new();
    for round in 0..24 {
        let crlf = round % 3 == 1;
        let mut make = |lines: usize| {
            let t: String =
                (0..lines).map(|_| ["a\n", "b\n", "\n", "    c\n", "é 漢\n"][next(5)]).collect::<String>() + ["", "end"][next(2)];
            if crlf { t.replace('\n', "\r\n") } else { t }
        };
        let (old, new) = (make(9) + "x", make(10));
        put(&d.home, "r.txt", &old);
        save(&d.home, "Next");
        put(&d.home, "r.txt", &new);
        if git(&d.home, &["status", "--porcelain"]).is_empty() {
            continue;
        }
        d.app.tabs.clear();
        d = d.compared("r.txt");
        if next(2) == 0 {
            d.keys("Space")
        }
        let mut steps = 0;
        while let Some(n) = Some(d.diff().data.changes.len()).filter(|n| *n > 0) {
            d.click(Target::Back(next(n)));
            steps += 1;
            assert!(steps < 40, "{old:?} to {new:?}");
        }
        assert_eq!(d.on_disk("r.txt"), old, "from {new:?}");
        // Everything can be brought back as well, one step at a time.
        (0..steps).for_each(|_| d.keys("Ctrl+Z"));
        assert_eq!(d.on_disk("r.txt"), new, "from {old:?}");
        git(&d.home, &["checkout", "-q", "HEAD", "--", "r.txt"]);
    }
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
        Key::F(2),
        Key::F(4),
        Key::F(6),
        Key::F(7),
        Key::F(8),
        Key::F(10),
        Key::F(12),
    ];
    let chars: Vec<char> = "abcefiklmnopuwxyz/?+-[]0129 .é漢".chars().collect();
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
            if next(4) == 0 {
                let by = [-3, 3][next(2)];
                let m = [
                    Mouse::Press,
                    Mouse::Press,
                    Mouse::Press,
                    Mouse::Drag,
                    Mouse::Release,
                    Mouse::Follow,
                    Mouse::Menu,
                    Mouse::Middle,
                    Mouse::Wheel(by),
                    Mouse::Sideways(by),
                ][next(10)];
                let (x, y) = (next(d.app.size.0 as usize + 2) as u16, next(d.app.size.1 as usize + 2) as u16);
                d.app.mouse(m, x, y, p.shift);
                d.settle()
            } else {
                d.press(p)
            }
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

/// The same in the middle of a merge, mostly with the keys that mean something there.
fn random_keys_in_a_merge(part: u64) {
    let mut seed = 0x51_7cc1 * (part + 1);
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let keys =
        ["y", "t", "b", "e", "u", "x", "é", "Ctrl+Z", "Ctrl+R", "Ctrl+S", "Enter", "Esc", "Tab", "F7", "Shift+F7", "F8", "Up", "Down"];
    let more = [
        "Left",
        "Right",
        "Home",
        "End",
        "Shift+Down",
        "Shift+F10",
        "F10",
        "Ctrl+K",
        "Space",
        "Ctrl+C",
        "Ctrl+A",
        "Backspace",
        "Ctrl+F",
        "F4",
    ];
    for _ in 0..3 {
        let mut d = Desk::torn();
        d.start_merge();
        d.app.size = [(200, 50), (100, 30), (60, 20), (24, 9)][next(4)];
        let mut s = Screen::new(TestBackend::new(d.app.size.0, d.app.size.1)).unwrap();
        for _ in 0..250 {
            match next(5) {
                0 => {
                    let m = [Mouse::Press, Mouse::Press, Mouse::Release, Mouse::Menu, Mouse::Wheel(3), Mouse::Wheel(-3)][next(6)];
                    let (x, y) = (next(d.app.size.0 as usize) as u16, next(d.app.size.1 as usize) as u16);
                    d.app.mouse(m, x, y, false);
                    d.settle()
                }
                1 => d.keys(more[next(more.len())]),
                _ => d.keys(keys[next(keys.len())]),
            }
            s.draw(|f| draw(f, &mut d.app)).unwrap();
            if let Some(m) = d.app.tab().and_then(|t| t.merge()).filter(|m| m.ready) {
                assert!(m.sel < m.lines.len().max(1) && m.merge.takes.len() == m.merge.chunks.len())
            }
            if d.app.quit {
                break;
            }
        }
        // Whatever was pressed, a saved file never contains a conflict that nobody answered.
        for f in ["notes.md", "src/tree.rs"] {
            let open = git(&d.home, &["ls-files", "-u", "--", f]);
            assert_eq!(open.is_empty(), !d.on_disk(f).contains("<<<<<<<"), "{f}\n{open}")
        }
    }
}
#[test]
fn random_keys_in_a_merge_1() {
    random_keys_in_a_merge(1)
}
#[test]
fn random_keys_in_a_merge_2() {
    random_keys_in_a_merge(2)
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

/// The whole of a bundled file is often one line. If every place in the list kept all of it, a large one would fill the memory.
#[test]
fn usages_in_a_bundled_file_keep_only_what_is_shown() {
    let mut d = Desk::new();
    let many: String = (0..500).map(|i| format!("e(e.a{i});")).collect();
    put(&d.home, "bundle.js", &format!("function f(e){{{many}}}\n"));
    d.caret("bundle.js", 1, 12);
    d.keys("Alt+F7");
    let all = &d.app.leads.places;
    assert_eq!(all.len(), 1001);
    assert!(all.iter().all(|p| p.text.len() < 400 && &p.text[p.mark.clone()] == "e"));
}

#[test]
fn a_filtered_log_opens_at_once_and_keeps_its_place() {
    let mut d = Desk::new();
    for n in 1..9 {
        put(&d.home, "log.txt", &format!("{n}\n"));
        save(&d.home, &format!("Water {n}"));
    }
    d.look();
    // Nothing is open, and the log is the first window. Its main filter must not ask for a file.
    d.app.go(Pane::Log);
    assert!(d.app.tabs.is_empty());
    d.keys("Ctrl+F");
    d.write("Water");
    d.keys("Enter Down Down Down");
    let here = |d: &Desk| d.app.selected_commit().map(|c| c.subject.clone());
    assert_eq!((here(&d).as_deref(), d.app.log.graph.len()), (Some("Water 5"), 8), "{} {}", d.note(), d.asked());
    // An agent commits, once something that fits and once something that doesn't.
    for (n, more) in [("Water 9", 9), ("Weed", 9)] {
        put(&d.home, "log.txt", n);
        save(&d.home, n);
        d.look();
        assert_eq!((here(&d).as_deref(), d.app.log.graph.len()), (Some("Water 5"), more));
    }
    // Another filter starts at the top.
    d.keys("Ctrl+F Ctrl+A");
    d.write("W");
    d.keys("Enter");
    assert_eq!(here(&d).as_deref(), Some("Weed"));
}

#[test]
fn nobody_loses_a_message_or_marks_without_a_word() {
    let mut d = Desk::new();
    d.app.go(Pane::Message);
    d.write("Plant");
    // Something else is where Hexcomb keeps its notes, so nothing can be saved there.
    let notes = d.top.join("notes");
    fs::rename(&notes, d.top.join("notes before")).unwrap();
    fs::write(&notes, "").unwrap();
    d.keys("Ctrl+Q");
    assert!(d.asked().contains("Quit without your commit message?") && !d.app.quit);
    d.keys("Enter");
    assert!(!d.app.quit && d.app.commit.message.text() == "Plant", "a quick Enter stays");
    d.keys("Ctrl+Q");
    d.button("Quit");
    assert!(d.app.quit);
    fs::remove_file(&notes).unwrap();
    fs::rename(d.top.join("notes before"), &notes).unwrap();

    let file = d.app.notes.file().unwrap().to_path_buf();
    fs::write(&file, "{").unwrap();
    let again = Desk::open(d.top.clone(), d.home.clone(), false);
    assert!(again.note().contains("can't be read") && again.note().contains(file.to_str().unwrap()), "{}", again.note());
    std::mem::forget(again);
}

/// A mistake in Hexcomb can end a job at any point. Here each kind of answer breaks off its job once.
#[test]
fn a_job_that_breaks_off_is_answered_and_the_next_one_works() {
    let d = Desk::new();
    let repo = Repo::open(&d.home).unwrap();
    let mut app = App::new(d.home.clone(), Some(repo.clone()), Some(d.top.join("notes")), Terminal::default(), Keymap::default());
    app.size = (200, 56);
    let (tx, rx) = channel();
    let broken = std::sync::Arc::new(Mutex::new(HashSet::new()));
    let seen = broken.clone();
    let send = move |e: Event| {
        thread_local! {
            static SPARE: Cell<bool> = const { Cell::new(false) };
        }
        let what = format!("{e:?}").split(['(', ' ']).next().unwrap().to_string();
        // What comes right after is about the job that broke off, and that must arrive.
        if what == "Pulsed" || SPARE.replace(false) || !seen.lock().unwrap().insert(what.clone()) {
            return drop(tx.send(e));
        }
        SPARE.set(true);
        panic!("broken on purpose: {what}")
    };
    let runner = Runner::new(d.home.clone(), Some(repo), app.grammars.clone(), app.toolbox.clone(), send);
    let started = Instant::now();
    let whole = |a: &App| {
        let all = ["History", "Status", "Review", "Files", "Ignored"].iter().all(|e| broken.lock().unwrap().contains(*e));
        let log = a.log.history.complete && a.log.problem.is_none() && a.commit.loaded && a.names_ready;
        all && log && a.review.works.len() == 3 && a.review.problem.is_none() && a.tasks.is_empty()
    };
    // Only then is the review asked for more than once.
    app.left = Some(Left::Review);
    let mut looked = false;
    // Everything is asked for again and again, as a person would.
    while !whole(&app) {
        assert!(started.elapsed() < Duration::from_secs(30), "something never came back: {:?}", broken.lock().unwrap());
        for j in app.jobs.drain(..) {
            runner.submit(j)
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(e) => {
                looked |= matches!(e, Event::Pulsed { .. });
                app.take(e)
            }
            // Asking again earlier would only stop the look that is going on.
            Err(_) if looked => {
                looked = false;
                app.run(Cmd::Reload);
                app.tick()
            }
            Err(_) => {}
        }
    }
}

/// The same app with its real threads, where answers arrive in any order.
#[test]
fn threads_deliver_everything_and_stop_when_asked() {
    let d = Desk::new();
    let repo = Repo::open(&d.home).unwrap();
    let mut app = App::new(d.home.clone(), Some(repo.clone()), Some(d.top.join("notes")), Terminal::default(), Keymap::default());
    app.size = (200, 56);
    let (tx, rx) = channel();
    let runner = Runner::new(d.home.clone(), Some(repo), app.grammars.clone(), app.toolbox.clone(), move |e| drop(tx.send(e)));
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
