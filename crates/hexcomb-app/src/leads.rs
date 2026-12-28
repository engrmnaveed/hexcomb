//! Finding your way in code: where a name is defined and used, what a file contains, where it is broken, and the way back.
use crate::{
    App, Beside, Body, DiffLine, Doing, Field, Mode, Pane, Picking, Tab, Toolbox,
    jobs::{Event, Job, MOST_HITS, Source},
    keys::{Cmd, Key, Press},
    tools,
};
use hexcomb_code::{Answer, Form, Grammars, Kind, Mistake, Place, bare_members, best, excerpt, is_code, wanted};
use hexcomb_git::{FileChange, Id, Kind as Changed, Repo};
use hexcomb_search::Names;
use hexcomb_text::{Class, Language, clean, width};
use hexcomb_tools::{Problem, Tool, Weight};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

/// A question about a name in some code.
#[derive(Clone, Debug)]
pub struct Ask {
    pub run: u64,
    /// The folder the code belongs to, and the file within it.
    pub root: PathBuf,
    pub path: String,
    pub text: String,
    /// What the file contains now, if the name is asked about in an older version of it.
    pub now: Option<String>,
    pub language: Language,
    pub line: usize,
    pub at: usize,
    /// Where it is used, and not where it is defined.
    pub usages: bool,
    /// So many places are enough.
    pub most: usize,
    /// The files that this work changed, if it isn't checked out anywhere. What Git has stored counts then.
    pub stored: Vec<FileChange>,
    /// The language's own tool, if it runs for this folder.
    pub tool: Option<Tool>,
    /// The files of the folder, if they are known already.
    pub files: Option<Arc<Names>>,
    pub stop: Arc<AtomicBool>,
}

/// The most definitions worth comparing. With so many, only the first few matter.
const MOST: usize = 2000;

/// The mistakes that an older version of the same text didn't have. Code that was committed works, so what looks wrong in it is
/// most likely something the grammar doesn't know. `None` if nobody can say what was wrong before.
pub(crate) fn fresh(g: &Grammars, old: Option<&str>, new: &str, language: Language, mistakes: Vec<Mistake>) -> Option<Vec<Mistake>> {
    let Some(old) = old.filter(|_| !mistakes.is_empty()) else { return Some(mistakes) };
    let line = |t: &str, n: usize| t.lines().nth(n).unwrap_or("").trim().to_string();
    let mut known: Vec<(String, String)> = g.mistakes(old, language)?.into_iter().map(|m| (line(old, m.line), m.what)).collect();
    let is_known = |m: &Mistake| {
        let this = (line(new, m.line), m.what.clone());
        known.iter().position(|k| *k == this).map(|i| known.swap_remove(i)).is_some()
    };
    let mut is_known = is_known;
    Some(mistakes.into_iter().filter(|m| !is_known(m)).collect())
}

