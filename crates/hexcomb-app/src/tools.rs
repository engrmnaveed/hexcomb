//! The languages' own tools: offering them, starting and stopping them, and what they say about the open file.
//!
//! Hexcomb notices by itself which tools a project could use, and offers them once. It starts a tool only if the user said yes, the
//! project is trusted, and a file for it is open. Then it asks about that file, after every change and every few seconds, because
//! agents change other files all the time.
use crate::{
    App, Body, Doing, Mode,
    fetch::Makers,
    jobs::{Event, Job, Source},
    keys::{Key, Press},
};
use hexcomb_code::{Answer, Grammars, Place};
use hexcomb_search::Names;
use hexcomb_text::{Language, clean};
use hexcomb_tools::{
    Client, Found, Problem, Rust, Spot, Tool, Watch, Weight, Whose, build_lists, find, gather, is_covered, is_header, is_settings, judge,
    of_this_computer, old_settings, own_rules, prepare,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// The running tools and where new ones come from, shared by the interface and the background jobs.
pub struct Toolbox {
    /// Where downloaded tools are kept, for all projects.
    folder: Option<PathBuf>,
    pub makers: Makers,
    /// The project's own folder.
    main: PathBuf,
    /// Whether the project's own tools may be used. A folder without Git was never trusted by anyone.
    own: bool,
    running: Mutex<HashMap<Tool, Arc<Client>>>,
    watches: Mutex<HashMap<Tool, Watch>>,
    /// Tools that the project has rules of its own for.
    own_rules: Mutex<HashMap<Tool, bool>>,
    /// The files of C and C++ that the build knows, in the folder that clangd runs for.
    compiled: Mutex<HashSet<String>>,
}

/// What a job should do with a tool.
#[derive(Clone, Debug)]
pub enum Order {
    /// Looks which tools are on this computer already.
    Seek(Vec<Tool>),
    Get(Tool, Arc<AtomicBool>),
    /// Starts a tool for a folder. One that runs for another folder ends.
    Start(Tool, PathBuf, Arc<AtomicBool>),
    Check(Box<Check>),
    Stop(Tool),
}
/// A question about everything that is wrong in a file.
#[derive(Clone, Debug)]
pub struct Check {
    pub tool: Tool,
    pub root: PathBuf,
    pub path: String,
    pub language: Language,
    pub text: Arc<String>,
    /// Which tab and which version of its text this is about.
    pub about: (u64, u64),
    /// Other files of this folder whose text is newer here than on the disk.
    pub edited: Vec<(String, Language, String)>,
    pub stop: Arc<AtomicBool>,
}
/// What a tool said about a file.
#[derive(Clone, Debug)]
pub struct Checked {
    pub tool: Tool,
    pub about: (u64, u64),
    /// `None` if it had no answer.
    pub problems: Option<Vec<Problem>>,
    /// Packages that the file needs aren't installed in its folder, so most errors were left out.
    pub without_packages: bool,
    /// The memory the tool takes, in bytes.
    pub memory: u64,
    /// It is still reading the project.
    pub busy: bool,
    /// Why it can't work as it should, in its own words.
    pub trouble: Option<String>,
}

impl Toolbox {
    pub fn new(folder: Option<PathBuf>, makers: Makers, main: PathBuf, own: bool) -> Self {
        Toolbox {
            folder,
            makers,
            main,
            own,
            running: Mutex::default(),
            watches: Mutex::default(),
            own_rules: Mutex::default(),
            compiled: Mutex::default(),
        }
    }
    /// Languages with a tool that are more than an exception in a project.
    pub fn wanted(names: &Names) -> Vec<Tool> {
        let mut n: HashMap<Tool, usize> = HashMap::new();
        let mut all = 0;
        for l in names.iter().filter_map(Language::of).filter(|l| hexcomb_code::is_code(*l)) {
            all += 1;
            if let Some(t) = Tool::of(l) {
                *n.entry(t).or_default() += 1
            }
        }
        let has = |file: &str| names.iter().any(|p| p.rsplit('/').next() == Some(file));
        let many = |t: &Tool| n.get(t).is_some_and(|n| *n >= 10 || *n * 5 >= all);
        Tool::ALL.into_iter().filter(|t| many(t) && t.needs().is_none_or(has)).collect()
    }
    fn ours(&self, t: Tool) -> Option<(PathBuf, String)> {
        self.makers.program(t, self.folder.as_ref()?)
    }
    fn find(&self, t: Tool, root: &Path) -> Option<Found> {
        find(t, root, &self.main, self.own, self.ours(t))
    }
    /// The tool that runs for a folder, if it can be asked now.
    pub(crate) fn running(&self, t: Tool, root: &Path) -> Option<Arc<Client>> {
        self.running.lock().unwrap().get(&t).filter(|c| c.root == root && !c.gone()).cloned()
    }
    /// Whether a file is part of something that a running tool understands.
    pub(crate) fn covers(&self, t: Tool, root: &Path, path: &str) -> bool {
        if t != Tool::Cpp {
            return is_covered(t, root, path);
        }
        // Headers aren't compiled themselves. clangd takes a file that uses them as an example.
        let known = self.compiled.lock().unwrap();
        if is_header(path) { !known.is_empty() } else { known.contains(path) }
    }
    fn stop(&self, t: Tool) {
        // The lock is free again before the tool ends, which can take a moment.
        let old = self.running.lock().unwrap().remove(&t);
        self.watches.lock().unwrap().remove(&t);
        drop(old)
    }
    /// The version of Rust whose source code the project needs, and isn't here yet.
    fn lacks_source(&self, t: Tool) -> Option<String> {
        if t != Tool::Rust {
            return None;
        }
        let r = Rust::of(&self.main).filter(|r| !r.has_source && r.is_release())?;
        (self.folder.is_some() && self.source(&r).is_none()).then_some(r.version)
    }
    /// Where Hexcomb keeps the source code of a version of Rust.
    fn source_home(&self, version: &str) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join("sources").join(format!("rust-{version}")))
    }
    fn source(&self, r: &Rust) -> Option<PathBuf> {
        Some(self.source_home(&r.version)?.join("library")).filter(|d| d.join("std").is_dir())
    }
    /// Looks for a tool, and says how much must be downloaded before it can start. Without both, it can't be had here.
    fn look_for(&self, t: Tool) -> (Tool, Option<Found>, Option<u64>) {
        // Cargo runs programs that a project names, so nobody but the user may start this.
        if t == Tool::Rust && (!self.own || Rust::of(&self.main).is_none()) {
            return (t, None, None);
        }
        // Without knowing how files are compiled, clangd would call most of them wrong.
        if t == Tool::Cpp && (!self.own || build_lists(&self.main).is_empty()) {
            return (t, None, None);
        }
        let found = self.find(t, &self.main);
        let source = self.lacks_source(t).and_then(|_| self.makers.source_size(t));
        let get = match &found {
            Some(_) => source,
            None => self.makers.size(t).map(|n| n + source.unwrap_or(0)),
        };
        (t, found, get)
    }
    fn get(&self, t: Tool, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("there is no place to keep it")?;
        let mut done = 0;
        if self.find(t, &self.main).is_none() {
            self.makers.fetch(t, folder, stop, so_far)?;
            done = self.makers.size(t).unwrap_or(0)
        }
        if let Some((v, home)) = self.lacks_source(t).and_then(|v| Some((v.clone(), self.source_home(&v)?))) {
            self.makers.fetch_source(t, &v, &home, stop, &|n| so_far(done + n))?
        }
        Ok(())
    }
    fn start(&self, t: Tool, root: &Path, stop: &AtomicBool) -> Result<Found, String> {
        self.stop(t);
        let mut f = self.find(t, root).ok_or("it isn't on this computer any more")?;
        if let (Tool::Swift, Some(d)) = (t, &self.folder) {
            f.args = vec!["--scratch-path".into(), build_folder(&d.join("builds"), root).to_string_lossy().into_owned()]
        }
        if let (Tool::Rust, Some(d)) = (t, &self.folder) {
            let r = Rust::of(root).ok_or("the Rust that this project asks for isn't installed")?;
            let source = if r.has_source { None } else { self.source(&r) };
            if let Some(s) = source.as_ref().and_then(|s| s.parent()) {
                keep(s)
            }
            prepare(&mut f, root, &r, source.as_deref(), &build_folder(&d.join("builds"), root))
        }
        if let (Tool::Cpp, Some(d)) = (t, &self.folder) {
            let notes = build_folder(&d.join("builds"), root);
            let files = gather(root, &self.main, &notes).map_err(|e| format!("its notes could not be saved: {e}"))?;
            let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
            f.args = vec![format!("--compile-commands-dir={}", notes.to_string_lossy()), format!("-j={threads}")];
            *self.compiled.lock().unwrap() = files
        }
        // What changes from now on is what it has to be told.
        let w = Watch::new(t, root, stop);
        let c = Client::start(t, &f, root, stop)?;
        if t == Tool::TypeScript {
            c.use_settings(&old_settings(root, &self.main, stop))
        }
        self.watches.lock().unwrap().insert(t, w);
        self.own_rules.lock().unwrap().insert(t, own_rules(t, root));
        self.running.lock().unwrap().insert(t, Arc::new(c));
        Ok(f)
    }

    pub(crate) fn run(&self, order: Order, send: &(dyn Fn(Event) + Sync)) {
        match order {
            Order::Seek(tools) => {
                let all = tools.into_iter().map(|t| self.look_for(t)).collect();
                send(Event::Sought(all, of_this_computer()))
            }
            Order::Get(t, stop) => {
                let r = self.get(t, &stop, &|n| send(Event::Getting(t, n)));
                send(Event::Got(t, r))
            }
            Order::Start(t, root, stop) => {
                let r = self.start(t, &root, &stop);
                if !stop.load(Relaxed) { send(Event::Started(t, root, r)) } else { self.stop(t) }
            }
            Order::Stop(t) => self.stop(t),
            Order::Check(c) => {
                let Some(client) = self.running(c.tool, &c.root) else { return send(Event::Lost(c.tool, "it ended by itself".into())) };
                let stop = &*c.stop;
                let (changes, packages) = self.watches.lock().unwrap().get_mut(&c.tool).map_or((vec![], false), |w| w.look(stop));
                if packages {
                    // It only reads installed packages when it starts.
                    drop(client);
                    return send(Event::Packages(c.tool));
                }
                client.changed(&changes);
                if changes.iter().any(|c| is_settings(&c.0) || c.0.ends_with("package.json")) && c.tool == Tool::TypeScript {
                    client.use_settings(&old_settings(&c.root, &self.main, stop))
                }
                if changes.iter().any(|c| c.0.ends_with(".toml")) {
                    self.own_rules.lock().unwrap().insert(c.tool, own_rules(c.tool, &c.root));
                }
                client.keep_only(&c.edited.iter().map(|e| e.0.as_str()).chain([c.path.as_str()]).collect::<Vec<_>>());
                c.edited.iter().for_each(|(p, l, t)| client.show(p, *l, t));
                let covered = self.covers(c.tool, &c.root, &c.path);
                let answer = if covered {
                    client.show(&c.path, c.language, &c.text);
                    client.problems(&c.path, &c.text, stop)
                } else {
                    Err("it belongs to nothing that the tool knows".into())
                };
                if stop.load(Relaxed) {
                    return;
                }
                let problems = match answer {
                    Ok(p) => Some(p),
                    Err(_) if client.gone() => return send(Event::Lost(c.tool, "it ended by itself".into())),
                    // No answer is not the same as nothing wrong.
                    Err(_) => None,
                };
                let own = self.own_rules.lock().unwrap().get(&c.tool).copied().unwrap_or(false);
                let judged = problems.map(|p| judge(c.tool, &c.root, &self.main, &c.path, own, p));
                let (problems, without) = judged.unwrap_or((None, false));
                let memory = client.memory().unwrap_or(0);
                send(Event::Checked(Box::new(Checked {
                    tool: c.tool,
                    about: c.about,
                    problems,
                    without_packages: without,
                    memory,
                    busy: client.busy(),
                    trouble: client.trouble(),
                })))
            }
        }
    }
}

