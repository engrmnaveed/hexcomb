//! A project in a folder of its own, and Hexcomb working on it. Whatever more than one file of tests needs for that is here.
//!
//! Tests never reach the user's own settings, other projects or the internet. So Hexcomb is started only with `start`, and Git only
//! with `git` or `command`. A rule in `crates/hexcomb/tests/rules.rs` checks that.
#![allow(dead_code)] // Every file of tests uses another part.
use hexcomb_app::{
    App, Toolbox,
    fetch::Makers,
    git::{Repo, real},
    jobs::{Bench, Event, Runner},
    keys::{Key, Keymap, Press, Terminal},
};
use hexcomb_tui::draw;
use ratatui::{Terminal as Screen, backend::TestBackend, style::Color};
use std::{
    env, fs,
    ops::Deref,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// A folder that goes away with the last one who uses it.
pub struct Folder(PathBuf);
impl Folder {
    pub fn new(name: &str) -> Arc<Folder> {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = env::temp_dir().join(format!("hexcomb-{name}-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        fs::create_dir_all(&d).unwrap();
        Arc::new(Folder(real(&d).unwrap()))
    }
}
impl Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        // Programs that were just stopped can hold a file for a moment on Windows.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100))
        }
    }
}

// ---- Git ---------------------------------------------------------------------------------------------------------------
/// Git in a folder. It knows nothing of the settings of whoever runs the tests, nor of a hook that they may run in.
pub fn command(dir: &Path) -> Command {
    let mut c = Command::new("git");
    for (name, _) in env::vars_os().filter(|v| v.0.to_string_lossy().starts_with("GIT_")) {
        c.env_remove(name);
    }
    c.arg("-C").arg(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").stdin(Stdio::null());
    c
}
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = command(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}
/// Makes a repository. Hexcomb itself asks Git with the user's settings, as it should, so those that could change a test are set here.
pub fn init(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    let own = dir.join(".git");
    let at = |name: &str| own.join(name).to_string_lossy().replace('\\', "/");
    let settings = format!(
        "[user]\n\tname = Test\n\temail = t@example.com\n[commit]\n\tgpgsign = false\n[tag]\n\tgpgsign = false\n\
         [core]\n\tautocrlf = false\n\tfsmonitor = false\n\thooksPath = \"{}\"\n\texcludesFile = \"{}\"\n\tattributesFile = \"{}\"\n\
         [merge]\n\tconflictStyle = merge\n[rerere]\n\tenabled = false\n[pull]\n\trebase = false\n[push]\n\tdefault = simple\n",
        at("hooks"),
        at("no excludes"),
        at("no attributes")
    );
    let before = fs::read_to_string(own.join("config")).unwrap();
    fs::write(own.join("config"), before + &settings).unwrap()
}
pub fn put(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap()
}
pub fn save(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", message]);
}

// ---- Hexcomb -----------------------------------------------------------------------------------------------------------
/// Hexcomb on a project, as if a person had just opened it, but with nothing that it could download.
pub fn start(home: &Path, repo: Option<Repo>, notes: &Path) -> App {
    let term = Terminal { every_key: true, ..Terminal::default() };
    let mut app = App::new(home.into(), repo, Some(notes.into()), term, Keymap::default());
    app.shop = Arc::default();
    app
}

/// Who does the work that Hexcomb gives to the background.
pub enum Work {
    /// The test's own thread, at once and one after the other. So the result is the same every time.
    AtOnce(Box<Bench>),
    /// Hexcomb's real threads.
    Threads(Runner, Receiver<Event>),
    /// The test itself, which looks at the jobs and makes up answers.
    Nobody,
}
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    AtOnce,
    Threads,
    Nobody,
}

