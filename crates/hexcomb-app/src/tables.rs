//! Databases and spreadsheets: asking the reader about them, and what the user can do with the answer.
use crate::{
    App, Body, DiffLine, DiffView, Mode, Pane, Part, Tab,
    disk::{self, Stamp},
    jobs::Job,
    keys::{Key, Press},
    paper::{Line, Paper, Papers, book, difference},
};
use hexcomb_code::Grammars;
use hexcomb_tables::{Answer, Cell, DATABASE, Input, Is, Kind, Question, Row};
use hexcomb_text::Buffer;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// The largest version of a database or a spreadsheet that is compared, in bytes. GitHub takes no larger files either.
pub const LARGEST: u64 = 100 << 20;
/// After this long, nobody waits for an answer any more.
const PATIENCE: Duration = Duration::from_secs(90);

/// What a file on the disk is, if it consists of tables.
pub fn kind_of(name: &str, full: &Path) -> Option<Kind> {
    // Only a real file. Opening anything else can wait forever.
    if !fs::symlink_metadata(full).is_ok_and(|m| m.is_file() || m.is_symlink() && full.is_file()) {
        return None;
    }
    let mut start = vec![];
    fs::File::open(full).ok()?.take(DATABASE.len() as u64).read_to_end(&mut start).ok()?;
    Kind::of(name, &start)
}
/// Tells when a file has changed. The newest changes of a database can be in a second file.
pub fn stamp(full: &Path) -> Option<Stamp> {
    let mut log = full.as_os_str().to_os_string();
    log.push("-wal");
    disk::stamp(full).map(|s| disk::stamp(Path::new(&log)).map_or(s, |l| s.with(l)))
}

/// Asks the reader. `files` are the versions that aren't on the disk, in the order of the question.
fn ask(program: &Path, q: &Question, files: Vec<Vec<u8>>, stop: &AtomicBool) -> Result<Answer, String> {
    let trouble = |e: std::io::Error| format!("The reader for databases and spreadsheets could not be started: {e}");
    let mut child = hexcomb_code::start(program).map_err(trouble)?;
    let question = serde_json::to_vec(q).map_err(|e| e.to_string())?;
    let (to, from) = (child.stdin.take(), child.stdout.take());
    let (done, wait) = channel();
    thread::spawn(move || {
        // If the reader gives up early, it stops listening. That isn't our trouble.
        if let Some(mut to) = to {
            let _ = to.write_all(&(question.len() as u64).to_le_bytes()).and_then(|()| to.write_all(&question));
            let _ = files.into_iter().try_for_each(|f| to.write_all(&f));
        }
    });
    thread::spawn(move || {
        let mut all = vec![];
        let r = from.map_or(Ok(0), |mut f| f.read_to_end(&mut all));
        let _ = done.send(r.map(|_| all));
    });
    let started = Instant::now();
    let answer = loop {
        match wait.recv_timeout(Duration::from_millis(20)) {
            Ok(r) => break r.ok(),
            Err(RecvTimeoutError::Timeout) if !stop.load(Relaxed) && started.elapsed() < PATIENCE => {}
            Err(_) => break None,
        }
    };
    let late = answer.is_none();
    if late {
        let _ = child.kill();
    }
    let _ = child.wait();
    if late {
        return Err("Reading this file takes too long".into());
    }
    match serde_json::from_slice(&answer.unwrap_or_default()) {
        Ok(Answer::Trouble(t)) => Err(t),
        Ok(a) => Ok(a),
        Err(_) => Err("This file is too large or too damaged to be read".into()),
    }
}

