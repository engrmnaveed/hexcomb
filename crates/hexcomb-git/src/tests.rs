//! Real Git is the referee here: whatever it says is right, and Hexcomb has to agree.
use super::*;
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::Write as _,
    process::{Command, Stdio},
    sync::atomic::AtomicU32,
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str], input: &str) -> String {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "core.quotePath=false"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in [
        ("GIT_AUTHOR_NAME", "Ann Author"),
        ("GIT_AUTHOR_EMAIL", "ann@example.com"),
        ("GIT_COMMITTER_NAME", "Cal Committer"),
        ("GIT_COMMITTER_EMAIL", "cal@example.com"),
        ("GIT_AUTHOR_DATE", "1700000000 +0500"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ] {
        c.env(k, v);
    }
    let mut child = c.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn folder() -> Temp {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("hexcomb-git-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q", "-b", "main"], "");
    for (k, v) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
        git(&d, &["config", k, v], "");
    }
    // Git for Windows changes line endings unless told otherwise, and these tests compare exact bytes.
    git(&d, &["config", "core.autocrlf", "false"], "");
    Temp(crate::real(&d).unwrap())
}

/// Names that need care. Windows doesn't allow the worst ones.
const QUOTED: &str = if cfg!(windows) { "new 'name'" } else { "new \"name\"" };
const BROKEN: &str = if cfg!(windows) { "dir/é line" } else { "dir/é\nline" };
const PATTERN: &str = if cfg!(windows) { "[b]b" } else { "[b]*" };

fn write(d: &Temp, path: &str, text: &str) {
    let p = d.0.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn save(d: &Temp, message: &str) -> Id {
    git(&d.0, &["add", "-A"], "");
    git(&d.0, &["commit", "-qm", message], "");
    git(&d.0, &["rev-parse", "HEAD"], "").trim().parse().unwrap()
}

fn trusted(d: &Temp) -> Repo {
    let r = Repo::open(&d.0).unwrap();
    r.trust(true);
    r
}

fn random(seed: &mut u64, n: u64) -> u64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) % n
}

/// A tangled history with many merges, some of three parents. With `skew`, clocks are often wrong.
fn tangled(d: &Temp, n: u64, skew: bool, mut seed: u64) {
    let (mut s, mut tips): (String, Vec<u64>) = ("blob\nmark :900000\ndata 1\nx\n".into(), vec![]);
    for i in 1..=n {
        let mut parents = vec![];
        for _ in 0..[1, 1, 1, 1, 2, 2, 3][random(&mut seed, 7) as usize] {
            if !tips.is_empty() {
                let k = random(&mut seed, tips.len() as u64) as usize;
                if !parents.contains(&tips[k]) {
                    parents.push(if tips.len() > 4 || random(&mut seed, 3) > 0 { tips.remove(k) } else { tips[k] });
                }
            }
        }
        let time = 1_600_000_000 + i * 60 - if skew && random(&mut seed, 4) == 0 { random(&mut seed, 4000) } else { 0 };
        write!(s, "commit refs/heads/b{i}\nmark :{i}\nauthor A <a@example.com> {time} +0000\ncommitter C <c@example.com> {time} +0000\ndata 3\nm {}\n", i % 10).unwrap();
        for (k, p) in parents.iter().enumerate() {
            writeln!(s, "{} :{p}", if k == 0 { "from" } else { "merge" }).unwrap();
        }
        writeln!(s, "M 100644 :900000 f{}\n", i % 9).unwrap();
        tips.push(i);
    }
    git(&d.0, &["fast-import", "--quiet"], &s);
    git(&d.0, &["symbolic-ref", "HEAD", &format!("refs/heads/b{n}")], "");
}

fn load(r: &Repo) -> History {
    let reader = r.reader();
    let tips = reader.refs().unwrap().into_iter().map(|r| r.target).collect();
    reader.history(tips, &AtomicBool::new(false), |_| {}).unwrap().unwrap()
}

