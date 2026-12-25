//! Differences between two texts: which lines changed, how to line them up, and which words differ.
//!
//! This crate must never read files or run Git. It works only on the texts it is given.
mod merge;

pub use merge::{Chunk, From, How, Merge, Row3, Side, Take, start};

use hexcomb_text::Text;
use imara_diff::{Algorithm, Diff, InternedInput};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Some lines of the old text that became some lines of the new one. Either side may be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// One line on screen. In a side-by-side view both sides may be present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub old: Option<usize>,
    pub new: Option<usize>,
    /// Which change this row belongs to. `None` means the line is the same on both sides.
    pub change: Option<usize>,
}

/// Finds the changed lines. A missing line break at the end of a file counts as a change, as it does in Git.
pub fn changes(old: &Text, new: &Text) -> Vec<Change> {
    let mut input: InternedInput<&str> = InternedInput::default();
    input.update_before((0..old.lines()).map(|i| old.raw_line(i)));
    input.update_after((0..new.lines()).map(|i| new.raw_line(i)));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .map(|h| Change { old: h.before.start as usize..h.before.end as usize, new: h.after.start as usize..h.after.end as usize })
        .collect()
}

/// Lines both texts up in two columns, with changed lines next to each other.
pub fn side_by_side(changes: &[Change], old_lines: usize) -> Vec<Row> {
    rows(changes, old_lines, |c, i, out| {
        for k in 0..c.old.len().max(c.new.len()) {
            out.push(Row { old: c.old.clone().nth(k), new: c.new.clone().nth(k), change: Some(i) });
        }
    })
}

/// Puts both texts in one column: the old lines of each change, then the new ones.
pub fn unified(changes: &[Change], old_lines: usize) -> Vec<Row> {
    rows(changes, old_lines, |c, i, out| {
        out.extend(c.old.clone().map(|l| Row { old: Some(l), new: None, change: Some(i) }));
        out.extend(c.new.clone().map(|l| Row { old: None, new: Some(l), change: Some(i) }));
    })
}

fn rows(changes: &[Change], old_lines: usize, mut add: impl FnMut(&Change, usize, &mut Vec<Row>)) -> Vec<Row> {
    let (mut out, mut old, mut new) = (vec![], 0, 0);
    let same = |to: usize, old: &mut usize, new: &mut usize, out: &mut Vec<Row>| {
        while *old < to {
            out.push(Row { old: Some(*old), new: Some(*new), change: None });
            *old += 1;
            *new += 1;
        }
    };
    for (i, c) in changes.iter().enumerate() {
        same(c.old.start, &mut old, &mut new, &mut out);
        add(c, i, &mut out);
        (old, new) = (c.old.end, c.new.end);
    }
    same(old_lines, &mut old, &mut new, &mut out);
    out
}

/// The parts of two versions of a line that differ, as byte ranges. Empty if the lines have too little in common for that to help.
pub fn words(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old.len() + new.len() > 4000 {
        return (vec![], vec![]);
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_word_bounds().collect(), new.split_word_bounds().collect());
    let mut input: InternedInput<&str> = InternedInput::default();
    input.update_before(a.iter().copied());
    input.update_after(b.iter().copied());
    let diff = Diff::compute(Algorithm::Myers, &input);
    let marks = |parts: &[&str], gone: &dyn Fn(u32) -> bool| {
        let (mut out, mut at, mut kept): (Vec<Range<usize>>, usize, usize) = (vec![], 0, 0);
        for (i, p) in parts.iter().enumerate() {
            let end = at + p.len();
            if gone(i as u32) {
                match out.last_mut() {
                    Some(l) if l.end == at => l.end = end,
                    _ => out.push(at..end),
                }
            } else {
                kept += p.trim().len();
            }
            at = end;
        }
        (out, kept)
    };
    let ((x, kept), (y, _)) = (marks(&a, &|i| diff.is_removed(i)), marks(&b, &|i| diff.is_added(i)));
    if kept * 4 < old.trim().len().max(new.trim().len()) { (vec![], vec![]) } else { (x, y) }
}

