//! Find and replace: in the open file, where undo takes it back, and in all files of the project, which are copied first.
use crate::{
    App, Dialog, FileAct, Finder, Mode, Pane, Tab, Then, count,
    files::name,
    jobs::MOST_HITS,
    keys::{Cmd, Key, Press},
};
use hexcomb_search::{Hit, Swap, fingerprint};
use std::collections::BTreeMap;

/// Where the keys go while something is being replaced. Tab walks through them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stop {
    #[default]
    What,
    With,
    Hits,
    Switches,
}
impl Stop {
    const ALL: [Stop; 4] = [Stop::What, Stop::With, Stop::Hits, Stop::Switches];
    fn next(self, back: bool) -> Stop {
        let i = Stop::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Stop::ALL[(i + if back { 3 } else { 1 }) % 4]
    }
}

impl Finder {
    pub fn is_off(&self, h: &Hit) -> bool {
        self.off.contains(&(h.path.clone(), h.line))
    }
    /// The only tab that is searched, if it isn't the whole project.
    pub fn file(&self) -> Option<u64> {
        self.here
    }
    /// What replaces and what is replaced, or why that makes no sense.
    pub fn swap(&self) -> Result<Swap, String> {
        Swap::new(&self.query, &self.with.value())
    }
    /// The lines that would change.
    pub fn chosen(&self) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(|h| !self.is_off(h))
    }
    pub(crate) fn toggle(&mut self, k: usize) {
        let Some(h) = self.hits.get(k) else { return };
        let key = (h.path.clone(), h.line);
        if !self.off.remove(&key) {
            self.off.insert(key);
        }
    }
}

impl App {
    /// Opens the search, for finding only or for replacing too. `here` keeps it to the open file.
    pub(crate) fn open_finder(&mut self, replacing: bool, here: bool) {
        let here = if here {
            let Some(t) = self.tab() else { return };
            if t.open_text().is_none() || t.file().is_some_and(|f| f.why.is_some()) {
                return self.read_only();
            }
            Some(t.id)
        } else {
            None
        };
        let marked = self.selected_text().filter(|t| !t.contains('\n'));
        let text = marked.clone().or_else(|| (here.is_some() && !self.last_find.is_empty()).then(|| self.last_find.clone()));
        let f = &mut self.finder;
        // What was found in one file says nothing about all of them, and files may have changed since. Whoever replaces something
        // needs the lines as they are now.
        let again = replacing || f.old || f.here != here || here.is_some() || text.is_some();
        (f.replacing, f.here, f.stop) = (replacing, here, Stop::What);
        if let Some(t) = text {
            f.field = crate::Field::new(&t)
        }
        if marked.is_some() && replacing {
            f.stop = Stop::With
        }
        if again {
            self.search()
        }
        self.mode = Mode::Find
    }
    /// Finds in the open file, as it is on screen.
    pub(crate) fn search_here(&mut self, id: u64) {
        let r = match self.tabs.iter().find(|t| t.id == id).and_then(|t| Some((&t.path, t.open_text()?))) {
            Some((path, b)) => hexcomb_search::lines(path, b.lines(), &self.finder.query, MOST_HITS),
            None => Err("This file isn't open any more".into()),
        };
        let f = &mut self.finder;
        f.busy = false;
        match r {
            Ok((hits, total)) => (f.hits, f.total) = (hits, total),
            Err(e) => f.problem = Some(hexcomb_text::clean(&e)),
        }
    }

    /// Whether a file belongs to somebody's work in a folder of its own inside this project.
    fn is_agents(&self, path: &str) -> bool {
        let full = self.root.join(path);
        self.review
            .works
            .iter()
            .filter_map(|w| w.folder.as_ref())
            .any(|d| *d != self.root && d.starts_with(&self.root) && full.starts_with(d))
    }
    /// Whoever replaces something in the project doesn't mean the copies that agents work on. They can still be chosen.
    pub(crate) fn leave_agents_out(&mut self) {
        if self.finder.replacing && self.finder.here.is_none() && !self.finder.busy && self.finder.off.is_empty() {
            let theirs = self.finder.hits.iter().filter(|h| self.is_agents(&h.path)).map(|h| (h.path.clone(), h.line)).collect();
            self.finder.off = theirs
        }
    }

    /// The keys that mean something else while replacing. Returns false for all others.
    pub(crate) fn replace_key(&mut self, p: Press) -> bool {
        let f = &mut self.finder;
        match (p.key, f.stop) {
            (Key::Tab, s) => f.stop = s.next(p.shift),
            (Key::Enter, Stop::What) => f.stop = Stop::With,
            (Key::Enter, _) => self.ask_replace(),
            (Key::Char(' '), Stop::Hits) if p.plain() => {
                f.toggle(f.sel);
                f.sel = (f.sel + 1).min(f.hits.len().saturating_sub(1))
            }
            (Key::Char('a' | 'A'), Stop::Hits) if p.plain() => {
                f.off = if f.off.is_empty() { f.hits.iter().map(|h| (h.path.clone(), h.line)).collect() } else { Default::default() }
            }
            (Key::Char(c), Stop::Switches) if p.plain() => {
                let q = &mut f.query;
                let Some(s) = (match c.to_ascii_lowercase() {
                    'c' => Some(&mut q.case),
                    'w' => Some(&mut q.word),
                    'x' | '.' => Some(&mut q.regex),
                    _ => None,
                }) else {
                    return true;
                };
                *s = !*s;
                self.search()
            }
            (Key::Char(_) | Key::Backspace | Key::Delete, Stop::Hits | Stop::Switches) if p.plain() => {}
            // Alt with a letter turns a switch, as everywhere in the search.
            (k, Stop::With) if !p.alt && !matches!(k, Key::Esc | Key::Up | Key::Down | Key::PageUp | Key::PageDown) => {
                f.with.press(p, self.term.mac);
            }
            _ => return false,
        }
        true
    }

