//! Who uses a function that some work changed: the line above it in a comparison, and the list behind it.
mod desk;
use desk::{Desk, Folder, How, git, init, put, save};
use hexcomb_app::{DiffLine, Mode, Mouse, Pane, ReviewRow, Target};
use std::{fs, path::Path, sync::Arc};

const STORE: &str = "use std::collections::BTreeMap;

pub struct Store {
    items: BTreeMap<u64, Tree>,
}

impl Store {
    pub fn plant(&mut self, id: u64, tree: Tree) -> bool {
        self.items.insert(id, tree).is_none()
    }

    pub fn thirsty(&self) -> Vec<&Tree> {
        self.items.values().filter(|t| t.moisture < 20).collect()
    }

    pub fn uproot(&mut self, id: u64) -> Option<Tree> {
        self.items.remove(&id)
    }
}
";
const PLAN: &str =
    "pub fn next_year(store: &mut Store, trees: Vec<Tree>) {\n    for tree in trees {\n        store.plant(tree.id, tree);\n    }\n}\n";
const IMPORT: &str = "pub fn import(store: &mut Store, line: &str) {\n    let (id, tree) = parse(line);\n    store.plant(id, tree);\n}\n";
const SERVICE: &str = "pub fn handle(store: &mut Store, r: Request) {\n    store.plant(r.id, r.tree());\n    for t in store.thirsty() {\n        water(t)\n    }\n    store.uproot(r.old);\n}\n";

/// A project, and an agent in a folder of its own that is about to change it.
fn farm(files: &[(&str, &str)]) -> (Arc<Folder>, Desk) {
    let top = Folder::new("users");
    let home = top.join("farm");
    init(&home);
    files.iter().for_each(|(p, t)| put(&home, p, t));
    save(&home, "Start");
    git(&home, &["worktree", "add", "-q", "-b", "agent/rows", top.join("agent").to_str().unwrap()]);
    let d = desk_in(&top, &home);
    (top, d)
}
fn desk_in(top: &Arc<Folder>, home: &Path) -> Desk {
    let mut d = Desk::at(top, home, How::AtOnce, |a| a.windows.size = (160, 50));
    if d.app.dialog.is_some() {
        d.keys("Enter")
    }
    d.settle();
    d
}
fn all() -> Vec<(&'static str, &'static str)> {
    vec![("src/store.rs", STORE), ("src/plan.rs", PLAN), ("src/import.rs", IMPORT), ("src/service.rs", SERVICE)]
}
/// The agent changes one file, and the user opens its comparison.
fn change(top: &Folder, d: &mut Desk, path: &str, f: impl Fn(&str) -> String) {
    let p = top.join("agent").join(path);
    let t = f(&fs::read_to_string(&p).unwrap());
    fs::write(p, t).unwrap();
    d.keys("F5")
}
fn open(d: &mut Desk, path: &str) {
    d.app.go(Pane::Review);
    d.keys("Home");
    for _ in 0..60 {
        let row = d.app.review.rows.get(d.app.review.list.sel).copied();
        match row {
            Some(ReviewRow::File(w, f)) if d.app.review.works[w].files[f].0.path == path => return d.keys("Enter"),
            Some(ReviewRow::File(..)) => {}
            _ => d.keys("Right"),
        }
        d.keys("Down")
    }
    panic!("{path} isn't among the changed files")
}
fn users(d: &Desk) -> Vec<(&str, String, bool)> {
    let all = &d.app.tab().unwrap().diff().unwrap().users;
    all.iter().map(|u| (u.name.as_str(), u.says(), u.alarming())).collect()
}

#[test]
fn places_that_an_agent_forgot_are_named_above_the_function() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/service.rs", |t| t.replace("plant(r.id, r.tree())", "plant(r.id, r.row, r.tree())"));
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)").replace("< 20", "< 25"));
    open(&mut d, "src/store.rs");
    assert_eq!(
        users(&d),
        [("plant", "3 usages, 2 of them not changed".into(), true), ("thirsty", "1 usage".into(), false)],
        "the one that is only different inside is no reason to worry"
    );
    let screen = d.screen();
    let line = |what: &str| screen.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{screen}"));
    assert_eq!(line("3 usages, 2 of them not changed") + 1, line("pub fn plant(&mut self, id: u64, row"));
    assert_eq!(line("1 usage ") + 1, line("pub fn thirsty"));
}

