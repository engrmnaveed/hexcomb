//! How much of a file is shown at once.
use hexcomb_tables::Row;
use std::time::{Duration, Instant};

/// The most cells and the most text of one answer. Hexcomb keeps all of it in memory.
const CELLS: usize = 200_000;
const TEXT: usize = 8 << 20;
/// Counting the rows of all tables may take this long. After that, the others stay without a number.
const COUNTING: Duration = Duration::from_millis(2500);

pub struct Limit {
    /// How many of its first rows a table shows, unless someone asks for more.
    first: usize,
    cells: usize,
    text: usize,
    started: Instant,
}

impl Limit {
    pub fn new(tables: usize) -> Limit {
        Limit { first: (8000 / tables.max(1)).clamp(20, 400), cells: CELLS, text: TEXT, started: Instant::now() }
    }
    /// How many of a table's first and last rows can be shown.
    pub fn of(&self, name: &str, columns: usize, more: &[(String, usize)]) -> (usize, usize) {
        let room = self.cells / columns.max(1);
        let room = if self.text == 0 { 0 } else { room };
        let first = more.iter().find(|m| m.0 == name).map_or(self.first, |m| m.1.max(self.first));
        let last = self.first / 4;
        (first.min(room.saturating_sub(last)).max(5), last.min(room).max(1))
    }
    pub fn patience(&self) -> Duration {
        COUNTING.saturating_sub(self.started.elapsed())
    }
    pub fn used(&mut self, rows: &[Row]) {
        self.cells = self.cells.saturating_sub(rows.iter().map(|r| r.cells.len()).sum());
        self.text = self.text.saturating_sub(rows.iter().flat_map(|r| &r.cells).map(|c| c.text.len() + c.formula.len()).sum())
    }
}
