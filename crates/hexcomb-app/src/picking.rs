//! Finding things by typing: files, actions, branches, and text in files.
use crate::{
    app::*,
    jobs::Job,
    keys::{Key, Press},
    menu, *,
};
use hexcomb_git::{Filter, RefKind};
use hexcomb_search::Ranker;
use hexcomb_text::clean;

impl App {
    pub(crate) fn pick(&mut self, what: Picking) {
        // Whoever looks for a file wants the ones that are there now.
        if what == Picking::File && self.names_old {
            self.read_names()
        }
        let hits = self.matches(what, "");
        let sel = usize::from(what == Picking::Recent && hits.len() > 1);
        self.mode = Mode::Pick { what, field: Field::new(""), sel, hits }
    }
    /// The names on offer, with a little more about each.
    pub fn choice(&self, what: Picking, i: usize) -> (String, String) {
        let split = |p: &str| {
            let p = clean(p);
            match p.rsplit_once('/') {
                Some((d, n)) => (n.to_string(), d.to_string()),
                None => (p, String::new()),
            }
        };
        match what {
            Picking::File => split(self.names.get(i)),
            Picking::Recent => split(&self.recent[i]),
            Picking::Action => {
                let a = &menu::actions()[i];
                (a.1.name().to_string(), a.0.clone())
            }
            Picking::Structure => match self.tab().and_then(Tab::file).and_then(|f| f.items.get(i)) {
                Some(t) => {
                    // Until something is typed, the list shows what belongs to what.
                    let typed = matches!(&self.mode, Mode::Pick { field, .. } if !field.text.lines()[0].is_empty());
                    let kind = if t.kind == hexcomb_code::Kind::Part { String::new() } else { format!("{}, ", t.kind.name()) };
                    ("  ".repeat(if typed { 0 } else { t.depth }) + &clean(&t.name), {
                        // The number of a line says nothing about a table. How much is in it does.
                        let table = self.tab().and_then(Tab::file).and_then(|f| f.table.as_ref());
                        match table.map(|t| t.paper.counts.get(i).copied().flatten()) {
                            Some(Some(n)) => crate::paper::rows_of(n),
                            Some(None) => String::new(),
                            None => format!("{kind}line {}", t.line + 1),
                        }
                    })
                }
                None => Default::default(),
            },
            Picking::Name => (self.named.get(i).map_or(String::new(), |n| clean(&n.name)), String::new()),
            _ => {
                let r = &self.log.refs[i];
                (
                    clean(&r.name),
                    match r.kind {
                        RefKind::Local => "local",
                        RefKind::Remote => "remote",
                        RefKind::Tag => "tag",
                    }
                    .into(),
                )
            }
        }
    }
    pub(crate) fn matches(&mut self, what: Picking, typed: &str) -> Vec<usize> {
        // A line number may follow a file name, as in main.rs:12.
        let q = if matches!(what, Picking::File | Picking::Recent) { typed.split(':').next().unwrap_or("") } else { typed };
        match what {
            Picking::File => self.ranker.rank(self.names.iter(), q, 300),
            Picking::Recent => {
                if q.is_empty() {
                    (0..self.recent.len()).collect()
                } else {
                    self.ranker.rank(self.recent.iter().map(String::as_str), q, 300)
                }
            }
            Picking::Action => {
                let a = menu::actions();
                if q.is_empty() { (0..a.len()).collect() } else { self.ranker.rank(a.iter().map(|a| a.1.name()), q, 300) }
            }
            Picking::Structure => {
                let Some(f) = self.tabs.get(self.tab).and_then(Tab::file) else { return vec![] };
                if q.is_empty() { (0..f.items.len()).collect() } else { self.ranker.rank(f.items.iter().map(|t| t.name.as_str()), q, 300) }
            }
            Picking::Name => {
                if q.is_empty() {
                    (0..self.named.len()).collect()
                } else {
                    self.ranker.rank(self.named.iter().map(|n| n.name.as_str()), q, 300)
                }
            }
            Picking::Branch | Picking::BranchFilter => {
                if q.is_empty() {
                    (0..self.log.refs.len().min(300)).collect()
                } else {
                    self.ranker.rank(self.log.refs.iter().map(|r| r.name.as_str()), q, 300)
                }
            }
        }
    }
    pub(crate) fn pick_key(&mut self, what: Picking, mut field: Field, mut sel: usize, mut hits: Vec<usize>, p: Press) {
        match p.key {
            Key::Esc => return,
            Key::Down => sel = (sel + 1).min(hits.len().saturating_sub(1)),
            Key::Up => sel = sel.saturating_sub(1),
            Key::PageDown => sel = (sel + 10).min(hits.len().saturating_sub(1)),
            Key::PageUp => sel = sel.saturating_sub(10),
            Key::Enter => {
                if let Some(&i) = hits.get(sel) {
                    let line = field.value().split_once(':').and_then(|l| l.1.parse::<usize>().ok()).map(|l| l.saturating_sub(1));
                    match what {
                        Picking::File => {
                            let f = self.names.get(i).to_string();
                            self.leave_mark();
                            self.open_file(&f, line)
                        }
                        Picking::Recent => {
                            let f = self.recent[i].clone();
                            self.leave_mark();
                            self.open_file(&f, line)
                        }
                        Picking::Action => {
                            let c = menu::actions()[i].1;
                            self.run(c)
                        }
                        Picking::Structure => {
                            if let Some(t) = self.tab().and_then(Tab::file).and_then(|f| f.items.get(i)) {
                                let (path, line, at) = (self.tabs[self.tab].path.clone(), t.line, t.at.start);
                                self.leave_mark();
                                self.show(&path, line, at)
                            }
                        }
                        Picking::Name => self.ask_named(i),
                        Picking::Branch => {
                            let r = self.log.refs[i].clone();
                            self.switch(&r)
                        }
                        Picking::BranchFilter => {
                            let b = self.log.refs[i].name.clone();
                            self.filter(Filter { branch: b, ..self.log.filter.clone() })
                        }
                    }
                }
                return;
            }
            _ => {
                let before = field.text.version;
                field.press(p, self.term.mac);
                if field.text.version != before {
                    hits = self.matches(what, &field.value());
                    sel = 0
                }
            }
        }
        self.mode = Mode::Pick { what, field, sel, hits }
    }
    pub fn matched(&self, name: &str, typed: &str) -> Vec<u32> {
        if typed.is_empty() { vec![] } else { Ranker::default().letters(name, typed.split(':').next().unwrap_or("")) }
    }