#[test]
fn history_is_in_the_same_order_as_gits() {
    for seed in 1..4 {
        let d = folder();
        tangled(&d, 700, false, seed);
        let h = load(&Repo::open(&d.0).unwrap());
        let ours: Vec<String> = (0..h.len()).map(|r| h.id(r).to_string()).collect();
        assert_eq!(ours, git(&d.0, &["log", "--branches", "--date-order", "--format=%H"], "").lines().collect::<Vec<_>>());
        for line in git(&d.0, &["log", "--branches", "--format=%H %P"], "").lines() {
            let all: Vec<Id> = line.split(' ').filter_map(|i| i.parse().ok()).collect();
            let row = h.row(all[0]).unwrap();
            assert_eq!(h.parents(row).map(|p| h.id(p as usize)).collect::<Vec<_>>(), all[1..]);
        }
        assert_eq!(h.row_by_prefix(&ours[300][..9].to_uppercase()), Some(300));
    }
}

#[test]
fn wrong_clocks_never_put_a_parent_before_its_child() {
    let d = folder();
    tangled(&d, 900, true, 5);
    let r = Repo::open(&d.0).unwrap();
    let h = load(&r);
    assert_eq!(h.len(), 900);
    for row in 0..h.len() {
        assert!(h.parents(row).all(|p| p as usize > row));
    }
    let mut first = None;
    let tips = r.reader().refs().unwrap().into_iter().map(|r| r.target).collect();
    r.reader().history(tips, &AtomicBool::new(false), |p| first = Some(p)).unwrap();
    let first = first.expect("a first page arrives early");
    assert!(!first.complete && first.len() == 400);
}

/// Many agents at once: each works on a branch of its own for a while, then it is merged, and some never are.
fn agents(d: &Temp, n: u64, mut seed: u64) {
    let mut s: String = "blob\nmark :900000\ndata 1\nx\n".into();
    let (mut main, mut open): (u64, Vec<u64>) = (1, vec![]);
    for i in 1..=n {
        let k = random(&mut seed, 14) as usize;
        let parents = match k {
            _ if i == 1 => vec![],
            0 | 1 => vec![main],
            2 if !open.is_empty() => vec![main, open.remove(random(&mut seed, open.len() as u64) as usize)],
            _ if open.len() < 9 && random(&mut seed, 6) == 0 => {
                open.push(main);
                vec![main]
            }
            _ if !open.is_empty() => vec![open[k % open.len()]],
            _ => vec![main],
        };
        if parents.first() == Some(&main) && (k < 3 || open.is_empty()) || i == 1 {
            main = i
        } else if let Some(o) = open.iter_mut().rev().find(|o| parents.first() == Some(*o)) {
            *o = i
        }
        let time = 1_600_000_000 + i * 60;
        write!(s, "commit refs/heads/b{i}\nmark :{i}\ncommitter C <c@example.com> {time} +0000\ndata 3\nm {}\n", i % 10).unwrap();
        for (k, p) in parents.iter().enumerate() {
            writeln!(s, "{} :{p}", if k == 0 { "from" } else { "merge" }).unwrap();
        }
        writeln!(s, "M 100644 :900000 f{}\n", i % 9).unwrap();
    }
    git(&d.0, &["fast-import", "--quiet"], &s);
    git(&d.0, &["symbolic-ref", "HEAD", &format!("refs/heads/b{main}")], "");
}

