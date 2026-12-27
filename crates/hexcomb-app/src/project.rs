//! The Project window: folders, files and their colours.
use crate::app::List;
use hexcomb_git::Kind;
use hexcomb_text::clean;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, SystemTime},
};

pub struct Node {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
}

/// The Project window, and all that it knows. It reads folders by itself, and changes nothing outside.
pub struct ProjectWindow {
    folder: PathBuf,
    pub tree: Vec<Node>,
    pub list: List,
    /// Files that differ from the last commit.
    pub(crate) colours: HashMap<String, Kind>,
    /// Files and folders that Git leaves alone.
    pub(crate) ignored: HashSet<String>,
    /// When something last came into each folder on screen, or went, as of the moment it was read.
    read: RefCell<HashMap<String, Option<SystemTime>>>,
}

impl ProjectWindow {
    pub(crate) fn new(folder: PathBuf) -> Self {
        let mut p = ProjectWindow {
            folder,
            tree: vec![],
            list: List::default(),
            colours: HashMap::new(),
            ignored: HashSet::new(),
            read: RefCell::default(),
        };
        p.tree = p.children("", 0);
        p
    }
    pub(crate) fn selected(&self) -> Option<&Node> {
        self.tree.get(self.list.sel)
    }
    fn children(&self, dir: &str, depth: usize) -> Vec<Node> {
        // The time comes first. Whatever happens while the folder is read is news then, and never missed.
        // Some disks count time in steps, so a folder that has just changed is read once more with the next look.
        let time = self.time_of(dir);
        let settled = !time.is_some_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_millis(100)));
        self.read.borrow_mut().insert(dir.into(), time.filter(|_| settled));
        let mut out: Vec<Node> = std::fs::read_dir(self.folder.join(dir))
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
    fn time_of(&self, dir: &str) -> Option<SystemTime> {
        std::fs::metadata(self.folder.join(dir)).ok()?.modified().ok()
    }
    /// Whether somebody else has made, renamed or removed something in the folders on screen.
    pub(crate) fn is_old(&self) -> bool {
        let read = self.read.borrow();
        let open = self.tree.iter().filter(|n| n.open).map(|n| n.path.as_str());
        open.chain([""]).any(|d| read.get(d) != Some(&self.time_of(d)))
    }
    /// Opens or closes the selected folder. If there is nothing to open or close, it goes down into it, or up out of it.
    pub(crate) fn fold(&mut self, open: bool) {
        let i = self.list.sel;
        let Some(n) = self.tree.get(i) else { return };
        let (dir, was, depth, path) = (n.dir, n.open, n.depth, n.path.clone());
        if open && dir && !was {
            let kids = self.children(&path, depth + 1);
            self.tree[i].open = true;
            self.tree.splice(i + 1..i + 1, kids);
        } else if open && dir {
            self.list.sel = (i + 1).min(self.tree.len() - 1)
        } else if !open && dir && was {
            let end = (i + 1..self.tree.len()).find(|&j| self.tree[j].depth <= depth).unwrap_or(self.tree.len());
            self.tree.drain(i + 1..end);
            self.tree[i].open = false
        } else if !open && depth > 0 {
            self.list.sel = (0..i).rev().find(|&j| self.tree[j].depth < depth).unwrap_or(0)
        }
    }
    /// Reads the folders again, keeping what was open and selected.
    pub(crate) fn reload(&mut self) {
        let open: HashSet<String> = self.tree.iter().filter(|n| n.open).map(|n| n.path.clone()).collect();
        let was = self.selected().map(|n| n.path.clone());
        self.read.borrow_mut().clear();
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
        self.list.sel =
            was.and_then(|w| self.tree.iter().position(|n| n.path == w)).unwrap_or(self.list.sel).min(self.tree.len().saturating_sub(1))
    }
    /// Opens the folders around a file or folder, and selects it.
    pub(crate) fn reveal(&mut self, path: &str) {
        for end in path.match_indices('/').map(|m| m.0) {
            let Some(i) = self.tree.iter().position(|n| n.path == path[..end]) else { return };
            if !self.tree[i].open {
                let kids = self.children(&path[..end], self.tree[i].depth + 1);
                self.tree[i].open = true;
                self.tree.splice(i + 1..i + 1, kids);
            }
        }
        if let Some(i) = self.tree.iter().position(|n| n.path == path) {
            self.list.sel = i
        }
    }
    /// A file or folder has a new place. What was open inside it stays open.
    pub(crate) fn follow(&mut self, from: &str, to: &str) {
        for n in &mut self.tree {
            if let Some(rest) = n.path.strip_prefix(from).filter(|r| r.is_empty() || r.starts_with('/')) {
                n.path = format!("{to}{rest}")
            }
        }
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