/// Works out where a name leads. This reads files, so it runs in the background.
pub(crate) fn answer(a: &Ask, repo: Option<&Repo>, g: &Grammars, toolbox: &Toolbox, send: &(dyn Fn(Event) + Sync)) {
    let Some(u) = g.under(&a.text, a.language, a.line, a.at) else {
        return send(Event::Answered(a.run, String::new(), Answer::Nowhere("There is no name here that leads anywhere".into())));
    };
    let name = u.spot.name.clone();
    let lines: Vec<&str> = a.text.lines().collect();
    let here = |line: usize, at: std::ops::Range<usize>| {
        let (text, mark) = excerpt(lines.get(line).unwrap_or(&""), &at);
        Place { path: a.path.clone(), line, mark, text, at, ..Place::default() }
    };
    // `mod tree;` names a file, so that is where it leads.
    let file = u.defines.as_ref().is_some_and(|d| d.kind == Kind::Module && d.promise);
    let defined_here = !file && (u.defines.is_some() || u.local.as_ref().is_some_and(|l| l.spot == u.spot));
    let of = |p: &str| Language::of(p).filter(|l| hexcomb_code::related(*l, a.language));
    // Files that were changed in memory or only in Git are read from there. What the folder has is out of date.
    let instead: Vec<(String, String)> = std::iter::once((a.path.clone(), a.now.as_ref().unwrap_or(&a.text).clone()))
        .chain(a.stored.iter().filter(|f| f.path != a.path && f.kind != Changed::Deleted && of(&f.path).is_some()).filter_map(|f| {
            let text = repo?.reader().blob(f.new?).ok().and_then(|b| String::from_utf8(b).ok())?;
            Some((f.path.clone(), text))
        }))
        .collect();
    let old = |p: &str| p == a.path || a.stored.iter().any(|f| f.path == p || f.was.as_deref() == Some(p));
    let search = |name: &str, definitions: bool, most: usize, found: &(dyn Fn(Vec<Place>) + Sync)| {
        let (stop, seen) = (&a.stop, AtomicUsize::new(0));
        for (path, text) in &instead {
            let mut v = g.look_in(path, text, of(path).unwrap_or(a.language), name, &u.beside);
            v.retain(|p| !definitions || p.defines.is_some());
            found(v)
        }
        let enough = AtomicBool::new(false);
        g.look(&a.root, name, a.language, definitions, &u.beside, &[stop, &enough], |v| {
            if v.first().is_some_and(|p| old(&p.path)) || enough.load(Relaxed) {
                return;
            }
            if seen.fetch_add(v.len(), Relaxed) + v.len() >= most {
                enough.store(true, Relaxed)
            }
            found(v)
        });
        enough.into_inner()
    };
    let definitions = |name: &str| {
        let all = Mutex::new(vec![]);
        search(name, true, MOST, &|v| all.lock().unwrap().extend(v));
        all.into_inner().unwrap()
    };

    // The language's own tool knows best. If it has no answer, names have to do.
    let covered = |t: &Tool| a.stored.is_empty() && toolbox.covers(*t, &a.root, &a.path);
    let client = a.tool.filter(covered).and_then(|t| toolbox.running(t, &a.root));
    if let Some(c) = client {
        if !a.usages && !defined_here {
            if let Some(r) = tools::exact(&c, a, &name) {
                return send(Event::Answered(a.run, name, r));
            }
        } else if let Some(all) = tools::exact_usages(&c, a, g, &name) {
            let more = all.len() > a.most;
            send(Event::Uses(a.run, name, all.into_iter().take(a.most).collect(), true));
            return send(Event::Used(a.run, more));
        }
        if a.stop.load(Relaxed) {
            return;
        }
    }

    if !a.usages && !defined_here {
        if let Some(l) = &u.local {
            return send(Event::Answered(a.run, name, Answer::Go(here(l.spot.line, l.spot.at.clone()), true)));
        }
        let files = match &a.files {
            Some(f) => f.clone(),
            None => Arc::new(hexcomb_search::files(&a.root, &a.stop)),
        };
        let mut r = best(&u, &a.path, a.language, &definitions(wanted(&u)), &files);
        // `String::new()` can't lead to anything here if nothing here is called `String`.
        if let (Answer::Choose(_) | Answer::Go(_, false), Some(t)) = (&r, u.through.last())
            && t.len() > 1
            && t.starts_with(char::is_uppercase)
            && definitions(t).is_empty()
        {
            r = Answer::Nowhere(format!("“{name}” belongs to {t}, which is outside this project"))
        }
        if !a.stop.load(Relaxed) {
            send(Event::Answered(a.run, name, r))
        }
        return;
    }

    let own = u.local.as_ref().filter(|l| !l.member);
    let name = if defined_here || own.is_some() { name } else { wanted(&u).to_string() };
    send(Event::Uses(a.run, name.clone(), vec![], false));
    if let Some(l) = own {
        let mut v: Vec<Place> = g.uses_inside(&a.text, a.language, l).into_iter().map(|s| here(s.line, s.at)).collect();
        v.iter_mut().filter(|p| p.line == l.spot.line && p.at == l.spot.at).for_each(|p| p.defines = Some(Kind::Variable));
        send(Event::Uses(a.run, name, v, false));
        return send(Event::Used(a.run, false));
    }
    // A member is always used through something, except in languages where its own type may leave that out.
    let bare = bare_members(a.language);
    let member = u.defines.as_ref().map_or(u.form.member() && u.import.is_none(), |d| d.kind.member()) && !bare;
    let fits = |p: &Place| p.defines.is_some() || p.import || p.member || !member;
    let macros = u.form == Form::Macro || u.defines.as_ref().is_some_and(|d| d.kind == Kind::Macro);
    let more = search(&name, false, a.most, &|mut v| {
        v.retain(|p| fits(p) || macros);
        if !v.is_empty() {
            send(Event::Uses(a.run, name.clone(), v, false))
        }
    });
    if !a.stop.load(Relaxed) {
        send(Event::Used(a.run, more))
    }
}

