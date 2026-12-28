//! Creating, renaming, moving and deleting files and folders, and changes to many files at once.
//!
//! Nothing that was there is ever simply gone. What is deleted moves to a safe place, and what is replaced is copied there first, so
//! the last steps can be taken back from the Project window.
use crate::{
    App, Body, Dialog, Doing, Field, Pane, Tab, Then, atomic, count,
    disk::{self, Stamp, Unsaved},
    jobs::Job,
    leads::Step,
    moving,
};
use hexcomb_git::real;
use hexcomb_search::{Query, Swap, fingerprint};
use hexcomb_text::{Colours, Language, Move, Pos, clean};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// How many files of a folder are counted before asking. Nobody needs to know it more exactly.
const MOST_COUNTED: usize = 10_000;

/// Something that was done to files, and can be taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileStep {
    /// `folders` are those that were made on the way.
    Made {
        path: String,
        folders: Vec<String>,
    },
    Moved {
        from: String,
        to: String,
        folders: Vec<String>,
    },
    Deleted {
        path: String,
        keep: PathBuf,
    },
    Replaced {
        files: Vec<Swapped>,
        keep: PathBuf,
    },
}
/// A file in which something was replaced: its state before, and the one that the replacement left it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swapped {
    pub path: String,
    pub before: Option<Stamp>,
    pub after: Option<Stamp>,
}

/// A change to files that can take a moment, always started by the user.
#[derive(Clone, Debug)]
pub enum FileAct {
    Delete {
        path: String,
        keep: PathBuf,
        /// Tabs with unsaved text that the user was asked about, and the version of that text.
        asked: Vec<(u64, u64)>,
    },
    Replace {
        query: Query,
        with: String,
        /// For each file the lines, counted from 1, and the fingerprint of what was in them when the user saw them.
        files: Vec<(String, Vec<(u32, u64)>)>,
        keep: PathBuf,
    },
    /// Takes a step back. What was deleted can come back in another place.
    Back { step: FileStep, to: Option<String> },
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub files: Vec<Swapped>,
    pub places: usize,
    /// Files that were left as they are, and why.
    pub left: Vec<(String, String)>,
    /// There is something in the place where this belongs.
    pub taken: bool,
}

impl FileAct {
    pub fn doing(&self) -> String {
        match self {
            FileAct::Delete { path, .. } => format!("Deleting {}…", name(path)),
            FileAct::Replace { files, .. } => format!("Replacing in {}…", count(files.len(), "file")),
            FileAct::Back { .. } => "Putting things back…".into(),
        }
    }
    pub(crate) fn run(&self, root: &Path) -> Result<Outcome, String> {
        let _busy = moving::busy();
        let mut out = Outcome::default();
        let rest = |r: moving::Rest| r.map(|(p, e)| (p.to_string_lossy().into_owned(), e.to_string()));
        match self {
            FileAct::Delete { path, keep, .. } => {
                let r = moving::put_away(&root.join(path), keep, path).map_err(|e| e.to_string())?;
                out.left.extend(rest(r))
            }
            FileAct::Back { step: FileStep::Deleted { path, keep }, to } => {
                match moving::bring_back(keep, path, &root.join(to.as_ref().unwrap_or(path))) {
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => out.taken = true,
                    Err(e) => return Err(format!("{e}. The copy is in {}", keep.display())),
                }
            }
            FileAct::Back { step: FileStep::Replaced { files, keep }, .. } => {
                for f in files {
                    let full = root.join(&f.path);
                    let r = fs::read(keep.join(&f.path)).map_err(|e| e.to_string());
                    match r.and_then(|b| disk::write_over(&full, &b, f.after, None).map_err(|e| said(e, "it changed again since then"))) {
                        Ok(after) => out.files.push(Swapped { after, ..f.clone() }),
                        Err(why) => out.left.push((f.path.clone(), why)),
                    }
                }
            }
            FileAct::Back { .. } => {}
            FileAct::Replace { query, with, files, keep } => {
                let swap = Swap::new(query, with)?;
                for (path, lines) in files.iter().take_while(|_| !moving::ending()) {
                    let full = root.join(path);
                    let before = disk::stamp(&full);
                    let r = replaced(&full, lines, &swap).and_then(|(new, n)| {
                        let copied = disk::keep_copies(root, keep, std::slice::from_ref(path), false);
                        copied.map_err(|e| format!("no copy of it could be made: {e}"))?;
                        // An agent may work on the same file right now.
                        disk::write_over(&full, &new, before, Some(&keep.join(path)))
                            .map_err(|e| said(e, "it changed at this moment"))
                            .map(|after| (n, after))
                    });
                    match r {
                        Ok((n, after)) => {
                            out.places += n;
                            out.files.push(Swapped { path: path.clone(), before, after })
                        }
                        Err(why) => out.left.push((path.clone(), why)),
                    }
                }
            }
        }
        Ok(out)
    }
}
fn said(e: Unsaved, changed: &str) -> String {
    match e {
        Unsaved::ChangedOnDisk => changed.into(),
        Unsaved::InUse => "another program is writing into it".into(),
        Unsaved::Failed(e) => e.to_string(),
    }
}

