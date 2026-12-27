//! What the reader says about databases and spreadsheets, also those that are in use, very large, strange or damaged.
#[path = "../../hexcomb-tui/tests/desk/mod.rs"]
mod desk;
mod make;
use desk::Folder;
use hexcomb_reader::answer;
use hexcomb_tables::{Answer, Book, Changed, Count, Difference, Input, Is, Kind, Part, Question, Row};
use make::{sheet, workbook};
use rusqlite::{Connection, params};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn kind(p: &Path) -> Kind {
    if p.extension().is_some_and(|e| e == "db") { Kind::Database } else { Kind::Workbook }
}
fn ask(q: Question, rest: Vec<u8>) -> Answer {
    // Everything has to survive the way through the pipe.
    let sent = serde_json::to_vec(&q).unwrap();
    let a = answer(serde_json::from_slice(&sent).unwrap(), &mut Cursor::new(rest));
    let back: Answer = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(a, back);
    a
}
fn look(p: &Path) -> Book {
    look_for(p, vec![])
}
fn look_for(p: &Path, more: Vec<(String, usize)>) -> Book {
    match ask(Question::Look { kind: kind(p), file: p.to_str().unwrap().into(), more }, vec![]) {
        Answer::Book(b) => b,
        a => panic!("{a:?}"),
    }
}
fn trouble(p: &Path) -> String {
    match ask(Question::Look { kind: kind(p), file: p.to_str().unwrap().into(), more: vec![] }, vec![]) {
        Answer::Trouble(t) => t,
        a => panic!("{a:?}"),
    }
}
/// The old version comes through the pipe, as one from Git does, and the new one from the disk.
fn compare(old: &Path, new: &Path) -> Difference {
    let bytes = fs::read(old).unwrap();
    let q = Question::Compare { kind: kind(old), old: Input::Bytes(bytes.len() as u64), new: Input::File(new.to_str().unwrap().into()) };
    match ask(q, bytes) {
        Answer::Difference(d) => d,
        a => panic!("{a:?}"),
    }
}
fn say(r: &Row) -> String {
    let one = |c: &hexcomb_tables::Cell| if c.formula.is_empty() { c.text.clone() } else { format!("{} {}", c.text, c.formula) };
    r.cells.iter().map(one).collect::<Vec<_>>().join("|")
}
/// The changed rows of a table, old ones with a minus.
fn changes(t: &Changed) -> Vec<String> {
    let mut out = vec![];
    for p in &t.parts {
        if let Part::Changed { old, new } = p {
            out.extend(old.iter().map(|r| format!("-{}: {}", r.number, say(r))));
            out.extend(new.iter().map(|r| format!("+{}: {}", r.number, say(r))))
        }
    }
    out
}
fn table<'a>(d: &'a Difference, name: &str) -> &'a Changed {
    d.tables.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name} in {d:?}"))
}
fn database(p: &Path, sql: &str) -> Connection {
    let c = Connection::open(p).unwrap();
    c.execute_batch(sql).unwrap();
    c
}

const ORCHARD: &str = "
    create table trees(id integer primary key, kind text not null, height real, note text);
    insert into trees values (1, 'apple', 3.5, null), (2, 'pear', 4, 'needs water'), (3, 'plum', 1e21, ''), (4, 'Äpfel', -1, 'x');
    create table prices(kind text collate nocase, year int, price real, primary key (kind, year)) without rowid;
    insert into prices values ('pear', 2025, 2), ('Apple', 2024, 1), ('apple', 2025, 1.5), ('Zebra', 2024, 9);
    create table visits(who text, day text);
    insert into visits values ('Ann', 'Mon'), ('Bo', 'Tue'), ('Ann', 'Mon'), ('Cy', 'Wed');
    create table photos(id integer primary key, data blob);
    insert into photos values (1, x'00ff00'), (2, zeroblob(5000));
    create view tall as select * from trees where height > 3;
    create virtual table words using fts5(body);";

