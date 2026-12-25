//! Bringing two changed versions of a text together, and the choices where they disagree.
use crate::{Change, changes};
use hexcomb_text::Text;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Ours,
    Theirs,
}

/// Who changed a part of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Ours,
    Theirs,
    /// Both sides made the same change.
    Same,
    /// Both sides changed it, each in their own way.
    Conflict,
}

/// A part where at least one side differs from the text both started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
    pub how: How,
}

/// What goes into the result for one part.
#[derive(Clone, Debug, PartialEq)]
pub enum Take {
    /// Nobody has decided yet.
    Open,
    One(Side),
    /// Both versions, starting with this side.
    Both(Side),
    /// Text written by the user.
    Own(Text),
}

/// Where a line of the result comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// Nothing is decided here, so this is how it was before.
    Base(usize),
    Ours(usize),
    Theirs(usize),
    Own(usize),
}

/// One line on screen: our version, the result and their version next to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row3 {
    pub ours: Option<usize>,
    pub out: Option<From>,
    pub theirs: Option<usize>,
    pub chunk: Option<usize>,
}

/// Three versions of a text and what is taken from each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merge {
    pub base: Text,
    pub ours: Text,
    pub theirs: Text,
    pub chunks: Vec<Chunk>,
    pub takes: Vec<Take>,
}

/// Inside one conflict, disagreements with at most this many equal lines between them stay together.
const NEAR: usize = 3;

impl Merge {
    /// Takes over everything that only one side changed. What both changed waits for a decision.
    pub fn new(base: Text, ours: Text, theirs: Text) -> Merge {
        let chunks = chunks(&base, &ours, &theirs);
        let takes = chunks.iter().map(|c| start(c.how)).collect();
        Merge { base, ours, theirs, chunks, takes }
    }

    /// How many parts still need a decision.
    pub fn open(&self) -> usize {
        self.takes.iter().filter(|t| **t == Take::Open).count()
    }
    pub fn conflicts(&self) -> usize {
        self.chunks.iter().filter(|c| c.how == How::Conflict).count()
    }

    pub fn side(&self, s: Side) -> &Text {
        match s {
            Side::Ours => &self.ours,
            Side::Theirs => &self.theirs,
        }
    }
    /// The lines one side has in a part.
    pub fn lines_of(&self, chunk: usize, s: Side) -> Range<usize> {
        match s {
            Side::Ours => self.chunks[chunk].ours.clone(),
            Side::Theirs => self.chunks[chunk].theirs.clone(),
        }
    }
    /// The text one side has in a part, exactly as stored.
    pub fn text_of(&self, chunk: usize, s: Side) -> &str {
        self.side(s).slice(self.lines_of(chunk, s))
    }

    /// The result for one part as it stands. Where nothing is decided, that is the text from before.
    pub fn part(&self, chunk: usize) -> String {
        let mut out = String::new();
        match &self.takes[chunk] {
            Take::Open => out.push_str(self.base.slice(self.chunks[chunk].base.clone())),
            Take::One(s) => out.push_str(self.text_of(chunk, *s)),
            Take::Both(s) => [*s, s.other()].into_iter().for_each(|s| add(&mut out, self.text_of(chunk, s))),
            Take::Own(t) => out.push_str(t.raw()),
        }
        out
    }

    /// The finished text, or `None` while something is undecided.
    pub fn result(&self) -> Option<String> {
        (self.open() == 0).then(|| {
            let (mut out, mut at) = (String::with_capacity(self.ours.raw().len().max(self.theirs.raw().len())), 0);
            for (i, c) in self.chunks.iter().enumerate() {
                add(&mut out, self.ours.slice(at..c.ours.start));
                add(&mut out, &self.part(i));
                at = c.ours.end
            }
            add(&mut out, self.ours.slice(at..self.ours.lines()));
            out
        })
    }

    /// Where the lines of the result for one part come from.
    pub fn sources(&self, chunk: usize) -> Vec<From> {
        let of = |s: Side| self.lines_of(chunk, s).map(move |l| if s == Side::Ours { From::Ours(l) } else { From::Theirs(l) });
        match &self.takes[chunk] {
            Take::Open => self.chunks[chunk].base.clone().map(From::Base).collect(),
            Take::One(s) => of(*s).collect(),
            Take::Both(s) => of(*s).chain(of(s.other())).collect(),
            Take::Own(t) => (0..t.lines()).map(From::Own).collect(),
        }
    }