/// Reads a whole file, or as much of it as anyone wants to see.
pub fn read(g: &Grammars, kind: Kind, full: &Path, more: &[(String, usize)], stop: &AtomicBool) -> Result<Paper, String> {
    let program = Part::Reader.program(g).filter(|p| p.is_file()).ok_or("The reader isn't here")?;
    let q = Question::Look { kind, file: full.to_string_lossy().into_owned(), more: more.to_vec() };
    match ask(&program, &q, vec![], stop)? {
        Answer::Book(b) => Ok(book(&b, kind)),
        _ => Err("The reader answered something else".into()),
    }
}
/// A version of a file that is to be compared.
pub enum Version {
    Nothing,
    Stored(Vec<u8>),
    OnDisk(String),
}
pub fn compare(g: &Grammars, kind: Kind, path: &str, old: Version, new: Version, stop: &AtomicBool) -> Result<Papers, String> {
    let program = Part::Reader.program(g).filter(|p| p.is_file()).ok_or("The reader isn't here")?;
    let mut files = vec![];
    let mut input = |v: Version| match v {
        Version::Nothing => Input::Nothing,
        Version::OnDisk(p) => Input::File(p),
        Version::Stored(b) => {
            let n = b.len() as u64;
            files.push(b);
            Input::Bytes(n)
        }
    };
    let q = Question::Compare { kind, old: input(old), new: input(new) };
    match ask(&program, &q, files, stop)? {
        Answer::Difference(d) => Ok(difference(path, &d)),
        _ => Err("The reader answered something else".into()),
    }
}

// ---- In a tab ---------------------------------------------------------------------------------------------------------------

/// What a tab with a database or a spreadsheet knows, besides the lines on screen.
pub struct TableView {
    pub kind: Kind,
    pub paper: Paper,
    /// Tables of which someone wants to see more rows, and how many.
    more: Vec<(String, usize)>,
    /// Someone was asked to read it, and hasn't answered yet.
    asked: bool,
    /// It changed again in the meantime.
    again: bool,
    pub trouble: Option<String>,
    /// Where to go once it has been read: a table, and the number of a row in it.
    wants: Option<(String, Option<u64>)>,
}
impl TableView {
    pub fn new(kind: Kind) -> Self {
        TableView { kind, paper: Paper::default(), more: vec![], asked: false, again: false, trouble: None, wants: None }
    }
}

/// One row with everything in it, for the window that shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub title: String,
    pub fields: Vec<Field>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    /// The value before and after. They are the same if nothing changed.
    pub old: Option<Cell>,
    pub new: Option<Cell>,
}
impl Field {
    pub fn changed(&self) -> bool {
        self.old != self.new
    }
}
/// A value with everything that is known about it. `other` is the one in the other version, if they differ.
pub fn whole(c: &Cell, other: Option<&Cell>) -> String {
    let size = match (c.is, c.whole) {
        (Is::Text, Some((n, _))) => format!("\n({} characters in all)", crate::paper::thousands(n)),
        _ => String::new(),
    };
    let gap = if c.text.is_empty() || c.formula.is_empty() { "" } else { "\n" };
    let text = if c.is == Is::Text { c.text.clone() } else { crate::paper::plain(c, other) };
    format!("{text}{size}{gap}{}", c.formula)
}

