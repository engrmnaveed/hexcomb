//! Creating, renaming and deleting files, and replacing text. Most of these tests try to lose something.
mod desk;
mod orchard;
use desk::{Desk, Folder, git, init, put, save, start};
use hexcomb_app::{Mode, Mouse, Outcome, Pane, Stop, Target, Then, jobs::Event, keys::Cmd, notes::agents::State, search::Names};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

/// Goes to a file or folder in the Project window, opening those around it.
fn at(d: &mut Desk, path: &str) {
    d.app.go(Pane::Project);
    let choose = |d: &mut Desk, p: &str| {
        let i = d.app.project.tree.iter().position(|n| n.path == p).unwrap_or_else(|| panic!("{p} isn't in the tree"));
        d.app.project.list.sel = i;
        i
    };
    for (end, _) in path.match_indices('/') {
        let i = choose(d, &path[..end]);
        if !d.app.project.tree[i].open {
            d.keys("Right")
        }
    }
    choose(d, path);
}
fn tree(d: &Desk) -> Vec<&str> {
    d.app.project.tree.iter().map(|n| n.path.as_str()).collect()
}
fn read(d: &Desk, path: &str) -> String {
    String::from_utf8_lossy(&fs::read(d.home.join(path)).unwrap()).into_owned()
}
fn open(d: &Desk) -> String {
    d.app.tab().unwrap().file().unwrap().buffer.text()
}
/// Everything below a folder.
fn all(d: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for f in fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.is_dir() { out.extend(all(&f)) } else { out.push(f) }
    }
    out.sort();
    out
}

// ---- New files ---------------------------------------------------------------------------------------------------------
#[test]
fn a_new_file_is_made_where_the_user_is_and_opens() {
    let mut d = Desk::new();
    at(&mut d, "src");
    d.keys("+");
    assert!(d.asked().starts_with("New file or folder\nIn src."), "{}", d.asked());
    d.write("water/plan.rs");
    d.keys("Enter");
    assert_eq!((read(&d, "src/water/plan.rs").as_str(), d.note()), ("", "Created src/water/plan.rs"));
    assert_eq!((d.app.tab().unwrap().path.as_str(), d.app.focus), ("src/water/plan.rs", Pane::Editor));
    assert!(tree(&d).contains(&"src/water/plan.rs"), "and its folders are open");
    assert_eq!(d.app.project.tree[d.app.project.list.sel].path, "src/water/plan.rs");
    // Beside a file means in the same folder. A folder is made with the other button, or with a line at its end.
    at(&mut d, "src/tree.rs");
    d.keys("+");
    d.write("deep");
    d.keys("Tab Right Enter");
    assert!(d.home.join("src/deep").is_dir());
    assert_eq!(d.app.focus, Pane::Project);
    d.app.project.list.sel = d.app.project.tree.iter().position(|n| n.path == "README.md").unwrap();
    d.keys("+");
    d.write("notes/");
    d.keys("Enter");
    assert!(d.home.join("notes").is_dir());
    // All of it can be taken back, one after the other, but nothing goes that has something in it.
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert!(!d.home.join("notes").exists());
    put(&d.home, "src/deep/kept.txt", "kept");
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert!(d.note().contains("There is something in deep by now") && d.home.join("src/deep/kept.txt").exists(), "{}", d.note());
    d.keys("Ctrl+Z");
    assert!(!d.home.join("src/water/plan.rs").exists() && d.app.tabs.is_empty());
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!(d.note(), "There is nothing to take back here");
}

#[test]
fn what_was_written_into_a_new_file_stays() {
    let mut d = Desk::new();
    for save in [false, true] {
        at(&mut d, "README.md");
        d.keys("+");
        d.write(if save { "two.rs" } else { "one.rs" });
        d.keys("Enter");
        d.write("fn a() {}");
        if save {
            d.keys("Ctrl+S")
        }
        d.app.go(Pane::Project);
        d.keys("Ctrl+Z");
        assert!(d.note().contains("There is something in"), "{}", d.note());
        assert_eq!(open(&d), "fn a() {}");
    }
    assert_eq!(read(&d, "two.rs"), "fn a() {}");
}

#[test]
fn names_that_lead_elsewhere_are_refused_and_can_be_corrected() {
    let mut d = Desk::new();
    let outside = d.top.join("outside");
    fs::create_dir(&outside).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, d.home.join("way out")).unwrap();
        std::os::unix::fs::symlink(".git", d.home.join("git link")).unwrap();
        // Another project inside this one.
        fs::create_dir_all(d.home.join("sub/.git")).unwrap();
        std::os::unix::fs::symlink(".git", d.home.join("sub/git link")).unwrap();
    }
    let before = all(&d.top);
    let mut wrong = vec![
        ("", "It needs a name"),
        ("  ", "It needs a name"),
        ("./", "It needs a name"),
        ("../x", "outside the project"),
        ("src/../../x", "outside the project"),
        ("/x", "a place inside the project"),
        (".git/hooks/pre-commit", "Git's own folder"),
        ("src/.GIT/x", "Git's own folder"),
        ("README.md", "README.md is there already"),
        ("src", "src is there already"),
        ("README.md/x", ""),
    ];
    if cfg!(unix) {
        wrong.extend([("way out/x", "outside the project"), ("git link/x", "Git's own folder"), ("sub/git link/x", "Git's own folder")])
    } else {
        wrong.extend([("a:b", "doesn't allow"), ("nul.txt", "doesn't allow"), ("x.", "doesn't allow"), ("C:\\x", "inside the project")])
    }
    // The short name that Windows gives it, on disks that have such names.
    if d.home.join("git~1").exists() {
        wrong.push(("git~1/x", "Git's own folder"))
    }
    for (typed, why) in wrong {
        d.app.go(Pane::Project);
        d.app.project.list.sel = d.app.project.tree.iter().position(|n| n.path == "README.md").unwrap();
        d.keys("+");
        d.write(typed);
        d.keys("Enter");
        assert!(d.asked().contains(why) && d.app.dialog.is_some(), "{typed}: {}", d.asked());
        // What was typed is still there to be corrected.
        assert_eq!(d.app.dialog.as_ref().unwrap().field.as_ref().unwrap().value(), typed);
        d.keys("Esc")
    }
    assert_eq!(all(&d.top), before, "and nothing was made anywhere");
}

