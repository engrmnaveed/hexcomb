use crate::{CUT, History};
use std::ops::Range;

/// One character of the branch graph and the lane it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub lane: u32,
}

/// Lanes waiting for a commit: the place it will appear, and the lane's number for colouring.
type Lanes = Vec<Option<(u32, u32)>>;

/// How often the state of the lanes is remembered. Rows in between are worked out again when needed.
const STEP: usize = 256;

/// The branch graph. It keeps only occasional checkpoints, so even a huge history costs almost nothing.
#[derive(Debug, Default)]
pub struct Graph {
    /// The rows shown, in order. `None` means all of them.
    shown: Option<Vec<u32>>,
    checkpoints: Vec<(Lanes, u32)>,
    len: usize,
}

impl Graph {
    /// Prepares the graph for a whole history, or for some of its rows in ascending order.
    pub fn new(h: &History, shown: Option<Vec<u32>>) -> Self {
        let len = shown.as_ref().map_or(h.len(), Vec::len);
        let mut g = Graph { shown, checkpoints: vec![], len };
        let (mut lanes, mut next) = (vec![], 0);
        for i in 0..len {
            if i % STEP == 0 {
                g.checkpoints.push((lanes.clone(), next));
            }
            step(i as u32, g.parents(h, i), &mut lanes, &mut next, None);
        }
        g
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The history row shown at a place in the list.
    pub fn row(&self, i: usize) -> usize {
        self.shown.as_ref().map_or(i, |s| s[i] as usize)
    }

    /// Where a history row appears in the list.
    pub fn place(&self, row: usize) -> Option<usize> {
        match &self.shown {
            None => (row < self.len).then_some(row),
            Some(s) => s.binary_search(&(row as u32)).ok(),
        }
    }

    fn parents(&self, h: &History, i: usize) -> Vec<u32> {
        let row = self.row(i);
        match &self.shown {
            None => h.parents(row).collect(),
            // In a filtered list, lines join only commits that are both on show.
            Some(s) => h.parents(row).filter_map(|p| s.binary_search(&p).ok().map(|p| p as u32)).collect(),
        }
    }

    pub fn cells(&self, h: &History, rows: Range<usize>) -> Vec<Vec<Cell>> {
        let rows = rows.start.min(self.len)..rows.end.min(self.len);
        let Some((lanes, next)) = self.checkpoints.get(rows.start / STEP) else { return vec![] };
        let (mut lanes, mut next, mut out) = (lanes.clone(), *next, vec![]);
        for i in rows.start / STEP * STEP..rows.end {
            let mut cells = vec![];
            step(i as u32, self.parents(h, i), &mut lanes, &mut next, (i >= rows.start).then_some(&mut cells));
            if i >= rows.start {
                out.push(cells);
            }
        }
        out
    }
}

/// Moves the lanes past one commit and, if asked, draws its row.
fn step(i: u32, parents: Vec<u32>, lanes: &mut Lanes, next: &mut u32, draw: Option<&mut Vec<Cell>>) {
    let before = if draw.is_some() { lanes.clone() } else { vec![] };
    let waits = |l: &Option<(u32, u32)>| l.is_some_and(|l| l.0 == i);
    let mut fresh = || {
        *next += 1;
        *next - 1
    };
    let (at, lane) = match lanes.iter().position(waits) {
        Some(k) => (k, lanes[k].unwrap().1),
        None => {
            let k = lanes.iter().position(Option::is_none).unwrap_or(lanes.len());
            if k == lanes.len() {
                lanes.push(None);
            }
            (k, fresh())
        }
    };
    // Each link joins this commit to another lane: where, its number, and its corner to the right or left.
    let mut links: Vec<(usize, u32, char, char)> = vec![];
    for (k, l) in lanes.iter_mut().enumerate() {
        if k != at && waits(l) {
            links.push((k, l.unwrap().1, '╯', '╰'));
            *l = None;
        }
    }
    let closing = links.len();
    lanes[at] = parents.first().map(|p| (*p, lane));
    for p in parents.iter().skip(1) {
        if let Some(k) = lanes.iter().position(|l| *p != CUT && l.is_some_and(|l| l.0 == *p)) {
            if k != at {
                links.push((k, lanes[k].unwrap().1, '┤', '├'));
            }
            continue;
        }
        let taken = |k: usize| k == at || links[..closing].iter().any(|l| l.0 == k);
        let k = (0..lanes.len()).find(|k| lanes[*k].is_none() && !taken(*k)).unwrap_or(lanes.len());
        if k == lanes.len() {
            lanes.push(None);
        }
        let n = fresh();
        lanes[k] = Some((*p, n));
        links.push((k, n, '╮', '╭'));
    }
    if let Some(out) = draw {
        out.resize(before.len().max(lanes.len()) * 2, Cell { ch: ' ', lane: 0 });
        for (k, l) in before.iter().enumerate() {
            if let Some(l) = l
                && k != at
                && l.0 != i
            {
                out[k * 2] = Cell { ch: '│', lane: l.1 };
            }
        }
        links.sort_by_key(|l| l.0.abs_diff(at));
        for (k, lane, right, left) in links {
            let across = if k > at { at * 2 + 1..k * 2 } else { k * 2 + 1..at * 2 };
            for c in &mut out[across] {
                match c.ch {
                    ' ' => *c = Cell { ch: '─', lane },
                    '│' | '┤' | '├' => c.ch = '┼',
                    '╯' | '╰' => c.ch = '┴',
                    '╮' | '╭' => c.ch = '┬',
                    _ => {}
                }
            }
            out[k * 2] = Cell { ch: if k > at { right } else { left }, lane };
        }
        out[at * 2] = Cell { ch: '●', lane };
        while out.last().is_some_and(|c| c.ch == ' ') {
            out.pop();
        }
    }
    while lanes.last() == Some(&None) {
        lanes.pop();
    }
}

#[cfg(test)]
pub(crate) fn lines(g: &Graph, h: &History) -> Vec<String> {
    g.cells(h, 0..g.len()).iter().map(|r| r.iter().map(|c| c.ch).collect()).collect()
}
