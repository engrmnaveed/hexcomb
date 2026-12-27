//! The Git window: history, branches and filters.
use crate::{
    app::*,
    jobs::{Act, Job, Loaded},
    *,
};
use hexcomb_git::{CUT, Commit, FileChange, Filter, Graph, Head, History, Id, LONG, NONE as NOWHERE, Reader, Ref, RefKind, Repo, Track};
use hexcomb_text::clean;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchRow {
    Head,
    Group(RefKind, usize),
    Branch(usize),
}

/// The Git window, and all that it knows: the log, the branches beside it, and the files and the message of the selected commit.
///
/// Its own functions change nothing outside. What they want to know goes into the list of jobs that they are given.
#[derive(Default)]
pub struct LogWindow {
    reader: Option<Reader>,
    /// Commits that were read already.
    commits: RefCell<HashMap<Id, Rc<Commit>>>,
    pub history: Arc<History>,
    pub graph: Graph,
    /// Rows that belong to the branch that is checked out.
    pub mine: Vec<bool>,
    pub refs: Vec<Ref>,
    pub head: Head,
    pub labels: HashMap<usize, Vec<String>>,
    pub list: List,
    pub filter: Filter,
    pub loaded: bool,
    pub busy: bool,
    pub problem: Option<String>,
    pub(crate) seen: u64,
    whole: Option<Graph>,
    pub(crate) seek: Option<Id>,
    /// Where jumps along the lines started, for going back.
    pub(crate) back: Vec<Id>,
    pub branch_rows: Vec<BranchRow>,
    pub branch_list: List,
    /// The groups of branches that are closed.
    closed: HashSet<u8>,
    /// How far each branch is from the one it follows.
    pub tracking: Vec<Track>,
    /// The files that commits changed, as far as somebody asked.
    pub details: HashMap<Id, Vec<FileChange>>,
    /// Those of the selected commit, as a tree.
    pub file_rows: Vec<TreeRow>,
    pub file_list: List,
    pub message_top: usize,
}

impl LogWindow {
    pub(crate) fn new(repo: Option<&Repo>) -> Self {
        LogWindow { reader: repo.map(Repo::reader), ..LogWindow::default() }
    }
    /// The commit in a row of the log. Only rows that are looked at are ever read.
    pub fn commit_at(&self, i: usize) -> Option<Rc<Commit>> {
        (i < self.graph.len()).then(|| self.history.id(self.graph.row(i))).and_then(|id| self.read_commit(id))
    }
    fn read_commit(&self, id: Id) -> Option<Rc<Commit>> {
        let mut c = self.commits.borrow_mut();
        if let Some(c) = c.get(&id) {
            return Some(c.clone());
        }
        if c.len() > 2000 {
            c.clear()
        }
        let n = Rc::new(self.reader.as_ref()?.commit(id).ok()?);
        c.insert(id, n.clone());
        Some(n)
    }
    pub fn selected_commit(&self) -> Option<Rc<Commit>> {
        self.commit_at(self.list.sel)
    }
    pub(crate) fn head_commit(&self) -> Option<Rc<Commit>> {
        self.read_commit(self.head.commit?)
    }
    /// The row of a commit, if it is loaded and fits the filter.
    fn place(&self, id: Id) -> Option<usize> {
        self.history.row(id).and_then(|r| self.graph.place(r))
    }

