//! The app itself: what is open, what each key does, and what arrives from background work.
mod actions;
mod answers;
mod input;
mod lists;

pub use lists::{tree, view, window};

use crate::{
    Area, Body, BranchRow, CommitWindow, Dialog, Doing, Field, FileStep, Finder, Leads, Left, LogWindow, Merging, Mode, NONE, Pane, Part,
    Picking, Pointer, ProjectWindow, ReviewWindow, Root, Settings, Spot, Stop, Tab, Task, Then, ToolView, Toolbox, TreeRow, Windows,
    beside::Opens,
    connect::{Found, Places},
    count, edit,
    fetch::{Makers, Shop},
    jobs::{Act, Event, Job, Source},
    keys::{Cmd, Key, Keymap, Press, Scope, Terminal},
    menu::{self, Item},
    packs,
};
use hexcomb_code::Grammars;
use hexcomb_git::{Filter, Repo};
use hexcomb_review::{
    Notes,
    agents::{self, Agent},
};
use hexcomb_search::{Names, Ranker};
use hexcomb_text::{Buffer, Language, Move, clean};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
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

pub struct App {
    pub root: PathBuf,
    pub name: String,
    pub repo: Option<Repo>,
    pub notes: Notes,
    pub(crate) state: Option<PathBuf>,
    pub term: Terminal,
    pub keymap: Keymap,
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
    /// Those that didn't come, or that the user stopped. They are left alone until the next start.
    pub(crate) gave_up: HashSet<Part>,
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
    pub windows: Windows,
    pub settings: Settings,
    pub pointer: Pointer,
    /// Letters typed to jump within a list.
    pub find: String,
    pub(crate) last_find: String,
    pub project: ProjectWindow,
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
    /// What was done to files here, for taking it back.
    pub(crate) steps: Vec<FileStep>,
    pub log: LogWindow,
    pub review: ReviewWindow,
    pub commit: CommitWindow,
    pub merging: Merging,
    pub(crate) next_look: Instant,
    /// What the agents on this computer say they are doing.
    pub agents: Vec<Agent>,
    /// The worktree whose agent began to wait last, and what was said about it at the edge of the screen.
    pub(crate) awaited: Option<(PathBuf, String)>,
    pub(crate) next_listen: Instant,
    pub(crate) looking: bool,
    /// When to look at everybody's work although the Review window isn't open, so that its icon tells the truth.
    next_review: Instant,
    /// Files came or went since their names were read. In a large project reading them takes a moment, so it isn't done all the time.
    pub(crate) names_old: bool,
    next_names: Instant,
    /// The state of the user's own changes, for noticing that they are different.
    pub(crate) own_work: u64,
    /// When to look again who uses what an open comparison changes, and what stops the look that is going on.
    pub(crate) next_users: Instant,
    pub(crate) users_stop: Arc<AtomicBool>,
    /// The tab and the state of the work that this question is about, until the answer is complete.
    pub(crate) users_wait: Option<(u64, u64)>,
    /// What to open when the first look at everybody's work comes back.
    pub(crate) opens: Opens,
    asked_trust: bool,
    /// Where to look for the programs of agents. Only the real program sets this, so no test can reach what the user has.
    pub places: Option<Places>,
    /// The programs without the plugin that the user will be asked about at a quiet moment.
    pub(crate) ask_hosts: Vec<Found>,
}

