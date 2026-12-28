//! Remembers what has been reviewed, and the comments made along the way.
//!
//! A mark belongs to the content of a change, not to its line number. If an agent edits something that was
//! already reviewed, the mark no longer fits and that change comes back. Nothing is ever stored inside the project.
use hexcomb_diff::Change;
use hexcomb_text::Text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub mod agents;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::Write as _,
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// The fingerprint of one change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Print([u8; 16]);

impl Print {
    /// The fingerprint of something that has no lines to compare, such as an image or a rename.
    pub fn of(path: &str, what: &[&[u8]]) -> Self {
        let mut h = Sha256::new();
        for part in [path.as_bytes()].iter().chain(what) {
            h.update((part.len() as u64).to_le_bytes());
            h.update(part);
        }
        Print(h.finalize()[..16].try_into().unwrap())
    }

    /// A shorter form, for telling whether anything changed.
    pub fn short(&self) -> u64 {
        u64::from_le_bytes(self.0[..8].try_into().unwrap())
    }

    fn hex(&self) -> String {
        self.0.iter().fold(String::with_capacity(32), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
    }
}

/// Fingerprints every change in a file. Two identical changes in one file still get different ones.
pub fn prints(path: &str, old: &Text, new: &Text, changes: &[Change]) -> Vec<Print> {
    let mut seen: HashMap<(&str, &str), u32> = HashMap::new();
    changes
        .iter()
        .map(|c| {
            let (a, b) = (old.slice(c.old.clone()), new.slice(c.new.clone()));
            let n = seen.entry((a, b)).or_default();
            *n += 1;
            Print::of(path, &[a.as_bytes(), b.as_bytes(), &n.to_le_bytes()])
        })
        .collect()
}

/// A note on one line of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub branch: String,
    pub path: String,
    /// True if it is about a line that was removed.
    #[serde(default)]
    pub old: bool,
    /// Counted from 1, when the comment was written.
    pub line: u32,
    /// The line itself, to find it again after the file changes.
    pub code: String,
    /// The row and its table, if the line shows one from a database or a spreadsheet. The line's own number means nothing then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub row: String,
    pub text: String,
    pub time: i64,
    /// An agent has it already, so it isn't offered again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
}

impl Comment {
    /// Where in the file it belongs, in words.
    pub fn at(&self) -> String {
        if self.row.is_empty() { format!("line {}", self.line) } else { self.row.clone() }
    }
    /// Where the commented line is now, counted from 0. `None` if it no longer exists.
    pub fn place(&self, now: &Text) -> Option<usize> {
        let at = self.line as usize - 1;
        // The columns of a table become wider or narrower with what is in them.
        let tidy = |t: &str| t.split_whitespace().map(String::from).collect::<Vec<_>>();
        let code = (!self.row.is_empty()).then(|| tidy(&self.code));
        let same = |l: &str| l == self.code || code.as_ref().is_some_and(|c| *c == tidy(l));
        let near = |same: &dyn Fn(&str) -> bool| (0..now.lines()).filter(|i| same(now.line(*i))).min_by_key(|i| i.abs_diff(at));
        // The line may only be indented in another way now.
        let plain = self.code.trim();
        near(&same).or_else(|| near(&|l| !plain.is_empty() && l.trim() == plain))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// Which project this is, so a person can recognise the file.
    #[serde(default)]
    project: String,
    #[serde(default)]
    trusted: bool,
    /// Folders that use this repository without belonging to it, and that the user trusts all the same.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    folders: BTreeSet<String>,
    /// Fingerprints and the day each was marked, counted from 1970.
    #[serde(default)]
    reviewed: BTreeMap<String, u32>,
    #[serde(default)]
    comments: Vec<Comment>,
    /// A commit message that was started but not used yet.
    #[serde(default)]
    draft: String,
    /// Which languages' tools the user wants here, or doesn't. Those that were never asked about are missing.
    #[serde(default)]
    tools: BTreeMap<String, bool>,
}

/// Marks and comments for one project, shared by all its worktrees.
#[derive(Debug, Default)]
pub struct Notes {
    file: PathBuf,
    saved: Saved,
    /// When the file was last written, as far as this window knows.
    seen: Option<SystemTime>,
    damaged: bool,
    /// The last change is known only here, because it couldn't be saved.
    behind: bool,
}

/// Marks this old are dropped, so the file can't grow for ever.
const KEEP_DAYS: u32 = 400;

/// Where Hexcomb keeps its own files, outside every project.
pub fn state_folder() -> Option<PathBuf> {
    let set = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = set("HEXCOMB_STATE_DIR") {
        return Some(d);
    }
    if cfg!(target_os = "macos") {
        return Some(set("HOME")?.join("Library/Application Support/Hexcomb"));
    }
    if cfg!(windows) {
        return Some(set("LOCALAPPDATA")?.join("Hexcomb"));
    }
    Some(set("XDG_STATE_HOME").or_else(|| Some(set("HOME")?.join(".local/state")))?.join("hexcomb"))
}

impl Notes {
    /// Opens the notes for a project. This only reads.
    pub fn open(folder: &Path, project: &Path) -> Self {
        let name = project.to_string_lossy();
        let file = folder.join(format!("{}.json", Print::of(&name, &[]).hex()));
        let (saved, damaged) = match read(&file) {
            Ok(s) => (s.unwrap_or_default(), false),
            Err(e) => (Saved::default(), e.kind() == io::ErrorKind::InvalidData),
        };
        Notes { seen: written(&file), saved: Saved { project: name.into_owned(), ..saved }, file, damaged, behind: false }
    }
    /// The file made no sense, so marks and comments are missing. It is kept beside the new one, which comes with the next change.
    pub fn damaged(&self) -> bool {
        self.damaged
    }