/// Follows every line of a graph downwards. Each commit must lead to exactly its parents. Returns how many lines were cut.
fn follow(g: &Graph, h: &History) -> usize {
    let rows = g.cells(h, 0..g.len());
    // Which commits each open lane may still lead to, and which links were cut: from where to where.
    let mut open: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut last: HashMap<u32, u32> = HashMap::new();
    let mut cut: Vec<(u32, u32)> = vec![];
    // Every link that was drawn in some way, to compare with the ones there are.
    let mut links: Vec<(u32, u32)> = vec![];
    for (i, cells) in rows.iter().enumerate() {
        let (me, parents) = (i as u32, g.parents(h, i));
        assert_eq!(cells.iter().filter(|c| c.ch == '●').count(), 1);
        links.extend(parents.iter().map(|p| (me, *p)));
        for c in cells {
            assert_eq!(c.to != NONE, matches!(c.ch, '↓' | '↑'), "row {i}: only arrows lead somewhere");
            match c.ch {
                '│' | '┼' => assert!(open.contains_key(&c.lane), "row {i}: a line that belongs to no commit"),
                '╯' | '╰' | '┴' => assert!(open.remove(&c.lane).unwrap().contains(&me), "row {i}: a line ends at the wrong commit"),
                '╮' | '╭' | '┬' => {
                    open.insert(c.lane, parents[1..].to_vec());
                    last.insert(c.lane, me);
                }
                '┤' | '├' => assert!(open[&c.lane].iter().any(|p| parents.contains(p)), "row {i}: joined to the wrong line"),
                '↓' => {
                    assert!(open.remove(&c.lane).unwrap().contains(&c.to), "row {i}: an arrow to the wrong commit");
                    assert_eq!(last[&c.lane] + 1, me, "row {i}: a long line gets its arrow at once");
                    assert!(c.to - (me - 1) > LONG, "row {i}: a short line was cut");
                    cut.push((me - 1, c.to))
                }
                '↑' => {
                    let nearest = cut.iter().filter(|l| l.1 == me + 1).map(|l| l.0).max();
                    assert_eq!(nearest, Some(c.to), "row {i}: an arrow back to the wrong commit");
                    assert!(open.insert(c.lane, vec![me + 1]).is_none(), "row {i}: two lines in one lane")
                }
                '●' => {
                    assert!(open.remove(&c.lane).is_none_or(|t| t.contains(&me)), "row {i}: a line leads to the wrong commit");
                    if let Some(p) = parents.first() {
                        open.insert(c.lane, vec![*p]);
                        last.insert(c.lane, me);
                    }
                }
                _ => {}
            }
        }
        for l in &cut {
            assert!(l.1 != me || rows[i - 1].iter().any(|c| c.ch == '↑'), "row {i}: nothing shows that a line comes from above")
        }
    }
    assert!(open.is_empty(), "lines that lead nowhere: {open:?}");
    assert!(cut.iter().all(|l| links.contains(l)), "an arrow for a link that doesn't exist");
    let long = links.iter().filter(|(a, b)| b - a > LONG).count();
    assert!(cut.len() <= long && (long == 0 || !cut.is_empty()), "{} of {long} long links are cut", cut.len());
    for start in [0, 100, 255, 256, 511, 700] {
        let end = (start + 40).min(g.len());
        assert_eq!(g.cells(h, start.min(end)..end), rows[start.min(end)..end], "drawing from the middle must look the same");
    }
    cut.len()
}

#[test]
fn graph_lines_lead_from_every_commit_to_its_parents() {
    let d = folder();
    tangled(&d, 800, true, 9);
    let h = load(&Repo::open(&d.0).unwrap());
    follow(&Graph::new(&h, None), &h);
    for seed in 1..5 {
        let d = folder();
        agents(&d, 900, seed);
        let h = load(&Repo::open(&d.0).unwrap());
        let cut = follow(&Graph::new(&h, None), &h);
        assert!(cut >= 10, "only {cut} long lines, so this proves little");
        // A filtered list has other distances, and must be just as right.
        let some = (0..h.len() as u32).filter(|r| r % 3 != seed as u32 % 3).collect();
        follow(&Graph::new(&h, Some(some)), &h);
    }
}

