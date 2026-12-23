//! The Git window: history, branches and filters.
use crate::{
    app::*,
    jobs::{Act, Job, Loaded},
    *,
};
use hexcomb_git::{Commit, Filter, Graph, Id, Ref, RefKind};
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
