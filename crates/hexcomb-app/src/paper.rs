//! Databases and spreadsheets as lines of text. That way, everything that works for code works for them as well: searching, comparing,
//! marking as reviewed and writing comments.
use hexcomb_code::Item;
use hexcomb_diff::Change;
use hexcomb_review::Print;
use hexcomb_tables::{Book, Cell, Changed, Count, Difference, Is, Kind, Part, Row};
use hexcomb_text::{Class, Colours, Text, byte_at, width};
use std::{collections::HashMap, ops::Range};

/// No column is wider than this. Enter shows a whole row.
const WIDEST: usize = 40;
const BAR: &str = " │ ";

/// What a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Text,
    /// The name of a table. The numbers are places in `tables` and `rows`.
    Title(usize),
    /// The names of its columns.
    Head(usize),
    Row(usize, usize),
    /// Stands for rows that are left out. In a file, Enter shows more of them.
    More(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub columns: Vec<String>,
    /// All of its lines, and the one with the names of its columns.
    pub lines: Range<usize>,
    pub head: Option<usize>,
}
/// One version of a file, laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paper {
    pub text: String,
    pub colours: Colours,
    pub lines: Vec<Line>,
    pub tables: Vec<Place>,
    pub rows: Vec<Row>,
    /// Where each value of a row stands in its line.
    pub cells: Vec<Vec<Range<usize>>>,
    /// How many tables or sheets there are, and how many rows in each, as far as that is known.
    pub counts: Vec<Option<u64>>,
}

impl Paper {
    /// The place of a row in its table, for the edge of the window.
    pub fn number(&self, line: usize) -> Option<u64> {
        match self.lines.get(line)? {
            Line::Row(_, r) => self.rows.get(*r).map(|r| r.number).filter(|n| *n > 0),
            _ => None,
        }
    }
    pub fn highest(&self) -> u64 {
        self.rows.iter().map(|r| r.number).max().unwrap_or(0)
    }
    fn table_at(&self, line: usize) -> Option<&Place> {
        self.tables.iter().find(|t| t.lines.contains(&line))
    }
    /// The line with the names of the columns, if it is above a line that belongs to the same table.
    pub fn head_above(&self, line: usize) -> Option<usize> {
        self.table_at(line)?.head.filter(|h| *h < line)
    }
    /// Which row of which table a line is, in words.
    pub fn spot(&self, line: usize) -> Option<String> {
        let t = self.table_at(line)?;
        Some(match self.number(line) {
            Some(n) => format!("{}, row {}", t.name, thousands(n)),
            None => t.name.clone(),
        })
    }
    /// The line of a row, or else that of its table.
    pub fn find(&self, table: &str, number: Option<u64>) -> Option<usize> {
        let t = self.tables.iter().find(|t| t.name == table)?;
        let row = number.and_then(|n| t.lines.clone().find(|l| self.number(*l) == Some(n)));
        Some(row.unwrap_or(t.lines.start))
    }
    pub fn items(&self) -> Vec<Item> {
        let one = |t: &Place| Item::new(t.name.clone(), hexcomb_code::Kind::Table, t.lines.clone());
        self.tables.iter().map(one).collect()
    }
}

/// Two versions of a file, laid out next to each other.
#[derive(Clone, Debug, Default)]
pub struct Papers {
    pub old: Paper,
    pub new: Paper,
    pub changes: Vec<Change>,
    pub prints: Vec<Print>,
}

type Marks = Vec<Range<usize>>;
impl Papers {
    /// Where the values that differ stand in two versions of a row. `None` if these lines are something else.
    pub fn marks(&self, old: usize, new: usize) -> Option<(Marks, Marks)> {
        let row = |p: &'_ Paper, line: usize| match p.lines.get(line) {
            Some(Line::Row(t, r)) => Some((*t, *r)),
            _ => None,
        };
        let ((ta, ra), (tb, rb)) = (row(&self.old, old)?, row(&self.new, new)?);
        let (names, others) = (&self.old.tables.get(ta)?.columns, &self.new.tables.get(tb)?.columns);
        let (a, b) = (self.old.rows.get(ra)?, self.new.rows.get(rb)?);
        let (at, bt) = (self.old.cells.get(ra)?, self.new.cells.get(rb)?);
        let (mut x, mut y) = (vec![], vec![]);
        for (j, (cell, place)) in b.cells.iter().zip(bt).enumerate() {
            let i = others.get(j).and_then(|n| names.iter().position(|m| m.eq_ignore_ascii_case(n)));
            let Some((was, before)) = i.and_then(|i| Some((a.cells.get(i)?, at.get(i)?))) else {
                y.push(place.clone());
                continue;
            };
            if was != cell {
                x.push(before.clone());
                y.push(place.clone())
            }
        }
        Some((x, y))
    }
}

