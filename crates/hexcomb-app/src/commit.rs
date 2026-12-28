//! The Commit window: which changes go into the next commit, and its message.
use crate::{
    App, Dialog, List, Then, count,
    jobs::{Act, Source},
    tree,
};
use hexcomb_diff::apply;
use hexcomb_git::{FileChange, Kind, Status};
use hexcomb_text::Buffer;

pub struct CommitWindow {
    pub status: Vec<Status>,
    pub rows: Vec<TreeRow>,
    pub list: List,
    pub message: Buffer,
    pub amend: bool,
    pub loaded: bool,
    /// Where the cursor is in the message window: the text, or one of the controls below it.
    pub spot: Spot,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Text,
    Amend,
    Commit,
    Push,
}
impl Spot {
    pub const ALL: [Spot; 4] = [Spot::Text, Spot::Amend, Spot::Commit, Spot::Push];
}

/// A row in a tree of changed files. Folders have no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub label: String,
    pub depth: usize,
    pub files: Vec<usize>,
    pub leaf: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Off,
    Part,
    On,
}

impl App {
    pub(crate) fn status(&mut self, r: Result<Vec<Status>, String>) {
        let s = match r {
            Ok(s) => s,
            Err(e) => return self.say(e),
        };
        self.commit.loaded = true;
        if s == self.commit.status {
            return self.own_work_changed();
        }
        // Files that came or went belong into the lists of all files, or out of them.
        let some = |all: &[Status]| -> Vec<(String, Kind)> {
            all.iter().filter(|s| s.kind != Kind::Changed).map(|s| (s.path.clone(), s.kind)).collect()
        };
        self.names_old |= some(&s) != some(&self.commit.status);
        let was = self.commit.rows.get(self.commit.list.sel).filter(|r| r.leaf).map(|r| self.commit.status[r.files[0]].path.clone());
        self.commit.rows = tree(s.iter().map(|s| s.path.as_str()));
        self.commit.status = s;
        let at = was.and_then(|w| self.commit.rows.iter().position(|r| r.leaf && self.commit.status[r.files[0]].path == w));
        self.commit.list.sel = at.unwrap_or(self.commit.list.sel).min(self.commit.rows.len().saturating_sub(1));
        self.project.colours = self.commit.status.iter().map(|s| (s.path.clone(), s.kind)).collect();
        let again: Vec<FileChange> = self
            .tabs
            .iter()
            .filter_map(|t| t.diff())
            .filter(|d| d.source == Source::Work && d.ready)
            .filter_map(|d| self.commit.status.iter().find(|s| s.path == d.file.path))
            .map(change)
            .collect();
        for file in again {
            self.jobs.push(crate::jobs::Job::Compare { source: Source::Work, file })
        }
        self.own_work_changed()
    }

    pub fn tick_of(&self, files: &[usize]) -> Tick {
        let all: Vec<_> = files.iter().map(|f| &self.commit.status[*f]).collect();
        if all.iter().all(|s| s.staged && !s.unstaged) {
            Tick::On
        } else if all.iter().any(|s| s.staged) {
            Tick::Part
        } else {
            Tick::Off
        }
    }

    pub(crate) fn toggle_file(&mut self) {
        let Some(r) = self.commit.rows.get(self.commit.list.sel) else { return };
        let on = self.tick_of(&r.files) != Tick::On;
        let files: Vec<&Status> = r.files.iter().map(|f| &self.commit.status[*f]).collect();
        if files.iter().any(|s| s.kind == Kind::Conflict) {
            return self.say("Resolve the conflicts first. Enter opens a file that has some");
        }
        // A renamed file is two paths to Git: the old one that goes, and the new one that comes.
        let paths = files.iter().flat_map(|s| s.was.iter().chain([&s.path])).cloned().collect();
        self.act(Act::Stage { paths, on })
    }

    pub(crate) fn open_change(&mut self) {
        let Some(r) = self.commit.rows.get(self.commit.list.sel) else { return };
        let i = r.files.iter().copied().next().filter(|_| r.leaf);
        let Some(i) = i else { return };
        if self.commit.status[i].kind == Kind::Conflict {
            let p = self.commit.status[i].path.clone();
            return self.open_conflict(&p);
        }
        let f = change(&self.commit.status[i]);
        self.compare(Source::Work, f)
    }

