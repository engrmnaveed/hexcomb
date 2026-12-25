//! Excel files, old and new.
use crate::{
    fold::{Fold, by_order, cut, print_of},
    limit::Limit,
};
use calamine::{
    Data, DataRef, ExcelDateTime, Reader, SheetType, SheetVisible, Xls, XlsOptions, Xlsb, Xlsx, XlsxError, open_workbook_from_rs,
    vba::VbaProject,
};
use hexcomb_tables::{Book, Cell, Changed, Difference, Is, Passage, Row, Table};
use std::{
    collections::HashMap,
    fmt::Display,
    io::{Read, Seek},
    rc::Rc,
};

pub trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

/// The most cells of one file. More would need too much memory.
const MOST: usize = 5_000_000;
/// The most columns that are shown.
const WIDEST: u32 = 200;

struct Sheet {
    name: String,
    /// Rows and columns count from 0 here. Those without anything in them are left out.
    rows: Vec<Line>,
}
type Line = (u32, Vec<Raw>);
/// A cell with as little as possible around it, because there can be millions.
struct Raw {
    column: u32,
    value: Value,
    formula: Option<Box<Box<str>>>,
}
enum Value {
    Empty,
    Number(f64),
    /// Cells with the same text share it, as they do in the file.
    Text(Rc<str>),
    Other(Box<str>),
}
impl Raw {
    fn cell(&self) -> Cell {
        let (is, text) = match &self.value {
            Value::Empty => (Is::Empty, String::new()),
            Value::Number(f) => (Is::Number, number(*f)),
            Value::Text(t) => (Is::Text, t.to_string()),
            Value::Other(t) => (Is::Other, t.to_string()),
        };
        Cell { is, text, formula: self.formula.as_ref().map_or(String::new(), |f| f.to_string()), whole: None }
    }
}
pub struct Workbook {
    sheets: Vec<Sheet>,
    macros: Vec<Passage>,
    hidden: Vec<String>,
}

/// Something went wrong, in words for people.
fn sorry(e: impl Display) -> String {
    let e = e.to_string();
    if e.contains("password protected") {
        return "It is protected with a password, so nobody can look inside without it".into();
    }
    format!("This spreadsheet can't be read: {e}")
}

/// Reads a whole file. Spreadsheets can't be read in parts.
pub fn open(mut from: Box<dyn Source>) -> Result<Workbook, String> {
    let mut start = [0; 4];
    from.read_exact(&mut start).and_then(|()| from.rewind()).map_err(sorry)?;
    if start == *b"PK\x03\x04" {
        let mut from = from;
        match open_workbook_from_rs::<Xlsx<_>, _>(&mut from) {
            Ok(b) => return all(b, xlsx),
            // The kind that Excel calls binary has the same start, but other files inside.
            Err(e) => {
                from.rewind().map_err(sorry)?;
                return match open_workbook_from_rs::<Xlsb<_>, _>(from) {
                    Ok(b) => all(b, xlsb),
                    Err(_) => Err(sorry(e)),
                };
            }
        }
    }
    let mut options = XlsOptions::default();
    options.max_cells = MOST;
    match Xls::new_with_options(&mut from, options) {
        Ok(b) => all(b, xls),
        Err(e) => {
            from.rewind().map_err(sorry)?;
            Err(match open_workbook_from_rs::<Xlsx<_>, _>(from) {
                Err(e @ XlsxError::Password) => sorry(e),
                _ => sorry(e),
            })
        }
    }
}

fn all<RS: Read + Seek, R: Reader<RS>>(mut b: R, read: impl Fn(&mut R, &str, Put) -> Result<(), String>) -> Result<Workbook, String>
where
    R::Error: Display,
{
    let known: Vec<calamine::Sheet> = b.sheets_metadata().to_vec();
    let mut w = Workbook { sheets: vec![], macros: vec![], hidden: vec![] };
    let mut left = MOST;
    for s in known.into_iter().filter(|s| matches!(s.typ, SheetType::WorkSheet | SheetType::MacroSheet)) {
        let mut rows: Vec<Line> = vec![];
        let mut texts: HashMap<usize, Rc<str>> = HashMap::new();
        read(&mut b, &s.name, &mut |(row, column), v, formula| {
            let value = match v {
                DataRef::Empty => Value::Empty,
                DataRef::Int(i) => Value::Number(*i as f64),
                DataRef::Float(f) => Value::Number(*f),
                DataRef::String(s) => Value::Text(s.as_str().into()),
                // The place of a shared text is as good as the text itself.
                DataRef::SharedString(s) => Value::Text(texts.entry(s.as_ptr() as usize).or_insert_with(|| (*s).into()).clone()),
                DataRef::Bool(b) => Value::Other(if *b { "TRUE" } else { "FALSE" }.into()),
                DataRef::DateTime(d) => Value::Other(date(d).into()),
                DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => Value::Other(s.as_str().into()),
                DataRef::Error(e) => Value::Other(e.to_string().into()),
            };
            let formula = formula.filter(|f| !f.is_empty()).map(|f| Box::new(format!("={}", f.trim_start_matches('=')).into_boxed_str()));
            if matches!(value, Value::Empty) && formula.is_none() {
                return Ok(());
            }
            left = left.checked_sub(1).ok_or("This spreadsheet is too large to show")?;
            let raw = Raw { column, value, formula };
            match rows.last_mut() {
                Some((r, cells)) if *r == row => cells.push(raw),
                _ => rows.push((row, vec![raw])),
            }
            Ok(())
        })?;
        // Programs other than Excel don't always write them in order.
        rows.sort_by_key(|r| r.0);
        if s.visible != SheetVisible::Visible {
            w.hidden.push(s.name.clone())
        }
        w.sheets.push(Sheet { name: s.name, rows })
    }
    if let Ok(Some(v)) = b.vba_project() {
        w.macros = macros(&v)
    }
    Ok(w)
}