// ---- Writing --------------------------------------------------------------------------------------------------------------

type Spans = Vec<(Class, String)>;

#[derive(Default)]
struct Writer {
    paper: Paper,
    colours: Vec<Box<[(u16, Class)]>>,
}
impl Writer {
    fn put(&mut self, what: Line, spans: &Spans) {
        let mut line: Vec<(u16, Class)> = vec![];
        for (class, t) in spans {
            self.paper.text.push_str(t);
            let mut n = t.len();
            while n > 0 {
                let k = n.min(u16::MAX as usize);
                line.push((k as u16, *class));
                n -= k
            }
        }
        self.paper.text.push('\n');
        self.paper.lines.push(what);
        self.colours.push(line.into())
    }
    fn here(&self) -> usize {
        self.paper.lines.len()
    }
    /// Starts a table and returns its number.
    fn open(&mut self, name: &str, columns: &[String]) -> usize {
        let at = self.here();
        self.paper.tables.push(Place { name: name.into(), columns: columns.to_vec(), lines: at..at, head: None });
        self.paper.tables.len() - 1
    }
    fn close(&mut self) {
        let end = self.here();
        if let Some(t) = self.paper.tables.last_mut() {
            t.lines.end = end
        }
    }
    fn head(&mut self, table: usize, columns: &[String], widths: &[usize], more: usize) {
        self.paper.tables[table].head = Some(self.here());
        let mut spans = vec![];
        for (i, (c, w)) in columns.iter().zip(widths).enumerate() {
            if i > 0 {
                spans.push((Class::Comment, BAR.into()))
            }
            let t = cut(&one_line(c), 0, WIDEST);
            let pad = " ".repeat(if i + 1 < columns.len() { w.saturating_sub(width(&t)) } else { 0 });
            spans.push((Class::Property, t + &pad))
        }
        if more > 0 {
            spans.push((Class::Comment, format!("{BAR}{} more columns", thousands(more as u64))))
        }
        self.put(Line::Head(table), &spans)
    }
    fn row(&mut self, table: usize, row: &Row, looks: &[Look], widths: &[usize]) {
        let (mut spans, mut cells) = (vec![], vec![]);
        for (i, (l, w)) in looks.iter().zip(widths).enumerate() {
            if i > 0 {
                spans.push((Class::Comment, BAR.into()))
            }
            let pad = " ".repeat(w.saturating_sub(l.width()));
            if l.right {
                spans.push((Class::Plain, pad.clone()))
            }
            let from = spans.iter().map(|s: &(Class, String)| s.1.len()).sum();
            spans.push((l.class, l.value.clone()));
            if !l.formula.is_empty() {
                let gap = if l.value.is_empty() { "" } else { "  " };
                spans.push((Class::Comment, format!("{gap}{}", l.formula)))
            }
            cells.push(from..spans.iter().map(|s| s.1.len()).sum());
            if !l.right && i + 1 < looks.len() {
                spans.push((Class::Plain, pad))
            }
        }
        self.paper.rows.push(row.clone());
        self.paper.cells.push(cells);
        self.put(Line::Row(table, self.paper.rows.len() - 1), &spans)
    }
    fn finish(mut self) -> Paper {
        // The last line needs no line break, or there would be an empty one after it.
        self.paper.text.pop();
        self.paper.colours = Colours::new(self.colours);
        self.paper
    }
}

