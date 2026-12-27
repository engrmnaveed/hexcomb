//! The Git window: history, branches and filters.
use crate::{
    app::*,
    jobs::{Act, Job, Loaded},
    *,
};
use hexcomb_git::{CUT, Commit, Filter, Graph, Id, LONG, NONE as NOWHERE, Ref, RefKind};
use std::rc::Rc;

impl App {
    /// The commit in a row of the log. Only rows that are looked at are ever read.
    pub fn commit_at(&self, i: usize) -> Option<Rc<Commit>> {
        (i < self.log.graph.len()).then(|| self.log.history.id(self.log.graph.row(i))).and_then(|id| self.read_commit(id))
    }
    pub(crate) fn read_commit(&self, id: Id) -> Option<Rc<Commit>> {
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
        self.commit_at(self.log.list.sel)
    }
    pub(crate) fn head_commit(&self) -> Option<Rc<Commit>> {
        self.read_commit(self.log.head.commit?)
    }

    /// The selected commit changed: show its files, asking for them if they are not known yet.
    pub(crate) fn picked(&mut self) {
        self.file_list = List::default();
        self.message_top = 0;
        self.file_rows.clear();
        let Some(c) = self.selected_commit() else { return };
        match self.details.get(&c.id) {
            Some(d) => self.file_rows = tree(d.iter().map(|f| f.path.as_str())),
            None => self.jobs.push(Job::Details { id: c.id, parent: c.parents.first().copied() }),
        }
    }
    pub(crate) fn show_commit(&mut self, id: Id) {
        self.go(Pane::Log);
        if let Some(i) = self.log.history.row(id).and_then(|r| self.log.graph.place(r)) {
            self.log.list.sel = i;
            self.picked()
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
            None if self.selected_commit().is_some_and(|c| !c.parents.is_empty()) => {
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
        if let Some(c) = self.commit_at(from) {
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
            if let Some(i) = self.log.history.row(id).and_then(|r| self.log.graph.place(r)) {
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
        self.picked()
    }
    /// Where the lines of the selected commit lead if their other end is far away: down to a parent, or up to a child.
    pub fn far(&self) -> Vec<(char, Rc<Commit>)> {
        let (g, h, at) = (&self.log.graph, &self.log.history, self.log.list.sel);
        if at >= g.len() {
            return vec![];
        }
        let down = g.parents(h, at).into_iter().find(|p| *p != CUT && *p - at as u32 > LONG).map(|p| ('↓', p));
        // The arrow back up stands in the row above.
        let row = at.checked_sub(1).and_then(|k| g.cells(h, k..at).pop()).unwrap_or_default();
        let up = row.iter().find(|c| c.ch == '↑' && c.to != NOWHERE).map(|c| ('↑', c.to));
        [down, up].into_iter().flatten().filter_map(|(ch, i)| Some((ch, self.commit_at(i as usize)?))).collect()
    }

    pub(crate) fn branch_tree(&mut self) {
        self.branch_rows = vec![BranchRow::Head];
        for k in [RefKind::Local, RefKind::Remote, RefKind::Tag] {
            let ids: Vec<usize> = (0..self.log.refs.len()).filter(|&i| self.log.refs[i].kind == k).collect();
            if !ids.is_empty() {
                self.branch_rows.push(BranchRow::Group(k, ids.len()));
                if !self.closed.contains(&(k as u8)) {
                    self.branch_rows.extend(ids.into_iter().map(BranchRow::Branch))
                }
            }
        }
        self.branch_list.sel = self.branch_list.sel.min(self.branch_rows.len() - 1)
    }
    pub fn is_closed(&self, k: RefKind) -> bool {
        self.closed.contains(&(k as u8))
    }

    pub(crate) fn loaded(&mut self, l: Loaded) {
        let was =
            self.log.seek.or_else(|| (self.log.loaded && self.log.list.sel > 0).then(|| self.selected_commit().map(|c| c.id)).flatten());
        let branch = match self.branch_rows.get(self.branch_list.sel) {
            Some(BranchRow::Branch(b)) => Some(self.log.refs[*b].name.clone()),
            _ => None,
        };
        // While the rest of a long history loads again, keep showing the whole of the old one.
        if !l.history.complete && self.log.history.complete && self.log.loaded {
            return;
        }
        self.log.history = l.history;
        self.log.mine = l.mine;
        self.log.refs = l.refs;
        self.log.head = l.head;
        self.log.seen = l.seen;
        self.log.loaded = true;
        self.log.problem = None;
        self.branch_tree();
        if let Some(i) =
            branch.and_then(|b| self.branch_rows.iter().position(|r| matches!(r, BranchRow::Branch(x) if self.log.refs[*x].name == b)))
        {
            self.branch_list.sel = i
        }
        self.log.labels = labels(&self.log.refs, &self.log.history);
        if self.log.filter.is_empty() {
            self.log.graph = l.graph
        } else {
            self.log.whole = Some(l.graph);
            // The search has to run again. Until it answers, nobody knows where the selected commit is.
            self.log.seek = was;
            self.log.graph = Graph::new(&self.log.history, Some(vec![]));
            if self.log.history.complete {
                self.log.busy = true;
                self.jobs.push(Job::Search(self.log.history.clone(), self.log.filter.clone()))
            }
        }
        self.land(was)
    }
    /// Selects a commit after the log changed, or the first one if it is gone.
    pub(crate) fn land(&mut self, id: Option<Id>) {
        let at = id.and_then(|id| self.log.history.row(id)).and_then(|r| self.log.graph.place(r));
        if at.is_some() && self.log.history.complete {
            self.log.seek = None
        }
        self.log.list.sel = at.unwrap_or(0);
        self.picked()
    }

    pub(crate) fn filter(&mut self, f: Filter) {
        let was = self.log.seek.or_else(|| self.selected_commit().map(|c| c.id));
        if f == self.log.filter {
            return;
        }
        self.show_git = true;
        if self.log.filter.is_empty() {
            self.log.whole = Some(std::mem::take(&mut self.log.graph))
        }
        self.log.filter = f;
        self.log.problem = None;
        self.log.busy = !self.log.filter.is_empty();
        if self.log.busy {
            // What fits a new filter is read from the top.
            self.log.seek = None;
            self.log.graph = Graph::new(&self.log.history, Some(vec![]));
            self.jobs.push(Job::Search(self.log.history.clone(), self.log.filter.clone()));
            self.picked()
        } else {
            self.log.graph = self.log.whole.take().unwrap_or_default();
            self.land(was)
        }
        self.focus = Pane::Log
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
