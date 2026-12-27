//! Bringing two versions of the same work together: files with conflicts, the merge window, and finishing or cancelling.
use crate::{
    App, Area, Body, Dialog, Field, Pane, Tab, Then, count,
    jobs::{Act, Job, Ready},
    keys::Cmd,
};
use hexcomb_diff::{From, How, Merge, Row3, Side, Take, start};
use hexcomb_git::{Kind, Stage, Stages, Status, Unfinished, What};
use hexcomb_text::{Colours, Text, clean};
use std::path::PathBuf;

/// The merge window for one file: ours on the left, theirs on the right, and the result in the middle.
pub struct MergeView {
    pub stages: Stages,
    pub merge: Merge,
    pub ready: bool,
    pub lines: Vec<MergeLine>,
    pub sel: usize,
    /// Everything in one column, for a narrow window.
    pub narrow: bool,
    /// Colours for the version before, ours and theirs.
    pub colours: [Colours; 3],
    /// What the two sides are called.
    pub names: [String; 2],
    mode: u32,
    done: Vec<(usize, Take)>,
    undone: Vec<(usize, Take)>,
}

/// One line of the merge window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeLine {
    /// The three versions next to each other, or only the result in one column.
    Row(Row3),
    /// In one column: the start of what a side has in an undecided part, and then its lines.
    Head {
        chunk: usize,
        side: Side,
    },
    Of {
        chunk: usize,
        side: Side,
        line: usize,
    },
    /// In one column: what was decided for a part.
    Decided {
        chunk: usize,
    },
}

impl MergeLine {
    pub fn chunk(&self) -> Option<usize> {
        match self {
            MergeLine::Row(r) => r.chunk,
            MergeLine::Head { chunk, .. } | MergeLine::Of { chunk, .. } | MergeLine::Decided { chunk } => Some(*chunk),
        }
    }
}

impl MergeView {
    /// The part under the cursor.
    pub fn chunk(&self) -> Option<usize> {
        self.lines.get(self.sel).and_then(MergeLine::chunk)
    }
    /// The first line of a part.
    pub fn start(&self, chunk: usize) -> Option<usize> {
        self.lines.iter().position(|l| l.chunk() == Some(chunk))
    }
    /// The user has decided something that isn't saved.
    pub fn dirty(&self) -> bool {
        !self.done.is_empty()
    }
    /// The text of a line of the result.
    pub fn text(&self, chunk: Option<usize>, from: From) -> &str {
        match from {
            From::Base(l) => self.merge.base.line(l),
            From::Ours(l) => self.merge.ours.line(l),
            From::Theirs(l) => self.merge.theirs.line(l),
            From::Own(l) => match chunk.map(|c| &self.merge.takes[c]) {
                Some(Take::Own(t)) => t.line(l),
                _ => "",
            },
        }
    }
    /// What stands on a line, for searching and copying.
    pub(crate) fn words(&self, i: usize) -> Vec<&str> {
        match self.lines.get(i) {
            Some(MergeLine::Row(r)) => (r.out.map(|o| self.text(r.chunk, o)).into_iter())
                .chain(r.ours.map(|l| self.merge.ours.line(l)))
                .chain(r.theirs.map(|l| self.merge.theirs.line(l)))
                .collect(),
            Some(MergeLine::Of { side, line, .. }) => vec![self.merge.side(*side).line(*line)],
            _ => vec![],
        }
    }

    /// Works out the lines again after a decision, or when the window becomes narrow or wide.
    pub(crate) fn line_up(&mut self) {
        let at = self.chunk();
        self.lines.clear();
        if !self.narrow {
            self.lines.extend(self.merge.rows().into_iter().map(MergeLine::Row))
        } else {
            let mut last = None;
            for r in self.merge.rows() {
                let Some(chunk) = r.chunk else {
                    self.lines.push(MergeLine::Row(r));
                    continue;
                };
                let undecided = self.merge.takes[chunk] == Take::Open;
                if last != Some(chunk) {
                    last = Some(chunk);
                    if undecided {
                        for side in [Side::Ours, Side::Theirs] {
                            self.lines.push(MergeLine::Head { chunk, side });
                            self.lines.extend(self.merge.lines_of(chunk, side).map(|line| MergeLine::Of { chunk, side, line }))
                        }
                    } else if self.merge.chunks[chunk].how == How::Conflict || r.out.is_none() {
                        self.lines.push(MergeLine::Decided { chunk })
                    }
                }
                if !undecided && r.out.is_some() {
                    self.lines.push(MergeLine::Row(Row3 { ours: None, theirs: None, ..r }))
                }
            }
        }
        self.sel = at.and_then(|c| self.start(c)).unwrap_or(self.sel).min(self.lines.len().saturating_sub(1))
    }