    fn ask_replace(&mut self) {
        let f = &self.finder;
        if f.busy {
            return self.say("Still searching. A moment, please");
        }
        if let Some(p) = f.problem.clone() {
            return self.say(p);
        }
        let swap = match f.swap() {
            Ok(s) => s,
            Err(e) => return self.say(e),
        };
        let mut files: BTreeMap<&str, usize> = BTreeMap::new();
        for h in f.chosen() {
            *files.entry(&h.path).or_default() += h.places as usize
        }
        let (places, n) = (files.values().sum::<usize>(), files.len());
        if places == 0 {
            return self.say(if f.hits.is_empty() {
                "There is nothing to replace"
            } else {
                "Choose at least one line. Space does that in the list"
            });
        }
        if let Some(id) = f.here {
            return self.replace_here(id, &swap);
        }
        let unsaved: Vec<&Tab> = self.tabs.iter().filter(|t| t.dirty() && files.contains_key(self.path_of(t).as_str())).collect();
        if !unsaved.is_empty() {
            let names: Vec<String> = unsaved.iter().map(|t| format!("  {}", t.path)).collect();
            let ids = unsaved.iter().map(|t| t.id).collect();
            let body = format!("{}\n\nWhat isn't saved can't be replaced here. Hexcomb searches again after saving.", names.join("\n"));
            self.dialog = Some(Dialog::new("Save first?", body, vec![("Save", Then::SaveFirst(ids)), ("Cancel", Then::Close)]));
            return;
        }
        if self.safe_place("replaced").is_none() {
            return self.say("There is no place to keep copies, so nothing can be replaced in the project");
        }
        let with = f.with.value();
        let what = if with.is_empty() {
            format!("“{}” goes away.", f.query.text)
        } else {
            format!("“{}” becomes “{with}”.", f.query.text)
        };
        let more = if f.total.more {
            format!(" There are more than {MOST_HITS} lines, and only the ones in the list are replaced.")
        } else {
            String::new()
        };
        let theirs = files.keys().filter(|p| self.is_agents(p)).count();
        let theirs = if theirs == 0 {
            String::new()
        } else {
            format!("\n\n{} of them belong to an agent's work, in a folder of its own.", count(theirs, "file"))
        };
        let k = self.key_for(Cmd::Undo);
        let body = format!("{what}{more}{theirs}\n\nHexcomb copies these files first. To take it back, press {k} in the Project window.");
        let title = format!("Replace {} in {}?", count(places, "place"), count(n, "file"));
        self.dialog = Some(Dialog::new(title, body, vec![("Replace", Then::Replace), ("Cancel", Then::Close)]))
    }
    pub(crate) fn replace_in_project(&mut self) {
        let Some(keep) = self.safe_place("replaced") else { return };
        let f = &self.finder;
        let mut files: Vec<(String, Vec<(u32, u64)>)> = vec![];
        for h in f.chosen() {
            match files.last_mut().filter(|l| l.0 == h.path) {
                Some(l) => l.1.push((h.line, h.print)),
                None => files.push((h.path.clone(), vec![(h.line, h.print)])),
            }
        }
        let c = FileAct::Replace { query: f.query.clone(), with: f.with.value(), files, keep };
        self.mode = Mode::Work;
        self.change_files(c)
    }
    pub(crate) fn save_first(&mut self, ids: Vec<u64>) {
        for id in ids {
            if let Some(i) = self.tabs.iter().position(|t| t.id == id)
                && !self.save(i, false)
            {
                return;
            }
        }
        self.search()
    }
    /// One step in the open file, which undo takes back like any other.
    fn replace_here(&mut self, id: u64, swap: &Swap) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let Some(b) = self.tabs[i].open_text() else { return };
        let (mut lines, mut places) = (b.lines().to_vec(), 0);
        for h in self.finder.chosen() {
            let Some(l) = lines.get_mut(h.line as usize - 1).filter(|l| fingerprint(l.as_bytes()) == h.print) else { continue };
            if let Some((Ok(new), n)) = swap.line(l.as_bytes()).map(|(l, n)| (String::from_utf8(l), n)) {
                *l = new;
                places += n
            }
        }
        (self.tab, self.mode) = (i, Mode::Work);
        self.go(Pane::Editor);
        self.change(|b| b.turn_into(&lines.join("\n")));
        self.centre();
        self.last_find = self.finder.query.text.clone();
        let k = self.key_for(Cmd::Undo);
        self.say(format!("Replaced {} in {}. {k} takes it back", count(places, "place"), name(&self.tabs[i].path)))
    }
}
