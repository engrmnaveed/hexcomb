//! Who uses the functions that a change touches. Agents change a function and forget a place that uses it, and nobody sees that
//! place in a comparison, because nothing changed there.
use crate::{
    App, Body, DiffLine, Leads, Mode, Tab, Toolbox, count, disk,
    jobs::{Event, Job, Source},
    leads::{self, Ask},
};
use hexcomb_code::{Grammars, Item, Kind, Place, is_code};
use hexcomb_diff::{Change, changes};
use hexcomb_git::{FileChange, Kind as Changed, Repo};
use hexcomb_review::Comment;
use hexcomb_search::Names;
use hexcomb_text::{Language, Text};
use hexcomb_tools::Tool;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// The most functions of one file that are looked up. Those that are called in another way now come first.
const MOST: usize = 25;
/// The most places that are kept for each. Nobody reads more, and they would take a lot of memory.
const PLACES: usize = 500;
/// How long the first ones wait for the others, so that lines don't appear one by one.
const TOGETHER: Duration = Duration::from_millis(700);

/// A question about all functions that the changes in one file touch.
#[derive(Clone, Debug)]
pub struct WhoUses {
    pub tab: u64,
    /// Another one for every state of the work.
    pub state: u64,
    /// The folder of this work, and the file in it.
    pub root: PathBuf,
    pub path: String,
    pub language: Language,
    pub old: Text,
    pub new: Text,
    pub changes: Vec<Change>,
    /// Every file that this work changed.
    pub work: Vec<FileChange>,
    /// Whether the work is checked out in `root`. Otherwise only Git has it.
    pub on_disk: bool,
    pub tool: Option<Tool>,
    pub files: Option<Arc<Names>>,
    pub stop: Arc<AtomicBool>,
}

/// A function that a change touches, and who uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Users {
    pub name: String,
    /// The line with its name: in the old version if the function is gone, and in the new one otherwise.
    pub line: usize,
    /// All of its lines in the same version.
    pub lines: Range<usize>,
    pub gone: bool,
    /// It is called in another way now: with other inputs, another result, or the like.
    pub head: bool,
    /// Each place, and whether this work changed it. Those that it didn't change come first.
    pub places: Vec<(Place, bool)>,
    /// Whether every place really means this function.
    pub sure: bool,
    pub exact: bool,
    pub more: bool,
}
impl Users {
    pub fn left(&self) -> usize {
        self.places.iter().filter(|p| !p.1).count()
    }
    /// Whether somebody should look, because a place may not fit any more. It never says so by a guess.
    pub fn alarming(&self) -> bool {
        self.sure && (self.gone || self.head && self.left() > 0)
    }
    /// What stands above the function.
    pub fn says(&self) -> String {
        let (n, left) = (self.places.len(), self.left());
        let about = match (self.more, self.sure) {
            (true, _) => "more than ",
            (_, false) => "about ",
            _ => "",
        };
        if self.gone {
            return format!("Gone, but still used in {about}{}", count(n, "place"));
        }
        let all = format!("{about}{}", count(n, "usage"));
        match (self.head, n, left) {
            (false, ..) => all,
            (_, 1, 1) => format!("{all}, not changed"),
            (_, 1, 0) => format!("{all}, changed too"),
            (_, _, 0) => format!("{all}, all changed too"),
            (_, n, l) if n == l => format!("{all}, none of them changed"),
            (_, _, l) => format!("{all}, {l} of them not changed"),
        }
    }
}

// ---- What changed about a function ----------------------------------------------------------------------------------------
/// Everything about a function that matters to those who call it: its name, its inputs, its result, and what stands before it on its
/// line. Without any blanks, because a function that was only laid out anew is still called in the same way.
fn head(t: &Text, i: &Item, l: Language) -> String {
    use Language::*;
    // In these, the end of a line can end it.
    let by_line = matches!(l, Python | Ruby | Shell | Kotlin | Scala | Swift | Go | JavaScript | TypeScript | Tsx);
    let hash = matches!(l, Python | Ruby | Shell | Php);
    let first = t.line(i.line);
    let mut out: String = first.get(..i.at.start).unwrap_or("").into();
    let (mut depth, mut called) = (0u32, false);
    'all: for n in i.line..(i.lines.end + 1).min(i.line + 80).min(t.lines()) {
        let line = if n == i.line { first.get(i.at.start..).unwrap_or("") } else { t.line(n) };
        let (mut before, mut quoted) = (' ', false);
        for (k, c) in line.char_indices() {
            let rest = &line[k..];
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '/' if rest.starts_with("//") => break,
                '#' if hash => break,
                '{' | ';' if depth == 0 => break 'all,
                ':' if depth == 0 && l == Python => break 'all,
                // What follows is what it does, as in `fun f(a) = a + 1` and `f = (a) => a + 1`.
                '=' if depth == 0 && called => break 'all,
                '(' | '[' | '{' => depth += 1,
                '<' => depth += 1,
                '>' if matches!(before, '-' | '=') => {}
                ')' | ']' | '}' | '>' => {
                    depth = depth.saturating_sub(1);
                    called |= c == ')' && depth == 0
                }
                _ => {}
            }
            before = c;
            out.push(c)
        }
        let next = if n + 1 < t.lines() { t.line(n + 1).trim_start() } else { "" };
        let goes_on = ["->", "where", "{", "throws", ":", "."].iter().any(|s| next.starts_with(s));
        if by_line && depth == 0 && !goes_on {
            break;
        }
    }
    let plain: String = out.chars().filter(|c| !c.is_whitespace()).collect();
    plain.replace(",)", ")").replace(",]", "]").replace(",>", ">")
}

