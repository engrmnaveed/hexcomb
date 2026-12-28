//! The editor's tabs: files being edited, and comparisons.
use crate::tables::{self, TableView};
use crate::{
    App, Dialog, Pane, Part, Then, Users,
    disk::{self, Content, Stamp, Unsaved},
    jobs::{Compared, Job, Source},
};
use hexcomb_code::{Item, Mistake};
use hexcomb_diff::{Change, Row, side_by_side, unified};
use hexcomb_git::FileChange;
use hexcomb_text::{Buffer, Colours, Language, Text, clean};
use hexcomb_tools::Problem;
use std::{collections::HashMap, path::PathBuf};

pub struct Tab {
    pub id: u64,
    pub path: String,
    pub title: String,
    pub body: Body,
    pub top: usize,
    pub side: usize,
    /// As in `List`: the mouse wheel moved the view away from this line.
    pub loose: Option<usize>,
}
pub enum Body {
    File(Box<FileView>),
    Diff(Box<DiffView>),
    Merge(Box<crate::MergeView>),
}

pub struct FileView {
    pub buffer: Buffer,
    pub colours: Colours,
    pub language: Option<Language>,
    /// Why the file can only be read, if so.
    pub why: Option<&'static str>,
    pub(crate) stamp: Option<Stamp>,
    /// The file changed on disk while there were unsaved edits here.
    pub clash: bool,
    painting: Option<u64>,
    pub(crate) painted: u64,
    /// What the file contains, for its outline.
    pub items: Vec<Item>,
    /// Syntax errors, and whether they were in the last commit already.
    pub mistakes: Vec<(Mistake, bool)>,
    /// What the language's own tool says. `None` if there is none, or it hasn't said anything yet.
    pub problems: Option<Vec<Problem>>,
    /// The version of the text that these two belong to.
    pub(crate) read: Option<u64>,
    /// If it is a database or a spreadsheet, the text is only what it looks like.
    pub table: Option<Box<TableView>>,
}

pub struct DiffView {
    pub source: Source,
    pub file: FileChange,
    pub data: Compared,
    pub lines: Vec<DiffLine>,
    pub sel: usize,
    pub unified: bool,
    pub ready: bool,
    pub old_colours: Colours,
    pub new_colours: Colours,
    /// Syntax errors that the old version didn't have.
    pub mistakes: Vec<Mistake>,
    /// What the language's own tool says about the new version.
    pub problems: Option<Vec<Problem>>,
    /// Who uses the functions that these changes touch.
    pub users: Vec<Users>,
    /// The state of the work for which that was asked last.
    pub(crate) asked: Option<u64>,
    /// The word that was clicked last: its line on screen, whether it is in the old version, and its byte.
    pub word: Option<(usize, bool, usize)>,
    /// The line to go to as soon as there is something to show: on screen, or in the new version.
    pub(crate) wants: Option<usize>,
    pub(crate) wants_new: Option<usize>,
    /// Someone just came to this change, so a wide table should scroll until it can be seen.
    pub arrived: bool,
    /// The new side as text that can be changed. It is there once someone has changed something, or was about to.
    pub edit: Option<Box<FileView>>,
    /// The user writes in it now. Otherwise single keys mean something else.
    pub writing: bool,
}
/// One line of a comparison on screen: code, or part of a comment under it.
#[derive(Clone, Debug, PartialEq)]
pub enum DiffLine {
    Code(Row),
    Note {
        id: u64,
        text: String,
        last: bool,
    },
    /// Who uses the function below, by its place in `DiffView::users`.
    Users(usize),
}

impl FileView {
    pub(crate) fn new(path: &str, text: &str, why: Option<&'static str>, stamp: Option<Stamp>) -> Self {
        FileView {
            buffer: Buffer::new(text),
            colours: Colours::default(),
            language: Language::of(path),
            why,
            stamp,
            clash: false,
            painting: None,
            painted: u64::MAX,
            items: vec![],
            mistakes: vec![],
            problems: None,
            read: None,
            table: None,
        }
    }
    /// Makes sure that the file is read again, even if nothing in it has changed.
    pub(crate) fn forget_colours(&mut self) {
        (self.painting, self.painted) = (None, u64::MAX)
    }
}