/// How one value looks in a table.
struct Look {
    value: String,
    formula: String,
    class: Class,
    right: bool,
}
impl Look {
    fn width(&self) -> usize {
        let gap = if self.value.is_empty() || self.formula.is_empty() { 0 } else { 2 };
        width(&self.value) + gap + width(&self.formula)
    }
}
/// `other` is the same cell in the other version. Whatever differs must be visible.
fn look(c: &Cell, other: Option<&Cell>) -> Look {
    let other = other.filter(|o| *o != c);
    let value = plain(c, other);
    let from = other.map_or(0, |o| first_difference(&value, &plain(o, Some(c))));
    let formula_from = other.map_or(0, |o| first_difference(&c.formula, &o.formula));
    let class = match c.is {
        Is::Text | Is::Empty => Class::Plain,
        Is::Number => Class::Number,
        Is::Null => Class::Constant,
        Is::Bytes => Class::Comment,
        Is::Other => Class::Type,
    };
    Look { value: cut(&value, from, WIDEST), formula: cut(&one_line(&c.formula), formula_from, WIDEST), class, right: c.is == Is::Number }
}
/// A value in one line, but not cut.
pub(crate) fn plain(c: &Cell, other: Option<&Cell>) -> String {
    let short = |c: &Cell| if c.is == Is::Number { short(&c.text) } else { one_line(&c.text) };
    let t = short(c);
    match other {
        Some(o) if short(o).trim() == t.trim() && o.formula == c.formula => match c.is {
            Is::Number => c.text.clone(),
            Is::Text => format!("\"{t}\""),
            Is::Bytes => format!("{t}, {:06x}", c.whole.unwrap_or_default().1 & 0xff_ffff),
            _ => t,
        },
        _ => t,
    }
}
/// Like SQLite and Excel, 15 digits of a number are enough. The rest is noise from calculating.
fn short(n: &str) -> String {
    if n.len() < 17 || !n.contains('.') {
        return n.into();
    }
    let Ok(f) = n.parse::<f64>().and_then(|f| format!("{f:.14e}").parse::<f64>()) else { return n.into() };
    format!("{f:?}")
}
fn one_line(t: &str) -> String {
    if !t.contains(['\n', '\r', '\t']) {
        return t.into();
    }
    t.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎").replace('\t', " ")
}
fn first_difference(a: &str, b: &str) -> usize {
    a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map_or(a.len().min(b.len()), |((i, _), _)| i)
}
/// Cuts a text to a width, so that what stands at the byte `from` can be seen.
fn cut(t: &str, from: usize, wide: usize) -> String {
    if width(t) <= wide {
        return t.into();
    }
    let from = t.floor_char_boundary(from.min(t.len()));
    let before = width(&t[..from]);
    let (start, sign) = if before + 6 < wide { (0, "") } else { (byte_at(t, before.saturating_sub(8)), "…") };
    let rest = &t[start..];
    let room = wide - sign.len().min(1);
    if width(rest) <= room { format!("{sign}{rest}") } else { format!("{sign}{}…", &rest[..byte_at(rest, room - 1)]) }
}
/// A number with a comma between thousands.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let first = (s.len() - 1) % 3 + 1;
    s.char_indices().fold(String::new(), |mut out, (i, c)| {
        if i >= first && (i - first).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c);
        out
    })
}
pub fn rows_of(n: u64) -> String {
    format!("{} {}", thousands(n), if n == 1 { "row" } else { "rows" })
}
fn say(c: &Count) -> String {
    let all = [(c.new, "new"), (c.gone, "gone"), (c.changed, "changed")];
    all.iter().filter(|x| x.0 > 0).map(|(n, what)| format!("{} {what}", thousands(*n))).collect::<Vec<_>>().join(", ")
}