/// Nobody waits longer than this for the right definition, because names alone lead somewhere at once. All usages may take five
/// times as long.
const SOON: Duration = Duration::from_secs(1);

/// Asks the tool where a name leads. `None` if it doesn't know, so names have to do.
pub(crate) fn exact(client: &Client, a: &crate::Ask, name: &str) -> Option<Answer> {
    client.show(&a.path, a.language, &a.text);
    let spots = client.definition(&a.path, &a.text, a.line, a.at, SOON, &a.stop).ok()?;
    let inside: Vec<Place> = places(a, &spots, None, name);
    match inside.len() {
        0 => {
            let file = spots.first()?.file.file_name()?.to_string_lossy().into_owned();
            Some(Answer::Nowhere(format!("“{name}” is defined in {file}, which is outside this project")))
        }
        1 => inside.into_iter().next().map(|p| Answer::Go(p, true)),
        _ => Some(Answer::Choose(inside)),
    }
}
/// Every place where a name is used, from the tool.
pub(crate) fn exact_usages(client: &Client, a: &crate::Ask, g: &Grammars, name: &str) -> Option<Vec<Place>> {
    // A list with half of the places would be worse than one found by name.
    if client.busy() {
        return None;
    }
    client.show(&a.path, a.language, &a.text);
    let spots = client.usages(&a.path, &a.text, a.line, a.at, SOON * 5, &a.stop).ok()?;
    let all = places(a, &spots, Some(g), name);
    (!all.is_empty() && !client.busy()).then_some(all)
}

