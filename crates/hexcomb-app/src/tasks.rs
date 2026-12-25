//! What goes on in the background, so the user can see what is loading and stop it where that is possible.
use crate::{
    App, Mode,
    keys::{Key, Press},
};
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
}

#[derive(Debug)]
pub struct Task {
    pub what: Doing,
    pub name: String,
    pub since: Instant,
    stop: Option<Arc<AtomicBool>>,
}
impl Task {
    pub fn can_stop(&self) -> bool {
        self.stop.is_some()
    }
}

/// What is done sooner than this is never shown. It would only flicker.
const QUICK: Duration = Duration::from_millis(300);

impl App {
    pub(crate) fn begin(&mut self, what: Doing, name: impl Into<String>, stop: Option<Arc<AtomicBool>>) {
        self.end(what);
        self.tasks.push(Task { what, name: name.into(), since: Instant::now(), stop })
    }
    pub(crate) fn end(&mut self, what: Doing) {
        self.tasks.retain(|t| t.what != what)
    }
    pub(crate) fn doing(&self, what: Doing) -> Option<&Task> {
        self.tasks.iter().find(|t| t.what == what)
    }
    /// What takes long enough to be worth showing. Changes to the repository always are.
    pub fn loading(&self) -> Vec<&Task> {
        self.tasks.iter().filter(|t| t.what == Doing::Act || t.since.elapsed() >= QUICK).collect()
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
            Key::Delete | Key::Backspace | Key::Char('x' | 'X') => {
                self.stop_task(sel);
                sel
            }
            _ => sel,
        };
        self.mode = Mode::Tasks { sel: sel.min(self.tasks.len().saturating_sub(1)) }
    }
    pub(crate) fn stop_task(&mut self, i: usize) {
        let Some(t) = self.tasks.get(i) else { return };
        let what = t.what;
        match &t.stop {
            Some(s) => {
                s.store(true, Relaxed);
                self.end(what);
                if what == Doing::Ask {
                    self.leads.busy = false;
                    self.leads.run += 1
                }
            }
            None => self.say("This can't be stopped halfway"),
        }
    }
}
