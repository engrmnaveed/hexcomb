//! The Review window: everyone's work, what still needs a look, and the comments made on it.
use crate::{
    App, Area, Body, Dialog, DiffLine, Effect, Field, List, Pane, Then,
    jobs::{Act, Source, Work},
};
use hexcomb_review::{Comment, Print};
use std::collections::HashSet;

#[derive(Default)]
pub struct ReviewWindow {
    pub works: Vec<Work>,
    pub rows: Vec<ReviewRow>,
    pub list: List,
    /// Branches whose files are shown.
    pub open: HashSet<String>,
    /// The branch finished work goes into.
    pub into: Option<String>,
    pub loaded: bool,
    pub problem: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewRow {
    Work(usize),
    File(usize, usize),
}

impl App {
    /// How many changes some fingerprints stand for, and how many of them still need a look.
    pub fn todo<'a>(&self, prints: impl IntoIterator<Item = &'a Print>) -> (usize, usize) {
        prints.into_iter().fold((0, 0), |(n, t), p| (n + 1, t + usize::from(!self.notes.reviewed(p))))
    }
    pub fn work_todo(&self, w: &Work) -> (usize, usize) {
        self.todo(w.files.iter().flat_map(|f| &f.1))
    }

    pub(crate) fn reviewed(&mut self, r: Result<(Option<String>, Vec<Work>), String>) {
        let first = !self.review.loaded;
        self.review.loaded = true;
        let (into, works) = match r {
            Ok(r) => r,
            Err(e) => {
                self.review.problem = Some(e);
                return;
            }
        };
        let was = self.review.rows.get(self.review.list.sel).map(|r| self.name_of(*r));
        self.review.problem = None;
        self.review.into = into;
        self.review.works = works;
        // Open the work that needs a look, so there is something to act on straight away.
        if first && let Some(w) = self.review.works.iter().find(|w| self.work_todo(w).1 > 0) {
            let b = w.branch.clone();
            self.review.open.insert(b);
        }
        self.review_rows();
        if let Some(i) = was.and_then(|w| self.review.rows.iter().position(|r| self.name_of(*r) == w)) {
            self.review.list.sel = i
        }
        // An open comparison follows the files as an agent changes them.
        let now: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|t| t.diff())
            .filter(|d| d.ready)
            .filter_map(|d| {
                let Source::Review { branch, .. } = &d.source else { return None };
                let w = self.review.works.iter().find(|w| w.branch == *branch)?;
                let (f, p) = w.files.iter().find(|f| f.0.path == d.file.path)?;
                (*p != d.data.prints || *f != d.file).then(|| (self.source(w), f.clone()))
            })
            .collect();
        for (source, file) in now {
            for t in &mut self.tabs {
                if let Body::Diff(d) = &mut t.body
                    && d.file.path == file.path
                    && matches!((&d.source, &source), (Source::Review { branch: a, .. }, Source::Review { branch: b, .. }) if a == b)
                {
                    d.source = source.clone()
                }
            }
            self.jobs.push(crate::jobs::Job::Compare { source, file })
        }
    }
    fn name_of(&self, r: ReviewRow) -> (String, Option<String>) {
        match r {
            ReviewRow::Work(w) => (self.review.works[w].branch.clone(), None),
            ReviewRow::File(w, f) => (self.review.works[w].branch.clone(), Some(self.review.works[w].files[f].0.path.clone())),
        }
    }
    pub(crate) fn review_rows(&mut self) {
        let r = &mut self.review;
        r.rows.clear();
        for (i, w) in r.works.iter().enumerate() {
            r.rows.push(ReviewRow::Work(i));
            if r.open.contains(&w.branch) {
                r.rows.extend((0..w.files.len()).map(|f| ReviewRow::File(i, f)))
            }
        }
        r.list.sel = r.list.sel.min(r.rows.len().saturating_sub(1))
    }
    pub(crate) fn source(&self, w: &Work) -> Source {
        Source::Review { branch: w.branch.clone(), folder: w.folder.clone(), base: w.base }
    }

    /// The work the user is looking at: in the open comparison, or in the Review window.
    pub(crate) fn current_work(&self) -> Option<usize> {
        let from_tab = || {
            let Source::Review { branch, .. } = &self.tab()?.diff()?.source else { return None };
            self.review.works.iter().position(|w| w.branch == *branch)
        };
        let from_list = || {
            self.review.rows.get(self.review.list.sel).map(|r| match r {
                ReviewRow::Work(w) | ReviewRow::File(w, _) => *w,
            })
        };
        if self.focus.area() == Area::Editor { from_tab().or_else(from_list) } else { from_list().or_else(from_tab) }
    }

    pub(crate) fn open_review(&mut self, open: Option<bool>) {
        let Some(r) = self.review.rows.get(self.review.list.sel).copied() else { return };
        match (r, open) {
            (ReviewRow::File(w, f), None) => {
                let (w, f) = (&self.review.works[w], self.review.works[w].files[f].0.clone());
                self.compare(self.source(w), f)
            }
            (ReviewRow::File(w, _), Some(false)) => {
                self.review.list.sel = self.review.rows.iter().position(|r| *r == ReviewRow::Work(w)).unwrap_or(0)
            }
            (ReviewRow::File(..), Some(true)) => {}
            (ReviewRow::Work(w), o) => {
                let b = self.review.works[w].branch.clone();
                if o.unwrap_or(!self.review.open.contains(&b)) {
                    self.review.open.insert(b);
                } else {
                    self.review.open.remove(&b);
                }
                self.review_rows()
            }
        }
    }

    fn set_marks(&mut self, prints: &[Print], yes: bool) {
        if let Err(e) = self.notes.mark(prints, yes, self.now()) {
            self.say(format!("Your review could not be saved: {e}"))
        }
    }

    /// Marks the change under the cursor, and may move on to the next one that needs a look.
    pub(crate) fn mark_change(&mut self, go_on: bool) {
        let Some(d) = self.tab().and_then(|t| t.diff()) else { return };
        let print = if d.data.changes.is_empty() { d.data.prints.first() } else { d.change().and_then(|c| d.data.prints.get(c)) }.copied();
        let Some(p) = print else { return self.say(format!("Move to a change first, with {}", self.key_for(crate::keys::Cmd::NextDiff))) };
        let yes = !self.notes.reviewed(&p);
        self.set_marks(&[p], yes);
        if yes && go_on {
            self.next_to_review()
        }
    }

    pub(crate) fn mark_file(&mut self) {
        let prints = match (self.focus, self.review.rows.get(self.review.list.sel)) {
            (Pane::Review, Some(ReviewRow::File(w, f))) => self.review.works[*w].files[*f].1.clone(),
            (Pane::Review, Some(ReviewRow::Work(_))) => return self.mark_all(),
            _ => match self.tab().and_then(|t| t.diff()) {
                Some(d) if matches!(d.source, Source::Review { .. }) => d.data.prints.clone(),
                _ => return self.say("Choose a file in the Review window first"),
            },
        };
        let yes = self.todo(&prints).1 > 0;
        self.set_marks(&prints, yes)
    }

    pub(crate) fn mark_all(&mut self) {
        let Some(w) = self.current_work() else { return self.say("Choose some work in the Review window first") };
        let w = &self.review.works[w];
        let (_, left) = self.work_todo(w);
        if left == 0 {
            return self.say(format!("Everything in {} is already reviewed", w.branch));
        }
        self.dialog = Some(
            Dialog::new(
                format!("Mark all of {} as reviewed?", w.branch),
                format!("{} you haven't looked at yet will be marked too.", count(left, "change")),
                vec![("Mark All", Then::MarkAll(w.branch.clone())), ("Cancel", Then::Close)],
            )
            .careful(),
        )
    }
    pub(crate) fn mark_everything(&mut self, branch: &str) {
        let p: Vec<Print> =
            self.review.works.iter().filter(|w| w.branch == branch).flat_map(|w| w.files.iter().flat_map(|f| f.1.clone())).collect();
        self.set_marks(&p, true)
    }

    /// Goes to the next change that needs a look: later in this file, then in the next files, then in other work.
    pub(crate) fn next_to_review(&mut self) {
        let notes = &self.notes;
        let mut here = None;
        if let Some(d) = self.tab().and_then(|t| t.diff())
            && let Source::Review { branch, .. } = &d.source
        {
            let now = d.change();
            let from = now.map_or(0, |c| c + 1);
            let n = d.data.prints.len();
            let next = (from..n).chain(0..from.min(n)).find(|c| !notes.reviewed(&d.data.prints[*c]));
            if let Some(s) = next.and_then(|c| d.start(c)) {
                if let Some(d) = self.diff_mut() {
                    d.sel = s
                }
                self.focus = Pane::Editor;
                return self.centre();
            }
            here = Some((branch.clone(), d.file.path.clone()))
        }
        let at = here
            .and_then(|(b, p)| {
                let w = self.review.works.iter().position(|w| w.branch == b)?;
                Some((w, self.review.works[w].files.iter().position(|f| f.0.path == p).map_or(0, |f| f + 1)))
            })
            .or_else(|| self.current_work().map(|w| (w, 0)))
            .unwrap_or((0, 0));
        let n = self.review.works.len();
        let need = |w: usize, f: usize| self.todo(&self.review.works[w].files[f].1).1 > 0;
        let found = (0..=n).find_map(|step| {
            let w = (at.0 + step) % n.max(1);
            let files = self.review.works.get(w)?.files.len();
            (if step == 0 { at.1 } else { 0 }..files).find(|f| need(w, *f)).map(|f| (w, f))
        });
        let Some((w, f)) = found else {
            return self.say(if self.review.loaded { "Everything is reviewed" } else { "Still looking for work to review…" });
        };
        let b = self.review.works[w].branch.clone();
        self.review.open.insert(b);
        self.review_rows();
        self.review.list.sel = self.review.rows.iter().position(|r| *r == ReviewRow::File(w, f)).unwrap_or(0);
        let (source, file) = (self.source(&self.review.works[w]), self.review.works[w].files[f].0.clone());
        self.compare(source, file)
    }

    pub(crate) fn add_comment(&mut self) {
        let Some(d) = self.tab().and_then(|t| t.diff()) else { return };
        let Source::Review { branch, .. } = &d.source else { return self.say("Comments belong to work in the Review window") };
        let known = match d.lines.get(d.sel) {
            Some(DiffLine::Note { id, .. }) => self.notes.comments().iter().find(|c| c.id == *id).cloned(),
            _ => None,
        };
        let here =
            d.lines[..(d.sel + 1).min(d.lines.len())].iter().rev().find_map(|l| if let DiffLine::Code(r) = l { Some(*r) } else { None });
        let r = match (here, &known) {
            (Some(r), _) => r,
            (None, Some(_)) => hexcomb_diff::Row { old: Some(0), new: None, change: None },
            _ => return,
        };
        let (old, line, text) = match (r.new, r.old) {
            (Some(n), _) => (false, n, d.data.new.line(n)),
            (None, Some(o)) => (true, o, d.data.old.line(o)),
            _ => return,
        };
        let c = known.unwrap_or_else(|| Comment {
            id: 0,
            branch: branch.clone(),
            path: d.file.path.clone(),
            old,
            line: line as u32 + 1,
            code: text.to_string(),
            row: d.data.papers.as_ref().and_then(|p| if old { &p.old } else { &p.new }.spot(line)).unwrap_or_default(),
            text: String::new(),
            time: self.now(),
            sent: false,
        });
        self.ask_comment(c)
    }
    pub(crate) fn ask_comment(&mut self, c: Comment) {
        let title = if c.id == 0 { "Add a comment" } else { "Change this comment" };
        let note = format!("{}, {}\n{}", c.path, c.at(), c.code.trim());
        self.dialog =
            Some(Dialog::new(title, note, vec![("Save", Then::Comment(c.clone())), ("Cancel", Then::Close)]).field(Field::lines(&c.text)))
    }
    pub(crate) fn save_comment(&mut self, c: Comment) {
        if let Err(e) = self.notes.comment(c) {
            self.say(format!("The comment could not be saved: {e}"))
        }
        for i in 0..self.tabs.len() {
            self.line_up(i)
        }
    }

    pub fn comments_on(&self, branch: &str) -> usize {
        self.notes.comments().iter().filter(|c| c.branch == branch).count()
    }
    pub(crate) fn copy_comments(&mut self) {
        let Some(w) = self.current_work() else { return self.say("Choose some work in the Review window first") };
        let b = self.review.works[w].branch.clone();
        match self.notes.for_agent(&b, false) {
            Some((_, t)) => {
                self.effects.push(Effect::Copy(t));
                let n = self.comments_on(&b);
                self.say(format!("Copied {}. Paste {} to your agent", count(n, "comment"), if n == 1 { "it" } else { "them" }))
            }
            None => self.say(format!("There are no comments on {b} yet")),
        }
    }
    pub(crate) fn clear_comments(&mut self) {
        let Some(w) = self.current_work() else { return self.say("Choose some work in the Review window first") };
        let b = self.review.works[w].branch.clone();
        let n = self.comments_on(&b);
        if n == 0 {
            return self.say(format!("There are no comments on {b}"));
        }
        self.dialog = Some(
            Dialog::new(
                format!("Remove {} on {b}?", count(n, "comment")),
                "They can't be brought back.",
                vec![("Remove", Then::ClearComments(b)), ("Cancel", Then::Close)],
            )
            .careful(),
        )
    }

    /// Starts merging the chosen work. First it only checks what would happen.
    pub(crate) fn merge_work(&mut self) {
        let Some(w) = self.current_work() else { return self.say("Choose some work in the Review window first") };
        let w = &self.review.works[w];
        let Some(into) = self.review.into.clone() else { return self.say("There is no main branch to merge into") };
        if w.branch == into {
            return self.say(format!("This is {into} itself. Choose the work you want to merge into it"));
        }
        let (Some(tip), true) = (w.tip, w.commits > 0) else {
            let t = if w.loose > 0 {
                format!("{} has nothing committed yet, so there is nothing to merge", w.branch)
            } else {
                format!("{} has nothing new to merge", w.branch)
            };
            return self.say(t);
        };
        let Some((folder, onto)) = self.review.works.iter().find(|h| h.branch == into).and_then(|h| Some((h.folder.clone()?, h.tip?)))
        else {
            return self.say(format!("{into} isn't checked out in any folder, so nothing can be merged into it"));
        };
        let act = Act::CheckMerge { branch: w.branch.clone(), tip, into, folder, onto, loose: w.loose, left: self.work_todo(w).1 };
        self.act(act)
    }
    pub(crate) fn merge_checked(&mut self, act: Act, conflicts: Vec<String>) {
        self.end(crate::Doing::Act);
        let Act::CheckMerge { branch, into, folder, loose, left, .. } = act else { return };
        if !conflicts.is_empty() {
            let list = conflicts.iter().take(8).map(|c| format!("  {c}")).collect::<Vec<_>>().join("\n");
            let more = if conflicts.len() > 8 { format!("\n  and {} more", conflicts.len() - 8) } else { String::new() };
            let title = format!("{branch} conflicts with {into}");
            let what = format!("Both sides changed the same lines in:\n\n{list}{more}\n\nNothing is changed yet.");
            if self.repo.as_ref().is_none_or(|r| r.root() != folder) {
                let t = format!("{what} {into} is checked out in {}. Open Hexcomb there to resolve them.", folder.display());
                self.dialog = Some(Dialog::new(title, t, vec![("OK", Then::Close)]));
                return;
            }
            let mut body = format!("{what} You can resolve them here one by one, and cancel at any time.");
            if left > 0 {
                body += &format!("\n\n{} not reviewed yet.", are(left, "change"))
            }
            if loose > 0 {
                body += &format!("\n{} not committed there, and will not be merged.", are(loose, "file"))
            }
            let go = Then::Do(Act::Merge { branch, into, folder, stop: true });
            let d = Dialog::new(title, body, vec![("Merge and Resolve", go), ("Cancel", Then::Close)]);
            self.dialog = Some(if left > 0 || loose > 0 { d.careful() } else { d });
            return;
        }
        let mut body = "There are no conflicts.".to_string();
        if left > 0 {
            body += &format!("\n{} not reviewed yet.", are(left, "change"))
        }
        if loose > 0 {
            body += &format!("\n{} not committed there, and will not be merged.", are(loose, "file"))
        }
        let d = Dialog::new(
            format!("Merge {branch} into {into}?"),
            body,
            vec![("Merge", Then::Do(Act::Merge { branch, into, folder, stop: false })), ("Cancel", Then::Close)],
        );
        self.dialog = Some(if left > 0 || loose > 0 { d.careful() } else { d })
    }
}

pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
fn are(n: usize, what: &str) -> String {
    format!("{} {}", count(n, what), if n == 1 { "is" } else { "are" })
}