/// The most files that are read to say what each place is. More than that takes too long.
const READ: usize = 300;

/// Spots as lines to show. With grammars, each also says whether it is a definition or an import.
fn places(a: &crate::Ask, spots: &[Spot], g: Option<&Grammars>, name: &str) -> Vec<Place> {
    let mut out: Vec<Place> = vec![];
    let mut files = 0;
    let mut rest = spots;
    while let Some(first) = rest.first() {
        let n = rest.iter().take_while(|s| s.file == first.file).count();
        let (these, more) = rest.split_at(n);
        rest = more;
        let Some(path) = &first.path else { continue };
        let text = if *path == a.path { Some(a.text.clone()) } else { fs::read_to_string(&first.file).ok() };
        let text = text.unwrap_or_default();
        files += 1;
        let known = match (g, Language::of(path)) {
            (Some(g), Some(l)) if files <= READ => g.look_in(path, &text, l, name, &[]),
            _ => vec![],
        };
        let lines: Vec<&str> = text.split('\n').collect();
        for s in these {
            if let Some(p) = known.iter().find(|p| p.line == s.line && p.at.start == s.at.start) {
                out.push(p.clone());
                continue;
            }
            let line = lines.get(s.line).copied().unwrap_or("").trim_end();
            let lead = (line.len() - line.trim_start().len()).min(s.at.start);
            // Generated files can have lines of any length.
            let from = line.floor_char_boundary(if s.at.start > 160 { s.at.start - 60 } else { lead });
            let to = line.ceil_char_boundary((from + 300).max(s.at.end).min(line.len()));
            out.push(Place {
                path: path.clone(),
                line: s.line,
                at: s.at.clone(),
                text: line[from..to].to_string(),
                mark: s.at.start - from..s.at.end - from,
                ..Place::default()
            })
        }
    }
    out
}