// ---- Renaming ----------------------------------------------------------------------------------------------------------
#[test]
fn a_renamed_file_keeps_what_is_not_saved_yet() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    d.write("// mine\n");
    let mine = open(&d);
    at(&mut d, "src/tree.rs");
    d.keys("Shift+F6");
    // The name without its ending is selected, so typing replaces only that.
    d.write("bush");
    d.keys("Enter");
    assert_eq!((d.note(), d.app.tab().unwrap().path.as_str()), ("Renamed to bush.rs", "src/bush.rs"));
    assert_eq!((d.app.tab().unwrap().title.as_str(), open(&d) == mine), ("bush.rs", true));
    assert!(!d.home.join("src/tree.rs").exists() && !read(&d, "src/bush.rs").contains("mine"));
    d.keys("Esc Ctrl+S");
    assert_eq!(read(&d, "src/bush.rs"), mine);
    assert!(!d.home.join("src/tree.rs").exists(), "saving doesn't bring the old one back");
    // It goes to another folder with all that is open, and comes back.
    at(&mut d, "src/bush.rs");
    d.keys("Shift+F6 Ctrl+A");
    d.write("garden/low/bush.txt");
    d.keys("Enter");
    assert_eq!((d.note(), d.app.tab().unwrap().path.as_str()), ("Moved to garden/low/bush.txt", "garden/low/bush.txt"));
    assert_eq!(d.app.tab().unwrap().file().unwrap().language, None);
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!((d.note(), d.app.tab().unwrap().path.as_str()), ("bush.rs is where it was", "src/bush.rs"));
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!((read(&d, "src/tree.rs"), d.app.tab().unwrap().path.as_str()), (mine, "src/tree.rs"));
}

#[test]
fn a_renamed_folder_takes_everything_along_and_replaces_nothing() {
    let mut d = Desk::new();
    put(&d.home, "src/deep/a.rs", "a");
    put(&d.home, "other/tree.rs", "not mine");
    d.keys("F5");
    at(&mut d, "src/deep/a.rs");
    d.keys("Enter");
    at(&mut d, "src");
    d.keys("Shift+F6");
    d.write("code");
    d.keys("Enter");
    assert_eq!(d.app.tab().unwrap().path, "code/deep/a.rs");
    assert!(tree(&d).contains(&"code/deep/a.rs"), "folders that were open still are: {:?}", tree(&d));
    let rename = |d: &mut Desk, from: &str, to: &str| {
        at(d, from);
        d.keys("Shift+F6 Ctrl+A");
        d.write(to);
        d.keys("Enter");
        let asked = d.asked();
        if d.app.dialog.is_some() {
            d.keys("Esc")
        }
        asked
    };
    assert!(rename(&mut d, "code", "other").contains("other is there already"));
    assert!(rename(&mut d, "code/tree.rs", "other/tree.rs").contains("other/tree.rs is there already"));
    assert!(rename(&mut d, "code", "code/deep/more").contains("can't move into itself"));
    assert!(rename(&mut d, "code", "../code").contains("outside the project"));
    assert_eq!((read(&d, "other/tree.rs").as_str(), read(&d, "code/deep/a.rs").as_str()), ("not mine", "a"));
    // Only the capital letters are different. On many computers that is the same file.
    assert_eq!(rename(&mut d, "README.md", "Readme.md"), "");
    assert!(fs::read_dir(&d.home).unwrap().flatten().any(|f| f.file_name() == "Readme.md"));
    assert_eq!(rename(&mut d, "Readme.md", "Readme.md"), "", "the same name again changes nothing");
}

#[test]
fn a_step_that_is_impossible_now_does_not_block_the_ones_before() {
    let mut d = Desk::new();
    at(&mut d, "README.md");
    d.keys("Delete Left Enter");
    at(&mut d, "log.txt");
    d.keys("Shift+F6");
    d.write("book");
    d.keys("Enter");
    fs::remove_file(d.home.join("book.txt")).unwrap();
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!(d.note(), "book.txt isn't there any more, so it can't go back");
    d.keys("Ctrl+Z");
    assert_eq!(read(&d, "README.md"), "# Trees\n");
}

