//! The app itself: what is open, what each key does, and what arrives from background work.
mod actions;
mod answers;
mod input;
mod lists;

pub use lists::{tree, view, window};

use crate::{
    Area, Body, CommitWindow, Dialog, Doing, Field, Finder, Leads, Left, Mode, Moved, NONE, Pane, Picking, Pointer, ReviewWindow, Root,
    Spot, Tab, Task, Then, ToolView, Toolbox, TreeRow,
    connect::{Found, Places},
    count, edit,
    fetch::{Makers, Shop},
    jobs::{Act, Event, Job, Source},
    keys::{Cmd, Key, Keymap, Press, Scope, Terminal},
    menu::{self, Item},
};
use hexcomb_code::Grammars;
use hexcomb_git::{Commit, FileChange, Filter, Graph, Head, History, Id, Kind, Reader, Ref, RefKind, Repo, Track};
use hexcomb_review::{
    Notes,
    agents::{self, Agent},
};
use hexcomb_search::{Names, Ranker};
use hexcomb_text::{Buffer, Language, Move, Pack, clean};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct List {
    pub sel: usize,
    pub top: usize,
    /// The mouse wheel moved the view away while this row was selected. It stays there until the selection moves.
    pub loose: Option<usize>,
}
impl List {
    /// Which rows to draw.
    pub fn view(&mut self, rows: usize, h: usize) -> std::ops::Range<usize> {
        view(&mut self.sel, &mut self.top, &mut self.loose, rows, h)
    }
}
/// Something only the interface can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Copy(String),
    Paste,
}