    /// Makes a change and saves it. If that isn't possible, it counts until Hexcomb ends.
    fn update(&mut self, change: impl FnOnce(&mut Saved)) -> io::Result<()> {
        let turn = self.catch_up();
        self.behind = true;
        change(&mut self.saved);
        let _turn = turn?;
        save(&self.file, serde_json::to_string_pretty(&self.saved)?.as_bytes())?;
        (self.seen, self.damaged, self.behind) = (written(&self.file), false, false);
        Ok(())
    }
    /// Reads the file again before a change, so two open windows don't undo each other's work. Nobody else can write while the answer
    /// lives.
    fn catch_up(&mut self) -> io::Result<Option<File>> {
        let folder = self.file.parent().ok_or(io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(folder)?;
        let turn = turn(folder, Duration::from_secs(2));
        match read(&self.file) {
            Ok(Some(s)) => self.saved = Saved { project: std::mem::take(&mut self.saved.project), ..s },
            Ok(None) => {}
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let name = |n: usize| self.file.with_extension(if n == 1 { "damaged.json".into() } else { format!("damaged-{n}.json") });
                std::fs::rename(&self.file, (1..).map(name).find(|f| !f.exists()).unwrap())?
            }
            // Without knowing what is in there, writing could throw something away.
            Err(e) => return Err(e),
        }
        Ok(turn)
    }
    /// Reads the notes again if another window or program has written them. Says whether anything is different now.
    pub fn look_again(&mut self) -> bool {
        let now = written(&self.file);
        if now.is_none() || now == self.seen {
            return false;
        }
        self.seen = now;
        let Ok(Some(s)) = read(&self.file) else { return false };
        let s = Saved { project: std::mem::take(&mut self.saved.project), ..s };
        let other = s != self.saved;
        self.saved = s;
        other
    }

    /// Where all of this is kept, if there is a place for it.
    pub fn file(&self) -> Option<&Path> {
        (!self.file.as_os_str().is_empty()).then_some(self.file.as_path())
    }
    pub fn trusted(&self) -> bool {
        self.saved.trusted
    }
    /// Whether the user trusts this very folder, which doesn't belong to the repository that it uses.
    pub fn trusts_folder(&self, folder: &Path) -> bool {
        folder.to_str().is_some_and(|f| self.saved.folders.contains(f))
    }
    /// Whether the user wants a language's tool in this project. `None` if nobody asked yet.
    pub fn tool(&self, id: &str) -> Option<bool> {
        self.saved.tools.get(id).copied()
    }
    pub fn set_tool(&mut self, id: &str, on: bool) -> io::Result<()> {
        self.update(|s| {
            s.tools.insert(id.into(), on);
        })
    }

