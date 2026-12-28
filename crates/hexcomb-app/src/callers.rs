//! Who uses the functions that a change touches. Agents change a function and forget a place that uses it, and nobody sees that
//! place in a comparison, because nothing changed there.
use crate::{
    App, Body, DiffLine, Leads, Mode, Tab, Toolbox, count, disk,
    jobs::{Event, Job, Source},
    leads::{self, Ask},
};
use hexcomb_code::{Grammars, Import, Item, Kind, Place, Shape, is_code, leads_to, says, shapes};
use hexcomb_diff::{Change, changes};
use hexcomb_git::{FileChange, Id, Kind as Changed, Repo};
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

/// What became of a place that uses a changed function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Since {
    /// Nobody changed it, and it certainly doesn't fit any more.
    Unfit,
    /// Nobody changed it.
    Left,
    /// The same work changed it too.
    Changed,
}

/// A function that a change touches, and who uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Users {
    pub name: String,
    /// The line with its name: in the old version if the function is gone, and in the new one otherwise.
    pub line: usize,
    /// Its line in the old version.
    pub was: usize,
    /// All of its lines in the same version as `line`.
    pub lines: Range<usize>,
    pub gone: bool,
    /// Its inputs or its result are different now.
    pub head: bool,
    /// Those that don't fit come first, and those that were changed too come last.
    pub places: Vec<(Place, Since)>,
    /// Whether every place really means this function, as far as names can tell.
    pub sure: bool,
    pub exact: bool,
    pub more: bool,
}
impl Users {
    pub fn left(&self) -> usize {
        self.places.iter().filter(|p| p.1 != Since::Changed).count()
    }
    /// Whether somebody should look, because a place certainly doesn't fit any more. It never says so by a guess.
    pub fn alarming(&self) -> bool {
        self.places.iter().any(|p| p.1 == Since::Unfit)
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
            return format!("Gone, but still used in {about}{}", count(left, "place"));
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
/// A function that the changes touch.
struct Touched<'a> {
    item: &'a Item,
    was: &'a Item,
    gone: bool,
    head: bool,
    before: Option<Shape>,
    now: Option<Shape>,
}
/// A function in one of the two versions, with everything that matters to those who call it.
#[derive(Clone)]
struct Seen<'a> {
    item: &'a Item,
    shape: Option<Shape>,
    says: String,
}
fn functions<'a>(t: &Text, l: Language, items: &'a [Item]) -> Vec<Seen<'a>> {
    // Whoever makes a new tree of a type names the type, so its name says nothing about this function.
    let fits =
        |i: &&Item| matches!(i.kind, Kind::Function | Kind::Method) && !i.inner && i.owner.as_ref() != Some(&i.name) && i.line < t.lines();
    let all: Vec<&Item> = items.iter().filter(fits).collect();
    let names: Vec<_> = all.iter().map(|i| (i.line, i.at.start)).collect();
    let seen = |(item, shape): (&'a Item, Option<Shape>)| {
        // The helpers for other languages don't tell the shape. The line with the name says most of it.
        let line = || t.line(item.line).get(item.at.start..).unwrap_or("").split_whitespace().collect();
        let says = shape.as_ref().map_or_else(line, |s| s.says.clone());
        Seen { item, shape, says }
    };
    all.into_iter().zip(shapes(t.raw(), l, &names)).map(seen).collect()
}
fn touched<'a>(q: &WhoUses, old: &'a [Item], new: &'a [Item]) -> Vec<Touched<'a>> {
    let mut all: HashMap<_, (Vec<Seen>, Vec<Seen>)> = HashMap::new();
    let key = |s: &Seen| (s.item.owner.clone(), s.item.name.clone(), s.item.promise);
    functions(&q.old, q.language, old).into_iter().for_each(|s| all.entry(key(&s)).or_default().0.push(s));
    functions(&q.new, q.language, new).into_iter().for_each(|s| all.entry(key(&s)).or_default().1.push(s));
    let hits = |r: &Range<usize>, i: &Item| overlap(r, &(i.lines.start..i.lines.end + 1));
    let mut out = vec![];
    for (mut a, mut b) in all.into_values() {
        // Several can have the same name. Those that look the same belong together, and the rest by their order.
        let mut pairs = vec![];
        a.retain(|x| match b.iter().position(|y| x.says == y.says) {
            Some(k) => {
                pairs.push((x.clone(), b.remove(k), false));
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
                .filter(|(x, y, head)| *head || q.changes.iter().any(|c| hits(&c.old, x.item) || hits(&c.new, y.item)))
                .map(|(x, y, head)| Touched { item: y.item, was: x.item, gone: false, head, before: x.shape, now: y.shape }),
        );
        // If one of several is gone, nobody can tell by the name who used it.
        if !any {
            out.extend(a.into_iter().map(|x| Touched { item: x.item, was: x.item, gone: true, head: false, before: x.shape, now: None }))
        }
    }
    out.sort_by_key(|t| (!t.gone, !t.head, t.item.line));
    out.truncate(MOST);
    out
}
/// Whether a change touches these lines. If it only took something away, it stands between two lines.
fn overlap(change: &Range<usize>, lines: &Range<usize>) -> bool {
    if change.is_empty() {
        change.start > lines.start && change.start < lines.end
    } else {
        change.start < lines.end && change.end > lines.start
    }
}

/// Names that so many types have that they say nothing. Only the language's own tool can tell whose they are.
fn is_common(name: &str) -> bool {
    const COMMON: &str = " add append apply begin build call clear clone close compare contains copy count create default delete \
        display each empty end equals exec execute exists extend fetch filter find finish first flush format from get getid getname \
        handle has hash index info init insert into invoke isempty items iter join keys kind last len length list load log main make \
        map match max merge message min name new next open parse path pop print process push put read reduce register remove render \
        replace reset resolve run save search select send set setup show size slice sort split start state status stop string strip \
        sum swap test text then title tostring trim type update use validate value values wait write ";
    let plain = name.replace('_', "").to_lowercase();
    plain.len() < 3 || COMMON.contains(&format!(" {plain} "))
}

// ---- Whether a place certainly means this function ------------------------------------------------------------------------
/// The most places of one function that are looked at so closely.
const CLOSELY: usize = 40;

/// Goes through the places that nobody changed, and marks those that certainly don't fit any more: the call gave as many inputs as
/// the function took before, and not as many as it takes now.
fn mark_unfit(q: &WhoUses, t: &Touched, old: &[Item], places: &mut [(Place, Since)], exact: bool, repo: Option<&Repo>, g: &Grammars) {
    let i = t.was;
    // What a trait or an interface wants is also written elsewhere, and called by code that nobody sees here.
    let around = |x: &Item| x.lines.start <= i.line && i.line <= x.lines.end;
    let promised = |x: &Item| x.kind == Kind::Interface || x.kind == Kind::Part && x.name.contains(" for ");
    if i.promise || old.iter().any(|x| around(x) && promised(x)) {
        return;
    }
    if t.gone && (has_another_meaning(q, i, places) || may_come_from_a_base(q, i, old)) {
        return;
    }
    let Some(before) = &t.before else { return };
    let mut texts: HashMap<String, Option<String>> = HashMap::new();
    let mut looks = 0;
    for (p, since) in places.iter_mut().filter(|p| p.1 == Since::Left && !p.0.import) {
        let Some(gives) = p.call.gives else { continue };
        let start = p.text[..p.mark.start.min(p.text.len())].trim_end();
        let typed = start.ends_with("::") || i.owner.as_deref().is_some_and(|o| start.strip_suffix('.').is_some_and(|s| last_word(s) == o));
        let fits = |s: &Shape| s.fits(gives, typed);
        let unfit = t.gone || t.now.as_ref().is_some_and(|n| n.own == before.own && fits(n) == Some(false));
        if !unfit || fits(before) != Some(true) {
            continue;
        }
        looks += 1;
        if looks > CLOSELY || q.stop.load(Relaxed) {
            return;
        }
        let text = texts.entry(p.path.clone()).or_insert_with(|| text_of(q, &p.path, repo));
        if exact || text.as_ref().is_some_and(|x| means(q, i, p, x, g)) {
            *since = Since::Unfit
        }
    }
}
fn last_word(t: &str) -> &str {
    t.rsplit(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("")
}
/// If the same work writes the name of a function that is gone, it is something else now: brought in from elsewhere, another name
/// for a new function, or made by a macro.
fn has_another_meaning(q: &WhoUses, i: &Item, places: &[(Place, Since)]) -> bool {
    let mut lines = q.changes.iter().flat_map(|c| c.new.clone()).map(|n| q.new.line(n));
    // Lombok writes these for Java.
    let made = q.language == Language::Java && ["get", "set", "is"].iter().any(|s| i.name.starts_with(s));
    places.iter().any(|p| p.1 == Since::Changed) || lines.any(|l| says(l, &i.name) || made && l.trim_start().starts_with('@'))
}
/// If a method is gone, its type may still have it from the one it is based on, and that can be in a library.
fn may_come_from_a_base(q: &WhoUses, i: &Item, old: &[Item]) -> bool {
    use Language::*;
    let Some(owner) = &i.owner else { return false };
    if q.language == Rust {
        return false;
    }
    // Every type has these.
    if ["equals", "hashCode", "toString", "valueOf"].contains(&i.name.as_str()) {
        return true;
    }
    // Where the type isn't written down in this file, nobody can tell.
    let Some(o) = old.iter().find(|x| x.name == *owner && x.kind != Kind::Part && x.kind != Kind::Method) else { return true };
    let lines = (o.line..(o.lines.end + 1).min(q.old.lines())).map(|n| q.old.line(n));
    if q.language == Go {
        // A type in Go has what those have that stand in it without a name of their own.
        let plain = |l: &str| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || "_.*".contains(c));
        return lines.skip(1).any(|l| plain(l.split("//").next().unwrap_or("").trim()));
    }
    let first = q.old.line(o.line).get(o.at.end..).unwrap_or("").to_string();
    let rest = std::iter::once(first).chain(lines.skip(1).map(String::from));
    // What stands between the name and the body.
    let mut head = String::new();
    for l in rest.take(10) {
        head.push(' ');
        match l.find('{') {
            Some(k) => {
                head += &l[..k];
                break;
            }
            None => head += &l,
        }
        if q.language == Python && l.trim_end().ends_with(':') {
            break;
        }
    }
    match q.language {
        Python => head.contains('(') && !head.replace(' ', "").starts_with("(object)") && !head.replace(' ', "").starts_with("()"),
        Cpp | Swift => head.contains(':'),
        _ => says(&head, "extends") || says(&head, "implements"),
    }
}
fn means(q: &WhoUses, i: &Item, p: &Place, text: &str, g: &Grammars) -> bool {
    use Language::*;
    let l = Language::of(&p.path).unwrap_or(q.language);
    let Some(u) = g.under(text, l, p.line, p.at.start) else { return false };
    let here = p.path == q.path;
    let brought = u.import.as_ref().map(|x| here && x.path.is_empty() || leads_to(x, &p.path, &q.path, l));
    let Some(owner) = &i.owner else {
        // A plain function is called by its name, or through the file or the namespace that it is in.
        let folder = |p: &str| p.rsplit_once('/').map_or(String::new(), |x| x.0.into());
        return match brought {
            Some(b) => b && (!p.member || l != Rust || !p.text[..p.mark.start.min(p.text.len())].trim_end().ends_with('.')),
            None if p.member => l == Cpp && p.text[..p.mark.start.min(p.text.len())].trim_end().ends_with("::"),
            // Without bringing it in, others can't see it in these.
            None if matches!(l, Python | JavaScript | TypeScript | Tsx) => here,
            None if l == Go => folder(&p.path) == folder(&q.path),
            // It may come with everything else of another file. If the text brings in some of that, one of them has to be this file.
            None if l == Rust && !here => {
                let all = text.lines().filter_map(|x| x.trim().strip_prefix("use ")?.strip_suffix("::*;"));
                let all = all.map(|x| Import { path: x.split("::").map(String::from).collect(), ..Import::default() });
                let mut all = all.peekable();
                all.peek().is_none() || all.any(|x| leads_to(&x, &p.path, &q.path, l))
            }
            None => true,
        };
    };
    let inside = u.inside.as_ref() == Some(owner);
    match u.through.last().map(String::as_str) {
        _ if !p.member => inside,
        Some("self" | "this" | "Self" | "static") if u.through.len() == 1 => inside,
        Some(t) if t == owner => true,
        // What the value was declared as says whose it is.
        _ if !u.hint.is_empty() => says(&u.hint, owner),
        _ => !is_common(&i.name) && says(text, owner),
    }
}
/// What a file of this work contains now.
fn text_of(q: &WhoUses, path: &str, repo: Option<&Repo>) -> Option<String> {
    if path == q.path {
        return Some(q.new.raw().into());
    }
    match q.work.iter().find(|f| f.path == path).and_then(|f| f.new) {
        Some(id) => stored(repo?, id),
        None => std::fs::read_to_string(q.root.join(path)).ok(),
    }
}
fn stored(repo: &Repo, id: Id) -> Option<String> {
    Some(String::from_utf8_lossy(&repo.reader().blob(id).ok()?).into_owned())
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
        let mut fresh = |p: &Place| {
            let r = ranges.entry(p.path.clone()).or_insert_with(|| changed_lines(q, &p.path, repo));
            let lines = if p.call.lines.is_empty() { p.line..p.line + 1 } else { p.call.lines.clone() };
            r.iter().any(|r| overlap(r, &lines))
        };
        // In C, a header only announces the same function once more. C++ can add defaults there, so that says something else.
        let same = |p: &Place| q.language == Language::C && p.promise;
        let others: Vec<&Place> = places.iter().filter(|p| p.defines.is_some() && !itself(p) && !same(p)).collect();
        // If the same work wrote it down in another place, it only moved.
        let known = t.item.owner.is_some() || is_common(&t.item.name);
        if t.gone && !others.is_empty() && (known || others.iter().any(|p| fresh(p))) {
            continue;
        }
        let others = !others.is_empty();
        // In Rust, `text.parse()` never means a function that belongs to no type.
        let other = |p: &Place| t.item.owner.is_none() && q.language == Language::Rust && p.text[..p.mark.start].trim_end().ends_with('.');
        let mut places: Vec<(Place, Since)> = places
            .into_iter()
            .filter(|p| p.defines.is_none() && !itself(p) && (t.gone || !p.import) && !other(p))
            .map(|p| {
                let since = if fresh(&p) { Since::Changed } else { Since::Left };
                (p, since)
            })
            .collect();
        if places.is_empty() || t.gone && places.iter().all(|p| p.1 == Since::Changed) {
            continue;
        }
        if exact || !others {
            mark_unfit(q, &t, &old, &mut places, exact, repo, g)
        }
        places.sort_by(|(a, x), (b, y)| {
            (x, a.path != q.path, &a.path, a.line, a.at.start).cmp(&(y, b.path != q.path, &b.path, b.line, b.at.start))
        });
        let member = t.item.kind == Kind::Method;
        out.push(Users {
            name: t.item.name.clone(),
            line: t.item.line,
            was: t.was.line,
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
    let stored = |id| stored(repo?, id);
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
    /// What became of each place. Empty if the function is still called as before, so that doesn't matter.
    pub since: Vec<Since>,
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
        let tab = t.id;
        let stop: Arc<AtomicBool> = Arc::default();
        let files = (root == self.root && self.names_ready).then(|| self.names.clone());
        let q = WhoUses {
            tab,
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
        // If this stopped a question of another tab, that one has to ask again.
        if let Some((other, was)) = self.users_wait.replace((tab, state)).filter(|o| o.0 != tab)
            && let Some(Body::Diff(d)) = self.tabs.iter_mut().find(|t| t.id == other).map(|t| &mut t.body)
            && d.asked == Some(was)
        {
            d.asked = None
        }
        self.jobs.push(Job::Users(Box::new(q)))
    }
    /// For tests: nobody has to wait until it is time to ask again.
    #[doc(hidden)]
    pub fn next_users_now(&mut self) {
        self.next_users = Instant::now()
    }
    /// For tests: it isn't time to ask again for a while.
    #[doc(hidden)]
    pub fn users_can_wait(&mut self) {
        self.next_users = Instant::now() + Duration::from_secs(600)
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
            self.next_users = Instant::now() + t * 20;
            self.users_wait.take_if(|w| *w == (tab, state));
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
        let sure = u.exact || u.sure;
        let (places, since): (Vec<Place>, Vec<Since>) = u.places.into_iter().unzip();
        self.drop_question();
        let since = if u.head || u.gone { since } else { vec![] };
        self.leads = Leads::beside(hexcomb_text::clean(&u.name), places, (sure, u.more), (root, stored, changed), Beside { since, branch });
        self.mode = Mode::Leads
    }
    /// Writes a comment on a place in the list. The agent gets it like any other.
    pub(crate) fn comment_on_place(&mut self) {
        let l = &self.leads;
        let (Some(b), Some(p)) = (&l.beside, l.shown.get(l.sel).map(|i| l.places[*i].clone())) else { return };
        let Some(branch) = b.branch.clone() else { return self.say("Comments belong to work in the Review window") };
        let known = self.notes.comments().iter().find(|c| c.branch == branch && is_about(c, &p)).cloned();
        // The agent may have written something above it since the list came. If only Git has the work, nothing can have changed.
        let text = l.has_folder().then(|| std::fs::read_to_string(l.root().join(&p.path)).ok()).flatten().unwrap_or_default();
        let same = text.lines().enumerate().filter(|(_, l)| l.contains(p.text.trim_end_matches('…')));
        let (line, code) = same.min_by_key(|(n, _)| n.abs_diff(p.line)).unwrap_or((p.line, &p.text));
        let c = known.unwrap_or_else(|| Comment {
            id: 0,
            branch,
            path: p.path.clone(),
            old: false,
            line: line as u32 + 1,
            code: code.into(),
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

/// Where the lines of who uses what belong after the text changed, until the new answer comes. What was written anew has none.
pub(crate) fn moved_along(users: &mut Vec<Users>, before: (&Text, &Text), now: (&Text, &Text)) {
    // This happens while somebody looks on, so it must not take long.
    const LONG: usize = 20_000;
    if before.0 != now.0 || before.1.lines().max(now.1.lines()) > LONG {
        return users.clear();
    }
    let all = changes(before.1, now.1);
    let place = |n: usize| {
        let done = all.iter().take_while(|c| c.old.end <= n).last();
        let hit = all.iter().any(|c| c.old.contains(&n));
        (!hit).then(|| done.map_or(n, |c| n - c.old.end + c.new.end))
    };
    users.retain_mut(|u| {
        if u.gone {
            return true;
        }
        let Some(line) = place(u.line) else { return false };
        let (up, down) = (u.line - u.lines.start.min(u.line), u.lines.end.saturating_sub(u.line));
        (u.line, u.lines) = (line, line.saturating_sub(up)..line + down);
        true
    })
}

/// The files that a list of usages is about, for its headings.
pub fn files_of<'a>(places: impl Iterator<Item = &'a Place>) -> usize {
    places.map(|p| &p.path).collect::<HashSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command};

    fn git(at: &Path, args: &[&str]) -> String {
        let mut c = Command::new("git");
        c.args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "core.autocrlf=false"]).args(args).current_dir(at);
        let out = c.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
    fn put(p: &Path, t: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap()
    }

    /// Yellow that is often wrong is soon ignored. Each of these cases was wrong once, or must not be missed.
    #[test]
    fn yellow_is_only_for_what_certainly_does_not_fit() {
        let top = std::env::temp_dir().join(format!("hexcomb-users-{}", std::process::id()));
        fs::create_dir_all(&top).unwrap();
        git(&top, &["init", "-q", "."]);
        let all = include_str!("../tests/users.txt").replace("\r\n", "\n");
        // Each has a folder of its own in one repository, so that all of them together take no longer than one.
        type Part = (String, String, String);
        let read = |(n, case): (usize, &str)| {
            let (head, body) = case.split_once('\n').unwrap();
            let mut parts: Vec<Part> = vec![];
            for l in body.lines() {
                match l.split_at_checked(4) {
                    Some((mark @ ("--- " | "+++ " | "xxx " | ">>> "), path)) => {
                        parts.push((mark.trim().into(), path.into(), String::new()))
                    }
                    _ => parts.last_mut().unwrap().2.push_str(&format!("{l}\n")),
                }
            }
            (head.to_string(), top.join(format!("case{n}")), parts)
        };
        let cases: Vec<(String, PathBuf, Vec<Part>)> = all.split("\n=== ").skip(1).enumerate().map(read).collect();
        cases.iter().for_each(|(_, at, parts)| parts.iter().filter(|p| p.0 == "---").for_each(|p| put(&at.join(&p.1), &p.2)));
        git(&top, &["add", "-A"]);
        git(&top, &["commit", "-qm", "Before"]);
        let ids = git(&top, &["ls-tree", "-r", "HEAD"]);
        let ids: HashMap<&str, Id> = ids
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(l, p)| (p, Id::from_hex(l.rsplit(' ').next().unwrap().as_bytes()).unwrap()))
            .collect();
        let repo = Repo::open(&top).unwrap();
        let (g, toolbox) = (Grammars::new(None), Toolbox::new(None, Default::default(), PathBuf::new(), false));
        let mut wrong = vec![];
        for (n, (head, at, parts)) in cases.iter().enumerate() {
            let (want, name) = head.split_once(' ').unwrap();
            let work: Vec<FileChange> = parts
                .iter()
                .filter(|p| p.0 == "+++" && !p.1.starts_with("gen/") || p.0 == "xxx")
                .map(|p| {
                    let old = ids.get(format!("case{n}/{}", p.1).as_str()).copied();
                    let kind = if p.0 == "xxx" { Changed::Deleted } else { old.map_or(Changed::Added, |_| Changed::Changed) };
                    FileChange { path: p.1.clone(), was: None, kind, old, new: None, old_mode: 0, new_mode: 0 }
                })
                .collect();
            parts.iter().filter(|p| p.0 == "+++").for_each(|p| put(&at.join(&p.1), &p.2));
            parts.iter().filter(|p| p.0 == "xxx").for_each(|p| fs::remove_file(at.join(&p.1)).unwrap());
            let find = |mark: &str| parts.iter().find(|p| p.0 == mark).map(|p| p.1.clone());
            let path = find(">>>").or(find("+++")).unwrap();
            let text = |mark: &str| Text::new(parts.iter().find(|p| p.0 == mark && p.1 == path).map_or(String::new(), |p| p.2.clone()));
            let (old, new) = (text("---"), text("+++"));
            let q = WhoUses {
                tab: 0,
                state: 0,
                root: at.clone(),
                language: Language::of(&path).unwrap(),
                changes: changes(&old, &new),
                path,
                old,
                new,
                work,
                on_disk: true,
                tool: None,
                files: None,
                stop: Arc::default(),
            };
            let said: Mutex<Vec<Users>> = Mutex::default();
            who_uses(&q, Some(&repo), &g, &toolbox, &|e| {
                if let Event::Users(_, _, u, _) = e {
                    *said.lock().unwrap() = u
                }
            });
            let said = said.into_inner().unwrap();
            let yellow = said.iter().any(Users::alarming);
            assert!(["yellow", "calm", "missed"].contains(&want), "{head}");
            if yellow != (want == "yellow") {
                let all: Vec<_> =
                    said.iter().map(|u| format!("{}{}: {}", if u.alarming() { "! " } else { "" }, u.name, u.says())).collect();
                wrong.push(format!("{want:6} {name} | {}", all.join("; ")))
            }
        }
        fs::remove_dir_all(&top).unwrap();
        assert!(cases.len() > 90 && wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
    }
}