    pub(crate) fn finder_key(&mut self, p: Press) {
        self.mode = Mode::Find;
        if p.ctrl && p.key == Key::Char('r') {
            let f = &mut self.finder;
            f.replacing = !f.replacing;
            f.stop = if f.replacing && !f.query.text.is_empty() { Stop::With } else { Stop::What };
            return self.leave_agents_out();
        }
        if self.finder.replacing && self.replace_key(p) {
            return;
        }
        let f = &mut self.finder;
        let last = f.hits.len().saturating_sub(1);
        match p.key {
            Key::Esc => self.mode = Mode::Work,
            Key::Down => f.sel = (f.sel + 1).min(last),
            Key::Up => f.sel = f.sel.saturating_sub(1),
            Key::PageDown => f.sel = (f.sel + 10).min(last),
            Key::PageUp => f.sel = f.sel.saturating_sub(10),
            Key::Enter => {
                if let Some(h) = f.hits.get(f.sel).cloned() {
                    self.mode = Mode::Work;
                    self.last_find = f.field.value();
                    self.leave_mark();
                    self.open_file(&h.path, Some(h.line as usize - 1))
                }
            }
            // Tab walks through the three switches, because letters belong to the search text. Alt works as in JetBrains.
            Key::Tab => {
                let q = &mut f.query;
                let n = u8::from(q.case) | u8::from(q.word) << 1 | u8::from(q.regex) << 2;
                let n = (n + if p.shift { 7 } else { 1 }) % 8;
                (q.case, q.word, q.regex) = (n & 1 > 0, n & 2 > 0, n & 4 > 0);
                self.search()
            }
            Key::Char('c') if p.alt => {
                f.query.case = !f.query.case;
                self.search()
            }
            Key::Char('w') if p.alt => {
                f.query.word = !f.query.word;
                self.search()
            }
            Key::Char('x') if p.alt => {
                f.query.regex = !f.query.regex;
                self.search()
            }
            _ => {
                let before = f.field.text.version;
                f.field.press(p, self.term.mac);
                if f.field.text.version != before {
                    self.search()
                }
            }
        }
    }
    pub(crate) fn search(&mut self) {
        let f = &mut self.finder;
        f.run += 1;
        (f.hits, f.sel, f.problem, f.total) = (vec![], 0, None, Default::default());
        f.off.clear();
        f.old = false;
        f.query.text = f.field.value();
        f.busy = !f.query.text.is_empty();
        if let Some(id) = f.here.filter(|_| f.busy) {
            self.search_here(id)
        } else if f.busy {
            self.jobs.push(Job::Find { query: f.query.clone(), run: f.run })
        }
    }
}