#[test]
fn a_database_shows_its_tables_and_how_they_are_made() {
    let d = Folder::new("look");
    let p = d.join("a.db");
    drop(database(&p, ORCHARD));
    let b = look(&p);
    assert_eq!(b.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["photos", "prices", "trees", "visits", "words"]);
    let trees = &b.tables[2];
    assert_eq!((trees.columns.join(","), trees.count, trees.gap), ("id,kind,height,note".into(), Some(4), None));
    assert_eq!(
        trees.rows.iter().map(say).collect::<Vec<_>>(),
        ["1|apple|3.5|null", "2|pear|4.0|needs water", "3|plum|1e21|", "4|Äpfel|-1.0|x"]
    );
    let is: Vec<Is> = trees.rows[0].cells.iter().map(|c| c.is).collect();
    assert_eq!(is, [Is::Number, Is::Text, Is::Number, Is::Null]);
    let photos = &b.tables[0].rows;
    assert_eq!((say(&photos[0]), say(&photos[1])), ("1|3 bytes".into(), "2|5,000 bytes".into()));
    assert_eq!(b.texts.len(), 1);
    assert!(b.texts[0].text.contains("create view tall") || b.texts[0].text.contains("CREATE VIEW tall"), "{}", b.texts[0].text);
    assert!(b.texts[0].text.contains("(\n  id integer primary key,\n  kind text not null,"), "{}", b.texts[0].text);
}

#[test]
fn rows_that_changed_are_found_by_their_key() {
    let d = Folder::new("compare");
    let (a, b) = (d.join("a.db"), d.join("b.db"));
    drop(database(&a, ORCHARD));
    let c = database(&b, ORCHARD);
    c.execute_batch(
        "update trees set height = 5 where id = 2; delete from trees where id = 3; insert into trees values (9, 'fig', 1, null);
         update prices set price = 7 where kind = 'Apple' and year = 2024;
         delete from visits where rowid = 1; update visits set day = 'Sun' where who = 'Cy';
         update photos set data = x'00ff01' where id = 1;",
    )
    .unwrap();
    drop(c);
    let r = compare(&a, &b);
    assert_eq!((r.same.join(","), r.texts.len(), r.notes.len()), ("words".into(), 0, 0));
    let trees = table(&r, "trees");
    assert_eq!(changes(trees), ["-2: 2|pear|4.0|needs water", "+2: 2|pear|5.0|needs water", "-3: 3|plum|1e21|", "+4: 9|fig|1.0|null"]);
    assert_eq!(trees.count, Count { new: 1, gone: 1, changed: 1 });
    assert_eq!(changes(table(&r, "prices")), ["-1: Apple|2024|1.0", "+1: Apple|2024|7.0"]);
    // This one has no key, so only the order of its rows can tell.
    assert_eq!(changes(table(&r, "visits")), ["-1: Ann|Mon", "-4: Cy|Wed", "+3: Cy|Sun"]);
    // The same size, but not the same bytes.
    let photo = table(&r, "photos");
    assert_eq!(changes(photo), ["-1: 1|3 bytes", "+1: 1|3 bytes"]);
    let Some(Part::Changed { old, new }) = photo.parts.iter().find(|p| matches!(p, Part::Changed { .. })) else { panic!() };
    assert_ne!(old[0].cells[1], new[0].cells[1]);
    // The other way round, everything is the other way round.
    let back = compare(&b, &a);
    assert_eq!(table(&back, "trees").count, Count { new: 1, gone: 1, changed: 1 });
    let same = compare(&a, &a);
    assert!(same.tables.is_empty() && same.texts.is_empty() && same.same.len() == 5);
}

