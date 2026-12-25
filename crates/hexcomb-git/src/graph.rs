use crate::{CUT, History, NONE};
use std::ops::Range;

/// One character of the branch graph and the lane it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub lane: u32,
    /// Where an arrow leads: a place in the list, or `CUT` if that commit isn't loaded. `NONE` for everything else.
    pub to: u32,
}

const BLANK: Cell = Cell { ch: ' ', lane: 0, to: NONE };

/// A line on its way from one commit down to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    from: u32,
    to: u32,
    /// The lane's number, for colouring.
    lane: u32,
}

impl Line {
    /// It leads far down, or to nothing that is loaded, so it is drawn only for one more row.
    fn cut(&self) -> bool {
        self.to == CUT || self.to - self.from > LONG
    }
}

/// What is under way between two rows.
#[derive(Clone, Debug, Default)]
struct State {
    lanes: Vec<Option<Line>>,
    /// Lines that are cut, until just before the commit they lead to. The nearest one comes last.
    away: Vec<Line>,
    /// The number for the next new lane.
    next: u32,
}

/// How often the state of the lanes is remembered. Rows in between are worked out again when needed.
const STEP: usize = 256;

/// A line over more rows than this is cut, with an arrow at each end. Otherwise many branches make a very wide graph.
pub const LONG: u32 = 30;

/// The branch graph. It keeps only occasional checkpoints, so even a huge history costs almost nothing.
#[derive(Debug, Default)]
pub struct Graph {
    /// The rows shown, in order. `None` means all of them.
    shown: Option<Vec<u32>>,
    checkpoints: Vec<State>,
    len: usize,
}

impl Graph {
    /// Prepares the graph for a whole history, or for some of its rows in ascending order.
    pub fn new(h: &History, shown: Option<Vec<u32>>) -> Self {
        let len = shown.as_ref().map_or(h.len(), Vec::len);
        let mut g = Graph { shown, checkpoints: vec![], len };
        let mut s = State::default();
        for i in 0..len {
            if i % STEP == 0 {
                g.checkpoints.push(s.clone());
            }
            step(i as u32, g.parents(h, i), &mut s, None);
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

    /// Where the parents of a commit are in the list. `CUT` stands for one that isn't loaded.
    pub fn parents(&self, h: &History, i: usize) -> Vec<u32> {
        let row = self.row(i);
        match &self.shown {
            None => h.parents(row).collect(),
            // In a filtered list, lines join only commits that are both on show.
            Some(s) => h.parents(row).filter_map(|p| s.binary_search(&p).ok().map(|p| p as u32)).collect(),
        }
    }

    /// The nearest commit above that comes from this one, if possible on the same line and not as a merge.
    pub fn child(&self, h: &History, i: usize) -> Option<usize> {
        let mut merged = None;
        for k in (0..i.min(self.len)).rev() {
            match self.parents(h, k).iter().position(|p| *p == i as u32) {
                Some(0) => return Some(k),
                Some(_) => merged = merged.or(Some(k)),
                None => {}
            }
        }
        merged
    }

    pub fn cells(&self, h: &History, rows: Range<usize>) -> Vec<Vec<Cell>> {
        let rows = rows.start.min(self.len)..rows.end.min(self.len);
        let Some(s) = self.checkpoints.get(rows.start / STEP) else { return vec![] };
        let (mut s, mut out) = (s.clone(), vec![]);
        for i in rows.start / STEP * STEP..rows.end {
            let mut cells = vec![];
            step(i as u32, self.parents(h, i), &mut s, (i >= rows.start).then_some(&mut cells));
            if i >= rows.start {
                out.push(cells);
            }
        }
        out
    }
}

/// Moves the lanes past one commit and, if asked, draws its row.
fn step(i: u32, parents: Vec<u32>, s: &mut State, draw: Option<&mut Vec<Cell>>) {
    let State { lanes, away, next } = s;
    let before = if draw.is_some() { lanes.clone() } else { vec![] };
    let waits = |l: &Option<Line>| l.is_some_and(|l| l.to == i);
    let line = |to: u32, lane: u32| Line { from: i, to, lane };
    let mut fresh = || {
        *next += 1;
        *next - 1
    };
    let (at, lane) = match lanes.iter().position(waits) {
        Some(k) => (k, lanes[k].unwrap().lane),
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
            links.push((k, l.unwrap().lane, '╯', '╰'));
            *l = None;
        }
    }
    let closing = links.len();
    lanes[at] = parents.first().map(|p| line(*p, lane));
    // The first lane that is empty, and has nothing drawn in this row.
    let room = |lanes: &mut Vec<Option<Line>>, links: &[(usize, u32, char, char)]| {
        let taken = |k: usize| k == at || links[..closing].iter().any(|l| l.0 == k);
        let k = (0..lanes.len()).find(|k| lanes[*k].is_none() && !taken(*k)).unwrap_or(lanes.len());
        if k == lanes.len() {
            lanes.push(None);
        }
        k
    };
    for p in parents.iter().skip(1) {
        if let Some(k) = lanes.iter().position(|l| l.is_some_and(|l| l.to == *p && !l.cut())) {
            if k != at {
                links.push((k, lanes[k].unwrap().lane, '┤', '├'));
            }
            continue;
        }
        // The first parent may already lead there, far away.
        if parents[0] == *p {
            continue;
        }
        let (k, n) = (room(lanes, &links), fresh());
        lanes[k] = Some(line(*p, n));
        links.push((k, n, '╮', '╭'));
    }
    // A line that was cut comes back one row before the commit it leads to.
    let mut back = None;
    if let Some(l) = away.pop_if(|l| l.to == i + 1) {
        let k = room(lanes, &links);
        lanes[k] = Some(Line { from: i, ..l });
        back = Some((k, l));
    }
    // Lines cut in the row above got their arrow in this one, and end here.
    for l in lanes.iter_mut() {
        if let Some(x) = l.take_if(|l| l.cut() && l.from != i)
            && x.to != CUT
        {
            match away.binary_search_by(|a| x.to.cmp(&a.to)) {
                // Several lines to one commit come back as one: from the nearest commit, in the colour of the oldest line.
                Ok(k) => (away[k].from, away[k].lane) = (x.from, away[k].lane.min(x.lane)),
                Err(k) => away.insert(k, x),
            }
        }
    }
    if let Some(out) = draw {
        out.resize(before.len().max(lanes.len()) * 2, BLANK);
        for (k, l) in before.iter().enumerate() {
            if let Some(l) = l
                && k != at
                && l.to != i
            {
                out[k * 2] = if l.cut() { Cell { ch: '↓', lane: l.lane, to: l.to } } else { Cell { ch: '│', lane: l.lane, to: NONE } };
            }
        }
        if let Some((k, l)) = back {
            out[k * 2] = Cell { ch: '↑', lane: l.lane, to: l.from };
        }
        links.sort_by_key(|l| l.0.abs_diff(at));
        for (k, lane, right, left) in links {
            let across = if k > at { at * 2 + 1..k * 2 } else { k * 2 + 1..at * 2 };
            for c in &mut out[across] {
                match c.ch {
                    ' ' => *c = Cell { ch: '─', lane, to: NONE },
                    '│' | '┤' | '├' => c.ch = '┼',
                    '╯' | '╰' => c.ch = '┴',
                    '╮' | '╭' => c.ch = '┬',
                    _ => {}
                }
            }
            out[k * 2] = Cell { ch: if k > at { right } else { left }, lane, to: NONE };
        }
        out[at * 2] = Cell { ch: '●', lane, to: NONE };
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