/// A function that the changes touch.
struct Touched<'a> {
    item: &'a Item,
    gone: bool,
    head: bool,
}
fn touched<'a>(q: &WhoUses, old: &'a [Item], new: &'a [Item]) -> Vec<Touched<'a>> {
    // Whoever makes a new tree of a type names the type, so its name says nothing about this function.
    let fits =
        |i: &&Item| matches!(i.kind, Kind::Function | Kind::Method) && !i.inner && i.owner.as_ref() != Some(&i.name) && i.line < usize::MAX;
    let key = |i: &Item| (i.owner.clone(), i.name.clone(), i.promise);
    let mut all: HashMap<_, (Vec<&Item>, Vec<&Item>)> = HashMap::new();
    old.iter().filter(fits).for_each(|i| all.entry(key(i)).or_default().0.push(i));
    new.iter().filter(fits).for_each(|i| all.entry(key(i)).or_default().1.push(i));
    let hits = |r: &Range<usize>, i: &Item| {
        if r.is_empty() { r.start > i.lines.start && r.start <= i.lines.end } else { r.start <= i.lines.end && r.end > i.lines.start }
    };
    let mut out = vec![];
    for (mut a, mut b) in all.into_values() {
        // Several can have the same name. Those that look the same belong together, and the rest by their order.
        let mut pairs = vec![];
        a.retain(|x| match b.iter().position(|y| head(&q.old, x, q.language) == head(&q.new, y, q.language)) {
            Some(k) => {
                pairs.push((*x, b.remove(k), false));
                false
            }
            None => true,
        });
        let n = a.len().min(b.len());
        pairs.extend(a.drain(..n).zip(b.drain(..n)).map(|(x, y)| (x, y, true)));
        let any = !pairs.is_empty();
        out.extend(
            pairs
                .into_iter()
                .filter(|(x, y, head)| *head || q.changes.iter().any(|c| hits(&c.old, x) || hits(&c.new, y)))
                .map(|(_, item, head)| Touched { item, gone: false, head }),
        );
        // If one of several is gone, nobody can tell by the name who used it.
        if !any {
            out.extend(a.into_iter().map(|item| Touched { item, gone: true, head: false }))
        }
    }
    out.sort_by_key(|t| (!t.gone, !t.head, t.item.line));
    out.truncate(MOST);
    out
}

/// Names that so many types have that they say nothing. Only the language's own tool can tell whose they are.
fn is_common(name: &str) -> bool {
    const COMMON: &str = " add append apply begin build call clear clone close compare contains copy count create default delete \
        display each empty end equals exec execute exists extend fetch filter find finish first flush format from get handle has hash \
        index info init insert into invoke is_empty isEmpty iter join keys last len length list load log main make map match max \
        merge message min name new next open parse path pop print process push put read reduce register remove render replace reset \
        resolve run save search select send set setup show size slice sort split start state status stop string sum swap test text \
        then to_string toString trim type update use validate value values wait write ";
    name.len() < 3 || COMMON.contains(&format!(" {name} "))
}