#[test]
fn the_list_starts_with_the_forgotten_places_and_leads_there_and_back() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/service.rs", |t| t.replace("plant(r.id, r.tree())", "plant(r.id, r.row, r.tree())"));
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)"));
    open(&mut d, "src/store.rs");
    assert!(d.screen().lines().last().unwrap().contains(" usages"), "the bottom line names the key: {}", d.screen());
    d.keys("Ctrl+U");
    assert!(matches!(d.app.mode, Mode::Leads));
    let screen = d.screen();
    let line = |what: &str| screen.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{screen}"));
    let order = [
        "Usages of plant",
        "Not changed  2",
        "src/import.rs:3",
        "src/plan.rs:3",
        "Changed too  1",
        "src/service.rs:2",
        "Esc back to the change",
    ];
    assert!(order.windows(2).all(|w| line(w[0]) < line(w[1])), "{screen}");
    // A comment on a place that isn't in any comparison. The agent gets it like the others.
    d.keys("Down C");
    assert!(d.asked().starts_with("Add a comment\nsrc/plan.rs, line 3\nstore.plant(tree.id, tree);"), "{}", d.asked());
    d.write("This one needs a row too");
    d.keys("Tab Enter");
    assert!(matches!(d.app.mode, Mode::Leads) && d.screen().contains("╰ This one needs a row too"), "{}", d.screen());
    let (_, text) = d.app.notes.for_agent("agent/rows", true).unwrap();
    assert!(text.contains("src/plan.rs, line 3\n\n```\n        store.plant(tree.id, tree);\n```\n\nThis one needs a row too"), "{text}");
    // The same key changes it, and nothing takes it away.
    d.keys("C Ctrl+A");
    d.write("Which row?");
    d.keys("Tab Enter");
    assert_eq!(d.app.notes.comments().len(), 1);
    assert!(d.screen().contains("╰ Which row?"));
    // Letters that mean nothing do nothing.
    d.keys("x Esc");
    assert_eq!(d.app.tab().unwrap().path, "src/store.rs");
    assert!(d.app.tab().unwrap().diff().is_some() && matches!(d.app.mode, Mode::Work));
    d.keys("Ctrl+U Enter");
    let t = d.app.tab().unwrap();
    assert!(
        Path::new(&t.path).ends_with("agent/src/import.rs") && t.file().unwrap().buffer.caret.line == 2,
        "the file of the agent, not the user's own"
    );
    d.keys("Ctrl+O");
    assert!(d.app.tab().unwrap().diff().is_some(), "and back to the change");
}

#[test]
fn a_mouse_can_open_the_list_and_a_place() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)"));
    open(&mut d, "src/store.rs");
    assert_eq!(users(&d), [("plant", "3 usages, none of them changed".into(), true)]);
    let click = |d: &mut Desk, t: Target| {
        d.screen();
        let r = d.app.pointer.place(t).unwrap_or_else(|| panic!("{t:?} is not on screen"));
        d.app.mouse(Mouse::Press, r.x + 12, r.y, false);
        d.app.mouse(Mouse::Release, r.x + 12, r.y, false);
        d.settle()
    };
    // In one column, it stands above both versions of the line, and the key works on the old one too.
    d.keys("U");
    let screen = d.screen();
    let at = |what: &str| screen.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{screen}"));
    assert!(at("none of them changed") + 1 == at("id: u64, tree: Tree)") && at("id: u64, tree: Tree)") + 1 == at("row: u32"), "{screen}");
    assert!(screen.lines().last().unwrap().contains(" usages"), "{screen}");
    d.keys("Ctrl+U");
    assert!(matches!(d.app.mode, Mode::Leads));
    d.keys("Esc U");
    click(&mut d, Target::Users(0));
    assert!(matches!(d.app.mode, Mode::Leads));
    click(&mut d, Target::Choice(1));
    assert!(Path::new(&d.app.tab().unwrap().path).ends_with("agent/src/plan.rs"));
}

