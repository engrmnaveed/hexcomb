//! Changing a file in the middle of a comparison: writing in your own version, and taking back single changes.
use crate::{
    App, Body, DiffLine, DiffView, Pane, Tab,
    disk::{self, Content},
    jobs::{Act, Source, comparable},
    keys::Cmd,
    tabs::FileView,
};
use hexcomb_diff::{Row, apply, without};
use hexcomb_git::Kind;
use hexcomb_text::Text;
use std::path::PathBuf;

/// Larger files are compared again too slowly to do that with every key. They have to be opened.
const LARGEST: u64 = 1 << 20;

impl DiffView {
    /// Whether keys go into the text right now.
    pub fn writes(&self) -> bool {
        self.writing && self.edit.is_some()
    }
    /// The line on screen that shows a line of the new version.
    fn row_of(&self, line: usize) -> Option<usize> {
        self.lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.new == Some(line)))
    }
    /// The line of the new version at a line on screen, or the next one after it.
    fn line_at(&self, k: usize) -> usize {
        let new = |l: &DiffLine| if let DiffLine::Code(r) = l { r.new } else { None };
        let after = self.lines.get(k..).and_then(|l| l.iter().find_map(new));
        after.unwrap_or_else(|| self.data.new.lines())
    }
    /// Where the caret is on screen, while someone writes.
    pub(crate) fn follow_caret(&mut self) {
        if self.writes()
            && let Some(k) = self.edit.as_ref().and_then(|e| self.row_of(e.buffer.caret.line))
        {
            self.sel = k
        }
    }
    /// The other way round: the user went to a line on screen, and the caret comes along.
    pub(crate) fn bring_caret(&mut self) {
        if !self.writes() {
            return;
        }
        let line = self.line_at(self.sel);
        if let Some(e) = &mut self.edit
            && e.buffer.caret.line != line
        {
            e.buffer.go_to(line, 0)
        }
        self.follow_caret()
    }
}

impl App {
    /// The file that is the new side of a comparison, if there is one that can be changed.
    fn own_side(&self, d: &DiffView) -> Option<PathBuf> {
        let folder = match &d.source {
            Source::Work => self.root.as_path(),
            Source::Review { folder: Some(f), .. } => f.as_path(),
            _ => return None,
        };
        (d.file.kind != Kind::Deleted && d.data.papers.is_none() && !d.data.needs_reader).then(|| folder.join(&d.file.path))
    }
    /// The file on disk that a tab is about.
    pub(crate) fn place(&self, t: &Tab) -> PathBuf {
        t.diff().and_then(|d| self.own_side(d)).unwrap_or_else(|| self.root.join(&t.path))
    }
    /// Its path, as other parts of Hexcomb know it: within the project, or else in full.
    pub(crate) fn path_of(&self, t: &Tab) -> String {
        match t.diff().map(|d| &d.source) {
            Some(Source::Review { folder: Some(f), .. }) if *f != self.root => self.place(t).to_string_lossy().into_owned(),
            _ => t.path.clone(),
        }
    }
    /// Whether single changes of a comparison can be taken back. A new file has only one, and that is all of it.
    pub fn can_take_back(&self, d: &DiffView) -> bool {
        d.ready && !d.data.changes.is_empty() && !matches!(d.file.kind, Kind::New | Kind::Added) && self.own_side(d).is_some()
    }