pub struct Node {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchRow {
    Head,
    Group(RefKind, usize),
    Branch(usize),
}

#[derive(Default)]
pub struct LogWindow {
    pub history: Arc<History>,
    pub graph: Graph,
    /// Rows that belong to the branch that is checked out.
    pub mine: Vec<bool>,
    pub refs: Vec<Ref>,
    pub head: Head,
    pub labels: HashMap<usize, Vec<String>>,
    pub list: List,
    pub filter: Filter,
    pub loaded: bool,
    pub busy: bool,
    pub problem: Option<String>,
    pub(crate) seen: u64,
    pub(crate) whole: Option<Graph>,
    pub(crate) seek: Option<Id>,
    /// Where jumps along the lines started, for going back.
    pub(crate) back: Vec<Id>,
}

pub struct App {
    pub root: PathBuf,
    pub name: String,
    pub repo: Option<Repo>,
    pub(crate) reader: Option<Reader>,
    pub notes: Notes,
    pub(crate) state: Option<PathBuf>,
    pub term: Terminal,
    pub keymap: Keymap,
    pub size: (u16, u16),
    pub focus: Pane,
    pub mode: Mode,
    pub dialog: Option<Dialog>,
    pub quit: bool,
    pub note: Option<String>,
    /// What goes on in the background.
    pub tasks: Vec<Task>,
    pub grammars: Arc<Grammars>,
    /// Where grammars that aren't part of Hexcomb come from.
    pub shop: Arc<Shop>,
    /// Whether Hexcomb may get them by itself.
    pub downloads: bool,
    /// Those that didn't come, or that the user stopped. They are left alone until the next start.
    pub(crate) gave_up: HashSet<Pack>,
    pub toolbox: Arc<Toolbox>,
    /// The languages' own tools that this project could use.
    pub tools: Vec<ToolView>,
    /// Since when they are being offered.
    pub offer: Option<Instant>,
    /// How much memory this computer has, in bytes.
    pub computer: Option<u64>,
    /// When someone last pressed a key or used the mouse.
    pub(crate) last_key: Instant,
    pub jobs: Vec<Job>,
    pub effects: Vec<Effect>,
    pub(crate) clipboard: String,
    pub(crate) ids: u64,
    pub left: Option<Left>,
    pub last_left: Left,
    pub show_git: bool,
    pub max: Option<Area>,
    pub moved: Moved,
    /// Whether the mouse may be used. Off, the terminal keeps it for its own selection.
    pub mouse: bool,
    pub pointer: Pointer,
    /// Letters typed to jump within a list.
    pub find: String,
    pub(crate) last_find: String,
    pub tree: Vec<Node>,
    pub tree_list: List,
    pub colours: HashMap<String, Kind>,
    pub ignored: HashSet<String>,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub recent: Vec<String>,
    pub unified: bool,
    pub names: Arc<Names>,
    pub names_ready: bool,
    pub(crate) ranker: Ranker,
    pub finder: Finder,
    pub leads: Leads,
    /// The names to choose from on a line of a comparison.
    pub(crate) named: Vec<crate::Named>,
    /// Places to go back to, and those left by going back.
    pub(crate) trail: Vec<crate::leads::Step>,
    pub(crate) ahead: Vec<crate::leads::Step>,
    pub log: LogWindow,
    pub(crate) commits: RefCell<HashMap<Id, Rc<Commit>>>,
    pub branch_rows: Vec<BranchRow>,
    pub branch_list: List,
    pub(crate) closed: HashSet<RefKind2>,
    pub tracking: Vec<Track>,
    pub details: HashMap<Id, Vec<FileChange>>,
    pub file_rows: Vec<TreeRow>,
    pub file_list: List,
    pub message_top: usize,
    pub review: ReviewWindow,
    pub commit: CommitWindow,
    /// A merge or rebase that Git has started and that waits for the user.
    pub unfinished: Option<hexcomb_git::Unfinished>,
    /// Files whose conflicts were resolved here since the merge began.
    pub(crate) resolved: Vec<String>,
    /// Go to the next conflict as soon as Git's new state is known: one without these, which were just resolved.
    pub(crate) go_on: Option<Vec<(String, Option<hexcomb_git::Stages>)>>,
    /// The user knows that a merge is waiting.
    pub(crate) told: bool,
    pub(crate) next_look: Instant,
    /// What the agents on this computer say they are doing.
    pub agents: Vec<Agent>,
    /// The worktree whose agent began to wait last, and what was said about it at the edge of the screen.
    pub(crate) awaited: Option<(PathBuf, String)>,
    pub(crate) next_listen: Instant,
    pub(crate) looking: bool,
    pub(crate) first_review: bool,
    /// Open the first change to review in this folder as soon as it is known.
    pub(crate) beside: bool,
    asked_trust: bool,
    /// Where to look for the programs of agents. Only the real program sets this, so no test can reach what the user has.
    pub places: Option<Places>,
    /// The programs without the plugin that the user will be asked about at a quiet moment.
    pub(crate) ask_hosts: Vec<Found>,
    /// Those that the user has been asked about. Nobody is asked twice.
    pub(crate) asked_hosts: Vec<String>,
}
type RefKind2 = u8;

/// How often Hexcomb looks for changes made by others, at most. It slows down if looking takes long.
const LOOK: Duration = Duration::from_secs(3);
/// How often it reads what the agents say. That is a few tiny files, so it never has to slow down.
const LISTEN: Duration = Duration::from_secs(2);

impl App {
    /// Opens a project. `state` is where Hexcomb keeps its own notes, and `None` means they can't be kept.
    pub fn new(root: PathBuf, repo: Option<Repo>, state: Option<PathBuf>, term: Terminal, keymap: Keymap) -> Self {
        let name = root.file_name().map_or("project".into(), |n| clean(&n.to_string_lossy()));
        let notes = match (&state, &repo) {
            (Some(s), Some(r)) => Notes::open(s, r.common()),
            _ => Notes::default(),
        };
        if let Some(r) = &repo {
            r.trust(notes.trusted())
        }
        let helpers = state.as_ref().map(|s| s.join("grammars").join(hexcomb_code::VERSION.to_string()));
        let toolbox = Toolbox::new(state.as_ref().map(|s| s.join("tools")), Makers::ours(), root.clone(), repo.is_some());
        let agents = state.as_ref().map(|s| agents::all(s, chrono::Utc::now().timestamp())).unwrap_or_default();
        let mut a = App {
            reader: repo.as_ref().map(Repo::reader),
            commit: CommitWindow {
                status: vec![],
                rows: vec![],
                list: List::default(),
                message: Buffer::new(notes.draft()),
                amend: false,
                loaded: false,
                spot: Spot::Text,
            },
            root,
            name,
            repo,
            notes,
            state,
            term,
            keymap,
            size: (120, 40),
            focus: Pane::Project,
            mode: Mode::Work,
            dialog: None,
            quit: false,
            note: None,
            tasks: vec![],
            grammars: Arc::new(Grammars::new(helpers)),
            shop: Arc::new(Shop::ours()),
            downloads: true,
            gave_up: HashSet::new(),
            toolbox: Arc::new(toolbox),
            tools: vec![],
            offer: None,
            computer: None,
            last_key: Instant::now(),
            jobs: vec![],
            effects: vec![],
            clipboard: String::new(),
            ids: 0,
            left: Some(Left::Project),
            last_left: Left::Project,
            show_git: true,
            max: None,
            moved: Moved::default(),
            mouse: true,
            pointer: Pointer::default(),
            find: String::new(),
            last_find: String::new(),
            tree: vec![],
            tree_list: List::default(),
            colours: HashMap::new(),
            ignored: HashSet::new(),
            tabs: vec![],
            tab: 0,
            recent: vec![],
            unified: false,
            names: Arc::default(),
            names_ready: false,
            ranker: Ranker::default(),
            finder: Finder::default(),
            leads: Leads::default(),
            named: vec![],
            trail: vec![],
            ahead: vec![],
            log: LogWindow::default(),
            commits: RefCell::default(),
            branch_rows: vec![],
            branch_list: List::default(),
            closed: HashSet::new(),
            tracking: vec![],
            details: HashMap::new(),
            file_rows: vec![],
            file_list: List::default(),
            message_top: 0,
            review: ReviewWindow::default(),
            unfinished: None,
            resolved: vec![],
            go_on: None,
            told: false,
            next_look: Instant::now(),
            agents,
            awaited: None,
            next_listen: Instant::now(),
            looking: false,
            first_review: true,
            beside: false,
            asked_trust: false,
            places: None,
            ask_hosts: vec![],
            asked_hosts: vec![],
        };
        a.read_settings();
        a.tree = a.children("", 0);
        a.read_names();
        if a.repo.is_none() {
            a.show_git = false;
            a.log.loaded = true
        } else {
            a.focus = Pane::Log;
            a.read_history();
            a.begin(Doing::Review, "Looking for work to review", None);
            a.jobs.extend([Job::Ignored, Job::Pulse { seen: 0, status: true, review: true }]);
            a.looking = true;
            if !a.notes.trusted() {
                a.ask_trust()
            }
        }
        if let (true, Some(f)) = (a.notes.damaged(), a.notes.file()) {
            a.say(format!("The marks and comments for this project can't be read. The damaged file is kept: {}", f.display()))
        }
        a
    }