/// What a tool is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doings {
    /// Nothing. It hasn't been asked for, or no file needs it yet.
    Off,
    Getting,
    Starting,
    Ready,
    /// It was stopped to give its memory back, and starts again when it is needed.
    Resting,
    Failed(String),
}

/// A tool that this project could use.
#[derive(Clone, Debug)]
pub struct ToolView {
    pub tool: Tool,
    /// What the user said about it in this project.
    pub on: Option<bool>,
    pub now: Doings,
    /// The one that is there already, as soon as someone has looked.
    pub found: Option<Found>,
    /// How many bytes must be downloaded before it can start.
    pub get: Option<u64>,
    /// Why it can't work as it should, in its own words.
    pub trouble: Option<String>,
    sought: bool,
    /// Bytes of memory.
    pub memory: u64,
    pub without_packages: bool,
    root: PathBuf,
    /// The text it was asked about last, and when.
    asked: Option<(u64, u64)>,
    waiting: bool,
    /// It had not read the whole project when it answered last.
    busy: bool,
    /// How often it ended by itself since it last gave an answer.
    tries: u32,
    stop: Arc<AtomicBool>,
}

/// Our folder for a project. Swift builds there, and Rust keeps notes there, so that nothing changes in the project itself.
fn build_folder(all: &Path, root: &Path) -> PathBuf {
    let name = |p: &Path| hexcomb_review::Print::of(&p.to_string_lossy(), &[]).short();
    let mine = all.join(format!("{:016x}", name(root)));
    let _ = fs::create_dir_all(&mine);
    keep(&mine);
    mine
}
/// Notes that a folder is in use, and removes those beside it that nobody used for a month.
fn keep(mine: &Path) {
    let month = Duration::from_secs(30 * 24 * 3600);
    let old = |p: &Path| fs::metadata(p.join("used")).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > month));
    let all = mine.parent().and_then(|p| fs::read_dir(p).ok());
    for d in all.into_iter().flatten().flatten().map(|d| d.path()).filter(|d| *d != mine && old(d)) {
        let _ = fs::remove_dir_all(d);
    }
    let _ = fs::write(mine.join("used"), "");
}

/// Without a key or a click for this long, tools give their memory back.
const REST: Duration = Duration::from_secs(15 * 60);
/// The offer goes away by itself after this long. The word at the top stays.
const SHOWN: Duration = Duration::from_secs(60);