    /// The selected commit changed: show its files, asking for them if they are not known yet.
    pub(crate) fn picked(&mut self, jobs: &mut Vec<Job>) {
        self.file_list = List::default();
        self.message_top = 0;
        self.file_rows.clear();
        let Some(c) = self.selected_commit() else { return };
        match self.details.get(&c.id) {
            Some(d) => self.file_rows = tree(d.iter().map(|f| f.path.as_str())),
            None => jobs.push(Job::Details { id: c.id, parent: c.parents.first().copied() }),
        }
    }
    /// The files of a commit are known. `first` selects the first one.
    pub(crate) fn details_came(&mut self, id: Id, files: Vec<FileChange>, first: bool) {
        if self.selected_commit().is_some_and(|c| c.id == id) {
            self.file_rows = tree(files.iter().map(|f| f.path.as_str()));
            if first {
                self.first_file()
            }
        }
        if self.details.len() > 300 {
            self.details.clear()
        }
        self.details.insert(id, files);
    }
    pub(crate) fn first_file(&mut self) {
        self.file_list.sel = self.file_rows.iter().position(|r| r.leaf).unwrap_or(0)
    }
    /// The selected file, and the commit that changed it.
    pub(crate) fn selected_file(&self) -> Option<(Id, FileChange)> {
        let r = self.file_rows.get(self.file_list.sel).filter(|r| r.leaf)?;
        let id = self.selected_commit()?.id;
        Some((id, self.details.get(&id)?.get(r.files[0])?.clone()))
    }
    /// Where the lines of the selected commit lead if their other end is far away: down to a parent, or up to a child.
    pub fn far(&self) -> Vec<(char, Rc<Commit>)> {
        let (g, h, at) = (&self.graph, &self.history, self.list.sel);
        if at >= g.len() {
            return vec![];
        }
        let down = g.parents(h, at).into_iter().find(|p| *p != CUT && *p - at as u32 > LONG).map(|p| ('↓', p));
        // The arrow back up stands in the row above.
        let row = at.checked_sub(1).and_then(|k| g.cells(h, k..at).pop()).unwrap_or_default();
        let up = row.iter().find(|c| c.ch == '↑' && c.to != NOWHERE).map(|c| ('↑', c.to));
        [down, up].into_iter().flatten().filter_map(|(ch, i)| Some((ch, self.commit_at(i as usize)?))).collect()
    }

    // ---- Branches -----------------------------------------------------------------------------------------------
    fn branch_tree(&mut self) {
        self.branch_rows = vec![BranchRow::Head];
        for k in [RefKind::Local, RefKind::Remote, RefKind::Tag] {
            let ids: Vec<usize> = (0..self.refs.len()).filter(|&i| self.refs[i].kind == k).collect();
            if !ids.is_empty() {
                self.branch_rows.push(BranchRow::Group(k, ids.len()));
                if !self.is_closed(k) {
                    self.branch_rows.extend(ids.into_iter().map(BranchRow::Branch))
                }
            }
        }
        self.branch_list.sel = self.branch_list.sel.min(self.branch_rows.len() - 1)
    }
    pub fn is_closed(&self, k: RefKind) -> bool {
        self.closed.contains(&(k as u8))
    }
    /// Opens or closes the group of branches that is selected.
    pub(crate) fn fold(&mut self, open: bool) {
        if let Some(BranchRow::Group(k, _)) = self.branch_rows.get(self.branch_list.sel) {
            let k = *k as u8;
            if open {
                self.closed.remove(&k);
            } else {
                self.closed.insert(k);
            }
            self.branch_tree()
        }
    }
    pub(crate) fn selected_branch(&self) -> Option<&Ref> {
        match self.branch_rows.get(self.branch_list.sel)? {
            BranchRow::Branch(b) => Some(&self.refs[*b]),
            _ => None,
        }
    }
    /// How far a branch of this computer is from the one it follows.
    pub fn track(&self, branch: &str) -> Option<&Track> {
        self.tracking.iter().find(|t| t.branch == branch)
    }