// ---- Looking for them -----------------------------------------------------------------------------------------------------
/// Finds everybody who uses these functions. This reads files, so it runs in the background.
pub(crate) fn who_uses(q: &WhoUses, repo: Option<&Repo>, g: &Grammars, toolbox: &Toolbox, send: &(dyn Fn(Event) + Sync)) {
    let start = Instant::now();
    let items = |t: &Text| if t.lines() == 0 { vec![] } else { g.read(t.raw(), q.language).map_or(vec![], |r| r.items) };
    let (old, new) = (items(&q.old), items(&q.new));
    let mut ranges: HashMap<String, Vec<Range<usize>>> = HashMap::new();
    ranges.insert(q.path.clone(), q.changes.iter().map(|c| c.new.clone()).collect());
    let mut out: Vec<Users> = vec![];
    let mut told = Instant::now();
    for t in touched(q, &old, &new) {
        let ask = Ask {
            run: 0,
            root: q.root.clone(),
            path: q.path.clone(),
            text: if t.gone { q.old.raw().into() } else { q.new.raw().into() },
            now: t.gone.then(|| q.new.raw().into()),
            language: q.language,
            line: t.item.line,
            at: t.item.at.start,
            usages: true,
            most: PLACES,
            stored: if q.on_disk { vec![] } else { q.work.clone() },
            // It knows only what is there now.
            tool: q.tool.filter(|_| !t.gone),
            files: q.files.clone(),
            stop: q.stop.clone(),
        };
        // The very same way as when the user asks, so that the number and the list always agree.
        let found: Mutex<(Vec<Place>, bool, bool)> = Mutex::default();
        leads::answer(&ask, repo, g, toolbox, &|e| {
            let mut f = found.lock().unwrap();
            match e {
                Event::Uses(_, _, places, exact) => {
                    f.0.extend(places);
                    f.1 |= exact
                }
                Event::Used(_, more) => f.2 = more,
                _ => {}
            }
        });
        if q.stop.load(Relaxed) {
            return;
        }
        let (places, exact, more) = found.into_inner().unwrap();
        let itself = |p: &Place| !t.gone && p.path == q.path && p.line == t.item.line;
        let others = places.iter().any(|p| p.defines.is_some() && !itself(p));
        // Something else has its name now, most likely because it only moved.
        if t.gone && others {
            continue;
        }
        let mut places: Vec<(Place, bool)> = places
            .into_iter()
            .filter(|p| p.defines.is_none() && !itself(p) && (t.gone || !p.import))
            .map(|p| {
                let r = ranges.entry(p.path.clone()).or_insert_with(|| changed_lines(q, &p.path, repo));
                let changed = r.iter().any(|r| r.contains(&p.line));
                (p, changed)
            })
            .collect();
        if places.is_empty() {
            continue;
        }
        places.sort_by(|(a, x), (b, y)| {
            (x, a.path != q.path, &a.path, a.line, a.at.start).cmp(&(y, b.path != q.path, &b.path, b.line, b.at.start))
        });
        let member = t.item.kind == Kind::Method;
        out.push(Users {
            name: t.item.name.clone(),
            line: t.item.line,
            lines: t.item.lines.start..t.item.lines.end + 1,
            gone: t.gone,
            head: t.head,
            places,
            sure: exact || !others && !(member && is_common(&t.item.name)),
            exact,
            more,
        });
        if told.elapsed() > TOGETHER {
            told = Instant::now();
            send(Event::Users(q.tab, q.state, out.clone(), None))
        }
    }
    send(Event::Users(q.tab, q.state, out, Some(start.elapsed())))
}

/// The lines of a file that this work changed or added.
fn changed_lines(q: &WhoUses, path: &str, repo: Option<&Repo>) -> Vec<Range<usize>> {
    let Some(f) = q.work.iter().find(|f| f.path == path && f.kind != Changed::Deleted) else { return vec![] };
    let stored = |id| {
        let b = repo?.reader().blob(id).ok()?;
        Some(String::from_utf8_lossy(&b).into_owned())
    };
    let new = match f.new {
        Some(id) => stored(id),
        None => std::fs::read(q.root.join(path)).ok().map(|b| String::from_utf8_lossy(&b).into_owned()),
    };
    let Some(new) = new else { return vec![] };
    let old = Text::new(f.old.and_then(stored).unwrap_or_default());
    let new = Text::new(crate::jobs::comparable(&old, new));
    changes(&old, &new).into_iter().map(|c| c.new).collect()
}

// ---- On screen ------------------------------------------------------------------------------------------------------------
/// What the list of usages needs to know if it is about a change.
#[derive(Clone, Debug)]
pub struct Beside {
    /// For each place, whether this work changed it. Empty if the function is still called as before, so that doesn't matter.
    pub changed: Vec<bool>,
    /// Whether the places that weren't changed deserve a sign.
    pub alarming: bool,
    /// The work that comments belong to.
    pub branch: Option<String>,
}