    /// Lines all three up. A part that is empty everywhere still gets a row, so it can be reached.
    pub fn rows(&self) -> Vec<Row3> {
        let (mut out, mut ours, mut theirs) = (vec![], 0, 0);
        let same = |to: usize, ours: &mut usize, theirs: &mut usize, out: &mut Vec<Row3>| {
            while *ours < to {
                out.push(Row3 { ours: Some(*ours), out: Some(From::Ours(*ours)), theirs: Some(*theirs), chunk: None });
                *ours += 1;
                *theirs += 1
            }
        };
        for (i, c) in self.chunks.iter().enumerate() {
            same(c.ours.start, &mut ours, &mut theirs, &mut out);
            let mid = self.sources(i);
            for k in 0..mid.len().max(c.ours.len()).max(c.theirs.len()).max(1) {
                out.push(Row3 { ours: c.ours.clone().nth(k), out: mid.get(k).copied(), theirs: c.theirs.clone().nth(k), chunk: Some(i) })
            }
            (ours, theirs) = (c.ours.end, c.theirs.end)
        }
        same(self.ours.lines(), &mut ours, &mut theirs, &mut out);
        out
    }
}

impl Side {
    pub fn other(self) -> Side {
        if self == Side::Ours { Side::Theirs } else { Side::Ours }
    }
}

/// What is taken before anyone decides.
pub fn start(how: How) -> Take {
    match how {
        How::Ours | How::Same => Take::One(Side::Ours),
        How::Theirs => Take::One(Side::Theirs),
        How::Conflict => Take::Open,
    }
}

/// Adds text on lines of its own, even if what came before had no final line break.
fn add(out: &mut String, part: &str) {
    if !out.is_empty() && !out.ends_with('\n') && !part.is_empty() {
        out.push('\n')
    }
    out.push_str(part)
}

/// Finds the parts where the two sides differ from their common start. Changes that touch belong together, as in Git.
fn chunks(base: &Text, ours: &Text, theirs: &Text) -> Vec<Chunk> {
    let (a, b) = (changes(base, ours), changes(base, theirs));
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    // How far each side's line numbers have moved away from the common text so far.
    let (mut da, mut db) = (0isize, 0isize);
    let grown = |c: &Change| c.new.len() as isize - c.old.len() as isize;
    let to = |l: usize, d: isize| (l as isize + d) as usize;
    while i < a.len() || j < b.len() {
        let first = [a.get(i), b.get(j)].into_iter().flatten().map(|c| c.old.start).min().unwrap_or(0);
        let (mut end, i0, j0, a0, b0) = (first, i, j, da, db);
        loop {
            if let Some(c) = a.get(i).filter(|c| c.old.start <= end) {
                (end, da, i) = (end.max(c.old.end), da + grown(c), i + 1)
            } else if let Some(c) = b.get(j).filter(|c| c.old.start <= end) {
                (end, db, j) = (end.max(c.old.end), db + grown(c), j + 1)
            } else {
                break;
            }
        }
        let c = Chunk {
            base: first..end,
            ours: to(first, a0)..to(end, da),
            theirs: to(first, b0)..to(end, db),
            how: match (i > i0, j > j0) {
                (true, false) => How::Ours,
                (false, true) => How::Theirs,
                _ if ours.slice(to(first, a0)..to(end, da)) == theirs.slice(to(first, b0)..to(end, db)) => How::Same,
                _ => How::Conflict,
            },
        };
        if c.how == How::Conflict { narrow(c, ours, theirs, &mut out) } else { out.push(c) }
    }
    out
}