    // ---- What comes back ----------------------------------------------------------------------------------------
    pub(crate) fn came(&mut self, l: Loaded, jobs: &mut Vec<Job>) {
        let was = self.seek.or_else(|| (self.loaded && self.list.sel > 0).then(|| self.selected_commit().map(|c| c.id)).flatten());
        let branch = self.selected_branch().map(|b| b.name.clone());
        // While the rest of a long history loads again, keep showing the whole of the old one.
        if !l.history.complete && self.history.complete && self.loaded {
            return;
        }
        self.history = l.history;
        self.mine = l.mine;
        self.refs = l.refs;
        self.head = l.head;
        self.seen = l.seen;
        self.loaded = true;
        self.problem = None;
        self.branch_tree();
        if let Some(i) =
            branch.and_then(|b| self.branch_rows.iter().position(|r| matches!(r, BranchRow::Branch(x) if self.refs[*x].name == b)))
        {
            self.branch_list.sel = i
        }
        self.labels = labels(&self.refs, &self.history);
        if self.filter.is_empty() {
            self.graph = l.graph
        } else {
            self.whole = Some(l.graph);
            // The search has to run again. Until it answers, nobody knows where the selected commit is.
            self.seek = was;
            self.graph = Graph::new(&self.history, Some(vec![]));
            if self.history.complete {
                self.busy = true;
                jobs.push(Job::Search(self.history.clone(), self.filter.clone()))
            }
        }
        self.land(was, jobs)
    }
    /// Selects a commit after the log changed, or the first one if it is gone.
    fn land(&mut self, id: Option<Id>, jobs: &mut Vec<Job>) {
        let at = id.and_then(|id| self.place(id));
        if at.is_some() && self.history.complete {
            self.seek = None
        }
        self.list.sel = at.unwrap_or(0);
        self.picked(jobs)
    }
    /// What fits a filter. An answer for one that was changed since counts for nothing.
    pub(crate) fn found(&mut self, f: Filter, r: Result<Graph, String>, jobs: &mut Vec<Job>) {
        if f != self.filter {
            return;
        }
        self.busy = false;
        match r {
            Ok(g) => {
                self.graph = g;
                // The rest of a long history can still bring the commit that is looked for.
                let was = self.seek;
                if self.history.complete {
                    self.seek = None
                }
                self.land(was, jobs)
            }
            Err(e) => self.problem = Some(clean(&e)),
        }
    }
    /// Shows only what fits, or everything again. Returns whether that is anything new.
    fn set_filter(&mut self, f: Filter, jobs: &mut Vec<Job>) -> bool {
        let was = self.seek.or_else(|| self.selected_commit().map(|c| c.id));
        if f == self.filter {
            return false;
        }
        if self.filter.is_empty() {
            self.whole = Some(std::mem::take(&mut self.graph))
        }
        self.filter = f;
        self.problem = None;
        self.busy = !self.filter.is_empty();
        if self.busy {
            // What fits a new filter is read from the top.
            self.seek = None;
            self.graph = Graph::new(&self.history, Some(vec![]));
            jobs.push(Job::Search(self.history.clone(), self.filter.clone()));
            self.picked(jobs)
        } else {
            self.graph = self.whole.take().unwrap_or_default();
            self.land(was, jobs)
        }
        true
    }
}

impl App {
    pub(crate) fn show_commit(&mut self, id: Id) {
        self.go(Pane::Log);
        if let Some(i) = self.log.place(id) {
            self.log.list.sel = i;
            self.log.picked(&mut self.jobs)
        } else if !self.log.filter.is_empty() {
            self.log.seek = Some(id);
            self.filter(Filter::default())
        } else if !self.log.history.complete {
            self.log.seek = Some(id);
            self.say("Still loading history…")
        }
    }
    // ---- Along the lines of the graph ---------------------------------------------------------------------------
    /// Goes to the commit that this one was made from. A merge has a second one: the end of the branch it brought in.
    pub(crate) fn go_to_parent(&mut self, n: usize) {
        self.focus = Pane::Log;
        let at = self.log.list.sel;
        if at >= self.log.graph.len() {
            return;
        }
        match self.log.graph.parents(&self.log.history, at).get(n) {
            Some(p) => self.along(at, *p),
            None if n > 0 => self.say("This commit isn't a merge"),
            None if self.log.selected_commit().is_some_and(|c| !c.parents.is_empty()) => {
                self.say("The commit before this one isn't in the filtered list")
            }
            None => self.say("This is where the history starts"),
        }
    }
    /// Goes to the nearest commit that was made from this one.
    pub(crate) fn go_to_child(&mut self) {
        self.focus = Pane::Log;
        let at = self.log.list.sel;
        match self.log.graph.child(&self.log.history, at) {
            Some(c) => self.along(at, c as u32),
            None => self.say("Nothing newer was made from this commit"),
        }
    }
    /// Goes from one end of a line to the other, and remembers where that was.
    pub(crate) fn along(&mut self, from: usize, to: u32) {
        if to == CUT {
            let why = if self.log.history.complete { "That commit isn't in this copy of the project" } else { "Still loading history…" };
            return self.say(why);
        }
        if let Some(c) = self.log.commit_at(from) {
            self.log.back.push(c.id);
            // Nobody goes back further than this.
            if self.log.back.len() > 100 {
                self.log.back.remove(0);
            }
        }
        self.land_on(to as usize)
    }
    pub(crate) fn jump_back(&mut self) {
        self.focus = Pane::Log;
        while let Some(id) = self.log.back.pop() {
            // A filter may have taken it out of the list since.
            if let Some(i) = self.log.place(id) {
                return self.land_on(i);
            }
        }
        self.say("There is no jump to go back to")
    }
    /// Selects a commit that may be far away, with some of what is around it in view.
    fn land_on(&mut self, i: usize) {
        self.find.clear();
        let page = self.page(Pane::Log);
        let l = &mut self.log.list;
        (l.sel, l.loose) = (i, None);
        if i < l.top || i >= l.top + page {
            l.top = i.saturating_sub(page / 3)
        }
        self.log.picked(&mut self.jobs)
    }