/// Everything in a file, as far as it was read.
pub fn book(b: &Book, kind: Kind) -> Paper {
    let mut w = Writer::default();
    for n in &b.notes {
        w.put(Line::Text, &vec![(Class::Comment, one_line(n))])
    }
    if !b.notes.is_empty() {
        w.put(Line::Text, &vec![])
    }
    if b.tables.is_empty() {
        let what = if kind == Kind::Database { "There are no tables in this database." } else { "There are no sheets in this file." };
        w.put(Line::Text, &vec![(Class::Comment, what.into())])
    }
    for (i, t) in b.tables.iter().enumerate() {
        if i > 0 {
            w.put(Line::Text, &vec![])
        }
        let k = w.open(&t.name, &t.columns);
        let count = t.count.map_or(String::new(), |n| format!("  {}", rows_of(n)));
        w.put(Line::Title(k), &vec![(Class::Heading, one_line(&t.name)), (Class::Comment, count)]);
        w.paper.counts.push(t.count);
        if let Some(e) = &t.trouble {
            w.put(Line::Text, &vec![(Class::Comment, one_line(e))])
        } else if !t.rows.is_empty() || kind == Kind::Database {
            let looks: Vec<Vec<Look>> = t.rows.iter().map(|r| r.cells.iter().map(|c| look(c, None)).collect()).collect();
            let widths = widths(&t.columns, &looks);
            w.head(k, &t.columns, &widths, t.more_columns);
            for (j, (r, l)) in t.rows.iter().zip(&looks).enumerate() {
                if t.gap == Some(j) {
                    let hidden = t.count.map(|n| n.saturating_sub(t.rows.len() as u64));
                    let what = hidden
                        .map_or("More rows".into(), |n| if n == 1 { "1 more row".into() } else { format!("{} more rows", thousands(n)) });
                    w.put(Line::More(k), &vec![(Class::Comment, format!("⋯ {what}. Enter shows more"))])
                }
                w.row(k, r, l, &widths)
            }
        }
        w.close()
    }
    for t in &b.texts {
        w.put(Line::Text, &vec![]);
        w.open(&t.name, &[]);
        w.paper.counts.push(None);
        let k = w.paper.tables.len() - 1;
        w.put(Line::Title(k), &vec![(Class::Heading, one_line(&t.name))]);
        t.text.lines().for_each(|l| w.put(Line::Text, &vec![(Class::Plain, l.into())]));
        w.close()
    }
    w.finish()
}
fn widths(columns: &[String], rows: &[Vec<Look>]) -> Vec<usize> {
    let one = |(i, c): (usize, &String)| {
        let head = width(&one_line(c)).min(WIDEST);
        rows.iter().filter_map(|r| r.get(i)).map(Look::width).max().unwrap_or(0).max(head)
    };
    columns.iter().enumerate().map(one).collect()
}

// ---- Comparing --------------------------------------------------------------------------------------------------------------

struct Pair {
    path: String,
    old: Writer,
    new: Writer,
    changes: Vec<Change>,
    prints: Vec<Print>,
    /// How often the same change was there already. Two that look the same must not count as one.
    seen: HashMap<Vec<u8>, u32>,
}
impl Pair {
    fn both(&mut self, spans: Spans) {
        self.old.put(Line::Text, &spans);
        self.new.put(Line::Text, &spans)
    }
    /// Whatever `write` puts on either side is one change. `what` tells it from others.
    fn change(&mut self, what: &[&[u8]], write: impl FnOnce(&mut Self)) {
        let (a, b) = (self.old.here(), self.new.here());
        write(self);
        self.changes.push(Change { old: a..self.old.here(), new: b..self.new.here() });
        let all: Vec<u8> = what.iter().flat_map(|w| (w.len() as u64).to_le_bytes().into_iter().chain(w.iter().copied())).collect();
        let n = self.seen.entry(all.clone()).or_default();
        *n += 1;
        self.prints.push(Print::of(&self.path, &[&all, &n.to_le_bytes()]))
    }
}
/// The content of some rows, exactly. What they look like depends on the rows around them.
fn exact(rows: &[Row]) -> Vec<u8> {
    let mut out = vec![];
    for r in rows {
        out.extend((r.cells.len() as u64).to_le_bytes());
        for c in &r.cells {
            out.push(c.is as u8);
            for t in [&c.text, &c.formula] {
                out.extend((t.len() as u64).to_le_bytes());
                out.extend(t.as_bytes())
            }
            let (size, print) = c.whole.unwrap_or_default();
            out.extend(size.to_le_bytes());
            out.extend(print.to_le_bytes())
        }
    }
    out
}