    /// Reads the user's own side, so that it can be changed. Returns `false` and says why if that isn't possible, or if the file has
    /// changed since it was compared, because the user should see that first.
    fn take_up(&mut self) -> bool {
        let Some(d) = self.tab().and_then(Tab::diff) else { return false };
        if !d.ready {
            return false;
        }
        if d.data.papers.is_some() || d.data.needs_reader {
            self.say("Databases and spreadsheets can only be looked at here");
            return false;
        }
        let Some(full) = self.own_side(d) else {
            self.say(match (&d.source, d.file.kind) {
                (_, Kind::Deleted) => "This file was deleted, so there is nothing to change".into(),
                (Source::Review { branch, .. }, _) => format!("{branch} isn't checked out anywhere, so there is no file to change"),
                _ => format!("This is history. {} opens the file as it is now", self.key_for(Cmd::EditSource)),
            });
            return false;
        };
        let (i, id, had) = (self.tab, self.tabs[self.tab].id, d.edit.is_some());
        if had && self.tabs[i].dirty() {
            return true;
        }
        if self.tabs.iter().any(|t| t.file().is_some_and(|f| f.buffer.dirty()) && self.place(t) == full) {
            self.say("This file has changes in a tab of its own that aren't saved yet. Save them there first");
            return false;
        }
        if had && self.tabs[i].writing_view().is_some_and(|f| f.stamp == disk::stamp(&full)) {
            return true;
        }
        let link = std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_symlink());
        let large = std::fs::metadata(&full).is_ok_and(|m| m.len() > LARGEST);
        let (text, stamp) = match disk::read(&full) {
            Ok(_) if link => return self.cannot("This is a link to another file"),
            Ok(_) if large => {
                let key = self.key_for(Cmd::EditSource);
                return self.cannot(&format!("This file is too large to change it here. {key} opens it"));
            }
            Ok((Content::Text(t), s)) => (t, s),
            Ok((Content::Plain { why, .. }, _)) => return self.cannot(why),
            Err(e) => return self.cannot(&format!("This file can't be read: {e}")),
        };
        let Body::Diff(d) = &mut self.tabs[i].body else { return false };
        let same = comparable(&d.data.old, text.clone()) == d.data.new.raw();
        let mut view = FileView::new(&d.file.path, &text, None, stamp);
        if let Some(e) = &d.edit {
            view.buffer.version = e.buffer.version + 1
        }
        view.painted = if same { view.buffer.version } else { u64::MAX };
        d.edit = Some(Box::new(view));
        if !same {
            self.new_text(i);
            self.paint(i);
            self.say("This file has just changed. Look at it again first")
        }
        debug_assert_eq!(self.tabs[i].id, id);
        same
    }
    fn cannot(&mut self, why: &str) -> bool {
        self.say(why);
        false
    }

    /// Enter in a tab that isn't a file: a table shows a whole row, and a comparison lets the user write.
    pub(crate) fn enter_tab(&mut self) {
        let users = self.diff_mut().and_then(|d| if let Some(DiffLine::Users(k)) = d.lines.get(d.sel) { Some(*k) } else { None });
        if let Some(k) = users {
            return self.open_users(k);
        }
        if !self.table_enter() {
            self.write_here(None)
        }
    }
    /// Starts writing in the user's own side, at the line on screen or at a place in it.
    pub(crate) fn write_here(&mut self, at: Option<(usize, usize)>) {
        if self.diff_mut().is_none_or(|d| d.writes()) || !self.take_up() {
            return;
        }
        let i = self.tab;
        let Some(d) = self.diff_mut() else { return };
        d.writing = true;
        let (line, column) = at.unwrap_or_else(|| {
            let line = d.line_at(d.sel);
            let text = d.data.new.line(line);
            (line, hexcomb_text::width(&text[..text.len() - text.trim_start().len()]))
        });
        if let Some(e) = &mut d.edit {
            e.buffer.go_to(line, column)
        }
        // The empty line after the last line break can be written in, so it is shown now.
        self.line_up(i);
        self.settle_caret()
    }
    pub(crate) fn stop_writing(&mut self) {
        let i = self.tab;
        let Some(d) = self.diff_mut().filter(|d| d.writing) else { return };
        d.writing = false;
        if let Some(e) = &mut d.edit {
            e.buffer.select_none()
        }
        self.line_up(i);
        self.centre()
    }
    /// Shows the line that the caret is on.
    pub(crate) fn settle_caret(&mut self) {
        if let Some(d) = self.diff_mut() {
            d.follow_caret()
        }
        self.centre()
    }

    /// Compares again after the user's side has changed here.
    pub(crate) fn new_text(&mut self, i: usize) {
        let Some(Tab { body: Body::Diff(d), .. }) = self.tabs.get_mut(i) else { return };
        let Some(e) = &d.edit else { return };
        d.data.new = Text::new(comparable(&d.data.old, e.buffer.text()));
        // The word that was clicked may have gone.
        d.word = None;
        d.data.find_changes(&d.file, d.source == Source::Work);
        self.line_up(i);
        if let Some(d) = self.tabs[i].diff_mut() {
            d.follow_caret()
        }
    }

    /// Puts the old lines of one change in the place of the new ones, and saves that.
    pub(crate) fn take_back_change(&mut self, which: Option<usize>) {
        let i = self.tab;
        let Some(d) = self.tab().and_then(Tab::diff) else { return };
        let Some(c) = which.or(d.change()) else {
            return self.say(format!("Move to a change first, with {}", self.key_for(Cmd::NextDiff)));
        };
        let new_file = matches!(d.file.kind, Kind::New | Kind::Added) && d.data.papers.is_none();
        if new_file && self.own_side(d).is_some() {
            return self.say("All of this file is new. Roll it back in the Commit window to remove it");
        }
        // What is ticked for the next commit changes as well, and Git takes one thing at a time.
        if let Some(t) = self.doing(crate::Doing::Act) {
            let t = format!("Please wait. {}", t.name);
            return self.say(t);
        }
        if !self.take_up() {
            return;
        }
        let was_saved = !self.tabs[i].dirty();
        let Some(d) = self.tab().and_then(Tab::diff) else { return };
        let (Some(change), Some(e)) = (d.data.changes.get(c).cloned(), &d.edit) else { return };
        let ticked = !d.data.mixed && d.data.staged.get(c) == Some(&true);
        let index = ticked.then(|| {
            let rest = d.data.changes.iter().enumerate().filter(|(k, _)| *k != c && d.data.staged.get(*k) == Some(&true)).map(|x| x.1);
            apply(&d.data.old, &d.data.new, rest)
        });
        let text = without(&d.data.old, &Text::new(e.buffer.text()), &change);
        let path = d.file.path.clone();
        let mode = self.commit.status.iter().find(|s| s.path == path).map(|s| s.mode);
        self.rewrite(i, |b| b.turn_into(&text));
        if was_saved && !self.save(i, false) {
            return;
        }
        if let (Some(text), Some(mode)) = (index, mode) {
            self.act(Act::StageText { path, mode, text })
        }
        self.settle_caret();
        let undo = self.key_for(Cmd::Undo);
        self.say(if was_saved {
            format!("Rolled back this change. {undo} brings it back")
        } else {
            format!("Rolled back this change. {} saves it, {undo} brings it back", self.key_for(Cmd::Save))
        })
    }
    /// Undo and redo for what was taken back. Nobody is writing, so it is saved at once.
    pub(crate) fn undo_taking_back(&mut self, back: bool) {
        let i = self.tab;
        let (dirty, stale) = match (&self.tabs[i].body, self.place(&self.tabs[i])) {
            (Body::Diff(d), full) if let Some(e) = &d.edit => (e.buffer.dirty(), e.stamp != disk::stamp(&full)),
            _ => return self.say("There is nothing to undo here"),
        };
        if stale && !dirty {
            self.take_up();
            return;
        }
        let mut done = false;
        self.rewrite(i, |b| done = if back { b.undo() } else { b.redo() });
        if !done {
            return self.say(if back { "There is nothing to undo here" } else { "There is nothing to redo here" });
        }
        let saved = !dirty && self.save(i, false);
        if let Some(d) = self.diff_mut()
            && let Some(line) = d.edit.as_ref().map(|e| e.buffer.caret.line)
            && let Some(k) = d.row_of(line)
        {
            d.sel = k
        }
        self.centre();
        if saved {
            self.say(if back { "The change is back" } else { "Rolled back again" })
        }
    }
    /// Changes the text of a comparison and everything that belongs to it.
    fn rewrite(&mut self, i: usize, f: impl FnOnce(&mut hexcomb_text::Buffer)) {
        let Body::Diff(d) = &mut self.tabs[i].body else { return };
        let Some(e) = &mut d.edit else { return };
        let (caret, before, version) = (e.buffer.caret.line, e.buffer.lines().len(), e.buffer.version);
        f(&mut e.buffer);
        if e.buffer.version == version {
            return;
        }
        let (line, after) = (caret.min(e.buffer.caret.line), e.buffer.lines().len());
        d.new_colours.shift(line, before, after);
        crate::tools::shift(&mut d.problems, line, before, after);
        self.new_text(i);
        self.paint(i)
    }
    /// The same for whatever the user types, if they write in a comparison. Returns `false` if they don't.
    pub(crate) fn change_here(&mut self, f: impl FnOnce(&mut hexcomb_text::Buffer)) -> bool {
        if !self.tab().and_then(Tab::diff).is_some_and(DiffView::writes) {
            return false;
        }
        self.rewrite(self.tab, f);
        self.settle_caret();
        true
    }

    /// The empty line at the end, which is there only while someone writes.
    pub(crate) fn last_line(d: &DiffView) -> Option<DiffLine> {
        let n = d.data.new.lines();
        let more = d.writes() && d.edit.as_ref().is_some_and(|e| e.buffer.lines().len() > n);
        more.then_some(DiffLine::Code(Row { old: None, new: Some(n), change: None }))
    }
    /// Which file a comparison is about, for reading its text again: its path, and the commit that its old side comes from.
    pub(crate) fn origin(d: &DiffView) -> (String, Option<hexcomb_git::Id>) {
        let base = if let Source::Review { base, .. } = &d.source { *base } else { None };
        (d.file.was.clone().unwrap_or_else(|| d.file.path.clone()), base)
    }
    /// Keys that would have been typed, if this were a file.
    pub(crate) fn hint_writing(&mut self) {
        if self.focus == Pane::Editor && self.tab().and_then(Tab::diff).is_some_and(|d| self.own_side(d).is_some()) {
            self.say(format!("Press {} or Enter to edit this file here", self.key_for(Cmd::EditHere)))
        }
    }
}