    pub fn trust(&mut self, yes: bool) -> io::Result<()> {
        self.update(|s| s.trusted = yes)
    }
    pub fn trust_folder(&mut self, folder: &Path) -> io::Result<()> {
        let name = folder.to_str().ok_or_else(|| io::Error::other("its name has characters that can't be saved"))?.to_string();
        self.update(|s| {
            s.folders.insert(name);
        })
    }

    pub fn reviewed(&self, p: &Print) -> bool {
        self.saved.reviewed.contains_key(&p.hex())
    }

    pub fn mark(&mut self, prints: &[Print], yes: bool, now: i64) -> io::Result<()> {
        let day = (now / 86_400).max(0) as u32;
        self.update(|s| {
            for p in prints {
                if yes {
                    s.reviewed.insert(p.hex(), day)
                } else {
                    s.reviewed.remove(&p.hex())
                };
            }
            s.reviewed.retain(|_, d| *d + KEEP_DAYS >= day);
        })
    }

    pub fn comments(&self) -> &[Comment] {
        &self.saved.comments
    }

    /// Adds a comment, or replaces the text of an existing one. Empty text removes it.
    pub fn comment(&mut self, mut c: Comment) -> io::Result<()> {
        self.update(|s| {
            let at = s.comments.iter().position(|x| x.id == c.id);
            match (at, c.text.trim().is_empty()) {
                (Some(i), true) => drop(s.comments.remove(i)),
                (Some(i), false) => s.comments[i] = c,
                (None, true) => {}
                (None, false) => {
                    c.id = s.comments.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                    s.comments.push(c);
                }
            }
        })
    }

    pub fn clear_comments(&mut self, branch: &str) -> io::Result<()> {
        self.update(|s| s.comments.retain(|c| c.branch != branch))
    }

    pub fn draft(&self) -> &str {
        &self.saved.draft
    }

    pub fn set_draft(&mut self, text: &str) -> io::Result<()> {
        if self.saved.draft == text && !self.behind { Ok(()) } else { self.update(|s| s.draft = text.into()) }
    }

    /// Remembers that an agent has some comments now.
    pub fn sent(&mut self, ids: &[u64]) -> io::Result<()> {
        self.update(|s| s.comments.iter_mut().filter(|c| ids.contains(&c.id)).for_each(|c| c.sent = true))
    }