/// The places a name leads to, as a list to choose from.
#[derive(Default)]
pub struct Leads {
    pub name: String,
    pub usages: bool,
    pub places: Vec<Place>,
    /// The places that fit what was typed.
    pub shown: Vec<usize>,
    pub field: Field,
    pub sel: usize,
    pub busy: bool,
    pub more: bool,
    /// Whether a tool found them, so that each one really means this name.
    pub exact: bool,
    /// They are about a function that some work changed.
    pub beside: Option<Beside>,
    pub(crate) run: u64,
    root: PathBuf,
    /// Where files come from that aren't in the folder.
    stored: Option<Source>,
    changed: Vec<FileChange>,
    stop: Arc<AtomicBool>,
}

impl Leads {
    /// A list that is complete already.
    pub(crate) fn beside(
        name: String,
        places: Vec<Place>,
        (exact, more): (bool, bool),
        (root, stored, changed): (PathBuf, Option<Source>, Vec<FileChange>),
        beside: Beside,
    ) -> Leads {
        let shown = (0..places.len()).collect();
        Leads { name, usages: true, places, shown, exact, more, root, stored, changed, beside: Some(beside), ..Leads::default() }
    }
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
    /// Whether the work of this list is in a folder, and not only in Git.
    pub(crate) fn has_folder(&self) -> bool {
        self.stored.is_none()
    }
}

/// A name on a line of a comparison, for asking which one is meant.
#[derive(Clone, Debug)]
pub struct Named {
    pub name: String,
    /// It is the function around this line, and it is known already who uses it.
    pub users: Option<usize>,
    at: usize,
    usages: bool,
}

/// A place to come back to.
#[derive(Clone, Debug)]
pub(crate) enum Step {
    File { path: String, line: usize, at: usize },
    Diff { source: Source, file: FileChange, sel: usize },
}

impl App {
    /// The folder that a file belongs to and its path in there. Files of other folders are open under their full path.
    pub(crate) fn home_of(&self, path: &str) -> (PathBuf, String, Option<Id>) {
        let p = Path::new(path);
        if !p.is_absolute() {
            return (self.root.clone(), path.into(), None);
        }
        let inside = |d: &Path| p.strip_prefix(d).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
        for w in &self.review.works {
            if let Some(d) = &w.folder
                && let Some(r) = inside(d)
            {
                return (d.clone(), r, w.tip);
            }
        }
        let d = p.parent().unwrap_or(p);
        (d.to_path_buf(), inside(d).unwrap_or_default(), None)
    }

    // ---- Asking ---------------------------------------------------------------------------------------------------
    pub(crate) fn lead(&mut self, usages: bool) {
        match self.tab().map(|t| &t.body) {
            Some(Body::File(f)) => {
                let c = f.buffer.caret;
                self.ask(c.line, c.at, usages)
            }
            Some(Body::Diff(d)) => {
                if let Some(e) = d.edit.as_ref().filter(|_| d.writes()) {
                    let (k, at) = (d.sel, e.buffer.caret.at);
                    return self.ask(k, at, usages);
                }
                if let Some((k, _, at)) = d.word.filter(|w| w.0 == d.sel) {
                    return self.ask(k, at, usages);
                }
                // Whoever stands where a function changes asks about that function first.
                let users = self.users_here().filter(|_| usages);
                if let Some(k) = users.filter(|k| self.at_its_head(*k)) {
                    return self.open_users(k);
                }
                let mut names = self.names_here(usages);
                if let Some(k) = users {
                    let name = d.users[k].name.clone();
                    names.retain(|n| n.name != name);
                    names.insert(0, Named { name, users: Some(k), at: 0, usages })
                }
                match names.len() {
                    0 => self.say("There is no name on this line"),
                    1 => match names[0].users {
                        Some(k) => self.open_users(k),
                        None => self.ask(d.sel, names[0].at, usages),
                    },
                    _ => {
                        self.named = names;
                        self.pick(Picking::Name)
                    }
                }
            }
            Some(Body::Merge(_)) => self.say("Finish this merge first. Then you can follow names in the file"),
            None => {}
        }
    }

