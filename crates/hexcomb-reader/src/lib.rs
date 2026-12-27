//! Reads databases and spreadsheets for Hexcomb. It only looks: files are never changed, and nothing is written beside them.
mod database;
mod fold;
mod limit;
mod workbook;

use hexcomb_tables::{Answer, Input, Kind, Question};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read},
};

pub use database::FOR_SQLITE;

/// What kind of file a question is about.
pub fn kind(q: &Question) -> Kind {
    match q {
        Question::Look { kind, .. } | Question::Compare { kind, .. } => *kind,
    }
}

/// Answers one question. `rest` has the files that came with it.
pub fn answer(q: Question, rest: &mut dyn Read) -> Answer {
    if let (Kind::Database, Err(e)) = (kind(&q), database::limit_memory()) {
        return Answer::Trouble(e);
    }
    let r = match q {
        Question::Look { kind: Kind::Database, file, more } => database::open_live(&file).and_then(|(c, note)| {
            let mut b = database::look(&c, &more)?;
            b.notes.extend(note);
            Ok(Answer::Book(b))
        }),
        Question::Look { kind: Kind::Workbook, file, more } => {
            workbook(Input::File(file), rest).map(|b| Answer::Book(b.map(|b| workbook::look(b, &more)).unwrap_or_default()))
        }
        Question::Compare { kind: Kind::Database, old, new } => (|| {
            let newer: Vec<String> = [&old, &new].into_iter().filter_map(database::newer).collect();
            let (a, b) = (database(old, rest)?, database(new, rest)?);
            let mut d = database::compare(a.as_ref(), b.as_ref())?;
            d.notes.extend(newer);
            Ok(Answer::Difference(d))
        })(),
        Question::Compare { kind: Kind::Workbook, old, new } => (|| {
            let (a, b) = (workbook(old, rest)?, workbook(new, rest)?);
            Ok(Answer::Difference(workbook::compare(a, b)))
        })(),
    };
    r.unwrap_or_else(Answer::Trouble)
}

fn database(i: Input, rest: &mut dyn Read) -> Result<Option<rusqlite::Connection>, String> {
    match i {
        Input::Nothing => Ok(None),
        Input::File(p) => database::open(&p).map(Some),
        Input::Bytes(n) => database::from_bytes(rest.take(n), n as usize).map(Some),
    }
}
fn workbook(i: Input, rest: &mut dyn Read) -> Result<Option<workbook::Workbook>, String> {
    let trouble = |e: std::io::Error| format!("This spreadsheet can't be read: {e}");
    match i {
        Input::Nothing => Ok(None),
        Input::File(p) => workbook::open(Box::new(BufReader::new(File::open(p).map_err(trouble)?))).map(Some),
        Input::Bytes(n) => {
            let mut b = vec![];
            rest.take(n).read_to_end(&mut b).map_err(trouble)?;
            workbook::open(Box::new(Cursor::new(b))).map(Some)
        }
    }
}