#[test]
fn a_function_that_is_gone_is_missed_only_if_somebody_still_uses_it() {
    let (top, mut d) = farm(&all());
    let without =
        |t: &str| t.replace("\n    pub fn uproot(&mut self, id: u64) -> Option<Tree> {\n        self.items.remove(&id)\n    }\n", "");
    change(&top, &mut d, "src/store.rs", without);
    open(&mut d, "src/store.rs");
    assert_eq!(users(&d), [("uproot", "Gone, but still used in 1 place".into(), true)]);
    // It is on the side where the function was, also in one column.
    for _ in 0..2 {
        let screen = d.screen();
        let at = screen.lines().position(|l| l.contains("Gone, but still used")).unwrap();
        assert!(screen.lines().nth(at + 1).unwrap().contains("pub fn uproot"), "{screen}");
        d.keys("U")
    }
    // As soon as the agent has seen to it, the line goes.
    change(&top, &mut d, "src/service.rs", |t| t.replace("    store.uproot(r.old);\n", ""));
    d.app.next_users_now();
    d.keys("F5");
    assert_eq!(users(&d), []);
    // One that has only moved to another file isn't gone.
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/store.rs", without);
    put(
        &top.join("agent"),
        "src/more.rs",
        "impl Store {\n    pub fn uproot(&mut self, id: u64) -> Option<Tree> {\n        self.items.remove(&id)\n    }\n}\n",
    );
    d.keys("F5");
    open(&mut d, "src/store.rs");
    assert_eq!(users(&d), []);
}

#[test]
fn it_never_raises_an_alarm_by_a_guess() {
    let says = |files: &[(&str, &str)], from: &str, to: &str| {
        let (top, mut d) = farm(files);
        change(&top, &mut d, files[0].0, |t| t.replace(from, to));
        open(&mut d, files[0].0);
        users(&d).into_iter().map(|(n, s, a)| (n.to_string(), s, a)).collect::<Vec<_>>()
    };
    let one = |name: &str, text: &str, alarming| vec![(name.to_string(), text.to_string(), alarming)];
    // Two types have a method of the same name, and by the name alone nobody knows whose is meant.
    let a = ("src/a.rs", "impl A {\n    pub fn water(&self) {}\n}\n");
    let b = ("src/b.rs", "impl B {\n    pub fn water(&self) {}\n}\nfn c(b: B) {\n    b.water()\n}\n");
    assert_eq!(says(&[a, b], "water(&self)", "water(&self, n: u8)"), one("water", "about 1 usage, not changed", false));
    // Laid out anew, it is still called in the same way.
    let a = ("src/a.rs", "pub fn sow(row: u8, tree: Tree) -> bool {\n    true\n}\n");
    let b = ("src/b.rs", "fn c() {\n    sow(1, t);\n}\n");
    let anew = "pub fn sow(\n    row: u8,\n    tree: Tree,\n) -> bool {";
    assert_eq!(says(&[a, b], "pub fn sow(row: u8, tree: Tree) -> bool {", anew), one("sow", "1 usage", false));
    // Whether another type still fits can't be told by a name, so that is only said in grey.
    assert_eq!(says(&[a, b], "-> bool", "-> Option<bool>"), one("sow", "1 usage, not changed", false));
    assert_eq!(says(&[a, b], "row: u8", "row: u16"), one("sow", "1 usage, not changed", false));
    // Bringing it in isn't calling it.
    let b = ("src/b.rs", "use crate::a::sow;\nfn c() {\n    sow(1, t);\n}\n");
    assert_eq!(says(&[a, b], "row: u8", "row: u8, deep: u8"), one("sow", "1 usage, not changed", true));
    // Nobody uses it, or nobody could have before.
    assert_eq!(says(&[a], "row: u8", "row: u16"), []);
    assert_eq!(says(&[a, b], "pub fn sow", "fn new_one() { sow(1, t) }\npub fn sow"), []);
}

#[test]
fn two_lines_above_the_same_row_say_which_function_they_mean() {
    let a = "pub fn apple(row: u8) -> u8 {\n    row\n}\npub fn sow(row: u8) -> u8 {\n    row + 1\n}\n";
    let (top, mut d) = farm(&[("src/a.rs", a), ("src/b.rs", "fn c() {\n    apple(1);\n    sow(1);\n}\n")]);
    change(&top, &mut d, "src/a.rs", |_| "pub fn sow(row: u8, deep: u8) -> u8 {\n    row + 1\n}\n".into());
    open(&mut d, "src/a.rs");
    let screen = d.screen();
    assert!(screen.contains("apple: gone, but still used in 1 place") && screen.contains("sow: 1 usage, not changed"), "{screen}");
    // In one column, each stands above its own function, and needs no name.
    d.keys("U");
    let screen = d.screen();
    let at = |what: &str| screen.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{screen}"));
    assert_eq!(at("Gone, but still used in 1 place") + 1, at("pub fn apple"), "{screen}");
    assert_eq!(at(" 1 usage, not changed") + 1, at("pub fn sow(row: u8) "), "{screen}");
}

