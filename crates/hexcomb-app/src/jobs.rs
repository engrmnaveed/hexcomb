//! Slow work, done away from the screen. A small, fixed number of threads each take one kind of job.
use crate::{
    connect::{self, Host, Places},
    disk,
    fetch::Shop,
    leads::{self, Ask},
    paper::{Paper, Papers},
    tables::{self, Version},
    tasks::Doing,
    tools::{Checked, Order, Toolbox},
};
use hexcomb_code::{Answer, Grammars, Item, Mistake, Place};
use hexcomb_diff::{Change, Merge, changes};
use hexcomb_git::{
    FileChange, Filter, Graph, Head, History, Id, Kind, Ref, RefKind, Repo, Stage, Stages, Status, Track, Unfinished, Worktree,
};
use hexcomb_review::{Print, prints};
use hexcomb_search::{Hit, Names, Query, Total};
use hexcomb_text::{Colours, Language, Pack, Text};
use hexcomb_tools::{Found, Tool};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    panic::{AssertUnwindSafe, Location, PanicHookInfo, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// What a comparison is about, so an answer finds the tab that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A commit against its first parent.
    Commit { id: Id },
    /// Someone's work against the point where it started. The new side is a folder, or a commit if there is none.
    Review { branch: String, folder: Option<PathBuf>, base: Option<Id> },
    /// The working folder against the last commit.
    Work,
}

#[derive(Clone, Debug)]
pub enum Job {
    History,
    /// Looks at what changed outside Hexcomb. `seen` is the state of the branches that is already on screen.
    Pulse {
        seen: u64,
        status: bool,
        review: bool,
    },
    Search(Arc<History>, Filter),
    Files,
    Ignored,
    Details {
        id: Id,
        parent: Option<Id>,
    },
    Compare {
        source: Source,
        file: FileChange,
    },
    /// Reads the three versions of a file with conflicts.
    Merge {
        path: String,
        stages: Stages,
    },
    Find {
        query: Query,
        run: u64,
    },
    Colour {
        tab: u64,
        version: u64,
        text: String,
        language: Language,
        /// The file within its folder, and the commit that is checked out there if it isn't the project's own.
        path: String,
        tip: Option<Id>,
    },
    /// Reads a database or a spreadsheet.
    Tables {
        tab: u64,
        kind: hexcomb_tables::Kind,
        full: PathBuf,
        more: Vec<(String, usize)>,
    },
    /// Follows a name to where it is defined or used.
    Ask(Box<Ask>),
    /// Downloads a grammar.
    Fetch {
        pack: Pack,
        shop: Arc<Shop>,
        stop: Arc<AtomicBool>,
    },
    /// Something to do with a language's own tool.
    Tool(Order),
    /// Looks for the programs of agents. The user may have asked for it.
    Hosts(Places, bool),
    /// Adds the plugin to them.
    Connect(Places, Vec<connect::Found>),
    Act(Act),
}

/// A change to the repository, always started by the user.
#[derive(Clone, Debug)]
pub enum Act {
    Stage {
        paths: Vec<String>,
        on: bool,
    },
    StageText {
        path: String,
        mode: u32,
        text: String,
    },
    Commit {
        message: String,
        amend: bool,
        push: Option<String>,
    },
    Rollback {
        tracked: Vec<String>,
        new: Vec<String>,
        keep: PathBuf,
    },
    Switch {
        name: String,
        remote: bool,
    },
    NewBranch {
        name: String,
        at: Id,
    },
    /// Works out what merging would do, without doing it.
    CheckMerge {
        branch: String,
        tip: Id,
        into: String,
        folder: PathBuf,
        onto: Id,
        loose: usize,
        left: usize,
    },
    Merge {
        branch: String,
        into: String,
        folder: PathBuf,
        /// Stop at conflicts so they can be resolved, instead of leaving everything as it was.
        stop: bool,
    },
    /// Ends the conflict in some files with one stored version each. `keep` is for copies of what someone did by hand.
    Take {
        files: Vec<(String, Stages, Stage)>,
        keep: Option<PathBuf>,
    },
    /// Ends the conflict in a file with the result of the merge window.
    Resolve {
        path: String,
        stages: Stages,
        mode: u32,
        text: String,
        keep: Option<PathBuf>,
    },
    FinishMerge {
        from: String,
        into: String,
    },
    CancelMerge {
        /// Files resolved so far, which are copied before they go back.
        paths: Vec<String>,
        keep: Option<PathBuf>,
    },
    Push {
        branch: String,
        folder: PathBuf,
    },
    Fetch,
    Update,
}

impl Act {
    pub fn doing(&self) -> String {
        match self {
            Act::Stage { .. } | Act::StageText { .. } => String::new(),
            Act::Commit { push: Some(_), .. } => "Committing and pushing…".into(),
            Act::Commit { .. } => "Committing…".into(),
            Act::Rollback { .. } => "Rolling back…".into(),
            Act::Switch { name, .. } => format!("Switching to {name}…"),
            Act::NewBranch { name, .. } => format!("Creating {name}…"),
            Act::CheckMerge { branch, .. } => format!("Checking {branch}…"),
            Act::Merge { branch, .. } => format!("Merging {branch}…"),
            Act::Take { .. } | Act::Resolve { .. } => "Saving the result…".into(),
            Act::FinishMerge { .. } => "Finishing the merge…".into(),
            Act::CancelMerge { .. } => "Cancelling the merge…".into(),
            Act::Push { branch, .. } => format!("Pushing {branch}…"),
            Act::Fetch => "Fetching…".into(),
            Act::Update => "Updating…".into(),
        }
    }
}

/// Someone's work: a worktree, or a branch without one, compared with where it started.
#[derive(Clone, Debug)]
pub struct Work {
    pub branch: String,
    pub folder: Option<PathBuf>,
    pub tip: Option<Id>,
    pub base: Option<Id>,
    pub main: bool,
    pub commits: usize,
    /// Files with changes that are not committed yet.
    pub loose: usize,
    pub files: Vec<(FileChange, Vec<Print>)>,
    /// Files with new syntax errors, and how many.
    pub broken: HashMap<String, usize>,
    pub problem: Option<String>,
}

