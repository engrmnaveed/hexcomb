use crate::{Error, Head, Id, Repo, Result, leads_to, run::said};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Added,
    Changed,
    Deleted,
    Renamed,
    /// New and not yet known to Git.
    New,
    Conflict,
}

/// A file that differs between two points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// The earlier path, if it was renamed.
    pub was: Option<String>,
    pub kind: Kind,
    pub old: Option<Id>,
    /// `None` also when the new version is only in the working folder.
    pub new: Option<Id>,
    pub old_mode: u32,
    pub new_mode: u32,
}

/// The state of one file compared with the last commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub path: String,
    pub was: Option<String>,
    pub kind: Kind,
    /// Some of it is ready to commit.
    pub staged: bool,
    /// Some of it is not ready to commit.
    pub unstaged: bool,
    pub head: Option<Id>,
    pub index: Option<Id>,
    pub mode: u32,
    /// The versions a merge could not bring together.
    pub stages: Option<Stages>,
}

/// One version of a file: its mode and content, or nothing where the file doesn't exist.
pub type Stage = Option<(u32, Id)>;

/// The versions behind a conflict: before both changes, ours and theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stages {
    pub base: Stage,
    pub ours: Stage,
    pub theirs: Stage,
}

/// Something Git has started and not finished, because it waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub what: What,
    /// What is being brought in: a branch, or the start of a commit id.
    pub theirs: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: Head,
    /// The first worktree, where the repository itself lives.
    pub main: bool,
}

/// How far a branch and its remote have moved apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub branch: String,
    pub upstream: String,
    pub ahead: u32,
    pub behind: u32,
}

/// What to look for in history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub user: String,
    pub branch: String,
    pub path: String,
    /// Only the last so many days.
    pub days: Option<u32>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn id(s: &str) -> Option<Id> {
    s.parse::<Id>().ok().filter(|i| !i.is_null())
}

/// Reads `--raw -z` output.
fn raw_changes(out: &[u8]) -> Vec<FileChange> {
    let all = text(out);
    let (mut parts, mut files) = (all.split('\0'), vec![]);
    while let Some(meta) = parts.next() {
        let f: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let (true, Some(path)) = (f.len() == 5, parts.next()) else { continue };
        let kind = match f[4].as_bytes()[0] {
            b'A' => Kind::Added,
            b'D' => Kind::Deleted,
            b'R' | b'C' => Kind::Renamed,
            b'U' => Kind::Conflict,
            _ => Kind::Changed,
        };
        let (path, was) = if kind == Kind::Renamed { (parts.next().unwrap_or(path), Some(path.to_string())) } else { (path, None) };
        let mode = |s: &str| u32::from_str_radix(s, 8).unwrap_or(0);
        files.push(FileChange { path: path.into(), was, kind, old: id(f[2]), new: id(f[3]), old_mode: mode(f[0]), new_mode: mode(f[1]) });
    }
    files
}

impl Repo {
    /// The files a commit changed, compared with its first parent.
    pub fn commit_files(&self, commit: Id, parent: Option<Id>) -> Result<Vec<FileChange>> {
        let (c, p) = (commit.to_string(), parent.map_or("--root".to_string(), |p| p.to_string()));
        Ok(raw_changes(
            &self.ask_for_files(&self.root, &["diff-tree", "-r", "-z", "-M", "--raw", "--no-abbrev", "--no-commit-id", &p, &c])?,
        ))
    }

