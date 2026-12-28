//! Reads repositories, and changes them only by running the user's own Git.
//!
//! History, branches and stored files are read directly with gitoxide. Questions about the working folder,
//! and every change, go to the installed `git`, so hooks, signing and settings behave as they do on the command line.
//! This crate must never draw anything, and must never change a repository without being asked to.
mod graph;
mod history;
mod run;
mod work;

pub use graph::{Cell, Graph, LONG};
pub use history::{CUT, History, NONE};
pub use work::{FileChange, Filter, Kind, Stage, Stages, Status, Track, Unfinished, What, Worktree};

use gix::bstr::{BStr, ByteSlice};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub type Id = gix::ObjectId;
pub type Result<T> = std::result::Result<T, Error>;

/// Something went wrong, in words a person can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

fn oops(e: impl fmt::Display) -> Error {
    Error(e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

/// A branch or tag and the commit it points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub kind: RefKind,
    pub target: Id,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// `None` when no branch is checked out.
    pub branch: Option<String>,
    /// `None` before the first commit.
    pub commit: Option<Id>,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub id: Id,
    pub parents: Vec<Id>,
    pub author: String,
    pub email: String,
    pub authored: i64,
    pub committer: String,
    pub committed: i64,
    pub subject: String,
    pub body: String,
}

/// A repository and the working folder it was opened from. Cheap to clone and safe to share between threads.
#[derive(Clone)]
pub struct Repo {
    shared: gix::ThreadSafeRepository,
    root: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
    trusted: Arc<AtomicBool>,
}

/// Reads stored history on one thread, keeping recently used objects at hand.
pub struct Reader(gix::Repository);

/// The full path of something that exists, without links.
///
/// Windows answers with a special form such as `\\?\C:\work`. Git doesn't take it, and `/` means nothing in it, so the
/// ordinary form is used wherever there is one.
pub fn real(p: &Path) -> std::io::Result<PathBuf> {
    let full = p.canonicalize()?;
    if !cfg!(windows) {
        return Ok(full);
    }
    Ok(full.to_str().and_then(ordinary).map_or(full.clone(), PathBuf::from))
}
fn ordinary(p: &str) -> Option<String> {
    let rest = p.strip_prefix(r"\\?\")?;
    // Longer paths work only in the special form.
    if rest.len() > 240 {
        return None;
    }
    match rest.strip_prefix(r"UNC\") {
        Some(share) => Some(format!(r"\\{share}")),
        None => (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_string()),
    }
}

/// Where the file `.git` in a folder leads, as worktrees and submodules have one.
fn leads_to(folder: &Path) -> Option<PathBuf> {
    let said = std::fs::read_to_string(folder.join(".git")).ok()?;
    real(&folder.join(said.strip_prefix("gitdir:")?.trim())).ok()
}

impl Repo {
    /// Finds the repository that contains a folder. Opening it runs nothing from it.
    pub fn open(folder: &Path) -> Result<Self> {
        // Git's variables, which a hook would hand on, are about another folder than the one that is asked for. `run.rs` leaves them
        // out as well.
        let own = |mut o: gix::open::Options, _| {
            (o.permissions.env.git_prefix, o.permissions.env.objects) = (gix::sec::Permission::Deny, gix::sec::Permission::Deny);
            o
        };
        let repo = gix::ThreadSafeRepository::discover_opts(folder, Default::default(), own).map_err(oops)?.to_thread_local();
        let root = repo.workdir().ok_or_else(|| Error("This repository has no working files to show".into()))?;
        let full = |p: &Path| real(p).unwrap_or_else(|_| p.to_path_buf());
        let root = full(root);
        // A repository can name another working folder than the one that was asked for. The user would see one and get the other.
        if !full(folder).starts_with(&root) {
            return Err(Error(format!("its repository belongs to another folder, {}", root.display())));
        }
        Ok(Repo { root, git_dir: full(repo.git_dir()), common: full(repo.common_dir()), shared: repo.into_sync(), trusted: Arc::default() })
    }

    /// The top folder of the working files.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder shared by all worktrees of this repository.
    pub fn common(&self) -> &Path {
        &self.common
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Whether this repository and its working folder name each other. What only one of them says proves nothing: a folder from
    /// anywhere can name any repository of the user, and a repository any folder.
    pub fn knows_folder(&self) -> bool {
        // Links are resolved in all of these paths, so a `.git` that is only a link to another one doesn't count.
        let own = self.root.join(".git");
        if self.git_dir == self.common && self.git_dir == own {
            return true;
        }
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default().trim_end_matches(['\n', '\r']).to_string();
        let leads = |from: &Path, p: &str, to: &Path| real(&from.join(p)).is_ok_and(|p| p == *to);
        if leads_to(&self.root).as_ref() != Some(&self.git_dir) {
            return false;
        }
        // Git notes in each worktree's own folder which `.git` belongs to it, sometimes seen from there.
        if self.git_dir.parent() == Some(&self.common.join("worktrees")) {
            let git = PathBuf::from(read(&self.git_dir.join("gitdir")));
            let folder = git.parent().and_then(Path::to_str).filter(|_| git.file_name().is_some_and(|n| n == ".git"));
            return folder.is_some_and(|p| leads(&self.git_dir, p, &self.root));
        }
        // The repository of a submodule lies in the one around it, and names its folder.
        let folder = self.shared.to_thread_local().config_snapshot().string("core.worktree").map(|p| p.to_string());
        self.git_dir == self.common && folder.is_some_and(|p| leads(&self.git_dir, &p, &self.root))
    }

    /// Until a project is trusted, nothing it configures may run and nothing in it may be changed.
    pub fn trust(&self, yes: bool) {
        self.trusted.store(yes, Ordering::Relaxed);
    }

    pub fn trusted(&self) -> bool {
        self.trusted.load(Ordering::Relaxed)
    }

    pub fn reader(&self) -> Reader {
        let mut r = self.shared.to_thread_local();
        r.object_cache_size_if_unset(2 << 20);
        Reader(r)
    }
}

impl Reader {
    pub fn head(&self) -> Head {
        let branch = self.0.head_name().ok().flatten().map(|n| n.shorten().to_string());
        Head { branch, commit: self.0.head_id().ok().map(|i| i.detach()) }
    }

    /// Every branch and tag that leads to a commit, in name order.
    pub fn refs(&self) -> Result<Vec<Ref>> {
        let mut out = vec![];
        for r in self.0.references().map_err(oops)?.all().map_err(oops)?.flatten() {
            let full = r.name().as_bstr().to_string();
            let kinds = [("refs/heads/", RefKind::Local), ("refs/remotes/", RefKind::Remote), ("refs/tags/", RefKind::Tag)];
            let Some((name, kind)) = kinds.iter().find_map(|(p, k)| full.strip_prefix(p).map(|n| (n.to_string(), *k))) else { continue };
            if kind == RefKind::Remote && name.ends_with("/HEAD") {
                continue;
            }
            let Ok(target) = r.into_fully_peeled_id() else { continue };
            if kind != RefKind::Tag || target.header().is_ok_and(|h| h.kind() == gix::object::Kind::Commit) {
                out.push(Ref { name, kind, target: target.detach() });
            }
        }
        out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
        Ok(out)
    }

    pub fn commit(&self, id: Id) -> Result<Commit> {
        let c = self.0.find_commit(id).map_err(oops)?;
        let (a, k) = (c.author().map_err(oops)?, c.committer().map_err(oops)?);
        let text = |b: &BStr| b.to_str_lossy().into_owned();
        let message = text(c.message_raw_sloppy());
        let message = message.trim();
        let (subject, body) = message.split_once("\n\n").unwrap_or((message, ""));
        Ok(Commit {
            id,
            parents: c.parent_ids().map(|p| p.detach()).collect(),
            author: text(a.name.trim().as_bstr()),
            email: text(a.email.trim().as_bstr()),
            authored: a.seconds(),
            committer: text(k.name.trim().as_bstr()),
            committed: k.seconds(),
            subject: subject.split_whitespace().collect::<Vec<_>>().join(" "),
            body: body.trim().to_string(),
        })
    }

    /// A stored file. Very large ones are refused to protect memory.
    pub fn blob(&self, id: Id) -> Result<Vec<u8>> {
        self.blob_up_to(id, LARGEST_FILE)
    }
    pub fn blob_up_to(&self, id: Id, most: u64) -> Result<Vec<u8>> {
        let h = self.0.find_header(id).map_err(oops)?;
        if h.size() > most {
            return Err(Error("This file is too large to show".into()));
        }
        Ok(self.0.find_object(id).map_err(oops)?.detach().data)
    }

    /// Where a file is stored in a commit.
    pub fn file_at(&self, commit: Id, path: &str) -> Result<Option<Id>> {
        let tree = self.0.find_commit(commit).map_err(oops)?.tree().map_err(oops)?;
        Ok(tree.lookup_entry_by_path(path).map_err(oops)?.map(|e| e.object_id()))
    }
}

/// The largest file Hexcomb opens or compares, in bytes.
pub const LARGEST_FILE: u64 = 20 << 20;

#[cfg(test)]
mod tests;
