use crate::{byte_at, width};
use unicode_segmentation::UnicodeSegmentation;

/// A place in the text: a line, and a byte within it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up(usize),
    Down(usize),
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Top,
    Bottom,
}

#[derive(Clone, Debug)]
struct Edit {
    at: Pos,
    removed: String,
    added: String,
    /// Where the caret was before, so undo puts it back.
    caret: Pos,
    /// Edits with the same group are undone together.
    group: u32,
}

/// Text being edited, with a caret, a selection and undo.
#[derive(Clone, Debug)]
pub struct Buffer {
    lines: Vec<String>,
    crlf: bool,
    pub caret: Pos,
    anchor: Option<Pos>,
    /// The column Up and Down try to keep.
    column: Option<usize>,
    done: Vec<Edit>,
    undone: Vec<Edit>,
    group: u32,
    typing: bool,
    /// How many edits were in place at the last save. `None` once that state can't be reached again.
    saved: Option<usize>,
    /// Goes up with every change, so others can tell their view is out of date.
    pub version: u64,
}

impl Buffer {
    pub fn new(raw: &str) -> Self {
        let crlf = raw.contains('\n') && raw.split_inclusive('\n').all(|l| !l.ends_with('\n') || l.ends_with("\r\n"));
        let lines = raw.split('\n').map(|l| if crlf { l.strip_suffix('\r').unwrap_or(l) } else { l }.to_string()).collect();
        Buffer {
            lines,
            crlf,
            caret: Pos::default(),
            anchor: None,
            column: None,
            done: vec![],
            undone: vec![],
            group: 0,
            typing: false,
            saved: Some(0),
            version: 0,
        }
    }

    /// The whole text with its original kind of line ending.
    pub fn text(&self) -> String {
        self.lines.join(if self.crlf { "\r\n" } else { "\n" })
    }

    /// The text with plain line endings, for colouring.
    pub fn plain(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn dirty(&self) -> bool {
        self.saved != Some(self.done.len())
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.done.len());
        self.typing = false;
    }