    /// Everything that differs between a commit and the files in a working folder, new files included. `tip` is what is checked out
    /// there, and `loose` what `status` has just said about the folder, if it could.
    pub fn changed_since(&self, folder: &Path, base: Id, tip: Option<Id>, loose: Option<&[Status]>) -> Result<Vec<FileChange>> {
        let b = base.to_string();
        // Git could note at once which files were only touched. But then it writes, and an agent's Git could stumble over that.
        let quiet = ["-c", "diff.autoRefreshIndex=false"];
        let what = ["diff", "--raw", "-z", "-M", "--no-abbrev", "--no-ext-diff", "--ignore-submodules=dirty", &b, "--"];
        let mut files = raw_changes(&self.ask_for_files(folder, &[&quiet[..], &what].concat())?);
        // So they are among these. Of whatever has no loose changes, the version that Git has stored is the one in the folder.
        if let (Some(tip), Some(loose)) = (tip, loose) {
            let (loose, r): (HashMap<&str, &Status>, _) = (loose.iter().map(|s| (s.path.as_str(), s)).collect(), self.reader());
            files.retain_mut(|f| {
                if f.new.is_none() && f.kind != Kind::Deleted {
                    f.new = match loose.get(f.path.as_str()) {
                        Some(s) if s.unstaged || s.stages.is_some() => None,
                        Some(s) => s.index,
                        None => r.file_at(tip, &f.path).ok().flatten(),
                    }
                }
                f.kind != Kind::Changed || f.new != f.old || f.new_mode != f.old_mode
            })
        }
        let new = text(&self.ask(folder, &["ls-files", "--others", "--exclude-standard", "-z"])?);
        // A nested repository is listed as a folder. It has its own changes.
        files.extend(new.split('\0').filter(|p| !p.is_empty() && !p.ends_with('/')).map(|p| FileChange {
            path: p.into(),
            was: None,
            kind: Kind::New,
            old: None,
            new: None,
            old_mode: 0,
            new_mode: 0o100644,
        }));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|b, a| a.path == b.path);
        Ok(files)
    }

    /// Which of these files are as they were at the start again, although something else is committed by now. `changed_since` lists
    /// them, because only reading them tells. Files that can't have come back are not read.
    pub fn back_again(&self, folder: &Path, files: &[&FileChange], loose: &[Status]) -> HashSet<String> {
        let index: HashMap<&str, Option<Id>> = loose.iter().map(|s| (s.path.as_str(), s.index)).collect();
        let may = |f: &FileChange| {
            let open = f.kind == Kind::Changed && f.new.is_none() && f.old_mode == f.new_mode && f.old_mode != 0o160000;
            open && index.get(f.path.as_str()).is_none_or(|i| *i != f.old)
        };
        let files: Vec<&&FileChange> = files.iter().filter(|f| may(f)).collect();
        let mut out = HashSet::new();
        // Windows allows no long commands.
        for some in files.chunks(50) {
            let args: Vec<&str> = ["hash-object", "--"].into_iter().chain(some.iter().map(|f| f.path.as_str())).collect();
            let ids = self.ask(folder, &args).map(|o| text(&o)).unwrap_or_default();
            out.extend(some.iter().zip(ids.lines()).filter(|(f, i)| id(i) == f.old).map(|(f, _)| f.path.clone()))
        }
        out
    }

    pub fn status(&self, folder: &Path) -> Result<Vec<Status>> {
        let mut args = vec!["status", "--porcelain=v2", "-z", "--untracked-files=all", "--renames"];
        // Git looks into a submodule with the settings that are in there.
        if !self.trusted() {
            args.push("--ignore-submodules=all")
        }
        let all = text(&self.ask_for_files(folder, &args)?);
        let (mut parts, mut out) = (all.split('\0'), vec![]);
        while let Some(l) = parts.next() {
            let fields = match l.as_bytes().first() {
                Some(b'1') => 9,
                Some(b'2') => 10,
                Some(b'u') => 11,
                Some(b'?') => {
                    if !l.ends_with('/') {
                        out.push(Status {
                            path: l[2..].into(),
                            was: None,
                            kind: Kind::New,
                            staged: false,
                            unstaged: true,
                            head: None,
                            index: None,
                            mode: 0o100644,
                            stages: None,
                        });
                    }
                    continue;
                }
                _ => continue,
            };
            let f: Vec<&str> = l.splitn(fields, ' ').collect();
            if f.len() < fields {
                continue;
            }
            let xy = f[1].as_bytes();
            let was = (fields == 10).then(|| parts.next().unwrap_or_default().to_string());
            let has = |c: u8| xy.contains(&c);
            let kind = if fields == 11 {
                Kind::Conflict
            } else if was.is_some() {
                Kind::Renamed
            } else if xy[0] == b'A' {
                Kind::Added
            } else if has(b'D') {
                Kind::Deleted
            } else {
                Kind::Changed
            };
            let mode = |s: &str| u32::from_str_radix(s, 8).unwrap_or(0);
            let (head, index) = if fields == 11 { (None, None) } else { (id(f[6]), id(f[7])) };
            let stages = (fields == 11).then(|| {
                let at = |n: usize| id(f[7 + n]).map(|i| (mode(f[3 + n]), i));
                Stages { base: at(0), ours: at(1), theirs: at(2) }
            });
            let mode = [mode(f[4]), mode(f[3])].into_iter().find(|m| *m != 0).unwrap_or(0o100644);
            let (staged, unstaged) = if stages.is_some() { (false, true) } else { (xy[0] != b'.', xy[1] != b'.') };
            out.push(Status { path: f[fields - 1].into(), was, kind, staged, unstaged, head, index, mode, stages });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// Files and folders Git leaves alone, such as build results.
    pub fn ignored(&self) -> Vec<String> {
        let out =
            self.ask(&self.root, &["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"]).unwrap_or_default();
        text(&out).split('\0').filter(|p| !p.is_empty()).map(|p| p.trim_end_matches('/').to_string()).collect()
    }

    /// Every folder where a branch of this repository is checked out.
    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        let all = text(&self.ask(&self.root, &["worktree", "list", "--porcelain", "-z"])?);
        let mut out: Vec<Worktree> = vec![];
        for (i, block) in all.split("\0\0").filter(|b| !b.is_empty()).enumerate() {
            let get = |k: &str| block.split('\0').find_map(|l| l.strip_prefix(k));
            let gone = block.split('\0').any(|l| l == "bare" || l.starts_with("prunable"));
            let Some(path) = get("worktree ").filter(|_| !gone) else { continue };
            let path = PathBuf::from(path);
            // Something else can lie in the place of a worktree that was removed without Git, with settings of its own.
            if i > 0 && !leads_to(&path).is_some_and(|g| g.parent() == Some(&self.common.join("worktrees"))) {
                continue;
            }
            let head =
                Head { branch: get("branch ").map(|b| b.trim_start_matches("refs/heads/").to_string()), commit: get("HEAD ").and_then(id) };
            out.push(Worktree { path: crate::real(&path).unwrap_or(path), head, main: i == 0 });
        }
        Ok(out)
    }

    /// The branch that finished work goes into.
    pub fn default_branch(&self) -> Option<String> {
        let has = |b: &str| self.ask(&self.root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}")]).is_ok();
        let remote = self
            .ask(&self.root, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
            .ok()
            .map(|o| text(&o).trim().trim_start_matches("origin/").to_string());
        remote.into_iter().chain(["main", "master", "trunk", "develop"].map(String::from)).find(|b| has(b))
    }

    /// The last commit that a line of work has in common with any of the others.
    pub fn common_ancestor(&self, a: Id, others: &[Id]) -> Option<Id> {
        let all: Vec<String> = std::iter::once(&a).chain(others).map(Id::to_string).collect();
        let args: Vec<&str> = std::iter::once("merge-base").chain(all.iter().map(String::as_str)).collect();
        id(text(&self.ask(&self.root, &args).ok()?).lines().next()?)
    }

    /// How many commits lead from one point to a later one.
    pub fn distance(&self, from: Id, to: Id) -> usize {
        self.ask(&self.root, &["rev-list", "--count", &format!("{from}..{to}")])
            .ok()
            .and_then(|o| text(&o).trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn tracking(&self) -> Result<Vec<Track>> {
        let out = text(&self.ask(
            &self.root,
            &["for-each-ref", "refs/heads", "--format=%(refname:short)%00%(upstream:short)%00%(upstream:track,nobracket)"],
        )?);
        Ok(out
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\0').collect();
                let count = |w: &str| f[2].split(", ").find_map(|p| p.strip_prefix(w)).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
                (f.len() == 3 && !f[1].is_empty()).then(|| Track {
                    branch: f[0].into(),
                    upstream: f[1].into(),
                    ahead: count("ahead "),
                    behind: count("behind "),
                })
            })
            .collect())
    }

    /// Finds commits with Git's own search. The text may also be the start of a commit id.
    pub fn search_history(&self, f: &Filter) -> Result<Vec<Id>> {
        let mut args: Vec<String> = ["log", "--format=%H", "--regexp-ignore-case", "--fixed-strings"].map(String::from).into();
        if !f.text.is_empty() {
            args.push(format!("--grep={}", f.text));
        }
        if !f.user.is_empty() {
            args.push(format!("--author={}", f.user));
        }
        if let Some(d) = f.days {
            args.push(format!("--since={d}.days"));
        }
        if f.branch.is_empty() {
            args.extend(["--branches", "--remotes", "--tags", "HEAD"].map(String::from))
        } else {
            args.extend(["--end-of-options".into(), f.branch.clone()])
        }
        args.push("--".into());
        if !f.path.is_empty() {
            args.push(f.path.clone());
        }
        Ok(text(&self.ask(&self.root, &args)?).lines().filter_map(id).collect())
    }

    // ---- Changes. Each one runs the user's own Git, and only in a trusted project. ----

    fn with_paths(&self, folder: &Path, args: &[&str], paths: &[String]) -> Result<()> {
        let args: Vec<&str> = args.iter().copied().chain(["--pathspec-from-file=-", "--pathspec-file-nul"]).collect();
        self.act(folder, &args, Some(paths.join("\0").as_bytes())).map(drop)
    }

    pub fn stage(&self, folder: &Path, paths: &[String]) -> Result<()> {
        self.with_paths(folder, &["add", "-A"], paths)
    }

    pub fn unstage(&self, folder: &Path, paths: &[String]) -> Result<()> {
        let started = self.ask(folder, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok();
        self.with_paths(folder, if started { &["restore", "--staged"] } else { &["rm", "--cached", "-q", "-r"] }, paths)
    }

    /// Makes exactly this text ready to commit, whatever the file in the folder says.
    pub fn stage_text(&self, folder: &Path, path: &str, mode: u32, content: &str) -> Result<()> {
        let out = self.act(folder, &["hash-object", "-w", "--stdin"], Some(content.as_bytes()))?;
        self.act(folder, &["update-index", "--add", "--cacheinfo", &format!("{mode:o},{},{path}", text(&out.stdout).trim())], None)
            .map(drop)
    }

    pub fn commit(&self, folder: &Path, message: &str, amend: bool) -> Result<String> {
        let args: &[&str] = if amend { &["commit", "--amend", "-F", "-"] } else { &["commit", "-F", "-"] };
        self.act(folder, args, Some(message.as_bytes())).map(|o| said(&o))
    }

    /// Puts files back to the last commit. The caller must have asked the user, and kept a copy.
    pub fn restore(&self, folder: &Path, paths: &[String]) -> Result<()> {
        self.with_paths(folder, &["restore", "--source=HEAD", "--staged", "--worktree"], paths)
    }

    pub fn switch(&self, branch: &str) -> Result<()> {
        self.act(&self.root, &["switch", "--no-guess", "--end-of-options", branch], None).map(drop)
    }

    /// Starts a local branch that follows a remote one.
    pub fn switch_to_remote(&self, remote: &str) -> Result<()> {
        self.act(&self.root, &["switch", "--track", "--end-of-options", remote], None).map(drop)
    }

    pub fn new_branch(&self, name: &str, at: Id) -> Result<()> {
        self.ask(&self.root, &["check-ref-format", "--branch", name])
            .map_err(|_| Error(format!("“{name}” can't be used as a branch name")))?;
        self.act(&self.root, &["switch", "-c", name, &at.to_string()], None).map(drop)
    }

    /// The files that would conflict if `theirs` were merged into `ours`. Nothing is changed, but a project can have programs of its
    /// own for merging, so it must be trusted.
    pub fn conflicts(&self, ours: Id, theirs: Id) -> Result<Vec<String>> {
        self.must_be_trusted()?;
        let out = self.ask_any(
            &self.root,
            &["merge-tree", "--write-tree", "--name-only", "--no-messages", "-z", &ours.to_string(), &theirs.to_string()],
        )?;
        match out.status.code() {
            Some(0) => Ok(vec![]),
            Some(1) => Ok(text(&out.stdout).split('\0').skip(1).filter(|p| !p.is_empty()).map(String::from).collect()),
            _ => Err(Error(said(&out))),
        }
    }

    /// Merges a branch. Returns false if it stopped at conflicts, which only happens if `stop` allows it.
    pub fn merge(&self, folder: &Path, branch: &str, stop: bool) -> Result<bool> {
        // A merge the user started elsewhere must never be touched, so check before anything that might clean up.
        let head = |h: &str| self.ask(folder, &["rev-parse", "--verify", "--quiet", h]).is_ok();
        if ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "REBASE_HEAD"].into_iter().any(head) {
            return Err(Error("Another merge or rebase is already in progress there. Finish or cancel it first.".into()));
        }
        match self.act(folder, &["merge", "--no-edit", "--no-ff", "--end-of-options", branch], None) {
            Ok(_) => Ok(true),
            Err(_) if stop && head("MERGE_HEAD") && self.status(folder)?.iter().any(|s| s.kind == Kind::Conflict) => Ok(false),
            Err(e) => {
                // Never leave a half-finished merge behind. If none was started, this does nothing.
                let _ = self.act(folder, &["merge", "--abort"], None);
                Err(e)
            }
        }
    }

    /// What Git has started in this folder and not finished.
    pub fn unfinished(&self) -> Option<Unfinished> {
        let read = |n: &str| std::fs::read_to_string(self.git_dir().join(n)).ok();
        let short = |n: &str| read(n).map(|t| t.trim().chars().take(8).collect::<String>());
        let named = |t: &str| t.lines().next().and_then(|l| l.split('\'').nth(1)).map(String::from);
        if let Some(id) = short("MERGE_HEAD") {
            return Some(Unfinished { what: What::Merge, theirs: read("MERGE_MSG").and_then(|m| named(&m)).unwrap_or(id) });
        }
        if ["rebase-merge", "rebase-apply"].iter().any(|d| self.git_dir().join(d).is_dir()) {
            return Some(Unfinished { what: What::Rebase, theirs: short("REBASE_HEAD").unwrap_or_default() });
        }
        [("CHERRY_PICK_HEAD", What::CherryPick), ("REVERT_HEAD", What::Revert)]
            .into_iter()
            .find_map(|(n, what)| short(n).map(|theirs| Unfinished { what, theirs }))
    }

    /// Ends the conflict in a file with one stored version, or without the file. Git writes the file, so line endings
    /// and filters come out as they always do. The caller must have made sure that nothing in the old file is still needed.
    pub fn take(&self, folder: &Path, path: &str, version: Stage) -> Result<()> {
        let Some((mode, id)) = version else {
            return self.act(folder, &["rm", "-q", "-f", "--", path], None).map(drop);
        };
        self.act(folder, &["update-index", "--add", "--cacheinfo", &format!("{mode:o},{id},{path}")], None)?;
        // A submodule is a folder with a repository of its own. Only its id is recorded here.
        if mode != 0o160000 {
            self.act(folder, &["checkout-index", "-q", "-f", "-u", "--", path], None)?;
        }
        Ok(())
    }

    /// Ends the conflict in a file with a text of its own.
    pub fn resolve(&self, folder: &Path, path: &str, mode: u32, content: &str) -> Result<()> {
        let out = self.act(folder, &["hash-object", "-w", "--stdin"], Some(content.as_bytes()))?;
        let new = id(text(&out.stdout).trim()).ok_or_else(|| Error("Git could not store the result".into()))?;
        self.take(folder, path, Some((mode, new)))
    }

    /// Records a merge whose conflicts are all resolved, with the message Git prepared for it.
    pub fn finish_merge(&self, folder: &Path) -> Result<()> {
        self.act(folder, &["commit", "--no-edit", "--cleanup=strip"], None).map(drop)
    }

    /// Goes back to how things were before a merge that isn't finished.
    pub fn cancel_merge(&self, folder: &Path) -> Result<()> {
        self.act(folder, &["merge", "--abort"], None).map(drop)
    }

    pub fn fetch(&self) -> Result<String> {
        self.act(&self.root, &["fetch", "--all", "--prune"], None).map(|o| said(&o))
    }

    /// Brings in remote commits, but only if nothing needs merging.
    pub fn update(&self, folder: &Path) -> Result<String> {
        self.act(folder, &["pull", "--ff-only"], None).map(|o| said(&o))
    }

    /// Sends a branch to its remote. This never overwrites work that is already there.
    pub fn push(&self, folder: &Path, branch: &str) -> Result<String> {
        let known = self.tracking()?.into_iter().any(|t| t.branch == branch);
        let to = format!("refs/heads/{branch}:refs/heads/{branch}");
        let args: &[&str] = if known { &["push"] } else { &["push", "--set-upstream", "origin", &to] };
        self.act(folder, args, None).map(|o| said(&o))
    }
}
