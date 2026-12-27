//! Creating, renaming, moving and deleting files and folders, and changes to many files at once.
//!
//! Nothing that was there is ever simply gone. What is deleted moves to a safe place, and what is replaced is copied there first, so
//! the last steps can be taken back from the Project window.
use crate::{
    App, Body, Dialog, Doing, Field, Pane, Tab, Then, count,
    disk::{self, Stamp},
    jobs::Job,
    leads::Step,
};
use hexcomb_git::real;
use hexcomb_search::{Query, Swap};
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
    Made(String),
    Moved {
        from: String,
        to: String,
    },
    Deleted {
        path: String,
        keep: PathBuf,
    },
    /// The files with the state that the replacement left them in.
    Replaced {
        files: Vec<(String, Option<Stamp>)>,
        keep: PathBuf,
    },
}

/// A change to files that can take a moment, always started by the user.
#[derive(Clone, Debug)]
pub enum FileAct {
    Delete {
        path: String,
        keep: PathBuf,
    },
    Replace {
        query: Query,
        with: String,
        /// For each file the lines, counted from 1, and what was in them when the user saw them.
        files: Vec<(String, Vec<(u32, String)>)>,
        keep: PathBuf,
    },
    Back(FileStep),
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub files: Vec<(String, Option<Stamp>)>,
    pub places: usize,
    /// Files that were left as they are, and why.
    pub left: Vec<(String, String)>,
}

impl FileAct {
    pub fn doing(&self) -> String {
        match self {
            FileAct::Delete { path, .. } => format!("Deleting {}…", name(path)),
            FileAct::Replace { files, .. } => format!("Replacing in {}…", count(files.len(), "file")),
            FileAct::Back(_) => "Putting things back…".into(),
        }
    }
    pub(crate) fn run(&self, root: &Path) -> Result<Outcome, String> {
        let mut out = Outcome::default();
        match self {
            FileAct::Delete { path, keep } => {
                disk::move_to(&root.join(path), &keep.join(path)).map_err(|e| e.to_string())?;
            }
            FileAct::Back(FileStep::Deleted { path, keep }) => {
                disk::move_to(&keep.join(path), &root.join(path)).map_err(|e| match e.kind() {
                    io::ErrorKind::AlreadyExists => format!("There is something else at {path} now. The copy is in {}", keep.display()),
                    _ => format!("{e}. The copy is in {}", keep.display()),
                })?;
            }
            FileAct::Back(FileStep::Replaced { files, keep }) => {
                for (path, was) in files {
                    let full = root.join(path);
                    let r = if disk::stamp(&full) != *was {
                        Err("it changed again since then".into())
                    } else {
                        fs::read(keep.join(path)).and_then(|b| disk::write(&full, &b)).map_err(|e| e.to_string())
                    };
                    match r {
                        Ok(()) => out.files.push((path.clone(), disk::stamp(&full))),
                        Err(why) => out.left.push((path.clone(), why)),
                    }
                }
            }
            FileAct::Back(_) => {}
            FileAct::Replace { query, with, files, keep } => {
                let swap = Swap::new(query, with)?;
                for (path, lines) in files {
                    let full = root.join(path);
                    let before = disk::stamp(&full);
                    let r = replaced(&full, lines, &swap).and_then(|(new, n)| {
                        let copied = disk::keep_copies(root, keep, std::slice::from_ref(path), false);
                        copied.map_err(|e| format!("no copy of it could be made: {e}"))?;
                        // An agent may work on the same file right now.
                        if disk::stamp(&full) != before {
                            return Err("it changed at this moment".into());
                        }
                        disk::write(&full, &new).map_err(|e| e.to_string()).map(|()| n)
                    });
                    match r {
                        Ok(n) => {
                            out.places += n;
                            out.files.push((path.clone(), disk::stamp(&full)))
                        }
                        Err(why) => out.left.push((path.clone(), why)),
                    }
                }
            }
        }
        Ok(out)
    }
}

