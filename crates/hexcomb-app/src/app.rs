//! The app itself: what is open, what each key does, and what arrives from background work.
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
            r.trust(if r.knows_folder() { notes.trusted() } else { notes.trusts_folder(r.root()) })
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

    // ---- Keys ---------------------------------------------------------------------------------------------------
    pub fn press(&mut self, p: Press) {
        self.last_key = Instant::now();
        self.press_key(p);
        self.mind_reader();
        self.mind_tools()
    }
    fn press_key(&mut self, p: Press) {
        self.note = None;
        // The first Esc closes the offer in the corner, and nothing else.
        if p == Key::Esc.into() && self.offering() {
            self.offer = None;
            return;
        }
        self.pointer.let_go();
        // Someone who goes on doesn't want to be taken elsewhere a moment later.
        if matches!(self.mode, Mode::Work) {
            self.drop_question()
        }
        if self.dialog.is_some() {
            return self.dialog_key(p);
        }
        if let Some(c) = self.keymap.find(Scope::Always, p) {
            let again = matches!((&self.mode, c), (Mode::Menu { .. }, Cmd::Menu) | (Mode::Nav { .. }, Cmd::Nav));
            if again {
                self.mode = Mode::Work
            } else {
                self.run(c)
            }
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Work) {
            Mode::Work => {
                self.follow();
                self.work_key(p)
            }
            Mode::Nav { at } => self.nav_key(at, p),
            Mode::Menu { root, path } => self.menu_key(root, path, p.key),
            Mode::Pick { what, field, sel, hits } => self.pick_key(what, field, sel, hits, p),
            Mode::Find => self.finder_key(p),
            Mode::Leads => self.leads_key(p),
            Mode::Tasks { sel } => self.tasks_key(sel, p),
            Mode::Tools { sel } => self.tools_key(sel, p),
            Mode::Record { top } => self.record_key(top, p),
            Mode::Help { top } => match p.key {
                Key::Down => self.mode = Mode::Help { top: top + 1 },
                Key::Up => self.mode = Mode::Help { top: top.saturating_sub(1) },
                Key::PageDown => self.mode = Mode::Help { top: top + 10 },
                Key::PageUp => self.mode = Mode::Help { top: top.saturating_sub(10) },
                _ => {}
            },
        }
    }

    pub fn paste(&mut self, s: &str) {
        if let Some(d) = &mut self.dialog {
            if let (Some(f), true) = (&mut d.field, d.in_field) {
                f.paste(s)
            }
            return;
        }
        match &mut self.mode {
            Mode::Pick { what, field, sel, hits } => {
                field.paste(s);
                let (what, q) = (*what, field.value());
                *sel = 0;
                *hits = vec![];
                let h = self.matches(what, &q);
                if let Mode::Pick { hits, .. } = &mut self.mode {
                    *hits = h
                }
            }
            Mode::Find => {
                self.finder.field.paste(s);
                self.search()
            }
            Mode::Leads => self.leads_paste(s),
            Mode::Work => match self.focus {
                Pane::Editor => self.change(|b| b.insert(s)),
                Pane::Message if self.commit.spot == Spot::Text => self.commit.message.insert(s),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn nav_key(&mut self, at: Pane, p: Press) {
        let stay = |a: &mut App, at| a.mode = Mode::Nav { at };
        match p.key {
            Key::Enter => self.go(at),
            Key::Esc => {}
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let to = self.neighbour(at, p.key).unwrap_or(at);
                stay(self, to)
            }
            Key::Tab => {
                let all: Vec<Pane> = self.layout_at(at);
                let i = all.iter().position(|x| *x == at).unwrap_or(0);
                let n = all.len().max(1);
                let to = all.get((i + if p.shift { n - 1 } else { 1 }) % n).copied().unwrap_or(at);
                stay(self, to)
            }
            Key::Char(c) => match c.to_ascii_lowercase() {
                '1' => self.go(Pane::Project),
                '2' => self.go(Pane::Review),
                '9' => self.go(Pane::Log),
                '0' => self.go(Pane::Commit),
                'e' => self.go(Pane::Editor),
                'm' => self.run(Cmd::Menu),
                '/' => self.run(Cmd::GoToFile),
                'f' => self.run(Cmd::FindInFiles),
                'a' => self.run(Cmd::FindAction),
                'r' => self.run(Cmd::Recent),
                's' => self.run(Cmd::Structure),
                't' => self.run(Cmd::Tasks),
                'l' => self.run(Cmd::Tools),
                '?' | 'h' => self.run(Cmd::Help),
                'q' => self.run(Cmd::Quit),
                '.' => {
                    self.go(at);
                    self.run(Cmd::Context)
                }
                'z' => {
                    self.max = if self.max.is_some() { None } else { Some(at.area()) };
                    stay(self, at)
                }
                'x' => {
                    let to = if at == Pane::Editor {
                        at
                    } else {
                        self.hide(at.area());
                        Pane::Editor
                    };
                    stay(self, to)
                }
                c @ ('+' | '=' | '-') => {
                    // What is on screen depends on the window pointed at, so that comes first.
                    stay(self, at);
                    self.grow(at, if c == '-' { -2 } else { 2 });
                    self.keep_settings()
                }
                _ => stay(self, at),
            },
            _ => stay(self, at),
        }
    }
    pub(crate) fn layout_at(&mut self, at: Pane) -> Vec<Pane> {
        self.mode = Mode::Nav { at };
        self.layout().into_iter().map(|p| p.0).collect()
    }

    pub(crate) fn menu_key(&mut self, root: Root, mut path: Vec<usize>, key: Key) {
        let items = menu::level(root.items(), &path);
        let sel = *path.last().unwrap();
        let n = menu::MENUS.len();
        let step = |from: usize, by: usize| {
            let mut i = if from != NONE {
                from
            } else if by == 1 {
                items.len() - 1
            } else {
                0
            };
            loop {
                i = (i + by) % items.len();
                if !matches!(items[i], Item::Line) {
                    return i;
                }
            }
        };
        let bar = |by: usize| match root {
            Root::Bar(i) => Some(Mode::Menu { root: Root::Bar((i + by) % n), path: vec![NONE] }),
            _ => None,
        };
        match key {
            Key::Down => *path.last_mut().unwrap() = step(sel, 1),
            Key::Up => *path.last_mut().unwrap() = step(sel, items.len() - 1),
            Key::Home => *path.last_mut().unwrap() = step(NONE, 1),
            Key::End => *path.last_mut().unwrap() = step(NONE, items.len() - 1),
            Key::Right => {
                if let Some(Item::Sub(..)) = items.get(sel) {
                    path.push(0)
                } else if let Some(m) = bar(1) {
                    self.mode = m;
                    return;
                }
            }
            Key::Left => {
                if path.len() > 1 {
                    path.pop();
                } else if let Some(m) = bar(n - 1) {
                    self.mode = m;
                    return;
                }
            }
            Key::Esc => {
                if path.len() < 2 {
                    return;
                }
                path.pop();
            }
            Key::Enter => match items.get(sel) {
                None => *path.last_mut().unwrap() = step(NONE, 1),
                Some(Item::Run(c)) => match self.why_not(*c) {
                    None => return self.run(*c),
                    Some(why) => self.say(why),
                },
                Some(Item::Sub(..)) => path.push(0),
                Some(i) => self.say(format!("“{}” is planned, but not here yet", i.name())),
            },
            Key::Char(c) => {
                if let Some(i) = (1..=items.len())
                    .map(|d| (if sel == NONE { items.len() - 1 } else { sel } + d) % items.len())
                    .find(|i| items[*i].name().to_lowercase().starts_with(c.to_ascii_lowercase()))
                {
                    *path.last_mut().unwrap() = i
                }
            }
            _ => {}
        }
        self.mode = Mode::Menu { root, path };
    }

    /// Why an action can't be used right now, if it can't.
    pub fn why_not(&self, c: Cmd) -> Option<&'static str> {
        let (file, diff) = (self.tab().is_some_and(|t| t.file().is_some()), self.tab().and_then(Tab::diff));
        let writes = diff.is_some_and(crate::DiffView::writes);
        let merge = self.tab().is_some_and(|t| t.merge().is_some());
        let no = |bad: bool, why| bad.then_some(why);
        match c {
            // In the Git window, this is the filter of the log.
            Cmd::Find if self.focus.area() == Area::Git => no(self.repo.is_none(), "This folder isn't a Git project"),
            Cmd::Undo | Cmd::Redo | Cmd::Save if merge || diff.is_some_and(|d| d.edit.is_some()) => None,
            Cmd::Cut | Cmd::Paste | Cmd::SelectAll | Cmd::Duplicate | Cmd::DeleteLine | Cmd::Comment if writes => None,
            Cmd::Undo
            | Cmd::Redo
            | Cmd::Cut
            | Cmd::Paste
            | Cmd::SelectAll
            | Cmd::Duplicate
            | Cmd::DeleteLine
            | Cmd::Comment
            | Cmd::Save => no(!file && self.focus != Pane::Message, "Open a file first"),
            Cmd::GoToLine | Cmd::Find | Cmd::FindNext | Cmd::FindPrev | Cmd::CloseTab | Cmd::Definition | Cmd::Usages => {
                no(self.tabs.is_empty(), "Open a file first")
            }
            Cmd::NextError | Cmd::PrevError => no(!file && diff.is_none(), "Open a file first"),
            Cmd::Structure => no(!file, "Open a file first"),
            Cmd::NextDiff | Cmd::PrevDiff | Cmd::Unified if merge => None,
            Cmd::TakeYours | Cmd::TakeTheirs | Cmd::TakeBoth | Cmd::WritePart => no(!merge, "Open a file with conflicts first"),
            Cmd::FileYours | Cmd::FileTheirs => no(self.conflicts().next().is_none(), "There are no conflicts to resolve"),
            Cmd::FinishMerge | Cmd::CancelMerge => {
                no(!self.unfinished.as_ref().is_some_and(|u| u.what == hexcomb_git::What::Merge), "No merge is waiting to be finished")
            }
            Cmd::NextDiff | Cmd::PrevDiff | Cmd::Unified | Cmd::EditSource | Cmd::EditHere | Cmd::TakeBack | Cmd::Mark => {
                no(diff.is_none(), "Open a comparison first: choose a commit or some work, then a file")
            }
            Cmd::AddComment => {
                no(!diff.is_some_and(|d| matches!(d.source, Source::Review { .. })), "Open a file from the Review window first")
            }
            Cmd::WholeRow => no(self.record().is_none(), "Go to a row of a database or a spreadsheet first"),
            Cmd::Trust => no(self.trusted(), "This project is already trusted"),
            Cmd::FilterClear => no(self.log.filter.is_empty(), "The log already shows everything"),
            Cmd::Review
            | Cmd::CommitWindow
            | Cmd::Git
            | Cmd::NextToReview
            | Cmd::MarkFile
            | Cmd::MarkAll
            | Cmd::CopyComments
            | Cmd::ClearComments
            | Cmd::MergeReviewed
            | Cmd::Resolve
            | Cmd::Rollback
            | Cmd::Push
            | Cmd::Update
            | Cmd::Fetch
            | Cmd::Branches
            | Cmd::NewBranch
            | Cmd::SwitchBranch
            | Cmd::MergeBranch
            | Cmd::CurrentBranch
            | Cmd::ChangedFiles
            | Cmd::FullMessage
            | Cmd::ParentCommit
            | Cmd::ChildCommit
            | Cmd::MergedCommit
            | Cmd::JumpBack
            | Cmd::CopyId
            | Cmd::FilterText
            | Cmd::FilterUser
            | Cmd::FilterBranch
            | Cmd::FilterPath
            | Cmd::FilterDays => no(self.repo.is_none(), "This folder isn't a Git project"),
            _ => None,
        }
    }

    pub(crate) fn work_key(&mut self, p: Press) {
        let (mac, page) = (self.term.mac, self.page(Pane::Editor));
        let writing = self.focus == Pane::Message && self.commit.spot == Spot::Text;
        let is_diff = self.tab().is_some_and(|t| t.diff().is_some());
        let is_merge = self.tab().is_some_and(|t| t.merge().is_some());
        let writes = self.focus == Pane::Editor && self.tab().and_then(Tab::diff).is_some_and(crate::DiffView::writes);
        let in_file = self.focus == Pane::Editor && (!is_diff || writes) && !is_merge && !self.tabs.is_empty();
        if in_file || writing {
            if let Some(c) = self.keymap.find(Scope::Text, p) {
                return self.run(c);
            }
            // Option with an arrow moves by word on a Mac. Elsewhere Alt with an arrow changes tab.
            if mac && p.alt && matches!(p.key, Key::Left | Key::Right) {
                if writing {
                    edit(&mut self.commit.message, p, true, 5, mac);
                } else {
                    self.look_or_edit(p, page)
                }
                return;
            }
        }
        // While someone writes in a comparison, only keys that don't type anything still mean something else.
        let types = writes && !p.ctrl && !p.alt && !matches!(p.key, Key::F(_));
        if self.focus == Pane::Editor && is_diff && !types {
            let undo = |c: &Cmd| matches!(c, Cmd::Undo | Cmd::Redo);
            if let Some(c) = self.keymap.find(Scope::Diff, typed(p)).or_else(|| self.keymap.find(Scope::Text, p).filter(undo)) {
                return self.run(c);
            }
        }
        if self.focus == Pane::Editor && is_merge {
            let also = |s: Scope, p: Press, all: &[Cmd]| self.keymap.find(s, p).filter(|c| all.contains(c));
            let c = (self.keymap.find(Scope::Merge, typed(p)))
                .or_else(|| also(Scope::Diff, typed(p), &[Cmd::Unified]))
                .or_else(|| also(Scope::Text, p, &[Cmd::Undo, Cmd::Redo]));
            if let Some(c) = c {
                return self.run(c);
            }
        }
        // While searching, Backspace belongs to the search.
        if self.focus == Pane::Log
            && (self.find.is_empty() || p.key != Key::Backspace)
            && let Some(c) = self.keymap.find(Scope::Log, p)
        {
            return self.run(c);
        }
        if let Some(c) = self.keymap.find(Scope::Work, p) {
            return self.run(c);
        }
        if p.key == Key::Esc && p.plain() {
            return self.step_out();
        }
        if self.focus == Pane::Message {
            return self.message_key(p);
        }
        if in_file {
            if p.key == Key::Tab {
                return self.change(|b| if p.shift { b.untab() } else { b.tab() });
            }
            return self.look_or_edit(p, page);
        }
        match p.key {
            Key::Tab => self.next_pane(p.shift),
            Key::Backspace if !self.find.is_empty() => {
                self.find.pop();
            }
            Key::Char(' ') if self.find.is_empty() && p.plain() => match self.focus {
                Pane::Commit => self.toggle_file(),
                Pane::Review => self.mark_file(),
                Pane::Project | Pane::Branches => self.enter(),
                _ => {}
            },
            Key::Char(_) if p.plain() && self.focus == Pane::Editor => self.hint_writing(),
            Key::Char(c) if p.plain() && self.focus != Pane::Details => {
                self.find.push(c);
                if !self.jump(0, true) {
                    let t = format!("Nothing here matches “{}”", self.find);
                    self.say(t)
                }
            }
            Key::Down if !self.find.is_empty() => {
                self.jump(1, true);
            }
            Key::Up if !self.find.is_empty() => {
                self.jump(1, false);
            }
            Key::Down => self.shift(1),
            Key::Up => self.shift(-1),
            Key::PageDown => self.shift(self.page(self.focus) as isize),
            Key::PageUp => self.shift(-(self.page(self.focus) as isize)),
            Key::Home => self.shift(isize::MIN / 2),
            Key::End => self.shift(isize::MAX / 2),
            Key::Enter => {
                self.find.clear();
                self.enter()
            }
            Key::Right => {
                self.find.clear();
                self.sideways(true)
            }
            Key::Left => {
                self.find.clear();
                self.sideways(false)
            }
            _ => {}
        }
    }

    /// Moves work in every file. Edits only where the file can be changed.
    pub(crate) fn look_or_edit(&mut self, p: Press, page: usize) {
        let mac = self.term.mac;
        let moves = matches!(p.key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End | Key::PageUp | Key::PageDown)
            || (p.alt && matches!(p.key, Key::Char('b' | 'f')));
        if moves {
            if let Some(b) = self.tab_mut().and_then(Tab::open_text_mut) {
                edit(b, p, true, page, mac);
            }
            if self.tab().is_some_and(|t| t.diff().is_some()) {
                self.settle_caret()
            }
        } else if p.key == Key::Enter && p.plain() && self.table_enter() {
        } else if p.plain() || matches!(p.key, Key::Backspace | Key::Delete | Key::Char('j' | 'h')) {
            self.change(|b| {
                edit(b, p, true, page, mac);
            })
        }
    }

    pub(crate) fn message_key(&mut self, p: Press) {
        let i = Spot::ALL.iter().position(|s| *s == self.commit.spot).unwrap_or(0);
        match (self.commit.spot, p.key) {
            (_, Key::Tab) if p.shift => {
                if i == 0 {
                    self.go(Pane::Commit)
                } else {
                    self.commit.spot = Spot::ALL[i - 1]
                }
            }
            (_, Key::Tab) => {
                if i == 3 {
                    self.commit.spot = Spot::Text;
                    self.go(Pane::Commit)
                } else {
                    self.commit.spot = Spot::ALL[i + 1]
                }
            }
            (Spot::Text, Key::Enter) if p.ctrl => self.make_commit(false),
            (Spot::Text, _) => {
                edit(&mut self.commit.message, p, true, 5, self.term.mac);
            }
            (_, Key::Left) if i > 1 => self.commit.spot = Spot::ALL[i - 1],
            (_, Key::Right) if i < 3 => self.commit.spot = Spot::ALL[i + 1],
            (_, Key::Up) => self.commit.spot = Spot::Text,
            (Spot::Amend, Key::Enter | Key::Char(' ')) => self.toggle_amend(),
            (Spot::Commit, Key::Enter | Key::Char(' ')) => self.make_commit(false),
            (Spot::Push, Key::Enter | Key::Char(' ')) => self.make_commit(true),
            _ => {}
        }
    }

    /// Esc steps out one level at a time: search letters, a selection, the full screen, back to the editor, then navigation mode.
    pub(crate) fn step_out(&mut self) {
        if !self.find.is_empty() {
            return self.find.clear();
        }
        if self.focus == Pane::Editor
            && let Some(b) = self.tab_mut().and_then(Tab::open_text_mut).filter(|b| b.selection().is_some())
        {
            return b.select_none();
        }
        if self.focus == Pane::Editor && self.tab().and_then(Tab::diff).is_some_and(crate::DiffView::writes) {
            return self.stop_writing();
        }
        if self.max.is_some() {
            self.max = None
        } else if self.focus != Pane::Editor {
            self.go(Pane::Editor)
        } else {
            self.run(Cmd::Nav)
        }
    }

    pub(crate) fn next_pane(&mut self, back: bool) {
        let ring: &[Pane] = match self.focus.area() {
            Area::Git => &[Pane::Branches, Pane::Log, Pane::Files, Pane::Details],
            Area::Left if self.focus.left() == Some(Left::Commit) => {
                let back_in = back && self.focus == Pane::Commit;
                self.commit.spot = if back_in { Spot::Push } else { Spot::Text };
                &[Pane::Commit, Pane::Message]
            }
            _ => return,
        };
        let i = ring.iter().position(|x| *x == self.focus).unwrap_or(0);
        let n = ring.len();
        self.go(ring[(i + if back { n - 1 } else { 1 }) % n])
    }

    pub(crate) fn hide(&mut self, a: Area) {
        match a {
            Area::Left => self.left = None,
            Area::Git => self.show_git = false,
            Area::Editor => {}
        }
        self.max = None;
        if self.focus.area() == a {
            self.focus = Pane::Editor
        }
    }
    pub fn go(&mut self, p: Pane) {
        self.find.clear();
        self.focus = p;
        if self.max.is_some_and(|m| m != p.area()) {
            self.max = None
        }
        if let Some(l) = p.left() {
            self.left = Some(l);
            self.last_left = l;
            if l != Left::Project {
                self.look_soon()
            }
        }
        if p.area() == Area::Git {
            self.show_git = true
        }
    }
    /// Goes to a window. If it is already in use, hides it, as in JetBrains.
    pub(crate) fn toggle(&mut self, p: Pane) {
        let same = if p.area() == Area::Git {
            self.focus.area() == Area::Git
        } else {
            p.left() == self.focus.left() && self.focus.left().is_some()
        };
        if same { self.hide(p.area()) } else { self.go(p) }
    }

    pub fn run(&mut self, c: Cmd) {
        self.mode = Mode::Work;
        if let Some(why) = self.why_not(c) {
            return self.say(why);
        }
        match c {
            Cmd::Menu => self.mode = Mode::Menu { root: Root::Bar(0), path: vec![NONE] },
            Cmd::Nav => {
                self.find.clear();
                self.mode = Mode::Nav { at: self.focus }
            }
            Cmd::Context => {
                let shows = match self.tab().map(|t| &t.body) {
                    Some(Body::File(f)) if f.table.is_some() => menu::Shows::Table,
                    Some(Body::Diff(d)) if d.data.papers.is_some() => menu::Shows::TableDiff,
                    Some(Body::Diff(_)) => menu::Shows::Diff,
                    Some(Body::Merge(_)) => menu::Shows::Merge,
                    _ => menu::Shows::File,
                };
                self.pointer.menu = None;
                self.mode = Mode::Menu { root: Root::Here(self.focus, shows), path: vec![0] }
            }
            Cmd::Help => self.mode = Mode::Help { top: 0 },
            Cmd::Quit => self.ask_quit(),
            Cmd::GoToFile => self.pick(Picking::File),
            Cmd::FindAction => self.pick(Picking::Action),
            Cmd::Recent => self.pick(Picking::Recent),
            Cmd::Branches => self.pick(Picking::Branch),
            Cmd::FilterBranch => self.pick(Picking::BranchFilter),
            Cmd::FindInFiles => {
                if let Some(t) = self.selected_text().filter(|t| !t.contains('\n')) {
                    self.finder.field = Field::new(&t);
                    self.search()
                }
                self.mode = Mode::Find
            }
            Cmd::Project => self.toggle(Pane::Project),
            Cmd::Review => self.toggle(Pane::Review),
            Cmd::CommitWindow => self.toggle(Pane::Commit),
            Cmd::Git => self.toggle(Pane::Log),
            Cmd::Hide => {
                if self.focus != Pane::Editor {
                    self.hide(self.focus.area())
                }
            }
            Cmd::Maximise => self.max = if self.max.is_some() { None } else { Some(self.focus.area()) },
            Cmd::Restore => {
                self.max = None;
                self.left = Some(self.last_left);
                self.show_git = self.repo.is_some();
                self.moved = Moved::default();
                self.keep_settings()
            }
            Cmd::NextTab | Cmd::PrevTab => {
                if !self.tabs.is_empty() {
                    let n = self.tabs.len();
                    self.tab = (self.tab + if c == Cmd::NextTab { 1 } else { n - 1 }) % n;
                    self.go(Pane::Editor)
                }
            }
            Cmd::CloseTab => self.close_tab(self.tab),
            Cmd::Reload => {
                self.reload();
                self.say("Reloaded")
            }
            Cmd::Trust => self.ask_trust(),
            Cmd::Connect => self.find_hosts(true),
            Cmd::Mouse => {
                self.mouse = !self.mouse;
                self.pointer = Pointer::default();
                self.keep_settings();
                self.say(if self.mouse {
                    "The mouse works in Hexcomb again"
                } else {
                    "The mouse is off here, so your terminal can use it to select text"
                })
            }
            Cmd::Save => match self.tab().filter(|t| t.merge().is_some()).map(|t| t.id) {
                Some(id) => self.save_merge(id),
                None => {
                    self.save(self.tab, false);
                }
            },
            Cmd::Undo | Cmd::Redo => {
                let back = c == Cmd::Undo;
                if self.focus != Pane::Message && self.merge_mut().is_some() {
                    return self.take_back(back);
                }
                if self.focus != Pane::Message && self.tab().and_then(Tab::diff).is_some_and(|d| !d.writes()) {
                    return self.undo_taking_back(back);
                }
                self.text(move |b| {
                    if back {
                        b.undo()
                    } else {
                        b.redo()
                    };
                })
            }
            Cmd::SelectAll => self.text(Buffer::select_all),
            Cmd::Duplicate => self.text(Buffer::duplicate_line),
            Cmd::DeleteLine => self.text(Buffer::delete_line),
            Cmd::Cut => {
                let mut t = String::new();
                self.text(|b| t = b.cut());
                self.copy(t)
            }
            Cmd::Copy => self.copy_here(),
            Cmd::Paste => self.effects.push(Effect::Paste),
            Cmd::Comment => match self.tab().and_then(Tab::writing_view).and_then(|f| f.language).and_then(Language::comment) {
                Some(m) => self.change(|b| b.toggle_comment(m)),
                None => self.say("This kind of file has no line comments"),
            },
            Cmd::Find => {
                if self.focus.area() == Area::Git {
                    self.run(Cmd::FilterText)
                } else {
                    let t = self.selected_text().filter(|t| !t.contains('\n')).unwrap_or(self.last_find.clone());
                    self.dialog = Some(
                        Dialog::new("Find in this file", "", vec![("Find", Then::FindText), ("Cancel", Then::Close)]).field(Field::new(&t)),
                    )
                }
            }
            Cmd::FindNext | Cmd::FindPrev => {
                let t = self.last_find.clone();
                if t.is_empty() { self.run(Cmd::Find) } else { self.find_text(&t, c == Cmd::FindNext, true) }
            }
            Cmd::GoToLine => {
                self.dialog =
                    Some(Dialog::new("Go to line", "", vec![("Go", Then::GoToLine), ("Cancel", Then::Close)]).field(Field::new("")))
            }
            Cmd::Definition => self.lead(false),
            Cmd::Usages => self.lead(true),
            Cmd::Structure => self.structure(),
            Cmd::Back => self.go_back(true),
            Cmd::Forward => self.go_back(false),
            Cmd::NextError => self.next_error(true),
            Cmd::PrevError => self.next_error(false),
            Cmd::Tasks => self.mode = Mode::Tasks { sel: 0 },
            Cmd::Tools => self.show_tools(),
            Cmd::Downloads => {
                self.downloads = !self.downloads;
                self.keep_settings();
                if self.downloads {
                    self.gave_up.clear();
                    self.read_names()
                } else {
                    self.stop_grammars()
                }
                self.say(if self.downloads {
                    "Hexcomb gets what it needs to read a project's files, in the background"
                } else {
                    "Hexcomb downloads nothing by itself any more. Files in languages it doesn't have stay plain"
                })
            }
            Cmd::WholeRow => self.mode = Mode::Record { top: 0 },
            Cmd::NextDiff => self.next_diff(true),
            Cmd::PrevDiff => self.next_diff(false),
            Cmd::EditSource => self.edit_source(),
            Cmd::EditHere => self.write_here(None),
            Cmd::TakeBack => self.take_back_change(None),
            Cmd::Unified => {
                self.unified = !self.unified;
                for i in 0..self.tabs.len() {
                    let u = self.unified;
                    if let Body::Diff(d) = &mut self.tabs[i].body {
                        let c = d.change();
                        d.unified = u;
                        self.line_up(i);
                        if let Body::Diff(d) = &mut self.tabs[i].body {
                            if let Some(s) = c.and_then(|c| d.start(c)) {
                                d.sel = s
                            }
                            d.follow_caret()
                        }
                    }
                    if let Body::Merge(m) = &mut self.tabs[i].body {
                        m.narrow = u;
                        m.line_up()
                    }
                }
                self.centre()
            }
            Cmd::TakeYours | Cmd::TakeTheirs | Cmd::TakeBoth => self.decide_here(c),
            Cmd::WritePart => self.write_part(),
            Cmd::Resolve => self.resolve_next(),
            Cmd::FileYours => self.take_files(hexcomb_diff::Side::Ours),
            Cmd::FileTheirs => self.take_files(hexcomb_diff::Side::Theirs),
            Cmd::FinishMerge => self.ask_finish(),
            Cmd::CancelMerge => self.ask_cancel_merge(),
            Cmd::Mark => match self.tab().and_then(Tab::diff).map(|d| &d.source) {
                Some(Source::Review { .. }) => self.mark_change(true),
                Some(Source::Work) => self.tick_change(),
                _ => self.say("This is history. Open work from the Review window to mark it"),
            },
            Cmd::AddComment => self.add_comment(),
            // In a merge, a conflict without an answer is what needs a look.
            Cmd::NextToReview if self.focus == Pane::Editor && self.merge_mut().is_some() => self.next_conflict(),
            Cmd::NextToReview => self.next_to_review(),
            Cmd::MarkFile => self.mark_file(),
            Cmd::MarkAll => self.mark_all(),
            Cmd::CopyComments => self.copy_comments(),
            Cmd::ClearComments => self.clear_comments(),
            Cmd::MergeReviewed => self.merge_work(),
            // In a comparison, it is about the change that the user is looking at.
            Cmd::Rollback if self.focus == Pane::Editor && self.tab().is_some_and(|t| t.diff().is_some()) => self.take_back_change(None),
            Cmd::Rollback => self.roll_back(),
            Cmd::Push => self.push(),
            Cmd::Update => self.act(Act::Update),
            Cmd::Fetch => self.act(Act::Fetch),
            Cmd::CurrentBranch => {
                if let Some(c) = self.log.head.commit {
                    self.show_commit(c)
                }
            }
            Cmd::NewBranch => {
                if let Some(c) = self.selected_commit() {
                    let t = format!("It will start at “{}”.", c.subject);
                    self.dialog = Some(
                        Dialog::new("New branch", t, vec![("Create and Switch", Then::NewBranch(c.id)), ("Cancel", Then::Close)])
                            .field(Field::new("")),
                    )
                }
            }
            Cmd::SwitchBranch | Cmd::MergeBranch => match self.branch_rows.get(self.branch_list.sel) {
                Some(BranchRow::Branch(b)) => {
                    let r = self.log.refs[*b].clone();
                    if c == Cmd::SwitchBranch { self.switch(&r) } else { self.merge_ref(&r) }
                }
                _ => self.say("Choose a branch in the Git window first"),
            },
            Cmd::ChangedFiles => self.go(Pane::Files),
            Cmd::FullMessage => self.go(Pane::Details),
            Cmd::ParentCommit => self.go_to_parent(0),
            Cmd::MergedCommit => self.go_to_parent(1),
            Cmd::ChildCommit => self.go_to_child(),
            Cmd::JumpBack => self.jump_back(),
            Cmd::CopyId => {
                if let Some(c) = self.selected_commit() {
                    self.effects.push(Effect::Copy(c.id.to_string()));
                    self.say(format!("Copied {}", &c.id.to_string()[..10]))
                }
            }
            Cmd::FilterText => self.ask_filter(
                "Show commits with this text",
                "Part of a message, or the start of a commit id.",
                Then::FilterText,
                &self.log.filter.text.clone(),
            ),
            Cmd::FilterUser => self.ask_filter(
                "Show commits by this person",
                "Part of a name or email address.",
                Then::FilterUser,
                &self.log.filter.user.clone(),
            ),
            Cmd::FilterPath => {
                let start = if self.focus == Pane::Project { self.tree.get(self.tree_list.sel).map(|n| n.path.clone()) } else { None }
                    .unwrap_or(self.log.filter.path.clone());
                self.ask_filter("Show commits that changed this", "A file or folder in the project.", Then::FilterPath, &start)
            }
            Cmd::FilterDays => {
                let f = |d| Then::Filter(Filter { days: d, ..self.log.filter.clone() });
                self.dialog = Some(Dialog::new(
                    "Show commits from",
                    "",
                    vec![("Last Day", f(Some(1))), ("Last Week", f(Some(7))), ("Last 30 Days", f(Some(30))), ("Any Time", f(None))],
                ))
            }
            Cmd::FilterClear => self.filter(Filter::default()),
        }
    }
    pub(crate) fn ask_filter(&mut self, title: &str, body: &str, then: Then, start: &str) {
        self.dialog = Some(Dialog::new(title, body, vec![("Show", then), ("Cancel", Then::Close)]).field(Field::new(start)))
    }

    /// Runs an edit wherever text is being written.
    pub(crate) fn text(&mut self, f: impl FnOnce(&mut Buffer)) {
        if self.focus == Pane::Message { f(&mut self.commit.message) } else { self.change(f) }
    }
    pub(crate) fn selected_text(&self) -> Option<String> {
        if self.focus == Pane::Message { self.commit.message.selected() } else { self.tab()?.open_text()?.selected() }
    }
    pub(crate) fn copy(&mut self, t: String) {
        if !t.is_empty() {
            self.clipboard = t.clone();
            self.effects.push(Effect::Copy(t))
        }
    }
    /// What was last copied here, for when the system's clipboard can't be reached.
    pub fn clipboard(&self) -> &str {
        &self.clipboard
    }
    pub(crate) fn copy_here(&mut self) {
        let t = match (self.focus, self.tab().map(|t| &t.body)) {
            (Pane::Message, _) => self.commit.message.selected(),
            (Pane::Editor, Some(Body::File(f))) => {
                f.buffer.selected().or_else(|| Some(format!("{}\n", f.buffer.lines()[f.buffer.caret.line])))
            }
            (Pane::Editor, Some(Body::Diff(d))) if d.writes() => {
                let b = d.edit.as_ref().map(|e| &e.buffer);
                b.and_then(|b| b.selected().or_else(|| Some(format!("{}\n", b.lines()[b.caret.line]))))
            }
            (Pane::Editor, Some(Body::Diff(d))) => d.lines.get(d.sel).and_then(|l| match l {
                crate::DiffLine::Code(r) => r.new.map(|n| d.data.new.line(n)).or(r.old.map(|o| d.data.old.line(o))).map(String::from),
                crate::DiffLine::Note { text, .. } => Some(text.clone()),
            }),
            (Pane::Editor, Some(Body::Merge(m))) => m.words(m.sel).first().map(|t| t.to_string()),
            (Pane::Log, _) => self.selected_commit().map(|c| c.id.to_string()),
            (Pane::Details, _) => self.selected_commit().map(|c| format!("{}\n\n{}", c.subject, c.body).trim().to_string()),
            (p, _) => Some(self.row_text(p, self.list_of(p).sel)),
        };
        match t.filter(|t| !t.is_empty()) {
            Some(t) => {
                self.copy(t);
                self.say("Copied")
            }
            None => {
                let k = self.key_for(Cmd::Quit);
                self.say(format!("Nothing to copy here. To quit, press {k}"))
            }
        }
    }

    pub fn find_text(&mut self, t: &str, down: bool, again: bool) {
        self.last_find = t.into();
        let from = t.to_lowercase();
        let mut hit = false;
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::File(f)) => hit = f.buffer.find(t, down, again),
            Some(Body::Diff(d)) => {
                let n = d.lines.len();
                let has = |i: &usize| match &d.lines[*i] {
                    crate::DiffLine::Code(r) => {
                        r.old.is_some_and(|o| d.data.old.line(o).to_lowercase().contains(&from))
                            || r.new.is_some_and(|o| d.data.new.line(o).to_lowercase().contains(&from))
                    }
                    crate::DiffLine::Note { text, .. } => text.to_lowercase().contains(&from),
                };
                let k = usize::from(again);
                if let Some(i) = (k..n + k).map(|s| if down { (d.sel + s) % n } else { (d.sel + 2 * n - s) % n }).find(has) {
                    d.sel = i;
                    d.bring_caret();
                    hit = true
                }
            }
            Some(Body::Merge(m)) => {
                let (n, k) = (m.lines.len(), usize::from(again));
                let has = |i: &usize| m.words(*i).iter().any(|t| t.to_lowercase().contains(&from));
                if let Some(i) = (k..n + k).map(|s| if down { (m.sel + s) % n } else { (m.sel + 2 * n - s) % n }).find(has) {
                    m.sel = i;
                    hit = true
                }
            }
            None => return,
        }
        if hit {
            self.focus = Pane::Editor;
            self.centre()
        } else {
            self.say(format!("“{t}” isn't in this file"))
        }
    }

    // ---- Windows with lists -------------------------------------------------------------------------------------
    pub fn rows(&self, p: Pane) -> usize {
        match p {
            Pane::Project => self.tree.len(),
            Pane::Review => self.review.rows.len(),
            Pane::Commit => self.commit.rows.len(),
            Pane::Branches => self.branch_rows.len(),
            Pane::Log => self.log.graph.len(),
            Pane::Files => self.file_rows.len(),
            Pane::Details => self.selected_commit().map_or(0, |c| c.body.lines().count() + 6),
            Pane::Editor => self.tab().map_or(0, Tab::rows),
            Pane::Message => 0,
        }
    }
    pub fn list_of(&self, p: Pane) -> List {
        match p {
            Pane::Project => self.tree_list,
            Pane::Review => self.review.list,
            Pane::Commit => self.commit.list,
            Pane::Branches => self.branch_list,
            Pane::Log => self.log.list,
            Pane::Files => self.file_list,
            Pane::Details => List { sel: self.message_top, ..List::default() },
            Pane::Editor => List { sel: self.tab().filter(|t| t.file().is_none()).map_or(0, Tab::at), ..List::default() },
            Pane::Message => List::default(),
        }
    }
    pub(crate) fn row_text(&self, p: Pane, i: usize) -> String {
        match p {
            Pane::Project => self.tree.get(i).map(|n| n.name.clone()),
            Pane::Files => self.file_rows.get(i).map(|r| r.label.clone()),
            Pane::Commit => self.commit.rows.get(i).map(|r| r.label.clone()),
            Pane::Review => self.review.rows.get(i).map(|r| match r {
                crate::ReviewRow::Work(w) => self.review.works[*w].branch.clone(),
                crate::ReviewRow::File(w, f) => self.review.works[*w].files[*f].0.path.clone(),
            }),
            Pane::Branches => self.branch_rows.get(i).map(|r| match r {
                BranchRow::Branch(b) => self.log.refs[*b].name.clone(),
                _ => String::new(),
            }),
            Pane::Log => {
                (i < self.log.graph.len()).then(|| self.commit_at(i).map(|c| format!("{} {} {}", c.subject, c.author, c.id))).flatten()
            }
            _ => None,
        }
        .unwrap_or_default()
    }
    pub(crate) fn select(&mut self, i: usize) {
        match self.focus {
            Pane::Project => self.tree_list.sel = i,
            Pane::Review => self.review.list.sel = i,
            Pane::Commit => self.commit.list.sel = i,
            Pane::Branches => self.branch_list.sel = i,
            Pane::Log => {
                self.log.list.sel = i;
                self.picked()
            }
            Pane::Files => self.file_list.sel = i,
            Pane::Details => self.message_top = i,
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
            Pane::Project => self.fold(right),
            Pane::Review => self.open_review(Some(right)),
            Pane::Branches => {
                if let Some(BranchRow::Group(k, _)) = self.branch_rows.get(self.branch_list.sel) {
                    let k = *k as u8;
                    if right {
                        self.closed.remove(&k);
                    } else {
                        self.closed.insert(k);
                    }
                    self.branch_tree()
                }
            }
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
                if let Some(n) = self.tree.get(self.tree_list.sel) {
                    if n.dir {
                        let open = n.open;
                        self.fold(!open)
                    } else {
                        let p = n.path.clone();
                        self.open_file(&p, None)
                    }
                }
            }
            Pane::Review => self.open_review(None),
            Pane::Commit => self.open_change(),
            Pane::Branches => match self.branch_rows.get(self.branch_list.sel).copied() {
                Some(BranchRow::Branch(b)) => {
                    let t = self.log.refs[b].target;
                    self.show_commit(t)
                }
                Some(BranchRow::Head) => self.run(Cmd::CurrentBranch),
                Some(BranchRow::Group(k, _)) => {
                    let shut = self.closed.contains(&(k as u8));
                    self.sideways(shut)
                }
                None => {}
            },
            Pane::Log => {
                self.go(Pane::Files);
                self.file_list.sel = self.file_rows.iter().position(|r| r.leaf).unwrap_or(0)
            }
            Pane::Files => {
                if let (Some(r), Some(c)) = (self.file_rows.get(self.file_list.sel).filter(|r| r.leaf), self.selected_commit())
                    && let Some(f) = self.details.get(&c.id).and_then(|d| d.get(r.files[0])).cloned()
                {
                    self.compare(Source::Commit { id: c.id }, f)
                }
            }
            Pane::Editor => self.enter_tab(),
            _ => {}
        }
    }

    // ---- Answers from background work ---------------------------------------------------------------------------
    pub fn take(&mut self, e: Event) {
        self.take_in(e);
        self.mind_reader();
        self.mind_tools()
    }
    fn take_in(&mut self, e: Event) {
        match e {
            Event::History(Ok(l)) => {
                if l.history.complete {
                    self.end(Doing::History)
                }
                self.loaded(l)
            }
            Event::History(Err(e)) => {
                self.end(Doing::History);
                self.log.loaded = true;
                self.log.problem = Some(clean(&e))
            }
            Event::Tracking(t) => self.tracking = t,
            Event::Moved => self.read_history(),
            Event::Unfinished(u) => self.unfinished = u,
            Event::Status(s) => {
                self.status(s);
                self.follow_conflicts()
            }
            Event::Merge(p, s, r) => self.merge_came(p, s, *r),
            Event::MergePainted(p, s, c) => self.merge_painted(&p, s, *c),
            Event::Review(r) => {
                self.end(Doing::Review);
                self.review_came(r)
            }
            Event::Pulsed { millis } => {
                self.looking = false;
                self.next_look = Instant::now() + LOOK.max(Duration::from_millis(millis * 20))
            }
            Event::Found(f, r) => {
                if f == self.log.filter {
                    self.log.busy = false;
                    match r {
                        Ok(g) => {
                            self.log.graph = g;
                            // The rest of a long history can still bring the commit that is looked for.
                            let was = self.log.seek;
                            if self.log.history.complete {
                                self.log.seek = None
                            }
                            self.land(was)
                        }
                        Err(e) => self.log.problem = Some(clean(&e)),
                    }
                }
            }
            Event::Fetching(p, n) => {
                if let Some(size) = self.shop.size(p) {
                    self.progress(Doing::Grammar(p), n, size)
                }
            }
            Event::Fetched(p, r) => self.fetched(p, r),
            Event::Hosts(all, wanted) => self.found_hosts(all, wanted),
            Event::Connected(all) => self.connected(all),
            Event::Sought(all, computer) => self.sought(all, computer),
            Event::Getting(t, n) => self.getting(t, n),
            Event::Got(t, r) => self.got(t, r),
            Event::Started(t, root, r) => self.started(t, root, r),
            Event::Checked(c) => self.checked(*c),
            Event::Lost(t, why) => self.lost(t, why),
            Event::Packages(t) => self.packages_changed(t),
            Event::Files(n, packs, tools) => {
                packs.into_iter().for_each(|p| self.need(p));
                self.tools_wanted(tools);
                self.end(Doing::Files);
                self.names = Arc::new(n);
                self.names_ready = true;
                if let Mode::Pick { what: Picking::File, field, .. } = &self.mode {
                    let q = field.value();
                    let h = self.matches(Picking::File, &q);
                    if let Mode::Pick { hits, .. } = &mut self.mode {
                        *hits = h
                    }
                }
            }
            Event::Tables(id, r) => self.tables_read(id, *r),
            Event::Ignored(i) => self.ignored = i.into_iter().collect(),
            Event::Details(id, r) => {
                let r = match r {
                    Ok(r) => r,
                    Err(e) => return self.say(e),
                };
                if self.selected_commit().is_some_and(|c| c.id == id) {
                    self.file_rows = tree(r.iter().map(|f| f.path.as_str()));
                    if self.focus == Pane::Files {
                        self.file_list.sel = self.file_rows.iter().position(|r| r.leaf).unwrap_or(0)
                    }
                }
                if self.details.len() > 300 {
                    self.details.clear()
                }
                self.details.insert(id, r);
            }
            Event::Compared(s, f, d) => self.compared(s, f, *d),
            Event::Painted(s, p, a, b, m) => self.painted(s, p, a, b, m),
            Event::Coloured { tab, version, colours } => self.coloured(tab, version, colours),
            Event::Read { tab, version, items, mistakes } => self.file_read(tab, version, items, mistakes),
            Event::Answered(run, name, a) => self.answered(run, name, a),
            Event::Uses(run, name, p, exact) => self.uses(run, name, p, exact),
            Event::Used(run, more) => self.used(run, more),
            Event::Hits(run, h) => {
                if run == self.finder.run {
                    self.finder.hits.extend(h)
                }
            }
            Event::Searched(run, r) => {
                if run == self.finder.run {
                    let f = &mut self.finder;
                    f.busy = false;
                    match r {
                        Ok(t) => {
                            f.total = t;
                            let at = f.hits.get(f.sel).cloned();
                            f.hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
                            f.sel = if f.sel == 0 { 0 } else { at.and_then(|a| f.hits.iter().position(|h| *h == a)).unwrap_or(0) }
                        }
                        Err(e) => f.problem = Some(clean(&e)),
                    }
                }
            }
            Event::MergeChecked(a, c) => self.merge_checked(a, c),
            Event::Done(a, r) => self.done(a, r),
            Event::Broke(what, why) => {
                what.into_iter().for_each(|w| self.end(w));
                self.say(why)
            }
        }
    }

    pub(crate) fn review_came(&mut self, r: Result<(Option<String>, Vec<crate::jobs::Work>), String>) {
        self.reviewed(r);
        if self.beside {
            self.first_review = false;
            return self.begin_beside();
        }
        // If agents have work waiting, open on it. Otherwise start with the project, as JetBrains does.
        if std::mem::take(&mut self.first_review)
            && self.focus == Pane::Log
            && self.left == Some(Left::Project)
            && self.review.works.iter().any(|w| Some(&w.branch) != self.review.into.as_ref() && self.work_todo(w).1 > 0)
        {
            self.left = Some(Left::Review);
            self.last_left = Left::Review;
            self.focus = Pane::Review
        }
    }

    pub(crate) fn done(&mut self, a: Act, r: Result<String, String>) {
        if !a.doing().is_empty() {
            self.end(Doing::Act)
        }
        match (&a, r) {
            (Act::Commit { .. }, Ok(t)) => {
                self.commit.message = Buffer::new("");
                self.commit.amend = false;
                self.commit.spot = Spot::Text;
                // At worst, the message that was just used is there again next time.
                let _ = self.keep_draft();
                self.say(if t.starts_with("Committed") { t } else { "Committed".to_string() });
                if self.focus == Pane::Message {
                    self.go(Pane::Commit)
                }
            }
            (
                Act::Resolve { .. } | Act::Take { .. } | Act::Merge { stop: true, .. } | Act::FinishMerge { .. } | Act::CancelMerge { .. },
                Ok(t),
            ) => {
                match &a {
                    Act::Resolve { path, stages, .. } => {
                        self.resolved.push(path.clone());
                        self.go_on = Some(vec![(path.clone(), Some(*stages))])
                    }
                    Act::Take { files, .. } => {
                        self.resolved.extend(files.iter().map(|f| f.0.clone()));
                        self.go_on = Some(files.iter().map(|f| (f.0.clone(), Some(f.1))).collect())
                    }
                    // A merge that went through leaves nothing to go on with.
                    _ => {
                        self.resolved.clear();
                        self.go_on = t.is_empty().then(Vec::new)
                    }
                }
                if !t.is_empty() {
                    self.say(t)
                }
            }
            // A file that was resolved elsewhere, and is taken as it is.
            (Act::Stage { paths, on: true }, Ok(_)) if self.conflicts().any(|s| paths.contains(&s.path)) => {
                self.go_on = Some(self.conflicts().filter(|s| paths.contains(&s.path)).map(|s| (s.path.clone(), s.stages)).collect())
            }
            (_, Ok(t)) => {
                if !t.is_empty() {
                    self.say(t)
                }
            }
            // Hooks and Git itself can have a lot to say, so failures get a window of their own.
            (_, Err(e)) => {
                let what = match a {
                    Act::Commit { .. } => "The commit didn't go through",
                    Act::Push { .. } => "The push didn't go through",
                    Act::Merge { .. } | Act::CheckMerge { .. } | Act::FinishMerge { .. } => "The merge didn't go through",
                    Act::Resolve { .. } | Act::Take { .. } => "The result could not be saved",
                    Act::Switch { .. } => "Could not switch branches",
                    _ => "Git could not do that",
                };
                self.dialog = Some(Dialog::new(what, e, vec![("OK", Then::Close)]))
            }
        }
        self.check_files();
        self.look_soon();
        if !matches!(a, Act::Stage { .. } | Act::StageText { .. }) {
            self.read_history()
        }
        if matches!(
            a,
            Act::Rollback { .. }
                | Act::Switch { .. }
                | Act::Update
                | Act::Merge { .. }
                | Act::Take { .. }
                | Act::Resolve { .. }
                | Act::CancelMerge { .. }
        ) {
            self.reload_tree();
            self.read_names()
        }
    }

    pub(crate) fn reload(&mut self) {
        self.check_files();
        self.reload_tree();
        self.read_names();
        if self.repo.is_some() {
            self.read_history();
            self.jobs.push(Job::Ignored);
            self.look_soon()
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

/// Letters that run actions work the same with Caps Lock on.
fn typed(p: Press) -> Press {
    match p.key {
        Key::Char(c) if p.plain() => Press { key: Key::Char(c.to_ascii_lowercase()), shift: false, ..p },
        _ => p,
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