/// The old text with only some of the changes made. This is how part of a file is staged.
pub fn apply<'a>(old: &Text, new: &Text, chosen: impl IntoIterator<Item = &'a Change>) -> String {
    let (mut out, mut at) = (String::with_capacity(old.raw().len().max(new.raw().len())), 0);
    for c in chosen {
        out.push_str(old.slice(at..c.old.start));
        let part = new.slice(c.new.clone());
        // A chosen part may end where the other text had no final line break. Lines must not run together.
        if !out.is_empty() && !out.ends_with('\n') && !part.is_empty() {
            out.push('\n');
        }
        out.push_str(part);
        at = c.old.end;
        if !out.is_empty() && !out.ends_with('\n') && at < old.lines() {
            out.push('\n');
        }
    }
    out.push_str(old.slice(at..old.lines()));
    out
}

/// The new text with one of its changes taken back.
pub fn without(old: &Text, new: &Text, c: &Change) -> String {
    let mut out = new.slice(0..c.new.start).to_string();
    for part in [old.slice(c.old.clone()), new.slice(c.new.end..new.lines())] {
        // Either text may end without a line break. In the middle, lines must not run together.
        if !out.is_empty() && !out.ends_with('\n') && !part.is_empty() {
            out.push('\n')
        }
        out.push_str(part)
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Text {
        Text::new(s)
    }

    /// Whatever the texts are, the rows must contain each of them exactly, and all changes together must give the new text.
    fn check(a: &str, b: &str) {
        let (old, new) = (t(a), t(b));
        let c = changes(&old, &new);
        for r in [side_by_side(&c, old.lines()), unified(&c, old.lines())] {
            assert_eq!(r.iter().filter_map(|r| r.old).collect::<Vec<_>>(), (0..old.lines()).collect::<Vec<_>>());
            assert_eq!(r.iter().filter_map(|r| r.new).collect::<Vec<_>>(), (0..new.lines()).collect::<Vec<_>>());
            for r in r.iter().filter(|r| r.change.is_none()) {
                assert_eq!(old.raw_line(r.old.unwrap()), new.raw_line(r.new.unwrap()));
            }
        }
        assert_eq!(apply(&old, &new, &c), b, "{a:?} to {b:?}");
        assert_eq!(apply(&old, &new, []), a);
        // Taking back all changes one after the other gives the old text, whichever comes first.
        for last in [false, true] {
            let (mut now, mut steps) = (new.clone(), 0);
            while let Some(c) = { if last { changes(&old, &now).pop() } else { changes(&old, &now).into_iter().next() } } {
                now = Text::new(without(&old, &now, &c));
                steps += 1;
                assert!(steps <= old.lines() + new.lines() + 1, "{a:?} to {b:?} never ends");
            }
            assert_eq!(now.raw(), a, "from {b:?}");
        }
    }

    #[test]
    fn both_texts_can_always_be_rebuilt() {
        for (a, b) in
            [("", ""), ("", "a\n"), ("a", ""), ("a", "a\n"), ("a\nb\n", "a\nb"), ("a\r\n", "a\n"), ("1\n2\n3\n4\n", "0\n1\n3!\n4\n5\n")]
        {
            check(a, b);
        }
        let mut seed = 3u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..1500 {
            let mut make = || {
                (0..next(14)).map(|_| ["a\n", "b\n", "c\n", "\n", "d\r\n"][next(5) as usize]).collect::<String>()
                    + ["", "a", "end"][next(3) as usize]
            };
            let (a, b) = (make(), make());
            check(&a, &b);
        }
    }

    #[test]
    fn one_change_can_be_taken_without_the_others() {
        let (a, b) = (t("1\n2\n3\n4\n5\n"), t("1\ntwo\n3\n4\nfive\nsix"));
        let c = changes(&a, &b);
        assert_eq!(c.len(), 2);
        assert_eq!(apply(&a, &b, [&c[0]]), "1\ntwo\n3\n4\n5\n");
        assert_eq!(apply(&a, &b, [&c[1]]), "1\n2\n3\n4\nfive\nsix");
    }

    #[test]
    fn words_mark_only_what_differs() {
        let (o, n) = ("return Err(Error::Full);", "return Err(Error::RowFull { limit });");
        let (x, y) = words(o, n);
        assert_eq!(x.iter().map(|r| &o[r.clone()]).collect::<Vec<_>>(), ["Full"]);
        assert!(y.iter().map(|r| &n[r.clone()]).collect::<String>().starts_with("RowFull"));
        assert_eq!(words("alpha beta", "something else entirely"), (vec![], vec![]));
    }
}
