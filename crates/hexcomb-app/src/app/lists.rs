//! The windows with lists: how many rows each has, which one is chosen, and what Enter and the arrows do there.
use super::*;

impl App {
    pub fn rows(&self, p: Pane) -> usize {
        match p {
            Pane::Project => self.tree.len(),
            Pane::Review => self.review.rows.len(),
            Pane::Commit => self.commit.rows.len(),
            Pane::Branches => self.branch_rows.len(),
            Pane::Log => self.log.graph.len(),
            Pane::Files => self.file_rows.len(),
            Pane::Details => self.selected_commit().map_or(0, |c| c.body.lines().count() + 6),
            Pane::Editor => self.tab().map_or(0, Tab::rows),
            Pane::Message => 0,
        }
    }
    pub fn list_of(&self, p: Pane) -> List {
        match p {
            Pane::Project => self.tree_list,
            Pane::Review => self.review.list,
            Pane::Commit => self.commit.list,
            Pane::Branches => self.branch_list,
            Pane::Log => self.log.list,
            Pane::Files => self.file_list,
            Pane::Details => List { sel: self.message_top, ..List::default() },
            Pane::Editor => List { sel: self.tab().filter(|t| t.file().is_none()).map_or(0, Tab::at), ..List::default() },
            Pane::Message => List::default(),
        }
    }
    pub(crate) fn row_text(&self, p: Pane, i: usize) -> String {
        match p {
            Pane::Project => self.tree.get(i).map(|n| n.name.clone()),
            Pane::Files => self.file_rows.get(i).map(|r| r.label.clone()),
            Pane::Commit => self.commit.rows.get(i).map(|r| r.label.clone()),
            Pane::Review => self.review.rows.get(i).map(|r| match r {
                crate::ReviewRow::Work(w) => self.review.works[*w].branch.clone(),
                crate::ReviewRow::File(w, f) => self.review.works[*w].files[*f].0.path.clone(),
            }),
            Pane::Branches => self.branch_rows.get(i).map(|r| match r {
                BranchRow::Branch(b) => self.log.refs[*b].name.clone(),
                _ => String::new(),
            }),
            Pane::Log => {
                (i < self.log.graph.len()).then(|| self.commit_at(i).map(|c| format!("{} {} {}", c.subject, c.author, c.id))).flatten()
            }
            _ => None,
        }
        .unwrap_or_default()
    }
    pub(crate) fn select(&mut self, i: usize) {
        match self.focus {
            Pane::Project => self.tree_list.sel = i,
            Pane::Review => self.review.list.sel = i,
            Pane::Commit => self.commit.list.sel = i,
            Pane::Branches => self.branch_list.sel = i,
            Pane::Log => {
                self.log.list.sel = i;
                self.picked()
            }
            Pane::Files => self.file_list.sel = i,
            Pane::Details => self.message_top = i,
            Pane::Editor => {
                if let Some(d) = self.diff_mut() {
                    d.sel = i;
                    d.bring_caret()
                }
                if let Some(m) = self.merge_mut() {
                    m.sel = i
                }
            }
            Pane::Message => {}
        }
    }
    pub(crate) fn shift(&mut self, by: isize) {
        let n = self.rows(self.focus);
        if n > 0 {
            let at = self.list_of(self.focus).sel as isize;
            self.select(at.saturating_add(by).clamp(0, n as isize - 1) as usize)
        }
    }
    /// Goes to the nearest row that contains the typed letters.
    pub(crate) fn jump(&mut self, from: usize, down: bool) -> bool {
        let (p, n, q) = (self.focus, self.rows(self.focus), self.find.to_lowercase());
        if n == 0 {
            return false;
        }
        let at = self.list_of(p).sel;
        // Each commit has to be read to be searched, so very long logs are searched only so far. The filter covers the rest.
        let far = if p == Pane::Log { 20_000 } else { usize::MAX };
        let hit = (from..n + from)
            .take(far)
            .map(|d| if down { (at + d) % n } else { (at + n * 2 - d) % n })
            .find(|&i| self.row_text(p, i).to_lowercase().contains(&q));
        if let Some(i) = hit {
            self.select(i)
        }
        hit.is_some()
    }
    pub(crate) fn sideways(&mut self, right: bool) {
        match self.focus {
            Pane::Project => self.fold(right),
            Pane::Review => self.open_review(Some(right)),
            Pane::Branches => {
                if let Some(BranchRow::Group(k, _)) = self.branch_rows.get(self.branch_list.sel) {
                    let k = *k as u8;
                    if right {
                        self.closed.remove(&k);
                    } else {
                        self.closed.insert(k);
                    }
                    self.branch_tree()
                }
            }
            Pane::Editor => {
                if let Some(t) = self.tab_mut() {
                    t.side = if right { t.side + 8 } else { t.side.saturating_sub(8) }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn enter(&mut self) {
        match self.focus {
            Pane::Project => {
                if let Some(n) = self.tree.get(self.tree_list.sel) {
                    if n.dir {
                        let open = n.open;
                        self.fold(!open)
                    } else {
                        let p = n.path.clone();
                        self.open_file(&p, None)
                    }
                }
            }
            Pane::Review => self.open_review(None),
            Pane::Commit => self.open_change(),
            Pane::Branches => match self.branch_rows.get(self.branch_list.sel).copied() {
                Some(BranchRow::Branch(b)) => {
                    let t = self.log.refs[b].target;
                    self.show_commit(t)
                }
                Some(BranchRow::Head) => self.run(Cmd::CurrentBranch),
                Some(BranchRow::Group(k, _)) => {
                    let shut = self.closed.contains(&(k as u8));
                    self.sideways(shut)
                }
                None => {}
            },
            Pane::Log => {
                self.go(Pane::Files);
                self.file_list.sel = self.file_rows.iter().position(|r| r.leaf).unwrap_or(0)
            }
            Pane::Files => {
                if let (Some(r), Some(c)) = (self.file_rows.get(self.file_list.sel).filter(|r| r.leaf), self.selected_commit())
                    && let Some(f) = self.details.get(&c.id).and_then(|d| d.get(r.files[0])).cloned()
                {
                    self.compare(Source::Commit { id: c.id }, f)
                }
            }
            Pane::Editor => self.enter_tab(),
            _ => {}
        }
    }
}

/// Files as a tree, with chains of single folders joined, as JetBrains shows them.
pub fn tree<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<TreeRow> {
    pub(crate) fn walk(items: Vec<(Vec<&str>, usize)>, depth: usize, out: &mut Vec<TreeRow>) {
        let mut dirs: BTreeMap<&str, Vec<(Vec<&str>, usize)>> = BTreeMap::new();
        let mut own = vec![];
        for (parts, f) in items {
            if parts.len() > 1 { dirs.entry(parts[0]).or_default().push((parts[1..].to_vec(), f)) } else { own.push((parts[0], f)) }
        }
        for (d, mut kids) in dirs {
            let mut label = d.to_string();
            while kids.iter().all(|k| k.0.len() > 1 && k.0[0] == kids[0].0[0]) {
                label = format!("{label}/{}", kids[0].0[0]);
                for k in &mut kids {
                    k.0.remove(0);
                }
            }
            out.push(TreeRow { label: clean(&label), depth, files: kids.iter().map(|k| k.1).collect(), leaf: false });
            walk(kids, depth + 1, out)
        }
        out.extend(own.into_iter().map(|(n, f)| TreeRow { label: clean(n), depth, files: vec![f], leaf: true }))
    }
    let mut out = vec![];
    walk(paths.enumerate().map(|(i, p)| (p.split('/').collect(), i)).collect(), 0, &mut out);
    out
}

/// Moves the view just enough to keep the selected row in it, and says which rows to draw.
pub fn window(sel: &mut usize, top: &mut usize, rows: usize, h: usize) -> std::ops::Range<usize> {
    *sel = (*sel).min(rows.saturating_sub(1));
    if *sel < *top {
        *top = *sel
    }
    if h > 0 && *sel >= *top + h {
        *top = *sel + 1 - h
    }
    *top = (*top).min(rows.saturating_sub(h));
    *top..(*top + h).min(rows)
}

/// Like `window`, but leaves the view where the mouse wheel put it.
pub fn view(sel: &mut usize, top: &mut usize, loose: &mut Option<usize>, rows: usize, h: usize) -> std::ops::Range<usize> {
    *sel = (*sel).min(rows.saturating_sub(1));
    if *loose != Some(*sel) {
        *loose = None;
        return window(sel, top, rows, h);
    }
    *top = (*top).min(rows.saturating_sub(h));
    *top..(*top + h).min(rows)
}