/// The new content of a file, if its lines are still what the user saw. Everything else in it stays as it is, byte for byte.
fn replaced(full: &Path, lines: &[(u32, u64)], swap: &Swap) -> Result<(Vec<u8>, usize), String> {
    if fs::metadata(full).is_ok_and(|m| m.permissions().readonly()) {
        return Err("it is only for reading".into());
    }
    let old = fs::read(full).map_err(|e| e.to_string())?;
    // In other encodings, a part of one sign can look like another sign.
    if std::str::from_utf8(&old).is_err() {
        return Err("it isn't UTF-8 text".into());
    }
    // The mark that some programs put in front of a text isn't part of its first line.
    let mark = if old.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
    let (mut new, mut places, mut wanted) = (old[..mark].to_vec(), 0, lines.iter().peekable());
    for (i, line) in old[mark..].split_inclusive(|b| *b == b'\n').enumerate() {
        let Some((_, was)) = wanted.next_if(|w| w.0 as usize == i + 1) else {
            new.extend(line);
            continue;
        };
        let end = line.iter().rev().take_while(|b| matches!(b, b'\n' | b'\r')).count();
        let (text, end) = line.split_at(line.len() - end);
        let (now, n) = swap.line(text).filter(|_| fingerprint(text) == *was).ok_or("it is different from what was found")?;
        new.extend(now);
        new.extend(end);
        places += n
    }
    if wanted.next().is_some() { Err("it is different from what was found".into()) } else { Ok((new, places)) }
}