#[derive(Debug, Default)]
pub struct Compared {
    pub old: Text,
    pub new: Text,
    pub changes: Vec<Change>,
    pub prints: Vec<Print>,
    /// For the working folder: which changes are ticked for the next commit.
    pub staged: Vec<bool>,
    /// The version ready to commit also has something the file no longer has.
    pub mixed: bool,
    /// That version, if it isn't the one from the last commit. `None` inside means that the file is gone from it.
    pub index: Option<Option<Text>>,
    /// Why there are no lines to show, if so.
    pub why: Option<String>,
    /// What the lines are, if they come from a database or a spreadsheet. Such a file can only be committed as a whole.
    pub papers: Option<Box<Papers>>,
    /// Nobody can look inside before the reader is here.
    pub needs_reader: bool,
}

#[derive(Debug)]
pub struct Loaded {
    pub history: Arc<History>,
    pub graph: Graph,
    pub mine: Vec<bool>,
    pub refs: Vec<Ref>,
    pub head: Head,
    pub seen: u64,
}

#[derive(Debug)]
pub enum Event {
    Hosts(Vec<connect::Found>, bool),
    Connected(Vec<(Host, Result<(), String>)>),
    History(Result<Loaded, String>),
    Tracking(Vec<Track>),
    Moved,
    Unfinished(Option<Unfinished>),
    Status(Result<Vec<Status>, String>),
    /// The versions of a file with conflicts, or why there are no lines to choose between.
    Merge(String, Stages, Box<Result<Ready, String>>),
    /// Colours for the version before, ours and theirs.
    MergePainted(String, Stages, Box<[Colours; 3]>),
    /// The branch finished work goes into, and all the work there is.
    Review(Result<(Option<String>, Vec<Work>), String>),
    Pulsed {
        millis: u64,
    },
    Found(Filter, Result<Graph, String>),
    /// Every file of the project, the grammars they need that aren't part of Hexcomb, and the tools they could use.
    Files(Names, Vec<Pack>, Vec<Tool>),
    /// The tools that are on this computer already, how much each still needs to download, and how much memory the computer has.
    Sought(Vec<(Tool, Option<Found>, Option<u64>)>, Option<u64>),
    /// How much of a tool has arrived, in bytes.
    Getting(Tool, u64),
    Got(Tool, Result<(), String>),
    Started(Tool, PathBuf, Result<Found, String>),
    /// What a tool says about a file.
    Checked(Box<Checked>),
    /// A tool ended by itself, and why.
    Lost(Tool, String),
    /// Other packages are installed now.
    Packages(Tool),
    /// How much of a grammar has arrived, in bytes.
    Fetching(Pack, u64),
    Fetched(Pack, Result<(), String>),
    /// The lines of a database or a spreadsheet.
    Tables(u64, Box<Result<Paper, String>>),
    Ignored(Vec<String>),
    Details(Id, Result<Vec<FileChange>, String>),
    Compared(Source, FileChange, Box<Compared>),
    /// Colours for the old and new side of a comparison, and the syntax errors that are new.
    Painted(Source, String, Option<Colours>, Option<Colours>, Vec<Mistake>),
    Hits(u64, Vec<Hit>),
    Searched(u64, Result<Total, String>),
    Coloured {
        tab: u64,
        version: u64,
        colours: Colours,
    },
    /// What a file contains, and its syntax errors. Those marked `true` were there in the last commit already.
    Read {
        tab: u64,
        version: u64,
        items: Vec<Item>,
        mistakes: Vec<(Mistake, bool)>,
    },
    /// Where a name leads.
    Answered(u64, String, Answer),
    /// Places where a name is used, as they are found. `true` if a tool found them, so there is no doubt.
    Uses(u64, String, Vec<Place>, bool),
    /// That was all, or, if `true`, there are more than anyone wants to see.
    Used(u64, bool),
    Done(Act, Result<String, String>),
    MergeChecked(Act, Vec<String>),
    /// A job broke off that has no other way to say so, and what it was for if the user sees that.
    Broke(Option<Doing>, String),
}

/// A file with conflicts, ready to be resolved.
#[derive(Debug)]
pub struct Ready {
    pub merge: Merge,
    /// The file in the folder has no conflict marks left, so someone may have resolved it already.
    pub settled: bool,
}

/// What jobs work on, and what they remember between runs.
pub struct Bench {
    pub root: PathBuf,
    pub repo: Option<Repo>,
    pub grammars: Arc<Grammars>,
    pub toolbox: Arc<Toolbox>,
    /// Fingerprints of files that have not changed since the last look.
    known: Known,
}

/// For a state of a file: its changes and how many syntax errors are new, or `None` if it is as it was at the start.
type Known = HashMap<(PathBuf, String), (u64, Option<(Vec<Print>, usize)>)>;

fn words<T>(r: hexcomb_git::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.0)
}

fn state(refs: &[Ref], head: &Head) -> u64 {
    let mut h = DefaultHasher::new();
    for r in refs {
        (&r.name, r.target.as_slice()).hash(&mut h)
    }
    (&head.branch, head.commit.map(|c| c.to_string())).hash(&mut h);
    h.finish()
}

impl Bench {
    pub fn new(root: PathBuf, repo: Option<Repo>, grammars: Arc<Grammars>, toolbox: Arc<Toolbox>) -> Self {
        Bench { root, repo, grammars, toolbox, known: HashMap::new() }
    }