impl App {
    // ---- The offer ------------------------------------------------------------------------------------------------------
    /// Notes which tools the project could use, and looks for them on this computer.
    pub(crate) fn tools_wanted(&mut self, all: Vec<Tool>) {
        for t in all {
            if self.tools.iter().all(|v| v.tool != t) {
                self.tools.push(ToolView {
                    tool: t,
                    on: self.notes.tool(t.id()),
                    now: Doings::Off,
                    found: None,
                    get: None,
                    trouble: None,
                    sought: false,
                    memory: 0,
                    without_packages: false,
                    root: PathBuf::new(),
                    asked: None,
                    waiting: false,
                    busy: false,
                    tries: 0,
                    stop: Arc::default(),
                })
            }
        }
        self.seek_tools()
    }
    /// Tools are only for projects that the user trusts.
    pub(crate) fn seek_tools(&mut self) {
        let new: Vec<Tool> = self.tools.iter().filter(|v| !v.sought).map(|v| v.tool).collect();
        if self.trusted() && !new.is_empty() {
            self.jobs.push(Job::Tool(Order::Seek(new)))
        }
    }
    pub(crate) fn sought(&mut self, all: Vec<(Tool, Option<Found>, Option<u64>)>, computer: Option<u64>) {
        self.computer = computer;
        for (t, f, get) in all {
            if let Some(v) = self.tool_mut(t) {
                (v.found, v.get, v.sought) = (f, get, true)
            }
        }
        // What can't be had isn't offered.
        let can = |v: &ToolView| v.found.is_some() || v.get.is_some();
        let gone: Vec<Tool> = self.tools.iter().filter(|v| v.sought && !can(v)).map(|v| v.tool).collect();
        self.tools.retain(|v| !gone.contains(&v.tool));
        if self.tools.iter().any(|v| v.on.is_none()) {
            self.offer = Some(Instant::now())
        }
        self.mind_tools()
    }
    /// Whether the offer is on the screen.
    pub fn offering(&self) -> bool {
        self.offer.is_some_and(|o| o.elapsed() < SHOWN) && matches!(self.mode, Mode::Work) && self.dialog.is_none()
    }
    pub(crate) fn offer_ends(&self) -> Option<Instant> {
        self.offer.map(|o| o + SHOWN).filter(|o| *o > Instant::now())
    }
    pub fn show_tools(&mut self) {
        self.offer = None;
        if !self.trusted() {
            self.say("The tools of a language can run code of a project, so it must be trusted first: File › Trust This Project");
            return;
        }
        if self.tools.is_empty() {
            self.say("Hexcomb has no tool for the languages of this project yet. So far there are TypeScript, JavaScript, Python, PHP, Go, Swift, Rust, and C and C++ if there is a compile_commands.json");
            return;
        }
        // The one that needs attention comes first.
        let failed = self.tools.iter().position(|v| matches!(v.now, Doings::Failed(_)));
        let sel = failed.or(self.tools.iter().position(|v| v.on.is_none())).unwrap_or(0);
        self.mode = Mode::Tools { sel }
    }
    pub(crate) fn tools_key(&mut self, sel: usize, p: Press) {
        let last = self.tools.len().saturating_sub(1);
        let (sel, tool) = (sel.min(last), self.tools.get(sel.min(last)).map(|v| v.tool));
        self.mode = Mode::Tools {
            sel: match p.key {
                Key::Down => (sel + 1).min(last),
                Key::Up => sel.saturating_sub(1),
                _ => sel,
            },
        };
        match p.key {
            Key::Esc => self.mode = Mode::Work,
            Key::Enter | Key::Char(' ') => {
                if let Some(t) = tool {
                    let on = self.tool(t).is_some_and(|v| v.on != Some(true) || matches!(v.now, Doings::Failed(_)));
                    self.set_tool(t, on)
                }
            }
            Key::Char('y' | 'Y') => {
                let all: Vec<Tool> = self.tools.iter().filter(|v| v.on != Some(true)).map(|v| v.tool).collect();
                all.into_iter().for_each(|t| self.set_tool(t, true))
            }
            Key::Char('n' | 'N') => {
                let all: Vec<Tool> = self.tools.iter().filter(|v| v.on.is_none()).map(|v| v.tool).collect();
                all.into_iter().for_each(|t| self.set_tool(t, false));
                self.mode = Mode::Work
            }
            _ => {}
        }
    }
    /// Turns a tool on or off in this project, and remembers it.
    pub(crate) fn set_tool(&mut self, t: Tool, on: bool) {
        if let Err(e) = self.notes.set_tool(t.id(), on) {
            self.say(format!("Your choice could not be saved: {e}"))
        }
        if self.tools.iter().all(|v| v.on.is_some() || v.tool == t) {
            self.offer = None
        }
        let Some(v) = self.tool_mut(t) else { return };
        v.on = Some(on);
        if on {
            if matches!(v.now, Doings::Failed(_)) {
                v.now = Doings::Off
            }
            // It may have been installed in the meantime.
            v.sought = v.found.is_some() && v.get.is_none();
            self.seek_tools();
            return self.mind_tools();
        }
        self.halt(t, Doings::Off)
    }
    pub fn tool(&self, t: Tool) -> Option<&ToolView> {
        self.tools.iter().find(|v| v.tool == t)
    }
    fn tool_mut(&mut self, t: Tool) -> Option<&mut ToolView> {
        self.tools.iter_mut().find(|v| v.tool == t)
    }
    /// Ends a tool, and takes away what it said.
    fn halt(&mut self, t: Tool, now: Doings) {
        self.end(Doing::Tool(t));
        let Some(v) = self.tool_mut(t) else { return };
        v.stop.store(true, Relaxed);
        (v.now, v.memory, v.asked, v.waiting) = (now, 0, None, false);
        self.jobs.push(Job::Tool(Order::Stop(t)));
        for tab in &mut self.tabs {
            let l = Language::of(&tab.path).or(tab.diff().and_then(|d| Language::of(&d.file.path)));
            if l.and_then(Tool::of) == Some(t) {
                match &mut tab.body {
                    Body::File(f) => f.problems = None,
                    Body::Diff(d) => d.problems = None,
                    Body::Merge(_) => {}
                }
            }
        }
    }

