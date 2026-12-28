//! Actions from the menus that no longer story needs, each with what has to come of it. Git is the referee where it can be one.
mod desk;
mod orchard;
use desk::{Desk, git, put, save};
use hexcomb_app::{BranchRow, Effect, Pane, keys::Cmd};
use orchard::{OURS, TREE};
use std::path::Path;

fn text(d: &Desk) -> String {
    d.app.tab().unwrap().file().unwrap().buffer.text()
}
fn head(dir: &Path, name: &str) -> String {
    git(dir, &["rev-parse", name]).trim().to_string()
}

// ---- Writing -----------------------------------------------------------------------------------------------------------
#[test]
fn lines_are_doubled_removed_commented_out_and_moved_with_cut_and_paste() {
    let mut d = Desk::new();
    d.caret("src/tree.rs", 4, 1);
    d.keys("Ctrl+D");
    assert_eq!(text(&d), TREE.replace("    plant(1);\n", "    plant(1);\n    plant(1);\n"));
    d.keys("Ctrl+Y");
    assert_eq!(text(&d), TREE);
    d.caret("src/tree.rs", 4, 1);
    d.keys("Ctrl+/");
    assert_eq!(text(&d), TREE.replace("    plant(1)", "    // plant(1)"));
    d.caret("src/tree.rs", 4, 1);
    d.keys("Ctrl+/ Home Home Shift+End");
    d.app.effects.clear();
    d.keys("Ctrl+X");
    assert_eq!(d.app.effects.iter().filter(|e| matches!(e, Effect::Copy(t) if t.contains("plant(1);"))).count(), 1);
    assert_eq!(text(&d).matches("plant(1)").count(), 0);
    // The program asks the system for what was copied, and hands it over.
    let cut = d.app.clipboard().to_string();
    d.keys("Ctrl+V");
    assert!(matches!(d.app.effects.last(), Some(Effect::Paste)));
    d.app.paste(&cut);
    assert_eq!(text(&d), TREE);
    // Some files have no such comments.
    d.app.open_file("log.txt", None);
    d.app.run(Cmd::Comment);
    assert_eq!((d.note(), text(&d).as_str()), ("This kind of file has no line comments", "one\n"));
}

#[test]
fn what_was_found_once_is_found_again_in_both_directions() {
    let mut d = Desk::new();
    d.caret("src/tree.rs", 1, 1);
    // Without anything to look for, it asks.
    d.keys("F3");
    assert!(d.asked().starts_with("Find in this file"));
    d.write("plant");
    d.keys("Enter");
    let mut lines = vec![d.place().1];
    for k in ["F3", "F3", "F3", "Shift+F3", "Shift+F3"] {
        d.keys(k);
        lines.push(d.place().1)
    }
    assert_eq!(lines, [4, 8, 12, 4, 12, 8], "after the last one comes the first again");
}

#[test]
fn errors_are_visited_in_both_directions() {
    let mut d = Desk::new();
    put(&d.home, "src/bad.rs", "fn one() {\n    a b;\n}\n\nfn two() {\n    c d;\n}\n");
    d.caret("src/bad.rs", 1, 1);
    d.keys("F2");
    let first = d.place().1;
    d.keys("F2");
    let second = d.place().1;
    assert!(first < second, "{first} {second}");
    d.keys("Shift+F2");
    assert_eq!(d.place().1, first);
}