    pub fn run(&mut self, job: Job, stop: &AtomicBool, send: &(dyn Fn(Event) + Sync)) {
        match job {
            Job::Files => {
                let names = hexcomb_search::files(&self.root, stop);
                let mut packs: Vec<Pack> = names.iter().filter_map(|n| Language::of(n)?.pack()).collect();
                // Many files can have such a name, and only the first bytes tell. A few are enough.
                let table = |n: &&str| hexcomb_tables::Kind::likely(n) && tables::kind_of(n, &self.root.join(n)).is_some();
                if names.iter().filter(|n| hexcomb_tables::Kind::likely(n)).take(200).any(|n| table(&n)) {
                    packs.push(Pack::Reader)
                }
                packs.sort();
                packs.dedup();
                let tools = Toolbox::wanted(&names);
                return send(Event::Files(names, packs, tools));
            }
            Job::Hosts(p, wanted) => return send(Event::Hosts(connect::look(&p), wanted)),
            Job::Connect(p, all) => return send(Event::Connected(all.iter().map(|f| (f.host, connect::add(f, &p))).collect())),
            Job::Fetch { pack, shop, stop } => {
                let r = match self.grammars.program(pack) {
                    Some(p) => shop.fetch(pack, &p, &stop, &|n| send(Event::Fetching(pack, n))),
                    None => Err("there is no place to keep it".into()),
                };
                return send(Event::Fetched(pack, r));
            }
            Job::Find { query, run } => {
                let r = hexcomb_search::text(&self.root, &query, MOST_HITS, stop, |h| send(Event::Hits(run, h)));
                if !stop.load(Relaxed) {
                    send(Event::Searched(run, r))
                }
                return;
            }
            Job::Colour { tab, version, text, language, path, tip } => {
                // Colours come first, because they are what people see.
                let g = self.grammars.clone();
                let colours = g.colour(&text, language).unwrap_or_default();
                send(Event::Coloured { tab, version, colours });
                if let Some(r) = g.read(&text, language) {
                    let before = || {
                        let r = self.repo.as_ref()?.reader();
                        let id = r.file_at(tip.or(r.head().commit)?, &path).ok()??;
                        String::from_utf8(r.blob(id).ok()?).ok()
                    };
                    let old = if r.mistakes.is_empty() { None } else { before() };
                    // Only what is surely new is called new.
                    let new = leads::fresh(&g, old.as_deref(), &text, language, r.mistakes.clone()).unwrap_or_default();
                    let mistakes = r.mistakes.into_iter().map(|m| (!new.contains(&m), m)).map(|(old, m)| (m, old)).collect();
                    send(Event::Read { tab, version, items: r.items, mistakes })
                }
                return;
            }
            Job::Tables { tab, kind, full, more } => {
                let r = tables::read(&self.grammars, kind, &full, &more, stop);
                return send(Event::Tables(tab, Box::new(r)));
            }
            Job::Ask(a) => return leads::answer(&a, self.repo.as_ref(), &self.grammars, &self.toolbox, send),
            Job::Tool(o) => return self.toolbox.run(o, send),
            _ => {}
        }
        let Some(repo) = self.repo.clone() else { return };
        match job {
            Job::History => {
                let r = history(&repo, stop, send);
                if let Err(e) = r {
                    send(Event::History(Err(e)))
                }
                if !stop.load(Relaxed)
                    && let Ok(t) = repo.tracking()
                {
                    send(Event::Tracking(t))
                }
            }
            Job::Pulse { seen, status, review } => {
                let started = std::time::Instant::now();
                let r = repo.reader();
                if seen != 0 && r.refs().is_ok_and(|refs| state(&refs, &r.head()) != seen) {
                    send(Event::Moved)
                }
                if status {
                    send(Event::Unfinished(repo.unfinished()));
                    send(Event::Status(words(repo.status(repo.root()))))
                }
                if review {
                    let found = self.review(&repo, stop);
                    if !stop.load(Relaxed) {
                        send(Event::Review(found))
                    }
                }
                send(Event::Pulsed { millis: started.elapsed().as_millis() as u64 })
            }
            Job::Search(h, f) => {
                let r = words(repo.search_history(&f)).map(|ids| {
                    let mut rows: Vec<u32> = ids
                        .iter()
                        .filter_map(|i| h.row(*i))
                        .chain((f.text.len() >= 4).then(|| h.row_by_prefix(&f.text)).flatten())
                        .map(|r| r as u32)
                        .collect();
                    rows.sort_unstable();
                    rows.dedup();
                    Graph::new(&h, Some(rows))
                });
                if !stop.load(Relaxed) {
                    send(Event::Found(f, r))
                }
            }
            Job::Ignored => send(Event::Ignored(repo.ignored())),
            Job::Details { id, parent } => send(Event::Details(id, words(repo.commit_files(id, parent)))),
            Job::Compare { source, file } => {
                let c = compare(&repo, &self.grammars, &source, &file, stop);
                if stop.load(Relaxed) {
                    return;
                }
                let sides = [&c.old, &c.new].map(|t| t.raw().to_string());
                send(Event::Compared(source.clone(), file.clone(), Box::new(c)));
                if let Some(l) = Language::of(&file.path) {
                    let wrong = new_mistakes(&self.grammars, &sides[0], &sides[1], l).unwrap_or_default();
                    let [a, b] = sides.map(|t| self.grammars.colour(&t, l));
                    send(Event::Painted(source, file.path, a, b, wrong))
                }
            }
            Job::Merge { path, stages } => {
                let r = three(&repo, &path, &stages);
                let sides = r.as_ref().ok().map(|r| [&r.merge.base, &r.merge.ours, &r.merge.theirs].map(|t| t.raw().to_string()));
                send(Event::Merge(path.clone(), stages, Box::new(r)));
                if let (Some(sides), Some(l)) = (sides, Language::of(&path)) {
                    send(Event::MergePainted(path, stages, Box::new(sides.map(|t| self.grammars.colour(&t, l).unwrap_or_default()))))
                }
            }
            Job::Act(act) => {
                let r = act_on(&repo, &act, send);
                if let Some(r) = r {
                    send(Event::Done(act, r))
                }
            }
            Job::Files | Job::Find { .. } | Job::Colour { .. } | Job::Tables { .. } | Job::Ask(_) | Job::Fetch { .. } | Job::Tool(_) => {}
            Job::Hosts(..) | Job::Connect(..) => {}
        }
    }

    /// Only what changed in this folder.
    pub(crate) fn work_here(&mut self, repo: &Repo) -> Result<Work, String> {
        let trees = words(repo.worktrees())?;
        let here = trees.iter().find(|t| t.path == repo.root()).ok_or("This folder isn't a worktree")?;
        let into = repo.default_branch();
        let refs = words(repo.reader().refs())?;
        let target = &targets(&refs, &into);
        let never = AtomicBool::new(false);
        Ok(self.work(repo, Some(here), here.head.branch.clone(), here.head.commit, target, &into, &mut HashMap::new(), &never))
    }