    // ---- Starting and asking ------------------------------------------------------------------------------------------------
    /// The open tab as something a tool can be asked about. Only what is in a folder counts, because a tool needs all files.
    fn checkable(&self) -> Option<Check> {
        let t = self.tab()?;
        let (path, version) = match &t.body {
            Body::File(f) => (t.path.clone(), f.buffer.version),
            Body::Diff(d) if d.ready && d.data.why.is_none() => {
                // Only a comparison with the files in a folder shows what a tool can see.
                let path = match &d.source {
                    Source::Work => d.file.path.clone(),
                    Source::Review { folder: Some(f), .. } if *f == self.root => d.file.path.clone(),
                    Source::Review { folder: Some(f), .. } => f.join(&d.file.path).to_string_lossy().into_owned(),
                    _ => return None,
                };
                if d.file.kind == hexcomb_git::Kind::Deleted {
                    return None;
                }
                let print = d.data.prints.iter().fold(0u64, |n, p| n.rotate_left(5) ^ p.short());
                (path, print)
            }
            _ => return None,
        };
        let language = Language::of(&path)?;
        let tool = Tool::of(language)?;
        let (root, path, _) = self.home_of(&path);
        // The text is added only when it is really asked about.
        Some(Check { tool, root, path, language, text: Arc::default(), about: (t.id, version), edited: vec![], stop: Arc::default() })
    }
    /// Does what the tools need next: getting one, starting one, or asking about the open file. This is called after every key and
    /// every answer, so it is quick when there is nothing to do.
    pub(crate) fn mind_tools(&mut self) {
        if self.tools.iter().all(|v| v.on != Some(true)) || !self.trusted() {
            return;
        }
        // Getting one needn't wait until a file is open.
        let get: Vec<Tool> = self
            .tools
            .iter()
            .filter(|v| v.on == Some(true) && v.sought && v.get.is_some() && matches!(v.now, Doings::Off | Doings::Resting))
            .map(|v| v.tool)
            .collect();
        get.into_iter().for_each(|t| self.get_tool(t));
        let Some(mut c) = self.checkable() else { return };
        let (t, away) = (c.tool, self.last_key.elapsed() >= REST);
        let Some(v) = self.tool_mut(t) else { return };
        if v.on != Some(true) || v.found.is_none() || v.get.is_some() {
            return;
        }
        match v.now {
            Doings::Off | Doings::Resting if !away => self.start_tool(t, c.root),
            Doings::Ready if v.root != c.root => self.start_tool(t, c.root),
            Doings::Ready if !v.waiting && v.asked != Some(c.about) => {
                (v.asked, v.waiting) = (Some(c.about), true);
                c.stop = v.stop.clone();
                c.text = Arc::new(match self.tab().map(|t| &t.body) {
                    Some(Body::File(f)) => f.buffer.plain(),
                    Some(Body::Diff(d)) => d.data.new.raw().to_string(),
                    _ => return,
                });
                let home = |p: &str| Some(self.home_of(p)).filter(|h| h.0 == c.root).map(|h| h.1);
                // Someone else may change files that are open here too. Only what isn't saved yet is newer than the disk.
                let edited = self.tabs.iter().filter(|t| t.id != c.about.0).filter_map(|t| Some((self.path_of(t), t.writing_view()?)));
                let edited = edited.filter(|(_, f)| f.buffer.dirty());
                c.edited = edited
                    .filter_map(|(p, f)| Some((home(&p)?, f.language?, f.buffer.plain())))
                    .filter(|e| Tool::of(e.1) == Some(t) && e.0 != c.path)
                    .collect();
                self.jobs.push(Job::Tool(Order::Check(Box::new(c))))
            }
            _ => {}
        }
    }
    fn get_tool(&mut self, t: Tool) {
        let Some(size) = self.tool(t).and_then(|v| v.get) else { return };
        let stop: Arc<AtomicBool> = Arc::default();
        self.begin(Doing::Tool(t), format!("Getting the {} tool", t.name()), Some(stop.clone()));
        self.progress(Doing::Tool(t), 0, size);
        if let Some(v) = self.tool_mut(t) {
            (v.now, v.stop) = (Doings::Getting, stop.clone())
        }
        self.jobs.push(Job::Tool(Order::Get(t, stop)))
    }
    fn start_tool(&mut self, t: Tool, root: PathBuf) {
        let stop: Arc<AtomicBool> = Arc::default();
        self.begin(Doing::Tool(t), format!("Starting the {} tool", t.name()), Some(stop.clone()));
        let Some(v) = self.tool_mut(t) else { return };
        // A question to the one that runs now needn't be answered any more.
        v.stop.store(true, Relaxed);
        v.stop = stop.clone();
        (v.now, v.root, v.asked, v.waiting) = (Doings::Starting, root.clone(), None, false);
        self.jobs.push(Job::Tool(Order::Start(t, root, stop)))
    }
    /// The user stopped getting or starting a tool. That is a no, until it is turned on again.
    pub(crate) fn stopped_tool(&mut self, t: Tool) {
        self.set_tool(t, false)
    }