#[test]
fn the_lines_stay_while_an_agent_writes_in_the_open_file() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)"));
    open(&mut d, "src/store.rs");
    let above = |d: &mut Desk| {
        let s = d.screen();
        let at = |what: &str| s.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{s}"));
        assert_eq!(at("3 usages, none of them changed") + 1, at("pub fn plant(&mut self, id: u64, row"), "{s}");
    };
    above(&mut d);
    // Nobody has asked again yet, because that waits for a moment.
    d.app.users_can_wait();
    change(&top, &mut d, "src/store.rs", |t| format!("// One more line\n// and another one\n{t}"));
    above(&mut d);
    // The function itself was written anew, so nobody knows until the next answer.
    change(&top, &mut d, "src/store.rs", |t| t.replace("row: u32", "row: u32, deep: bool"));
    assert_eq!(users(&d), []);
    d.app.next_users_now();
    d.keys("F5");
    assert_eq!(users(&d), [("plant", "3 usages, none of them changed".into(), true)]);
}

#[test]
fn a_comment_finds_its_line_even_if_the_agent_goes_on_writing() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)"));
    open(&mut d, "src/store.rs");
    d.keys("Ctrl+U Down");
    let p = top.join("agent/src/plan.rs");
    fs::write(&p, format!("// one\n// two\n{}", fs::read_to_string(&p).unwrap())).unwrap();
    d.keys("C");
    d.write("Look here");
    d.keys("Tab Enter");
    let (_, text) = d.app.notes.for_agent("agent/rows", true).unwrap();
    assert!(text.contains("src/plan.rs, line 5\n\n```\n        store.plant(tree.id, tree);\n```"), "{text}");
}

#[test]
fn it_works_in_other_languages_too() {
    for (path, text, from, to, user, more) in [
        ("a.py", "def sow(row, tree):\n    return 1\n", "row, tree", "row, tree, deep", "b.py", "from a import sow\nsow(1, 2)\n"),
        (
            "a.ts",
            "export const sow = (row: number) => {\n  return 1\n}\n",
            "row: number",
            "row: number, tree: Tree",
            "b.tsx",
            "import { sow } from './a'\nsow(1)\n",
        ),
        ("a.go", "package a\nfunc Sow(row int) int {\n\treturn 1\n}\n", "row int", "row, tree int", "b.go", "package a\nvar x = Sow(1)\n"),
        (
            "A.java",
            "class A {\n  static int sow(int row) {\n    return 1;\n  }\n}\n",
            "int row",
            "int row, int deep",
            "B.java",
            "class B {\n  int b = A.sow(1);\n}\n",
        ),
        ("a.c", "int sow(int row) {\n  return 1;\n}\n", "int row", "int row, int deep", "b.c", "int b(void) {\n  return sow(1);\n}\n"),
        ("a.php", "<?php\nfunction sow($row) {\n  return 1;\n}\n", "$row", "$row, $tree", "b.php", "<?php\necho sow(1);\n"),
        ("a.swift", "func sow(row: Int) -> Int {\n  return 1\n}\n", "row: Int", "row: Int, deep: Int", "b.swift", "let b = sow(row: 1)\n"),
    ] {
        for (from, to, alarming) in [(from, to, true), ("1", "2", false)] {
            let (top, mut d) = farm(&[(path, text), (user, more)]);
            change(&top, &mut d, path, |t| t.replacen(from, to, 1));
            open(&mut d, path);
            let u = users(&d);
            assert!(u.len() == 1 && u[0].2 == alarming, "{path}: {from} to {to}: {u:?}");
        }
    }
}

#[test]
fn work_that_only_git_has_and_the_users_own_work_have_it_too() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/service.rs", |t| t.replace("plant(r.id, r.tree())", "plant(r.id, r.row, r.tree())"));
    change(&top, &mut d, "src/store.rs", |t| t.replace("id: u64, tree: Tree)", "id: u64, row: u32, tree: Tree)"));
    save(&top.join("agent"), "Rows");
    git(&top.join("farm"), &["worktree", "remove", "--force", "../agent"]);
    let mut d = desk_in(&top, &top.join("farm"));
    open(&mut d, "src/store.rs");
    assert_eq!(users(&d), [("plant", "3 usages, 2 of them not changed".into(), true)]);
    // In the Commit window, there is no work to write comments on.
    let home = top.join("farm");
    fs::write(home.join("src/store.rs"), STORE.replace("id: u64, tree: Tree)", "id: u64, deep: bool, tree: Tree)")).unwrap();
    d.keys("F5");
    d.app.go(Pane::Commit);
    d.keys("End Enter");
    assert_eq!(users(&d), [("plant", "3 usages, none of them changed".into(), true)]);
    d.keys("Ctrl+U C");
    assert!(d.app.dialog.is_none() && d.note().contains("Comments belong to work in the Review window"), "{}", d.note());
    d.keys("Esc");
    // It follows what the user does.
    fs::write(home.join("src/plan.rs"), PLAN.replace("plant(tree.id, tree)", "plant(tree.id, true, tree)")).unwrap();
    d.app.next_users_now();
    d.keys("F5");
    assert_eq!(users(&d), [("plant", "3 usages, 2 of them not changed".into(), true)]);
}

