//! What Hexcomb asks its reader for databases and spreadsheets, and what it answers.
//!
//! The reader is a program of its own, because most projects never need it. Hexcomb starts it for one question. The question comes
//! through its input: the length of the JSON as eight bytes, the JSON, and then the files that aren't on the disk. The answer is
//! JSON as well. The reader only looks. Nothing in a file is ever changed, and nothing is written beside it.
use serde::{Deserialize, Serialize};

/// Must go up whenever anything here changes. Each version of the reader is kept under its own number.
pub const VERSION: u32 = 1;

/// A file that consists of tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// An SQLite database.
    Database,
    /// An Excel file.
    Workbook,
}
/// What every SQLite database starts with.
pub const DATABASE: &[u8; 16] = b"SQLite format 3\0";
/// What the files of old Office programs start with.
const OLD: &[u8; 4] = b"\xd0\xcf\x11\xe0";

impl Kind {
    /// What a file is, from its name and the first bytes in it. A database can have any name.
    pub fn of(path: &str, start: &[u8]) -> Option<Kind> {
        if start.starts_with(DATABASE) {
            return Some(Kind::Database);
        }
        let ends = path.rsplit_once('.').map(|e| e.1.to_lowercase())?;
        let start_fits = match ends.as_str() {
            // Those with a password look like the old kind.
            "xlsx" | "xlsm" | "xlsb" => start.starts_with(b"PK\x03\x04") || start.starts_with(OLD),
            "xls" => start.starts_with(OLD),
            _ => false,
        };
        start_fits.then_some(Kind::Workbook)
    }
    /// Whether the name alone makes it worth a look at the first bytes.
    pub fn likely(path: &str) -> bool {
        const ENDS: [&str; 11] = ["db", "db3", "sqlite", "sqlite3", "sqlitedb", "s3db", "sl3", "xlsx", "xlsm", "xlsb", "xls"];
        path.rsplit_once('.').is_some_and(|e| ENDS.iter().any(|x| e.1.eq_ignore_ascii_case(x)))
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Database => "Database",
            Kind::Workbook => "Spreadsheet",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Question {
    /// What is in a file. `more` has the tables that someone wants to see more of, and how many of their first rows.
    Look { kind: Kind, file: String, more: Vec<(String, usize)> },
    /// What differs between two versions of a file.
    Compare { kind: Kind, old: Input, new: Input },
}
/// Where a version of a file is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    /// There is none, because the file is new or was deleted.
    Nothing,
    File(String),
    /// So many bytes after the question.
    Bytes(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Book(Book),
    Difference(Difference),
    /// Why there is no answer, in words for people.
    Trouble(String),
}

/// All tables of a database, or all sheets of a spreadsheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub tables: Vec<Table>,
    /// Text that belongs to the file: how a database is defined, or the macros of a spreadsheet.
    pub texts: Vec<Passage>,
    /// What people should know before they trust what they see.
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    pub name: String,
    pub text: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub name: String,
    pub columns: Vec<String>,
    /// How many more columns there are than anyone can look at.
    #[serde(default, skip_serializing_if = "nothing")]
    pub more_columns: usize,
    pub rows: Vec<Row>,
    /// How many rows there are, if they could be counted in reasonable time.
    pub count: Option<u64>,
    /// After this many of `rows`, others are left out. Those after it are the last ones of the table.
    pub gap: Option<usize>,
    /// Why this table can't be shown, if so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// Its place in the table, counted from 1.
    pub number: u64,
    pub cells: Vec<Cell>,
}
/// One value. Two cells are the same only if everything here is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    #[serde(default, skip_serializing_if = "Is::is_text")]
    pub is: Is,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// How a spreadsheet works the value out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub formula: String,
    /// The size and the fingerprint of the whole value, if `text` is only a part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<(u64, u64)>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Is {
    #[default]
    Text,
    Number,
    /// Yes or no, a date, or an error.
    Other,
    /// Bytes that aren't text. Only their size is shown.
    Bytes,
    /// A database's “no value”.
    Null,
    /// An empty cell of a spreadsheet.
    Empty,
}
impl Is {
    fn is_text(&self) -> bool {
        *self == Is::Text
    }
}
fn nothing(n: &usize) -> bool {
    *n == 0
}

/// What differs between two versions of a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    /// Only the tables that differ.
    pub tables: Vec<Changed>,
    /// The names of the others.
    pub same: Vec<String>,
    /// Texts that differ: their name, the old text and the new one.
    pub texts: Vec<(String, String, String)>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changed {
    pub name: String,
    /// The columns before and after. `None` if the table wasn't there.
    pub old: Option<Vec<String>>,
    pub new: Option<Vec<String>>,
    pub parts: Vec<Part>,
    pub count: Count,
    /// Changed rows that `parts` leaves out, and a fingerprint of all of them.
    pub left_out: Option<(Count, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub new: u64,
    pub gone: u64,
    pub changed: u64,
}
impl Count {
    pub fn all(&self) -> u64 {
        self.new + self.gone + self.changed
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Part {
    /// Rows near a change that are the same in both versions.
    Same(Vec<(Row, Row)>),
    /// So many rows without a change.
    Skip(u64),
    /// Rows that became other rows. If there are as many old ones as new ones, each belongs to the one at the same place.
    Changed { old: Vec<Row>, new: Vec<Row> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bytes_decide_what_a_file_is() {
        assert_eq!(Kind::of("a/any.thing", b"SQLite format 3\0\x10\0"), Some(Kind::Database));
        assert_eq!(Kind::of("a/Plan.XLSX", b"PK\x03\x04rest"), Some(Kind::Workbook));
        assert_eq!(Kind::of("old.xls", b"\xd0\xcf\x11\xe0\xa1"), Some(Kind::Workbook));
        // A Windows folder's thumbnails, a file that only has the name, and another kind of ZIP file.
        assert_eq!(Kind::of("Thumbs.db", b"\xd0\xcf\x11\xe0\xa1"), None);
        assert_eq!(Kind::of("a.xlsx", b"version https://git-lfs"), None);
        assert_eq!(Kind::of("a.zip", b"PK\x03\x04rest"), None);
        assert!(Kind::likely("x/dev.SQLite3") && Kind::likely("Thumbs.db") && !Kind::likely("db") && !Kind::likely("a.csv"));
    }
}