    /// Everything that might need a look: worktrees first, then recent branches that have none.
    fn review(&mut self, repo: &Repo, stop: &AtomicBool) -> Result<(Option<String>, Vec<Work>), String> {
        let trees = words(repo.worktrees())?;
        let refs = words(repo.reader().refs())?;
        let into = repo.default_branch();
        let target = &targets(&refs, &into);
        let mut out = vec![];
        let mut used = HashMap::new();
        for t in &trees {
            out.push(self.work(repo, Some(t), t.head.branch.clone(), t.head.commit, target, &into, &mut used, stop));
        }
        let reader = repo.reader();
        let taken = |n: &str| trees.iter().any(|t| t.head.branch.as_deref() == Some(n));
        let mut loose: Vec<(i64, &Ref)> = refs
            .iter()
            .filter(|r| r.kind == RefKind::Local && Some(&r.name) != into.as_ref() && !taken(&r.name))
            .filter_map(|r| Some((reader.commit(r.target).ok()?.committed, r)))
            .collect();
        loose.sort_by_key(|l| std::cmp::Reverse(l.0));
        for (_, r) in loose.into_iter().take(MOST_BRANCHES) {
            let w = self.work(repo, None, Some(r.name.clone()), Some(r.target), target, &into, &mut used, stop);
            if w.commits > 0 && !w.files.is_empty() {
                out.push(w)
            }
        }
        // A comparison that was stopped halfway says nothing worth keeping.
        if !stop.load(Relaxed) {
            self.known = used
        }
        Ok((into, out))
    }

    #[allow(clippy::too_many_arguments)]
    fn work(
        &mut self,
        repo: &Repo,
        tree: Option<&Worktree>,
        branch: Option<String>,
        tip: Option<Id>,
        target: &[Id],
        into: &Option<String>,
        used: &mut Known,
        stop: &AtomicBool,
    ) -> Work {
        let folder = tree.map(|t| t.path.clone());
        let home = branch.is_some() && branch == *into;
        let base = match (tip, target) {
            (Some(a), [_, ..]) if !home => repo.common_ancestor(a, target).or(Some(a)),
            _ => tip,
        };
        let mut w = Work {
            branch: branch.unwrap_or_else(|| tip.map_or("no branch".into(), |t| t.to_string()[..8].to_string())),
            folder: folder.clone(),
            tip,
            base,
            main: tree.is_some_and(|t| t.main),
            commits: 0,
            loose: 0,
            files: vec![],
            broken: HashMap::new(),
            problem: None,
        };
        let Some(base) = base else { return w };
        let loose = tree.and_then(|t| repo.status(&t.path).ok());
        w.loose = loose.as_ref().map_or(0, Vec::len);
        let files = match &folder {
            Some(f) => repo.changed_since(f, base, tip, loose.as_deref()),
            None => tip.map_or(Ok(vec![]), |t| repo.commit_files(t, Some(base))),
        };
        match files {
            Ok(files) => {
                let at = folder.unwrap_or_default();
                let state = |f: FileChange| {
                    let mut h = DefaultHasher::new();
                    (
                        f.old.map(|i| i.to_string()),
                        f.new.map(|i| i.to_string()),
                        &f.was,
                        f.old_mode,
                        f.new_mode,
                        if f.new.is_none() { disk::stamp(&at.join(&f.path)) } else { None },
                        // Errors can be seen only when the grammar is there.
                        Language::of(&f.path).is_some_and(|l| self.grammars.works(l)),
                        self.grammars.has(Pack::Reader),
                    )
                        .hash(&mut h);
                    ((if f.new.is_none() { at.clone() } else { PathBuf::new() }, f.path.clone()), h.finish(), f)
                };
                let files: Vec<_> = files.into_iter().map(state).collect();
                let is_news = |(key, now, _): &&(_, u64, _)| self.known.get(key).is_none_or(|k| k.0 != *now);
                let news: Vec<&FileChange> = files.iter().filter(is_news).map(|f| &f.2).collect();
                let back = repo.back_again(&at, &news, loose.as_deref().unwrap_or_default());
                for (key, now, f) in files {
                    let known = self.known.get(&key).filter(|k| k.0 == now).map(|k| k.1.clone());
                    let (p, wrong) = match known.or_else(|| back.contains(&f.path).then_some(None)) {
                        Some(None) => {
                            used.insert(key, (now, None));
                            continue;
                        }
                        Some(Some((p, wrong))) => (p, Some(wrong)),
                        None => {
                            let source = Source::Review { branch: String::new(), folder: Some(at.clone()), base: Some(base) };
                            let c = compare(repo, &self.grammars, &source, &f, stop);
                            let known = Language::of(&f.path).filter(|l| self.grammars.works(*l));
                            let wrong = known.map_or(Some(0), |l| Some(new_mistakes(&self.grammars, c.old.raw(), c.new.raw(), l)?.len()));
                            (c.prints, wrong)
                        }
                    };
                    if let Some(n) = wrong.filter(|n| *n > 0) {
                        w.broken.insert(f.path.clone(), n);
                    }
                    // Where nobody could say what is wrong, the next look asks again.
                    if let Some(n) = wrong {
                        used.insert(key, (now, Some((p.clone(), n))));
                    }
                    w.files.push((f, p));
                }
            }
            Err(e) => w.problem = Some(e.0),
        }
        if let Some(t) = tip
            && t != base
        {
            w.commits = repo.distance(base, t)
        }
        w
    }
}

/// The most results a search in files keeps.
pub const MOST_HITS: usize = 5000;
const MOST_BRANCHES: usize = 30;

fn history(repo: &Repo, stop: &AtomicBool, send: &(dyn Fn(Event) + Sync)) -> Result<(), String> {
    let r = repo.reader();
    let (refs, head) = (words(r.refs())?, r.head());
    let seen = state(&refs, &head);
    let pack = |h: History| {
        let graph = Graph::new(&h, None);
        Event::History(Ok(Loaded {
            mine: head.commit.map_or(vec![], |c| h.reachable(c)),
            graph,
            history: Arc::new(h),
            refs: refs.clone(),
            head: head.clone(),
            seen,
        }))
    };
    // Git keeps times in whole seconds, so commits by several agents can tie. The current branch comes first then.
    let tips = head.commit.into_iter().chain(refs.iter().map(|r| r.target)).collect();
    if let Some(h) = words(r.history(tips, stop, |h| send(pack(h))))? {
        send(pack(h))
    }
    Ok(())
}