    /// The comments on a branch, written so that a coding agent can act on them, and which ones they are. `new` leaves out those that
    /// an agent has already.
    pub fn for_agent(&self, branch: &str, new: bool) -> Option<(Vec<u64>, String)> {
        let mut all: Vec<&Comment> = self.saved.comments.iter().filter(|c| c.branch == branch && !(new && c.sent)).collect();
        all.sort_by_key(|c| (&c.path, c.line));
        if all.is_empty() {
            return None;
        }
        let mut out = format!("Please address these review comments on the branch `{branch}`.\n");
        for (i, c) in all.iter().enumerate() {
            let gone = if c.old { " (a line that was removed)" } else { "" };
            // The fence is always longer than any run of backticks in the code, so the code can't close it.
            let longest = c.code.split(|x| x != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(3.max(longest + 1));
            let (at, code) = (c.at(), if c.row.is_empty() { &c.code } else { c.code.trim() });
            let gone = if c.row.is_empty() { gone } else { &gone.replace("line", "row") };
            let _ = write!(out, "\n{}. {}, {at}{gone}\n\n{fence}\n{code}\n{fence}\n\n{}\n", i + 1, c.path, c.text.trim());
        }
        Some((all.iter().map(|c| c.id).collect(), out))
    }
}

fn written(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

/// What a file says. `None` if there is none yet, and the error `InvalidData` if it is damaged.
fn read(file: &Path) -> io::Result<Option<Saved>> {
    match std::fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        r => serde_json::from_slice(&r?).map(Some).map_err(|_| io::ErrorKind::InvalidData.into()),
    }
}

/// Waits until nobody else is between reading and writing notes, or one of two changes would be lost. Everybody else has to wait for
/// as long as the answer lives. Some file systems know no such thing, and another program could hang, so if nobody gets on for as long
/// as `patience`, it goes on without.
fn turn(folder: &Path, patience: Duration) -> Option<File> {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let file = folder.join("notes.lock");
    let f = o.open(&file).ok()?;
    let (mut since, mut last) = (Instant::now(), written(&file));
    loop {
        match f.try_lock() {
            Ok(()) => {
                gets_on(&f);
                return Some(f);
            }
            Err(TryLockError::WouldBlock) => {
                // On a slow disk, the turns of many others take a while. None of them hangs.
                let now = written(&file);
                if now != last {
                    (since, last) = (Instant::now(), now)
                }
                if since.elapsed() > patience {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(2))
            }
            Err(_) => return None,
        }
    }
}
/// Shows those who wait that somebody new has the turn.
fn gets_on(turn: &File) {
    let _ = turn.set_modified(SystemTime::now());
}

/// Writes a file completely or not at all, readable only by its owner.
fn save(file: &Path, text: &[u8]) -> io::Result<()> {
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&temp)?;
    io::Write::write_all(&mut f, text)?;
    f.sync_all()?;
    std::fs::rename(&temp, file).inspect_err(|_| drop(std::fs::remove_file(&temp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexcomb_diff::changes;

    fn marks(old: &str, new: &str) -> Vec<Print> {
        let (a, b) = (Text::new(old), Text::new(new));
        prints("a.rs", &a, &b, &changes(&a, &b))
    }

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Temp {
        Temp(std::env::temp_dir().join(format!("hexcomb-review-{name}-{}", std::process::id())))
    }

    #[test]
    fn a_mark_survives_moving_but_not_editing() {
        let old = "a\nb\nc\nd\ne\nf\n";
        let one = marks(old, "a\nB\nc\nd\nE\nf\n");
        assert_eq!(one.len(), 2);
        let moved = marks(&format!("x\ny\n{old}"), "x\ny\na\nB\nc\nd\nE\nf\n");
        assert_eq!(one, moved);
        let edited = marks(old, "a\nB!\nc\nd\nE\nf\n");
        assert_ne!(one[0], edited[0]);
        assert_eq!(one[1], edited[1], "the change next to it is untouched");
        let twice = marks("a\nx\nb\nx\nc\n", "a\ny\nb\ny\nc\n");
        assert_ne!(twice[0], twice[1]);
        assert_ne!(Print::of("ab", &[b"c"]), Print::of("a", &[b"bc"]));
    }

    #[test]
    fn notes_are_saved_and_two_windows_share_them() {
        let d = temp("share");
        let p = Path::new("/some/project");
        let (mut a, mut b) = (Notes::open(&d.0, p), Notes::open(&d.0, p));
        let m = marks("a\nb\nc\n", "A\nb\nC\n");
        a.mark(&m[..1], true, 1_800_000_000).unwrap();
        b.mark(&m[1..], true, 1_800_000_000).unwrap();
        b.trust(true).unwrap();
        let mut c = Notes::open(&d.0, p);
        assert!(c.reviewed(&m[0]) && c.reviewed(&m[1]) && c.trusted());
        c.mark(&m[..1], false, 1_800_000_000).unwrap();
        assert!(!Notes::open(&d.0, p).reviewed(&m[0]));
        c.mark(&[], true, 1_800_000_000 + 86_400 * 500).unwrap();
        assert!(!c.reviewed(&m[1]), "very old marks are dropped");
        assert!(!Notes::open(&d.0, Path::new("/other")).trusted());
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&c.file).unwrap().permissions()) & 0o777, 0o600);
    }

    /// Two agents' hooks and a window can all write in the same moment.
    #[test]
    fn nothing_is_lost_when_many_write_at_once() {
        let d = temp("many");
        let print = |who: u8, n: u8| Print::of("a", &[&[who, n]]);
        std::thread::scope(|s| {
            for who in 0..4 {
                let folder = &d.0;
                s.spawn(move || {
                    let mut n = Notes::open(folder, Path::new("/p"));
                    (0..25).for_each(|i| n.mark(&[print(who, i)], true, 1_800_000_000).unwrap())
                });
            }
        });
        let n = Notes::open(&d.0, Path::new("/p"));
        let lost = (0..4).flat_map(|w| (0..25).map(move |i| (w, i))).filter(|(w, i)| !n.reviewed(&print(*w, *i))).count();
        assert_eq!(lost, 0);
    }

