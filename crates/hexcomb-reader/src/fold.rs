//! Turns two lists of rows into what people want to see of them: the rows that differ, with a few around them.
use hexcomb_tables::{Changed, Count, Part, Row};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};

/// How many rows without a change are shown next to one.
const NEAR: usize = 3;
/// The most changed rows of one table. The rest is only counted.
const MOST: u64 = 500;
/// Every old row is compared with every new one of the same place in a table. This many comparisons take no time.
const MOST_PAIRS: usize = 10_000;
/// The most characters of one value. Nobody reads more of it in a table.
const LONGEST: usize = 2000;

#[derive(Clone, Copy, PartialEq)]
enum How {
    New,
    Gone,
    Changed,
}

#[derive(Default)]
pub struct Fold {
    parts: Vec<Part>,
    count: Count,
    left_out: Count,
    print: DefaultHasher,
    /// What the last part is about, if it is a change.
    how: Option<How>,
    /// How many rows without a change still belong to the last change.
    after: usize,
    before: VecDeque<(Row, Row)>,
    skipped: u64,
}

impl Fold {
    pub fn same(&mut self, old: Row, new: Row) {
        self.how = None;
        if self.after > 0 {
            self.after -= 1;
            return self.show(old, new);
        }
        self.before.push_back((old, new));
        if self.before.len() > NEAR {
            self.before.pop_front();
            self.skipped += 1
        }
    }
    fn show(&mut self, mut old: Row, mut new: Row) {
        shorten(&mut old, &mut new);
        match self.parts.last_mut() {
            Some(Part::Same(all)) => all.push((old, new)),
            _ => self.parts.push(Part::Same(vec![(old, new)])),
        }
    }
    pub fn changed(&mut self, mut old: Row, mut new: Row) {
        self.count.changed += 1;
        if self.room(How::Changed, &[&old, &new]) {
            shorten(&mut old, &mut new);
            self.add(How::Changed, Some(old), Some(new))
        }
    }
    pub fn gone(&mut self, mut old: Row) {
        self.count.gone += 1;
        if self.room(How::Gone, &[&old]) {
            shorten(&mut old, &mut Row::default());
            self.add(How::Gone, Some(old), None)
        }
    }
    pub fn came(&mut self, mut new: Row) {
        self.count.new += 1;
        if self.room(How::New, &[&new]) {
            shorten(&mut Row::default(), &mut new);
            self.add(How::New, None, Some(new))
        }
    }
    /// Whether one more can be shown. If not, it still counts, and a different row still makes a difference.
    fn room(&mut self, how: How, rows: &[&Row]) -> bool {
        if self.count.all() <= MOST {
            return true;
        }
        (how as u8).hash(&mut self.print);
        rows.iter().for_each(|r| print_of(r).hash(&mut self.print));
        match how {
            How::New => self.left_out.new += 1,
            How::Gone => self.left_out.gone += 1,
            How::Changed => self.left_out.changed += 1,
        }
        (self.after, self.how) = (0, None);
        false
    }
    fn add(&mut self, how: How, old: Option<Row>, new: Option<Row>) {
        if self.how != Some(how) {
            self.skip();
            for (a, b) in std::mem::take(&mut self.before) {
                self.show(a, b)
            }
            self.parts.push(Part::Changed { old: vec![], new: vec![] })
        }
        if let Some(Part::Changed { old: a, new: b }) = self.parts.last_mut() {
            a.extend(old);
            b.extend(new)
        }
        (self.how, self.after) = (Some(how), NEAR)
    }
    fn skip(&mut self) {
        if self.skipped > 0 {
            self.parts.push(Part::Skip(std::mem::take(&mut self.skipped)))
        }
    }
    pub fn end(mut self, table: &mut Changed) {
        self.skipped += self.before.len() as u64;
        self.skip();
        table.parts = self.parts;
        table.count = self.count;
        table.left_out = (self.left_out.all() > 0).then(|| (self.left_out, self.print.finish()))
    }
}

pub fn print_of(r: &Row) -> u64 {
    let mut h = DefaultHasher::new();
    for c in &r.cells {
        (c.is as u8, &c.text, &c.formula, c.whole).hash(&mut h)
    }
    h.finish()
}