    /// The selected range, in order, if anything is selected.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        self.anchor.filter(|a| *a != self.caret).map(|a| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn selected(&self) -> Option<String> {
        self.selection().map(|(a, b)| self.between(a, b))
    }

    pub fn select_none(&mut self) {
        self.anchor = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        self.caret = self.end();
        self.typing = false;
    }

    /// Puts the caret on a line and column (both counted from 0), staying inside the text.
    pub fn go_to(&mut self, line: usize, column: usize) {
        let line = line.min(self.lines.len() - 1);
        self.caret = Pos { line, at: byte_at(&self.lines[line], column) };
        (self.anchor, self.column, self.typing) = (None, None, false);
    }

    /// The nearest place that exists, for one that was noted before the text changed.
    fn inside(&self, p: Pos) -> Pos {
        let Some(l) = self.lines.get(p.line) else { return self.end() };
        Pos { line: p.line, at: l.floor_char_boundary(p.at) }
    }

    pub fn select(&mut self, from: Pos, to: Pos) {
        self.anchor = Some(self.inside(from));
        self.caret = self.inside(to);
        (self.column, self.typing) = (None, false);
    }

    /// Where the selection started, or the caret if nothing is selected.
    pub fn start(&self) -> Pos {
        self.anchor.unwrap_or(self.caret)
    }

    /// Selects the word under the caret, or the run of spaces or signs there.
    pub fn select_word(&mut self) {
        let (l, at) = (&self.lines[self.caret.line], self.caret.at);
        let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else { 1 + u8::from(c.is_whitespace()) };
        let Some(k) = l[at..].chars().next().or(l.chars().next_back()).map(kind) else { return };
        let from = l[..at].char_indices().rev().take_while(|c| kind(c.1) == k).last().map_or(at, |c| c.0);
        let to = l[at..].char_indices().find(|c| kind(c.1) != k).map_or(l.len(), |c| at + c.0);
        let line = self.caret.line;
        self.select(Pos { line, at: from }, Pos { line, at: to })
    }

    /// Selects the caret's line, with the line break if there is one.
    pub fn select_line(&mut self) {
        let line = self.caret.line;
        let to = if line + 1 < self.lines.len() { Pos { line: line + 1, at: 0 } } else { self.end() };
        self.select(Pos { line, at: 0 }, to)
    }

    fn end(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos { line, at: self.lines[line].len() }
    }

    fn between(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            return self.lines[a.line][a.at..b.at].to_string();
        }
        let mut out = self.lines[a.line][a.at..].to_string();
        for l in &self.lines[a.line + 1..b.line] {
            out.push('\n');
            out.push_str(l);
        }
        out.push('\n');
        out.push_str(&self.lines[b.line][..b.at]);
        out
    }

    /// The one place the text changes. Returns where the added text ends.
    fn swap(&mut self, at: Pos, removed: &str, added: &str) -> Pos {
        let gone = removed.matches('\n').count();
        let end = Pos {
            line: at.line + gone,
            at: if gone == 0 { at.at + removed.len() } else { removed.len() - removed.rfind('\n').unwrap() - 1 },
        };
        let tail = self.lines[end.line][end.at..].to_string();
        let mut parts: Vec<String> = added.split('\n').map(str::to_string).collect();
        parts[0].insert_str(0, &self.lines[at.line][..at.at]);
        let last = Pos { line: at.line + parts.len() - 1, at: parts.last().unwrap().len() };
        parts.last_mut().unwrap().push_str(&tail);
        self.lines.splice(at.line..=end.line, parts);
        self.version += 1;
        last
    }

    fn change(&mut self, from: Pos, to: Pos, added: &str) {
        let removed = self.between(from, to);
        if removed.is_empty() && added.is_empty() {
            return;
        }
        if self.saved.is_some_and(|s| s > self.done.len()) {
            self.saved = None;
        }
        let caret = self.caret;
        self.caret = self.swap(from, &removed, added);
        self.done.push(Edit { at: from, removed, added: added.to_string(), caret, group: self.group });
        self.undone.clear();
        (self.anchor, self.column) = (None, None);
    }

    fn new_group(&mut self) {
        self.group += 1;
        self.typing = false;
    }

    /// Types one character. A run of typed letters is undone as one step.
    pub fn type_char(&mut self, c: char) {
        if !self.typing || self.selection().is_some() || c == ' ' {
            self.new_group();
        }
        let (mut a, b) = self.selection().unwrap_or((self.caret, self.caret));
        // What closes a block belongs one level further out than what is in it.
        let before = &self.lines[a.line][..a.at];
        if matches!(c, '}' | ')' | ']') && a == b && !before.is_empty() && before.trim_matches([' ', '\t']).is_empty() {
            a.at = before.strip_suffix(self.indent()).map_or(a.at, str::len)
        }
        self.change(a, b, c.encode_utf8(&mut [0; 4]));
        self.typing = true;
    }

    /// Replaces the selection, or inserts at the caret.
    pub fn insert(&mut self, s: &str) {
        self.new_group();
        let (a, b) = self.selection().unwrap_or((self.caret, self.caret));
        self.change(a, b, &s.replace("\r\n", "\n").replace('\r', "\n"));
    }

    /// Makes this the same as another text, as one step that can be undone. Only the lines that differ are touched, and the caret goes
    /// to the first of them.
    pub fn turn_into(&mut self, raw: &str) {
        let to: Vec<&str> = raw.split('\n').map(|l| if self.crlf { l.strip_suffix('\r').unwrap_or(l) } else { l }).collect();
        let (n, m) = (self.lines.len(), to.len());
        let first = self.lines.iter().zip(&to).take_while(|(a, b)| a == b).count();
        if first == n && n == m {
            return;
        }
        let rest = n.min(m) - first;
        let last = self.lines.iter().rev().zip(to.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
        let (gone, new) = (first..n - last, &to[first..m - last]);
        let start = Pos { line: first, at: 0 };
        let end_of = |b: &Self, line: usize| Pos { line, at: b.lines[line].len() };
        self.new_group();
        match (gone.is_empty(), new.is_empty()) {
            // Between two lines, one line break comes or goes with the lines.
            (true, _) if first < n => self.change(start, start, &(new.join("\n") + "\n")),
            (true, _) => self.change(self.end(), self.end(), &format!("\n{}", new.join("\n"))),
            (false, true) if gone.end < n => self.change(start, Pos { line: gone.end, at: 0 }, ""),
            (false, true) => self.change(end_of(self, first - 1), self.end(), ""),
            (false, false) => self.change(start, end_of(self, gone.end - 1), &new.join("\n")),
        }
        self.caret = Pos { line: first.min(self.lines.len() - 1), at: 0 }
    }

    /// Starts a new line with the same indentation, one level deeper after an opening bracket.
    pub fn new_line(&mut self) {
        let at = self.selection().map_or(self.caret, |s| s.0);
        let before = &self.lines[at.line][..at.at];
        let mut indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if before.trim_end().ends_with(['{', '(', '[', ':']) {
            indent.push_str(self.indent());
        }
        self.insert(&format!("\n{indent}"));
    }

    /// What this file uses for one level of indentation.
    pub fn indent(&self) -> &'static str {
        let mut two = false;
        for l in self.lines.iter().take(400) {
            if l.starts_with('\t') {
                return "\t";
            }
            let n = l.len() - l.trim_start_matches(' ').len();
            if n > 0 && n < l.len() && n % 4 == 2 {
                two = true;
            }
        }
        if two { "  " } else { "    " }
    }

    pub fn backspace(&mut self) {
        self.erase(Move::Left)
    }

    pub fn delete(&mut self) {
        self.erase(Move::Right)
    }

    /// Deletes the selection, or everything up to where a move would land.
    pub fn erase(&mut self, m: Move) {
        self.new_group();
        let (a, b) = self.selection().unwrap_or_else(|| {
            let to = self.target(m);
            (self.caret.min(to), self.caret.max(to))
        });
        self.change(a, b, "");
    }

    pub fn cut(&mut self) -> String {
        if self.selection().is_none() {
            let line = self.caret.line;
            let text = format!("{}\n", self.lines[line]);
            self.delete_line();
            return text;
        }
        let text = self.selected().unwrap_or_default();
        self.erase(Move::Left);
        text
    }

    pub fn delete_line(&mut self) {
        self.new_group();
        let l = self.caret.line;
        let column = width(&self.lines[l][..self.caret.at]);
        let (a, b) = if l + 1 < self.lines.len() {
            (Pos { line: l, at: 0 }, Pos { line: l + 1, at: 0 })
        } else if l > 0 {
            (Pos { line: l - 1, at: self.lines[l - 1].len() }, self.end())
        } else {
            (Pos::default(), self.end())
        };
        self.change(a, b, "");
        let line = l.min(self.lines.len() - 1);
        self.caret = Pos { line, at: byte_at(&self.lines[line], column) };
    }

    pub fn duplicate_line(&mut self) {
        self.new_group();
        let (l, caret) = (self.caret.line, self.caret);
        let end = Pos { line: l, at: self.lines[l].len() };
        let copy = format!("\n{}", self.lines[l]);
        self.change(end, end, &copy);
        self.caret = Pos { line: l + 1, at: caret.at };
    }

    /// The lines touched by the selection, or the caret's line.
    fn touched(&self) -> (usize, usize) {
        self.selection()
            .map_or((self.caret.line, self.caret.line), |(a, b)| (a.line, if b.at == 0 && b.line > a.line { b.line - 1 } else { b.line }))
    }

    /// Rewrites whole lines as one undo step and keeps them selected.
    fn rewrite(&mut self, first: usize, last: usize, f: impl Fn(&str) -> String) {
        self.new_group();
        let had = self.selection().is_some();
        let (caret, before) = (self.caret, self.lines[self.caret.line].len());
        let new = self.lines[first..=last].iter().map(|l| f(l)).collect::<Vec<_>>().join("\n");
        self.change(Pos { line: first, at: 0 }, Pos { line: last, at: self.lines[last].len() }, &new);
        if had {
            self.anchor = Some(Pos { line: first, at: 0 });
        } else {
            let line = &self.lines[caret.line];
            let mut at = (caret.at + line.len()).saturating_sub(before).min(line.len());
            while !line.is_char_boundary(at) {
                at -= 1;
            }
            self.caret = Pos { line: caret.line, at };
        }
    }

    /// Tab: indents selected lines, or inserts one level of indentation.
    pub fn tab(&mut self) {
        let step = self.indent();
        if self.selection().is_none() {
            return self.insert(step);
        }
        let (a, b) = self.touched();
        self.rewrite(a, b, |l| if l.is_empty() { String::new() } else { format!("{step}{l}") });
    }

    pub fn untab(&mut self) {
        let step = self.indent();
        let (a, b) = self.touched();
        self.rewrite(a, b, |l| l.strip_prefix(step).unwrap_or_else(|| l.trim_start_matches(' ')).to_string());
    }

    /// Adds a line comment to the touched lines, or removes it if they all have one.
    pub fn toggle_comment(&mut self, mark: &str) {
        let (a, b) = self.touched();
        let used: Vec<&String> = self.lines[a..=b].iter().filter(|l| !l.trim().is_empty()).collect();
        let on = !used.is_empty() && used.iter().all(|l| l.trim_start().starts_with(mark));
        // Other kinds of spaces take more bytes, so what is common to all lines could end in the middle of one.
        let depth = used.iter().map(|l| l.len() - l.trim_start_matches([' ', '\t']).len()).min().unwrap_or(0);
        self.rewrite(a, b, |l| {
            if l.trim().is_empty() {
                l.to_string()
            } else if on {
                let i = l.find(mark).unwrap();
                let rest = &l[i + mark.len()..];
                format!("{}{}", &l[..i], rest.strip_prefix(' ').unwrap_or(rest))
            } else {
                format!("{}{mark} {}", &l[..depth], &l[depth..])
            }
        });
    }

    pub fn undo(&mut self) -> bool {
        self.replay(true)
    }

    pub fn redo(&mut self) -> bool {
        self.replay(false)
    }

    fn replay(&mut self, back: bool) -> bool {
        self.typing = false;
        let Some(group) = (if back { self.done.last() } else { self.undone.last() }).map(|e| e.group) else { return false };
        while let Some(e) = if back { self.done.pop_if(|e| e.group == group) } else { self.undone.pop_if(|e| e.group == group) } {
            if back {
                self.swap(e.at, &e.added, &e.removed);
                self.caret = e.caret;
                self.undone.push(e);
            } else {
                self.caret = self.swap(e.at, &e.removed, &e.added);
                self.done.push(e);
            }
        }
        (self.anchor, self.column) = (None, None);
        true
    }

    fn target(&self, m: Move) -> Pos {
        let Pos { line, at } = self.caret;
        let text = &self.lines[line];
        let vertical = |line: usize| Pos { line, at: byte_at(&self.lines[line], self.column.unwrap_or_else(|| width(&text[..at]))) };
        match m {
            Move::Left if at > 0 => Pos { line, at: text[..at].grapheme_indices(true).next_back().map_or(0, |g| g.0) },
            Move::Left if line > 0 => Pos { line: line - 1, at: self.lines[line - 1].len() },
            Move::Right if at < text.len() => Pos { line, at: at + text[at..].graphemes(true).next().map_or(0, str::len) },
            Move::Right if line + 1 < self.lines.len() => Pos { line: line + 1, at: 0 },
            Move::Left | Move::Right => self.caret,
            Move::WordLeft if at == 0 => self.target(Move::Left),
            Move::WordLeft => Pos { line, at: text[..at].split_word_bound_indices().rfind(|w| !w.1.trim().is_empty()).map_or(0, |w| w.0) },
            Move::WordRight if at == text.len() => self.target(Move::Right),
            Move::WordRight => Pos {
                line,
                at: text[at..].split_word_bound_indices().find(|w| !w.1.trim().is_empty()).map_or(text.len(), |w| at + w.0 + w.1.len()),
            },
            Move::Up(n) if line == 0 && n > 0 => Pos::default(),
            Move::Up(n) => vertical(line.saturating_sub(n)),
            Move::Down(n) if line + 1 == self.lines.len() && n > 0 => self.end(),
            Move::Down(n) => vertical((line + n).min(self.lines.len() - 1)),
            Move::LineStart => {
                let first = text.len() - text.trim_start().len();
                Pos { line, at: if at == first { 0 } else { first } }
            }
            Move::LineEnd => Pos { line, at: text.len() },
            Move::Top => Pos::default(),
            Move::Bottom => self.end(),
        }
    }

    /// Moves the caret. With `select`, the text passed over is selected.
    pub fn go(&mut self, m: Move, select: bool) {
        let vertical = matches!(m, Move::Up(_) | Move::Down(_));
        if vertical && self.column.is_none() {
            self.column = Some(width(&self.lines[self.caret.line][..self.caret.at]));
        }
        let edge = if select { None } else { self.selection() };
        let to = match (m, edge) {
            (Move::Left, Some((a, _))) => a,
            (Move::Right, Some((_, b))) => b,
            _ => self.target(m),
        };
        if select {
            self.anchor = self.anchor.or(Some(self.caret));
        } else {
            self.anchor = None;
        }
        self.caret = to;
        self.typing = false;
        if !vertical {
            self.column = None;
        }
    }

    /// Finds text from the caret onwards or backwards, going round the end, and selects it.
    /// Capital letters matter only if the search has any.
    pub fn find(&mut self, what: &str, forward: bool, again: bool) -> bool {
        if what.is_empty() {
            return false;
        }
        let exact = what.chars().any(char::is_uppercase);
        let n = self.lines.len();
        let (a, b) = self.selection().unwrap_or((self.caret, self.caret));
        let from = if forward == again { b } else { a };
        for step in 0..=n {
            let line = if forward { (from.line + step) % n } else { (from.line + 2 * n - step) % n };
            let hits = matches(&self.lines[line], what, exact);
            let ahead = |h: &(usize, usize)| step > 0 || h.0 >= from.at;
            let behind = |h: &(usize, usize)| step > 0 || h.1 <= from.at;
            let hit = if forward { hits.into_iter().find(ahead) } else { hits.into_iter().rfind(behind) };
            if let Some((s, e)) = hit {
                self.select(Pos { line, at: s }, Pos { line, at: e });
                return true;
            }
        }
        false
    }
}