    /// Many turns on a slow disk can take longer than anybody should wait for one that hangs.
    #[test]
    fn only_one_that_hangs_is_not_waited_for() {
        let d = temp("turns");
        std::fs::create_dir_all(&d.0).unwrap();
        let first = turn(&d.0, Duration::ZERO).unwrap();
        assert!(turn(&d.0, Duration::from_millis(100)).is_none());
        std::thread::scope(|s| {
            s.spawn(move || {
                for _ in 0..15 {
                    std::thread::sleep(Duration::from_millis(100));
                    gets_on(&first)
                }
            });
            assert!(turn(&d.0, Duration::from_secs(1)).is_some());
        });
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let d = temp("damaged");
        let mut n = Notes::open(&d.0, Path::new("/p"));
        n.trust(true).unwrap();
        for (text, aside) in [("{ not json", "damaged.json"), ("[1", "damaged-2.json"), ("", "damaged-3.json")] {
            std::fs::write(&n.file, text).unwrap();
            // Whoever only asks, as the plugins do, leaves it for the window that can say so.
            for _ in 0..2 {
                n = Notes::open(&d.0, Path::new("/p"));
                assert!(n.damaged() && !n.trusted());
            }
            n.trust(true).unwrap();
            assert!(!n.damaged() && !Notes::open(&d.0, Path::new("/p")).damaged());
            assert_eq!(std::fs::read_to_string(n.file.with_extension(aside)).unwrap(), text, "and none of them replaces another");
        }
    }

    /// Something else may hold the file for a moment. What can't be read must not be replaced by what little is known.
    #[test]
    #[cfg(unix)]
    fn a_file_that_cannot_be_read_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("unread");
        let m = marks("a\nb\n", "A\nb\n");
        Notes::open(&d.0, Path::new("/p")).mark(&m, true, 1_800_000_000).unwrap();
        let file = Notes::open(&d.0, Path::new("/p")).file;
        let allow = |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        // The administrator can read everything.
        if std::fs::read(&file).is_err() {
            assert!(Notes::open(&d.0, Path::new("/p")).trust(true).is_err());
        }
        allow(0o600);
        assert!(Notes::open(&d.0, Path::new("/p")).reviewed(&m[0]));
    }

    #[test]
    fn comments_follow_their_line_and_read_well_to_an_agent() {
        let d = temp("comments");
        let mut n = Notes::open(&d.0, Path::new("/p"));
        let c = |line, code: &str, text: &str| Comment {
            id: 0,
            branch: "x".into(),
            path: "a.rs".into(),
            old: false,
            line,
            code: code.into(),
            row: String::new(),
            text: text.into(),
            time: 0,
            sent: false,
        };
        n.comment(c(9, "let b = 2;", "Why two?")).unwrap();
        n.comment(c(2, "let ``` = 1;", "Rename this")).unwrap();
        assert_eq!(n.comments().iter().map(|c| c.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(n.comments()[0].place(&Text::new("let b = 2;\n\n\nlet b = 2;\n")), Some(3), "the nearest of two");
        assert_eq!(n.comments()[1].place(&Text::new("gone\n")), None);
        let (ids, t) = n.for_agent("x", false).unwrap();
        assert_eq!(ids, [2, 1], "in the order of the file");
        n.sent(&[1]).unwrap();
        let (ids, new) = n.for_agent("x", true).unwrap();
        assert!(ids == [2] && new.contains("Rename this") && !new.contains("Why two?"));
        assert_eq!(n.for_agent("x", false).unwrap().1, t);
        assert!(t.find("Rename this").unwrap() < t.find("Why two?").unwrap());
        assert!(t.contains("1. a.rs, line 2\n\n````\nlet ``` = 1;\n````"));
        n.comment(Comment { text: " ".into(), ..n.comments()[0].clone() }).unwrap();
        assert_eq!(n.comments().len(), 1);
        let row = Comment { path: "a.db".into(), row: "trees, row 7".into(), ..c(9, "  7 │ plum │ 5", "Too tall") };
        assert_eq!(row.place(&Text::new("  7 │ plum     │ 6\n  7 │ plum     │ 5\n")), Some(1), "however wide the columns are");
        n.comment(row).unwrap();
        assert!(n.for_agent("x", false).unwrap().1.contains("a.db, trees, row 7\n\n```\n7 │ plum │ 5\n```\n\nToo tall"));
        n.clear_comments("x").unwrap();
        assert_eq!(n.for_agent("x", false), None);
    }
}