/// Where the finished work is: on the branch it goes into, here and on the server. People often leave their own copy of that branch
/// behind for weeks, and what the server has already is no news.
fn targets(refs: &[Ref], into: &Option<String>) -> Vec<Id> {
    let Some(b) = into else { return vec![] };
    let here = refs.iter().find(|r| r.kind == RefKind::Local && r.name == *b);
    let there = refs.iter().find(|r| r.kind == RefKind::Remote && r.name.strip_prefix("origin/") == Some(b));
    here.into_iter().chain(there).map(|r| r.target).collect()
}

/// The syntax errors in the new version that the old one didn't have. `None` if nobody can say that now.
fn new_mistakes(g: &Grammars, old: &str, new: &str, language: Language) -> Option<Vec<Mistake>> {
    leads::fresh(g, Some(old), new, language, g.mistakes(new, language)?)
}

/// Puts the two versions of a file side by side.
fn compare(repo: &Repo, g: &Grammars, source: &Source, f: &FileChange, stop: &AtomicBool) -> Compared {
    let mut c = Compared::default();
    let r = repo.reader();
    let folder = match source {
        Source::Review { folder, .. } => folder.clone(),
        Source::Work => Some(repo.root().to_path_buf()),
        Source::Commit { .. } => None,
    };
    let place = folder.filter(|_| f.new.is_none() && f.kind != Kind::Deleted).map(|d| d.join(&f.path));
    // Databases and spreadsheets may be larger, because only what differs is kept. Those on the disk are never read here.
    let kind = place.as_ref().and_then(|p| tables::kind_of(&f.path, p));
    let most = if kind.is_some() || hexcomb_tables::Kind::likely(&f.path) { tables::LARGEST } else { hexcomb_git::LARGEST_FILE };
    let old = f.old.map_or(Ok(vec![]), |i| stored(&r, i, f.old_mode, most));
    let new = match (f.new, &place) {
        (Some(i), _) if f.kind != Kind::Deleted => stored(&r, i, f.new_mode, most),
        (_, Some(p)) if kind.is_none() => on_disk(p),
        _ => Ok(vec![]),
    };
    let mark = |what: &[u8]| vec![Print::of(&f.path, &[what])];
    let stamped = || mark(format!("{:?}{:?}", f.new, place.as_ref().map(|p| disk::stamp(p))).as_bytes());
    let (mut old, mut new) = match (old, new) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            c.prints = stamped();
            c.why = Some(e);
            return c;
        }
    };
    if most > hexcomb_git::LARGEST_FILE {
        // Git LFS keeps large files beside the repository, and only a note about each one in it.
        [&mut old, &mut new].into_iter().for_each(|b| from_lfs(repo.common(), b, most))
    }
    let kinds = (hexcomb_tables::Kind::of(&f.path, &old), kind.or_else(|| hexcomb_tables::Kind::of(&f.path, &new)));
    let both = (kinds.0.is_some() || old.is_empty())
        && (kinds.1.is_some() || new.is_empty())
        && kinds.0.is_none_or(|k| kinds.1.is_none_or(|l| k == l));
    if let Some(k) = kinds.0.or(kinds.1).filter(|_| both) {
        c.prints = stamped();
        if !g.has(Pack::Reader) {
            c.needs_reader = true;
            c.why = Some(format!("This is a {}.", k.name().to_lowercase()));
            return c;
        }
        let version = |b: &mut Vec<u8>| if b.is_empty() { Version::Nothing } else { Version::Stored(std::mem::take(b)) };
        let new = match &place {
            Some(p) if kind.is_some() => {
                if let Some(size) = std::fs::metadata(p).ok().map(|m| m.len()).filter(|n| *n > tables::LARGEST) {
                    c.why = Some(format!("This file is too large to compare: {}.", size_of(size)));
                    return c;
                }
                Version::OnDisk(p.to_string_lossy().into_owned())
            }
            _ => version(&mut new),
        };
        match tables::compare(g, k, &f.path, version(&mut old), new, stop) {
            Ok(p) => {
                (c.old, c.new) = (Text::new(p.old.text.as_str()), Text::new(p.new.text.as_str()));
                if p.changes.is_empty() {
                    c.why = Some("What is in the tables is the same. Only the way it is stored has changed.".into())
                } else {
                    c.prints = p.prints.clone();
                    c.changes = p.changes.clone()
                }
                if *source == Source::Work {
                    let on = repo.status(repo.root()).ok().is_some_and(|s| s.iter().any(|s| s.path == f.path && s.staged && !s.unstaged));
                    c.staged = vec![on; c.changes.len()]
                }
                c.papers = Some(Box::new(p))
            }
            Err(e) => c.why = Some(e),
        }
        return c;
    }
    if let (Some(p), true) = (&place, kind.is_some()) {
        match on_disk(p) {
            Ok(b) => new = b,
            Err(e) => {
                (c.why, c.prints) = (Some(e), stamped());
                return c;
            }
        }
    }
    if disk::is_binary(&old) || disk::is_binary(&new) {
        c.prints = mark(&new);
        c.why = Some(format!("This is a binary file. It went from {} to {}.", size_of(old.len() as u64), size_of(new.len() as u64)));
        return c;
    }
    c.old = Text::new(String::from_utf8_lossy(&old));
    let new = String::from_utf8_lossy(&new).into_owned();
    c.new = Text::new(if f.new.is_none() { comparable(&c.old, new) } else { new });
    if *source == Source::Work {
        // Which version would be committed?
        let ready = repo.status(repo.root()).ok().and_then(|s| s.into_iter().find(|s| s.path == f.path)).filter(|s| s.staged);
        c.index =
            ready.map(|s| s.index.map(|i| Text::new(r.blob(i).ok().map_or(String::new(), |b| String::from_utf8_lossy(&b).into_owned()))));
    }
    c.find_changes(f, *source == Source::Work);
    c
}

/// Files checked out with Windows line endings are stored without them. That isn't a change.
pub(crate) fn comparable(old: &Text, new: String) -> String {
    if old.lines() > 0 && !old.raw().contains('\r') && new.contains('\r') { new.replace("\r\n", "\n") } else { new }
}