#[test]
fn a_new_column_is_not_a_change_in_every_row() {
    let d = Folder::new("column");
    let (a, b) = (d.join("a.db"), d.join("b.db"));
    drop(database(&a, ORCHARD));
    let c = database(&b, ORCHARD);
    c.execute_batch(
        "alter table trees add column owner text default 'us'; update trees set owner = 'them' where id = 4;
         alter table visits add column fee int default 0; alter table prices drop column price; create table extra(x); drop table photos;
         pragma user_version = 3;",
    )
    .unwrap();
    drop(c);
    let r = compare(&a, &b);
    let trees = table(&r, "trees");
    assert_eq!(changes(trees), ["-4: 4|Äpfel|-1.0|x", "+4: 4|Äpfel|-1.0|x|them"]);
    assert_eq!(trees.old.as_ref().map(Vec::len).zip(trees.new.as_ref().map(Vec::len)), Some((4, 5)));
    assert_eq!((table(&r, "visits").count, table(&r, "prices").count), Default::default());
    assert_eq!((&table(&r, "extra").old, table(&r, "extra").count.all()), (&None, 0));
    assert_eq!((&table(&r, "photos").new, table(&r, "photos").count.gone), (&None, 2));
    let texts: Vec<&str> = r.texts.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(texts.len(), 6, "{texts:?}");
    assert!(texts.contains(&"Definition of the table extra") && texts.contains(&"Version"));
}

#[test]
fn text_is_sorted_as_the_database_sorts_it() {
    let d = Folder::new("utf16");
    let make = |name: &str, letters: &str, change: &str| {
        let p = d.join(name);
        let c = database(&p, &format!("pragma encoding = '{letters}'; create table t(k text primary key, v int);"));
        for (i, k) in ["ā", "z", "Ā", "a", "𝄞", "柿", "ÿ", "b", "\u{ffee}"].iter().enumerate() {
            c.execute("insert into t values (?, ?)", params![k, i as i64]).unwrap();
        }
        c.execute_batch(change).unwrap();
        p
    };
    for letters in ["UTF-8", "UTF-16le", "UTF-16be"] {
        let (a, b) =
            (make(&format!("{letters}-a.db"), letters, ""), make(&format!("{letters}-b.db"), letters, "delete from t where k = '柿'"));
        let r = compare(&a, &b);
        assert_eq!(table(&r, "t").count, Count { gone: 1, ..Count::default() }, "{letters}");
    }
    let r = compare(&d.join("UTF-8-a.db"), &d.join("UTF-16le-a.db"));
    assert_eq!(table(&r, "t").count.changed, 0, "{:?}", r.tables);
}

#[test]
fn a_large_table_shows_its_first_and_last_rows() {
    let d = Folder::new("large");
    let p = d.join("a.db");
    let c = database(&p, "create table t(id integer primary key, x int); create table small(x);");
    c.execute_batch("with recursive n(i) as (select 1 union all select i + 1 from n where i < 5000) insert into t select i * 2, i from n")
        .unwrap();
    drop(c);
    let b = look(&p);
    let t = &b.tables[1];
    assert_eq!((t.count, t.gap, t.rows.len()), (Some(5000), Some(400), 500));
    let edge: Vec<(u64, String)> = t.rows[399..401].iter().map(|r| (r.number, say(r))).collect();
    assert_eq!(edge, [(400, "800|400".into()), (4901, "9802|4901".into())]);
    assert_eq!(t.rows[499].number, 5000);
    let t = &look_for(&p, vec![("t".into(), 4000)]).tables[1];
    assert_eq!((t.gap, t.rows.len(), t.rows[3999].number, t.rows[4000].number), (Some(4000), 4100, 4000, 4901));
    let t = &look_for(&p, vec![("t".into(), 40_000)]).tables[1];
    assert_eq!((t.gap, t.rows.len()), (None, 5000));
}

