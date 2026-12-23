use std::ops::Range;

/// A read-only text that finds any line at once and remembers its exact line endings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    raw: String,
    /// Where each line starts.
    starts: Vec<u32>,
}

impl Text {
    pub fn new(raw: impl Into<String>) -> Self {
        let raw: String = raw.into();
        let mut starts = vec![];
        if !raw.is_empty() {
            starts.push(0);
            starts.extend(raw.bytes().enumerate().filter(|(i, b)| *b == b'\n' && i + 1 < raw.len()).map(|(i, _)| i as u32 + 1));
        }
        Text { raw, starts }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// A line exactly as stored, with its line ending.
    pub fn raw_line(&self, i: usize) -> &str {
        let end = self.starts.get(i + 1).map_or(self.raw.len(), |e| *e as usize);
        self.starts.get(i).map_or("", |s| &self.raw[*s as usize..end])
    }

    /// A line without its line ending.
    pub fn line(&self, i: usize) -> &str {
        let l = self.raw_line(i);
        let l = l.strip_suffix('\n').unwrap_or(l);
        l.strip_suffix('\r').unwrap_or(l)
    }

    /// Several whole lines exactly as stored.
    pub fn slice(&self, lines: Range<usize>) -> &str {
        let at = |i: usize| self.starts.get(i).map_or(self.raw.len(), |s| *s as usize);
        &self.raw[at(lines.start)..at(lines.end)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_exact_endings() {
        let t = Text::new("one\r\ntwo\n\nlast");
        assert_eq!(t.lines(), 4);
        assert_eq!((t.line(0), t.raw_line(0)), ("one", "one\r\n"));
        assert_eq!((t.line(2), t.raw_line(2)), ("", "\n"));
        assert_eq!(t.raw_line(3), "last");
        assert_eq!(t.slice(1..3), "two\n\n");
        assert_eq!((0..t.lines()).map(|i| t.raw_line(i)).collect::<String>(), t.raw());
        assert_eq!((Text::new("").lines(), Text::new("\n").lines(), Text::new("a\n").lines()), (0, 1, 1));
    }
}