/// Leaves out of a conflict what both sides agree on, so there is less to decide.
fn narrow(c: Chunk, ours: &Text, theirs: &Text, out: &mut Vec<Chunk>) {
    let (x, y) = (Text::new(ours.slice(c.ours.clone())), Text::new(theirs.slice(c.theirs.clone())));
    let mut parts: Vec<Change> = vec![];
    for d in changes(&x, &y) {
        match parts.last_mut() {
            Some(p) if d.old.start - p.old.end <= NEAR => (p.old.end, p.new.end) = (d.old.end, d.new.end),
            _ => parts.push(d),
        }
    }
    let (mut a, mut b, mut base) = (0, 0, c.base.clone());
    let mut push = |base: Range<usize>, o: Range<usize>, t: Range<usize>, how| {
        let (o, t) = (c.ours.start + o.start..c.ours.start + o.end, c.theirs.start + t.start..c.theirs.start + t.end);
        out.push(Chunk { base, ours: o, theirs: t, how })
    };
    for p in parts {
        if p.old.start > a {
            push(base.start..base.start, a..p.old.start, b..p.new.start, How::Same)
        }
        // What was there before belongs to the first disagreement.
        push(base.clone(), p.old.clone(), p.new.clone(), How::Conflict);
        base = base.end..base.end;
        (a, b) = (p.old.end, p.new.end)
    }
    if x.lines() > a {
        push(base, a..x.lines(), b..y.lines(), How::Same)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn merge(base: &str, ours: &str, theirs: &str) -> Merge {
        Merge::new(Text::new(base), Text::new(ours), Text::new(theirs))
    }
    fn choose(m: &Merge, conflicts: Side) -> String {
        let mut m = m.clone();
        m.takes.iter_mut().filter(|t| **t == Take::Open).for_each(|t| *t = Take::One(conflicts));
        m.result().unwrap()
    }

    /// Whatever the texts are, nothing may be lost, doubled or moved.
    fn check(base: &str, ours: &str, theirs: &str) -> Merge {
        let m = merge(base, ours, theirs);
        let what = format!("{base:?} {ours:?} {theirs:?}");
        for (s, text) in [(Side::Ours, ours), (Side::Theirs, theirs)] {
            let mut all = m.clone();
            all.takes.iter_mut().for_each(|t| *t = Take::One(s));
            assert_eq!(all.result().unwrap(), text, "taking everything from one side gives that side: {what}");
        }
        let rows = m.rows();
        assert_eq!(rows.iter().filter_map(|r| r.ours).collect::<Vec<_>>(), (0..m.ours.lines()).collect::<Vec<_>>(), "{what}");
        assert_eq!(rows.iter().filter_map(|r| r.theirs).collect::<Vec<_>>(), (0..m.theirs.lines()).collect::<Vec<_>>(), "{what}");
        for r in rows.iter().filter(|r| r.chunk.is_none()) {
            assert_eq!(m.ours.raw_line(r.ours.unwrap()), m.theirs.raw_line(r.theirs.unwrap()), "{what}");
        }
        for (i, c) in m.chunks.iter().enumerate() {
            assert!(rows.iter().any(|r| r.chunk == Some(i)), "every part can be reached: {what}");
            assert_eq!(c.how == How::Same, m.text_of(i, Side::Ours) == m.text_of(i, Side::Theirs), "{what}");
        }
        if ours == base {
            assert_eq!(m.result().as_deref(), Some(theirs), "{what}");
        }
        if theirs == base {
            assert_eq!(m.result().as_deref(), Some(ours), "{what}");
        }
        if ours == theirs {
            assert_eq!(m.result().as_deref(), Some(ours), "{what}");
        }
        m
    }

    fn numbers() -> impl FnMut(usize) -> usize {
        let mut seed = 11u64;
        move |n| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % n as u64) as usize
        }
    }

    #[test]
    fn nothing_is_lost_whatever_the_texts_are() {
        let mut next = numbers();
        for _ in 0..4000 {
            let mut make =
                || (0..next(12)).map(|_| ["a\n", "b\n", "c\n", "\n", "d\r\n"][next(5)]).collect::<String>() + ["", "a", "end"][next(3)];
            let (a, b, c) = (make(), make(), make());
            check(&a, &b, &c);
        }
    }

    /// Real Git is the referee. Every line is different here, so there is only one right way to compare the texts.
    #[test]
    fn agrees_with_git() {
        let dir = std::env::temp_dir().join(format!("hexcomb-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |n: &str, t: &str| std::fs::write(dir.join(n), t).unwrap();
        let mut next = numbers();
        let (mut clean, mut torn) = (0, 0);
        for round in 0..60 {
            let base: Vec<String> = (0..4 + next(24)).map(|i| format!("line {i}\n")).collect();
            let mut change = |who: &str| {
                let mut out = String::new();
                for (i, l) in base.iter().enumerate() {
                    // Half of the rounds have few changes, so that some come together without a conflict.
                    match next(if round % 2 == 0 { 9 } else { 45 }) {
                        0 => out.push_str(&format!("{who} instead of {i}\n")),
                        1 => {}
                        2 => out.push_str(&format!("{l}{who} after {i}\n")),
                        // Now and then both sides do the same thing.
                        3 if i % 3 == 0 => out.push_str(&format!("both changed {i}\n")),
                        _ => out.push_str(l),
                    }
                }
                out
            };
            let (ours, theirs, base) = (change("ours"), change("theirs"), base.concat());
            let m = check(&base, &ours, &theirs);
            [("base", &base), ("ours", &ours), ("theirs", &theirs)].iter().for_each(|(n, t)| file(n, t));
            let git = |how: &[&str]| {
                let o =
                    Command::new("git").current_dir(&dir).args(["merge-file", "-p"]).args(how).args(["ours", "base", "theirs"]).output();
                let o = o.unwrap();
                (o.status.code(), String::from_utf8(o.stdout).unwrap())
            };
            assert_eq!(git(&["--ours"]).1, choose(&m, Side::Ours), "round {round}");
            assert_eq!(git(&["--theirs"]).1, choose(&m, Side::Theirs), "round {round}");
            let (code, text) = git(&[]);
            // Git joins conflicts that are close together. Hexcomb keeps them apart, so each can be decided on its own.
            let found = code.unwrap() as usize;
            assert!(found <= m.open() && (found == 0) == (m.open() == 0), "{found}, not {}\n{base}\n{ours}\n{theirs}", m.open());
            if m.open() == 0 {
                assert_eq!(Some(text), m.result(), "round {round}");
                clean += 1
            } else {
                torn += 1
            }
        }
        assert!(clean > 8 && torn > 25, "both kinds were tried: {clean} and {torn}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_decision_can_be_one_side_both_or_your_own_words() {
        let mut m = merge("1\n2\n3\n", "1\ntwo\n3\n", "1\nzwei\n3\nvier\n");
        assert_eq!((m.open(), m.conflicts(), m.result()), (1, 1, None));
        let mut with = |t: Take| {
            m.takes[0] = t;
            m.result().unwrap()
        };
        assert_eq!(with(Take::One(Side::Ours)), "1\ntwo\n3\nvier\n", "what only they changed comes along");
        assert_eq!(with(Take::Both(Side::Ours)), "1\ntwo\nzwei\n3\nvier\n");
        assert_eq!(with(Take::Both(Side::Theirs)), "1\nzwei\ntwo\n3\nvier\n");
        assert_eq!(with(Take::Own(Text::new("2 or deux\n"))), "1\n2 or deux\n3\nvier\n");
        assert_eq!(with(Take::Own(Text::new(""))), "1\n3\nvier\n");
        m.takes[1] = Take::One(Side::Ours);
        m.takes[0] = Take::One(Side::Theirs);
        assert_eq!(m.result().unwrap(), "1\nzwei\n3\n", "a change that was taken over can be left out again");
    }

    #[test]
    fn a_missing_final_line_break_never_joins_two_lines() {
        let mut m = merge("a", "a\nours", "a\ntheirs");
        m.takes.iter_mut().filter(|t| **t == Take::Open).for_each(|t| *t = Take::Both(Side::Ours));
        assert_eq!(m.result().unwrap(), "a\nours\ntheirs");
    }

    #[test]
    fn a_conflict_is_only_as_large_as_the_disagreement() {
        let middle = "same 1\nsame 2\nsame 3\nsame 4\n";
        let m = merge("old\n", &format!("a\n{middle}b\n"), &format!("x\n{middle}y\n"));
        assert_eq!(m.chunks.iter().map(|c| c.how).collect::<Vec<_>>(), [How::Conflict, How::Same, How::Conflict]);
        let m = merge("old\n", "a\nsame\nb\n", "x\nsame\ny\n");
        assert_eq!(m.chunks.len(), 1, "a single equal line in between isn't worth two decisions");
    }
}