/// Where `what` appears in a line, as byte ranges.
fn matches(line: &str, what: &str, exact: bool) -> Vec<(usize, usize)> {
    if exact {
        return line.match_indices(what).map(|(i, m)| (i, i + m.len())).collect();
    }
    let want: Vec<char> = what.chars().flat_map(char::to_lowercase).collect();
    let starts_here = |i: usize| {
        let mut left = want.as_slice();
        for (j, c) in line[i..].char_indices() {
            for l in c.to_lowercase() {
                left = left.strip_prefix(&[l])?;
            }
            if left.is_empty() {
                return Some((i, i + j + c.len_utf8()));
            }
        }
        None
    };
    line.char_indices().filter_map(|(i, _)| starts_here(i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(b: &Buffer) -> (usize, usize) {
        (b.caret.line, b.caret.at)
    }

    #[test]
    fn a_text_becomes_another_one_in_a_single_step() {
        let texts = ["", "\n", "a", "a\n", "a\nb", "a\nb\n", "b\na\nb\n", "a\n\nb\n\n", "x\ny\nz", "a\nx\nb\n", "\n\n\n", "é\nb"];
        for a in texts {
            for b in texts {
                for (a, b) in [(a.to_string(), b.to_string()), (a.replace('\n', "\r\n"), b.replace('\n', "\r\n"))] {
                    let mut t = Buffer::new(&a);
                    let ours = |t: &Buffer| t.text().replace("\r\n", "\n");
                    t.turn_into(&b);
                    assert_eq!(ours(&t), b.replace("\r\n", "\n"), "{a:?} to {b:?}");
                    assert_eq!(t.dirty(), a != b);
                    assert!(t.caret.line < t.lines().len());
                    t.undo();
                    assert_eq!((t.text(), t.dirty()), (a, false), "back from {b:?}");
                }
            }
        }
    }

    #[test]
    fn any_text_comes_back_unchanged() {
        for t in ["", "a", "a\n", "a\r\nb\r\n", "a\r\nb\n", "\n\n", "a\rb\n", "tab\there\n漢字"] {
            assert_eq!(Buffer::new(t).text(), t, "{t:?}");
        }
    }

    #[test]
    fn typing_undoes_by_word_and_knows_when_it_matches_the_file() {
        let mut b = Buffer::new("end\n");
        "hi there".chars().for_each(|c| b.type_char(c));
        assert_eq!(b.text(), "hi thereend\n");
        assert!(b.dirty());
        b.undo();
        assert_eq!(b.text(), "hiend\n");
        b.undo();
        assert!(!b.dirty(), "undoing everything is the same as the saved file");
        b.redo();
        b.mark_saved();
        b.undo();
        assert!(b.dirty());
        b.type_char('x');
        assert!(b.dirty());
        b.undo();
        assert!(b.dirty(), "the saved state can no longer be reached");
    }

    #[test]
    fn windows_line_endings_survive_editing() {
        let mut b = Buffer::new("a {\r\nb\r\n");
        b.go(Move::LineEnd, false);
        b.new_line();
        b.insert("x\r\ny");
        assert_eq!(b.text(), "a {\r\n    x\r\ny\r\nb\r\n");
    }

    #[test]
    fn moving_keeps_the_column_and_never_splits_a_character() {
        let mut b = Buffer::new("abcdef\né\n漢字漢字");
        b.go_to(0, 5);
        b.go(Move::Down(1), false);
        assert_eq!(at(&b), (1, 2));
        b.go(Move::Down(1), false);
        assert_eq!(at(&b), (2, 6), "column 5 falls inside the third wide character");
        b.go(Move::Left, false);
        b.backspace();
        assert_eq!(b.lines()[2], "字漢字");
    }

    #[test]
    fn selection_replaces_cuts_and_restores() {
        let mut b = Buffer::new("one two\nthree\n");
        b.go(Move::WordRight, true);
        assert_eq!(b.selected().as_deref(), Some("one"));
        b.go(Move::Down(1), true);
        assert_eq!(b.cut(), "one two\nthr");
        assert_eq!(b.text(), "ee\n");
        b.undo();
        assert_eq!(b.text(), "one two\nthree\n");
        b.select_all();
        b.insert("x");
        assert_eq!(b.text(), "x");
    }

    #[test]
    fn whole_line_actions() {
        let mut b = Buffer::new("fn a() {\n    one\n\n    two\n}");
        b.select(Pos { line: 1, at: 0 }, Pos { line: 3, at: 3 });
        b.toggle_comment("//");
        assert_eq!(b.text(), "fn a() {\n    // one\n\n    // two\n}");
        b.toggle_comment("//");
        assert_eq!(b.text(), "fn a() {\n    one\n\n    two\n}");
        b.untab();
        assert_eq!(b.text(), "fn a() {\none\n\ntwo\n}");
        b.go_to(4, 1);
        b.duplicate_line();
        b.delete_line();
        b.delete_line();
        assert_eq!(b.text(), "fn a() {\none\n\ntwo");
        while b.undo() {}
        assert_eq!(b.text(), "fn a() {\n    one\n\n    two\n}");
        // Text from a web page often has other spaces than ours, which take more than one byte.
        let mut b = Buffer::new("\u{a0}one\n  two\n\u{3000}\u{3000}three");
        b.select_all();
        b.toggle_comment("//");
        assert_eq!(b.text(), "// \u{a0}one\n//   two\n// \u{3000}\u{3000}three");
        b.toggle_comment("//");
        assert_eq!(b.text(), "\u{a0}one\n  two\n\u{3000}\u{3000}three");
    }

    #[test]
    fn what_closes_a_block_goes_one_level_out() {
        let typed = |start: &str, keys: &str| {
            let mut b = Buffer::new(start);
            b.go(Move::Bottom, false);
            keys.chars().for_each(|c| if c == '\n' { b.new_line() } else { b.type_char(c) });
            b
        };
        let mut b = typed("", "fn a() {\nif x {\ny()\n}\n}");
        assert_eq!(b.text(), "fn a() {\n    if x {\n        y()\n    }\n}");
        b.undo();
        assert_eq!(b.text(), "fn a() {\n    if x {\n        y()\n    }\n    ", "it is one step with the bracket");
        assert_eq!(typed("if a\n\tb {", "\nc\n}").text(), "if a\n\tb {\n\t\tc\n\t}");
        assert_eq!(typed("  a: [", "\n1\n]").text(), "  a: [\n    1\n  ]");
        // Behind something else, or at the start of a line, it stays where it is typed.
        assert_eq!(
            (typed("    x", "}").text(), typed("", "}").text(), typed("  a\n ", "}").text()),
            ("    x}".into(), "}".into(), "  a\n }".into())
        );
    }

    #[test]
    fn find_goes_round_and_ignores_case_unless_asked() {
        let mut b = Buffer::new("Tree\nbig tree\nİx tree");
        assert!(b.find("tree", true, false));
        assert_eq!(b.selection().unwrap().0, Pos { line: 0, at: 0 });
        b.find("tree", true, true);
        b.find("tree", true, true);
        assert_eq!(b.caret.line, 2);
        b.find("tree", true, true);
        assert_eq!(b.caret.line, 0);
        b.find("tree", false, true);
        assert_eq!(b.caret.line, 2);
        assert!(b.find("Tree", true, true));
        assert_eq!(b.caret.line, 0);
        assert!(!b.find("TREE", true, true));
    }

    /// Thousands of random edits, checked against undoing and redoing all of them.
    #[test]
    fn random_edits_always_undo_exactly() {
        let start = "fn main() {\n\tlet é = \"漢字\";\n    two\n}\n";
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..60 {
            let mut b = Buffer::new(start);
            for _ in 0..80 {
                let moves = [
                    Move::Left,
                    Move::Right,
                    Move::Up(1),
                    Move::Down(2),
                    Move::WordLeft,
                    Move::WordRight,
                    Move::LineStart,
                    Move::LineEnd,
                    Move::Top,
                    Move::Bottom,
                ];
                match next(16) {
                    0..=5 => b.go(moves[next(10) as usize], next(2) == 0),
                    6 => b.type_char('é'),
                    7 => b.insert("a\n漢b"),
                    8 => b.new_line(),
                    9 => b.backspace(),
                    10 => b.erase(Move::WordRight),
                    11 => drop(b.cut()),
                    12 => b.duplicate_line(),
                    13 => b.tab(),
                    14 => b.toggle_comment("//"),
                    _ => b.untab(),
                }
                assert!(b.lines[b.caret.line].is_char_boundary(b.caret.at));
            }
            let end = b.text();
            while b.undo() {}
            assert_eq!(b.text(), start);
            while b.redo() {}
            assert_eq!(b.text(), end);
        }
    }
}