impl DiffView {
    /// What a line about who uses a function says. If two of them stand above the same row, each names its function.
    pub fn users_say(&self, at: usize) -> Option<String> {
        let user = |k: usize| if let Some(DiffLine::Users(u)) = self.lines.get(k) { self.users.get(*u) } else { None };
        let u = user(at)?;
        let two = user(at + 1).is_some() || at.checked_sub(1).and_then(user).is_some();
        Some(if two { format!("{}: {}", hexcomb_text::clean(&u.name), u.says().replacen("Gone", "gone", 1)) } else { u.says() })
    }
    /// Different for every text that is compared here, as the version of a file is.
    pub(crate) fn version(&self) -> u64 {
        self.data.prints.iter().fold(0, |n, p| n.rotate_left(5) ^ p.short())
    }
    /// The change under the cursor.
    pub fn change(&self) -> Option<usize> {
        if let Some(DiffLine::Users(_)) = self.lines.get(self.sel) {
            // It belongs to what is below it.
            return self.lines[self.sel..].iter().find_map(|l| if let DiffLine::Code(r) = l { r.change } else { None });
        }
        self.lines[..(self.sel + 1).min(self.lines.len())]
            .iter()
            .rev()
            .find_map(|l| match l {
                DiffLine::Code(r) => Some(r.change),
                _ => None,
            })
            .flatten()
    }
    /// Goes to the line that someone asked for before it was there.
    fn settle(&mut self) {
        if self.lines.is_empty() {
            return;
        }
        if let Some(k) = self.wants.take() {
            self.sel = k.min(self.lines.len() - 1)
        }
        if let Some(n) = self.wants_new.take()
            && let Some(k) = self.lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.new == Some(n)))
        {
            self.sel = k
        }
    }
    /// The first line of a change.
    pub fn start(&self, change: usize) -> Option<usize> {
        self.lines.iter().position(|l| matches!(l, DiffLine::Code(r) if r.change == Some(change)))
    }
}

impl Tab {
    /// The line the user is on.
    pub(crate) fn at(&self) -> usize {
        match &self.body {
            Body::File(f) => f.buffer.caret.line,
            Body::Diff(d) => d.sel,
            Body::Merge(m) => m.sel,
        }
    }
    /// How many lines a comparison or a merge has on screen. A file has a caret instead.
    pub(crate) fn rows(&self) -> usize {
        match &self.body {
            Body::File(_) => 0,
            Body::Diff(d) => d.lines.len(),
            Body::Merge(m) => m.lines.len(),
        }
    }
    pub fn dirty(&self) -> bool {
        match &self.body {
            Body::File(f) => f.buffer.dirty(),
            Body::Diff(d) => d.edit.as_ref().is_some_and(|e| e.buffer.dirty()),
            Body::Merge(m) => m.dirty(),
        }
    }
    pub fn diff(&self) -> Option<&DiffView> {
        match &self.body {
            Body::Diff(d) => Some(d),
            _ => None,
        }
    }
    pub(crate) fn diff_mut(&mut self) -> Option<&mut DiffView> {
        match &mut self.body {
            Body::Diff(d) => Some(d),
            _ => None,
        }
    }
    pub fn file(&self) -> Option<&FileView> {
        match &self.body {
            Body::File(f) => Some(f),
            _ => None,
        }
    }
    /// The text of a file that this tab can change, also if it is one side of a comparison.
    pub(crate) fn writing_view(&self) -> Option<&FileView> {
        match &self.body {
            Body::File(f) => Some(f),
            Body::Diff(d) => d.edit.as_deref(),
            Body::Merge(_) => None,
        }
    }
    pub(crate) fn writing_view_mut(&mut self) -> Option<&mut FileView> {
        match &mut self.body {
            Body::File(f) => Some(f),
            Body::Diff(d) => d.edit.as_deref_mut(),
            Body::Merge(_) => None,
        }
    }
    /// What the user types into right now, or could select in.
    pub(crate) fn open_text(&self) -> Option<&Buffer> {
        match &self.body {
            Body::File(f) => Some(&f.buffer),
            Body::Diff(d) if d.writes() => d.edit.as_ref().map(|e| &e.buffer),
            _ => None,
        }
    }
    pub(crate) fn open_text_mut(&mut self) -> Option<&mut Buffer> {
        match &mut self.body {
            Body::File(f) => Some(&mut f.buffer),
            Body::Diff(d) if d.writes() => d.edit.as_mut().map(|e| &mut e.buffer),
            _ => None,
        }
    }
}

