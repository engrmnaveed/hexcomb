//! SQLite databases. They are opened so that SQLite never writes, never waits and never makes anyone else wait.
use crate::{
    fold::{Fold, by_order, cut, print_of},
    limit::Limit,
    workbook::passages,
};
use hexcomb_tables::{Book, Cell, Changed, Difference, Input, Is, Passage, Row, Table};
use rusqlite::{Connection, OpenFlags, config::DbConfig, types::ValueRef};
use std::{
    cmp::Ordering,
    collections::HashMap,
    fmt::Display,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Seek},
    path::Path,
    sync::mpsc::{RecvTimeoutError, channel},
    time::Duration,
};

/// The most columns that are shown.
const WIDEST: usize = 200;
/// Tables without a key are compared by their order. That needs a fingerprint of every row in memory.
const MOST_WITHOUT_KEY: usize = 3_000_000;
/// The newest changes may be in a second file. Reading both together needs all of it in memory.
const LARGEST_WITH_LOG: u64 = 400 << 20;
const LARGEST_LOG: u64 = 300 << 20;
/// All the memory that SQLite may use, in bytes. It doesn't ask Rust for its memory, so the limit in `main.rs` doesn't count that.
pub const FOR_SQLITE: usize = 768 << 20;

fn sorry(e: impl Display) -> String {
    format!("This database can't be read: {e}")
}

/// The address of a file, as SQLite wants it. “Immutable” means that SQLite writes nothing beside the file and locks nothing.
fn address(path: &str, windows: bool) -> String {
    let mut name = path.to_string();
    if windows {
        // Windows has a second way to write a full path, which SQLite doesn't know. Others start with the name of a computer.
        name = name.strip_prefix(r"\\?\UNC\").map(|p| format!(r"\\{p}")).unwrap_or(name.trim_start_matches(r"\\?\").into());
        name = name.replace('\\', "/");
        name.insert_str(0, if name.starts_with("//") { "//" } else { "/" })
    }
    format!("file:{}?immutable=1", name.replace('%', "%25").replace('?', "%3f").replace('#', "%23"))
}

/// Sets the limit for SQLite's memory. It counts for the whole program from then on.
pub fn limit_memory() -> Result<(), String> {
    let c = Connection::open_in_memory().map_err(sorry)?;
    c.query_row(&format!("pragma hard_heap_limit = {FOR_SQLITE}"), [], |_| Ok(())).map_err(sorry)
}

/// Opens the file itself, without the changes that SQLite keeps in a second file.
pub fn open(path: &str) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    careful(Connection::open_with_flags(address(path, cfg!(windows)), flags).map_err(sorry)?)
}
/// Opens a database that is only in memory.
pub fn from_bytes(from: impl Read, size: usize) -> Result<Connection, String> {
    // Bytes 18 and 19 say whether there is a second file. There is none here.
    let mut from = from;
    let mut start = [0; 20];
    from.read_exact(&mut start).map_err(sorry)?;
    (start[18], start[19]) = (1, 1);
    let mut c = Connection::open_in_memory().map_err(sorry)?;
    c.deserialize_read_exact("main", start.as_slice().chain(from), size, true).map_err(sorry)?;
    careful(c)
}
/// A database can bring its own code, in views, triggers and default values. None of it runs here.
fn careful(c: Connection) -> Result<Connection, String> {
    for (what, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
        (DbConfig::SQLITE_DBCONFIG_DQS_DML, false),
    ] {
        c.set_db_config(what, on).map_err(sorry)?;
    }
    c.execute_batch("pragma query_only = on; pragma cell_size_check = on; pragma temp_store = memory;").map_err(sorry)?;
    Ok(c)
}

fn log_of(path: &str) -> Option<(String, String)> {
    let log = format!("{path}-wal");
    // An empty one has only its first 32 bytes.
    let name = fs::metadata(&log).is_ok_and(|m| m.len() > 32).then(|| Path::new(&log).file_name())??.to_string_lossy().into_owned();
    Some((log, name))
}
/// What to say if a file doesn't have the newest changes. Git knows nothing about the second file, so a comparison leaves it out.
pub fn newer(i: &Input) -> Option<String> {
    let Input::File(path) = i else { return None };
    log_of(path).map(|(_, name)| format!("{name} has newer changes, which aren't part of this file yet"))
}