/// Cuts long values, but so that the first difference can be seen.
fn shorten(old: &mut Row, new: &mut Row) {
    for i in 0..old.cells.len().max(new.cells.len()) {
        let from = match (old.cells.get(i), new.cells.get(i)) {
            (Some(a), Some(b)) if a.text != b.text && a.text.len().max(b.text.len()) > LONGEST => {
                let same = a.text.chars().zip(b.text.chars()).take_while(|(x, y)| x == y).count();
                if same > LONGEST / 2 { same - LONGEST / 10 } else { 0 }
            }
            _ => 0,
        };
        for c in [old.cells.get_mut(i), new.cells.get_mut(i)].into_iter().flatten() {
            cut(c, from)
        }
    }
}
/// Keeps only the interesting part of a long value, with the size and a fingerprint of all of it.
pub fn cut(c: &mut hexcomb_tables::Cell, from: usize) {
    // Every character has at least one byte, so most values need no counting.
    if c.text.len() <= LONGEST {
        return;
    }
    let all = c.text.chars().count();
    if all <= LONGEST {
        return;
    }
    let mut h = DefaultHasher::new();
    c.text.hash(&mut h);
    c.whole = Some((all as u64, h.finish()));
    let part: String = c.text.chars().skip(from).take(LONGEST).collect();
    c.text = format!("{}{part}{}", if from > 0 { "…" } else { "" }, if from + LONGEST < all { "…" } else { "" })
}

/// Compares two lists of rows that have nothing but their order to go by.
///
/// `prints` are the fingerprints of all rows. The rows themselves are read as they are needed, so there are never many in memory.
pub fn by_order(prints: [Vec<u64>; 2], old: &mut dyn Iterator<Item = Row>, new: &mut dyn Iterator<Item = Row>, fold: &mut Fold) {
    let [a, b] = prints;
    let mut input: imara_diff::InternedInput<u64> = Default::default();
    input.update_before(a.into_iter());
    input.update_after(b.into_iter());
    let diff = imara_diff::Diff::compute(imara_diff::Algorithm::Histogram, &input);
    let mut at = 0;
    for h in diff.hunks() {
        for _ in at..h.before.start {
            let (Some(x), Some(y)) = (old.next(), new.next()) else { return };
            fold.same(x, y)
        }
        at = h.before.end;
        let (n, m) = (h.before.len(), h.after.len());
        let (x, y) = ((&mut *old).take(n), (&mut *new).take(m));
        // Too many to find out which became which. They are never in memory together then.
        if n * m > MOST_PAIRS {
            if n == m {
                x.zip(y).for_each(|(a, b)| fold.changed(a, b))
            } else {
                x.for_each(|r| fold.gone(r));
                y.for_each(|r| fold.came(r))
            }
        } else {
            pair(x.collect(), y.collect(), fold)
        }
    }
    while let (Some(x), Some(y)) = (old.next(), new.next()) {
        fold.same(x, y)
    }
}

