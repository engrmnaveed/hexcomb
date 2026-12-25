//! Hexcomb beside a coding agent: opening it on what the agent changed, and telling the agent's program what the user wants.
//!
//! Nothing here knows any agent. A plugin for one asks with `hexcomb --status` and passes the comments on. docs/agents.md has the rest.
use crate::{
    App, Left, Pane,
    jobs::{Bench, Work},
    keys::{Keymap, Terminal},
};
use hexcomb_git::Repo;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What waits for the user and for the agent in one folder. Other programs read this, so nothing in it may change its meaning.
#[derive(Debug, Serialize)]
pub struct Status {
    /// Goes up when something here changes.
    pub version: u32,
    pub folder: PathBuf,
    pub branch: String,
    /// Files with changes, and how many places changed in them.
    pub files: usize,
    pub changes: usize,
    /// Changes that nobody has marked as reviewed.
    pub to_review: usize,
    /// Different whenever a change comes, goes or becomes another one.
    pub print: String,
    /// Where the marks and comments are kept. This file changes with every one of them.
    pub notes: Option<PathBuf>,
    /// Comments that the agent hasn't seen, as one text for it. The text is empty if there are none.
    pub comments: Vec<u64>,
    pub text: String,
}

fn open(folder: &Path, state: Option<PathBuf>) -> Result<(App, Bench, Repo), String> {
    let repo = Repo::open(folder).map_err(|e| format!("This is not a Git project: {e}"))?;
    let app = App::new(repo.root().into(), Some(repo.clone()), state, Terminal::default(), Keymap::default());
    let bench = Bench::new(repo.root().into(), Some(repo.clone()), app.grammars.clone(), app.toolbox.clone());
    Ok((app, bench, repo))
}
/// What waits in a folder. This only reads.
pub fn status(folder: &Path, state: Option<PathBuf>) -> Result<Status, String> {
    let (app, mut bench, repo) = open(folder, state)?;
    let w = bench.work_here(&repo)?;
    let (changes, to_review) = app.work_todo(&w);
    let print = w.files.iter().flat_map(|f| &f.1).fold(0u64, |n, p| n.rotate_left(7) ^ p.short());
    let (comments, text) = app.notes.for_agent(&w.branch, true).unwrap_or_default();
    Ok(Status {
        version: 1,
        folder: repo.root().into(),
        files: w.files.len(),
        branch: w.branch,
        changes,
        to_review,
        print: format!("{print:016x}"),
        notes: app.notes.file().map(Path::to_path_buf),
        comments,
        text,
    })
}
/// Remembers that the agent has these comments now.
pub fn sent(folder: &Path, state: Option<PathBuf>, ids: &[u64]) -> Result<(), String> {
    let (mut app, ..) = open(folder, state)?;
    app.notes.sent(ids).map_err(|e| format!("That could not be saved: {e}"))
}

impl App {
    /// Starts with what changed in this folder instead of the project. `who` is the program that the user came from.
    pub fn start_with_review(&mut self, who: Option<&str>) {
        self.beside = true;
        (self.left, self.last_left) = (Some(Left::Review), Left::Review);
        (self.focus, self.show_git) = (Pane::Review, false);
        if let Some(who) = who {
            let who = hexcomb_text::clean(who);
            self.say(format!("C writes a comment for {who}. You can send your comments from the chat"))
        }
    }
    /// Goes to the first change of this folder that nobody has looked at, once it is known what there is.
    pub(crate) fn begin_beside(&mut self) {
        if !std::mem::take(&mut self.beside) {
            return;
        }
        let here = |w: &Work| w.folder.as_ref() == Some(&self.root);
        let Some(w) = self.review.works.iter().position(here) else { return };
        if self.work_todo(&self.review.works[w]).1 == 0 {
            return;
        }
        let branch = self.review.works[w].branch.clone();
        self.review.open.insert(branch);
        self.review_rows();
        self.review.list.sel = self.review.rows.iter().position(|r| *r == crate::ReviewRow::Work(w)).unwrap_or(0);
        let note = self.note.take();
        self.next_to_review();
        self.note = note
    }
}