#[test]
fn what_is_open_from_elsewhere_has_nothing_to_do_with_a_file_of_the_same_name() {
    let mut d = Desk::new();
    // The agent's version of the same file, with something written into it.
    d.choose_work("agent/a");
    d.keys("F8 Space");
    let of = |d: &Desk| d.app.tab().map(|t| (t.path.clone(), t.diff().is_some(), t.dirty()));
    assert_eq!(of(&d), Some(("src/tree.rs".into(), true, false)));
    d.keys("E");
    d.write("x");
    assert_eq!(of(&d), Some(("src/tree.rs".into(), true, true)));
    at(&mut d, "src/tree.rs");
    d.keys("Shift+F6");
    d.write("bush");
    d.keys("Enter");
    assert_eq!((d.note(), of(&d)), ("Renamed to bush.rs", Some(("src/tree.rs".into(), true, true))));
    at(&mut d, "src/bush.rs");
    d.keys("Delete Left Enter");
    assert_eq!(of(&d), Some(("src/tree.rs".into(), true, true)), "what was written there is still there");
    assert!(d.agent("a").join("src/tree.rs").exists());
}

// ---- Deleting ----------------------------------------------------------------------------------------------------------
#[test]
fn what_is_deleted_comes_back_with_everything_in_it() {
    let mut d = Desk::new();
    put(&d.home, "src/deep/a.rs", "a");
    put(&d.home, "src/build/x.o", "\0\u{1}");
    put(&d.home, ".gitignore", "/build\n/src/build\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        fs::set_permissions(d.home.join("src/deep/a.rs"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("deep/a.rs", d.home.join("src/link")).unwrap();
    }
    d.keys("F5");
    let before = all(&d.home.join("src"));
    d.app.open_file("src/tree.rs", None);
    d.settle();
    d.write("x");
    at(&mut d, "src");
    d.keys("Delete");
    let files = if cfg!(unix) { 4 } else { 3 };
    let asked = d.asked();
    assert!(asked.contains(&format!("src, with {files} files")) && asked.contains("haven't saved in tree.rs would be lost"), "{asked}");
    // A quick Enter does nothing.
    d.keys("Enter");
    assert!(d.home.join("src").exists() && d.app.tabs.len() == 1);
    d.keys("Backspace Left Enter");
    assert!(!d.home.join("src").exists() && d.app.tabs.is_empty() && d.note().starts_with("Deleted src."), "{}", d.note());
    assert!(!tree(&d).contains(&"src"));
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!((all(&d.home.join("src")), d.note()), (before, "src is back"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(d.home.join("src/deep/a.rs")).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read_link(d.home.join("src/link")).unwrap(), Path::new("deep/a.rs"));
    }
    assert_eq!(git(&d.home, &["status", "--short", "src/tree.rs"]), "");
}

#[test]
fn nothing_new_is_covered_by_what_comes_back() {
    let mut d = Desk::new();
    at(&mut d, "README.md");
    d.keys("Delete Left Enter");
    // The same name again in the same second doesn't cover the first copy.
    put(&d.home, "README.md", "second");
    d.keys("F5");
    at(&mut d, "README.md");
    d.keys("Delete Left Enter");
    put(&d.home, "README.md", "third");
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert!(
        d.asked().starts_with("There is something else at README.md now\nWhat you deleted can go beside it, as README (2).md."),
        "{}",
        d.asked()
    );
    assert_eq!(read(&d, "README.md"), "third");
    d.keys("Esc");
    fs::remove_file(d.home.join("README.md")).unwrap();
    d.keys("Ctrl+Z");
    assert_eq!(read(&d, "README.md"), "second");
    fs::remove_file(d.home.join("README.md")).unwrap();
    d.keys("Ctrl+Z");
    assert_eq!(read(&d, "README.md"), "# Trees\n");
}

#[test]
fn files_can_be_managed_without_git_and_not_without_a_choice() {
    let top = Folder::new("plain");
    let home = top.join("project");
    put(&home, "a.txt", "a");
    let mut app = start(&home, None, &top.join("notes"));
    assert_eq!(app.focus, Pane::Project);
    app.go(Pane::Editor);
    for c in [Cmd::Rename, Cmd::Delete] {
        app.run(c);
        assert!(app.dialog.is_none() && app.note.as_deref().is_some_and(|n| n.contains("Choose a file or folder")), "{:?}", app.note)
    }
    let mut d = Desk::open(&top, &home, false);
    at(&mut d, "a.txt");
    d.keys("Delete Left Enter");
    assert!(!home.join("a.txt").exists(), "{}", d.asked());
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert_eq!(read(&d, "a.txt"), "a");
}

#[test]
fn a_file_in_conflict_stays_where_it_is() {
    let mut d = Desk::new();
    git(&d.home, &["switch", "-qc", "x"]);
    put(&d.home, "log.txt", "x\n");
    save(&d.home, "x");
    git(&d.home, &["switch", "-q", "main"]);
    put(&d.home, "log.txt", "y\n");
    save(&d.home, "y");
    assert!(!desk::command(&d.home).args(["merge", "x"]).output().unwrap().status.success());
    d = d.again();
    at(&mut d, "log.txt");
    for key in ["Delete", "Shift+F6"] {
        d.keys(key);
        assert!(d.app.dialog.is_none() && d.note().contains("Resolve its conflicts first"), "{key}: {}", d.note())
    }
}