/// Finds out which of some old rows became which new ones: those that have most in common, without changing their order.
fn pair(old: Vec<Row>, new: Vec<Row>, fold: &mut Fold) {
    let (n, m) = (old.len(), new.len());
    // With at least a third of their cells in common, two rows count as the same one. A single column has nothing to tell them by.
    let alike = |a: &Row, b: &Row| {
        let all = a.cells.iter().zip(&b.cells).filter(|(x, y)| !x.text.is_empty() || !y.text.is_empty()).count();
        let same = a.cells.iter().zip(&b.cells).filter(|(x, y)| x == y && !x.text.is_empty()).count();
        if all < 2 && n == m {
            return 1;
        }
        if same * 3 >= all && same > 0 { 1 + same } else { 0 }
    };
    let mut best = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let s = alike(&old[i], &new[j]);
            let both = if s > 0 { s + best[i + 1][j + 1] } else { 0 };
            best[i][j] = both.max(best[i + 1][j]).max(best[i][j + 1])
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut old, mut new) = (old.into_iter(), new.into_iter());
    while i < n || j < m {
        let (a, b) = (old.as_slice().first(), new.as_slice().first());
        let s = if let (Some(a), Some(b)) = (a, b) { alike(a, b) } else { 0 };
        if s > 0 && best[i][j] == s + best[i + 1][j + 1] {
            if let (Some(a), Some(b)) = (old.next(), new.next()) {
                fold.changed(a, b)
            }
            (i, j) = (i + 1, j + 1)
        } else if i < n && (j == m || best[i][j] == best[i + 1][j]) {
            old.next().into_iter().for_each(|r| fold.gone(r));
            i += 1
        } else {
            new.next().into_iter().for_each(|r| fold.came(r));
            j += 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexcomb_tables::Cell;

    fn row(number: u64, text: &str) -> Row {
        Row { number, cells: text.split(',').map(|t| Cell { text: t.into(), ..Cell::default() }).collect() }
    }
    fn compare(old: &[&str], new: &[&str]) -> Changed {
        let rows = |all: &[&str]| -> Vec<Row> { all.iter().enumerate().map(|(i, t)| row(i as u64 + 1, t)).collect() };
        let (a, b) = (rows(old), rows(new));
        let prints = [&a, &b].map(|all| all.iter().map(print_of).collect());
        let mut fold = Fold::default();
        by_order(prints, &mut a.into_iter(), &mut b.into_iter(), &mut fold);
        let mut c = Changed::default();
        fold.end(&mut c);
        c
    }
    /// One line per part: what it is, and the numbers of its rows.
    fn say(c: &Changed) -> Vec<String> {
        let n = |r: &[Row]| r.iter().map(|r| r.number.to_string()).collect::<Vec<_>>().join(",");
        let one = |p: &Part| match p {
            Part::Skip(n) => format!("skip {n}"),
            Part::Same(all) => format!("same {}", n(&all.iter().map(|p| p.1.clone()).collect::<Vec<_>>())),
            Part::Changed { old, new } => format!("-{} +{}", n(old), n(new)),
        };
        c.parts.iter().map(one).collect()
    }

    #[test]
    fn only_rows_near_a_change_are_shown() {
        let old: Vec<String> = (1..=20).map(|i| format!("{i},tree,{}", i * 2)).collect();
        let mut new = old.clone();
        new[9] = "10,tree,99".into();
        let refs = |v: &[String]| -> Vec<&'static str> { v.iter().map(|s| &*s.clone().leak()).collect() };
        let c = compare(&refs(&old), &refs(&new));
        assert_eq!(say(&c), ["skip 6", "same 7,8,9", "-10 +10", "same 11,12,13", "skip 7"]);
        assert_eq!(c.count, Count { changed: 1, ..Count::default() });
    }

    #[test]
    fn a_changed_row_is_found_next_to_new_and_gone_ones() {
        let c = compare(&["1,apple,3", "2,pear,4"], &["9,fig,7", "1,apple,5", "2,pear,4"]);
        assert_eq!(say(&c), ["- +1", "-1 +2", "same 3"], "the new row comes first, and the apple is still the same row");
        let c = compare(&["1,apple,3", "2,pear,4", "3,fig,5"], &["3,fig,6"]);
        assert_eq!(say(&c), ["-1,2 +", "-3 +1"]);
        let c = compare(&["a", "b"], &["a", "c"]);
        assert_eq!(say(&c), ["same 1", "-2 +2"], "one column");
        let c = compare(&["a,b,c"], &["x,y,z"]);
        assert_eq!(say(&c), ["-1 +", "- +1"], "nothing in common");
        assert!(compare(&["a"], &["a"]).parts == [Part::Skip(1)]);
    }

    /// A table without a key can change in a million rows at once, and they don't fit into memory together.
    #[test]
    fn many_changed_rows_are_read_as_they_are_needed() {
        for (n, m) in [(5000u64, 5000), (5000, 4000)] {
            let (first, second) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
            let shown = std::cell::Cell::new(0);
            let many = |n: u64, seen: &'static str| (0..n).map(move |i| row(i + 1, &format!("{seen}{i}")));
            let prints = [many(n, "a").map(|r| print_of(&r)).collect(), many(m, "b").map(|r| print_of(&r)).collect()];
            let mut old = many(n, "a").inspect(|_| {
                first.set(first.get() + 1);
                shown.set(shown.get().max(i64::abs(first.get() - second.get())))
            });
            let mut new = many(m, "b").inspect(|_| second.set(second.get() + 1));
            let mut fold = Fold::default();
            by_order(prints, &mut old, &mut new, &mut fold);
            assert_eq!((first.get(), second.get()), (n as i64, m as i64));
            if n == m {
                assert!(shown.get() <= 1, "{} old rows were read before the first new one", shown.get());
            }
            assert_eq!(fold.count.all(), if n == m { n } else { n + m });
        }
    }

    #[test]
    fn what_is_left_out_still_counts() {
        let many = |end: &str| -> Vec<String> { (0..700).map(|i| format!("{i},{}", if i == 650 { end } else { "x" })).collect() };
        let see = |v: Vec<String>| {
            let mut f = Fold::default();
            v.iter().enumerate().for_each(|(i, t)| f.came(row(i as u64, t)));
            let mut c = Changed::default();
            f.end(&mut c);
            c
        };
        let (a, b) = (see(many("x")), see(many("y")));
        assert_eq!((a.count.new, a.left_out.unwrap().0.new, a.parts.len()), (700, 200, 1));
        assert_ne!(a.left_out, b.left_out, "a change that nobody sees must not look like none");
        assert_eq!(a.parts, b.parts);
    }

    #[test]
    fn long_values_show_where_they_differ() {
        let long = |end: &str| format!("{}{end}{}", "a".repeat(5000), "z".repeat(5000));
        let (mut a, mut b) = (row(1, &long("one")), row(1, &long("two")));
        shorten(&mut a, &mut b);
        let (x, y) = (&a.cells[0], &b.cells[0]);
        assert!(x.text.contains("aone") && y.text.contains("atwo") && x.text.starts_with('…') && x.text.ends_with('…'));
        assert_eq!((x.text.chars().count(), x.whole.unwrap().0), (LONGEST + 2, 10_003));
        assert_ne!(x.whole, y.whole);
    }
}
