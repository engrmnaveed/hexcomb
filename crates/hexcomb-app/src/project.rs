//! The Project window: folders, files and their colours.
use crate::app::*;
use hexcomb_git::Kind;
use hexcomb_text::clean;
use std::collections::HashSet;

impl App {
    pub(crate) fn children(&self, dir: &str, depth: usize) -> Vec<Node> {
        let mut out: Vec<Node> = std::fs::read_dir(self.root.join(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name() != ".git")
            .map(|e| {
                let raw = e.file_name().to_string_lossy().into_owned();
                Node {
                    path: if dir.is_empty() { raw.clone() } else { format!("{dir}/{raw}") },
                    name: clean(&raw),
                    depth,
                    dir: e.file_type().is_ok_and(|t| t.is_dir()),
                    open: false,
                }
            })
            .collect();
        out.sort_by_cached_key(|n| (!n.dir, n.name.to_lowercase()));
        out
    }
    pub(crate) fn fold(&mut self, open: bool) {
        let i = self.tree_list.sel;
        let Some(n) = self.tree.get(i) else { return };
        let (dir, was, depth, path) = (n.dir, n.open, n.depth, n.path.clone());
        if open && dir && !was {
            let kids = self.children(&path, depth + 1);
            self.tree[i].open = true;
            self.tree.splice(i + 1..i + 1, kids);
        } else if open && dir {
            self.shift(1)
        } else if !open && dir && was {
            let end = (i + 1..self.tree.len()).find(|&j| self.tree[j].depth <= depth).unwrap_or(self.tree.len());
            self.tree.drain(i + 1..end);
            self.tree[i].open = false
        } else if !open && depth > 0 {
            self.tree_list.sel = (0..i).rev().find(|&j| self.tree[j].depth < depth).unwrap_or(0)
        }
    }
    /// Reads the folders again, keeping what was open and selected.
    pub(crate) fn reload_tree(&mut self) {
        let open: HashSet<String> = self.tree.iter().filter(|n| n.open).map(|n| n.path.clone()).collect();
        let was = self.tree.get(self.tree_list.sel).map(|n| n.path.clone());
        self.tree = self.children("", 0);
        let mut i = 0;
        while i < self.tree.len() {
            if self.tree[i].dir && open.contains(&self.tree[i].path) {
                let kids = self.children(&self.tree[i].path.clone(), self.tree[i].depth + 1);
                self.tree[i].open = true;
                self.tree.splice(i + 1..i + 1, kids);
            }
            i += 1
        }
        self.tree_list.sel = was
            .and_then(|w| self.tree.iter().position(|n| n.path == w))
            .unwrap_or(self.tree_list.sel)
            .min(self.tree.len().saturating_sub(1))
    }
    /// How a file or folder differs from the last commit, taking its parent folders into account.
    pub fn colour_of(&self, path: &str) -> Option<Option<Kind>> {
        if let Some(k) = self.colours.get(path) {
            return Some(Some(*k));
        }
        let up = path.match_indices('/').map(|(i, _)| &path[..i]).chain([path]);
        up.into_iter().any(|p| self.ignored.contains(p)).then_some(None)
    }
}