    /// The next part that still needs a decision, looking round from the cursor.
    fn next_open(&self) -> Option<usize> {
        let n = self.merge.takes.len();
        let from = match self.chunk() {
            Some(c) => c + 1,
            None => self.lines[..self.sel.min(self.lines.len())].iter().rev().find_map(MergeLine::chunk).map_or(0, |c| c + 1),
        };
        (0..n).map(|k| (from + k) % n).find(|c| self.merge.takes[*c] == Take::Open)
    }
}

/// The mode of a file after a merge: whoever changed it wins.
fn mode(s: &Stages) -> u32 {
    let of = |s: Stage| s.map(|v| v.0);
    match (of(s.base), of(s.ours), of(s.theirs)) {
        (b, Some(o), Some(t)) if b == Some(o) => t,
        (_, Some(o), _) => o,
        (_, _, Some(t)) => t,
        _ => 0o100644,
    }
}

fn is_text(s: Stage) -> bool {
    matches!(s, Some((0o100644 | 0o100755, _)))
}

fn name(path: &str) -> String {
    clean(path.rsplit('/').next().unwrap_or(path))
}

impl Tab {
    pub fn merge(&self) -> Option<&MergeView> {
        match &self.body {
            Body::Merge(m) => Some(m),
            _ => None,
        }
    }
}

/// What Hexcomb remembers while a merge, a rebase or the like waits for the user.
#[derive(Default)]
pub struct Merging {
    /// What Git has started and not finished.
    pub unfinished: Option<Unfinished>,
    /// Files whose conflicts were resolved here since the merge began.
    resolved: Vec<String>,
    /// Go to the next conflict as soon as Git's new state is known: one without these, which were just resolved.
    pub(crate) go_on: Option<Vec<(String, Option<Stages>)>>,
    /// The user knows that a merge is waiting.
    told: bool,
}

impl Merging {
    pub(crate) fn what(&self) -> Option<What> {
        self.unfinished.as_ref().map(|u| u.what)
    }
    /// Git did what the user decided. An empty answer means that more is waiting.
    pub(crate) fn decided(&mut self, a: &Act, answer: &str) {
        match a {
            Act::Resolve { path, stages, .. } => {
                self.resolved.push(path.clone());
                self.go_on = Some(vec![(path.clone(), Some(*stages))])
            }
            Act::Take { files, .. } => {
                self.resolved.extend(files.iter().map(|f| f.0.clone()));
                self.go_on = Some(files.iter().map(|f| (f.0.clone(), Some(f.1))).collect())
            }
            // A merge that went through leaves nothing to go on with.
            _ => {
                self.resolved.clear();
                self.go_on = answer.is_empty().then(Vec::new)
            }
        }
    }
}