/// How often Hexcomb looks for changes made by others, at most. It slows down if looking takes long.
const LOOK: Duration = Duration::from_secs(3);
/// How often it looks for new work while nobody looks at the Review window.
const REVIEW: Duration = Duration::from_secs(30);
/// How often the names of all files are read at most, if files come and go all the time.
const NAMES: Duration = Duration::from_secs(10);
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
            r.trust(if r.knows_folder() { notes.trusted() } else { notes.trusts_folder(r.root()) })
        }
        let helpers = state.as_ref().map(|s| s.join("grammars").join(hexcomb_code::VERSION.to_string()));
        let grammars = Grammars::new(helpers);
        packs::move_the_reader(&grammars);
        let toolbox = Toolbox::new(state.as_ref().map(|s| s.join("tools")), Makers::ours(), root.clone(), repo.is_some());
        let agents = state.as_ref().map(|s| agents::all(s, chrono::Utc::now().timestamp())).unwrap_or_default();
        let settings = Settings::read(state.as_deref());
        let mut a = App {
            log: LogWindow::new(repo.as_ref()),
            commit: CommitWindow {
                status: vec![],
                rows: vec![],
                list: List::default(),
                message: Buffer::new(notes.draft()),
                amend: false,
                loaded: false,
                spot: Spot::Text,
            },
            project: ProjectWindow::new(root.clone()),
            root,
            name,
            repo,
            notes,
            state,
            term,
            keymap,
            focus: Pane::Project,
            mode: Mode::Work,
            dialog: None,
            quit: false,
            note: None,
            tasks: vec![],
            grammars: Arc::new(grammars),
            shop: Arc::new(Shop::ours()),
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
            windows: Windows::new(settings.moved),
            settings,
            pointer: Pointer::default(),
            find: String::new(),
            last_find: String::new(),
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
            steps: vec![],
            review: ReviewWindow::default(),
            merging: Merging::default(),
            next_look: Instant::now(),
            agents,
            awaited: None,
            next_listen: Instant::now(),
            looking: false,
            next_review: Instant::now() + REVIEW,
            names_old: false,
            next_names: Instant::now(),
            own_work: 0,
            next_users: Instant::now(),
            users_stop: Arc::default(),
            users_wait: None,
            opens: Opens::Waiting,
            asked_trust: false,
            places: None,
            ask_hosts: vec![],
        };
        a.read_names();
        if a.repo.is_none() {
            a.windows.show_git = false;
            a.log.loaded = true
        } else {
            a.read_history();
            a.begin(Doing::Review, "Looking for work to review", None);
            a.jobs.extend([Job::Ignored, Job::Pulse { seen: 0, status: true, review: true }]);
            a.looking = true;
            if !a.trusted() {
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
        (self.names_old, self.next_names) = (false, Instant::now() + NAMES);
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
        // Whoever has got such a folder from somewhere should know what it does.
        let other = self.repo.as_ref().filter(|r| !r.knows_folder());
        let other = other.map(|r| {
            format!(
                "Its Git repository is somewhere else, in {}, and the two don't name each other. Trust this only if you know why.\n\n",
                clean(&r.common().to_string_lossy())
            )
        });
        let d = Dialog::new(
            format!("Trust {}?", self.name),
            other.unwrap_or_default()
                + "Projects can have programs of their own that run on your computer, such as Git hooks when you commit, or their own version of a language's tool.\n\nIf you know where this project comes from, trust it to use everything. If not, look around safely: you can read and review all of it, and nothing in it can run.",
            vec![("Trust Project", Then::Trust(true)), ("Look Around Safely", Then::Trust(false)), ("Quit", Then::Quit)],
        );
        self.dialog = Some(Dialog { at, ..d });
    }

    pub(crate) fn keep_settings(&mut self) {
        let Some(d) = &self.state else { return };
        self.settings.moved = self.windows.moved;
        if let Err(e) = self.settings.keep(d) {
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
        self.mind_users();
        self.offer_hosts();
        if Instant::now() >= self.next_listen {
            self.look_at_agents();
            self.next_listen = Instant::now() + LISTEN
        }
        if self.looking || Instant::now() < self.next_look {
            return;
        }
        self.check_files();
        if self.project.is_old() {
            self.project.reload();
            self.names_old = true
        }
        if self.names_old && Instant::now() >= self.next_names {
            self.read_names()
        }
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
        let review = self.windows.left == Some(Left::Review)
            || !self.review.loaded
            || Instant::now() >= self.next_review
            || self.tabs.iter().any(|t| t.diff().is_some_and(|d| matches!(d.source, Source::Review { .. })));
        if review {
            self.next_review = Instant::now() + REVIEW
        }
        self.jobs.push(Job::Pulse { seen: self.log.seen, status: true, review })
    }
    /// How many files have changes to commit, for the edge of the screen.
    pub fn waiting(&self) -> String {
        count(self.commit.status.len(), "file")
    }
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