    // ---- What comes back ------------------------------------------------------------------------------------------------------
    pub(crate) fn getting(&mut self, t: Tool, n: u64) {
        if let Some(size) = self.tool(t).and_then(|v| v.get) {
            self.progress(Doing::Tool(t), n, size)
        }
    }
    pub(crate) fn got(&mut self, t: Tool, r: Result<(), String>) {
        if self.tool(t).is_none_or(|v| v.now != Doings::Getting) {
            return;
        }
        self.end(Doing::Tool(t));
        match r {
            Ok(()) => {
                if let Some(v) = self.tool_mut(t) {
                    (v.now, v.sought) = (Doings::Off, false)
                }
                self.seek_tools()
            }
            Err(why) => self.tool_failed(t, why),
        }
    }
    fn tool_failed(&mut self, t: Tool, why: String) {
        self.halt(t, Doings::Failed(clean(&why)));
        self.say(format!("The {} tool doesn't work, because {why}", t.name()))
    }
    pub(crate) fn started(&mut self, t: Tool, root: PathBuf, r: Result<Found, String>) {
        if self.tool(t).is_none_or(|v| v.now != Doings::Starting || v.root != root) {
            return;
        }
        self.end(Doing::Tool(t));
        match r {
            Ok(f) => {
                if let Some(v) = self.tool_mut(t) {
                    (v.now, v.found) = (Doings::Ready, Some(f))
                }
                self.mind_tools()
            }
            Err(why) => self.tool_failed(t, why),
        }
    }
    pub(crate) fn checked(&mut self, c: Checked) {
        let (id, version) = c.about;
        let most = self.computer.map_or(u64::MAX, |m| m / 2);
        let Some(v) = self.tool_mut(c.tool) else { return };
        if v.now != Doings::Ready {
            return;
        }
        v.trouble = c.trouble.map(|t| clean(t.lines().next().unwrap_or("")));
        (v.waiting, v.busy, v.memory, v.without_packages, v.tries) = (false, c.busy, c.memory, c.without_packages, 0);
        if c.memory > most {
            return self.tool_failed(c.tool, "this project needs more than half of this computer's memory".into());
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            match &mut t.body {
                // An answer about an older text is of no use. The next one is on its way.
                Body::File(f) if f.buffer.version == version => f.problems = c.problems,
                Body::Diff(d) => d.problems = c.problems,
                _ => {}
            }
        }
        self.mind_tools()
    }
    /// A tool ended by itself. It gets a few more chances.
    pub(crate) fn lost(&mut self, t: Tool, why: String) {
        let Some(v) = self.tool_mut(t) else { return };
        if v.now != Doings::Ready {
            return;
        }
        v.tries += 1;
        if v.tries >= 3 {
            return self.tool_failed(t, why);
        }
        let tries = v.tries;
        self.halt(t, Doings::Off);
        if let Some(v) = self.tool_mut(t) {
            v.tries = tries
        }
        self.mind_tools()
    }
    /// Other packages are installed now, so it has to start again.
    pub(crate) fn packages_changed(&mut self, t: Tool) {
        if let Some(v) = self.tool(t).filter(|v| v.now == Doings::Ready) {
            let root = v.root.clone();
            self.start_tool(t, root)
        }
    }
    /// Asks again about the open file every few seconds, because other files may have changed. If nobody is there, tools rest.
    pub(crate) fn tools_tick(&mut self) {
        let away = self.last_key.elapsed() >= REST;
        let ready: Vec<Tool> = self.tools.iter().filter(|v| v.now == Doings::Ready).map(|v| v.tool).collect();
        for t in ready {
            if away {
                self.halt(t, Doings::Resting)
            } else if let Some(v) = self.tool_mut(t) {
                v.asked = None
            }
        }
        self.mind_tools()
    }

    // ---- For the interface ------------------------------------------------------------------------------------------------------
    /// The tool to ask about names in a folder, if it is ready.
    pub(crate) fn tool_for(&self, l: Language, root: &Path) -> Option<Tool> {
        let t = Tool::of(l)?;
        self.tool(t).filter(|v| v.now == Doings::Ready && v.root == root).map(|v| v.tool)
    }
    /// A short word about each tool, for the top of the screen. `true` if it wants an answer.
    pub fn tool_words(&self) -> Vec<(String, bool)> {
        if !self.trusted() {
            return vec![];
        }
        let known: Vec<&ToolView> = self.tools.iter().filter(|v| v.sought || v.on.is_some()).collect();
        let open: Vec<&str> = known.iter().filter(|v| v.on.is_none()).map(|v| v.tool.name()).collect();
        let mut out = vec![];
        if !open.is_empty() {
            out.push((format!("Exact answers for {}?", and(&open)), true))
        }
        for v in known.iter().filter(|v| v.on.is_some()) {
            let name = v.tool.name();
            out.push((
                match &v.now {
                    _ if v.on == Some(false) => format!("{name} tool: off"),
                    // It comes to life with the first file.
                    Doings::Off => format!("{name} tool: on"),
                    Doings::Getting => format!("{name} tool: on its way"),
                    Doings::Starting => format!("{name} tool: starting"),
                    Doings::Ready if v.reads() => format!("{name} tool: reading the project"),
                    Doings::Ready => format!("{name} ✓ {} MB", v.memory >> 20),
                    Doings::Resting => format!("{name} tool: resting"),
                    Doings::Failed(_) => format!("{name} tool: failed"),
                },
                false,
            ))
        }
        out
    }
    /// What is wrong in the open tab, if a tool has said so. Otherwise only syntax errors are known.
    pub(crate) fn problems(&self) -> Option<&Vec<Problem>> {
        match &self.tab()?.body {
            Body::File(f) => f.problems.as_ref(),
            Body::Diff(d) => d.problems.as_ref(),
            Body::Merge(_) => None,
        }
    }
}