/// Lays out what differs. `None` if nothing does.
pub fn difference(path: &str, d: &Difference) -> Papers {
    let mut p =
        Pair { path: path.into(), old: Writer::default(), new: Writer::default(), changes: vec![], prints: vec![], seen: HashMap::new() };
    for n in &d.notes {
        p.both(vec![(Class::Comment, one_line(n))])
    }
    let mut first = d.notes.is_empty();
    let mut space = |p: &mut Pair| {
        if !std::mem::take(&mut first) {
            p.both(vec![])
        }
    };
    for (name, old, new) in &d.texts {
        space(&mut p);
        texts(&mut p, name, old, new)
    }
    for t in &d.tables {
        space(&mut p);
        table(&mut p, t)
    }
    if !d.same.is_empty() && !p.changes.is_empty() {
        space(&mut p);
        p.both(vec![(Class::Comment, format!("Nothing changed in {}", d.same.iter().map(|s| one_line(s)).collect::<Vec<_>>().join(", ")))])
    }
    Papers { old: p.old.finish(), new: p.new.finish(), changes: p.changes, prints: p.prints }
}

fn texts(p: &mut Pair, name: &str, old: &str, new: &str) {
    let title = |more: &str| vec![(Class::Heading, one_line(name)), (Class::Comment, more.into())];
    let line = |t: &str| vec![(Class::Plain, t.to_string())];
    p.old.open(name, &[]);
    p.new.open(name, &[]);
    if old.is_empty() || new.is_empty() {
        p.change(&[name.as_bytes(), old.as_bytes(), new.as_bytes()], |p| {
            let (w, t, more) = if old.is_empty() { (&mut p.new, new, "  new") } else { (&mut p.old, old, "  gone") };
            w.put(Line::Text, &title(more));
            t.lines().for_each(|l| w.put(Line::Text, &line(l)))
        });
    } else {
        p.both(title(""));
        let (a, b) = (Text::new(format!("{old}\n")), Text::new(format!("{new}\n")));
        let mut at = 0;
        let changes = hexcomb_diff::changes(&a, &b);
        for c in &changes {
            (at..c.old.start).for_each(|i| p.both(line(a.line(i))));
            p.change(&[name.as_bytes(), a.slice(c.old.clone()).as_bytes(), b.slice(c.new.clone()).as_bytes()], |p| {
                c.old.clone().for_each(|i| p.old.put(Line::Text, &line(a.line(i))));
                c.new.clone().for_each(|i| p.new.put(Line::Text, &line(b.line(i))))
            });
            at = c.old.end
        }
        (at..a.lines()).for_each(|i| p.both(line(a.line(i))))
    }
    p.old.close();
    p.new.close()
}