pub(crate) fn name(path: &str) -> String {
    clean(path.rsplit('/').next().unwrap_or(path))
}
fn folder_of(path: &str) -> String {
    path.rsplit_once('/').map_or(String::new(), |p| p.0.into())
}
/// Whether a path is this one, or inside it.
fn under(p: &str, top: &str) -> bool {
    p.strip_prefix(top).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// Reads what someone typed as a place in the project, starting from a folder. A place outside, or a name that makes trouble on this
/// system, is refused with a reason.
fn place_in(root: &Path, folder: &str, typed: &str) -> Result<String, String> {
    let typed = if cfg!(windows) { typed.replace('\\', "/") } else { typed.to_string() };
    if typed.trim_start().starts_with('/') || Path::new(typed.trim()).is_absolute() {
        return Err("Type a place inside the project".into());
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for p in typed.split('/') {
        match p {
            _ if p.trim().is_empty() || p.trim() == "." => {}
            _ if p.trim() == ".." => drop(parts.pop().ok_or("That place is outside the project")?),
            p if p.trim().eq_ignore_ascii_case(".git") => return Err("Hexcomb leaves Git's own folder alone".into()),
            p if p.chars().any(char::is_control) => return Err("A name can't have such characters".into()),
            p if cfg!(windows) && !fine_on_windows(p) => return Err(format!("Windows doesn't allow the name “{p}”")),
            p => parts.push(p),
        }
    }
    if typed.split('/').all(|p| matches!(p.trim(), "" | ".")) || parts.is_empty() {
        return Err("It needs a name".into());
    }
    let path = as_on_disk(root, &parts);
    // A link on the way could lead out of the project.
    let there = root.join(&path);
    let near = there.ancestors().skip(1).find(|d| d.exists()).unwrap_or(root);
    match (real(near), real(root)) {
        // It can have other names too, such as `git~1` on Windows, or a link. Projects inside the project have one of their own.
        (Ok(a), Ok(b)) if a.strip_prefix(&b).is_ok_and(|p| p.iter().any(|x| x.eq_ignore_ascii_case(".git"))) => {
            Err("Hexcomb leaves Git's own folder alone".into())
        }
        (Ok(a), Ok(b)) if a.starts_with(&b) => Ok(path),
        _ => Err("That place is outside the project".into()),
    }
}
/// The path with its folders called as they really are. Where capital letters make no difference, `SRC` can lead to `src`.
fn as_on_disk(root: &Path, parts: &[&str]) -> String {
    let (mut at, mut out) = (root.to_path_buf(), vec![]);
    for (i, p) in parts.iter().enumerate() {
        let there = at.join(p);
        let mut name = p.to_string();
        if i + 1 < parts.len() && there.exists() && !has_entry(&at, p) {
            let all = fs::read_dir(&at).into_iter().flatten().flatten();
            let same = all.map(|f| f.file_name()).find(|n| same_thing(&at.join(n), &there));
            name = same.map_or(name, |n| n.to_string_lossy().into_owned())
        }
        at.push(&name);
        out.push(name)
    }
    out.join("/")
}
/// Whether a folder has something with exactly this name.
fn has_entry(folder: &Path, name: &str) -> bool {
    fs::read_dir(folder).into_iter().flatten().flatten().any(|f| f.file_name() == name)
}
/// Whether two names lead to the same file or folder. Links count as what they are, and not as what they lead to.
#[cfg(unix)]
fn same_thing(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let of = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    of(a).is_some() && of(a) == of(b)
}
#[cfg(not(unix))]
fn same_thing(a: &Path, b: &Path) -> bool {
    let of = |p: &Path| Some((real(p.parent()?).ok()?, p.file_name()?.to_string_lossy().to_lowercase()));
    of(a).is_some() && of(a) == of(b)
}
/// Makes the folders that a path needs, and says which ones weren't there.
fn make_folders(root: &Path, path: &str) -> io::Result<Vec<String>> {
    let mut made = vec![];
    for (end, _) in path.match_indices('/') {
        match fs::create_dir(root.join(&path[..end])) {
            Ok(()) => made.push(path[..end].to_string()),
            Err(_) if root.join(&path[..end]).is_dir() => {}
            Err(e) => {
                remove_folders(root, &made);
                return Err(e);
            }
        }
    }
    Ok(made)
}
/// Removes them again, but only as far as they are empty.
fn remove_folders(root: &Path, made: &[String]) {
    made.iter().rev().for_each(|d| drop(fs::remove_dir(root.join(d))))
}
/// A name beside something that is there already, as in `plan (2).rs`.
fn beside(root: &Path, path: &str) -> String {
    let from = path.len() - path.rsplit('/').next().unwrap_or("").len();
    let end = path[from..].rfind('.').filter(|i| *i > 0).map_or(path.len(), |i| from + i);
    let name = |n: usize| format!("{} ({n}){}", &path[..end], &path[end..]);
    (2..).map(name).find(|p| fs::symlink_metadata(root.join(p)).is_err()).unwrap_or_default()
}
fn fine_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    !device && !name.ends_with(['.', ' ']) && !name.contains(['<', '>', ':', '"', '|', '?', '*'])
}

impl App {
    /// What the actions for files are about: what is selected in the Project window, or the open file. Files of other folders, such
    /// as an agent's, don't belong to this project.
    pub(crate) fn file_here(&self) -> Option<(String, bool)> {
        match self.focus {
            Pane::Project => self.project.selected().map(|n| (n.path.clone(), n.dir)),
            Pane::Editor => {
                let t = self.tab().filter(|t| t.file().is_some() && !Path::new(&t.path).is_absolute())?;
                Some((t.path.clone(), false))
            }
            _ => None,
        }
    }

    // ---- Asking -------------------------------------------------------------------------------------------------
    pub(crate) fn ask_new(&mut self) {
        let folder = self.file_here().map_or(String::new(), |(p, dir)| if dir { p } else { folder_of(&p) });
        self.ask_new_in(folder, "", None)
    }
    fn ask_new_in(&mut self, folder: String, typed: &str, why: Option<String>) {
        let place = if folder.is_empty() { "the project's top folder".into() } else { folder.clone() };
        let body = format!("{}In {place}. The name can have new folders in it, as in water/plan.rs.", reason(why));
        let then = |dir| Then::Make { folder: folder.clone(), dir };
        let buttons = vec![("Create File", then(false)), ("Create Folder", then(true)), ("Cancel", Then::Close)];
        self.dialog = Some(Dialog::new("New file or folder", body, buttons).field(typed_again(typed)))
    }
    pub(crate) fn ask_rename(&mut self) {
        let Some((path, dir)) = self.file_here() else { return };
        if let Some(why) = self.in_the_way(&path) {
            return self.say(why);
        }
        let mut f = Field::new(&path);
        // The name is most likely what changes, and its ending is most likely not.
        let from = path.len() - path.rsplit('/').next().unwrap_or("").len();
        let to = path[from..].rfind('.').filter(|i| *i > 0 && !dir).map_or(path.len(), |i| from + i);
        f.text.select(Pos { line: 0, at: from }, Pos { line: 0, at: to });
        self.ask_rename_as(path, f, None)
    }
    fn ask_rename_as(&mut self, path: String, f: Field, why: Option<String>) {
        let body = format!("{}Another folder in front of the name moves it there.", reason(why));
        let title = format!("Rename or move {}", name(&path));
        self.dialog = Some(Dialog::new(title, body, vec![("Rename", Then::Rename(path)), ("Cancel", Then::Close)]).field(f))
    }
    pub(crate) fn ask_delete(&mut self) {
        let Some((path, dir)) = self.file_here() else { return };
        if let Some(why) = self.in_the_way(&path) {
            return self.say(why);
        }
        let Some(keep) = self.safe_place("deleted") else {
            return self.say("There is no place to keep a copy, so nothing can be deleted here");
        };
        let mut body = path.clone();
        if dir {
            let n = disk::files_in(&self.root.join(&path), MOST_COUNTED);
            body += &match n {
                0 => ", an empty folder".into(),
                MOST_COUNTED.. => format!(", with more than {MOST_COUNTED} files"),
                n => format!(", with {}", count(n, "file")),
            };
        }
        let unsaved: Vec<&Tab> = self.tabs.iter().filter(|t| t.dirty() && under(&t.path, &path)).collect();
        if !unsaved.is_empty() {
            let names: Vec<String> = unsaved.iter().map(|t| name(&t.path)).collect();
            body += &format!("\n\nWhat you haven't saved in {} would be lost.", names.join(", "))
        }
        let asked = unsaved.iter().map(|t| (t.id, version(t))).collect();
        let k = self.key_for(crate::keys::Cmd::Undo);
        body += &format!("\n\nHexcomb keeps it for 30 days. To bring it back, press {k} in the Project window.");
        let buttons = vec![("Delete", Then::Files(FileAct::Delete { path: path.clone(), keep, asked })), ("Cancel", Then::Close)];
        self.dialog = Some(Dialog::new(format!("Delete {}?", name(&path)), body, buttons).careful())
    }
    /// Why a file or folder has to stay where it is for now.
    fn in_the_way(&self, path: &str) -> Option<String> {
        if self.conflicts().any(|s| under(&s.path, path)) {
            return Some("Resolve its conflicts first, or cancel the merge".into());
        }
        // An agent's file with the same path is another one, and stands here under its full path.
        let t = self.tabs.iter().find(|t| t.file().is_none() && t.dirty() && under(&self.path_of(t), path))?;
        Some(format!("Save or close the comparison of {} first", name(&t.path)))
    }

    // ---- Doing --------------------------------------------------------------------------------------------------
    pub(crate) fn make(&mut self, folder: String, typed: &str, dir: bool) {
        // Whoever types a folder means a folder.
        let dir = dir || typed.trim_end().ends_with('/');
        // A blank at the end is most likely a slip.
        let typed_name = typed.trim();
        let made = place_in(&self.root, &folder, typed_name).and_then(|path| {
            let full = self.root.join(&path);
            if fs::symlink_metadata(&full).is_ok() {
                return Err(format!("{path} is there already"));
            }
            let folders = make_folders(&self.root, &path).map_err(|e| e.to_string())?;
            let r = if dir { fs::create_dir(&full) } else { fs::OpenOptions::new().write(true).create_new(true).open(&full).map(drop) };
            match r {
                Ok(()) => Ok((path, folders)),
                Err(e) => {
                    remove_folders(&self.root, &folders);
                    Err(e.to_string())
                }
            }
        });
        let (path, folders) = match made {
            Ok(p) => p,
            Err(why) => return self.ask_new_in(folder, typed, Some(why)),
        };
        self.steps.push(FileStep::Made { path: path.clone(), folders });
        self.files_changed();
        self.project.reveal(&path);
        if !dir {
            self.open_file(&path, None)
        }
        self.say(format!("Created {path}"))
    }

    pub(crate) fn rename(&mut self, from: String, typed: &str) {
        let again = |a: &mut App, why: String| a.ask_rename_as(from.clone(), typed_again(typed), Some(why));
        if typed == from {
            return;
        }
        // A blank at the end is most likely a slip, unless there was one before.
        let typed_name = if from.ends_with(' ') { typed } else { typed.trim_end() };
        let to = match place_in(&self.root, "", typed_name) {
            Ok(to) if to == from => return,
            Ok(to) => to,
            Err(why) => return again(self, why),
        };
        let folders = match self.relocate(&from, &to) {
            Ok(f) => f,
            Err(why) => return again(self, why),
        };
        self.say(if folder_of(&from) == folder_of(&to) { format!("Renamed to {}", name(&to)) } else { format!("Moved to {to}") });
        self.steps.push(FileStep::Moved { from, to, folders })
    }
    /// Gives a file or folder another place, and lets everything that is open go on there. Returns the folders that were made for it.
    fn relocate(&mut self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let (a, b) = (self.root.join(from), self.root.join(to));
        if under(to, from) {
            return Err("A folder can't move into itself".into());
        }
        let folders = make_folders(&self.root, to).map_err(|e| e.to_string())?;
        // Where capital letters make no difference, a file is in its own way. A link that leads to it is not the file itself.
        let itself = same_thing(&a, &b) && b.parent().is_some_and(|d| !has_entry(d, to.rsplit('/').next().unwrap_or("")));
        if let Err(e) = if itself { fs::rename(&a, &b) } else { atomic::rename_new(&a, &b) } {
            remove_folders(&self.root, &folders);
            return Err(if e.kind() == io::ErrorKind::AlreadyExists { format!("{to} is there already") } else { e.to_string() });
        }
        let new = |p: &str| under(p, from).then(|| format!("{to}{}", &p[from.len()..]));
        // A comparison with the last commit is about a file that isn't there any more.
        while let Some(i) = self.tabs.iter().position(|t| t.file().is_none() && gone_with_its_file(t) && under(&t.path, from)) {
            self.drop_tab(i)
        }
        for i in 0..self.tabs.len() {
            let t = &mut self.tabs[i];
            let (Some(p), Body::File(f)) = (new(&t.path), &mut t.body) else { continue };
            (t.title, t.path, f.problems) = (name(&p), p, None);
            let language = Language::of(&t.path);
            if language != f.language {
                (f.language, f.colours, f.items, f.mistakes) = (language, Colours::default(), vec![], vec![]);
                f.forget_colours()
            }
            self.paint(i)
        }
        for p in &mut self.recent {
            if let Some(n) = new(p) {
                *p = n
            }
        }
        for s in self.trail.iter_mut().chain(&mut self.ahead) {
            if let Step::File { path, .. } = s
                && let Some(n) = new(path)
            {
                *path = n
            }
        }
        self.project.follow(from, to);
        self.files_changed();
        self.project.reveal(to);
        Ok(folders)
    }

    /// Starts a change that can take a moment. Only one of them runs at a time, and none beside Git.
    pub(crate) fn change_files(&mut self, c: FileAct) {
        if let Some(t) = self.doing(Doing::Act) {
            let t = format!("Please wait. {}", t.name);
            return self.say(t);
        }
        self.begin(Doing::Act, c.doing(), None);
        self.jobs.push(Job::Change(Box::new(c)))
    }
    pub(crate) fn changed_files(&mut self, c: FileAct, r: Result<Outcome, String>) {
        self.end(Doing::Act);
        let undo = self.key_for(crate::keys::Cmd::Undo);
        let out = match r {
            Ok(o) => o,
            Err(e) => {
                let what = match &c {
                    FileAct::Delete { path, .. } => format!("{} was not deleted", name(path)),
                    FileAct::Replace { .. } => "Nothing was replaced".into(),
                    FileAct::Back { .. } => "This could not be put back".into(),
                };
                self.files_changed();
                self.dialog = Some(match c {
                    FileAct::Back { step, .. } => cannot_go_back(what, e, step, &undo),
                    _ => Dialog::new(what, e, vec![("OK", Then::Close)]),
                });
                return;
            }
        };
        let left = |keep: &Path| {
            let all: Vec<String> = out.left.iter().take(12).map(|(p, why)| format!("  {p}: {why}")).collect();
            let more = if out.left.len() > 12 { format!("\n  and {} more", out.left.len() - 12) } else { String::new() };
            let body = format!("{}{more}\n\nCopies from before are in {}", all.join("\n"), keep.display());
            (!out.left.is_empty())
                .then(|| Dialog::new(format!("{} left alone", count(out.left.len(), "file")), body, vec![("OK", Then::Close)]))
        };
        match c {
            FileAct::Delete { path, keep, asked } => {
                // What was typed since the question is still unsaved, and nobody has agreed to lose it.
                let goes = |t: &Tab| under(&t.path, &path) && gone_with_its_file(t) && (!t.dirty() || asked.contains(&(t.id, version(t))));
                while let Some(i) = self.tabs.iter().position(goes) {
                    self.drop_tab(i)
                }
                self.recent.retain(|p| !under(p, &path));
                if let Some((rest, why)) = out.left.first() {
                    let body =
                        format!("What was in it is kept, and it isn't in its place any more. But something is still in {rest}: {why}");
                    self.dialog =
                        Some(Dialog::new(format!("{} is deleted, but not completely", name(&path)), body, vec![("OK", Then::Close)]))
                }
                self.say(format!("Deleted {}. {undo} in the Project window brings it back", name(&path)));
                self.steps.push(FileStep::Deleted { path, keep })
            }
            FileAct::Replace { keep, .. } => {
                self.dialog = left(&keep);
                if !out.files.is_empty() {
                    let done = format!("Replaced {} in {}", count(out.places, "place"), count(out.files.len(), "file"));
                    self.say(format!("{done}. {undo} in the Project window takes it back"));
                    self.steps.push(FileStep::Replaced { files: out.files, keep })
                }
            }
            FileAct::Back { step: FileStep::Deleted { path, keep }, to: _ } if out.taken => {
                let to = beside(&self.root, &path);
                let body = format!("What you deleted can go beside it, as {}. It also stays in {} for 30 days.", name(&to), keep.display());
                let step = FileStep::Deleted { path: path.clone(), keep };
                let buttons = vec![
                    ("Put It Beside", Then::Files(FileAct::Back { step: step.clone(), to: Some(to) })),
                    ("Skip This Step", Then::Forget(step)),
                    ("Cancel", Then::Close),
                ];
                self.dialog = Some(Dialog::new(format!("There is something else at {path} now"), body, buttons))
            }
            FileAct::Back { step, to } => {
                self.forget_step(&step);
                match step {
                    FileStep::Deleted { path, .. } => {
                        self.files_changed();
                        let at = to.as_ref().unwrap_or(&path);
                        self.project.reveal(at);
                        return self.say(match &to {
                            Some(to) => format!("{} is back as {}", name(&path), name(to)),
                            None => format!("{} is back", name(&path)),
                        });
                    }
                    FileStep::Replaced { keep, .. } => {
                        // Steps before this one remember the same files, in the state that they have again now.
                        let mut now = out.files.clone();
                        for s in self.steps.iter_mut().rev() {
                            match s {
                                // Before this step, they had other names.
                                FileStep::Moved { from, to, .. } => {
                                    for n in now.iter_mut().filter(|n| under(&n.path, to)) {
                                        n.path = format!("{from}{}", &n.path[to.len()..])
                                    }
                                }
                                FileStep::Replaced { files, .. } => {
                                    for f in files {
                                        if let Some(n) = now.iter().find(|n| n.path == f.path && n.before == f.after) {
                                            f.after = n.after
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        self.dialog = left(&keep);
                        self.say(format!("{} as before", count(out.files.len(), "file")))
                    }
                    _ => {}
                }
            }
        }
        self.files_changed()
    }
    /// Something was still on its way when Hexcomb ended the last time.
    pub(crate) fn recovered(&mut self, all: Vec<String>) {
        if all.is_empty() {
            return;
        }
        self.files_changed();
        if self.dialog.is_none() {
            self.dialog = Some(Dialog::new("Something was not finished", all.join("\n\n"), vec![("OK", Then::Close)]))
        } else {
            self.say(all.join(". "))
        }
    }
    /// A step that is done with, one way or the other, so that the ones before it can be reached.
    pub(crate) fn forget_step(&mut self, s: &FileStep) {
        if self.steps.last() == Some(s) {
            self.steps.pop();
        }
    }
    /// Takes the last step back that the user made with files.
    pub(crate) fn step_back(&mut self) {
        let Some(s) = self.steps.last().cloned() else { return };
        // If it isn't there any more, this step can't be taken back, and must not stand in the way of the ones before it.
        let gone = match &s {
            FileStep::Moved { to, .. } => fs::symlink_metadata(self.root.join(to)).is_err(),
            FileStep::Deleted { path, keep } => fs::symlink_metadata(keep.join(path)).is_err(),
            FileStep::Replaced { keep, .. } => !keep.exists(),
            FileStep::Made { .. } => false,
        };
        if gone {
            self.steps.pop();
            return self.say(match s {
                FileStep::Moved { to, .. } => format!("{to} isn't there any more, so it can't go back"),
                _ => "The copy isn't there any more, so this can't be taken back".into(),
            });
        }
        match &s {
            FileStep::Deleted { .. } | FileStep::Replaced { .. } => return self.change_files(FileAct::Back { step: s, to: None }),
            FileStep::Moved { from, to, folders } => match self.in_the_way(to).map_or(Ok(()), Err).and_then(|()| self.relocate(to, from)) {
                Ok(_) => {
                    remove_folders(&self.root, folders);
                    self.files_changed();
                    self.say(format!("{} is where it was", name(from)))
                }
                // Whatever is in the way now can be dealt with, and then this works. Until then, the steps before it can be reached.
                Err(e) => {
                    let what = format!("{} could not go back to {from}", name(to));
                    return self.dialog = Some(cannot_go_back(what, e, s, &self.key_for(crate::keys::Cmd::Undo)));
                }
            },
            FileStep::Made { path: p, folders } => {
                let full = self.root.join(p);
                let written = self.tabs.iter().any(|t| t.path == *p && t.dirty());
                let gone = match fs::symlink_metadata(&full) {
                    // This removes only an empty folder.
                    Ok(m) if m.is_dir() => fs::remove_dir(&full).is_ok(),
                    Ok(m) if m.is_file() && m.len() == 0 && !written => fs::remove_file(&full).is_ok(),
                    Ok(_) => false,
                    Err(_) => true,
                };
                if gone {
                    while let Some(i) = self.tabs.iter().position(|t| under(&t.path, p) && gone_with_its_file(t)) {
                        self.drop_tab(i)
                    }
                    self.recent.retain(|r| r != p);
                    remove_folders(&self.root, folders);
                    self.say(format!("Removed {} again", name(p)))
                } else {
                    self.say(format!("There is something in {} by now. Delete it if you don't need it", name(p)))
                }
                self.files_changed()
            }
        }
        self.steps.pop();
    }
    /// Reads everything again that depends on which files there are.
    fn files_changed(&mut self) {
        self.finder.old = true;
        self.check_files();
        self.project.reload();
        self.read_names();
        if self.repo.is_some() {
            self.jobs.push(Job::Ignored);
            self.look_soon()
        }
    }
}

/// History and an agent's work don't depend on a file in the folder.
fn gone_with_its_file(t: &Tab) -> bool {
    t.diff().is_none_or(|d| d.source == crate::jobs::Source::Work)
}
fn cannot_go_back(what: String, why: String, step: FileStep, undo: &str) -> Dialog {
    let body = format!("{why}.\n\nIf you skip this step, everything stays as it is, and {undo} goes on with the one before.");
    Dialog::new(what, body, vec![("OK", Then::Close), ("Skip This Step", Then::Forget(step))])
}
/// Another one for every state of what is written in a tab.
fn version(t: &Tab) -> u64 {
    t.writing_view().map_or(0, |f| f.buffer.version)
}
fn reason(why: Option<String>) -> String {
    why.map_or(String::new(), |w| format!("{w}.\n\n"))
}
fn typed_again(typed: &str) -> Field {
    let mut f = Field::new(typed);
    f.text.go(Move::Bottom, false);
    f
}