// ---- Windows and tabs ----------------------------------------------------------------------------------------------------
#[test]
fn tabs_and_windows_come_and_go() {
    let mut d = Desk::new();
    for f in ["src/tree.rs", "README.md", "log.txt"] {
        d.app.open_file(f, None);
    }
    let here = |d: &Desk| d.app.tab().unwrap().path.clone();
    let mut seen = vec![here(&d)];
    for k in ["Alt+Right", "Alt+Right", "Alt+Left", "Alt+Left"] {
        d.keys(k);
        seen.push(here(&d))
    }
    assert_eq!(seen, ["log.txt", "src/tree.rs", "README.md", "src/tree.rs", "log.txt"], "after the last one comes the first");
    // The file from before is the first one in the list.
    d.keys("Ctrl+E Enter");
    assert_ne!(here(&d), "log.txt");
    d.app.go(Pane::Project);
    assert!(d.app.layout().iter().any(|p| p.0 == Pane::Project));
    d.keys("Shift+Esc");
    assert!(!d.app.layout().iter().any(|p| p.0 == Pane::Project));
    d.app.run(Cmd::Hide);
    assert_eq!(d.app.focus, Pane::Editor, "the file itself stays");
}

// ---- The log -------------------------------------------------------------------------------------------------------------
#[test]
fn the_log_is_filtered_by_person_time_and_branch() {
    let mut d = Desk::new();
    put(&d.home, "log.txt", "two\n");
    git(&d.home, &["commit", "-qam", "Long ago", "--author", "Zoe Old <zoe@example.com>", "--date", "2001-01-01T12:00:00"]);
    d.look();
    let shown = |d: &Desk| (0..d.app.log.graph.len()).map(|i| d.app.log.commit_at(i).unwrap().subject.clone()).collect::<Vec<_>>();
    let all = shown(&d);
    d.app.run(Cmd::FilterUser);
    d.write("zoe");
    d.keys("Enter");
    assert_eq!(shown(&d), ["Long ago"]);
    d.app.run(Cmd::FilterClear);
    assert_eq!(shown(&d), all);
    // A branch leaves out what is only on others.
    d.app.run(Cmd::FilterBranch);
    d.write("agent/a");
    d.keys("Enter");
    let of_a: Vec<String> = git(&d.home, &["log", "--format=%s", "agent/a"]).lines().map(String::from).collect();
    assert_eq!(shown(&d), of_a);
    d.app.run(Cmd::FilterClear);
    // Git goes by the day of the commit, and all of these are from today.
    d.app.run(Cmd::FilterDays);
    assert!(d.asked().starts_with("Show commits from"));
    d.button("Last Day");
    assert_eq!((d.app.log.filter.days, shown(&d).len()), (Some(1), all.len()));
    d.app.run(Cmd::FilterDays);
    d.button("Any Time");
    assert!(d.app.log.filter.is_empty());
}

#[test]
fn a_commit_can_be_read_copied_and_left_again() {
    let mut d = Desk::new();
    d.app.go(Pane::Log);
    d.keys("End");
    assert_eq!(d.app.log.selected_commit().unwrap().subject, "Start");
    d.app.run(Cmd::CopyId);
    let id = head(&d.home, ":/Start");
    assert!(matches!(d.app.effects.last(), Some(Effect::Copy(t)) if *t == id));
    assert_eq!(d.note(), format!("Copied {}", &id[..10]));
    d.app.run(Cmd::ChangedFiles);
    assert_eq!(d.app.focus, Pane::Files);
    d.app.run(Cmd::FullMessage);
    assert_eq!(d.app.focus, Pane::Details);
    d.app.run(Cmd::CurrentBranch);
    d.settle();
    assert_eq!((d.app.focus, d.app.log.selected_commit().unwrap().id.to_string()), (Pane::Log, head(&d.home, "main")));
}

/// Chooses a branch in the list beside the log.
fn choose_branch(d: &mut Desk, name: &str) {
    d.app.go(Pane::Branches);
    let at = |r: &BranchRow| matches!(r, BranchRow::Branch(b) if d.app.log.refs[*b].name == name);
    d.app.log.branch_list.sel = d.app.log.branch_rows.iter().position(at).unwrap();
}

