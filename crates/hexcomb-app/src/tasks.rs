//! What goes on in the background, so the user can see what is loading and stop it where that is possible.
use crate::{
    App, Body, Mode, Part,
    jobs::Job,
    keys::{Key, Press},
};
use hexcomb_text::{Language, Pack};
use hexcomb_tools::Tool;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// What a task is for. There is never more than one of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// A change to the repository.
    Act,
    /// Following a name through the code.
    Ask,
    Files,
    History,
    Review,
    /// Getting a grammar.
    Get(Part),
    /// Getting or starting a language's tool.
    Tool(Tool),
    /// Adding the plugin to an agent's program.
    Connect,
}

#[derive(Debug)]
pub struct Task {
    pub what: Doing,
    pub name: String,
    pub since: Instant,
    /// How much is done, out of how much, in bytes.
    pub done: Option<(u64, u64)>,
    /// Why it didn't work. It can be tried again then.
    pub failed: Option<String>,
    stop: Option<Arc<AtomicBool>>,
}
impl Task {
    pub fn can_stop(&self) -> bool {
        self.stop.is_some() && self.failed.is_none()
    }
    /// Its name, and how far it is.
    pub fn says(&self) -> String {
        match self.done {
            Some((n, all)) => {
                let size = format!("{:.1} MB", all as f64 / 1e6);
                match n {
                    0 => format!("{}, {size}", self.name),
                    n if n >= all => format!("{}, putting it in place", self.name),
                    n => format!("{}, {}% of {size}", self.name, n * 100 / all.max(1)),
                }
            }
            None => self.name.clone(),
        }
    }
}

/// What is done sooner than this is never shown. It would only flicker.
const QUICK: Duration = Duration::from_millis(300);

impl App {
    pub(crate) fn begin(&mut self, what: Doing, name: impl Into<String>, stop: Option<Arc<AtomicBool>>) {
        self.end(what);
        self.tasks.push(Task { what, name: name.into(), since: Instant::now(), done: None, failed: None, stop })
    }
    pub(crate) fn end(&mut self, what: Doing) {
        self.tasks.retain(|t| t.what != what)
    }
    pub(crate) fn doing(&self, what: Doing) -> Option<&Task> {
        self.tasks.iter().find(|t| t.what == what)
    }
    /// What takes long enough to be worth showing. Changes to the repository always are.
    pub fn loading(&self) -> Vec<&Task> {
        self.tasks.iter().filter(|t| t.failed.is_none() && (t.what == Doing::Act || t.since.elapsed() >= QUICK)).collect()
    }
    /// When a task becomes worth showing, if one is about to.
    pub(crate) fn next_reveal(&self) -> Option<Instant> {
        self.tasks.iter().filter(|t| t.what != Doing::Act).map(|t| t.since + QUICK).filter(|t| *t > Instant::now()).min()
    }
    pub(crate) fn tasks_key(&mut self, sel: usize, p: Press) {
        let last = self.tasks.len().saturating_sub(1);
        let sel = match p.key {
            Key::Esc => return,
            Key::Down => (sel + 1).min(last),
            Key::Up => sel.saturating_sub(1),
            Key::Enter | Key::Char('r' | 'R') => {
                self.try_again(sel);
                sel
            }
            Key::Delete | Key::Backspace | Key::Char('x' | 'X') => {
                self.stop_task(sel);
                sel
            }
            _ => sel,
        };
        self.mode = Mode::Tasks { sel: sel.min(self.tasks.len().saturating_sub(1)) }
    }
    pub(crate) fn try_again(&mut self, i: usize) {
        if let Some(Task { what: Doing::Get(p), failed: Some(_), .. }) = self.tasks.get(i) {
            let p = *p;
            self.end(Doing::Get(p));
            self.gave_up.remove(&p);
            self.need(p)
        }
    }
    pub(crate) fn stop_task(&mut self, i: usize) {
        let Some(t) = self.tasks.get(i) else { return };
        let what = t.what;
        if t.failed.is_some() {
            return self.end(what);
        }
        match &t.stop {
            Some(s) => {
                s.store(true, Relaxed);
                self.end(what);
                if what == Doing::Ask {
                    self.leads.busy = false;
                    self.leads.run += 1
                }
                match what {
                    Doing::Get(p) => drop(self.gave_up.insert(p)),
                    Doing::Tool(t) => self.stopped_tool(t),
                    _ => {}
                }
            }
            None => self.say("This can't be stopped halfway"),
        }
    }
}

// ---- Grammars that aren't part of Hexcomb ---------------------------------------------------------------------------------
impl App {
    /// Stops every grammar that is on its way.
    pub(crate) fn stop_grammars(&mut self) {
        self.tasks.retain(|t| {
            let grammar = matches!(t.what, Doing::Get(_));
            if let (true, Some(s)) = (grammar, &t.stop) {
                s.store(true, Relaxed)
            }
            !grammar
        })
    }
    /// Gets a grammar in the background if it isn't here yet. Files stay plain until it is.
    pub(crate) fn need(&mut self, p: Part) {
        let Some(size) = self.shop.size(p) else { return };
        let under_way = self.doing(Doing::Get(p)).is_some();
        if !self.settings.downloads
            || under_way
            || self.gave_up.contains(&p)
            || self.grammars.folder().is_none()
            || p.is_here(&self.grammars)
        {
            return;
        }
        let stop: Arc<AtomicBool> = Arc::default();
        self.begin(Doing::Get(p), format!("Getting {}", p.name()), Some(stop.clone()));
        self.progress(Doing::Get(p), 0, size);
        self.jobs.push(Job::Fetch { part: p, shop: self.shop.clone(), stop })
    }
    pub(crate) fn progress(&mut self, what: Doing, n: u64, all: u64) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.what == what) {
            t.done = Some((n, all))
        }
    }
    pub(crate) fn fetched(&mut self, p: Part, r: Result<(), String>) {
        match r {
            Ok(()) => {
                self.end(Doing::Get(p));
                let mut name = p.name().to_string();
                name[..1].make_ascii_uppercase();
                self.say(format!("{name} is ready, and stays on this computer for all projects"));
                match p {
                    Part::Grammar(p) => self.colour_again(p),
                    Part::Reader => self.reader_came(),
                }
            }
            Err(why) => {
                // If the user stopped it, there is nothing left to say.
                let Some(t) = self.tasks.iter_mut().find(|t| t.what == Doing::Get(p)) else { return };
                (t.failed, t.done) = (Some(why.clone()), None);
                self.gave_up.insert(p);
                self.say(match p {
                    Part::Reader => format!("Databases and spreadsheets can't be shown for now, because {why}"),
                    _ => format!("{} files stay plain for now, because {why}", p.name()),
                })
            }
        }
    }
    /// Reads every open file again that was waiting for a grammar.
    fn colour_again(&mut self, p: Pack) {
        let waits = |path: &str| Language::of(path).and_then(Language::pack) == Some(p);
        for i in 0..self.tabs.len() {
            if !waits(&self.tabs[i].path) {
                continue;
            }
            match &mut self.tabs[i].body {
                Body::File(f) => {
                    f.forget_colours();
                    self.paint(i)
                }
                Body::Diff(d) => self.jobs.push(Job::Compare { source: d.source.clone(), file: d.file.clone() }),
                Body::Merge(_) => {}
            }
        }
    }
}