impl App {
    /// Has a file with tables read, now or as soon as the reader is here.
    pub(crate) fn read_tables(&mut self, id: u64) {
        self.need(Part::Reader);
        let here = Part::Reader.is_here(&self.grammars);
        let root = self.root.clone();
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) else { return };
        let full = root.join(&t.path);
        let Body::File(f) = &mut t.body else { return };
        let Some(v) = &mut f.table else { return };
        if v.asked {
            v.again = true
        }
        if v.asked || !here {
            return;
        }
        (v.asked, v.again) = (true, false);
        self.jobs.push(Job::Tables { tab: id, kind: v.kind, full, more: v.more.clone() })
    }
    pub(crate) fn tables_read(&mut self, id: u64, r: Result<Paper, String>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let Body::File(f) = &mut self.tabs[i].body else { return };
        let Some(v) = &mut f.table else { return };
        v.asked = false;
        match r {
            Ok(p) => {
                v.trouble = None;
                let (caret, version) = (f.buffer.caret, f.buffer.version);
                // The same row may have moved.
                let was = v.wants.take().or_else(|| {
                    let t = v.paper.tables.iter().find(|t| t.lines.contains(&caret.line))?;
                    v.paper.number(caret.line).map(|n| (t.name.clone(), Some(n)))
                });
                if v.paper != p {
                    f.buffer = Buffer::new(&p.text);
                    f.buffer.version = version + 1;
                    f.colours = p.colours.clone();
                    f.items = p.items();
                    f.read = Some(f.buffer.version);
                    let line = was.and_then(|(t, n)| p.find(&t, n)).unwrap_or(caret.line);
                    f.buffer.go_to(line, 0);
                    v.paper = p
                }
            }
            // What was there before is still worth more than nothing.
            Err(e) => v.trouble = Some(e),
        }
        let trouble = v.trouble.clone().filter(|_| !v.paper.lines.is_empty());
        if v.again {
            self.read_tables(id)
        }
        if let Some(t) = trouble {
            self.say(t)
        }
        if i == self.tab {
            self.centre()
        }
    }
    /// Reads everything again that was waiting for the reader.
    pub(crate) fn reader_came(&mut self) {
        let files: Vec<u64> = self.tabs.iter().filter(|t| t.file().is_some_and(|f| f.table.is_some())).map(|t| t.id).collect();
        files.into_iter().for_each(|id| self.read_tables(id));
        self.look_soon()
    }
    /// Compares again what could not be compared before the reader was here, as soon as someone looks at it.
    pub(crate) fn mind_reader(&mut self) {
        let here = Part::Reader.is_here(&self.grammars);
        let Some(d) = self.diff_mut().filter(|d| here && d.ready && d.data.needs_reader) else { return };
        (d.ready, d.data.needs_reader) = (false, false);
        let job = Job::Compare { source: d.source.clone(), file: d.file.clone() };
        self.jobs.push(job)
    }

    /// Why a file with tables shows none, if so. The second line says what the user can do.
    pub fn no_tables(&self, v: &TableView) -> Option<(String, String)> {
        if !v.paper.lines.is_empty() {
            return None;
        }
        if let Some(t) = &v.trouble {
            return Some((t.clone(), String::new()));
        }
        if Part::Reader.is_here(&self.grammars) {
            return Some(("Reading…".into(), String::new()));
        }
        self.no_reader()
    }
    /// Why the reader isn't here, and what to do about it.
    pub fn no_reader(&self) -> Option<(String, String)> {
        let Some(size) = self.shop.size(Part::Reader).filter(|_| self.grammars.folder().is_some()) else {
            return Some(("There is no reader for databases and spreadsheets on this kind of computer.".into(), String::new()));
        };
        let size = format!("{:.1} MB", size as f64 / 1e6);
        let task = self.doing(crate::Doing::Get(Part::Reader));
        Some(match task {
            Some(t) if t.failed.is_none() => (format!("{}…", t.says()), "It is needed only once, for all projects.".into()),
            Some(t) => {
                let why = t.failed.clone().unwrap_or_default();
                (format!("The reader for databases and spreadsheets didn't come, because {why}."), "Enter tries again.".into())
            }
            None => {
                (format!("To look inside, Hexcomb needs a small reader for databases and spreadsheets ({size})."), "Enter gets it.".into())
            }
        })
    }
    fn get_reader(&mut self) {
        self.gave_up.remove(&Part::Reader);
        // The last try may still be listed as failed.
        self.end(crate::Doing::Get(Part::Reader));
        let was = std::mem::replace(&mut self.settings.downloads, true);
        self.need(Part::Reader);
        self.settings.downloads = was
    }

    /// Enter on a line of a table. Returns false if the open tab has none.
    pub(crate) fn table_enter(&mut self) -> bool {
        let here = Part::Reader.is_here(&self.grammars);
        let Some(t) = self.tab_mut() else { return false };
        let id = t.id;
        match &mut t.body {
            Body::File(f) => {
                let Some(v) = &mut f.table else { return false };
                if v.paper.lines.is_empty() {
                    if !here {
                        self.get_reader()
                    }
                    return true;
                }
                match v.paper.lines.get(f.buffer.caret.line).copied() {
                    Some(Line::More(t)) => {
                        let Some(p) = v.paper.tables.get(t) else { return true };
                        let shown = p.lines.clone().filter(|l| matches!(v.paper.lines[*l], Line::Row(..)) && *l < f.buffer.caret.line);
                        let (n, name) = (shown.count(), p.name.clone());
                        if v.more.iter().any(|m| m.0 == name && m.1 > n) {
                            self.say("That is as much as Hexcomb shows at once");
                            return true;
                        }
                        v.more.retain(|m| m.0 != name);
                        v.more.push((name, n * 10));
                        self.read_tables(id)
                    }
                    Some(Line::Row(..)) => self.mode = Mode::Record { top: 0 },
                    _ => {}
                }
                true
            }
            Body::Diff(d) => {
                if d.data.needs_reader {
                    if !here {
                        self.get_reader()
                    }
                    return true;
                }
                if d.data.papers.is_none() {
                    return false;
                }
                if self.record().is_some() {
                    self.mode = Mode::Record { top: 0 }
                }
                true
            }
            Body::Merge(_) => false,
        }
    }

    /// The row that the user is on, with all of its values.
    pub fn record(&self) -> Option<Record> {
        let row = |p: &Paper, line: usize| -> Option<(usize, Row)> {
            match p.lines.get(line)? {
                Line::Row(t, r) => Some((*t, p.rows.get(*r)?.clone())),
                _ => None,
            }
        };
        match &self.tab()?.body {
            Body::File(f) => {
                let (p, line) = (&f.table.as_ref()?.paper, f.buffer.caret.line);
                let (t, r) = row(p, line)?;
                let names = &p.tables.get(t)?.columns;
                let one = |(n, c): (&String, &Cell)| Field { name: n.clone(), old: Some(c.clone()), new: Some(c.clone()) };
                Some(Record { title: p.spot(line)?, fields: names.iter().zip(&r.cells).map(one).collect() })
            }
            Body::Diff(d) => {
                let p = d.data.papers.as_ref()?;
                let Some(DiffLine::Code(r)) = d.lines.get(d.sel) else { return None };
                // In one column, the other version of a changed row is on another line.
                let c = r.change.and_then(|c| d.data.changes.get(c)).filter(|c| c.old.len() == c.new.len());
                let old = r.old.or_else(|| c.map(|c| c.old.start + r.new.unwrap_or(c.new.start) - c.new.start));
                let new = r.new.or_else(|| c.map(|c| c.new.start + r.old.unwrap_or(c.old.start) - c.old.start));
                let (a, b) = (old.and_then(|l| Some((l, row(&p.old, l)?))), new.and_then(|l| Some((l, row(&p.new, l)?))));
                let title = match (&a, &b) {
                    (_, Some((l, _))) => p.new.spot(*l)?,
                    (Some((l, _)), None) => p.old.spot(*l)?,
                    _ => return None,
                };
                let names = |p: &Paper, x: &Option<(usize, (usize, Row))>| -> Vec<(String, Cell)> {
                    let Some((_, (t, r))) = x else { return vec![] };
                    p.tables.get(*t).map_or(vec![], |t| t.columns.iter().cloned().zip(r.cells.iter().cloned()).collect())
                };
                let (mut old, new) = (names(&p.old, &a), names(&p.new, &b));
                let mut fields = vec![];
                for (name, c) in new {
                    let was = old.iter().position(|o| o.0.eq_ignore_ascii_case(&name)).map(|i| old.remove(i).1);
                    fields.push(Field { name, old: was, new: Some(c) })
                }
                fields.extend(old.into_iter().map(|(name, c)| Field { name, old: Some(c), new: None }));
                Some(Record { title, fields })
            }
            Body::Merge(_) => None,
        }
    }
    pub(crate) fn record_key(&mut self, top: usize, p: Press) {
        let top = match p.key {
            Key::Down => top + 1,
            Key::Up => top.saturating_sub(1),
            Key::PageDown => top + 10,
            Key::PageUp => top.saturating_sub(10),
            Key::Left | Key::Right => {
                self.next_row(p.key == Key::Right);
                0
            }
            Key::Char('c' | 'C') => {
                let text = self.record().map_or(String::new(), |r| r.text());
                self.copy(text);
                self.say("Copied");
                top
            }
            _ => return,
        };
        self.mode = Mode::Record { top }
    }
    /// Goes to the next row, past everything that isn't one.
    fn next_row(&mut self, down: bool) {
        let (is_row, now): (Vec<bool>, usize) = match self.tab().map(|t| &t.body) {
            Some(Body::File(f)) => {
                let Some(v) = &f.table else { return };
                (v.paper.lines.iter().map(|l| matches!(l, Line::Row(..))).collect(), f.buffer.caret.line)
            }
            Some(Body::Diff(d)) => {
                let Some(p) = &d.data.papers else { return };
                let is = |p: &Paper, l: Option<usize>| l.is_some_and(|l| matches!(p.lines.get(l), Some(Line::Row(..))));
                let one = |l: &DiffLine| matches!(l, DiffLine::Code(r) if is(&p.old, r.old) || is(&p.new, r.new));
                (d.lines.iter().map(one).collect(), d.sel)
            }
            _ => return,
        };
        let next = if down { (now + 1..is_row.len()).find(|i| is_row[*i]) } else { (0..now.min(is_row.len())).rev().find(|i| is_row[*i]) };
        let Some(n) = next else { return };
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::File(f)) => f.buffer.go_to(n, 0),
            Some(Body::Diff(d)) => d.sel = n,
            _ => {}
        }
        self.centre()
    }

    /// From a comparison to the same row in the file.
    pub(crate) fn open_row(&mut self, path: &str, spot: Option<(String, Option<u64>)>) {
        self.open_file(path, None);
        let Some(Tab { body: Body::File(f), .. }) = self.tab_mut() else { return };
        let Some(v) = &mut f.table else { return };
        let line = spot.as_ref().and_then(|(t, n)| v.paper.find(t, *n));
        match line {
            Some(l) => f.buffer.go_to(l, 0),
            None => v.wants = spot,
        }
        self.go(Pane::Editor);
        self.centre()
    }
}
impl Record {
    /// As text, for another program.
    pub fn text(&self) -> String {
        let one = |f: &Field| match (&f.old, &f.new) {
            (Some(a), Some(b)) if a == b => format!("{}: {}\n", f.name, whole(b, None)),
            (a, b) => {
                let say = |c: &Option<Cell>, o: &Option<Cell>| c.as_ref().map_or("(nothing)".into(), |c| whole(c, o.as_ref()));
                format!("{}: {} -> {}\n", f.name, say(a, b), say(b, a))
            }
        };
        format!("{}\n{}", self.title, self.fields.iter().map(one).collect::<String>())
    }
}
impl DiffView {
    /// The table and the row that a line of the comparison is about.
    pub(crate) fn row_at(&self, k: usize) -> Option<(String, Option<u64>)> {
        let p = self.data.papers.as_ref()?;
        let here = self.lines[..(k + 1).min(self.lines.len())].iter().rev().find_map(|l| match l {
            DiffLine::Code(r) => Some(*r),
            _ => None,
        })?;
        let (paper, line) = here.new.map(|l| (&p.new, l)).or(here.old.map(|l| (&p.old, l)))?;
        let t = paper.tables.iter().find(|t| t.lines.contains(&line))?;
        Some((t.name.clone(), paper.number(line)))
    }
}