#[test]
fn cutting_long_lines_keeps_the_graph_narrow() {
    let d = folder();
    let mut s: String = "blob\nmark :900000\ndata 1\nx\n".into();
    // Twelve agents start at the same commit. Main goes on for a while, and then all of them are merged.
    for i in 1..=73 {
        let from = match i {
            1 => "".into(),
            2..=13 => "from :1\n".to_string(),
            14 => "from :1\n".into(),
            62..=73 => format!("from :{}\nmerge :{}\n", i - 1, i - 60),
            _ => format!("from :{}\n", i - 1),
        };
        let time = 1_600_000_000 + i * 60;
        write!(s, "commit refs/heads/b{i}\nmark :{i}\ncommitter C <c@example.com> {time} +0000\ndata 1\nm\n{from}M 100644 :900000 f\n\n")
            .unwrap();
    }
    git(&d.0, &["fast-import", "--quiet"], &s);
    let h = load(&Repo::open(&d.0).unwrap());
    let g = Graph::new(&h, None);
    follow(&g, &h);
    let drawn = graph::lines(&g, &h);
    assert_eq!(drawn[..3], ["●─╮", "●─↓─╮", "●─╮ ↓"], "{drawn:#?}");
    let arrows = |ch: char| drawn.iter().filter(|l| l.contains(ch)).count();
    assert_eq!((arrows('↓'), arrows('↑')), (12, 12), "each branch leaves once and comes back once: {drawn:#?}");
    assert!(drawn[14..40].iter().all(|l| l == "●"), "nothing but main in the middle: {drawn:#?}");
}

#[test]
fn small_graphs_look_right() {
    let d = folder();
    write(&d, "a", "1");
    save(&d, "one");
    git(&d.0, &["checkout", "-qb", "side"], "");
    write(&d, "b", "1");
    save(&d, "two");
    git(&d.0, &["checkout", "-q", "main"], "");
    write(&d, "c", "1");
    save(&d, "three");
    git(&d.0, &["merge", "-q", "--no-ff", "-m", "four", "side"], "");
    let h = load(&Repo::open(&d.0).unwrap());
    let drawn = graph::lines(&Graph::new(&h, None), &h);
    assert_eq!((drawn[0].as_str(), drawn[3].as_str()), ("●─╮", "●─╯"));
    let only = Graph::new(&h, Some(vec![0, 3]));
    assert_eq!(graph::lines(&only, &h), ["●", "●"]);
    assert_eq!((only.row(1), only.place(3), only.place(2)), (3, Some(1), None));
}