fn macros(v: &VbaProject) -> Vec<Passage> {
    let mut all: Vec<Passage> = v
        .get_module_names()
        .into_iter()
        .filter_map(|n| {
            // Every module starts with a few lines that Excel never shows.
            let text: Vec<String> =
                v.get_module(n).ok()?.lines().filter(|l| !l.starts_with("Attribute ")).map(|l| l.trim_end().to_string()).collect();
            let text = text.join("\n").trim_end().to_string();
            (!text.is_empty()).then(|| Passage { name: format!("Macros in {n}"), text })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

type Put<'a> = &'a mut dyn FnMut((u32, u32), &DataRef, Option<String>) -> Result<(), String>;

fn xlsx<RS: Read + Seek>(b: &mut Xlsx<RS>, name: &str, put: Put) -> Result<(), String> {
    let mut r = b.worksheet_cells_reader(name).map_err(sorry)?;
    while let Some(c) = r.next_cell_with_formula().map_err(sorry)? {
        put(c.pos, &c.value, c.formula)?
    }
    Ok(())
}
fn xlsb<RS: Read + Seek>(b: &mut Xlsb<RS>, name: &str, put: Put) -> Result<(), String> {
    let all = b.worksheet_cells_reader(name).map_err(sorry)?.formulas().map_err(sorry)?;
    let mut formulas: HashMap<(u32, u32), String> = all.into_iter().map(|c| (c.get_position(), c.get_value().clone())).collect();
    let mut r = b.worksheet_cells_reader(name).map_err(sorry)?;
    while let Some(c) = r.next_cell().map_err(sorry)? {
        put(c.get_position(), c.get_value(), formulas.remove(&c.get_position()))?
    }
    Ok(())
}
fn xls<RS: Read + Seek>(b: &mut Xls<RS>, name: &str, put: Put) -> Result<(), String> {
    let (values, formulas) = (b.worksheet_range(name).map_err(sorry)?, b.worksheet_formula(name).map_err(sorry)?);
    let (row, column) = values.start().unwrap_or_default();
    for (r, cells) in values.rows().enumerate() {
        for (c, v) in cells.iter().enumerate() {
            let at = (row + r as u32, column + c as u32);
            put(at, &borrowed(v), formulas.get_value(at).cloned())?
        }
    }
    Ok(())
}

fn borrowed(v: &Data) -> DataRef<'_> {
    match v {
        Data::Int(i) => DataRef::Int(*i),
        Data::Float(f) => DataRef::Float(*f),
        Data::String(s) => DataRef::SharedString(s),
        Data::Bool(b) => DataRef::Bool(*b),
        Data::DateTime(d) => DataRef::DateTime(*d),
        Data::DateTimeIso(s) => DataRef::DateTimeIso(s.clone()),
        Data::DurationIso(s) => DataRef::DurationIso(s.clone()),
        Data::Error(e) => DataRef::Error(e.clone()),
        Data::Empty => DataRef::Empty,
    }
}
/// Excel shows 15 digits at most. The rest is noise from calculating.
fn number(f: f64) -> String {
    if f == f.trunc() && f.abs() < 1e15 {
        return format!("{f:.0}");
    }
    let short: f64 = format!("{f:.14e}").parse().unwrap_or(f);
    if short != 0.0 && !(1e-5..1e15).contains(&short.abs()) { format!("{short:e}") } else { short.to_string() }
}

fn date(d: &ExcelDateTime) -> String {
    let value = d.as_f64();
    if d.is_duration() {
        let s = (value * 86400.0).round() as i64;
        let sign = if s < 0 { "-" } else { "" };
        let s = s.abs();
        return format!("{sign}{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    }
    let (y, m, day, h, min, s, _) = d.to_ymd_hms_milli();
    let time = if s > 0 { format!("{h:02}:{min:02}:{s:02}") } else { format!("{h:02}:{min:02}") };
    if (0.0..1.0).contains(&value) {
        return time;
    }
    let date = format!("{y:04}-{m:02}-{day:02}");
    if (h, min, s) == (0, 0, 0) { date } else { format!("{date} {time}") }
}

/// The name that Excel gives to a column.
fn letters(mut n: u32) -> String {
    let mut out = vec![];
    loop {
        out.push(b'A' + (n % 26) as u8);
        match (n / 26).checked_sub(1) {
            Some(rest) => n = rest,
            None => break,
        }
    }
    out.iter().rev().map(|b| *b as char).collect()
}

/// A formula with its references counted from its own cell. After a row is deleted, Excel rewrites the formulas in all rows below.
/// Seen like this, they are still the same.
fn relative(formula: &str, row: u32, column: u32) -> String {
    let b = formula.as_bytes();
    let (mut out, mut i, mut quote) = (String::with_capacity(b.len()), 0, None);
    let part_of_name = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.') || c >= 128;
    while i < b.len() {
        let c = b[i];
        if quote.is_some() || matches!(c, b'"' | b'\'') {
            quote = if quote == Some(c) { None } else { quote.or(Some(c)) }
        } else if (c.is_ascii_uppercase() || c == b'$') && (i == 0 || !part_of_name(b[i - 1]) && b[i - 1] != b'$') {
            let count = |from: usize, is: fn(&u8) -> bool| b[from..].iter().take_while(|c| is(c)).count();
            let (fixed, at) = (c == b'$', i + usize::from(c == b'$'));
            let digits = at + count(at, u8::is_ascii_uppercase);
            let fixed_row = b.get(digits) == Some(&b'$');
            let from = digits + usize::from(fixed_row);
            let end = from + count(from, u8::is_ascii_digit);
            let whole = (1..=3).contains(&(digits - at)) && end > from && !b.get(end).is_some_and(|c| part_of_name(*c) || *c == b'(');
            if let (true, Ok(r)) = (whole, formula[from..end].parse::<i64>()) {
                let n = b[at..digits].iter().fold(0i64, |n, c| n * 26 + (c - b'A') as i64 + 1);
                let one = |fixed: bool, n: i64, here: u32| if fixed { n.to_string() } else { format!("[{}]", n - here as i64 - 1) };
                out.push_str(&format!("R{}C{}", one(fixed_row, r, row), one(fixed, n, column)));
                i = end;
                continue;
            }
        }
        // Whatever this is, it stays, with all the bytes of its character.
        let n = formula[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&formula[i..i + n]);
        i += n
    }
    out
}

/// The first and last column in use.
fn reach<'a>(all: impl IntoIterator<Item = &'a Sheet>) -> (u32, u32) {
    let (mut from, mut to) = (u32::MAX, 0);
    for (_, cells) in all.into_iter().flat_map(|s| &s.rows) {
        for c in cells {
            (from, to) = (from.min(c.column), to.max(c.column))
        }
    }
    if from > to { (0, 0) } else { (from, to) }
}
fn columns((from, to): (u32, u32)) -> (Vec<String>, usize) {
    let last = to.min(from.saturating_add(WIDEST - 1));
    ((from..=last).map(letters).collect(), (to - last) as usize)
}
fn row((n, cells): &Line, from: u32, width: usize) -> Row {
    let mut out = vec![Cell { is: Is::Empty, ..Cell::default() }; width];
    let mut rest = vec![];
    for c in cells {
        match out.get_mut((c.column - from) as usize) {
            Some(place) => *place = c.cell(),
            None => rest.push(c.cell()),
        }
    }
    // What is too far to the right to be shown must still count as a difference.
    if !rest.is_empty()
        && let Some(last) = out.last_mut()
    {
        last.whole = Some((rest.len() as u64, print_of(&Row { number: 0, cells: rest })))
    }
    Row { number: *n as u64 + 1, cells: out }
}

fn print(mut r: Row, from: u32) -> u64 {
    let row = r.number as u32 - 1;
    r.cells.iter_mut().zip(from..).for_each(|(c, column)| c.formula = relative(&c.formula, row, column));
    print_of(&r)
}

fn notes(b: &Workbook) -> Vec<String> {
    if b.hidden.is_empty() { vec![] } else { vec![format!("Hidden in Excel: {}", b.hidden.join(", "))] }
}

pub fn look(b: Workbook, more: &[(String, usize)]) -> Book {
    let mut limit = Limit::new(b.sheets.len());
    let mut book = Book { notes: notes(&b), texts: b.macros, ..Book::default() };
    for s in b.sheets {
        let reach = reach([&s]);
        let (columns, more_columns) = columns(reach);
        let all = s.rows.len();
        let (first, last) = limit.of(&s.name, columns.len(), more);
        let gap = (all > first + last).then_some(first);
        let mut rows = vec![];
        for (_, r) in s.rows.iter().enumerate().filter(|(i, _)| gap.is_none() || *i < first || *i >= all - last) {
            let mut r = row(r, reach.0, columns.len());
            r.cells.iter_mut().for_each(|c| cut(c, 0));
            rows.push(r)
        }
        limit.used(&rows);
        book.tables.push(Table { name: s.name, columns, more_columns, rows, count: Some(all as u64), gap, trouble: None })
    }
    book
}

pub fn compare(old: Option<Workbook>, new: Option<Workbook>) -> Difference {
    let empty = || Workbook { sheets: vec![], macros: vec![], hidden: vec![] };
    let (mut old, new) = (old.unwrap_or_else(empty), new.unwrap_or_else(empty));
    let mut d = Difference::default();
    if old.hidden != new.hidden {
        d.notes = notes(&new)
    }
    d.texts = passages(old.macros, new.macros);
    let mut pairs: Vec<(Option<Sheet>, Option<Sheet>)> = vec![];
    for s in new.sheets {
        let was = old.sheets.iter().position(|o| o.name == s.name).map(|i| old.sheets.remove(i));
        pairs.push((was, Some(s)))
    }
    pairs.extend(old.sheets.into_iter().map(|s| (Some(s), None)));
    for (a, b) in pairs {
        let reach = reach(a.iter().chain(&b));
        let (columns, _) = columns(reach);
        let name = a.as_ref().or(b.as_ref()).map_or(String::new(), |s| s.name.clone());
        let mut c = Changed { name, ..Changed::default() };
        (c.old, c.new) = (a.as_ref().map(|_| columns.clone()), b.as_ref().map(|_| columns.clone()));
        let there = a.is_some() && b.is_some();
        let [a, b] = [a, b].map(|s| s.map_or(vec![], |s| s.rows));
        let rows = |all: &'_ [Line]| -> Vec<u64> { all.iter().map(|r| print(row(r, reach.0, columns.len()), reach.0)).collect() };
        let prints = [rows(&a), rows(&b)];
        let mut fold = Fold::default();
        let (mut x, mut y) = (a.iter().map(|r| row(r, reach.0, columns.len())), b.iter().map(|r| row(r, reach.0, columns.len())));
        by_order(prints, &mut x, &mut y, &mut fold);
        fold.end(&mut c);
        if there && c.count.all() == 0 { d.same.push(c.name) } else { d.tables.push(c) }
    }
    d
}

/// The texts that differ, with those that are only on one side.
pub fn passages(old: Vec<Passage>, new: Vec<Passage>) -> Vec<(String, String, String)> {
    let mut old = old;
    let mut out = vec![];
    for n in new {
        let was = old.iter().position(|o| o.name == n.name).map(|i| old.remove(i).text).unwrap_or_default();
        if was != n.text {
            out.push((n.name, was, n.text))
        }
    }
    out.extend(old.into_iter().map(|o| (o.name, o.text, String::new())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_have_the_names_that_excel_gives_them() {
        assert_eq!([0, 25, 26, 51, 52, 701, 702, 16383].map(letters), ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA", "XFD"]);
        assert_eq!(columns((2, 4)), (vec!["C".into(), "D".into(), "E".into()], 0));
        assert_eq!(columns((1, 300)).1, 100);
    }

    #[test]
    fn formulas_stay_the_same_when_they_move() {
        assert_eq!(relative("=B21*C21", 20, 3), relative("=B20*C20", 19, 3));
        assert_eq!(relative("=SUM($A$1:B2)+Rates!C3", 4, 2), "=SUM(R1C1:R[-3]C[-1])+Rates!R[-2]C[0]");
        for plain in ["=LOG10(2)&\"A1\"", "='A1 é'!x", "=TAXES2026+name_A1", "=A1B2", "=É1"] {
            assert_eq!(relative(plain, 0, 0), plain);
        }
        assert_ne!(relative("=B21*C21", 20, 3), relative("=B21*C20", 20, 3));
    }

    #[test]
    fn numbers_look_as_they_do_in_excel() {
        let all = [3.0, -0.5, 0.1 + 0.2, 1234567.891, 1e21, 0.000001, 0.0, 1e14];
        assert_eq!(all.map(number), ["3", "-0.5", "0.3", "1234567.891", "1e21", "1e-6", "0", "100000000000000"]);
    }
}
