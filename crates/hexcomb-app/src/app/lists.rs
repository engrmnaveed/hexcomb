//! The windows with lists: how many rows each has, which one is chosen, and what Enter and the arrows do there.
use super::*;

impl App {
    pub fn rows(&self, p: Pane) -> usize {
        match p {
            Pane::Project => self.project.tree.len(),
            Pane::Review => self.review.rows.len(),
            Pane::Commit => self.commit.rows.len(),
            Pane::Branches => self.log.branch_rows.len(),
            Pane::Log => self.log.graph.len(),
            Pane::Files => self.log.file_rows.len(),
            Pane::Details => self.log.selected_commit().map_or(0, |c| c.body.lines().count() + 6),
            Pane::Editor => self.tab().map_or(0, Tab::rows),
            Pane::Message => 0,
        }
    }
    pub fn list_of(&self, p: Pane) -> List {
        match p {
            Pane::Project => self.project.list,
            Pane::Review => self.review.list,
            Pane::Commit => self.commit.list,
            Pane::Branches => self.log.branch_list,
            Pane::Log => self.log.list,
            Pane::Files => self.log.file_list,
            Pane::Details => List { sel: self.log.message_top, ..List::default() },
            Pane::Editor => List { sel: self.tab().filter(|t| t.file().is_none()).map_or(0, Tab::at), ..List::default() },
            Pane::Message => List::default(),
        }
    }
    pub(crate) fn row_text(&self, p: Pane, i: usize) -> String {
        match p {
            Pane::Project => self.project.tree.get(i).map(|n| n.name.clone()),
            Pane::Files => self.log.file_rows.get(i).map(|r| r.label.clone()),
            Pane::Commit => self.commit.rows.get(i).map(|r| r.label.clone()),
            Pane::Review => self.review.rows.get(i).map(|r| match r {
                crate::ReviewRow::Work(w) => self.review.works[*w].branch.clone(),
                crate::ReviewRow::File(w, f) => self.review.works[*w].files[*f].0.path.clone(),
            }),
            Pane::Branches => self.log.branch_rows.get(i).map(|r| match r {
                BranchRow::Branch(b) => self.log.refs[*b].name.clone(),
                _ => String::new(),
            }),
            Pane::Log => {
                (i < self.log.graph.len()).then(|| self.log.commit_at(i).map(|c| format!("{} {} {}", c.subject, c.author, c.id))).flatten()
            }
            _ => None,
        }
        .unwrap_or_default()
    }
    pub(crate) fn select(&mut self, i: usize) {
        match self.focus {
            Pane::Project => self.project.list.sel = i,
            Pane::Review => self.review.list.sel = i,
            Pane::Commit => self.commit.list.sel = i,
            Pane::Branches => self.log.branch_list.sel = i,
            Pane::Log => {
                self.log.list.sel = i;
                self.log.picked(&mut self.jobs)
            }
            Pane::Files => self.log.file_list.sel = i,
            Pane::Details => self.log.message_top = i,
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
            Pane::Project => self.project.fold(right),
            Pane::Review => self.open_review(Some(right)),
            Pane::Branches => self.log.fold(right),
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
                if let Some(n) = self.project.selected() {
                    if n.dir {
                        let open = n.open;
                        self.project.fold(!open)
                    } else {
                        let p = n.path.clone();
                        self.open_file(&p, None)
                    }
                }
            }
            Pane::Review => self.open_review(None),
            Pane::Commit => self.open_change(),
            Pane::Branches => match self.log.branch_rows.get(self.log.branch_list.sel).copied() {
                Some(BranchRow::Branch(b)) => {
                    let t = self.log.refs[b].target;
                    self.show_commit(t)
                }
                Some(BranchRow::Head) => self.run(Cmd::CurrentBranch),
                Some(BranchRow::Group(k, _)) => self.log.fold(self.log.is_closed(k)),
                None => {}
            },
            Pane::Log => {
                self.go(Pane::Files);
                self.log.first_file()
            }
            Pane::Files => {
                if let Some((id, f)) = self.log.selected_file() {
                    self.compare(Source::Commit { id }, f)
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