    /// Follows a name in the open tab: in a file at a line of the text, in a comparison at a line on screen.
    pub(crate) fn ask(&mut self, line: usize, at: usize, usages: bool) {
        let Some(t) = self.tab() else { return };
        let mut stored = None;
        let mut changed = vec![];
        let (path, text, line) = match &t.body {
            Body::File(f) => (t.path.clone(), f.buffer.plain(), line),
            Body::Diff(d) => {
                let Some(DiffLine::Code(r)) = d.lines.get(line) else { return };
                let old = d.word.filter(|w| w.0 == line && !d.writes()).map_or(r.new.is_none(), |w| w.1);
                let (text, row) = if old { (&d.data.old, r.old) } else { (&d.data.new, r.new) };
                let Some(row) = row else { return };
                let path = match &d.source {
                    Source::Review { folder: Some(f), .. } if *f != self.root => f.join(&d.file.path).to_string_lossy().into_owned(),
                    Source::Review { folder: None, branch, .. } => {
                        stored = Some(d.source.clone());
                        changed = self
                            .review
                            .works
                            .iter()
                            .find(|w| w.branch == *branch)
                            .map_or(vec![], |w| w.files.iter().map(|f| f.0.clone()).collect());
                        d.file.path.clone()
                    }
                    _ => d.file.path.clone(),
                };
                (path, text.raw().to_string(), row)
            }
            Body::Merge(_) => return,
        };
        let Some(language) = Language::of(&path).filter(|l| is_code(*l)) else {
            return self.say("Names in this kind of file don't lead anywhere");
        };
        if !self.grammars.knows(language) {
            return self.say(format!("The grammar for {} isn't here yet", language.name()));
        }
        let (root, path, _) = self.home_of(&path);
        self.leads.stop.store(true, Relaxed);
        let run = self.leads.run + 1;
        let stop: Arc<AtomicBool> = Arc::default();
        self.leads = Leads { run, usages, root: root.clone(), stored, changed: changed.clone(), stop: stop.clone(), ..Leads::default() };
        let tool = self.tool_for(language, &root);
        let files = (root == self.root && self.names_ready).then(|| self.names.clone());
        self.begin(Doing::Ask, if usages { "Looking for usages" } else { "Looking for the definition" }, Some(stop.clone()));
        self.jobs.push(Job::Ask(Box::new(Ask {
            run,
            root,
            path,
            text,
            now: None,
            language,
            line,
            at,
            usages,
            most: MOST_HITS,
            stored: changed,
            tool,
            files,
            stop,
        })))
    }

    /// The names on the selected line of a comparison. Colours tell them from keywords, texts and remarks.
    fn names_here(&self, usages: bool) -> Vec<Named> {
        let Some(d) = self.tab().and_then(Tab::diff) else { return vec![] };
        let Some(DiffLine::Code(r)) = d.lines.get(d.sel) else { return vec![] };
        let (text, colours) = match (r.new, r.old) {
            (Some(n), _) => (d.data.new.line(n), d.new_colours.line(n)),
            (None, Some(o)) => (d.data.old.line(o), d.old_colours.line(o)),
            _ => return vec![],
        };
        let class = |at: usize| {
            let mut end = 0;
            colours.iter().find(|c| {
                end += c.0 as usize;
                at < end
            })
        };
        let mut out: Vec<Named> = vec![];
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut at = 0;
        for w in text.split_inclusive(|c| !word(c)) {
            let name = w.trim_end_matches(|c| !word(c));
            let plain =
                !class(at).is_some_and(|c| matches!(c.1, Class::Comment | Class::Text | Class::Number | Class::Keyword | Class::Tag));
            if name.len() > 1 && plain && !name.starts_with(|c: char| c.is_ascii_digit()) && !out.iter().any(|o| o.name == name) {
                out.push(Named { name: name.into(), users: None, at, usages })
            }
            at += w.len()
        }
        // What is called or named is asked about most, so it comes first.
        out.sort_by_key(|n| !class(n.at).is_some_and(|c| matches!(c.1, Class::Function | Class::Type)));
        out
    }
    pub(crate) fn ask_named(&mut self, i: usize) {
        let (Some(n), Some(d)) = (self.named.get(i).cloned(), self.tab().and_then(Tab::diff)) else { return };
        match n.users {
            Some(k) => self.open_users(k),
            None => self.ask(d.sel, n.at, n.usages),
        }
    }