    // ---- Small helpers ------------------------------------------------------------------------------------------
    pub fn say(&mut self, t: impl Into<String>) {
        self.note = Some(clean(t.into().lines().next().unwrap_or("")))
    }
    pub(crate) fn now(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
    /// The window the user is in, or is pointing at in navigation mode.
    pub fn here(&self) -> Pane {
        if let Mode::Nav { at } = self.mode { at } else { self.focus }
    }
    pub fn key_for(&self, c: Cmd) -> String {
        self.keymap.shown(c, &self.term).map_or_else(|| format!("{} in the menu", c.name()), String::from)
    }
    pub fn trusted(&self) -> bool {
        self.repo.as_ref().is_none_or(Repo::trusted)
    }
    pub(crate) fn act(&mut self, a: Act) {
        if !self.trusted() {
            return self.ask_trust();
        }
        let doing = a.doing();
        if !doing.is_empty() {
            if let Some(t) = self.doing(Doing::Act) {
                let t = format!("Please wait. {}", t.name);
                return self.say(t);
            }
            self.begin(Doing::Act, doing, None)
        }
        self.jobs.push(Job::Act(a))
    }
    pub(crate) fn read_names(&mut self) {
        self.begin(Doing::Files, "Reading the names of all files", None);
        self.jobs.push(Job::Files)
    }
    pub(crate) fn read_history(&mut self) {
        self.begin(Doing::History, "Reading the history", None);
        self.jobs.push(Job::History)
    }
    pub(crate) fn ask_trust(&mut self) {
        // Someone who chose to look around safely must not give trust away with a quick Enter later.
        let at = usize::from(std::mem::replace(&mut self.asked_trust, true));
        let d = Dialog::new(
            format!("Trust {}?", self.name),
            "Projects can have programs of their own that run on your computer, such as Git hooks when you commit, or their own version of a language's tool.\n\nIf you know where this project comes from, trust it to use everything. If not, look around safely: you can read and review all of it, and nothing in it can run.",
            vec![("Trust Project", Then::Trust(true)), ("Look Around Safely", Then::Trust(false)), ("Quit", Then::Quit)],
        );
        self.dialog = Some(Dialog { at, ..d });
    }

    // ---- Settings -----------------------------------------------------------------------------------------------
    /// The sizes of the windows and the use of the mouse are remembered for all projects.
    fn read_settings(&mut self) {
        let Some(f) = self.state.as_ref().map(|s| s.join("settings.json")) else { return };
        let v: serde_json::Value = std::fs::read(f).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let n = |k: &str| v["sizes"][k].as_i64().unwrap_or(0).clamp(-1000, 1000) as i16;
        self.mouse = v["mouse"].as_bool().unwrap_or(true);
        self.downloads = v["downloads"].as_bool().unwrap_or(true);
        self.asked_hosts = v["asked"].as_array().into_iter().flatten().filter_map(|a| Some(a.as_str()?.into())).collect();
        self.moved = Moved {
            left: n("left"),
            git: n("git"),
            branches: n("branches"),
            files: n("files"),
            message: n("message"),
            details: n("details"),
        }
    }
    pub(crate) fn keep_settings(&mut self) {
        let Some(d) = &self.state else { return };
        let m = self.moved;
        let sizes = serde_json::json!({
            "left": m.left, "git": m.git, "branches": m.branches, "files": m.files, "message": m.message, "details": m.details
        });
        let text =
            serde_json::json!({ "mouse": self.mouse, "downloads": self.downloads, "asked": self.asked_hosts, "sizes": sizes }).to_string();
        let done = std::fs::create_dir_all(d).and_then(|()| crate::disk::write(&d.join("settings.json"), text.as_bytes()));
        if let Err(e) = done {
            self.say(format!("Your settings could not be saved: {e}"))
        }
    }

    // ---- Keeping up with changes made elsewhere -----------------------------------------------------------------
    pub(crate) fn look_soon(&mut self) {
        self.next_look = Instant::now();
        self.next_listen = self.next_look;
        self.looking = false
    }
    /// When `tick` next has something to do.
    pub fn next_tick(&self) -> Instant {
        let look = if self.looking { Instant::now() + LOOK } else { self.next_look };
        [self.next_reveal(), self.offer_ends(), Some(self.next_listen)].into_iter().flatten().fold(look, Instant::min)
    }
    /// Looks for changes made by agents or other programs. The interface calls this when `next_tick` comes round.
    pub fn tick(&mut self) {
        self.offer_hosts();
        if Instant::now() >= self.next_listen {
            self.look_at_agents();
            self.next_listen = Instant::now() + LISTEN
        }
        if self.looking || Instant::now() < self.next_look {
            return;
        }
        self.check_files();
        // Another window may have marked something, or an agent may have taken the comments.
        if self.notes.look_again() {
            (0..self.tabs.len()).for_each(|i| self.line_up(i))
        }
        self.tools_tick();
        self.next_look = Instant::now() + LOOK;
        if self.repo.is_none() {
            return;
        }
        self.looking = true;
        self.jobs.push(Job::Pulse {
            seen: self.log.seen,
            status: true,
            review: self.left == Some(Left::Review)
                || !self.review.loaded
                || self.tabs.iter().any(|t| t.diff().is_some_and(|d| matches!(d.source, Source::Review { .. }))),
        })
    }
    /// How many files have changes to commit, for the edge of the screen.
    pub fn waiting(&self) -> String {
        count(self.commit.status.len(), "file")
    }
}

/// The names shown next to commits. A branch and its remote twin share one label, as in "origin & main".
pub(crate) fn labels(refs: &[Ref], h: &History) -> HashMap<usize, Vec<String>> {
    let mut at: HashMap<usize, Vec<&Ref>> = HashMap::new();
    for r in refs {
        if let Some(i) = h.row(r.target) {
            at.entry(i).or_default().push(r)
        }
    }
    at.into_iter()
        .map(|(i, here)| {
            let twin = |r: &Ref| here.iter().find(|x| x.kind == RefKind::Remote && x.name.split_once('/').is_some_and(|n| n.1 == r.name));
            let mut out = vec![];
            for r in &here {
                match r.kind {
                    RefKind::Local => out.push(match twin(r) {
                        Some(t) => format!("{} & {}", t.name.split_once('/').unwrap().0, r.name),
                        None => r.name.clone(),
                    }),
                    RefKind::Remote
                        if here.iter().any(|x| x.kind == RefKind::Local && r.name.split_once('/').is_some_and(|n| n.1 == x.name)) => {}
                    _ => out.push(r.name.clone()),
                }
            }
            (i, out.iter().map(|n| clean(n)).collect())
        })
        .collect()
}

/// A date the way JetBrains writes it: minutes ago, today, yesterday, or the day itself.
pub fn when(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let (Some(d), now) = (Local.timestamp_opt(t, 0).single(), Local::now()) else { return String::new() };
    let mins = (now - d).num_minutes();
    let days = (now.date_naive() - d.date_naive()).num_days();
    if (0..1).contains(&mins) {
        "Just now".into()
    } else if (1..60).contains(&mins) {
        format!("{} ago", count(mins as usize, "minute"))
    } else if days == 0 {
        d.format("Today %-I:%M %p").to_string()
    } else if days == 1 {
        d.format("Yesterday %-I:%M %p").to_string()
    } else {
        d.format("%-d %b %Y, %-I:%M %p").to_string()
    }
}
pub fn full_date(t: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(t, 0).single().map_or(String::new(), |d| d.format("%-d %b %Y at %-I:%M %p").to_string())
}

/// Moves a caret to the end, for text that was filled in for the user.
pub fn at_end(b: &mut Buffer) {
    b.go(Move::Bottom, false)
}