impl App {
    pub fn conflicts(&self) -> impl Iterator<Item = &Status> {
        self.commit.status.iter().filter(|s| s.kind == Kind::Conflict)
    }
    pub(crate) fn merge_mut(&mut self) -> Option<&mut MergeView> {
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::Merge(m)) => Some(m),
            _ => None,
        }
    }
    /// What the two sides are called: the branches, where Git knows them.
    fn sides(&self) -> [String; 2] {
        let ours =
            self.log.head.branch.clone().filter(|_| self.merging.what() == Some(What::Merge)).unwrap_or_else(|| "the current state".into());
        [clean(&ours), self.merging.unfinished.as_ref().map_or("the other side".into(), |u| clean(&u.theirs))]
    }
    /// Where copies go before something is overwritten.
    pub(crate) fn safe_place(&self, kind: &str) -> Option<PathBuf> {
        let now = chrono::Local::now().format("%Y-%m-%d %H.%M.%S").to_string();
        let all = self.state.as_ref()?.join(kind);
        // Two steps can happen in the same second, and the second one must not land on the first.
        (1..).map(|n| all.join(if n == 1 { now.clone() } else { format!("{now} ({n})") })).find(|p| !p.exists())
    }

    /// Goes to the next file with conflicts. When there are none left, offers to finish.
    pub(crate) fn resolve_next(&mut self) {
        let here = self.tab().filter(|t| t.merge().is_some()).map(|t| t.path.clone());
        let all: Vec<String> = self.conflicts().map(|s| s.path.clone()).collect();
        let at = here.and_then(|h| all.iter().position(|p| *p == h)).map_or(0, |i| i + 1);
        match all.get(at % all.len().max(1)) {
            Some(p) => self.open_conflict(&p.clone()),
            None if self.merging.what() == Some(What::Merge) => self.ask_finish(),
            None => self.say(match self.merging.what() {
                Some(What::Rebase) => "Nothing is left to resolve. Go on with “git rebase --continue” in a terminal",
                Some(_) => "Nothing is left to resolve. Commit when you are ready",
                None => "There are no conflicts to resolve",
            }),
        }
    }

    /// Opens a file with conflicts. Where there are no lines to choose between, asks which version to keep.
    pub(crate) fn open_conflict(&mut self, path: &str) {
        let Some(s) = self.conflicts().find(|s| s.path == path).cloned() else { return };
        let stages = s.stages.unwrap_or_default();
        if !is_text(stages.ours) || !is_text(stages.theirs) {
            return self.ask_whole(path, stages, None);
        }
        if let Some(i) = self.tabs.iter().position(|t| t.path == path && t.merge().is_some_and(|m| m.stages == stages)) {
            self.tab = i
        } else {
            let v = MergeView {
                stages,
                merge: Merge::default(),
                ready: false,
                lines: vec![],
                sel: 0,
                narrow: false,
                colours: Default::default(),
                names: self.sides(),
                mode: mode(&stages),
                done: vec![],
                undone: vec![],
            };
            self.add_tab(path, format!("{} · merge", name(path)), Body::Merge(Box::new(v)));
            self.jobs.push(Job::Merge { path: path.into(), stages })
        }
        self.go(Pane::Editor);
        // Three columns need all the room there is.
        self.windows.max = Some(Area::Editor)
    }

    fn ask_whole(&mut self, path: &str, s: Stages, why: Option<String>) {
        let [ours, theirs] = self.sides();
        let act = |v: Stage| Then::Do(Act::Take { files: vec![(path.to_string(), s, v)], keep: self.safe_place("rolled-back") });
        let (title, body, buttons) = match (s.ours, s.theirs) {
            (Some(_), Some(_)) => (
                format!("Which version of {}?", name(path)),
                format!("{path}\n\n{}", why.unwrap_or_else(|| "This isn't a text file, so only one whole version can stay.".into())),
                vec![("Take Yours", act(s.ours)), ("Take Theirs", act(s.theirs)), ("Cancel", Then::Close)],
            ),
            (None, None) => (
                format!("{} is gone", name(path)),
                format!("{path}\n\nBoth sides removed this file or moved it somewhere else."),
                vec![("Remove It", act(None)), ("Cancel", Then::Close)],
            ),
            (o, t) => {
                let (kept, gone) = if o.is_some() { (&ours, &theirs) } else { (&theirs, &ours) };
                let what = if s.base.is_some() {
                    format!("{gone} deleted this file, and {kept} changed it.")
                } else {
                    format!("Only {kept} has this file.")
                };
                (
                    format!("Keep {}?", name(path)),
                    format!("{path}\n\n{what}"),
                    vec![("Keep It", act(o.or(t))), ("Delete It", act(None)), ("Cancel", Then::Close)],
                )
            }
        };
        self.dialog = Some(Dialog::new(title, body, buttons).careful())
    }

    /// The three versions of a file have been read.
    pub(crate) fn merge_came(&mut self, path: String, stages: Stages, r: Result<Ready, String>) {
        let Some(i) = self.tabs.iter().position(|t| t.path == path && t.merge().is_some_and(|m| m.stages == stages && !m.ready)) else {
            return;
        };
        let r = match r {
            Ok(r) => r,
            Err(why) => {
                self.drop_tab(i);
                return self.ask_whole(&path, stages, Some(why));
            }
        };
        let one = self.unified;
        let id = self.tabs[i].id;
        let Body::Merge(m) = &mut self.tabs[i].body else { return };
        (m.merge, m.ready, m.narrow) = (r.merge, true, one);
        m.line_up();
        m.sel = m.next_open().or((!m.merge.chunks.is_empty()).then_some(0)).and_then(|c| m.start(c)).unwrap_or(0);
        if i == self.tab {
            self.centre()
        }
        if r.settled {
            self.dialog = Some(Dialog::new(
                format!("{} may be resolved already", name(&path)),
                "The file has no conflict marks left. Perhaps you or an agent resolved it outside Hexcomb.",
                vec![("Use It as It Is", Then::Do(Act::Stage { paths: vec![path], on: true })), ("Start Over Here", Then::Close)],
            ))
        } else if self.tabs[i].merge().is_some_and(|m| m.merge.open() == 0) {
            self.ask_save(id)
        }
    }
    pub(crate) fn merge_painted(&mut self, path: &str, stages: Stages, colours: [Colours; 3]) {
        for t in &mut self.tabs {
            if let Body::Merge(m) = &mut t.body
                && t.path == path
                && m.stages == stages
            {
                m.colours = colours.clone()
            }
        }
    }

    /// Uses one column when three would be too narrow to read. The interface knows how wide the window is.
    pub fn fit_merge(&mut self, width: usize) {
        let narrow = self.unified || width < 96;
        if let Some(m) = self.merge_mut().filter(|m| m.ready && m.narrow != narrow) {
            m.narrow = narrow;
            m.line_up();
            self.centre()
        }
    }

    // ---- Deciding -----------------------------------------------------------------------------------------------
    /// What to take for the part under the cursor. Asking for the same thing again takes the decision back.
    pub(crate) fn decide_here(&mut self, c: Cmd) {
        let Some(m) = self.tab().and_then(Tab::merge).filter(|m| m.ready) else { return };
        let Some(chunk) = m.chunk() else {
            return self.say(format!("Move to a difference first, with {}", self.key_for(Cmd::NextDiff)));
        };
        let take = match (c, &m.merge.takes[chunk]) {
            (Cmd::TakeYours, _) => Take::One(Side::Ours),
            (Cmd::TakeTheirs, _) => Take::One(Side::Theirs),
            (_, Take::Both(Side::Ours)) => Take::Both(Side::Theirs),
            (_, Take::Both(Side::Theirs)) => Take::Open,
            _ => Take::Both(Side::Ours),
        };
        self.decide(chunk, take)
    }
    pub(crate) fn decide(&mut self, chunk: usize, take: Take) {
        let id = self.tab().map_or(0, |t| t.id);
        let Some(m) = self.merge_mut().filter(|m| m.ready) else { return };
        let (Some(c), Some(was)) = (m.merge.chunks.get(chunk).cloned(), m.merge.takes.get(chunk).cloned()) else { return };
        let new = if take == was || take == Take::Open { start(c.how) } else { take };
        if new == was {
            return;
        }
        m.merge.takes[chunk] = new.clone();
        m.done.push((chunk, was.clone()));
        m.undone.clear();
        m.sel = m.start(chunk).unwrap_or(m.sel);
        m.line_up();
        // One decision leads to the next, until the last one.
        if was == Take::Open {
            match m.next_open().and_then(|c| m.start(c)) {
                Some(s) => m.sel = s,
                None => self.ask_save(id),
            }
        }
        self.centre()
    }
    pub(crate) fn take_back(&mut self, back: bool) {
        let Some(m) = self.merge_mut() else { return };
        let Some((chunk, take)) = (if back { m.done.pop() } else { m.undone.pop() }) else { return };
        let was = std::mem::replace(&mut m.merge.takes[chunk], take);
        if back {
            m.undone.push((chunk, was))
        } else {
            m.done.push((chunk, was))
        }
        m.line_up();
        m.sel = m.start(chunk).unwrap_or(m.sel);
        self.centre()
    }

    /// Lets the user write a part, starting from what is there now, or from both versions if nothing is decided.
    pub(crate) fn write_part(&mut self) {
        let Some(t) = self.tab() else { return };
        let Some(m) = t.merge().filter(|m| m.ready) else { return };
        let Some(chunk) = m.chunk() else {
            return self.say(format!("Move to a difference first, with {}", self.key_for(Cmd::NextDiff)));
        };
        let text = if m.merge.takes[chunk] == Take::Open { Side::Ours.join(&m.merge, chunk) } else { m.merge.part(chunk) };
        let text = text.strip_suffix('\n').unwrap_or(&text);
        self.dialog = Some(
            Dialog::new("Write this part yourself", "", vec![("Use This", Then::OwnPart { tab: t.id, chunk }), ("Cancel", Then::Close)])
                .field(Field::code(text.strip_suffix('\r').unwrap_or(text))),
        )
    }
    pub(crate) fn wrote_part(&mut self, tab: u64, chunk: usize, typed: String) {
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else { return };
        self.tab = i;
        let Some(m) = self.merge_mut() else { return };
        let ends = if m.merge.ours.raw().contains("\r\n") { "\r\n" } else { "\n" };
        let mut t = typed.replace("\r\n", "\n").replace('\n', ends);
        // The last line of a file may have no line break, and then neither has this one.
        let open_ended = |s: Side| m.merge.lines_of(chunk, s).end == m.merge.side(s).lines() && !m.merge.side(s).raw().ends_with('\n');
        if !t.is_empty() && !t.ends_with('\n') && !(open_ended(Side::Ours) && open_ended(Side::Theirs)) {
            t.push_str(ends)
        }
        self.decide(chunk, Take::Own(Text::new(t)))
    }

    pub(crate) fn next_part(&mut self, down: bool) {
        let Some(m) = self.merge_mut().filter(|m| m.ready) else { return };
        let n = m.merge.chunks.len();
        let past = m.lines[..m.sel.min(m.lines.len())].iter().rev().find_map(MergeLine::chunk);
        let next = match (m.chunk(), down) {
            (Some(c), true) => c + 1,
            (Some(c), false) if m.start(c).is_some_and(|s| s < m.sel) => c,
            (Some(c), false) => c.wrapping_sub(1),
            (None, true) => past.map_or(0, |p| p + 1),
            (None, false) => past.unwrap_or(n),
        };
        match (next < n).then(|| m.start(next)).flatten() {
            Some(s) => {
                m.sel = s;
                self.centre()
            }
            None => self.say(if down { "That was the last difference" } else { "That was the first difference" }),
        }
    }
    /// Goes to the next conflict without a decision, here or in the next file.
    pub(crate) fn next_conflict(&mut self) {
        let Some(m) = self.merge_mut().filter(|m| m.ready) else { return };
        match m.next_open().and_then(|c| m.start(c)) {
            Some(s) => {
                m.sel = s;
                self.centre()
            }
            None => {
                let k = self.key_for(Cmd::Save);
                self.say(format!("Every conflict in this file has an answer. {k} saves the result"))
            }
        }
    }

    // ---- Saving, finishing and cancelling -----------------------------------------------------------------------
    fn ask_save(&mut self, id: u64) {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { return };
        let k = self.key_for(Cmd::Save);
        self.dialog = Some(Dialog::new(
            format!("Every conflict in {} has an answer", name(&t.path)),
            format!("Save the result now, or look it over first and save it with {k}."),
            vec![("Save the Result", Then::SaveMerge(id)), ("Look It Over", Then::Close)],
        ))
    }
    pub(crate) fn save_merge(&mut self, id: u64) {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { return };
        let Some(m) = t.merge().filter(|m| m.ready) else { return };
        match m.merge.result() {
            Some(text) => {
                let act = Act::Resolve { path: t.path.clone(), stages: m.stages, mode: m.mode, text, keep: self.safe_place("rolled-back") };
                self.act(act)
            }
            None => {
                let n = m.merge.open();
                self.next_conflict();
                self.say(format!("{} still {} an answer", count(n, "conflict"), if n == 1 { "needs" } else { "need" }))
            }
        }
    }

    /// Takes one side for whole files: the one in the merge window, or those selected in the Commit window.
    pub(crate) fn take_files(&mut self, side: Side) {
        let paths: Vec<String> = match self.tab().filter(|t| t.merge().is_some() && self.focus == Pane::Editor) {
            Some(t) => vec![t.path.clone()],
            None => self
                .commit
                .rows
                .get(self.commit.list.sel)
                .map(|r| r.files.iter().map(|f| self.commit.status[*f].path.clone()).collect())
                .unwrap_or_default(),
        };
        let files: Vec<_> = self
            .conflicts()
            .filter(|s| paths.contains(&s.path))
            .map(|s| {
                let v = s.stages.unwrap_or_default();
                (s.path.clone(), v, if side == Side::Ours { v.ours } else { v.theirs })
            })
            .collect();
        if files.is_empty() {
            return self.say("Choose a file with conflicts in the Commit window first");
        }
        self.act(Act::Take { files, keep: self.safe_place("rolled-back") })
    }

    pub(crate) fn ask_finish(&mut self) {
        let left = self.conflicts().count();
        if left > 0 {
            self.say(format!("{} still {} conflicts", count(left, "file"), if left == 1 { "has" } else { "have" }));
            return self.resolve_next();
        }
        let [into, from] = self.sides();
        self.dialog = Some(Dialog::new(
            "All conflicts are resolved",
            format!(
                "Finish merging {from} into {into}?\n\nUntil then, you can still look at the changes in the Commit window, or cancel the merge."
            ),
            vec![("Finish the Merge", Then::Do(Act::FinishMerge { from, into })), ("Not Yet", Then::Close)],
        ))
    }
    pub(crate) fn ask_cancel_merge(&mut self) {
        let [into, from] = self.sides();
        let paths: Vec<String> = self.merging.resolved.clone();
        let lost = if paths.is_empty() {
            String::new()
        } else {
            format!(" Hexcomb keeps copies of the {} you resolved.", count(paths.len(), "file"))
        };
        self.dialog = Some(
            Dialog::new(
                format!("Cancel merging {from}?"),
                format!("{into} goes back to how it was before the merge.{lost}"),
                vec![
                    ("Cancel the Merge", Then::Do(Act::CancelMerge { paths, keep: self.safe_place("rolled-back") })),
                    ("Go On Merging", Then::Close),
                ],
            )
            .careful(),
        )
    }

    /// Follows up on decisions once Git's new state is known: the next file, or the end of the merge.
    pub(crate) fn follow_conflicts(&mut self) {
        let left: Vec<(String, Option<Stages>)> = self.conflicts().map(|s| (s.path.clone(), s.stages)).collect();
        // A conflict that ended, here or elsewhere, needs no window any more.
        let ended = |t: &Tab| t.merge().is_some_and(|m| !left.iter().any(|(p, s)| *p == t.path && *s == Some(m.stages)));
        while let Some(i) = self.tabs.iter().position(ended) {
            self.drop_tab(i);
            if self.windows.max == Some(Area::Editor) && !self.tabs.iter().any(|t| t.merge().is_some()) {
                self.windows.max = None
            }
        }
        if left.is_empty() {
            self.merging.told = false
        }
        if let Some(over) = self.merging.go_on.take() {
            // An answer to an older question can still arrive. It knows nothing of the merge, or of what was just resolved.
            let old =
                if over.is_empty() { self.merging.unfinished.is_none() && left.is_empty() } else { over.iter().any(|o| left.contains(o)) };
            if old {
                self.merging.go_on = Some(over);
                return;
            }
            self.merging.told = true;
            match left.first() {
                Some((p, _)) => self.open_conflict(&p.clone()),
                None => self.resolve_next(),
            }
        } else if !left.is_empty() && !std::mem::replace(&mut self.merging.told, true) {
            let what = match self.merging.what() {
                Some(What::Merge) => "A merge is waiting for you",
                Some(What::Rebase) => "A rebase is waiting for you",
                _ => "Some work is waiting for you",
            };
            let n = left.len();
            self.say(format!("{what}: {} with conflicts. Choose Git › Resolve Conflicts", count(n, "file")))
        }
    }
}

trait Join {
    fn join(self, m: &Merge, chunk: usize) -> String;
}
impl Join for Side {
    /// Both versions of a part, one after the other.
    fn join(self, m: &Merge, chunk: usize) -> String {
        let mut m = m.clone();
        m.takes[chunk] = Take::Both(self);
        m.part(chunk)
    }
}