    // ---- Answers --------------------------------------------------------------------------------------------------
    pub(crate) fn answered(&mut self, run: u64, name: String, a: Answer) {
        if run != self.leads.run {
            return;
        }
        self.end(Doing::Ask);
        self.leads.name = clean(&name);
        match a {
            Answer::Nowhere(why) => self.say(why),
            Answer::Go(p, sure) => {
                let place = format!("{}:{}", p.path, p.line + 1);
                self.jump_to(&p);
                if !sure {
                    let k = self.key_for(Cmd::Back);
                    self.say(format!("Found by its name alone, in {place}. Back: {k}"))
                }
            }
            Answer::Choose(all) => {
                self.leads.shown = (0..all.len()).collect();
                self.leads.places = all;
                self.mode = Mode::Leads
            }
        }
    }
    pub(crate) fn uses(&mut self, run: u64, name: String, more: Vec<Place>, exact: bool) {
        if run != self.leads.run {
            return;
        }
        if self.leads.name.is_empty() {
            (self.leads.name, self.leads.usages, self.leads.busy) = (clean(&name), true, true);
            self.leads.exact = exact;
            self.mode = Mode::Leads
        }
        let fresh = more.len();
        self.leads.places.extend(more);
        self.sift(self.leads.shown.len(), self.leads.places.len() - fresh)
    }
    pub(crate) fn used(&mut self, run: u64, more: bool) {
        if run != self.leads.run {
            return;
        }
        self.end(Doing::Ask);
        let home = self.tab().map(|t| self.home_of(&t.path).1);
        let l = &mut self.leads;
        (l.busy, l.more) = (false, more);
        let was = l.shown.get(l.sel).filter(|_| l.sel > 0).map(|i| l.places[*i].clone());
        // The definition first, then the open file, then the rest.
        l.places.sort_by(|a, b| {
            let key = |p: &Place| (p.defines.is_none(), Some(&p.path) != home.as_ref());
            (key(a), &a.path, a.line, a.at.start).cmp(&(key(b), &b.path, b.line, b.at.start))
        });
        self.sift(0, 0);
        let l = &mut self.leads;
        l.sel = was.and_then(|w| l.shown.iter().position(|i| l.places[*i] == w)).unwrap_or(0)
    }
    /// Keeps the places that contain every typed word. The first `kept` of them, among the first `known` places, stay as they are.
    fn sift(&mut self, kept: usize, known: usize) {
        let l = &mut self.leads;
        let typed = l.field.value().to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        let has = |t: &str| words.iter().all(|w| t.contains(w));
        let fits = |p: &Place| words.is_empty() || has(&format!("{} {}", p.path, p.text).to_lowercase());
        l.shown.truncate(kept);
        l.shown.extend((known..l.places.len()).filter(|i| fits(&l.places[*i])));
        l.sel = l.sel.min(l.shown.len().saturating_sub(1))
    }
    pub(crate) fn leads_key(&mut self, p: Press) {
        self.mode = Mode::Leads;
        let l = &mut self.leads;
        let last = l.shown.len().saturating_sub(1);
        match p.key {
            Key::Esc => {
                self.mode = Mode::Work;
                self.drop_question()
            }
            Key::Down => l.sel = (l.sel + 1).min(last),
            Key::Up => l.sel = l.sel.saturating_sub(1),
            Key::PageDown => l.sel = (l.sel + 10).min(last),
            Key::PageUp => l.sel = l.sel.saturating_sub(10),
            Key::Enter => {
                if let Some(p) = l.shown.get(l.sel).map(|i| l.places[*i].clone()) {
                    self.mode = Mode::Work;
                    self.drop_question();
                    self.jump_to(&p)
                }
            }
            // There is nothing to type in a list about a change, so a letter can mean something.
            Key::Char('c' | 'C') if l.beside.is_some() && p.plain() => self.comment_on_place(),
            _ if l.beside.is_some() => {}
            _ => {
                let before = l.field.text.version;
                l.field.press(p, self.term.mac);
                if l.field.text.version != before {
                    l.sel = 0;
                    self.sift(0, 0)
                }
            }
        }
    }
    pub(crate) fn leads_paste(&mut self, s: &str) {
        if self.leads.beside.is_none() {
            self.leads.field.paste(s);
            self.sift(0, 0)
        }
    }
    /// Stops looking for a name, because the user went on with something else.
    pub(crate) fn drop_question(&mut self) {
        if self.doing(Doing::Ask).is_some() {
            self.leads.stop.store(true, Relaxed);
            self.leads.run += 1;
            self.leads.busy = false;
            self.end(Doing::Ask)
        }
    }