/// Opens a database with everything in it, even if a program is using it right now. The second result is what people should know.
pub fn open_live(path: &str) -> Result<(Connection, Option<String>), String> {
    let Some((log, name)) = log_of(path) else { return Ok((open(path)?, None)) };
    let size = |f: &str| fs::metadata(f).map(|m| m.len());
    if size(path).map_err(sorry)? > LARGEST_WITH_LOG || size(&log).is_ok_and(|n| n > LARGEST_LOG) {
        return Ok((open(path)?, Some(format!("The newest changes are still in {name}, and aren't shown here"))));
    }
    let all = with_log(Path::new(path), Path::new(&log), || {})?;
    let size = all.len();
    Ok((from_bytes(all.as_slice(), size)?, None))
}
/// The bytes of a database with the changes from its log, although another program may write to both at any moment. In a test,
/// `meanwhile` is that program.
fn with_log(path: &Path, log: &Path, meanwhile: impl Fn()) -> Result<Vec<u8>, String> {
    let state = || fs::metadata(path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    for _ in 0..5 {
        // The log comes first. If its changes go into the database in between, they are the same ones.
        let before = state();
        let changes = match fs::read(log) {
            // Only a log that isn't there has nothing in it. The last program that closes the database removes it.
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            r => r.map_err(sorry)?,
        };
        meanwhile();
        let mut all = fs::read(path).map_err(sorry)?;
        // If the log is still the same, nothing but its changes can have come into the database. Newer ones in the log do no harm as
        // long as nobody wrote into the database. An empty log says nothing, because it may have been filled and emptied meanwhile.
        let now = File::open(log);
        let same = |n: usize| now.as_ref().map_or(changes.is_empty(), |f| starts_with(f, &changes[..n.min(changes.len())], n));
        if !changes.is_empty() && same(usize::MAX) || same(32) && before.is_some() && state() == before {
            add_log(&mut all, &changes);
            return Ok(all);
        }
    }
    Err("Another program changes this database all the time. Try again in a moment".into())
}
/// Whether the first `n` bytes of a file are these, without having both in memory.
fn starts_with(mut f: &File, bytes: &[u8], n: usize) -> bool {
    if f.rewind().is_err() {
        return false;
    }
    let (mut f, mut rest) = (BufReader::with_capacity(1 << 16, f.take(n as u64)), bytes);
    loop {
        match f.fill_buf() {
            Ok([]) => return rest.is_empty(),
            Ok(b) if rest.starts_with(b) => {
                let n = b.len();
                rest = &rest[n..];
                f.consume(n)
            }
            _ => return false,
        }
    }
}

/// Puts the changes from a write-ahead log into a database, as SQLite does. https://sqlite.org/fileformat2.html#walformat
fn add_log(all: &mut Vec<u8>, log: &[u8]) {
    let big = |at: usize| log.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_be_bytes);
    let magic = big(0);
    let size = big(8) as usize;
    if magic & !1 != 0x377f_0682 || !size.is_power_of_two() || !(512..=65536).contains(&size) {
        return;
    }
    let word = |b: &[u8]| {
        let b = [b[0], b[1], b[2], b[3]];
        if magic & 1 == 1 { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
    };
    let sum = |mut s: (u32, u32), b: &[u8]| {
        for x in b.as_chunks::<8>().0 {
            s.0 = s.0.wrapping_add(word(&x[..4])).wrapping_add(s.1);
            s.1 = s.1.wrapping_add(word(&x[4..])).wrapping_add(s.0)
        }
        s
    };
    let mut s = sum((0, 0), &log[..24]);
    if s != (big(24), big(28)) {
        return;
    }
    // Pages count only once the change they belong to is complete.
    let (mut pages, mut waiting): (HashMap<usize, usize>, Vec<(usize, usize)>) = (HashMap::new(), vec![]);
    let (mut at, mut end) = (32, 0);
    while at + 24 + size <= log.len() {
        let data = at + 24;
        s = sum(sum(s, &log[at..at + 8]), &log[data..data + size]);
        if (big(at + 8), big(at + 12)) != (big(16), big(20)) || s != (big(at + 16), big(at + 20)) {
            break;
        }
        waiting.push((big(at) as usize, data));
        if big(at + 4) > 0 {
            end = big(at + 4) as usize;
            pages.extend(waiting.drain(..))
        }
        at = data + size
    }
    if end == 0 {
        return;
    }
    all.resize(end * size, 0);
    for (page, data) in pages {
        if (1..=end).contains(&page) {
            all[(page - 1) * size..page * size].copy_from_slice(&log[data..data + size])
        }
    }
}

// ---- What is in a database ------------------------------------------------------------------------------------------------

struct Shape {
    name: String,
    columns: Vec<Column>,
    /// What tells the rows apart. If the table has no key, this is what SQLite numbers its rows with.
    key: Vec<String>,
    own_key: bool,
    /// Why nobody can look inside, if so. The rest of the database may be fine.
    trouble: Option<String>,
}
struct Column {
    name: String,
    default: Option<String>,
}
fn quoted(n: &str) -> String {
    format!("\"{}\"", n.replace('"', "\"\""))
}
impl Shape {
    fn names(&self) -> Vec<String> {
        self.columns.iter().take(WIDEST).map(|c| c.name.clone()).collect()
    }
    /// Asks for rows: first the columns, then the key. `exact` sorts them by their bytes, which is the same in every database but can
    /// take long.
    fn query(&self, exact: bool, order: &str, limit: &str) -> String {
        let all: Vec<String> = self.columns.iter().take(WIDEST).map(|c| quoted(&c.name)).chain(self.key.iter().cloned()).collect();
        let by: Vec<String> = self.key.iter().map(|k| format!("{k}{}{order}", if exact { " collate binary" } else { "" })).collect();
        let by = if by.is_empty() { String::new() } else { format!(" order by {}", by.join(", ")) };
        format!("select {} from main.{}{by}{limit}", all.join(", "), quoted(&self.name))
    }
}

fn shapes(c: &Connection) -> rusqlite::Result<Vec<Shape>> {
    // Tables that others need for their own work are called shadows. Nobody wants to see those.
    let mut q = c.prepare(
        "select name, wr from pragma_table_list where schema = 'main' and type in ('table', 'virtual') and name not like 'sqlite\\_%' \
         escape '\\' order by name collate nocase",
    )?;
    let all: Vec<(String, bool)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let one = |(name, without_rowid): (String, bool)| {
        shape(c, name.clone(), without_rowid).unwrap_or_else(|e| Shape {
            name,
            columns: vec![],
            key: vec![],
            own_key: false,
            trouble: Some(e.to_string()),
        })
    };
    Ok(all.into_iter().map(one).collect())
}
fn shape(c: &Connection, name: String, without_rowid: bool) -> rusqlite::Result<Shape> {
    let mut q = c.prepare("select name, pk, dflt_value from pragma_table_xinfo(?) where hidden <> 1 order by cid")?;
    let (mut columns, mut key) = (vec![], vec![]);
    let mut rows = q.query([&name])?;
    while let Some(r) = rows.next()? {
        let (name, pk): (String, i64) = (r.get(0)?, r.get(1)?);
        if pk > 0 {
            key.push((pk, quoted(&name)))
        }
        columns.push(Column { name, default: r.get(2)? })
    }
    key.sort();
    let mut key: Vec<String> = key.into_iter().map(|k| k.1).collect();
    let own_key = !key.is_empty();
    if !own_key && !without_rowid {
        // A column with one of these names hides the real one.
        let free = |n: &&str| !columns.iter().any(|c| c.name.eq_ignore_ascii_case(n));
        key.extend(["rowid", "_rowid_", "oid"].iter().find(|n| free(n)).map(|n| n.to_string()))
    }
    Ok(Shape { name, columns, key, own_key, trouble: None })
}

/// Everything that says how the database is made, by name.
fn definitions(c: &Connection) -> rusqlite::Result<Vec<Passage>> {
    let mut q = c.prepare(
        "select type, name, sql from sqlite_schema where sql is not null and name not like 'sqlite\\_%' escape '\\' and name not in \
         (select name from pragma_table_list where type = 'shadow') order by tbl_name collate nocase, type <> 'table', type, name",
    )?;
    let one = |r: &rusqlite::Row| {
        let (what, name, sql): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        Ok(Passage { name: format!("Definition of the {what} {name}"), text: format!("{};", in_lines(&sql)) })
    };
    let mut all: Vec<Passage> = q.query_map([], one)?.collect::<rusqlite::Result<_>>()?;
    let version: i64 = c.query_row("select user_version from pragma_user_version", [], |r| r.get(0))?;
    if version != 0 {
        all.push(Passage { name: "Version".into(), text: format!("PRAGMA user_version = {version};") })
    }
    Ok(all)
}
/// Gives each part of a long definition a line of its own, if its author didn't.
fn in_lines(sql: &str) -> String {
    let sql = sql.trim();
    if sql.contains('\n') || sql.len() < 60 || !sql.get(..12).is_some_and(|s| s.eq_ignore_ascii_case("create table")) {
        return sql.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    }
    let (mut out, mut depth, mut inside, mut skip) = (String::new(), 0, None, false);
    for c in sql.chars() {
        if skip && c == ' ' {
            continue;
        }
        skip = false;
        match (inside, c) {
            (Some(end), _) => {
                if c == end {
                    inside = None
                }
            }
            (None, '\'' | '"' | '`') => inside = Some(c),
            (None, '[') => inside = Some(']'),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth -= 1;
                if depth == 0 {
                    out.push('\n')
                }
            }
            _ => {}
        }
        out.push(c);
        if inside.is_none() && depth == 1 && matches!(c, '(' | ',') {
            out.push_str("\n  ");
            skip = true
        }
    }
    out
}