#[test]
fn what_is_on_screen_stays_there_when_the_lines_come() {
    let many: String = (0..80).map(|i| format!("pub fn plant{i}(id: u64) -> bool {{\n    true\n}}\n\n")).collect();
    let uses: String = (0..80).map(|i| format!("fn use{i}() {{\n    plant{i}(1);\n}}\n")).collect();
    let (top, mut d) = farm(&[("src/many.rs", &many), ("src/uses.rs", &uses)]);
    change(&top, &mut d, "src/many.rs", |t| t.replace("true", "false"));
    open(&mut d, "src/many.rs");
    let n = users(&d).len();
    assert_eq!(n, 25, "enough, and not all of them");
    // The same comparison without the answer, somewhere in the middle, and then the answer comes.
    let i = d.app.tab;
    let (id, all, state) = d.app.forget_users(i);
    d.keys("F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 F7 Down Down");
    let row = |d: &mut Desk| {
        let s = d.screen();
        let t = d.app.tab().unwrap().diff().unwrap();
        let DiffLine::Code(r) = &t.lines[t.sel] else { panic!("a line of code") };
        let line = t.data.new.line(r.new.unwrap()).trim().to_string();
        (line.clone(), s.lines().position(|l| l.contains(&line)).unwrap())
    };
    let before = row(&mut d);
    d.app.take(hexcomb_app::jobs::Event::Users(id, state, all, None));
    assert_eq!(users(&d).len(), n);
    let after = row(&mut d);
    assert_eq!((&before.0, before.1.abs_diff(after.1) <= 1), (&after.0, true), "{before:?} {after:?}");
}

#[test]
fn a_function_that_is_used_everywhere_takes_no_more_than_it_needs() {
    let uses: String = (0..700).map(|i| format!("fn use{i}() {{\n    sow(1);\n}}\n")).collect();
    let files: Vec<(String, String)> = (0..4).map(|i| (format!("src/uses{i}.rs"), uses.clone())).collect();
    let mut all = vec![("src/a.rs", "pub fn sow(row: u8) {}\n")];
    all.extend(files.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let (top, mut d) = farm(&all);
    change(&top, &mut d, "src/a.rs", |t| t.replace("u8", "u8, deep: u8"));
    open(&mut d, "src/a.rs");
    let u = &d.app.tab().unwrap().diff().unwrap().users[0];
    assert!(u.more && u.alarming() && u.places.len() < 1500, "{}", u.places.len());
    assert!(u.says().starts_with("more than ") && u.says().ends_with(" usages, none of them changed"), "{}", u.says());
    d.keys("Ctrl+U Down Down");
    assert!(d.screen().contains("There are more"));
}

#[test]
fn inside_a_function_it_comes_first_among_the_names() {
    let (top, mut d) = farm(&all());
    change(&top, &mut d, "src/store.rs", |t| t.replace("< 20", "< level(25)"));
    open(&mut d, "src/store.rs");
    assert_eq!(users(&d), [("thirsty", "1 usage".into(), false)]);
    d.keys("Ctrl+U");
    assert!(d.screen().contains("Which Name?"), "{}", d.screen());
    d.keys("Enter");
    let list = d.screen();
    assert!(list.contains("Usages of thirsty") && list.contains("src/service.rs:3"), "{list}");
    assert!(!list.contains("Not changed") && !list.contains("! for t in"), "nobody has to do anything there\n{list}");
    // On the line itself, Enter is enough, and Space still marks what is below it.
    d.keys("Esc Up");
    let on = |d: &Desk| matches!(d.app.tab().unwrap().diff().map(|d| &d.lines[d.sel]), Some(DiffLine::Users(_)));
    d.keys("Up");
    assert!(on(&d));
    d.keys("Enter");
    assert!(d.screen().contains("Usages of thirsty"));
}