#[test]
fn branches_and_commits_match_git() {
    let d = folder();
    write(&d, "a", "1");
    let one = save(&d, "Subject line\nthat wraps\n\nBody é\n\n  indented");
    git(&d.0, &["branch", "x/y"], "");
    git(&d.0, &["tag", "-a", "v1", "-m", "tag"], "");
    git(&d.0, &["tag", "tree-tag", "HEAD^{tree}"], "");
    git(&d.0, &["update-ref", "refs/remotes/origin/main", "HEAD"], "");
    git(&d.0, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"], "");
    let r = Repo::open(&d.0.join(".")).unwrap();
    let refs = r.reader().refs().unwrap();
    assert_eq!(
        refs.iter().map(|r| (r.name.as_str(), r.kind)).collect::<Vec<_>>(),
        [("main", RefKind::Local), ("x/y", RefKind::Local), ("origin/main", RefKind::Remote), ("v1", RefKind::Tag)]
    );
    assert!(refs.iter().all(|r| r.target == one));
    let c = r.reader().commit(one).unwrap();
    assert_eq!(
        (c.author.as_str(), c.email.as_str(), c.authored, c.committer.as_str()),
        ("Ann Author", "ann@example.com", 1_700_000_000, "Cal Committer")
    );
    assert_eq!((c.subject.as_str(), c.body.as_str()), ("Subject line that wraps", "Body é\n\n  indented"));
    assert_eq!(r.reader().head(), Head { branch: Some("main".into()), commit: Some(one) });
    assert_eq!(r.default_branch().as_deref(), Some("main"));
    let blob = r.reader().file_at(one, "a").unwrap().unwrap();
    assert_eq!(r.reader().blob(blob).unwrap(), b"1");
}

#[test]
fn an_empty_repository_is_fine() {
    let d = folder();
    let r = trusted(&d);
    assert_eq!(r.reader().head(), Head { branch: Some("main".into()), commit: None });
    assert_eq!(load(&r).len(), 0);
    write(&d, "a b", "1");
    r.stage(&d.0, &["a b".into()]).unwrap();
    assert!(r.status(&d.0).unwrap()[0].staged);
    r.unstage(&d.0, &["a b".into()]).unwrap();
    assert_eq!(r.status(&d.0).unwrap()[0].kind, Kind::New);
    r.stage(&d.0, &["a b".into()]).unwrap();
    r.commit(&d.0, "First", false).unwrap();
    assert_eq!(r.commit_files(r.reader().head().commit.unwrap(), None).unwrap()[0].path, "a b");
}

#[test]
fn status_understands_every_kind_of_change_and_odd_names() {
    let d = folder();
    for f in ["changed", "both", "gone", "old name", "same"] {
        write(&d, f, &format!("{f}\n1\n2\n3\n4\n5\n"));
    }
    let base = save(&d, "one");
    write(&d, "changed", "x\n");
    write(&d, "both", "staged\n");
    git(&d.0, &["add", "both"], "");
    write(&d, "both", "more\n");
    std::fs::remove_file(d.0.join("gone")).unwrap();
    git(&d.0, &["mv", "old name", QUOTED], "");
    write(&d, BROKEN, "new\n");
    let r = Repo::open(&d.0).unwrap();
    let s = r.status(&d.0).unwrap();
    let got: Vec<_> = s.iter().map(|s| (s.path.as_str(), s.kind, s.staged, s.unstaged)).collect();
    assert_eq!(
        got,
        [
            ("both", Kind::Changed, true, true),
            ("changed", Kind::Changed, false, true),
            (BROKEN, Kind::New, false, true),
            ("gone", Kind::Deleted, false, true),
            (QUOTED, Kind::Renamed, true, false)
        ]
    );
    assert_eq!(s[4].was.as_deref(), Some("old name"));
    let all = r.changed_since(&d.0, base).unwrap();
    assert_eq!(
        all.iter().map(|f| (f.path.as_str(), f.kind)).collect::<Vec<_>>(),
        [("both", Kind::Changed), ("changed", Kind::Changed), (BROKEN, Kind::New), ("gone", Kind::Deleted), (QUOTED, Kind::Renamed)]
    );
}

/// A project someone else prepared, set up to run programs at every chance.
#[test]
fn opening_a_hostile_project_runs_nothing() {
    let d = folder();
    write(&d, "a", "1\n");
    write(&d, ".gitattributes", "* filter=evil diff=evil\n");
    let one = save(&d, "one");
    let trap = d.0.join("SPRUNG");
    let run = format!("touch '{}'; cat", trap.display());
    write(&d, ".git/hooks/pre-commit", &format!("#!/bin/sh\n{run} </dev/null\n"));
    for (k, v) in [
        ("filter.evil.clean", &run),
        ("filter.evil.smudge", &run),
        ("filter.evil.process", &run),
        ("filter.evil.required", &"true".to_string()),
        ("core.fsmonitor", &run),
        ("diff.evil.command", &run),
        ("diff.evil.textconv", &run),
        ("diff.external", &run),
        ("core.pager", &run),
    ] {
        git(&d.0, &["config", k, v], "");
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(&d, "a", "2\n");
    let r = Repo::open(&d.0).unwrap();
    assert_eq!(r.status(&d.0).unwrap().len(), 1);
    r.changed_since(&d.0, one).unwrap();
    r.commit_files(one, None).unwrap();
    r.search_history(&Filter { text: "one".into(), ..Filter::default() }).unwrap();
    r.search_history(&Filter { branch: "--output=SPRUNG".into(), ..Filter::default() }).unwrap_err();
    r.ignored();
    r.worktrees().unwrap();
    r.tracking().unwrap();
    load(&r);
    for refused in [r.stage(&d.0, &["a".into()]), r.commit(&d.0, "x", false).map(drop), r.switch("main"), r.fetch().map(drop)] {
        assert!(refused.unwrap_err().0.contains("Trust this project"));
    }
    assert!(!trap.exists(), "the project managed to run something");
    let _ = Command::new("git").arg("-C").arg(&d.0).args(["-c", "core.fsmonitor=false", "status"]).output();
    assert!(trap.exists(), "the trap itself must work, or this test proves nothing");
}

#[test]
fn staging_and_committing_use_the_users_own_git() {
    let d = folder();
    write(&d, "a", "1\n2\n3\n");
    write(&d, PATTERN, "1\n");
    write(&d, "bb", "1\n");
    save(&d, "one");
    let r = trusted(&d);
    write(&d, "a", "one\n2\nthree\n");
    r.stage_text(&d.0, "a", 0o100755, "one\n2\n3\n").unwrap();
    assert_eq!(git(&d.0, &["diff", "--cached", "--numstat"], "").trim(), "1\t1\ta");
    assert_eq!(std::fs::read_to_string(d.0.join("a")).unwrap(), "one\n2\nthree\n");
    write(&d, PATTERN, "2\n");
    write(&d, "bb", "2\n");
    r.stage(&d.0, &[PATTERN.into()]).unwrap();
    assert!(!r.status(&d.0).unwrap().iter().find(|s| s.path == "bb").unwrap().staged, "names are never patterns");
    write(&d, ".git/hooks/commit-msg", "#!/bin/sh\ngrep -q ok \"$1\" || { echo 'Say ok first' >&2; exit 1; }\n");
    #[cfg(unix)]
    std::fs::set_permissions(d.0.join(".git/hooks/commit-msg"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(r.commit(&d.0, "nope", false).unwrap_err().0, "Say ok first");
    r.commit(&d.0, "ok then\n\n# kept", false).unwrap();
    r.commit(&d.0, "ok again", true).unwrap();
    assert_eq!(git(&d.0, &["log", "--format=%s"], ""), "ok again\none\n");
    r.restore(&d.0, &["a".into(), "bb".into()]).unwrap();
    assert!(r.status(&d.0).unwrap().is_empty());
}

#[test]
fn merging_checks_first_and_never_leaves_a_mess() {
    let d = folder();
    write(&d, "a", "1\n");
    write(&d, "b", "1\n");
    save(&d, "one");
    let r = trusted(&d);
    for (branch, file, text) in [("clean", "b", "2\n"), ("clash", "a", "theirs\n")] {
        r.new_branch(branch, r.reader().file_at_head()).unwrap();
        write(&d, file, text);
        save(&d, branch);
        r.switch("main").unwrap();
    }
    write(&d, "a", "ours\n");
    let ours = save(&d, "ours");
    let at = |b: &str| r.reader().refs().unwrap().into_iter().find(|r| r.name == b).unwrap().target;
    assert_eq!(r.conflicts(ours, at("clean")).unwrap(), Vec::<String>::new());
    assert_eq!(r.conflicts(ours, at("clash")).unwrap(), ["a"]);
    assert!(r.merge(&d.0, "clash", false).is_err());
    assert_eq!((r.reader().head().commit, r.status(&d.0).unwrap().len()), (Some(ours), 0));
    let _ = Command::new("git").arg("-C").arg(&d.0).args(["merge", "-q", "clash"]).output();
    assert!(r.merge(&d.0, "clean", true).unwrap_err().0.contains("already in progress"));
    assert!(d.0.join(".git/MERGE_HEAD").exists(), "a merge the user started is left alone");
    git(&d.0, &["merge", "--abort"], "");
    assert_eq!(r.distance(at("clean"), ours), 1);
    assert!(r.merge(&d.0, "clean", true).unwrap());
    assert_eq!(git(&d.0, &["log", "-1", "--format=%P"], "").split_whitespace().count(), 2);
    for bad in ["-f", "--orphan", "a b", "a..b", ""] {
        assert!(r.new_branch(bad, ours).is_err(), "{bad:?}");
    }
    assert!(r.switch("--detach").is_err());
}

/// Every kind of conflict, each ended in its own way, and Git has to agree that nothing is left.
#[test]
fn a_merge_can_stop_at_conflicts_and_be_finished_or_cancelled() {
    let d = folder();
    for f in ["both", "gone here", "gone there", "same"] {
        write(&d, f, "1\n2\n3\n");
    }
    save(&d, "one");
    let r = trusted(&d);
    r.new_branch("agent/x", r.reader().file_at_head()).unwrap();
    write(&d, "both", "1\ntheirs\n3\n");
    write(&d, "gone here", "1\n2\n3\n4\n");
    write(&d, "added", "theirs\n");
    write(&d, "clean", "new\n");
    std::fs::remove_file(d.0.join("gone there")).unwrap();
    save(&d, "theirs");
    r.switch("main").unwrap();
    write(&d, "both", "1\nours\n3\n");
    write(&d, "gone there", "0\n1\n2\n3\n");
    write(&d, "added", "ours\n");
    std::fs::remove_file(d.0.join("gone here")).unwrap();
    let before = save(&d, "ours");
    write(&d, "same", "loose work\n");
    assert_eq!(r.unfinished(), None);

    let paths = |r: &Repo| {
        let s = r.status(&d.0).unwrap();
        s.into_iter().filter(|s| s.kind == Kind::Conflict).map(|s| (s.path, s.stages.unwrap())).collect::<Vec<_>>()
    };
    for round in 0..2 {
        assert!(!r.merge(&d.0, "agent/x", true).unwrap());
        assert_eq!(r.unfinished(), Some(Unfinished { what: What::Merge, theirs: "agent/x".into() }));
        let c = paths(&r);
        assert_eq!(c.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["added", "both", "gone here", "gone there"]);
        let there = |s: &Stages| (s.base.is_some(), s.ours.is_some(), s.theirs.is_some());
        assert_eq!(
            c.iter().map(|c| there(&c.1)).collect::<Vec<_>>(),
            [(false, true, true), (true, true, true), (true, false, true), (true, true, false)]
        );
        let read = |s: Stage| String::from_utf8(r.reader().blob(s.unwrap().1).unwrap()).unwrap();
        assert_eq!((read(c[1].1.ours), read(c[1].1.theirs)), ("1\nours\n3\n".into(), "1\ntheirs\n3\n".into()));
        assert!(r.finish_merge(&d.0).is_err(), "Git refuses while something is open");
        if round == 0 {
            r.cancel_merge(&d.0).unwrap();
            assert_eq!((r.reader().head().commit, r.unfinished(), paths(&r).len()), (Some(before), None, 0));
            assert_eq!(std::fs::read_to_string(d.0.join("same")).unwrap(), "loose work\n", "other work stays as it was");
            continue;
        }
        r.take(&d.0, "added", c[0].1.theirs).unwrap();
        r.resolve(&d.0, "both", 0o100644, "1\nours and theirs\n3\n").unwrap();
        r.take(&d.0, "gone here", c[2].1.ours).unwrap();
        r.take(&d.0, "gone there", c[3].1.ours).unwrap();
        assert_eq!(paths(&r), []);
        r.finish_merge(&d.0).unwrap();
    }
    assert_eq!(r.unfinished(), None);
    let show = |f: &str| git(&d.0, &["show", &format!("HEAD:{f}")], "");
    assert_eq!((show("added"), show("both")), ("theirs\n".into(), "1\nours and theirs\n3\n".into()));
    assert_eq!((show("gone there"), show("clean")), ("0\n1\n2\n3\n".into(), "new\n".into()));
    assert!(!d.0.join("gone here").exists());
    assert_eq!(std::fs::read_to_string(d.0.join("both")).unwrap(), "1\nours and theirs\n3\n");
    assert_eq!(git(&d.0, &["log", "-1", "--format=%B"], "").trim(), "Merge branch 'agent/x'", "no list of conflicts in the message");
    assert_eq!(git(&d.0, &["log", "-1", "--format=%P"], "").split_whitespace().count(), 2);
    assert_eq!(git(&d.0, &["status", "--porcelain"], ""), " M same\n", "only the loose work is left");
}

/// Files that Git keeps differently in the folder must come out of a conflict the same way.
#[test]
fn a_resolved_file_keeps_its_mode_and_line_endings() {
    let d = folder();
    write(&d, ".gitattributes", "*.bat text eol=crlf\n");
    write(&d, "go.bat", "one\r\n");
    save(&d, "one");
    #[cfg(unix)]
    git(&d.0, &["update-index", "--chmod=+x", "go.bat"], "");
    let r = trusted(&d);
    let mode = if cfg!(unix) { 0o100755 } else { 0o100644 };
    r.resolve(&d.0, "go.bat", mode, "one\ntwo\n").unwrap();
    assert_eq!(std::fs::read_to_string(d.0.join("go.bat")).unwrap(), "one\r\ntwo\r\n");
    assert_eq!(git(&d.0, &["show", ":go.bat"], ""), "one\ntwo\n");
    assert_eq!(git(&d.0, &["diff", "--name-only"], ""), "", "Git sees no difference between the file and what it stored");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(std::fs::metadata(d.0.join("go.bat")).unwrap().permissions().mode() & 0o100, 0);
    }
}

#[test]
fn worktrees_and_remotes() {
    let (d, far) = (folder(), folder());
    git(&far.0, &["config", "core.bare", "true"], "");
    write(&d, "a", "1\n");
    let one = save(&d, "one");
    git(&d.0, &["remote", "add", "origin", &far.0.join(".git").display().to_string()], "");
    let r = trusted(&d);
    r.push(&d.0, "main").unwrap();
    write(&d, "a", "2\n");
    save(&d, "two");
    assert_eq!(r.tracking().unwrap(), [Track { branch: "main".into(), upstream: "origin/main".into(), ahead: 1, behind: 0 }]);
    r.push(&d.0, "main").unwrap();
    assert_eq!(r.tracking().unwrap()[0].ahead, 0);
    git(&d.0, &["reset", "-q", "--hard", "HEAD~1"], "");
    r.fetch().unwrap();
    r.update(&d.0).unwrap();
    assert_eq!(std::fs::read_to_string(d.0.join("a")).unwrap(), "2\n");
    let side = d.0.with_extension("side");
    git(&d.0, &["worktree", "add", "-q", "-b", "agent/x", side.to_str().unwrap(), &one.to_string()], "");
    let side = Temp(crate::real(&side).unwrap());
    let w = r.worktrees().unwrap();
    assert_eq!(
        w.iter().map(|w| (w.path.clone(), w.head.branch.as_deref(), w.main)).collect::<Vec<_>>(),
        [(d.0.clone(), Some("main"), true), (side.0.clone(), Some("agent/x"), false)]
    );
    assert_eq!(Repo::open(&side.0).unwrap().common(), r.common());
    assert_eq!(r.common_ancestor(w[0].head.commit.unwrap(), &[one]), Some(one));
}

impl Reader {
    fn file_at_head(&self) -> Id {
        self.head().commit.unwrap()
    }
}

#[test]
fn windows_paths_are_given_in_their_ordinary_form() {
    let to = |p: &str| crate::ordinary(p);
    assert_eq!(to(r"\\?\C:\work\trees").as_deref(), Some(r"C:\work\trees"));
    assert_eq!(to(r"\\?\UNC\server\share\trees").as_deref(), Some(r"\\server\share\trees"));
    assert_eq!(to(r"C:\work"), None, "nothing to do");
    assert_eq!(to(&format!(r"\\?\C:\{}", "x".repeat(300))), None, "long paths need the special form");
    assert_eq!(to(r"\\?\Volume{b75e2c83}\x"), None);
}
