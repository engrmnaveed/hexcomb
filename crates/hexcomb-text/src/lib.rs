//! Text for Hexcomb: safe display, read-only documents, the editing buffer and syntax colours.
//!
//! This crate must never know about a screen, a repository or the file system.
mod buffer;
mod colours;
mod document;

pub use buffer::{Buffer, Move, Pos};
pub use colours::{Class, Colours, Language, Pack, colour};
pub use document::Text;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// How many cells a tab takes up on screen.
pub const TAB: usize = 4;

/// Characters that could move the cursor, hide text or reverse its direction.
fn unsafe_to_show(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Makes any text safe to draw. Control codes become a visible dot, so a file can never control the terminal.
pub fn clean(s: &str) -> String {
    if !s.chars().any(unsafe_to_show) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\t' => out.push_str(&" ".repeat(TAB)),
            c if unsafe_to_show(c) => out.push('·'),
            c => out.push(c),
        }
    }
    out
}

/// How many cells some text takes up once it has been made safe to draw.
pub fn width(s: &str) -> usize {
    if s.bytes().all(|b| (0x20..0x7f).contains(&b)) { s.len() } else { clean(s).width() }
}

/// The byte position in `line` that sits at a screen column, never inside a character.
pub fn byte_at(line: &str, column: usize) -> usize {
    let mut used = 0;
    for (i, g) in line.grapheme_indices(true) {
        let w = width(g);
        if used + w > column {
            return i;
        }
        used += w;
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_dangerous_survives_cleaning() {
        let t = clean("a\x1b[2Jb\x07\u{202e}c\t|\u{9b}31m\u{feff}");
        assert!(!t.chars().any(unsafe_to_show));
        assert_eq!(t, "a·[2Jb··c    |·31m·");
    }

    #[test]
    fn columns_and_bytes_agree() {
        let line = "a\t漢é!";
        assert_eq!(width(line), 1 + 4 + 2 + 1 + 1);
        assert_eq!(byte_at(line, 0), 0);
        assert_eq!(byte_at(line, 3), 1, "inside a tab counts as its start");
        assert_eq!(byte_at(line, 5), 2);
        assert_eq!(byte_at(line, 99), line.len());
    }
}