#[test]
fn a_database_in_use_is_read_without_touching_it() {
    let d = Folder::new("live");
    let p = d.join("a.db");
    let c = database(&p, "pragma journal_mode = wal; pragma wal_autocheckpoint = 0; create table t(id integer primary key, x text);");
    c.execute_batch("insert into t values (1, 'one'); pragma wal_checkpoint(truncate); insert into t values (2, 'two')").unwrap();
    c.execute_batch("begin; insert into t values (3, 'nobody knows yet')").unwrap();
    let files = || {
        // Windows lets nobody read the third file while the database is open. Its name and size still count there.
        let one = |f: PathBuf| (fs::read(&f).ok(), fs::metadata(&f).unwrap().len(), f);
        let mut all: Vec<_> = fs::read_dir(&**d).unwrap().map(|f| one(f.unwrap().path())).collect();
        all.sort();
        all
    };
    let before = files();
    assert_eq!(before.len(), 3, "the database, its log and what belongs to the log");
    assert!(before.iter().filter(|f| f.0.is_some()).count() >= 2);
    let rows = |b: &Book| b.tables[0].rows.iter().map(say).collect::<Vec<_>>();
    assert_eq!(rows(&look(&p)), ["1|one", "2|two"], "with what is only in the log, but not what isn't finished");
    // Git knows only the file itself. A comparison shows that, and says what is missing.
    let empty = Question::Compare { kind: Kind::Database, old: Input::Nothing, new: Input::File(p.to_str().unwrap().into()) };
    let Answer::Difference(r) = ask(empty, vec![]) else { panic!() };
    assert_eq!((table(&r, "t").count.new, r.notes.join("")), (1, "a.db-wal has newer changes, which aren't part of this file yet".into()));
    assert_eq!(before, files());
    c.execute_batch("commit; insert into t select id + 10, x from t").unwrap();
    assert_eq!(rows(&look(&p)).len(), 6, "whoever uses it was never in the way");
}

#[test]
fn one_broken_table_does_not_hide_the_others() {
    let d = Folder::new("odd");
    let p = d.join("a.db");
    let c = database(&p, "create table fine(x); insert into fine values (1); pragma writable_schema = on;");
    c.execute_batch(
        "insert into sqlite_schema values ('table', 'geo', 'geo', 0, 'CREATE VIRTUAL TABLE geo USING spatial(x)');
         create table own(k text primary key); insert into own values ('b'), ('a');
         update sqlite_schema set sql = 'CREATE TABLE own(k text collate localized primary key)' where name = 'own';
         insert into sqlite_schema values ('trigger', 't', 'fine', 0, 'CREATE TRIGGER t AFTER INSERT ON fine BEGIN SELECT load_extension(1); END');",
    )
    .unwrap();
    drop(c);
    let b = look(&p);
    assert_eq!(b.tables[0].rows.len(), 1);
    assert_eq!(b.tables[1].trouble.as_deref(), Some("This table can't be read: no such module: spatial"));
    assert_eq!(b.tables[2].rows.iter().map(say).collect::<Vec<_>>(), ["a", "b"], "with an order that only its own program knows");
    let mut bytes = fs::read(&p).unwrap();
    for (name, len) in [("cut.db", bytes.len() / 2), ("head.db", 16)] {
        fs::write(d.join(name), &bytes[..len]).unwrap();
        assert!(trouble(&d.join(name)).starts_with("This database can't be read"), "{name}");
    }
    // Whatever a file contains, there is an answer.
    let mut seed = 7u32;
    for i in 0..60 {
        for _ in 0..30 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = 100 + seed as usize % (bytes.len() - 100);
            bytes[at] = (seed >> 24) as u8
        }
        let bad = d.join(format!("bad-{i}.db"));
        fs::write(&bad, &bytes).unwrap();
        ask(Question::Look { kind: Kind::Database, file: bad.to_str().unwrap().into(), more: vec![] }, vec![]);
        ask(
            Question::Compare { kind: Kind::Database, old: Input::Bytes(bytes.len() as u64), new: Input::File(p.to_str().unwrap().into()) },
            bytes.clone(),
        );
    }
}