    pub(crate) fn filter(&mut self, f: Filter) {
        if self.log.set_filter(f, &mut self.jobs) {
            self.windows.show_git = true;
            self.focus = Pane::Log
        }
    }

    pub(crate) fn switch(&mut self, r: &Ref) {
        if r.kind == RefKind::Tag {
            return self.say("This is a tag. Create a branch from its commit to work on it");
        }
        let local = r.name.split_once('/').map_or("", |n| n.1);
        let known = |n: &str| self.log.refs.iter().any(|x| x.kind == RefKind::Local && x.name == n);
        let (name, remote) = if r.kind == RefKind::Remote {
            if known(local) { (local.to_string(), false) } else { (r.name.clone(), true) }
        } else {
            (r.name.clone(), false)
        };
        if self.log.head.branch.as_deref() == Some(&name) {
            return self.say(format!("You are already on {name}"));
        }
        if self.tabs.iter().any(Tab::dirty) {
            return self.say("Save or close your edited files first");
        }
        self.act(Act::Switch { name, remote })
    }
    pub(crate) fn merge_ref(&mut self, r: &Ref) {
        let (Some(into), Some(onto)) = (self.log.head.branch.clone(), self.log.head.commit) else {
            return self.say("No branch is checked out, so there is nothing to merge into");
        };
        if r.name == into {
            return self.say("That is the branch you are on");
        }
        self.act(Act::CheckMerge { branch: r.name.clone(), tip: r.target, into, folder: self.root.clone(), onto, loose: 0, left: 0 })
    }
}

/// The names shown next to commits. A branch and its remote twin share one label, as in "origin & main".
fn labels(refs: &[Ref], h: &History) -> HashMap<usize, Vec<String>> {
    let mut at: HashMap<usize, Vec<&Ref>> = HashMap::new();
    for r in refs {
        if let Some(i) = h.row(r.target) {
            at.entry(i).or_default().push(r)
        }
    }
    at.into_iter()
        .map(|(i, here)| {
            let twin = |r: &Ref| here.iter().find(|x| x.kind == RefKind::Remote && x.name.split_once('/').is_some_and(|n| n.1 == r.name));
            let mut out = vec![];
            for r in &here {
                match r.kind {
                    RefKind::Local => out.push(match twin(r) {
                        Some(t) => format!("{} & {}", t.name.split_once('/').unwrap().0, r.name),
                        None => r.name.clone(),
                    }),
                    RefKind::Remote
                        if here.iter().any(|x| x.kind == RefKind::Local && r.name.split_once('/').is_some_and(|n| n.1 == x.name)) => {}
                    _ => out.push(r.name.clone()),
                }
            }
            (i, out.iter().map(|n| clean(n)).collect())
        })
        .collect()
}