    // ---- Going there, and back --------------------------------------------------------------------------------------
    fn jump_to(&mut self, p: &Place) {
        self.leave_mark();
        // What isn't checked out can only be shown as a comparison.
        if let Some(source) = self.leads.stored.clone()
            && let Some(f) = self.leads.changed.iter().find(|f| f.path == p.path).cloned()
        {
            return self.compare_at(source, f, Some(p.line));
        }
        let path = if self.leads.root == self.root { p.path.clone() } else { self.leads.root.join(&p.path).to_string_lossy().into_owned() };
        self.show(&path, p.line, p.at.start)
    }
    /// Opens a file with the caret at a byte of a line.
    pub(crate) fn show(&mut self, path: &str, line: usize, at: usize) {
        self.open_file(path, Some(line));
        if let Some(Tab { body: Body::File(f), .. }) = self.tab_mut() {
            let l = &f.buffer.lines()[f.buffer.caret.line];
            let column = width(&l[..l.floor_char_boundary(at.min(l.len()))]);
            f.buffer.go_to(line, column)
        }
        self.centre()
    }
    fn step(&self) -> Option<Step> {
        let t = self.tab()?;
        Some(match &t.body {
            Body::File(f) => Step::File { path: t.path.clone(), line: f.buffer.caret.line, at: f.buffer.caret.at },
            Body::Diff(d) => Step::Diff { source: d.source.clone(), file: d.file.clone(), sel: d.sel },
            Body::Merge(_) => return None,
        })
    }
    /// Remembers this place, right before going somewhere else.
    pub(crate) fn leave_mark(&mut self) {
        if let Some(s) = self.step() {
            self.trail.push(s);
            self.ahead.clear();
            if self.trail.len() > 100 {
                self.trail.remove(0);
            }
        }
    }
    pub(crate) fn go_back(&mut self, back: bool) {
        let now = self.step();
        let from = if back { &mut self.trail } else { &mut self.ahead };
        let Some(s) = from.pop() else {
            return self.say(if back { "There is nowhere to go back to" } else { "There is nowhere further to go" });
        };
        if let Some(n) = now {
            if back { &mut self.ahead } else { &mut self.trail }.push(n)
        }
        match s {
            Step::File { path, line, at } => self.show(&path, line, at),
            Step::Diff { source, file, sel } => {
                self.compare(source, file);
                if let Some(d) = self.diff_mut() {
                    if d.ready { d.sel = sel.min(d.lines.len().saturating_sub(1)) } else { d.wants = Some(sel) }
                }
                self.centre()
            }
        }
    }