#[test]
fn a_chosen_branch_can_be_switched_to_and_merged() {
    let mut d = Desk::new();
    git(&d.home, &["switch", "-qc", "side"]);
    put(&d.home, "side.txt", "x\n");
    save(&d.home, "On the side");
    git(&d.home, &["switch", "-q", "main"]);
    d.look();
    d.app.run(Cmd::SwitchBranch);
    assert!(d.note().contains("Choose a branch"), "{}", d.note());
    choose_branch(&mut d, "side");
    d.app.run(Cmd::SwitchBranch);
    d.settle();
    assert_eq!(git(&d.home, &["branch", "--show-current"]), "side\n");
    choose_branch(&mut d, "main");
    d.app.run(Cmd::SwitchBranch);
    d.settle();
    choose_branch(&mut d, "side");
    d.app.run(Cmd::MergeBranch);
    d.settle();
    assert!(d.asked().contains("side") && d.asked().contains("main"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!(git(&d.home, &["branch", "--show-current"]), "main\n");
    git(&d.home, &["merge-base", "--is-ancestor", "side", "main"]);
    assert_eq!(d.on_disk("side.txt"), "x\n");
}

// ---- Reviewing and merging -----------------------------------------------------------------------------------------------
#[test]
fn a_whole_file_is_marked_at_once_and_unmarked_again() {
    let mut d = Desk::new();
    d.choose_work("agent/a");
    assert_eq!(d.left("agent/a"), 3);
    d.keys("Right Down Down Enter");
    assert_eq!(d.app.tab().unwrap().path, "src/tree.rs");
    for left in [1, 3, 1] {
        d.app.run(Cmd::MarkFile);
        d.settle();
        assert_eq!(d.left("agent/a"), left);
    }
    d.app.open_file("log.txt", None);
    d.app.run(Cmd::MarkFile);
    assert_eq!(d.note(), "Choose a file in the Review window first");
}

#[test]
fn whole_files_with_conflicts_take_one_side_and_the_merge_ends() {
    let mut d = Desk::torn();
    let [ours, theirs] = ["main", "agent/a"].map(|b| head(&d.home, b));
    d.start_merge();
    let open = |d: &Desk| git(&d.home, &["diff", "--name-only", "--diff-filter=U"]).lines().map(String::from).collect::<Vec<_>>();
    assert_eq!(open(&d), ["notes.md", "src/tree.rs"]);
    // Too early: it leads to the next conflict instead.
    d.app.run(Cmd::FinishMerge);
    d.settle();
    assert!(d.app.dialog.is_none() && d.app.tab().unwrap().merge().is_some());
    while d.app.tab().unwrap().path != "notes.md" {
        d.app.run(Cmd::Resolve);
        d.settle()
    }
    d.app.run(Cmd::FileTheirs);
    d.settle();
    assert_eq!((d.on_disk("notes.md").as_str(), open(&d).as_slice()), ("theirs\n", &["src/tree.rs".to_string()][..]));
    if d.app.tab().is_none_or(|t| t.path != "src/tree.rs" || t.merge().is_none()) {
        d.app.run(Cmd::Resolve);
        d.settle()
    }
    d.app.run(Cmd::FileYours);
    d.settle();
    assert_eq!((d.on_disk("src/tree.rs").as_str(), open(&d).len()), (OURS, 0));
    if d.app.dialog.is_none() {
        d.app.run(Cmd::FinishMerge)
    }
    assert!(d.asked().contains("Finish merging agent/a into main?"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!(git(&d.home, &["log", "-1", "--format=%P"]).trim(), format!("{ours} {theirs}"));
    assert_eq!(git(&d.home, &["status", "--porcelain"]), "");
}

// ---- Others --------------------------------------------------------------------------------------------------------------
/// A remote repository, which `main` follows, and a friend who has a copy of it.
fn shared() -> Desk {
    let mut d = Desk::new();
    let (server, friend) = (d.top.join("server.git"), d.top.join("friend"));
    git(&d.home, &["clone", "-q", "--bare", ".", server.to_str().unwrap()]);
    git(&d.home, &["remote", "add", "origin", server.to_str().unwrap()]);
    git(&d.home, &["fetch", "-q"]);
    git(&d.home, &["branch", "-q", "--set-upstream-to=origin/main", "main"]);
    git(&d.home, &["clone", "-q", server.to_str().unwrap(), friend.to_str().unwrap()]);
    git(&friend, &["config", "user.name", "Friend"]);
    git(&friend, &["config", "user.email", "friend@example.com"]);
    d.look();
    d
}
fn friend(d: &Desk, file: &str) {
    let f = d.top.join("friend");
    put(&f, file, "x\n");
    save(&f, &format!("Friend adds {file}"));
    git(&f, &["push", "-q", "origin", "main"]);
}

#[test]
fn commits_go_to_the_remote_and_come_from_it() {
    let mut d = shared();
    let server = d.top.join("server.git");
    let act = |d: &mut Desk, c: Cmd| {
        d.app.note = None;
        d.app.run(c);
        d.settle()
    };
    act(&mut d, Cmd::Push);
    assert_eq!((d.note(), d.asked().as_str()), ("origin/main already has everything", ""));
    put(&d.home, "log.txt", "two\n");
    save(&d.home, "More");
    d.look();
    act(&mut d, Cmd::Push);
    assert!(d.asked().contains("Push main?") && d.asked().contains("1 commit will go to origin/main"), "{}", d.asked());
    assert_ne!(head(&server, "main"), head(&d.home, "main"), "nothing goes anywhere without a yes");
    d.keys("Enter");
    assert_eq!((head(&server, "main"), d.note()), (head(&d.home, "main"), "Pushed main"));

    // Somebody else was faster.
    git(&d.top.join("friend"), &["pull", "-q"]);
    friend(&d, "one.txt");
    act(&mut d, Cmd::Fetch);
    assert_eq!(d.note(), "Fetched the latest from all remotes");
    put(&d.home, "log.txt", "three\n");
    save(&d.home, "Mine");
    d.look();
    act(&mut d, Cmd::Push);
    assert_eq!((d.note(), d.asked().as_str()), ("origin/main has 1 commit you don't have. Update first", ""));
    // Both have something new. Hexcomb doesn't decide how to bring that together, and leaves everything as it is.
    let mine = head(&d.home, "main");
    act(&mut d, Cmd::Update);
    assert!(d.asked().starts_with("Git could not do that"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!((head(&d.home, "main"), d.on_disk("log.txt").as_str()), (mine, "three\n"));
    git(&d.home, &["reset", "-q", "--hard", "HEAD~1"]);
    d.look();
    act(&mut d, Cmd::Update);
    assert_eq!((d.note(), head(&d.home, "main")), ("Updated to the latest", head(&server, "main")));
    assert_eq!(d.on_disk("one.txt"), "x\n");
    act(&mut d, Cmd::Update);
    assert_eq!(d.note(), "Already up to date");
}

#[test]
fn a_push_that_is_refused_changes_nothing() {
    let mut d = shared();
    let server = d.top.join("server.git");
    friend(&d, "one.txt");
    let theirs = head(&server, "main");
    // Nobody here knows of it yet.
    put(&d.home, "log.txt", "two\n");
    save(&d.home, "Mine");
    d.look();
    d.app.run(Cmd::Push);
    d.keys("Enter");
    assert!(d.asked().starts_with("The push didn't go through"), "{}", d.asked());
    assert_eq!(head(&server, "main"), theirs);
    // A branch that the remote doesn't know is created there, and followed from then on.
    d.keys("Enter");
    git(&d.home, &["switch", "-qc", "mine"]);
    d.look();
    d.app.run(Cmd::Push);
    assert!(d.asked().contains("mine is new to the remote"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!(head(&server, "mine"), head(&d.home, "mine"));
    assert_eq!(head(&d.home, "mine@{upstream}"), head(&d.home, "mine"));
}