    /// Ticks or unticks the change under the cursor for the next commit.
    pub(crate) fn tick_change(&mut self) {
        // Git takes what is on the disk.
        if self.tab().is_some_and(crate::Tab::dirty) && !self.save(self.tab, false) {
            return;
        }
        let Some(d) = self.tab().and_then(|t| t.diff()) else { return };
        let path = d.file.path.clone();
        let Some(s) = self.commit.status.iter().find(|s| s.path == path) else {
            return self.say("This file has no changes to commit any more");
        };
        if s.kind == Kind::Conflict {
            return self.say("Resolve the conflicts in this file first");
        }
        let tables = d.data.papers.is_some() && d.data.changes.len() > 1;
        let whole = tables || d.data.changes.len() < 2 || matches!(s.kind, Kind::New | Kind::Added | Kind::Deleted | Kind::Renamed);
        if whole && !d.data.mixed {
            let on = !(s.staged && !s.unstaged);
            let paths = s.was.iter().chain([&s.path]).cloned().collect();
            if tables {
                self.say("Databases and spreadsheets are committed as a whole")
            }
            return self.act(Act::Stage { paths, on });
        }
        if d.data.mixed {
            return self
                .say("The ticked version has changes this file no longer has. Tick or untick the whole file in the Commit window first");
        }
        let Some(c) = d.change() else {
            return self.say(format!("Move to a change first, with {}", self.key_for(crate::keys::Cmd::NextDiff)));
        };
        let chosen =
            d.data.changes.iter().enumerate().filter(|(i, _)| d.data.staged.get(*i).copied().unwrap_or(false) != (*i == c)).map(|x| x.1);
        let act = Act::StageText { path, mode: s.mode, text: apply(&d.data.old, &d.data.new, chosen) };
        let on = !d.data.staged.get(c).copied().unwrap_or(false);
        self.act(act);
        if on {
            self.next_quietly()
        }
    }
    fn next_quietly(&mut self) {
        let n = self.note.take();
        self.next_diff(true);
        self.note = n
    }

    pub(crate) fn toggle_amend(&mut self) {
        self.commit.amend = !self.commit.amend;
        if self.commit.amend
            && self.commit.message.text().trim().is_empty()
            && let Some(c) = self.log.head_commit()
        {
            self.commit.message = Buffer::new(&if c.body.is_empty() { c.subject.clone() } else { format!("{}\n\n{}", c.subject, c.body) })
        }
    }

    pub(crate) fn make_commit(&mut self, push: bool) {
        let message = self.commit.message.plain();
        let amend = self.commit.amend;
        if self.conflicts().next().is_some() {
            return self.say("Resolve the conflicts first");
        }
        // Git has prepared a message for a merge.
        if message.trim().is_empty() && !push && self.why_not(crate::keys::Cmd::FinishMerge).is_none() {
            return self.ask_finish();
        }
        if message.trim().is_empty() {
            self.commit.spot = Spot::Text;
            return self.say("Write a message first");
        }
        if !amend && self.merging.unfinished.is_none() && !self.commit.status.iter().any(|s| s.staged) {
            return self.say("Tick at least one file first, with Space");
        }
        let push = if push {
            match &self.log.head.branch {
                Some(b) => Some(b.clone()),
                None => return self.say("No branch is checked out, so there is nothing to push"),
            }
        } else {
            None
        };
        if push.is_some() && amend {
            return self.say("Commit the change first. Pushing a changed commit needs care, so Hexcomb leaves it to you");
        }
        self.act(Act::Commit { message, amend, push })
    }

    pub(crate) fn roll_back(&mut self) {
        let files: Vec<Status> = match self.commit.rows.get(self.commit.list.sel) {
            Some(r) if self.windows.left == Some(crate::Left::Commit) => r.files.iter().map(|f| self.commit.status[*f].clone()).collect(),
            _ => return self.say("Choose files in the Commit window first"),
        };
        if files.is_empty() {
            return;
        }
        if files.iter().any(|s| s.kind == Kind::Conflict) {
            return self.say("Resolve the conflicts first, or cancel the merge");
        }
        let Some(keep) = self.safe_place("rolled-back") else {
            return self.say("There is no place to keep safety copies, so nothing was rolled back");
        };
        let (mut tracked, mut new) = (vec![], vec![]);
        for s in &files {
            match s.kind {
                Kind::New | Kind::Added => new.push(s.path.clone()),
                Kind::Renamed => {
                    tracked.extend(s.was.clone());
                    new.push(s.path.clone())
                }
                _ => tracked.push(s.path.clone()),
            }
        }
        let list = files.iter().take(8).map(|s| format!("  {}", s.path)).collect::<Vec<_>>().join("\n");
        let more = if files.len() > 8 { format!("\n  and {} more", files.len() - 8) } else { String::new() };
        self.dialog = Some(Dialog::new(format!("Roll back {}?", count(files.len(), "file")), format!("{list}{more}\n\nThese files go back to the last commit, and new files are removed. Hexcomb keeps a copy of each one first."), vec![("Roll Back", Then::Do(Act::Rollback { tracked, new, keep })), ("Cancel", Then::Close)]).careful())
    }

    pub(crate) fn push(&mut self) {
        let Some(branch) = self.log.head.branch.clone() else { return self.say("No branch is checked out, so there is nothing to push") };
        let body = match self.log.track(&branch) {
            Some(t) if t.ahead == 0 => return self.say(format!("{} already has everything", t.upstream)),
            Some(t) if t.behind > 0 => {
                return self.say(format!("{} has {} you don't have. Update first", t.upstream, count(t.behind as usize, "commit")));
            }
            Some(t) => format!("{} will go to {}.", count(t.ahead as usize, "commit"), t.upstream),
            None => format!("{branch} is new to the remote. It will be created on origin."),
        };
        self.dialog = Some(Dialog::new(
            format!("Push {branch}?"),
            body,
            vec![("Push", Then::Do(Act::Push { branch, folder: self.root.clone() })), ("Cancel", Then::Close)],
        ))
    }
}

pub(crate) fn change(s: &Status) -> FileChange {
    FileChange { path: s.path.clone(), was: s.was.clone(), kind: s.kind, old: s.head, new: None, old_mode: s.mode, new_mode: s.mode }
}
