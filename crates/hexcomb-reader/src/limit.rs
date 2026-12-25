//! How much of a file is shown at once.
use hexcomb_tables::Row;

/// The most cells and the most text of one answer.
const CELLS: usize = 600_000;
const TEXT: usize = 24 << 20;

pub struct Limit {
    /// How many of its first rows a table shows, unless someone asks for more.
    first: usize,
    cells: usize,
    text: usize,
}

impl Limit {
    pub fn new(tables: usize) -> Limit {
        Limit { first: (8000 / tables.max(1)).clamp(20, 400), cells: CELLS, text: TEXT }
    }
    /// How many of a table's first and last rows can be shown.
    pub fn of(&self, name: &str, columns: usize, more: &[(String, usize)]) -> (usize, usize) {
        let room = self.cells / columns.max(1);
        let room = if self.text == 0 { 0 } else { room };
        let first = more.iter().find(|m| m.0 == name).map_or(self.first, |m| m.1.max(self.first));
        let last = self.first / 4;
        (first.min(room.saturating_sub(last)).max(5), last.min(room).max(1))
    }
    pub fn used(&mut self, rows: &[Row]) {
        self.cells = self.cells.saturating_sub(rows.iter().map(|r| r.cells.len()).sum());
        self.text = self.text.saturating_sub(rows.iter().flat_map(|r| &r.cells).map(|c| c.text.len() + c.formula.len()).sum())
    }
}
