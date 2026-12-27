//! The project that most tests use: an orchard with two agents at work, and what a person does in it.
#![allow(dead_code)] // Every file of tests uses another part.
use crate::desk::{Desk, Folder, How, git, init, put, save};
use hexcomb_app::{Body, MergeView, Mode, Mouse, Pane, ReviewRow, Target, keys::Cmd, menu};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const TREE: &str = "use std::fs;\n\nfn one() {\n    plant(1);\n}\n\nfn two() {\n    plant(2);\n}\n\nfn three() {\n    plant(3);\n}\n";

pub const OURS: &str = "use std::fs;\n\nfn one() {\n    plant(11);\n}\n\nfn two() {\n    plant(2);\n}\n\nfn three() {\n    plant(33);\n}\n";

impl Desk {
    /// `main` plus two agents in folders of their own. The first one changed two places in one file and added another.
    pub fn new() -> Desk {
        let top = Folder::new("flow");
        let home = top.join("project");
        init(&home);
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
        Desk::open(&top, &home, true)
    }
    pub fn open(top: &Arc<Folder>, home: &Path, trust: bool) -> Desk {
        let mut d = Desk::at(top, home, How::AtOnce, |a| a.windows.size = (200, 56));
        if trust && d.app.dialog.is_some() {
            d.keys("Enter")
        }
        d.settle();
        d
    }
    /// The same project once more, as after closing Hexcomb.
    pub fn again(self) -> Desk {
        Desk::open(&self.top, &self.home, false)
    }
    pub fn agent(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }
    /// Hexcomb started by an agent's program, in that agent's folder.
    pub fn beside(of: &Desk, name: &str, who: Option<&str>) -> Desk {
        drop(Desk::open(&of.top, &of.agent(name), true));
        let mut d = Desk::at(&of.top, &of.agent(name), How::AtOnce, |a| {
            a.windows.size = (200, 56);
            a.start_with_review(who)
        });
        d.settle();
        d
    }
    /// Looks for changes made outside, without waiting for the clock.
    pub fn look(&mut self) {
        self.app.run(Cmd::Reload);
        self.app.tick();
        self.settle()
    }
    pub fn left(&self, branch: &str) -> usize {
        let w = self.app.review.works.iter().find(|w| w.branch == branch).unwrap_or_else(|| panic!("no work on {branch}"));
        self.app.work_todo(w).1
    }
    pub fn choose_work(&mut self, branch: &str) {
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
}

// ---- The mouse ---------------------------------------------------------------------------------------------------------
impl Desk {
    /// Where something is on screen right now.
    pub fn find(&mut self, t: Target) -> hexcomb_app::Rect {
        self.screen();
        self.app.pointer.place(t).unwrap_or_else(|| panic!("{t:?} is not on screen"))
    }
    pub fn mouse(&mut self, m: Mouse, x: u16, y: u16) {
        self.app.mouse(m, x, y, false);
        self.settle()
    }
    /// A cell that belongs to a target. Something smaller can lie on top of a part of it.
    pub fn cell(&mut self, t: Target) -> (u16, u16) {
        let r = self.find(t);
        let all = (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y)));
        let free = all.into_iter().find(|(x, y)| self.app.pointer.under(*x, *y).is_some_and(|u| u.1 == t));
        free.unwrap_or_else(|| panic!("{t:?} is covered"))
    }
    pub fn click(&mut self, t: Target) {
        let (x, y) = self.cell(t);
        self.mouse(Mouse::Press, x, y);
        self.mouse(Mouse::Release, x, y)
    }
    /// Background work waits until after the second click, so a busy computer can't pull the two apart.
    pub fn twice(&mut self, t: Target) {
        for _ in 0..2 {
            let (x, y) = self.cell(t);
            self.app.mouse(Mouse::Press, x, y, false);
            self.app.mouse(Mouse::Release, x, y, false)
        }
        self.settle()
    }
    pub fn button(&mut self, name: &str) {
        let i = self.app.dialog.as_ref().unwrap().buttons.iter().position(|b| b.0 == name).unwrap_or_else(|| panic!("no button {name}"));
        self.click(Target::Button(i))
    }
    /// Chooses an item in the open menu.
    pub fn item(&mut self, c: Cmd) {
        let Mode::Menu { root, path } = &self.app.mode else { panic!("no menu is open") };
        let i = menu::level(root.items(), path).iter().position(|i| matches!(i, menu::Item::Run(x) if *x == c)).unwrap();
        let depth = path.len();
        self.click(Target::Item(depth, i))
    }
    pub fn work_row(&self, branch: &str) -> usize {
        let r = &self.app.review;
        r.rows.iter().position(|x| matches!(x, ReviewRow::Work(w) if r.works[*w].branch == branch)).unwrap()
    }
    pub fn text_at(&mut self, r: hexcomb_app::Rect) -> String {
        self.screen().lines().nth(r.y as usize).unwrap().chars().skip(r.x as usize).take(r.w as usize).collect()
    }
}

// ---- Conflicts -------------------------------------------------------------------------------------------------------
impl Desk {
    /// `agent/a` and `main` both changed `one` and `three` in the same file, and both added `notes.md`.
    pub fn torn() -> Desk {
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
    pub fn start_merge(&mut self) {
        self.choose_work("agent/a");
        self.app.run(Cmd::MergeReviewed);
        self.settle();
        assert!(self.asked().contains("notes.md") && self.asked().contains("src/tree.rs"), "{}", self.asked());
        let i = self.app.dialog.as_ref().unwrap().buttons.iter().position(|b| b.0 == "Merge and Resolve").unwrap();
        self.app.dialog.as_mut().unwrap().at = i;
        self.keys("Enter");
        assert!(self.app.dialog.is_none(), "{}", self.asked())
    }
    pub fn merge(&self) -> &MergeView {
        self.app.tab().and_then(|t| t.merge()).unwrap_or_else(|| panic!("no merge window: {} {:?}", self.asked(), self.app.note))
    }
    pub fn on_disk(&self, f: &str) -> String {
        fs::read_to_string(self.home.join(f)).unwrap()
    }
}

// ---- Writing ---------------------------------------------------------------------------------------------------------
impl Desk {
    /// The open file and the line and column of the caret, counted from 1.
    pub fn place(&self) -> (String, usize, usize) {
        let t = self.app.tab().unwrap();
        let c = t.file().unwrap().buffer.caret;
        (t.path.clone(), c.line + 1, c.at + 1)
    }
    pub fn caret(&mut self, path: &str, line: usize, col: usize) {
        self.app.open_file(path, None);
        let Body::File(f) = &mut self.app.tab_mut().unwrap().body else { panic!() };
        f.buffer.go_to(line - 1, col - 1);
        self.settle()
    }
}