impl Compared {
    /// Works out what differs between the two texts, and in the working folder, what of that is ticked for the next commit.
    pub(crate) fn find_changes(&mut self, f: &FileChange, work: bool) {
        let c = self;
        let mark = |what: &[u8]| vec![Print::of(&f.path, &[what])];
        c.changes = changes(&c.old, &c.new);
        c.prints = prints(&f.path, &c.old, &c.new, &c.changes);
        c.why = None;
        if c.changes.is_empty() {
            c.why = Some(match (&f.was, f.kind) {
                (Some(w), _) => format!("Renamed from {w}, with nothing else changed."),
                (_, Kind::Added | Kind::New) => "A new, empty file.".into(),
                (_, Kind::Deleted) => "An empty file that was deleted.".into(),
                _ if f.old_mode != f.new_mode => {
                    format!("Only the file's permissions changed, from {:o} to {:o}.", f.old_mode & 0o777, f.new_mode & 0o777)
                }
                _ => "There is nothing left to compare.".into(),
            });
            c.prints = mark(format!("{:?}{}{}", f.was, f.old_mode, f.new_mode).as_bytes());
        }
        if !work {
            return;
        }
        let nothing = Text::default();
        let (texts, gone) = match &c.index {
            None => (&c.old, false),
            Some(t) => (t.as_ref().unwrap_or(&nothing), t.is_none()),
        };
        let ready = changes(&c.old, texts);
        let same = |a: &Change| ready.iter().any(|b| a.old == b.old && c.new.slice(a.new.clone()) == texts.slice(b.new.clone()));
        c.staged = c.changes.iter().map(same).collect();
        c.mixed = !gone && ready.len() != c.staged.iter().filter(|s| **s).count()
    }
}

/// Reads the versions behind a conflict. What isn't text can only be taken as a whole.
fn three(repo: &Repo, path: &str, s: &Stages) -> Result<Ready, String> {
    let r = repo.reader();
    let mut read = [s.base, s.ours, s.theirs].into_iter().map(|v| {
        let b = v.map_or(Ok(vec![]), |(_, id)| words(r.blob(id)))?;
        if disk::is_binary(&b) {
            return Err("This is a binary file, so only one whole version can stay.".to_string());
        }
        String::from_utf8(b).map(Text::new).map_err(|_| "This file isn't UTF-8 text, so only one whole version can stay.".to_string())
    });
    let mut next = || read.next().unwrap();
    let (base, ours, theirs) = (next()?, next()?, next()?);
    let now = std::fs::read(repo.root().join(path)).unwrap_or_default();
    let settled = !now.split(|b| *b == b'\n').any(|l| l.starts_with(b"<<<<<<<"));
    Ok(Ready { merge: Merge::new(base, ours, theirs), settled })
}

/// Whether a file with conflicts has something that came from neither side, so someone worked on it by hand.
fn by_hand(repo: &Repo, path: &str, s: &Stages) -> bool {
    let Ok(now) = std::fs::read(repo.root().join(path)) else { return false };
    let r = repo.reader();
    let sides: Vec<Vec<u8>> = [s.base, s.ours, s.theirs].into_iter().flatten().filter_map(|(_, id)| r.blob(id).ok()).collect();
    if sides.contains(&now) {
        return false;
    }
    let end = |l: &[u8]| l.strip_suffix(b"\r").unwrap_or(l).to_vec();
    let known: HashSet<Vec<u8>> = sides.iter().flat_map(|b| b.split(|b| *b == b'\n')).map(end).collect();
    let mark = |l: &[u8]| [b"<<<<<<<", b"=======", b">>>>>>>", b"|||||||"].iter().any(|m| l.starts_with(*m));
    now.split(|b| *b == b'\n').any(|l| !mark(l) && !known.contains(&end(l)))
}

/// Keeps a copy of a file that someone worked on by hand before it is replaced. Returns what to tell the user.
fn save_handwork(repo: &Repo, path: &str, s: &Stages, keep: &Option<PathBuf>) -> hexcomb_git::Result<Option<String>> {
    if !by_hand(repo, path, s) {
        return Ok(None);
    }
    let Some(keep) = keep else {
        return Err(hexcomb_git::Error(format!("Someone edited {path} by hand, and there is no place to keep a copy of that.")));
    };
    disk::keep_copies(repo.root(), keep, &[path.to_string()], false)
        .map_err(|e| hexcomb_git::Error(format!("Nothing was changed, because the safety copy could not be made: {e}")))?;
    Ok(Some(format!("Saved. Someone had edited {path} by hand, and a copy of that is in {}", keep.display())))
}

fn size_of(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1 << 20 {
        format!("{} KB", n >> 10)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.0)
    }
}

fn stored(r: &hexcomb_git::Reader, id: Id, mode: u32, most: u64) -> Result<Vec<u8>, String> {
    // A submodule is stored as the id of a commit in another repository.
    if mode == 0o160000 {
        return Ok(format!("Submodule at commit {id}\n").into_bytes());
    }
    words(r.blob_up_to(id, most))
}

/// Puts the real file in the place of a note from Git LFS, if it is on this computer.
fn from_lfs(git: &Path, b: &mut Vec<u8>, most: u64) {
    let note = std::str::from_utf8(b).ok().filter(|t| t.len() < 1024 && t.starts_with("version https://git-lfs.github.com/spec/"));
    let id = note.and_then(|t| t.lines().find_map(|l| l.strip_prefix("oid sha256:")));
    let Some(id) = id.filter(|i| i.len() == 64 && i.bytes().all(|b| b.is_ascii_hexdigit())) else { return };
    let real = git.join("lfs/objects").join(&id[..2]).join(&id[2..4]).join(id);
    if std::fs::metadata(&real).is_ok_and(|m| m.len() <= most)
        && let Ok(r) = std::fs::read(real)
    {
        *b = r
    }
}