fn name(path: &str) -> String {
    clean(path.rsplit('/').next().unwrap_or(path))
}

impl App {
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.tab)
    }
    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.tab)
    }
    pub(crate) fn diff_mut(&mut self) -> Option<&mut DiffView> {
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::Diff(d)) => Some(d),
            _ => None,
        }
    }
    /// The file being edited, if it can be edited.
    pub(crate) fn editing(&mut self) -> Option<&mut FileView> {
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::File(f)) if f.why.is_none() => Some(f),
            _ => None,
        }
    }
    fn full(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    pub(crate) fn add_tab(&mut self, path: &str, title: String, body: Body) -> usize {
        self.ids += 1;
        let at = (self.tab + 1).min(self.tabs.len());
        self.tabs.insert(at, Tab { id: self.ids, path: path.into(), title, body, top: 0, side: 0, loose: None });
        self.tab = at;
        at
    }

    /// Opens a file for editing, or goes to its tab if it is already open. Lines count from 0.
    pub fn open_file(&mut self, path: &str, line: Option<usize>) {
        if let Some(i) = self.tabs.iter().position(|t| t.path == path && t.file().is_some()) {
            self.tab = i
        } else {
            let full = self.full(path);
            let kind = tables::kind_of(path, &full);
            let (text, why, stamp) = if kind.is_some() {
                (String::new(), Some("Databases and spreadsheets can only be looked at here"), tables::stamp(&full))
            } else {
                match disk::read(&full) {
                    Ok((Content::Text(t), s)) => (t, None, s),
                    Ok((Content::Plain { text, why }, s)) => (text, Some(why), s),
                    Err(e) => return self.say(format!("Could not open {}: {e}", name(path))),
                }
            };
            let v = FileView { table: kind.map(|k| Box::new(TableView::new(k))), ..FileView::new(path, &text, why, stamp) };
            let i = self.add_tab(path, name(path), Body::File(Box::new(v)));
            if kind.is_some() {
                let id = self.tabs[i].id;
                self.read_tables(id)
            }
            self.paint(i);
        }
        if let (Some(l), Some(Tab { body: Body::File(f), .. })) = (line, self.tabs.get_mut(self.tab)) {
            f.buffer.go_to(l, 0)
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(50);
        self.go(Pane::Editor);
        self.centre();
    }

    /// Puts the caret's line in the middle of the window if it is out of sight.
    pub(crate) fn centre(&mut self) {
        let page = self.page(Pane::Editor);
        if let Some(t) = self.tab_mut() {
            let at = t.at();
            t.loose = None;
            if at < t.top || at >= t.top + page {
                t.top = at.saturating_sub(page / 3)
            }
        }
    }

    /// Asks for fresh colours if the text has changed since the last ones. Only one request per file is under way at a time.
    pub(crate) fn paint(&mut self, i: usize) {
        let Some(path) = self.tabs.get(i).map(|t| t.path.clone()) else { return };
        if let Some(p) = Language::of(&path).and_then(Language::pack) {
            self.need(Part::Grammar(p))
        }
        let (path, tip) = match self.tabs[i].diff() {
            Some(d) => App::origin(d),
            None => {
                let (_, path, tip) = self.home_of(&path);
                (path, tip)
            }
        };
        let Some(t) = self.tabs.get_mut(i) else { return };
        let id = t.id;
        let Some(f) = t.writing_view_mut() else { return };
        if let (Some(language), None, true) = (f.language, f.painting, f.painted != f.buffer.version) {
            f.painting = Some(f.buffer.version);
            let job = Job::Colour { tab: id, version: f.buffer.version, text: f.buffer.plain(), language, path, tip };
            self.jobs.push(job)
        }
    }
    pub(crate) fn coloured(&mut self, tab: u64, version: u64, colours: Colours) {
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else { return };
        if let Some(f) = self.tabs[i].writing_view_mut() {
            f.painting = None;
            if f.buffer.version == version {
                f.painted = version;
                match &mut self.tabs[i].body {
                    Body::File(f) => f.colours = colours,
                    Body::Diff(d) => d.new_colours = colours,
                    Body::Merge(_) => {}
                }
            }
        }
        self.paint(i)
    }

    pub(crate) fn file_read(&mut self, tab: u64, version: u64, items: Vec<Item>, mistakes: Vec<(Mistake, bool)>) {
        match self.tabs.iter_mut().find(|t| t.id == tab).map(|t| &mut t.body) {
            Some(Body::File(f)) if f.buffer.version == version => (f.items, f.mistakes, f.read) = (items, mistakes, Some(version)),
            Some(Body::Diff(d)) if d.edit.as_ref().is_some_and(|e| e.buffer.version == version) => {
                d.mistakes = mistakes.into_iter().filter(|m| !m.1).map(|m| m.0).collect()
            }
            _ => {}
        }
    }

    /// Runs an edit on the open file and keeps its colours lined up.
    pub(crate) fn change(&mut self, f: impl FnOnce(&mut Buffer)) {
        if self.tab().and_then(Tab::diff).is_some_and(DiffView::writes) {
            self.change_here(f);
            return;
        }
        let i = self.tab;
        let Some(v) = self.editing() else { return self.read_only() };
        let (line, before, version) = (v.buffer.caret.line, v.buffer.lines().len(), v.buffer.version);
        f(&mut v.buffer);
        if v.buffer.version != version {
            let after = v.buffer.lines().len();
            let line = line.min(v.buffer.caret.line);
            v.colours.shift(line, before, after);
            crate::tools::shift(&mut v.problems, line, before, after);
            self.paint(i)
        }
    }
    pub(crate) fn read_only(&mut self) {
        let why = match self.tab() {
            None => return,
            Some(t) => match &t.body {
                Body::File(f) => f.why.unwrap_or("").to_string(),
                Body::Diff(d) if d.data.papers.is_some() => "Databases and spreadsheets can only be looked at here".into(),
                Body::Diff(_) => format!("Press {} or Enter to edit this file here", self.key_for(crate::keys::Cmd::EditHere)),
                Body::Merge(_) => format!("To write a part yourself, press {}", self.key_for(crate::keys::Cmd::WritePart)),
            },
        };
        self.say(why)
    }

    /// Saves one tab. Returns false if it still has unsaved changes afterwards.
    pub(crate) fn save(&mut self, i: usize, force: bool) -> bool {
        let Some(t) = self.tabs.get(i) else { return true };
        let (id, path, full) = (t.id, t.path.clone(), self.place(t));
        let Some(f) = t.writing_view() else { return true };
        if f.why.is_some() || (!f.buffer.dirty() && !force) {
            return true;
        }
        match disk::save(&full, &f.buffer.text(), f.stamp, force) {
            Ok(s) => {
                if let Some(f) = self.tabs[i].writing_view_mut() {
                    f.stamp = s;
                    f.clash = false;
                    f.buffer.mark_saved()
                }
                self.say(format!("Saved {}", name(&path)));
                // The same file may be open in another tab.
                self.check_files();
                self.look_soon();
                true
            }
            Err(Unsaved::Failed(e)) => {
                self.dialog = Some(Dialog::new("Not saved", format!("{path}\n\n{e}"), vec![("OK", Then::Close)]));
                false
            }
            Err(Unsaved::InUse) => {
                let body = format!(
                    "{path}\n\nAnother program is writing into this file right now. Usually that takes only a moment, so try again. If you save anyway, whatever it still writes is lost."
                );
                let buttons = vec![("Cancel", Then::Close), ("Save Anyway", Then::SaveAnyway(id))];
                self.dialog = Some(Dialog::new("Not saved yet", body, buttons));
                false
            }
            Err(Unsaved::ChangedOnDisk) => {
                self.dialog = Some(
                    Dialog::new(
                        "This file changed on disk",
                        format!(
                            "{path}\n\nSomething else, perhaps an agent, changed this file after you opened it. Which version do you want?"
                        ),
                        vec![("Keep Mine", Then::SaveAnyway(id)), ("Load the Other", Then::LoadAgain(id)), ("Cancel", Then::Close)],
                    )
                    .careful(),
                );
                false
            }
        }
    }

    pub(crate) fn load_again(&mut self, id: u64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let full = self.place(&self.tabs[i]);
        if self.tabs[i].file().is_some_and(|f| f.table.is_some()) {
            if let (Some(s), Body::File(f)) = (tables::stamp(&full), &mut self.tabs[i].body) {
                f.stamp = Some(s)
            }
            return self.read_tables(id);
        }
        let Ok((content, stamp)) = disk::read(&full) else { return };
        let (text, why) = match content {
            Content::Text(t) => (t, None),
            Content::Plain { text, why } => (text, Some(why)),
        };
        if let (Body::Diff(d), Some(_)) = (&mut self.tabs[i].body, why) {
            // It isn't text any more. The next comparison says what it is.
            (d.edit, d.writing) = (None, false);
            return;
        }
        let Some(f) = self.tabs[i].writing_view_mut() else { return };
        let caret = f.buffer.caret;
        let column = hexcomb_text::width(&f.buffer.lines()[caret.line][..caret.at]);
        let version = f.buffer.version;
        f.buffer = Buffer::new(&text);
        f.buffer.version = version + 1;
        f.buffer.go_to(caret.line, column);
        (f.stamp, f.why, f.clash) = (stamp, why, false);
        self.new_text(i);
        self.paint(i)
    }

    /// Picks up files that changed on disk. Unsaved edits are never replaced.
    pub(crate) fn check_files(&mut self) {
        let mut again = vec![];
        for i in 0..self.tabs.len() {
            let full = self.place(&self.tabs[i]);
            let t = &mut self.tabs[i];
            let id = t.id;
            if let Some(f) = t.writing_view_mut() {
                let now = if f.table.is_some() { tables::stamp(&full) } else { disk::stamp(&full) };
                if now != f.stamp && now.is_some() {
                    if f.buffer.dirty() { f.clash = true } else { again.push(id) }
                }
            }
        }
        for id in again {
            self.load_again(id)
        }
    }

    pub(crate) fn close_tab(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        if t.dirty() && t.merge().is_some() {
            self.dialog = Some(
                Dialog::new(
                    "Close without saving?",
                    "Your answers in this file will be lost. Its conflicts stay, so you can start again.",
                    vec![("Close", Then::CloseTab { id: t.id, save: false }), ("Go On", Then::Close)],
                )
                .careful(),
            );
            return;
        }
        if t.dirty() {
            self.dialog = Some(Dialog::new(
                format!("Save {}?", t.title),
                "It has changes that are not saved.",
                vec![
                    ("Save", Then::CloseTab { id: t.id, save: true }),
                    ("Don't Save", Then::CloseTab { id: t.id, save: false }),
                    ("Cancel", Then::Close),
                ],
            ));
            return;
        }
        self.drop_tab(i)
    }
    pub(crate) fn drop_tab(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.tab > i || self.tab >= self.tabs.len() {
            self.tab = self.tab.saturating_sub(1)
        }
    }

    // ---- Comparisons ---------------------------------------------------------------------------------------------

    /// Opens a comparison. The answer fills it in a moment later.
    pub(crate) fn compare(&mut self, source: Source, file: FileChange) {
        self.compare_at(source, file, None)
    }
    /// The same, at a line of the new version.
    pub(crate) fn compare_at(&mut self, source: Source, file: FileChange, line: Option<usize>) {
        let at = self.tabs.iter().position(|t| t.diff().is_some_and(|d| d.source == source && d.file.path == file.path));
        if let Some(i) = at {
            self.tab = i
        } else {
            let title = match &source {
                Source::Commit { id } => format!("{} ({})", name(&file.path), &id.to_string()[..7]),
                Source::Review { branch, .. } => format!("{} · {}", name(&file.path), clean(branch)),
                Source::Work => format!("{} · changes", name(&file.path)),
            };
            // Reviewing many files would leave a long row of tabs behind. An unneeded comparison from the same place makes room.
            let same_place = |t: &Tab| t.diff().is_some_and(|d| std::mem::discriminant(&d.source) == std::mem::discriminant(&source));
            if let Some(i) = self.tabs.iter().position(|t| same_place(t) && !t.dirty()) {
                self.drop_tab(i);
                self.tab = i.saturating_sub(1)
            }
            let v = DiffView {
                source: source.clone(),
                file: file.clone(),
                data: Compared::default(),
                lines: vec![],
                sel: 0,
                unified: self.unified,
                ready: false,
                old_colours: Colours::default(),
                new_colours: Colours::default(),
                mistakes: vec![],
                problems: None,
                users: vec![],
                asked: None,
                word: None,
                wants: None,
                wants_new: None,
                arrived: false,
                edit: None,
                writing: false,
            };
            if self.tabs.is_empty() {
                self.tab = 0
            }
            self.add_tab(&file.path, title, Body::Diff(Box::new(v)));
        }
        if let Some(p) = Language::of(&file.path).and_then(Language::pack) {
            self.need(Part::Grammar(p))
        }
        if let Some(d) = self.diff_mut() {
            d.wants_new = line;
            d.settle()
        }
        self.go(Pane::Editor);
        self.centre();
        self.jobs.push(Job::Compare { source, file })
    }

    pub(crate) fn compared(&mut self, source: Source, file: FileChange, data: Compared) {
        let marks = |p: &hexcomb_review::Print| self.notes.reviewed(p);
        let first = data.prints.iter().position(|p| !marks(p)).filter(|_| matches!(source, Source::Review { .. })).unwrap_or(0);
        let Some(i) = self.tabs.iter().position(|t| t.diff().is_some_and(|d| d.source == source && d.file.path == file.path)) else {
            return;
        };
        let Body::Diff(d) = &mut self.tabs[i].body else { return };
        let mut data = data;
        if let Some(e) = &d.edit {
            // What is written here is newer than anything that was read in the background. Only the other side can be news.
            data.new = Text::new(crate::jobs::comparable(&data.old, e.buffer.text()));
            data.find_changes(&file, source == Source::Work)
        }
        let again = d.ready;
        let same = again && d.data.old == data.old && d.data.new == data.new;
        if !same {
            d.old_colours = Colours::default();
            if d.edit.is_none() {
                d.new_colours = Colours::default()
            }
            // What a tool said was about the text before.
            (d.mistakes, d.problems, d.word) = (vec![], None, None);
            // Who uses what is asked again soon. Until then, the lines go along with their functions.
            crate::callers::moved_along(&mut d.users, (&d.data.old, &d.data.new), (&data.old, &data.new))
        }
        let needs_reader = data.needs_reader;
        if let Some(p) = &data.papers {
            (d.old_colours, d.new_colours) = (p.old.colours.clone(), p.new.colours.clone())
        }
        (d.data, d.file, d.ready) = (data, file, true);
        if needs_reader {
            self.need(Part::Reader)
        }
        self.line_up(i);
        let Body::Diff(d) = &mut self.tabs[i].body else { return };
        if !again {
            (d.sel, d.arrived) = (d.start(first).unwrap_or(0), true);
            d.settle();
            self.tabs[i].top = 0;
            if i == self.tab {
                self.centre()
            }
        } else {
            d.sel = d.sel.min(d.lines.len().saturating_sub(1));
            d.follow_caret()
        }
    }

    pub(crate) fn painted(&mut self, source: Source, path: String, old: Option<Colours>, new: Option<Colours>, wrong: Vec<Mistake>) {
        for t in &mut self.tabs {
            if let Body::Diff(d) = &mut t.body
                && d.source == source
                && d.file.path == path
            {
                d.old_colours = old.clone().unwrap_or_default();
                // The colours of what is written here come with the text.
                if d.edit.is_none() {
                    d.new_colours = new.clone().unwrap_or_default();
                    d.mistakes = wrong.clone()
                }
            }
        }
    }

    /// Works out the lines of a comparison again, with comments under the lines they belong to.
    pub(crate) fn line_up(&mut self, i: usize) {
        let Some(Tab { body: Body::Diff(d), .. }) = self.tabs.get_mut(i) else { return };
        let n = d.data.old.lines();
        let rows = if d.unified { unified(&d.data.changes, n) } else { side_by_side(&d.data.changes, n) };
        let mut notes: Vec<(bool, usize, &hexcomb_review::Comment)> = vec![];
        let mut lost: Vec<&hexcomb_review::Comment> = vec![];
        if let Source::Review { branch, .. } = &d.source {
            for c in self.notes.comments().iter().filter(|c| c.branch == *branch && c.path == d.file.path) {
                match c.place(if c.old { &d.data.old } else { &d.data.new }) {
                    Some(l) => notes.push((c.old, l, c)),
                    None => lost.push(c),
                }
            }
        }
        let clicked = d.word.take().and_then(|w| Some((w, d.lines.get(w.0)?.clone())));
        d.lines.clear();
        // A comment never disappears just because its line did. It moves to the top.
        for c in lost {
            let parts = wrap(&format!("{}  (about a line that is gone: {})", c.text.trim(), c.code.trim()), 90);
            let last = parts.len() - 1;
            d.lines.extend(parts.into_iter().enumerate().map(|(k, text)| DiffLine::Note { id: c.id, text, last: k == last }))
        }
        // The line on one of the two sides that each of them stands above.
        let mut above: HashMap<(bool, usize), Vec<usize>> = HashMap::new();
        for (k, u) in d.users.iter().enumerate() {
            // In one column, the old version of the function's first line comes before the new one.
            let both = |c: &Change| c.old.contains(&u.was) && c.new.contains(&u.line);
            let old = u.gone || d.unified && d.data.changes.iter().any(both);
            above.entry((old, if old { u.was } else { u.line })).or_default().push(k)
        }
        for r in rows {
            let here = [r.old.map(|n| (true, n)), r.new.map(|n| (false, n))];
            for k in here.into_iter().flatten().flat_map(|h| above.remove(&h).unwrap_or_default()) {
                d.lines.push(DiffLine::Users(k))
            }
            d.lines.push(DiffLine::Code(r));
            for (_, _, c) in notes.iter().filter(|(old, l, _)| if *old { r.old == Some(*l) } else { r.new == Some(*l) }) {
                let parts = wrap(&format!("{}{}", c.text.trim_end(), if c.sent { "  ✓ sent" } else { "" }), 90);
                let last = parts.len() - 1;
                d.lines.extend(parts.into_iter().enumerate().map(|(k, text)| DiffLine::Note { id: c.id, text, last: k == last }))
            }
        }
        let last = App::last_line(d);
        d.lines.extend(last);
        d.sel = d.sel.min(d.lines.len().saturating_sub(1));
        // The word that was clicked stays chosen only if its line is still in the same place.
        d.word = clicked.filter(|(w, l)| d.lines.get(w.0) == Some(l)).map(|c| c.0)
    }

    pub(crate) fn next_diff(&mut self, down: bool) {
        if self.tab().is_some_and(|t| t.merge().is_some()) {
            self.focus = Pane::Editor;
            return self.next_part(down);
        }
        self.focus = if self.tab().is_some_and(|t| t.diff().is_some()) {
            Pane::Editor
        } else {
            return self.say("Open a comparison first: choose a commit or some work, then a file");
        };
        let Some(d) = self.diff_mut() else { return };
        let now = d.change();
        let n = d.data.changes.len();
        let next = match (now, down) {
            (Some(c), true) => c + 1,
            (Some(c), false) if d.start(c).is_some_and(|s| s < d.sel) => c,
            (Some(c), false) => c.wrapping_sub(1),
            (None, _) => {
                let past = d.lines[..d.sel.min(d.lines.len())].iter().rev().find_map(|l| match l {
                    DiffLine::Code(r) => r.change,
                    _ => None,
                });
                match (past, down) {
                    (Some(p), true) => p + 1,
                    (None, true) => 0,
                    (Some(p), false) => p,
                    (None, false) => n,
                }
            }
        };
        match (next < n).then(|| d.start(next)).flatten() {
            Some(s) => {
                (d.sel, d.arrived) = (s, true);
                d.bring_caret();
                self.centre()
            }
            None => self.say(if down { "That was the last difference" } else { "That was the first difference" }),
        }
    }

    pub(crate) fn edit_source(&mut self) {
        let Some(d) = self.tab().and_then(Tab::diff) else { return };
        let line = d.lines[..(d.sel + 1).min(d.lines.len())].iter().rev().find_map(|l| match l {
            DiffLine::Code(r) => r.new,
            _ => None,
        });
        let path = match &d.source {
            Source::Review { folder: Some(f), .. } if *f != self.root => f.join(&d.file.path).to_string_lossy().into_owned(),
            Source::Review { folder: None, branch, .. } => {
                let t = format!("{branch} isn't checked out anywhere, so there is no file to edit");
                return self.say(t);
            }
            _ => d.file.path.clone(),
        };
        let spot = d.data.papers.is_some().then(|| d.row_at(d.sel));
        if self.full(&path).is_file() {
            match spot {
                Some(s) => self.open_row(&path, s),
                None => self.open_file(&path, line),
            }
        } else {
            self.say("This file no longer exists in the folder")
        }
    }
}

/// Breaks text into lines of at most `w` characters, between words where possible.
pub fn wrap(text: &str, w: usize) -> Vec<String> {
    let mut out = vec![];
    for l in text.lines() {
        let mut cur = String::new();
        for word in clean(l).split_inclusive(' ') {
            if !cur.is_empty() && hexcomb_text::width(&cur) + hexcomb_text::width(word.trim_end()) > w {
                out.push(cur.trim_end().to_string());
                cur.clear()
            }
            let mut rest = word;
            while hexcomb_text::width(rest) > w {
                let k = hexcomb_text::byte_at(rest, w).max(rest.chars().next().map_or(1, char::len_utf8));
                out.push(rest[..k].to_string());
                rest = &rest[k..]
            }
            cur.push_str(rest)
        }
        out.push(cur.trim_end().to_string())
    }
    if out.is_empty() {
        out.push(String::new())
    }
    out
}