/// The new content of a file, if its lines are still what the user saw. Everything else in it stays as it is, byte for byte.
fn replaced(full: &Path, lines: &[(u32, String)], swap: &Swap) -> Result<(Vec<u8>, usize), String> {
    let old = fs::read(full).map_err(|e| e.to_string())?;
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
        let (now, n) = swap.line(text).filter(|_| String::from_utf8_lossy(text) == *was).ok_or("it is different from what was found")?;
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
    let typed = typed.trim();
    if typed.starts_with('/') || Path::new(typed).is_absolute() {
        return Err("Type a place inside the project".into());
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for p in typed.split('/') {
        match p.trim() {
            "" | "." => {}
            ".." => drop(parts.pop().ok_or("That place is outside the project")?),
            p if p.eq_ignore_ascii_case(".git") => return Err("Hexcomb leaves Git's own folder alone".into()),
            p if p.chars().any(char::is_control) => return Err("A name can't have such characters".into()),
            p if cfg!(windows) && !fine_on_windows(p) => return Err(format!("Windows doesn't allow the name “{p}”")),
            p => parts.push(p),
        }
    }
    if typed.split('/').all(|p| matches!(p.trim(), "" | ".")) || parts.is_empty() {
        return Err("It needs a name".into());
    }
    let path = parts.join("/");
    // A link on the way could lead out of the project.
    let there = root.join(&path);
    let near = there.ancestors().skip(1).find(|d| d.exists()).unwrap_or(root);
    match (real(near), real(root)) {
        (Ok(a), Ok(b)) if a.starts_with(&b) => Ok(path),
        _ => Err("That place is outside the project".into()),
    }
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
        let unsaved: Vec<String> = self.tabs.iter().filter(|t| t.dirty() && under(&t.path, &path)).map(|t| name(&t.path)).collect();
        if !unsaved.is_empty() {
            body += &format!("\n\nWhat you haven't saved in {} would be lost.", unsaved.join(", "))
        }
        let k = self.key_for(crate::keys::Cmd::Undo);
        body += &format!("\n\nHexcomb keeps it for 30 days. To bring it back, press {k} in the Project window.");
        let buttons = vec![("Delete", Then::Files(FileAct::Delete { path: path.clone(), keep })), ("Cancel", Then::Close)];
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
        let made = place_in(&self.root, &folder, typed).and_then(|path| {
            let full = self.root.join(&path);
            if fs::symlink_metadata(&full).is_ok() {
                return Err(format!("{path} is there already"));
            }
            let parent = full.parent().map_or(Ok(()), fs::create_dir_all);
            let r = parent.and_then(|()| {
                if dir { fs::create_dir(&full) } else { fs::OpenOptions::new().write(true).create_new(true).open(&full).map(drop) }
            });
            r.map(|()| path).map_err(|e| e.to_string())
        });
        let path = match made {
            Ok(p) => p,
            Err(why) => return self.ask_new_in(folder, typed, Some(why)),
        };
        self.steps.push(FileStep::Made(path.clone()));
        self.files_changed();
        self.project.reveal(&path);
        if !dir {
            self.open_file(&path, None)
        }
        self.say(format!("Created {path}"))
    }

    pub(crate) fn rename(&mut self, from: String, typed: &str) {
        let again = |a: &mut App, why: String| a.ask_rename_as(from.clone(), typed_again(typed), Some(why));
        let to = match place_in(&self.root, "", typed) {
            Ok(to) if to == from => return,
            Ok(to) => to,
            Err(why) => return again(self, why),
        };
        if let Err(why) = self.relocate(&from, &to) {
            return again(self, why);
        }
        self.say(if folder_of(&from) == folder_of(&to) { format!("Renamed to {}", name(&to)) } else { format!("Moved to {to}") });
        self.steps.push(FileStep::Moved { from, to })
    }
    /// Gives a file or folder another place, and lets everything that is open go on there.
    fn relocate(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (a, b) = (self.root.join(from), self.root.join(to));
        if under(to, from) {
            return Err("A folder can't move into itself".into());
        }
        // Where capital letters make no difference, a file is in its own way.
        let itself = || from.to_lowercase() == to.to_lowercase() && real(&a).is_ok_and(|a| real(&b).is_ok_and(|b| a == b));
        if fs::symlink_metadata(&b).is_ok() && !itself() {
            return Err(format!("{to} is there already"));
        }
        b.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::rename(&a, &b)).map_err(|e| e.to_string())?;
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
        Ok(())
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
                    FileAct::Back(_) => "This could not be put back".into(),
                };
                self.files_changed();
                self.dialog = Some(Dialog::new(what, e, vec![("OK", Then::Close)]));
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
            FileAct::Delete { path, keep } => {
                while let Some(i) = self.tabs.iter().position(|t| under(&t.path, &path) && gone_with_its_file(t)) {
                    self.drop_tab(i)
                }
                self.recent.retain(|p| !under(p, &path));
                self.say(format!("Deleted {}. {undo} in the Project window brings it back", name(&path)));
                self.steps.push(FileStep::Deleted { path, keep })
            }
            FileAct::Replace { keep, .. } => {
                let done = format!("Replaced {} in {}", count(out.places, "place"), count(out.files.len(), "file"));
                self.dialog = left(&keep);
                self.say(format!("{done}. {undo} in the Project window takes it back"));
                if !out.files.is_empty() {
                    self.steps.push(FileStep::Replaced { files: out.files, keep })
                }
            }
            FileAct::Back(s) => {
                if self.steps.last() == Some(&s) {
                    self.steps.pop();
                }
                match s {
                    FileStep::Deleted { path, .. } => {
                        self.files_changed();
                        self.project.reveal(&path);
                        return self.say(format!("{} is back", name(&path)));
                    }
                    FileStep::Replaced { keep, .. } => {
                        self.dialog = left(&keep);
                        self.say(format!("{} as before", count(out.files.len(), "file")))
                    }
                    _ => {}
                }
            }
        }
        self.files_changed()
    }
    /// Takes the last step back that the user made with files.
    pub(crate) fn step_back(&mut self) {
        let Some(s) = self.steps.last().cloned() else { return };
        // If it isn't there any more, this step can't be taken back, and must not stand in the way of the ones before it.
        let gone = match &s {
            FileStep::Moved { to, .. } => fs::symlink_metadata(self.root.join(to)).is_err(),
            FileStep::Deleted { path, keep } => fs::symlink_metadata(keep.join(path)).is_err(),
            FileStep::Replaced { keep, .. } => !keep.exists(),
            FileStep::Made(_) => false,
        };
        if gone {
            self.steps.pop();
            return self.say(match s {
                FileStep::Moved { to, .. } => format!("{to} isn't there any more, so it can't go back"),
                _ => "The copy isn't there any more, so this can't be taken back".into(),
            });
        }
        match &s {
            FileStep::Deleted { .. } | FileStep::Replaced { .. } => return self.change_files(FileAct::Back(s)),
            FileStep::Moved { from, to } => match self.in_the_way(to).map_or(Ok(()), Err).and_then(|()| self.relocate(to, from)) {
                Ok(()) => self.say(format!("{} is where it was", name(from))),
                // Whatever is in the way now can be dealt with, and then this works.
                Err(e) => return self.say(e),
            },
            FileStep::Made(p) => {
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
fn reason(why: Option<String>) -> String {
    why.map_or(String::new(), |w| format!("{w}.\n\n"))
}
fn typed_again(typed: &str) -> Field {
    let mut f = Field::new(typed);
    f.text.go(Move::Bottom, false);
    f
}