fn table(p: &mut Pair, t: &Changed) {
    let empty = vec![];
    let (a, b) = (t.old.as_ref().unwrap_or(&empty), t.new.as_ref().unwrap_or(&empty));
    let same_name = |x: &String, y: &String| x.eq_ignore_ascii_case(y);
    let to_new: Vec<Option<usize>> = a.iter().map(|x| b.iter().position(|y| same_name(x, y))).collect();
    let to_old: Vec<Option<usize>> = b.iter().map(|y| a.iter().position(|x| same_name(x, y))).collect();
    // First how every value looks, then how wide the columns have to be, then the lines.
    let see = |r: &Row, other: Option<&Row>, to: &[Option<usize>]| -> Vec<Look> {
        let one = |(i, c): (usize, &Cell)| look(c, other.and_then(|o| o.cells.get((*to.get(i)?)?)));
        r.cells.iter().enumerate().map(one).collect()
    };
    let (mut old, mut new) = (vec![], vec![]);
    for part in &t.parts {
        match part {
            Part::Skip(_) => {}
            Part::Same(all) => {
                for (x, y) in all {
                    old.push(see(x, None, &to_new));
                    new.push(see(y, None, &to_old))
                }
            }
            Part::Changed { old: x, new: y } => {
                let pairs = x.len() == y.len();
                old.extend(x.iter().enumerate().map(|(i, r)| see(r, y.get(i).filter(|_| pairs), &to_new)));
                new.extend(y.iter().enumerate().map(|(i, r)| see(r, x.get(i).filter(|_| pairs), &to_old)))
            }
        }
    }
    let (mut wa, mut wb) = (widths(a, &old), widths(b, &new));
    for (i, j) in to_new.iter().enumerate().filter_map(|(i, j)| Some((i, (*j)?))) {
        let w = wa[i].max(wb[j]);
        (wa[i], wb[j]) = (w, w)
    }
    let (mut old, mut new) = (old.into_iter(), new.into_iter());
    let (ka, kb) = (p.old.open(&t.name, a), p.new.open(&t.name, b));
    let title = |what: String| vec![(Class::Heading, one_line(&t.name)), (Class::Comment, format!("  {what}"))];
    let name = t.name.as_bytes();
    if let (None, _) | (_, None) = (&t.old, &t.new) {
        // All of it came or went, so all of it is one change.
        let rows: Vec<Row> = t
            .parts
            .iter()
            .flat_map(|p| match p {
                Part::Changed { old, new } => old.iter().chain(new).cloned().collect(),
                _ => vec![],
            })
            .collect();
        let (is_new, hidden) = (t.old.is_none(), t.left_out.map_or(0, |l| l.0.all()));
        let print = t.left_out.map_or(0, |l| l.1);
        p.change(
            &[name, &[u8::from(is_new)], a.join("\0").as_bytes(), b.join("\0").as_bytes(), &exact(&rows), &print.to_le_bytes()],
            |p| {
                let (w, k, columns, widths, looks) =
                    if is_new { (&mut p.new, kb, b, &wb, &mut new) } else { (&mut p.old, ka, a, &wa, &mut old) };
                w.put(Line::Title(k), &title(format!("{}, {}", if is_new { "new" } else { "gone" }, rows_of(t.count.all()))));
                w.head(k, columns, widths, 0);
                rows.iter().zip(looks).for_each(|(r, l)| w.row(k, r, &l, widths));
                if hidden > 0 {
                    w.put(Line::More(k), &vec![(Class::Comment, format!("⋯ {} more", rows_of(hidden)))])
                }
            },
        );
        p.old.close();
        return p.new.close();
    }
    let counts = say(&t.count);
    let what = if counts.is_empty() { String::new() } else { format!("rows: {counts}") };
    p.old.put(Line::Title(ka), &title(what.clone()));
    p.new.put(Line::Title(kb), &title(what));
    if let Some(e) = &t.trouble {
        p.change(&[name, e.as_bytes()], |p| p.new.put(Line::Text, &vec![(Class::Comment, one_line(e))]))
    }
    if a == b {
        if !a.is_empty() {
            p.old.head(ka, a, &wa, 0);
            p.new.head(kb, b, &wb, 0)
        }
    } else {
        p.change(&[name, b"columns", a.join("\0").as_bytes(), b.join("\0").as_bytes()], |p| {
            p.old.head(ka, a, &wa, 0);
            p.new.head(kb, b, &wb, 0)
        })
    }
    for part in &t.parts {
        match part {
            Part::Skip(n) => {
                let l = vec![(Class::Comment, format!("⋯ {} without changes", rows_of(*n)))];
                p.old.put(Line::More(ka), &l);
                p.new.put(Line::More(kb), &l)
            }
            Part::Same(all) => {
                for (x, y) in all {
                    p.old.row(ka, x, &old.next().unwrap_or_default(), &wa);
                    p.new.row(kb, y, &new.next().unwrap_or_default(), &wb)
                }
            }
            Part::Changed { old: x, new: y } => p.change(&[name, &exact(x), &exact(y)], |p| {
                x.iter().zip(&mut old).for_each(|(r, l)| p.old.row(ka, r, &l, &wa));
                y.iter().zip(&mut new).for_each(|(r, l)| p.new.row(kb, r, &l, &wb))
            }),
        }
    }
    if let Some((c, print)) = &t.left_out {
        let l = format!("⋯ {} more that differ, too many to show: {}", rows_of(c.all()), say(c));
        p.change(&[name, b"left out", &print.to_le_bytes()], |p| p.new.put(Line::More(kb), &vec![(Class::Comment, l)]))
    }
    p.old.close();
    p.new.close()
}