fn on_disk(p: &Path) -> Result<Vec<u8>, String> {
    let m = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    if m.is_symlink() {
        return std::fs::read_link(p).map(|t| t.to_string_lossy().into_owned().into_bytes()).map_err(|e| e.to_string());
    }
    if m.is_dir() {
        return Ok(b"A folder with its own repository\n".to_vec());
    }
    if !m.is_file() {
        return Err("This is not a regular file".into());
    }
    if m.len() > hexcomb_git::LARGEST_FILE {
        return Err("This file is too large to show".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

fn act_on(repo: &Repo, act: &Act, send: &(dyn Fn(Event) + Sync)) -> Option<Result<String, String>> {
    let root = repo.root();
    Some(words(match act {
        Act::Stage { paths, on } => if *on { repo.stage(root, paths) } else { repo.unstage(root, paths) }.map(|()| String::new()),
        Act::StageText { path, mode, text } => repo.stage_text(root, path, *mode, text).map(|()| String::new()),
        Act::Commit { message, amend, push } => repo.commit(root, message, *amend).and_then(|said| match push {
            Some(b) => repo
                .push(root, b)
                .map(|_| "Committed and pushed".into())
                .map_err(|e| hexcomb_git::Error(format!("The commit was made, but pushing it failed.\n\n{e}"))),
            None => Ok(said),
        }),
        Act::Rollback { tracked, new, keep } => {
            let all: Vec<String> = tracked.iter().chain(new).cloned().collect();
            let copied = disk::keep_copies(root, keep, &all, false)
                .map_err(|e| hexcomb_git::Error(format!("Nothing was rolled back, because the safety copies could not be made: {e}")));
            copied
                .and_then(|()| if tracked.is_empty() { Ok(()) } else { repo.restore(root, tracked) })
                .and_then(|()| {
                    if new.is_empty() {
                        return Ok(());
                    }
                    let staged: Vec<String> =
                        repo.status(root)?.into_iter().filter(|s| s.staged && new.contains(&s.path)).map(|s| s.path).collect();
                    if !staged.is_empty() {
                        repo.unstage(root, &staged)?
                    }
                    for p in new {
                        std::fs::remove_file(root.join(p))
                            .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
                            .map_err(|e| hexcomb_git::Error(format!("{p}: {e}")))?
                    }
                    Ok(())
                })
                .map(|()| format!("Rolled back. Copies are in {}", keep.display()))
        }
        Act::Switch { name, remote } => {
            if *remote { repo.switch_to_remote(name) } else { repo.switch(name) }.map(|()| format!("Switched to {name}"))
        }
        Act::NewBranch { name, at } => repo.new_branch(name, *at).map(|()| format!("Created {name} and switched to it")),
        Act::CheckMerge { tip, onto, .. } => match repo.conflicts(*onto, *tip) {
            Ok(c) => {
                send(Event::MergeChecked(act.clone(), c));
                return None;
            }
            Err(e) => Err(e),
        },
        Act::Merge { branch, into, folder, stop } => {
            repo.merge(folder, branch, *stop).map(|done| if done { format!("Merged {branch} into {into}") } else { String::new() })
        }
        Act::Take { files, keep } => files.iter().try_fold(String::new(), |said, (path, stages, version)| {
            let kept = save_handwork(repo, path, stages, keep)?;
            repo.take(root, path, *version).map(|()| kept.unwrap_or(said))
        }),
        Act::Resolve { path, stages, mode, text, keep } => save_handwork(repo, path, stages, keep)
            .and_then(|kept| repo.resolve(root, path, *mode, text).map(|()| kept.unwrap_or_else(|| format!("Resolved {path}")))),
        Act::FinishMerge { from, into } => repo.finish_merge(root).map(|()| format!("Merged {from} into {into}")),
        Act::CancelMerge { paths, keep } => {
            let copied = match keep {
                Some(k) if !paths.is_empty() => disk::keep_copies(root, k, paths, false)
                    .map_err(|e| hexcomb_git::Error(format!("The merge goes on, because the safety copies could not be made: {e}"))),
                _ => Ok(()),
            };
            copied.and_then(|()| repo.cancel_merge(root)).map(|()| "Cancelled. Everything is as it was before the merge".into())
        }
        Act::Push { branch, folder } => repo.push(folder, branch).map(|_| format!("Pushed {branch}")),
        Act::Fetch => repo.fetch().map(|_| "Fetched the latest from all remotes".into()),
        Act::Update => repo
            .update(root)
            .map(|s| if s.contains("Already up to date") { "Already up to date".into() } else { "Updated to the latest".into() }),
    }))
}

// ---- Threads ---------------------------------------------------------------------------------------------------------

/// One thread and the jobs waiting for it.
#[derive(Default)]
struct Lane {
    state: Mutex<Waiting>,
    wake: Condvar,
}
#[derive(Default)]
struct Waiting {
    jobs: VecDeque<(Job, Arc<AtomicBool>)>,
    running: Option<(Option<u8>, Arc<AtomicBool>)>,
    closed: bool,
}

/// Hands jobs to threads. Newer questions replace older ones of the same kind.
pub struct Runner {
    lanes: Vec<Arc<Lane>>,
}

const LANES: usize = 10;

fn lane(j: &Job) -> usize {
    match j {
        Job::History | Job::Search(..) => 0,
        Job::Details { .. } | Job::Compare { .. } | Job::Merge { .. } => 1,
        Job::Pulse { .. } | Job::Ignored => 2,
        Job::Find { .. } | Job::Files => 3,
        Job::Colour { .. } => 4,
        Job::Act(_) => 5,
        Job::Ask(_) => 6,
        Job::Fetch { .. } | Job::Tool(Order::Get(..)) | Job::Hosts(..) | Job::Connect(..) => 7,
        Job::Tool(_) => 8,
        Job::Tables { .. } => 9,
    }
}
/// Jobs with the same number replace each other. The rest all run.
fn replaces(j: &Job) -> Option<u8> {
    match j {
        Job::History => Some(0),
        Job::Search(..) => Some(1),
        Job::Details { .. } => Some(2),
        Job::Compare { .. } => Some(3),
        Job::Find { .. } => Some(4),
        Job::Files => Some(5),
        Job::Pulse { .. } => Some(6),
        Job::Merge { .. } => Some(7),
        Job::Ask(_) => Some(8),
        Job::Ignored
        | Job::Colour { .. }
        | Job::Tables { .. }
        | Job::Act(_)
        | Job::Fetch { .. }
        | Job::Tool(_)
        | Job::Hosts(..)
        | Job::Connect(..) => None,
    }
}

/// What tells the app that a job broke off, so that nothing waits for its answer forever.
fn without_answer(job: &Job) -> Box<dyn FnOnce(String) -> Vec<Event>> {
    match job {
        Job::History => Box::new(|why| vec![Event::History(Err(why))]),
        Job::Pulse { review, .. } => {
            let review = *review;
            Box::new(move |why| review.then_some(Event::Review(Err(why))).into_iter().chain([Event::Pulsed { millis: 0 }]).collect())
        }
        Job::Search(_, f) => {
            let f = f.clone();
            Box::new(|why| vec![Event::Found(f, Err(why))])
        }
        Job::Details { id, .. } => {
            let id = *id;
            Box::new(move |why| vec![Event::Details(id, Err(why))])
        }
        Job::Compare { source, file } => {
            let (source, file) = (source.clone(), file.clone());
            Box::new(|why| vec![Event::Compared(source, file, Box::new(Compared { why: Some(why), ..Compared::default() }))])
        }
        Job::Merge { path, stages } => {
            let (path, stages) = (path.clone(), *stages);
            Box::new(move |why| vec![Event::Merge(path, stages, Box::new(Err(why)))])
        }
        Job::Find { run, .. } => {
            let run = *run;
            Box::new(move |why| vec![Event::Searched(run, Err(why))])
        }
        Job::Tables { tab, .. } => {
            let tab = *tab;
            Box::new(move |why| vec![Event::Tables(tab, Box::new(Err(why)))])
        }
        Job::Ask(a) => {
            let (run, usages) = (a.run, a.usages);
            Box::new(move |why| {
                if usages {
                    vec![Event::Used(run, false), Event::Broke(None, why)]
                } else {
                    vec![Event::Answered(run, String::new(), Answer::Nowhere(why))]
                }
            })
        }
        Job::Fetch { pack, .. } => {
            let pack = *pack;
            Box::new(move |why| vec![Event::Fetched(pack, Err(why))])
        }
        Job::Tool(Order::Get(t, _)) => {
            let t = *t;
            Box::new(move |why| vec![Event::Got(t, Err(why))])
        }
        Job::Tool(Order::Start(t, root, _)) => {
            let (t, root) = (*t, root.clone());
            Box::new(move |why| vec![Event::Started(t, root, Err(why))])
        }
        Job::Tool(Order::Check(c)) => {
            let t = c.tool;
            Box::new(move |why| vec![Event::Lost(t, why)])
        }
        Job::Connect(_, all) => {
            let all: Vec<Host> = all.iter().map(|f| f.host).collect();
            Box::new(|why| vec![Event::Connected(all.into_iter().map(|h| (h, Err(why.clone()))).collect())])
        }
        Job::Act(act) => {
            let act = act.clone();
            Box::new(|why| vec![Event::Done(act, Err(why))])
        }
        Job::Files => Box::new(|why| vec![Event::Broke(Some(Doing::Files), why)]),
        Job::Ignored | Job::Colour { .. } | Job::Hosts(..) | Job::Tool(Order::Seek(_) | Order::Stop(_)) => {
            Box::new(|why| vec![Event::Broke(None, why)])
        }
    }
}

/// Where something broke off. A job can have helping threads, and then the first place is the one that matters.
static BROKE_AT: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Notes where a job broke off, for the message about it. Only the hook for panics is told.
pub fn broke_off(p: &PanicHookInfo) {
    let place = |l: &Location| Some(format!("{}:{}", Path::new(l.file()).file_name()?.to_str()?, l.line()));
    if let (Some(at), Ok(mut all)) = (p.location().and_then(place), BROKE_AT.lock()) {
        all.push(at)
    }
}

impl Runner {
    pub fn new(
        root: PathBuf,
        repo: Option<Repo>,
        grammars: Arc<Grammars>,
        toolbox: Arc<Toolbox>,
        send: impl Fn(Event) + Send + Sync + Clone + 'static,
    ) -> Self {
        let lanes: Vec<Arc<Lane>> = (0..LANES).map(|_| Arc::default()).collect();
        for l in &lanes {
            let (l, send) = (l.clone(), send.clone());
            let (root, repo, grammars, toolbox) = (root.clone(), repo.clone(), grammars.clone(), toolbox.clone());
            std::thread::spawn(move || {
                let fresh = || Bench::new(root.clone(), repo.clone(), grammars.clone(), toolbox.clone());
                let mut bench = fresh();
                while let Some((job, stop)) = l.next() {
                    let sorry = without_answer(&job);
                    // A mistake in one job must not end all the others that would come after it on this thread.
                    if catch_unwind(AssertUnwindSafe(|| bench.run(job, &stop, &send))).is_err() {
                        // What it remembered may be half done.
                        bench = fresh();
                        let all = BROKE_AT.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default();
                        let at = all.first().map_or(String::new(), |at| format!(" ({at})"));
                        sorry(format!("This broke off because of a mistake in Hexcomb{at}. Everything else goes on"))
                            .into_iter()
                            .for_each(&send)
                    }
                }
            });
        }
        Runner { lanes }
    }
    pub fn submit(&self, job: Job) {
        let l = &self.lanes[lane(&job)];
        let mut w = l.state.lock().unwrap();
        let kind = replaces(&job);
        if kind.is_some() {
            w.jobs.retain(|(j, _)| replaces(j) != kind);
            if let Some((k, stop)) = &w.running
                && *k == kind
            {
                stop.store(true, Relaxed)
            }
        }
        w.jobs.push_back((job, Arc::default()));
        l.wake.notify_one();
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        for l in &self.lanes {
            let mut w = l.state.lock().unwrap();
            w.closed = true;
            w.jobs.clear();
            if let Some((_, s)) = &w.running {
                s.store(true, Relaxed)
            }
            l.wake.notify_one();
        }
    }
}
impl Lane {
    fn next(&self) -> Option<(Job, Arc<AtomicBool>)> {
        let mut w = self.state.lock().unwrap();
        w.running = None;
        loop {
            if w.closed {
                return None;
            }
            if let Some((j, s)) = w.jobs.pop_front() {
                w.running = Some((replaces(&j), s.clone()));
                return Some((j, s));
            }
            w = self.wake.wait(w).unwrap();
        }
    }
}