// ---- Replacing ---------------------------------------------------------------------------------------------------------
#[test]
fn replacing_in_the_open_file_is_one_step_that_undo_takes_back() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    d.write("// plant\n");
    let before = open(&d);
    let disk = read(&d, "src/tree.rs");
    // From the question what to find, with the button beside it.
    d.keys("Ctrl+F");
    d.write("plant(");
    d.keys("Tab Right Enter");
    assert!(d.app.finder.replacing && d.app.finder.file().is_some());
    d.keys("Enter");
    d.write("sow(");
    let screen = d.screen();
    assert!(screen.contains(" Replace in tree.rs ") && screen.contains("plant(sow("), "{screen}");
    // The first line stays as it is.
    d.keys("Tab Space Enter");
    let after = open(&d);
    assert_eq!(after.matches("plant(").count(), 1, "{after}");
    assert_eq!(after, {
        let i = before.find("plant(").unwrap() + 1;
        format!("{}{}", &before[..i], before[i..].replace("plant(", "sow("))
    });
    assert_eq!(read(&d, "src/tree.rs"), disk, "nothing is saved yet");
    d.keys("Ctrl+Z");
    assert_eq!(open(&d), before);
    d.keys("Ctrl+Shift+Z");
    assert_eq!(open(&d), after);
    // What is selected is what goes.
    d.keys("Ctrl+Home Shift+End Ctrl+Alt+R");
    assert_eq!((d.app.finder.field.value().as_str(), d.app.finder.stop), ("// plant", Stop::With));
}

#[test]
fn replacing_in_the_project_changes_only_what_was_chosen() {
    let mut d = Desk::new();
    // Files as they come from many programs: other line ends, a mark at the start, and no line break at the end.
    let files: [(&str, &[u8], &[u8]); 5] = [
        ("w/crlf.txt", b"old one\r\nkeep\r\nold two\r\n", b"new one\r\nkeep\r\nnew two\r\n"),
        ("w/mark.txt", b"\xef\xbb\xbfold\nold", b"\xef\xbb\xbfnew\nnew"),
        ("w/end.txt", b"a\n\n\nold", b"a\n\n\nnew"),
        ("w/mixed.txt", b"old\r\nx\nold\n", b"new\r\nx\nnew\n"),
        ("w/run.sh", b"#!/bin/sh\necho old old\n", b"#!/bin/sh\necho new new\n"),
    ];
    for (path, old, _) in files {
        fs::create_dir_all(d.home.join("w")).unwrap();
        fs::write(d.home.join(path), old).unwrap()
    }
    put(&d.home, "build/ignored.txt", "old");
    put(&d.home, "w/binary", "old\0old");
    put(&d.home, "w/left.txt", "old\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(d.home.join("w/run.sh"), fs::Permissions::from_mode(0o755)).unwrap()
    }
    d.keys("Ctrl+Shift+R");
    d.write("old");
    d.keys("Enter");
    d.write("new");
    // One file is left out.
    let i = d.app.finder.hits.iter().position(|h| h.path == "w/left.txt").unwrap();
    d.keys("Tab");
    d.app.finder.sel = i;
    d.keys("Space Enter");
    assert!(d.asked().starts_with("Replace 9 places in 5 files?") && d.asked().contains("“old” becomes “new”"), "{}", d.asked());
    d.keys("Enter");
    let now = |d: &Desk| files.map(|f| fs::read(d.home.join(f.0)).unwrap());
    assert_eq!(now(&d), files.map(|f| f.2.to_vec()));
    assert!(d.note().starts_with("Replaced 9 places in 5 files."), "{}", d.note());
    for (path, text) in [("build/ignored.txt", "old"), ("w/binary", "old\0old"), ("w/left.txt", "old\n")] {
        assert_eq!(read(&d, path), text)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(d.home.join("w/run.sh")).unwrap().permissions().mode() & 0o777, 0o755)
    }
    // One of them changes again before all of it is taken back.
    fs::write(d.home.join("w/end.txt"), "somebody was here").unwrap();
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z");
    assert!(d.asked().starts_with("1 file left alone\n  w/end.txt: it changed again since then"), "{}", d.asked());
    for (path, old, _) in files {
        let want = if path == "w/end.txt" { b"somebody was here" } else { old };
        assert_eq!(fs::read(d.home.join(path)).unwrap(), want, "{path}")
    }
}

#[test]
fn a_file_that_changed_since_the_search_is_left_alone() {
    let mut d = Desk::new();
    put(&d.home, "a.txt", "old\n");
    put(&d.home, "b.txt", "x\nold\n");
    put(&d.home, "c.txt", "old\n");
    d.keys("Ctrl+Shift+R");
    d.write("old");
    d.keys("Enter");
    d.write("new");
    d.keys("Enter");
    // An agent is quicker than the user.
    put(&d.home, "b.txt", "old\nx\nold\n");
    fs::remove_file(d.home.join("c.txt")).unwrap();
    d.keys("Enter");
    assert_eq!((read(&d, "a.txt").as_str(), read(&d, "b.txt").as_str()), ("new\n", "old\nx\nold\n"));
    assert!(d.asked().contains("b.txt: it is different from what was found") && d.asked().contains("c.txt:"), "{}", d.asked());
    assert!(!d.home.join("c.txt").exists());
}