    // ---- What the file contains, and where it is broken ---------------------------------------------------------------
    pub(crate) fn structure(&mut self) {
        let Some(f) = self.tab().and_then(Tab::file) else { return self.say("Open a file first") };
        if f.items.is_empty() {
            return self.say(if f.language.is_some() && f.read != Some(f.buffer.version) {
                "Still reading this file. Try again in a moment"
            } else {
                "There is nothing to list in this file"
            });
        }
        let line = f.buffer.caret.line;
        let here = f.items.iter().rposition(|i| i.line <= line).unwrap_or(0);
        self.pick(Picking::Structure);
        if let Mode::Pick { sel, .. } = &mut self.mode {
            *sel = here
        }
    }
    /// The errors in the open tab that matter: the lines on screen that have one. Without errors, the warnings.
    fn broken_lines(&self) -> Vec<usize> {
        let told = self.problems().map(|all| {
            let worst = all.iter().map(|p| p.weight).min().filter(|w| *w != Weight::Unused);
            all.iter().filter(|p| Some(p.weight) == worst).map(|p| p.line).collect::<Vec<_>>()
        });
        let mut lines = match self.tab().map(|t| &t.body) {
            Some(Body::File(f)) => told.unwrap_or_else(|| {
                // Older ones are worth a visit only if there is nothing newer.
                let new = f.mistakes.iter().any(|m| !m.1);
                f.mistakes.iter().filter(|m| !m.1 || !new).map(|m| m.0.line).collect()
            }),
            Some(Body::Diff(d)) => {
                let wrong = told.unwrap_or_else(|| d.mistakes.iter().map(|m| m.line).collect());
                let is = |l: &DiffLine| matches!(l, DiffLine::Code(r) if r.new.is_some_and(|n| wrong.contains(&n)));
                (0..d.lines.len()).filter(|k| is(&d.lines[*k])).collect()
            }
            _ => vec![],
        };
        lines.dedup();
        lines
    }
    pub(crate) fn next_error(&mut self, down: bool) {
        let lines = self.broken_lines();
        let Some(at) = self.tab().map(Tab::at) else { return };
        let next =
            if down { lines.iter().find(|l| **l > at).or(lines.first()) } else { lines.iter().rev().find(|l| **l < at).or(lines.last()) };
        let Some(&line) = next else {
            return self.say(if self.problems().is_some() { "No errors here" } else { "No syntax errors here" });
        };
        self.focus = Pane::Editor;
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::File(f)) => {
                let at = f.wrong(line).first().map_or(0, |w| w.at.start);
                let l = &f.buffer.lines()[line.min(f.buffer.lines().len() - 1)];
                let column = width(&l[..l.floor_char_boundary(at.min(l.len()))]);
                f.buffer.go_to(line, column)
            }
            Some(Body::Diff(d)) => {
                d.sel = line;
                d.bring_caret()
            }
            _ => {}
        }
        self.centre()
    }
    /// What is wrong on the line the user is on. In a file, what the caret is on comes first.
    pub fn mistake_here(&self) -> Option<Wrong> {
        match self.tab().map(|t| &t.body)? {
            Body::File(f) => {
                let c = f.buffer.caret;
                let all = f.wrong(c.line);
                let under = all.iter().position(|w| w.at.contains(&c.at)).unwrap_or(0);
                all.into_iter().nth(under)
            }
            Body::Diff(d) => {
                let Some(DiffLine::Code(r)) = d.lines.get(d.sel) else { return None };
                d.wrong(r.new?).into_iter().next()
            }
            Body::Merge(_) => None,
        }
    }
    /// How many errors the open tab has. Those that were in the last commit already don't count, if that is known.
    pub fn mistakes(&self) -> usize {
        if let Some(all) = self.problems() {
            return tools::errors(all);
        }
        match self.tab().map(|t| &t.body) {
            Some(Body::File(f)) => f.mistakes.iter().filter(|m| !m.1).count(),
            Some(Body::Diff(d)) => d.mistakes.len(),
            _ => 0,
        }
    }
}

/// Something wrong on a line, whoever found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    pub at: std::ops::Range<usize>,
    pub what: String,
    pub weight: Weight,
    /// It was in the last commit already.
    pub old: bool,
}
/// What a tool said about a line, or the syntax errors on it if there is no tool. The worst comes first.
fn wrong_on(line: usize, told: Option<&Vec<Problem>>, mistakes: impl Iterator<Item = (Mistake, bool)>) -> Vec<Wrong> {
    let mut all: Vec<Wrong> = match told {
        Some(p) => {
            let first = |t: &str| t.lines().next().unwrap_or("").trim_end_matches('.').to_string();
            let on = p.iter().filter(|p| p.line == line);
            on.map(|p| Wrong { at: p.at.clone(), what: first(&p.what), weight: p.weight, old: false }).collect()
        }
        None => mistakes
            .filter(|m| m.0.line == line)
            .map(|(m, old)| {
                let what = if old { format!("{}. It was like this in the last commit", m.what) } else { m.what };
                Wrong { at: m.at, what, weight: Weight::Error, old }
            })
            .collect(),
    };
    all.sort_by_key(|w| (w.old, w.weight, w.at.start));
    all
}
impl crate::FileView {
    pub fn wrong(&self, line: usize) -> Vec<Wrong> {
        wrong_on(line, self.problems.as_ref(), self.mistakes.iter().cloned())
    }
}
impl crate::DiffView {
    /// About a line of the new version.
    pub fn wrong(&self, line: usize) -> Vec<Wrong> {
        wrong_on(line, self.problems.as_ref(), self.mistakes.iter().map(|m| (m.clone(), false)))
    }
}