pub struct Desk {
    pub app: App,
    pub home: PathBuf,
    pub work: Work,
    /// How long `until` waits.
    pub patience: Duration,
    /// Draws after everything that happens, as the program does.
    pub draws: bool,
    view: Screen<TestBackend>,
    pub top: Arc<Folder>,
}
impl Drop for Desk {
    fn drop(&mut self) {
        // Whatever still runs has to end before the folder can go.
        self.work = Work::Nobody;
        self.app.toolbox = Arc::new(Toolbox::new(None, Makers::default(), PathBuf::new(), false))
    }
}
impl Desk {
    /// Opens a folder in `top`, where Hexcomb also keeps its notes. `prepare` can change the app before anything starts.
    pub fn at(top: &Arc<Folder>, home: &Path, how: How, prepare: impl FnOnce(&mut App)) -> Desk {
        let repo = Repo::open(home).ok();
        let mut app = start(home, repo.clone(), &top.join("notes"));
        prepare(&mut app);
        let (home, grammars, toolbox) = (home.to_path_buf(), app.grammars.clone(), app.toolbox.clone());
        let work = match how {
            How::AtOnce => Work::AtOnce(Box::new(Bench::new(home.clone(), repo, grammars, toolbox))),
            How::Threads => {
                let (tx, rx) = channel();
                Work::Threads(Runner::new(home.clone(), repo, grammars, toolbox, move |e| drop(tx.send(e))), rx)
            }
            How::Nobody => Work::Nobody,
        };
        let view = Screen::new(TestBackend::new(app.windows.size.0, app.windows.size.1)).unwrap();
        Desk { app, home, work, patience: Duration::from_secs(40), draws: false, view, top: top.clone() }
    }
    /// Does all the work there is, until nothing is left to do now.
    pub fn settle(&mut self) {
        loop {
            if self.app.jobs.is_empty() {
                if self.app.next_tick() > Instant::now() {
                    return;
                }
                self.app.tick();
                if self.app.jobs.is_empty() {
                    return;
                }
            }
            self.work()
        }
    }
    /// Does what is waiting now, but not what comes of it.
    pub fn work(&mut self) {
        let Work::AtOnce(bench) = &mut self.work else { panic!("nobody here works at once") };
        for j in std::mem::take(&mut self.app.jobs) {
            let out = Mutex::new(vec![]);
            bench.run(j, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
            out.into_inner().unwrap().into_iter().for_each(|e| self.app.take(e))
        }
    }
    /// Gives the threads what is waiting, and takes in what they have found by now.
    pub fn go_on(&mut self) {
        let Work::Threads(runner, rx) = &self.work else { panic!("no threads work here") };
        self.app.jobs.drain(..).for_each(|j| runner.submit(j));
        rx.try_iter().for_each(|e| self.app.take(e))
    }
    /// Lets the threads work until something is so, and says how long that took.
    pub fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) -> Duration {
        let t = Instant::now();
        while !done(&self.app) {
            if t.elapsed() > self.patience {
                let (screen, note, tools) = (self.screen(), &self.app.note, &self.app.tools);
                panic!("waited too long for {what}: {note:?} {tools:?}\n{screen}")
            }
            if self.app.next_tick() <= Instant::now() {
                self.app.tick()
            }
            let Work::Threads(runner, rx) = &self.work else { panic!("nobody works on {what}") };
            self.app.jobs.drain(..).for_each(|j| runner.submit(j));
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(10)) {
                self.app.take(e)
            }
            if self.draws {
                self.draw()
            }
        }
        t.elapsed()
    }

    // ---- What a person does and sees ----
    pub fn press(&mut self, p: Press) {
        self.app.press(p);
        match self.work {
            Work::AtOnce(_) => self.settle(),
            // Hexcomb knows only after drawing what fits.
            Work::Threads(..) => self.draw(),
            Work::Nobody => {}
        }
    }
    /// Presses keys written as in the menus, separated by spaces. A space in the name of a key is written as `_`.
    pub fn keys(&mut self, all: &str) {
        for k in all.split(' ') {
            self.press(Press::parse(&k.replace('_', " ")).unwrap_or_else(|| panic!("no key called {k}")))
        }
    }
    pub fn write(&mut self, t: &str) {
        for c in t.chars() {
            self.press(Key::Char(c).into())
        }
    }
    pub fn draw(&mut self) {
        let (w, h) = self.app.windows.size;
        let now = self.view.backend().buffer().area;
        if (now.width, now.height) != (w, h) {
            self.view = Screen::new(TestBackend::new(w, h)).unwrap()
        }
        self.view.draw(|f| draw(f, &mut self.app)).unwrap();
    }
    pub fn screen(&mut self) -> String {
        self.draw();
        let (w, h) = self.app.windows.size;
        let b = self.view.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }
    /// The colour of some text on the screen.
    pub fn colour(&mut self, what: &str) -> Color {
        let text = self.screen();
        let (y, line) = text.lines().enumerate().find(|l| l.1.contains(what)).unwrap_or_else(|| panic!("{what} is not on the screen"));
        // Some symbols take two places, but none stands before what tests look for.
        let x = line[..line.find(what).unwrap()].chars().count();
        self.view.backend().buffer()[(x as u16, y as u16)].fg
    }
    pub fn note(&self) -> &str {
        self.app.note.as_deref().unwrap_or("")
    }
    pub fn asked(&self) -> String {
        self.app.dialog.as_ref().map_or(String::new(), |d| format!("{}\n{}", d.title, d.body.join("\n")))
    }
}