impl App {
    /// Notices that the files of the user's own work are different now.
    pub(crate) fn own_work_changed(&mut self) {
        let mut h = DefaultHasher::new();
        self.commit.status.iter().take(500).for_each(|s| (&s.path, disk::stamp(&self.root.join(&s.path))).hash(&mut h));
        self.own_work = h.finish()
    }
    /// Asks who uses what the open comparison changes, unless that is known already. While an agent goes on working, it asks again
    /// from time to time, and the longer that takes, the less often.
    pub(crate) fn mind_users(&mut self) {
        let Some(t) = self.tab() else { return };
        let Some(d) = t.diff().filter(|d| d.ready && !d.writes() && d.data.papers.is_none() && !d.data.changes.is_empty()) else { return };
        let Some(language) = Language::of(&d.file.path).filter(|l| is_code(*l) && self.grammars.knows(*l)) else { return };
        let (root, on_disk, work, age) = match &d.source {
            Source::Commit { .. } => return,
            Source::Work => (self.root.clone(), true, None, self.own_work),
            Source::Review { folder, branch, .. } => {
                let Some(w) = self.review.works.iter().find(|w| w.branch == *branch) else { return };
                let mut h = DefaultHasher::new();
                w.files
                    .iter()
                    .for_each(|(f, p)| (&f.path, p.iter().map(|p| p.short()).fold(0u64, |n, p| n.rotate_left(5) ^ p)).hash(&mut h));
                (folder.clone().unwrap_or_else(|| self.root.clone()), folder.is_some(), Some(w), h.finish())
            }
        };
        let tool = self.tool_for(language, &root);
        let mut h = DefaultHasher::new();
        (d.version(), age, tool.is_some()).hash(&mut h);
        let state = h.finish();
        if d.asked == Some(state) || d.asked.is_some() && Instant::now() < self.next_users {
            return;
        }
        let work = match work {
            Some(w) => w.files.iter().map(|f| f.0.clone()).collect(),
            None => self.commit.status.iter().map(crate::commit::change).collect(),
        };
        self.users_stop.store(true, Relaxed);
        let stop: Arc<AtomicBool> = Arc::default();
        let files = (root == self.root && self.names_ready).then(|| self.names.clone());
        let q = WhoUses {
            tab: t.id,
            state,
            root,
            path: d.file.path.clone(),
            language,
            old: d.data.old.clone(),
            new: d.data.new.clone(),
            changes: d.data.changes.clone(),
            work,
            on_disk,
            tool,
            files,
            stop: stop.clone(),
        };
        self.users_stop = stop;
        if let Some(d) = self.diff_mut() {
            d.asked = Some(state)
        }
        self.jobs.push(Job::Users(Box::new(q)))
    }
    /// For tests: nobody has to wait until it is time to ask again.
    #[doc(hidden)]
    pub fn next_users_now(&mut self) {
        self.next_users = Instant::now()
    }
    /// For tests: takes the answer out of a comparison, as before it came.
    #[doc(hidden)]
    pub fn forget_users(&mut self, tab: usize) -> (u64, Vec<Users>, u64) {
        let id = self.tabs[tab].id;
        let Body::Diff(d) = &mut self.tabs[tab].body else { return (id, vec![], 0) };
        let (all, state) = (std::mem::take(&mut d.users), d.asked.unwrap_or(0));
        self.line_up(tab);
        (id, all, state)
    }
    pub(crate) fn users_came(&mut self, tab: u64, state: u64, users: Vec<Users>, took: Option<Duration>) {
        if let Some(t) = took {
            self.next_users = Instant::now() + t * 20
        }
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else { return };
        let Body::Diff(d) = &mut self.tabs[i].body else { return };
        if d.asked != Some(state) || d.users == users {
            return;
        }
        // The user goes on reading, so what is on screen stays where it is.
        let spot =
            |d: &crate::DiffView, k: usize| d.lines[k.min(d.lines.len())..].iter().find(|l| !matches!(l, DiffLine::Users(_))).cloned();
        let top = self.tabs[i].top;
        let Body::Diff(d) = &mut self.tabs[i].body else { return };
        let (sel, first, from) = (spot(d, d.sel), spot(d, top), d.sel);
        d.users = users;
        self.line_up(i);
        let Tab { body: Body::Diff(d), top, loose, .. } = &mut self.tabs[i] else { return };
        let find = |l: Option<DiffLine>| l.and_then(|l| d.lines.iter().position(|x| *x == l));
        let (now, start) = (find(sel), find(first));
        if let Some(k) = now {
            // The line above the first change of a file comes into view with it.
            let more = k.saturating_sub(from);
            d.sel = k;
            if let Some(s) = start.filter(|_| *top > 0) {
                *top = s
            }
            if let Some(l) = loose {
                *l += more
            }
        }
    }
    /// The function around the selected line of a comparison, or the one whose line of users is selected.
    pub fn users_here(&self) -> Option<usize> {
        let d = self.tab().and_then(Tab::diff).filter(|d| !d.writes())?;
        match d.lines.get(d.sel)? {
            DiffLine::Users(k) => Some(*k),
            DiffLine::Code(r) => {
                // An old line belongs to what the same change made of it.
                let made = r.change.filter(|_| r.new.is_none()).map(|c| &d.data.changes[c].new);
                let has = |u: &Users| match (u.gone, made) {
                    (true, _) => r.old.is_some_and(|n| u.lines.contains(&n)),
                    (_, Some(m)) => m.start < u.lines.end && m.end > u.lines.start,
                    _ => r.new.is_some_and(|n| u.lines.contains(&n)),
                };
                d.users.iter().position(has)
            }
            DiffLine::Note { .. } => None,
        }
    }
    /// Whether the selected line is the one where a function gets its name.
    pub(crate) fn at_its_head(&self, k: usize) -> bool {
        let Some(d) = self.tab().and_then(Tab::diff) else { return false };
        let u = &d.users[k];
        match d.lines.get(d.sel) {
            Some(DiffLine::Users(_)) => true,
            Some(DiffLine::Code(r)) => match r.change.filter(|_| r.new.is_none() && !u.gone) {
                Some(c) => d.data.changes[c].new.contains(&u.line),
                None => (if u.gone { r.old } else { r.new }) == Some(u.line),
            },
            _ => false,
        }
    }
    /// Opens the list of those who use a changed function.
    pub(crate) fn open_users(&mut self, k: usize) {
        let Some(d) = self.tab().and_then(Tab::diff) else { return };
        let Some(u) = d.users.get(k).cloned() else { return };
        let (root, stored, branch) = match &d.source {
            Source::Review { folder, branch, .. } => {
                (folder.clone().unwrap_or_else(|| self.root.clone()), folder.is_none().then(|| d.source.clone()), Some(branch.clone()))
            }
            _ => (self.root.clone(), None, None),
        };
        let changed = stored.as_ref().and(branch.as_ref()).and_then(|b| self.review.works.iter().find(|w| w.branch == *b));
        let changed = changed.map_or(vec![], |w| w.files.iter().map(|f| f.0.clone()).collect());
        let (sure, alarming) = (u.exact || u.sure, u.alarming());
        let (places, marks): (Vec<Place>, Vec<bool>) = u.places.into_iter().unzip();
        self.drop_question();
        let marks = if u.head || u.gone { marks } else { vec![] };
        self.leads = Leads::beside(
            hexcomb_text::clean(&u.name),
            places,
            (sure, u.more),
            (root, stored, changed),
            Beside { changed: marks, alarming, branch },
        );
        self.mode = Mode::Leads
    }
    /// Writes a comment on a place in the list. The agent gets it like any other.
    pub(crate) fn comment_on_place(&mut self) {
        let l = &self.leads;
        let (Some(b), Some(p)) = (&l.beside, l.shown.get(l.sel).map(|i| l.places[*i].clone())) else { return };
        let Some(branch) = b.branch.clone() else { return self.say("Comments belong to work in the Review window") };
        let known = self.notes.comments().iter().find(|c| c.branch == branch && is_about(c, &p)).cloned();
        // The whole line, so that the comment finds it again if the agent changes something around it.
        let line = std::fs::read_to_string(l.root().join(&p.path)).ok().and_then(|t| t.lines().nth(p.line).map(String::from));
        let c = known.unwrap_or_else(|| Comment {
            id: 0,
            branch,
            path: p.path.clone(),
            old: false,
            line: p.line as u32 + 1,
            code: line.filter(|l| l.contains(p.text.trim_end_matches('…'))).unwrap_or_else(|| p.text.clone()),
            row: String::new(),
            text: String::new(),
            time: self.now(),
            sent: false,
        });
        self.ask_comment(c)
    }
    /// The comments on a place in the list.
    pub fn comments_on_place<'a>(&'a self, p: &'a Place) -> impl Iterator<Item = &'a Comment> {
        let branch = self.leads.beside.as_ref().and_then(|b| b.branch.as_ref());
        self.notes.comments().iter().filter(move |c| Some(&c.branch) == branch && is_about(c, p))
    }
}
fn is_about(c: &Comment, p: &Place) -> bool {
    !c.old && c.path == p.path && c.line as usize == p.line + 1
}

/// The files that a list of usages is about, for its headings.
pub fn files_of<'a>(places: impl Iterator<Item = &'a Place>) -> usize {
    places.map(|p| &p.path).collect::<HashSet<_>>().len()
}