#[test]
fn a_spreadsheet_shows_values_dates_and_formulas() {
    let d = Folder::new("sheet");
    let p = d.join("a.xlsx");
    let rows = [(1, "Kind,Height"), (2, "apple,3.5"), (3, "pear,0.30000000000000004"), (7, "date:46381.5,=SUM(B2:B3)")];
    workbook(&p, &[("Trees", &sheet(&rows), false), ("Rates", &sheet(&[(2, ",true:1")]), true)]);
    let b = look(&p);
    assert_eq!(b.notes, ["Hidden in Excel: Rates"]);
    let t = &b.tables[0];
    assert_eq!((t.name.as_str(), t.columns.join(""), t.count), ("Trees", "AB".into(), Some(4)));
    let all: Vec<(u64, String)> = t.rows.iter().map(|r| (r.number, say(r))).collect();
    let want = [(1, "Kind|Height"), (2, "apple|3.5"), (3, "pear|0.3"), (7, "2026-12-25 12:00| =SUM(B2:B3)")];
    assert_eq!(all, want.map(|(n, t)| (n, t.to_string())));
    assert_eq!((b.tables[1].columns.join(""), say(&b.tables[1].rows[0])), ("B".into(), "TRUE".into()));
    // The old kind, as another program wrote it.
    let b = look(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/trees.xls")));
    let all: Vec<String> = b.tables[0].rows.iter().map(say).collect();
    assert_eq!(all, ["Id|Kind|Height", "1|apple|3.5", "2|pear|4.25", "|| =SUM(C2:C3)", "2026-05-04||"]);
    fs::write(&p, &fs::read(&p).unwrap()[..500]).unwrap();
    assert!(trouble(&p).starts_with("This spreadsheet can't be read"));
}

#[test]
fn a_deleted_row_does_not_change_the_formulas_below() {
    let d = Folder::new("formulas");
    let (a, b) = (d.join("a.xlsx"), d.join("b.xlsx"));
    let line = |i: usize, row: usize| format!("tree {i},{i},=B{row}*2");
    let (old, mut new): (Vec<String>, Vec<String>) = ((1..=20).map(|i| line(i, i)).collect(), vec![]);
    for i in (1..=20).filter(|i| *i != 5) {
        new.push(line(i, new.len() + 1))
    }
    new[10] = new[10].replace("*2", "*3");
    let numbered = |v: &[String]| -> Vec<(u32, String)> { v.iter().enumerate().map(|(i, t)| (i as u32 + 1, t.clone())).collect() };
    let make = |p: &Path, v: &[String], other: &str| {
        let v = numbered(v);
        let v: Vec<(u32, &str)> = v.iter().map(|(n, t)| (*n, t.as_str())).collect();
        workbook(p, &[("Trees", &sheet(&v), false), (other, &sheet(&[(1, "x")]), false)])
    };
    make(&a, &old, "Old");
    make(&b, &new, "New");
    let r = compare(&a, &b);
    assert_eq!(changes(table(&r, "Trees")), ["-5: tree 5|5| =B5*2", "-12: tree 12|12| =B12*2", "+11: tree 12|12| =B11*3"]);
    assert_eq!((&table(&r, "Old").new, &table(&r, "New").old), (&None, &None));
}

/// Asks the program that people get, as Hexcomb does.
fn ask_the_program(q: &Question) -> Answer {
    let q = serde_json::to_vec(q).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_hexcomb-reader")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut to = c.stdin.take().unwrap();
    to.write_all(&(q.len() as u64).to_le_bytes()).unwrap();
    to.write_all(&q).unwrap();
    drop(to);
    let out = c.wait_with_output().unwrap();
    assert!(out.status.success(), "it must answer, not crash");
    serde_json::from_slice(&out.stdout).unwrap()
}

/// 8 KB on the disk can stand for 10 GB of zeros. SQLite makes them only when somebody reads that column.
#[test]
fn a_small_database_cannot_fill_the_memory() {
    let d = Folder::new("bomb");
    let p = d.join("a.db");
    let columns: String = (0..12).map(|i| format!(", b{i} blob as (zeroblob(900000000))")).collect();
    let c = Connection::open(&p).unwrap();
    c.execute_batch(&format!(
        "create table t(id integer primary key{columns}); insert into t values (1); create table u(x); insert into u values (7)"
    ))
    .unwrap();
    drop(c);
    assert!(fs::metadata(&p).unwrap().len() < 20_000);
    let Answer::Book(b) = ask_the_program(&Question::Look { kind: Kind::Database, file: p.to_str().unwrap().into(), more: vec![] }) else {
        panic!()
    };
    assert!(b.tables[0].trouble.as_ref().is_some_and(|t| t.contains("memory")), "{:?}", b.tables[0]);
    assert_eq!(b.tables[1].rows[0].cells[0].text, "7", "the other table is fine");
}