#[test]
fn unsaved_text_is_never_replaced_over() {
    let mut d = Desk::new();
    put(&d.home, "log.txt", "pine\n");
    d.app.open_file("log.txt", None);
    d.settle();
    d.write("pine more ");
    d.keys("Ctrl+Shift+R");
    d.write("pine");
    d.keys("Enter");
    d.write("two");
    d.keys("Enter");
    assert!(d.asked().starts_with("Save first?\n  log.txt"), "{}", d.asked());
    assert_eq!(read(&d, "log.txt"), "pine\n");
    // After saving, it searches again, and then finds what was just written.
    d.keys("Enter Enter");
    assert!(d.asked().starts_with("Replace 2 places in 1 file?"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!((read(&d, "log.txt").as_str(), open(&d).as_str()), ("two more two\n", "two more two\n"));
}

#[test]
fn a_pattern_can_use_parts_and_mistakes_are_said_before_anything_happens() {
    let mut d = Desk::new();
    d.keys("Ctrl+Shift+R");
    d.write(r"plant\((\d)\)");
    // The switches are the last stop, and letters mean them there.
    d.keys("Shift+Tab X Tab Enter");
    d.write("$2");
    d.keys("Enter");
    assert!(d.app.dialog.is_none() && d.note().contains("The pattern has no part called $2"), "{}", d.note());
    d.keys("Ctrl+A");
    d.write("sow($1, $1)");
    d.keys("Enter Enter");
    assert!(read(&d, "src/tree.rs").contains("sow(1, 1);"), "{}", read(&d, "src/tree.rs"));
    // Back to finding only, with the same key as in the hint. What is gone isn't in the list any more, and Enter opens a place again.
    d.keys("Ctrl+Shift+F");
    assert!(d.app.finder.hits.is_empty() && d.screen().contains("0 matches in 0 files"), "{}", d.screen());
    d.keys("Esc");
    back(&mut d);
    d.keys("Ctrl+Shift+F");
    assert!(!d.app.finder.replacing);
    d.keys("Ctrl+R");
    assert!(d.app.finder.replacing);
    d.keys("Ctrl+R Enter");
    assert_eq!(d.app.focus, Pane::Editor);
}

#[test]
fn a_mouse_can_do_all_of_it_too() {
    let mut d = Desk::new();
    put(&d.home, "a.txt", "old\nold\n");
    d.app.run(Cmd::ReplaceInFiles);
    d.write("old");
    d.click(Target::Typing(Stop::With));
    d.write("new");
    d.click(Target::Tick(1));
    assert_eq!((d.app.finder.chosen().count(), d.app.finder.stop), (1, Stop::Hits));
    d.click(Target::Choice(0));
    assert!(matches!(d.app.mode, Mode::Find) && d.app.tabs.is_empty(), "a click on a line chooses it, and changes nothing");
    d.click(Target::Switch(1));
    assert_eq!((d.app.finder.query.word, d.app.finder.chosen().count()), (true, 2), "a new search starts with all lines");
    d.click(Target::Tick(0));
    d.keys("Enter");
    d.button("Replace");
    assert_eq!(read(&d, "a.txt"), "old\nnew\n");
    // The actions for a file are where the right mouse button finds them.
    d.keys("F5");
    let row = d.app.project.tree.iter().position(|n| n.path == "a.txt").unwrap();
    let (x, y) = d.cell(Target::Row(Pane::Project, row));
    d.mouse(Mouse::Menu, x, y);
    d.item(Cmd::Delete);
    assert!(d.asked().starts_with("Delete a.txt?"), "{}", d.asked());
    d.button("Delete");
    assert!(!d.home.join("a.txt").exists());
}

// ---- What the audit found ----------------------------------------------------------------------------------------------
fn replace(d: &mut Desk, what: &str, with: &str) {
    d.keys("Ctrl+Shift+R Ctrl+A");
    d.write(what);
    d.keys("Enter Ctrl+A Delete");
    d.write(with);
    d.keys("Enter");
}
fn back(d: &mut Desk) {
    d.app.go(Pane::Project);
    d.keys("Ctrl+Z")
}

/// Only where capital letters make a difference can both be there. On the other disks, there is one file with either name.
#[test]
#[cfg(unix)]
fn a_link_never_takes_the_place_of_what_it_leads_to() {
    let mut d = Desk::new();
    let (link, file) = (d.home.join("readme.md"), d.home.join("README.md"));
    if link.exists() {
        at(&mut d, "README.md");
        d.keys("Shift+F6 Ctrl+A");
        d.write("readme.md");
        d.keys("Enter");
        assert_eq!(d.note(), "Renamed to readme.md");
        assert!(tree(&d).contains(&"readme.md") && !tree(&d).contains(&"README.md"));
        return;
    }
    std::os::unix::fs::symlink("README.md", &link).unwrap();
    d.keys("F5");
    at(&mut d, "readme.md");
    d.keys("Shift+F6 Ctrl+A");
    d.write("README.md");
    d.keys("Enter");
    assert!(d.asked().contains("README.md is there already"), "{}", d.asked());
    assert_eq!((fs::read_to_string(&file).unwrap().as_str(), fs::read_link(&link).unwrap()), ("# Trees\n", "README.md".into()));
}

#[test]
fn several_replacements_in_the_same_files_can_all_be_taken_back() {
    let mut d = Desk::new();
    put(&d.home, "a.txt", "one\n");
    put(&d.home, "b.txt", "one one\n");
    for (what, with) in [("one", "two"), ("two", "three"), ("three", "four")] {
        replace(&mut d, what, with);
        d.keys("Enter");
    }
    assert_eq!((read(&d, "a.txt").as_str(), read(&d, "b.txt").as_str()), ("four\n", "four four\n"));
    for want in ["three", "two", "one"] {
        back(&mut d);
        assert_eq!((d.asked(), read(&d, "a.txt")), (String::new(), format!("{want}\n")));
        assert_eq!(read(&d, "b.txt"), format!("{want} {want}\n"));
    }
    // Also if a file, or the folder around it, got another name in between.
    put(&d.home, "deep/c.txt", "one\n");
    replace(&mut d, "one", "two");
    d.keys("Enter");
    for (from, to) in [("deep/c.txt", "deep/d.txt"), ("deep", "deeper")] {
        at(&mut d, from);
        d.keys("Shift+F6 Ctrl+A");
        d.write(to);
        d.keys("Enter");
    }
    replace(&mut d, "two", "three");
    d.keys("Enter");
    assert_eq!(read(&d, "deeper/d.txt"), "three\n");
    for _ in 0..4 {
        back(&mut d);
        assert_eq!(d.asked(), "")
    }
    assert_eq!((read(&d, "deep/c.txt").as_str(), read(&d, "a.txt").as_str()), ("one\n", "one\n"));
    fs::remove_dir_all(d.home.join("deep")).unwrap();
    // If somebody wrote into one of them in between, that stays, with every step.
    replace(&mut d, "one", "two");
    d.keys("Enter");
    replace(&mut d, "two", "three");
    d.keys("Enter");
    put(&d.home, "a.txt", "an agent was here\n");
    for _ in 0..2 {
        back(&mut d);
        assert!(d.asked().contains("a.txt: it changed again since then"), "{}", d.asked());
        d.keys("Esc")
    }
    assert_eq!((read(&d, "a.txt").as_str(), read(&d, "b.txt").as_str()), ("an agent was here\n", "one one\n"));
}

#[test]
fn only_text_that_is_utf_8_is_replaced() {
    let mut d = Desk::new();
    // In Shift-JIS, the second half of a sign can look like an A.
    let odd: [(&str, &[u8]); 3] =
        [("o/sjis.txt", b"\x83\x41\x83\x65 A\n"), ("o/latin.txt", b"Gr\xf6\xdfe A\n"), ("o/wide.txt", b"\xff\xfeA\0\n\0")];
    fs::create_dir_all(d.home.join("o")).unwrap();
    odd.iter().for_each(|(p, b)| fs::write(d.home.join(p), b).unwrap());
    put(&d.home, "o/plain.txt", "A\n");
    replace(&mut d, "A", "Qx");
    d.keys("Enter");
    assert_eq!(read(&d, "o/plain.txt"), "Qx\n");
    assert!(d.asked().contains("o/sjis.txt: it isn't UTF-8 text"), "{}", d.asked());
    odd.iter().for_each(|(p, b)| assert_eq!(fs::read(d.home.join(p)).unwrap(), *b, "{p}"));
}

#[test]
fn blanks_go_from_the_ends_of_lines_with_any_line_ends() {
    let mut d = Desk::new();
    fs::write(d.home.join("w.txt"), "one  \r\ntwo;\r\nthree \n").unwrap();
    d.keys("Ctrl+Shift+R");
    d.write(r"\s+$");
    d.keys("Shift+Tab X Tab Enter Enter");
    assert!(d.asked().starts_with("Replace 2 places in 1 file?"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!((read(&d, "w.txt").as_str(), d.asked()), ("one\r\ntwo;\r\nthree\n", String::new()));
    replace(&mut d, ";$", " end");
    d.keys("Enter");
    assert_eq!(read(&d, "w.txt"), "one\r\ntwo end\r\nthree\n");
}

#[test]
fn a_file_that_is_only_for_reading_is_left_alone() {
    let mut d = Desk::new();
    put(&d.home, "locked.txt", "qq\n");
    let mut rights = fs::metadata(d.home.join("locked.txt")).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(d.home.join("locked.txt"), rights.clone()).unwrap();
    replace(&mut d, "qq", "rr");
    d.keys("Enter");
    assert_eq!(read(&d, "locked.txt"), "qq\n");
    assert!(d.asked().contains("locked.txt: it is only for reading"), "{}", d.asked());
    // Nothing happened, so there is nothing to boast about, and no step to take back.
    assert!(!d.note().contains("Replaced"), "{}", d.note());
    d.keys("Esc");
    back(&mut d);
    assert_eq!(d.note(), "There is nothing to take back here");
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    fs::set_permissions(d.home.join("locked.txt"), rights).unwrap()
}

#[test]
fn folders_that_were_made_on_the_way_go_again() {
    let mut d = Desk::new();
    at(&mut d, "README.md");
    d.keys("Shift+F6 Ctrl+A");
    d.write("docs/more/README.md");
    d.keys("Enter");
    assert_eq!(read(&d, "docs/more/README.md"), "# Trees\n");
    at(&mut d, "src");
    d.keys("Delete Left Enter");
    d.keys("+");
    d.write("/");
    d.keys("Esc");
    at(&mut d, "log.txt");
    d.keys("+");
    d.write("src/deep/c.txt");
    d.keys("Enter");
    assert!(d.home.join("src/deep/c.txt").exists());
    back(&mut d);
    assert!(!d.home.join("src").exists(), "nothing is left that would be in the way of the next step");
    back(&mut d);
    assert_eq!((d.note(), d.home.join("src/tree.rs").exists()), ("src is back", true));
    back(&mut d);
    assert_eq!((read(&d, "README.md").as_str(), d.home.join("docs").exists()), ("# Trees\n", false));
}

#[test]
fn a_step_that_has_no_place_any_more_can_go_beside_it_or_be_left_out() {
    let mut d = Desk::new();
    for text in ["second", "third"] {
        at(&mut d, "README.md");
        d.keys("Delete Left Enter");
        put(&d.home, "README.md", text);
        d.keys("F5");
    }
    back(&mut d);
    assert!(d.asked().starts_with("There is something else at README.md now"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!((read(&d, "README.md").as_str(), read(&d, "README (2).md").as_str()), ("third", "second"));
    assert_eq!(d.note(), "README.md is back as README (2).md");
    back(&mut d);
    d.keys("Tab Enter");
    assert_eq!((d.asked(), all(&d.home).iter().filter(|p| p.ends_with("README (3).md")).count()), (String::new(), 0));
    back(&mut d);
    assert_eq!(d.note(), "There is nothing to take back here");
    let kept = all(&d.top.join("notes/deleted"));
    assert!(kept.iter().any(|p| fs::read_to_string(p).unwrap() == "# Trees\n"), "the copy stays: {kept:?}");
}

#[test]
fn a_renaming_that_cannot_go_back_does_not_block_the_steps_before() {
    let mut d = Desk::new();
    for (from, to) in [("log.txt", "first.txt"), ("README.md", "b.md")] {
        at(&mut d, from);
        d.keys("Shift+F6 Ctrl+A");
        d.write(to);
        d.keys("Enter");
    }
    put(&d.home, "README.md", "an agent's");
    back(&mut d);
    assert!(d.asked().starts_with("b.md could not go back to README.md\nREADME.md is there already."), "{}", d.asked());
    // It works as soon as nothing is in the way, so a plain Enter changes nothing yet.
    d.keys("Enter");
    back(&mut d);
    d.keys("Right Enter");
    back(&mut d);
    assert_eq!((d.asked(), d.note()), (String::new(), "log.txt is where it was"));
    assert_eq!((read(&d, "README.md").as_str(), read(&d, "b.md").as_str()), ("an agent's", "# Trees\n"));
}

#[test]
fn what_an_agent_writes_right_after_saving_is_seen() {
    // The state that Hexcomb remembers is the one of its own text, however soon somebody else comes.
    let top = Folder::new("after");
    let p = top.join("a.txt");
    fs::write(&p, "one\n").unwrap();
    let known = hexcomb_app::disk::stamp(&p);
    let stop = Arc::new(AtomicBool::new(false));
    let (q, s) = (p.clone(), stop.clone());
    let agent = thread::spawn(move || {
        while !s.load(Relaxed) {
            if fs::read(&q).is_ok_and(|b| b == b"two\n") {
                return fs::write(&q, "two\nagent\n").unwrap();
            }
        }
    });
    let ours = hexcomb_app::disk::save(&p, "two\n", known, false).ok().unwrap();
    thread::sleep(Duration::from_millis(50));
    stop.store(true, Relaxed);
    agent.join().unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "two\nagent\n");
    assert!(hexcomb_app::disk::save(&p, "three\n", ours, false).is_err(), "it must ask first");
    assert_eq!(fs::read_to_string(&p).unwrap(), "two\nagent\n");
}

#[test]
fn hexcomb_says_what_an_earlier_one_did_not_finish() {
    let mut d = Desk::new();
    d.app.take(Event::Recovered(vec![]));
    assert_eq!(d.asked(), "");
    put(&d.home, "big/a.txt", "");
    d.app.take(Event::Recovered(vec!["Hexcomb ended while it moved big, so it is back in farm".into()]));
    d.settle();
    assert!(d.asked().starts_with("Something was not finished\nHexcomb ended while it moved big"), "{}", d.asked());
    assert!(tree(&d).contains(&"big"));
}

#[test]
fn what_is_typed_after_the_question_is_not_lost() {
    let mut d = Desk::new();
    d.app.open_file("src/tree.rs", None);
    d.settle();
    at(&mut d, "src");
    d.keys("Delete");
    let Some(Then::Files(act)) = d.app.dialog.as_ref().map(|q| q.buttons[0].1.clone()) else { panic!() };
    // The question said nothing about unsaved text, because there was none.
    assert!(!d.asked().contains("haven't saved"));
    d.keys("Esc");
    d.app.go(Pane::Editor);
    d.write("typed later ");
    d.app.take(Event::Changed(Box::new(act), Ok(Outcome::default())));
    assert!(open(&d).starts_with("typed later "), "the tab is still there");
    // Whoever agrees to lose it gets no second question.
    at(&mut d, "src");
    d.keys("Delete");
    assert!(d.asked().contains("What you haven't saved in tree.rs would be lost."), "{}", d.asked());
    d.keys("Left Enter");
    assert!(d.app.tab().is_none());
}

#[test]
fn an_agents_folder_inside_the_project_is_left_out_unless_the_user_wants_it() {
    let mut d = Desk::new();
    put(&d.home, "a.txt", "zebra\n");
    save(&d.home, "Zebra");
    git(&d.home, &["worktree", "add", "-q", ".agents/in", "-b", "agent/in"]);
    put(&d.home.join(".agents/in"), "b.txt", "zebra\n");
    d.keys("F5");
    replace(&mut d, "zebra", "horse");
    assert!(d.asked().starts_with("Replace 1 place in 1 file?") && !d.asked().contains("agent"), "{}", d.asked());
    d.keys("Enter");
    assert_eq!((read(&d, "a.txt").as_str(), read(&d, ".agents/in/a.txt").as_str()), ("horse\n", "zebra\n"));
    // Two lines are left now, both of the agent's. A chooses all of them.
    d.keys("Ctrl+Shift+R");
    let found = |d: &Desk| d.app.finder.hits.iter().map(|h| h.path.clone()).collect::<Vec<_>>();
    assert_eq!(found(&d), [".agents/in/a.txt", ".agents/in/b.txt"]);
    assert_eq!(d.app.finder.chosen().count(), 0);
    d.keys("Tab Tab A Enter");
    assert!(d.asked().contains("2 files of them belong to an agent's work"), "{}", d.asked());
}

#[test]
fn a_place_is_called_as_it_is_on_the_disk() {
    let mut d = Desk::new();
    let same = d.home.join("SRC").exists();
    at(&mut d, "log.txt");
    d.keys("Enter");
    at(&mut d, "log.txt");
    d.keys("Shift+F6 Ctrl+A");
    d.write("SRC/log.txt");
    d.keys("Enter");
    let want = if same { "src/log.txt" } else { "SRC/log.txt" };
    assert_eq!((d.app.tab().unwrap().path.as_str(), tree(&d).contains(&want)), (want, true));
    // Without a change, a name with a blank at its end stays as it is, where the system has such names.
    if cfg!(unix) {
        put(&d.home, "trail ", "x");
        d.keys("F5");
        at(&mut d, "trail ");
        d.keys("Shift+F6 Enter");
        assert!(d.home.join("trail ").exists() && !d.home.join("trail").exists(), "{}", d.asked());
    }
}

// ---- What others do ----------------------------------------------------------------------------------------------------
#[test]
fn files_that_an_agent_makes_or_removes_show_by_themselves() {
    let mut d = Desk::new();
    at(&mut d, "src/tree.rs");
    // It looks every few seconds. Going to another window and back makes it look now.
    let look = |d: &mut Desk| {
        d.app.go(Pane::Review);
        d.app.go(Pane::Project);
        d.settle()
    };
    look(&mut d);
    put(&d.home, "src/bush.rs", "fn bush() {}\n");
    put(&d.home, "closed/later.rs", "");
    look(&mut d);
    assert!(tree(&d).contains(&"src/bush.rs") && tree(&d).contains(&"closed"), "{:?}", tree(&d));
    assert_eq!(d.app.project.tree[d.app.project.list.sel].path, "src/tree.rs", "what was selected still is");
    // Go to File knows them too, and in folders that aren't open.
    d.keys("Ctrl+P");
    d.write("later");
    assert!(d.screen().contains("later.rs"), "{}", d.screen());
    d.keys("Esc");
    fs::remove_file(d.home.join("src/bush.rs")).unwrap();
    look(&mut d);
    assert!(!tree(&d).contains(&"src/bush.rs"));
    // Where Git has nothing to say, the folders themselves tell.
    let top = Folder::new("plain");
    put(&top.join("p"), "a.txt", "a");
    let mut app = start(&top.join("p"), None, &top.join("notes"));
    put(&top.join("p"), "b.txt", "b");
    app.run(Cmd::Review);
    app.go(Pane::Review);
    app.go(Pane::Project);
    app.tick();
    assert_eq!(app.project.tree.iter().map(|n| n.path.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
}

#[test]
fn enter_opens_the_file_that_the_user_sees_also_if_others_come_meanwhile() {
    let mut d = Desk::new();
    d.keys("Ctrl+P");
    d.write("e");
    d.keys("Down");
    let Mode::Pick { sel, hits, .. } = &d.app.mode else { panic!() };
    let seen = d.app.names.get(hits[*sel]).to_string();
    let more = ["a/e", "b/e", "e"].map(String::from).into_iter().chain(d.app.names.iter().map(String::from));
    let mut more: Vec<String> = more.collect();
    more.sort();
    d.app.take(Event::Files(Names::new(more), vec![], vec![]));
    d.keys("Enter");
    assert_eq!(d.app.tab().unwrap().path, seen);
}

#[test]
fn the_bottom_line_never_runs_into_itself() {
    let mut d = Desk::new();
    d.choose_work("agent/a");
    d.keys("F8");
    hexcomb_app::beside::tell(&d.agent("a"), Some(d.top.join("notes")), ("Claude", "1"), State::parse("working"), "", None).unwrap();
    d.keys("F5");
    // The message about reloading stands there first.
    d.keys("Down");
    assert!(d.screen().contains("Claude is working"), "{}", d.screen());
    for w in 60..200 {
        d.app.windows.size.0 = w;
        let screen = d.screen();
        let line = screen.lines().last().unwrap();
        let state = line.contains("Claude is working");
        assert!(!line.contains("Claude") || state, "{w}: {line}");
        assert!(!line.contains("Space") || line.contains("   Space reviewed") || line.contains("  Space reviewed"), "{w}: {line}")
    }
}

// ---- The start ---------------------------------------------------------------------------------------------------------
#[test]
fn hexcomb_starts_with_the_files_and_says_what_waits() {
    let mut d = Desk::new();
    assert_eq!(d.app.focus, Pane::Project);
    let screen = d.screen();
    assert!(screen.contains("README.md") && !screen.contains("agent/a/"), "{screen}");
    assert!(d.note().contains("4 changes in other branches to review. F8 goes to the first"), "{}", d.note());
    // Work that comes later is noticed too, although the Review window isn't open.
    put(&d.agent("b"), "more.txt", "more\n");
    d.keys("F5");
    assert_eq!((d.left("agent/b"), d.app.focus), (2, Pane::Project));
    d.keys("F8");
    assert!(d.app.tab().unwrap().diff().is_some());
    // Where nothing waits, nothing is said.
    let top = Folder::new("quiet");
    let home = top.join("project");
    init(&home);
    put(&home, "a.txt", "a");
    save(&home, "Start");
    assert_eq!(Desk::open(&top, &home, true).note(), "");
}