fn cell(v: ValueRef) -> Cell {
    let (is, text) = match v {
        ValueRef::Null => (Is::Null, "null".to_string()),
        ValueRef::Integer(i) => (Is::Number, i.to_string()),
        ValueRef::Real(f) => (Is::Number, format!("{f:?}")),
        ValueRef::Text(t) => (Is::Text, String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => {
            let mut h = DefaultHasher::new();
            b.hash(&mut h);
            let text = format!("{} {}", spaced(b.len()), if b.len() == 1 { "byte" } else { "bytes" });
            return Cell { is: Is::Bytes, text, whole: Some((b.len() as u64, h.finish())), ..Cell::default() };
        }
    };
    Cell { is, text, ..Cell::default() }
}
/// A number with a comma between thousands.
fn spaced(n: usize) -> String {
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

/// Counts the rows of a table, unless that takes too long.
fn count(c: &Connection, t: &Shape, patience: Duration) -> Option<u64> {
    if patience.is_zero() {
        return None;
    }
    let (stop, (done, wait)) = (c.get_interrupt_handle(), channel::<()>());
    let clock = std::thread::spawn(move || {
        if wait.recv_timeout(patience) == Err(RecvTimeoutError::Timeout) {
            stop.interrupt()
        }
    });
    let n = c.query_row(&format!("select count(*) from main.{}", quoted(&t.name)), [], |r| r.get::<_, i64>(0)).ok();
    drop(done);
    let _ = clock.join();
    n.map(|n| n as u64)
}

pub fn look(c: &Connection, more: &[(String, usize)]) -> Result<Book, String> {
    let shapes = shapes(c).map_err(sorry)?;
    let mut limit = Limit::new(shapes.len());
    let mut b = Book::default();
    let all = definitions(c).map_err(sorry)?;
    if !all.is_empty() {
        let text = all.into_iter().map(|p| p.text).collect::<Vec<_>>().join("\n\n");
        b.texts.push(Passage { name: "Definitions".into(), text })
    }
    for t in shapes {
        let columns = t.names();
        let (first, last) = limit.of(&t.name, columns.len(), more);
        let more_columns = t.columns.len() - columns.len();
        let mut out = Table { name: t.name.clone(), columns, more_columns, ..Table::default() };
        match t.trouble.clone().map_or_else(
            || {
                // The table can have an order that only its own program knows.
                let r = some(c, &t, first, last, limit.patience(), false).or_else(|_| some(c, &t, first, last, limit.patience(), true));
                r.map_err(|e| e.to_string())
            },
            Err,
        ) {
            Ok((rows, count, gap)) => (out.rows, out.count, out.gap) = (rows, count, gap),
            Err(e) => out.trouble = Some(format!("This table can't be read: {e}")),
        }
        limit.used(&out.rows);
        b.tables.push(out)
    }
    Ok(b)
}
/// The first and the last rows of a table, how many there are in all, and where some are left out.
type Some3 = (Vec<Row>, Option<u64>, Option<usize>);
fn some(c: &Connection, t: &Shape, first: usize, last: usize, patience: Duration, exact: bool) -> rusqlite::Result<Some3> {
    let width = t.columns.len().min(WIDEST);
    let read = |sql: &str| -> rusqlite::Result<Vec<Row>> {
        let mut q = c.prepare(sql)?;
        let mut rows = q.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let mut row = Row { number: 0, cells: cells(r, width)? };
            row.cells.iter_mut().for_each(|c| cut(c, 0));
            out.push(row)
        }
        Ok(out)
    };
    // One more than wanted shows whether that was all.
    let mut rows = read(&t.query(exact, "", &format!(" limit {}", first + last + 1)))?;
    let (mut n, mut gap) = (Some(rows.len() as u64), None);
    if rows.len() > first + last {
        n = count(c, t, patience);
        rows.truncate(first);
        if !t.key.is_empty() {
            let mut end = read(&t.query(exact, " desc", &format!(" limit {last}")))?;
            end.reverse();
            rows.append(&mut end)
        }
        gap = Some(first)
    }
    for (i, r) in rows.iter_mut().enumerate() {
        r.number = match (gap, n) {
            (Some(g), Some(n)) if i >= g => n - (first + last - 1 - i) as u64,
            (Some(g), None) if i >= g => 0,
            _ => i as u64 + 1,
        }
    }
    Ok((rows, n, gap))
}
fn cells(r: &rusqlite::Row, n: usize) -> rusqlite::Result<Vec<Cell>> {
    (0..n).map(|i| r.get_ref(i).map(cell)).collect()
}

// ---- Two versions of a database ---------------------------------------------------------------------------------------------

/// A value of a key, as far as its order matters.
enum Key {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}
#[derive(Clone, Copy, PartialEq)]
enum Letters {
    Utf8,
    Little,
    Big,
}
impl Key {
    fn of(v: ValueRef, letters: Letters) -> Key {
        match v {
            ValueRef::Null => Key::Null,
            ValueRef::Integer(i) => Key::Integer(i),
            ValueRef::Real(f) => Key::Real(f),
            ValueRef::Blob(b) => Key::Blob(b.to_vec()),
            // SQLite sorts the bytes as they are stored.
            ValueRef::Text(t) => {
                let text = || String::from_utf8_lossy(t).into_owned();
                Key::Text(match letters {
                    Letters::Utf8 => t.to_vec(),
                    Letters::Little => text().encode_utf16().flat_map(u16::to_le_bytes).collect(),
                    Letters::Big => text().encode_utf16().flat_map(u16::to_be_bytes).collect(),
                })
            }
        }
    }
    fn order(&self, other: &Key) -> Ordering {
        use Key::*;
        let rank = |k: &Key| match k {
            Null => 0,
            Integer(_) | Real(_) => 1,
            Text(_) => 2,
            Blob(_) => 3,
        };
        match (self, other) {
            (Integer(a), Integer(b)) => a.cmp(b),
            (Real(a), Real(b)) => a.total_cmp(b),
            (Integer(a), Real(b)) => mixed(*a, *b),
            (Real(a), Integer(b)) => mixed(*b, *a).reverse(),
            (Text(a), Text(b)) | (Blob(a), Blob(b)) => a.cmp(b),
            _ => rank(self).cmp(&rank(other)),
        }
    }
}
/// Compares a whole number with one that may have a fraction, without losing digits.
fn mixed(a: i64, b: f64) -> Ordering {
    if b >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    if b < -9_223_372_036_854_775_808.0 {
        return Ordering::Greater;
    }
    a.cmp(&(b as i64)).then(0.0f64.total_cmp(&(b - b.trunc() + 0.0)))
}

fn letters(c: &Connection) -> rusqlite::Result<Letters> {
    let e: String = c.query_row("pragma encoding", [], |r| r.get(0))?;
    Ok(match e.as_str() {
        "UTF-16le" => Letters::Little,
        "UTF-16be" => Letters::Big,
        _ => Letters::Utf8,
    })
}

pub fn compare(old: Option<&Connection>, new: Option<&Connection>) -> Result<Difference, String> {
    let read = |c: Option<&Connection>| -> Result<_, String> {
        Ok(match c {
            Some(c) => (shapes(c).map_err(sorry)?, definitions(c).map_err(sorry)?),
            None => (vec![], vec![]),
        })
    };
    let ((mut before, was), (after, is)) = (read(old)?, read(new)?);
    let mut d = Difference { texts: passages(was, is), ..Difference::default() };
    let mut pairs: Vec<(Option<Shape>, Option<Shape>)> = vec![];
    for t in after {
        let same = before.iter().position(|o| o.name.eq_ignore_ascii_case(&t.name)).map(|i| before.remove(i));
        pairs.push((same, Some(t)))
    }
    pairs.extend(before.into_iter().map(|t| (Some(t), None)));
    for (a, b) in pairs {
        let name = b.as_ref().or(a.as_ref()).map_or(String::new(), |t| t.name.clone());
        let (old_columns, new_columns) = (a.as_ref().map(Shape::names), b.as_ref().map(Shape::names));
        let same = old_columns == new_columns;
        let mut c = Changed { name, old: old_columns, new: new_columns, ..Changed::default() };
        let mut fold = Fold::default();
        if let Some(t) = a.iter().chain(&b).find(|t| t.columns.len() > WIDEST) {
            d.notes.push(format!("{} has {} columns. Only the first {WIDEST} are compared", t.name, t.columns.len()))
        }
        let known = a.iter().chain(&b).find_map(|t| t.trouble.clone());
        let r = match (a.as_ref().zip(old), b.as_ref().zip(new)) {
            _ if known.is_some() => Ok(()),
            (Some(a), Some(b)) => rows(a, b, &mut fold),
            (Some(a), None) => each(a.1, a.0, |r| {
                fold.gone(r);
                Ok(())
            }),
            (None, Some(b)) => each(b.1, b.0, |r| {
                fold.came(r);
                Ok(())
            }),
            (None, None) => Ok(()),
        };
        fold.end(&mut c);
        c.trouble = known.or(r.err().map(|e| e.to_string())).map(|e| format!("This table can't be compared: {e}"));
        if same && c.count.all() == 0 && c.trouble.is_none() { d.same.push(c.name) } else { d.tables.push(c) }
    }
    Ok(d)
}

fn each(c: &Connection, t: &Shape, mut f: impl FnMut(Row) -> rusqlite::Result<()>) -> rusqlite::Result<()> {
    let mut q = c.prepare(&t.query(true, "", ""))?;
    let mut rows = q.query([])?;
    let width = t.columns.len().min(WIDEST);
    let mut number = 0;
    while let Some(r) = rows.next()? {
        number += 1;
        f(Row { number, cells: cells(r, width)? })?
    }
    Ok(())
}
/// The fingerprints of all rows, in their order.
fn prints(c: &Connection, t: &Shape, print: impl Fn(&Row) -> u64) -> rusqlite::Result<Vec<u64>> {
    let mut all = vec![];
    each(c, t, |r| {
        if all.len() == MOST_WITHOUT_KEY {
            return Err(rusqlite::Error::InvalidParameterName("it has no key, and too many rows".into()));
        }
        all.push(print(&r));
        Ok(())
    })?;
    Ok(all)
}

/// Which columns two versions of a table share, and which ones of the new one should have what value if nobody filled them in.
struct Shared {
    both: Vec<(usize, usize)>,
    added: Vec<(usize, Option<String>)>,
}
impl Shared {
    fn new(a: &Shape, b: &Shape) -> Shared {
        let mut s = Shared { both: vec![], added: vec![] };
        for (j, c) in b.columns.iter().take(WIDEST).enumerate() {
            match a.columns.iter().take(WIDEST).position(|o| o.name.eq_ignore_ascii_case(&c.name)) {
                Some(i) => s.both.push((i, j)),
                None => s.added.push((j, c.default.clone())),
            }
        }
        s
    }
    /// A column that came or went is told once, above the table. A row differs only if there is more to it than that.
    fn same(&self, a: &Row, b: &Row) -> bool {
        self.both.iter().all(|(i, j)| a.cells[*i] == b.cells[*j]) && self.added.iter().all(|(j, d)| is_default(&b.cells[*j], d.as_deref()))
    }
    /// The fingerprint of what both versions of a row have.
    fn print(&self, r: &Row, new: bool) -> u64 {
        let mut cells: Vec<Cell> = self.both.iter().map(|(i, j)| r.cells[if new { *j } else { *i }].clone()).collect();
        if new {
            cells.extend(self.added.iter().filter(|(j, d)| !is_default(&r.cells[*j], d.as_deref())).map(|(j, _)| r.cells[*j].clone()))
        }
        print_of(&Row { number: 0, cells })
    }
}
fn is_default(c: &Cell, default: Option<&str>) -> bool {
    if c.is == Is::Null {
        return true;
    }
    let Some(d) = default else { return false };
    let plain = d.strip_prefix('\'').and_then(|d| d.strip_suffix('\'')).map_or(d.to_string(), |d| d.replace("''", "'"));
    let same_number = || plain.parse::<f64>().is_ok_and(|x| c.text.parse::<f64>().is_ok_and(|y| x == y));
    let word = matches!((plain.to_lowercase().as_str(), c.text.as_str()), ("true", "1") | ("false", "0"));
    c.text == plain || c.is == Is::Number && (same_number() || word)
}

fn rows((a, old): (&Shape, &Connection), (b, new): (&Shape, &Connection), fold: &mut Fold) -> rusqlite::Result<()> {
    let shared = Shared::new(a, b);
    let (x, y) = (letters(old)?, letters(new)?);
    let same_key = a.own_key && b.own_key && a.key.iter().map(|k| k.to_lowercase()).eq(b.key.iter().map(|k| k.to_lowercase()));
    if !same_key || x != y {
        return without_key((a, old), (b, new), &shared, fold);
    }
    // Both sides come sorted by their key. One walk through both is enough, with one row of each in memory.
    let (wa, wb) = (a.columns.len().min(WIDEST), b.columns.len().min(WIDEST));
    let (mut qa, mut qb) = (old.prepare(&a.query(true, "", ""))?, new.prepare(&b.query(true, "", ""))?);
    let (mut ra, mut rb) = (qa.query([])?, qb.query([])?);
    let next = |r: &mut rusqlite::Rows, width: usize, number: &mut u64| -> rusqlite::Result<Option<(Vec<Key>, Row)>> {
        let Some(r) = r.next()? else { return Ok(None) };
        *number += 1;
        let key = (width..width + a.key.len()).map(|i| r.get_ref(i).map(|v| Key::of(v, x))).collect::<rusqlite::Result<_>>()?;
        Ok(Some((key, Row { number: *number, cells: cells(r, width)? })))
    };
    let (mut na, mut nb) = (0, 0);
    let (mut p, mut q) = (next(&mut ra, wa, &mut na)?, next(&mut rb, wb, &mut nb)?);
    loop {
        let o = match (&p, &q) {
            (None, None) => return Ok(()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(p), Some(q)) => p.0.iter().zip(&q.0).map(|(a, b)| a.order(b)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal),
        };
        let one = if o.is_le() { std::mem::replace(&mut p, next(&mut ra, wa, &mut na)?) } else { None };
        let two = if o.is_ge() { std::mem::replace(&mut q, next(&mut rb, wb, &mut nb)?) } else { None };
        match (one, two) {
            (Some(a), Some(b)) if shared.same(&a.1, &b.1) => fold.same(a.1, b.1),
            (Some(a), Some(b)) => fold.changed(a.1, b.1),
            (Some(a), None) => fold.gone(a.1),
            (None, Some(b)) => fold.came(b.1),
            (None, None) => {}
        }
    }
}

fn without_key((a, old): (&Shape, &Connection), (b, new): (&Shape, &Connection), shared: &Shared, fold: &mut Fold) -> rusqlite::Result<()> {
    let (one, two) = (prints(old, a, |r| shared.print(r, false))?, prints(new, b, |r| shared.print(r, true))?);
    let (wa, wb) = (a.columns.len().min(WIDEST), b.columns.len().min(WIDEST));
    let (mut qa, mut qb) = (old.prepare(&a.query(true, "", ""))?, new.prepare(&b.query(true, "", ""))?);
    let (mut ra, mut rb) = (qa.query([])?, qb.query([])?);
    let mut trouble = None;
    let mut fail = |e: rusqlite::Error| trouble = Some(e);
    let mut next = |r: &mut rusqlite::Rows, width: usize, n: &mut u64| {
        *n += 1;
        match r.next() {
            Ok(Some(r)) => cells(r, width).map_err(&mut fail).ok().map(|cells| Row { number: *n, cells }),
            Ok(None) => None,
            Err(e) => {
                fail(e);
                None
            }
        }
    };
    let next = std::cell::RefCell::new(&mut next);
    let (mut na, mut nb) = (0, 0);
    let mut x = std::iter::from_fn(|| (next.borrow_mut())(&mut ra, wa, &mut na));
    let mut y = std::iter::from_fn(|| (next.borrow_mut())(&mut rb, wb, &mut nb));
    by_order([one, two], &mut x, &mut y, fold);
    trouble.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program that uses the database doesn't wait for anyone. What is read must still be one state of it, and not parts of two.
    #[test]
    fn a_database_that_changes_while_it_is_read_is_never_a_mixture() {
        let d = std::env::temp_dir().join(format!("hexcomb-reader-mixture-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let (path, log) = (d.join("a.db"), d.join("a.db-wal"));
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "pragma journal_mode = wal; pragma wal_autocheckpoint = 0; create table a(x); create table b(x);
             insert into a values (0); insert into b values (0); pragma wal_checkpoint(truncate); update a set x = 1",
        )
        .unwrap();
        let turn = std::cell::Cell::new(1);
        // Every time, both tables get the next number, and the first few times it goes into the database at once.
        let meanwhile = |busy: i32, how: &'static str| {
            let (c, turn) = (&c, &turn);
            move || {
                turn.set(turn.get() + 1);
                let n = turn.get();
                c.execute_batch(&format!("begin; update a set x = {n}; update b set x = {n}; commit;")).unwrap();
                if n % 10 <= busy {
                    c.query_row(&format!("pragma wal_checkpoint({how})"), [], |_| Ok(())).unwrap();
                }
            }
        };
        let read = |all: Vec<u8>| {
            let c = from_bytes(all.as_slice(), all.len()).unwrap();
            c.query_row("select a.x, b.x from a, b", [], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i32>(1)?))).unwrap()
        };
        for how in ["passive", "restart", "truncate"] {
            turn.set(turn.get() / 10 * 10 + 10);
            // One of them is in the database already, and the other one only in the log.
            c.execute_batch(&format!("update b set x = {0}; pragma wal_checkpoint(truncate); update a set x = {0}", turn.get())).unwrap();
            let (a, b) = read(with_log(&path, &log, meanwhile(3, how)).unwrap());
            assert_eq!(a, b, "{how}");
            assert!(with_log(&path, &log, meanwhile(9, how)).unwrap_err().contains("all the time"), "{how}");
        }
        // Nothing is said to be missing if nobody can know.
        drop(c);
        let _ = fs::remove_file(&log);
        assert!(with_log(&path, &log, || {}).is_ok());
        fs::create_dir(&log).unwrap();
        assert!(with_log(&path, &log, || {}).unwrap_err().contains("can't be read"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn every_path_becomes_an_address() {
        assert_eq!(address("/a b/100%?#.db", false), "file:/a b/100%25%3f%23.db?immutable=1");
        assert_eq!(address(r"\\?\C:\a\b.db", true), "file:/C:/a/b.db?immutable=1");
        for there in [r"\\?\UNC\host\share\b.db", r"\\host\share\b.db"] {
            assert_eq!(address(there, true), "file:////host/share/b.db?immutable=1");
        }
    }

    #[test]
    fn keys_are_ordered_as_sqlite_orders_them() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "create table k(v); insert into k values (null), (0), (-1.5), (2), (2.5), (9007199254740993), (9007199254740992.0), (-0.0),
             (9223372036854775807), (9.3e18), (-9.3e18), (''), ('a'), ('B'), (x''), (x'00ff')",
        )
        .unwrap();
        let mut q = c.prepare("select a.v, b.v, case when a.v < b.v then -1 when a.v > b.v then 1 else 0 end from k a, k b").unwrap();
        let mut rows = q.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            let (a, b) = (r.get_ref(0).unwrap(), r.get_ref(1).unwrap());
            if a != ValueRef::Null && b != ValueRef::Null {
                let ours = Key::of(a, Letters::Utf8).order(&Key::of(b, Letters::Utf8)) as i32;
                assert_eq!(ours, r.get::<_, i32>(2).unwrap(), "{a:?} and {b:?}");
            }
        }
        assert!(Key::Null.order(&Key::Integer(i64::MIN)).is_lt() && Key::Null.order(&Key::Null).is_eq());
    }
}
