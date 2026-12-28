//! Slow work, done away from the screen. A small, fixed number of threads each take one kind of job.
mod act;
mod compare;
mod run;
mod threads;
mod work;

pub(crate) use compare::comparable;
pub use threads::{Runner, broke_off};

use crate::{
    FileAct, Outcome, Part,
    callers::{self, Users, WhoUses},
    connect::{self, Host, Places},
    disk,
    fetch::Shop,
    leads::{self, Ask},
    paper::{Paper, Papers},
    tables::{self, Version},
    tasks::Doing,
    tools::{Checked, Order, Toolbox},
};
use act::act_on;
use compare::{compare, new_mistakes, three};
use hexcomb_code::{Answer, Grammars, Item, Mistake, Place};
use hexcomb_diff::{Change, Merge, changes};
use hexcomb_git::{
    FileChange, Filter, Graph, Head, History, Id, Kind, Ref, RefKind, Repo, Stage, Stages, Status, Track, Unfinished, Worktree,
};
use hexcomb_review::{Print, prints};
use hexcomb_search::{Hit, Names, Query, Total};
use hexcomb_text::{Colours, Language, Text};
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
    time::Duration,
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
    /// Finds who uses the functions that a comparison changes.
    Users(Box<WhoUses>),
    /// Downloads a grammar.
    Fetch {
        part: Part,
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
    /// A change to files, with or without Git.
    Change(Box<FileAct>),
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
    Files(Names, Vec<Part>, Vec<Tool>),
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
    Fetching(Part, u64),
    Fetched(Part, Result<(), String>),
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
    /// Who uses the functions that a comparison in a tab changes, for one state of the work. With the time it took, that was all.
    Users(u64, u64, Vec<Users>, Option<Duration>),
    Done(Act, Result<String, String>),
    MergeChecked(Act, Vec<String>),
    Changed(Box<FileAct>, Result<Outcome, String>),
    /// What came of things that were on their way to another disk when an earlier Hexcomb ended.
    Recovered(Vec<String>),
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

impl Bench {
    pub fn new(root: PathBuf, repo: Option<Repo>, grammars: Arc<Grammars>, toolbox: Arc<Toolbox>) -> Self {
        Bench { root, repo, grammars, toolbox, known: HashMap::new() }
    }
}

/// The most results a search in files keeps.
pub const MOST_HITS: usize = 5000;
