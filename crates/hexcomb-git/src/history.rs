use crate::{Id, Reader, Result, oops};
use gix::revision::walk::Sorting;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::atomic::{AtomicBool, Ordering},
};

/// No parent here.
pub const NONE: u32 = u32::MAX;
/// There is a parent, but it is not part of what was loaded.
pub const CUT: u32 = u32::MAX - 1;

/// Every commit in display order, children before parents, in about 40 bytes each.
/// Authors and messages are read only for the rows on screen.
#[derive(Default, Debug)]
pub struct History {
    ids: Vec<Id>,
    times: Vec<i64>,
    parents: Vec<[u32; 2]>,
    /// Third and later parents, which are rare.
    more: HashMap<u32, Box<[u32]>>,
    /// Rows sorted by commit id, for looking commits up.
    by_id: Vec<u32>,
    /// False while only the first page is loaded.
    pub complete: bool,
}

#[derive(Default)]
struct Raw {
    ids: Vec<Id>,
    times: Vec<i64>,
    counts: Vec<u8>,
    parents: Vec<Id>,
}

impl History {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn id(&self, row: usize) -> Id {
        self.ids[row]
    }

    pub fn time(&self, row: usize) -> i64 {
        self.times[row]
    }

    /// The rows of a commit's parents. `CUT` stands for a parent that isn't loaded.
    pub fn parents(&self, row: usize) -> impl Iterator<Item = u32> + '_ {
        let more = self.more.get(&(row as u32)).map_or(&[][..], |m| m);
        self.parents[row].into_iter().filter(|p| *p != NONE).chain(more.iter().copied())
    }

    pub fn row(&self, id: Id) -> Option<usize> {
        self.by_id.binary_search_by(|r| self.ids[*r as usize].cmp(&id)).ok().map(|i| self.by_id[i] as usize)
    }

    /// The newest commit whose id starts with some hex digits.
    pub fn row_by_prefix(&self, hex: &str) -> Option<usize> {
        let hex = hex.to_lowercase();
        let from = self.by_id.partition_point(|r| self.ids[*r as usize].to_string().as_str() < hex.as_str());
        self.by_id[from..].iter().take_while(|r| self.ids[**r as usize].to_string().starts_with(&hex)).min().map(|r| *r as usize)
    }

    /// Marks everything reachable from a commit.
    pub fn reachable(&self, from: Id) -> Vec<bool> {
        let mut seen = vec![false; self.len()];
        let mut todo: Vec<usize> = self.row(from).into_iter().collect();
        while let Some(r) = todo.pop() {
            if !std::mem::replace(&mut seen[r], true) {
                todo.extend(self.parents(r).filter(|p| *p < CUT).map(|p| p as usize));
            }
        }
        seen
    }

    fn build(raw: &Raw, complete: bool) -> Self {
        let n = raw.ids.len();
        let mut by_id: Vec<u32> = (0..n as u32).collect();
        by_id.sort_unstable_by_key(|r| raw.ids[*r as usize]);
        let find = |id: &Id| by_id.binary_search_by(|r| raw.ids[*r as usize].cmp(id)).map_or(CUT, |i| by_id[i]);
        let links: Vec<u32> = raw.parents.iter().map(find).collect();
        let mut starts = Vec::with_capacity(n + 1);
        let mut at = 0u32;
        starts.push(0);
        for c in &raw.counts {
            at += *c as u32;
            starts.push(at);
        }
        let parents_of = |r: u32| &links[starts[r as usize] as usize..starts[r as usize + 1] as usize];
        let mut waiting = vec![0u32; n];
        for p in links.iter().filter(|p| **p < CUT) {
            waiting[*p as usize] += 1;
        }
        // Newest first, but never a parent before all of its children, whatever the clocks said.
        let mut ready: BinaryHeap<(i64, Reverse<u32>)> =
            (0..n as u32).filter(|r| waiting[*r as usize] == 0).map(|r| (raw.times[r as usize], Reverse(r))).collect();
        let (mut order, mut place) = (Vec::with_capacity(n), vec![CUT; n]);
        while let Some((_, Reverse(r))) = ready.pop() {
            place[r as usize] = order.len() as u32;
            order.push(r);
            for p in parents_of(r).iter().filter(|p| **p < CUT) {
                waiting[*p as usize] -= 1;
                if waiting[*p as usize] == 0 {
                    ready.push((raw.times[*p as usize], Reverse(*p)));
                }
            }
        }
        let mut h = History {
            complete,
            ids: Vec::with_capacity(n),
            times: Vec::with_capacity(n),
            parents: Vec::with_capacity(n),
            ..History::default()
        };
        for (row, r) in order.iter().enumerate() {
            h.ids.push(raw.ids[*r as usize]);
            h.times.push(raw.times[*r as usize]);
            let to = |p: &u32| if *p < CUT { place[*p as usize] } else { *p };
            let ps = parents_of(*r);
            h.parents.push([ps.first().map_or(NONE, to), ps.get(1).map_or(NONE, to)]);
            if ps.len() > 2 {
                h.more.insert(row as u32, ps[2..].iter().map(to).collect());
            }
        }
        h.by_id = by_id.into_iter().map(|r| place[r as usize]).collect();
        h
    }
}

/// How many commits make up the first page.
const PAGE: usize = 400;

impl Reader {
    /// Loads all commits that lead to the given ones. `first` receives the newest page as soon as it is known.
    pub fn history(&self, tips: Vec<Id>, stop: &AtomicBool, first: impl FnOnce(History)) -> Result<Option<History>> {
        let mut raw = Raw::default();
        if tips.is_empty() {
            return Ok(Some(History { complete: true, ..History::default() }));
        }
        let mut first = Some(first);
        for c in self.0.rev_walk(tips).sorting(Sorting::ByCommitTime(Default::default())).all().map_err(oops)? {
            let c = c.map_err(oops)?;
            raw.ids.push(c.id);
            raw.times.push(c.commit_time.unwrap_or(0));
            raw.counts.push(c.parent_ids.len().min(255) as u8);
            raw.parents.extend(c.parent_ids.iter().take(255));
            if raw.ids.len() == PAGE
                && let Some(f) = first.take()
            {
                f(History::build(&raw, false));
            }
            if raw.ids.len() % 4096 == 0 && stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
        }
        for v in [&mut raw.ids, &mut raw.parents] {
            v.shrink_to_fit();
        }
        Ok(Some(History::build(&raw, true)))
    }
}