impl ToolView {
    /// Whether it is still reading the project, so it may know less than it will.
    pub fn reads(&self) -> bool {
        self.now == Doings::Ready && (self.busy || self.waiting && self.memory == 0)
    }
    /// What it needs besides itself, in words.
    pub fn also(&self, makers: &Makers) -> Option<String> {
        let get = self.get?;
        if self.found.is_some() {
            return Some(format!("Rust's own source code is missing. That is {:.1} MB to download.", get as f64 / 1e6));
        }
        (Some(get) > makers.size(self.tool)).then(|| "The download includes Rust's own source code, which isn't installed.".into())
    }
    /// Where it comes from, in words.
    pub fn from(&self, makers: &Makers) -> String {
        let (program, maker) = self.tool.made();
        match &self.found {
            Some(f) => {
                let whose = match f.whose {
                    Whose::Project => "this project's own",
                    Whose::Computer => "already on this computer",
                    Whose::Hexcomb => "already downloaded",
                };
                format!("{program} {} by {maker}, {whose}", f.version)
            }
            None => {
                let then = if makers.builds(self.tool) { ", then built here with your Go" } else { "" };
                let size = self.get.map_or(String::new(), |s| format!(", {:.1} MB to download{then}", s as f64 / 1e6));
                format!("{program} {} by {maker}{size}", makers.version(self.tool))
            }
        }
    }
}

/// Joins names as people do: “A, B and C”.
pub fn and(names: &[&str]) -> String {
    match names {
        [most @ .., last] if !most.is_empty() => format!("{} and {last}", most.join(", ")),
        _ => names.concat(),
    }
}

/// How many problems count as errors.
pub(crate) fn errors(all: &[Problem]) -> usize {
    all.iter().filter(|p| p.weight == Weight::Error).count()
}
/// Keeps problems next to their lines while newer ones are worked out after an edit.
pub(crate) fn shift(all: &mut Option<Vec<Problem>>, line: usize, before: usize, after: usize) {
    if let Some(all) = all {
        if after < before {
            all.retain(|p| p.line <= line || p.line > line + before - after)
        }
        all.iter_mut().filter(|p| p.line > line).for_each(|p| p.line = p.line + after - before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Keymap, Terminal};

    #[test]
    fn tools_rest_while_nobody_is_there() {
        let d = std::env::temp_dir().join(format!("hexcomb-rest-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.py"), "x = 1\n").unwrap();
        let mut a = App::new(d.clone(), None, None, Terminal::default(), Keymap::default());
        let orders = |a: &mut App| a.jobs.drain(..).filter_map(|j| if let Job::Tool(o) = j { Some(o) } else { None }).collect::<Vec<_>>();
        let found = Found {
            program: "ty".into(),
            version: "1".into(),
            whose: Whose::Computer,
            settings: vec![],
            args: vec![],
            options: Default::default(),
        };
        a.tools_wanted(vec![Tool::Python]);
        a.take(Event::Sought(vec![(Tool::Python, Some(found.clone()), None)], None));
        a.set_tool(Tool::Python, true);
        assert!(!orders(&mut a).iter().any(|o| matches!(o, Order::Start(..))), "nothing runs before a file needs it");
        a.open_file("a.py", None);
        a.press(Key::Down.into());
        assert!(matches!(orders(&mut a)[..], [Order::Start(..)]));
        a.take(Event::Started(Tool::Python, d.clone(), Ok(found.clone())));
        orders(&mut a);
        a.tools_tick();
        assert_eq!(a.tool(Tool::Python).unwrap().now, Doings::Ready);
        a.last_key = Instant::now().checked_sub(REST).unwrap();
        a.tools_tick();
        assert_eq!(a.tool(Tool::Python).unwrap().now, Doings::Resting);
        assert!(matches!(orders(&mut a)[..], [Order::Stop(_)]), "it stops, and isn't started again at once");
        a.press(Key::Down.into());
        assert!(matches!(orders(&mut a)[..], [Order::Start(..)]), "the first key brings it back");
        fs::remove_dir_all(&d).unwrap();
    }
}
