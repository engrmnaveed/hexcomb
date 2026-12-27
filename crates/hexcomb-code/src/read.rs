//! What is known about a file: what it contains, and where it breaks the rules of its language.
use crate::{items::items, parse, walk};
use hexcomb_text::Language;
use serde::{Deserialize, Serialize};
use std::ops::Range;
use tree_sitter::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Function,
    Method,
    Class,
    Interface,
    Enum,
    Variant,
    Type,
    Field,
    Constant,
    Variable,
    Module,
    Macro,
    /// More of a type that is defined elsewhere, such as an `impl` block. Shown in outlines, but not a definition.
    Part,
    Heading,
    Table,
    View,
    Index,
    Trigger,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Class => "class",
            Kind::Interface => "interface",
            Kind::Enum => "enum",
            Kind::Variant => "variant",
            Kind::Type => "type",
            Kind::Field => "field",
            Kind::Constant => "constant",
            Kind::Variable => "variable",
            Kind::Module => "module",
            Kind::Macro => "macro",
            Kind::Part => "part",
            Kind::Heading => "heading",
            Kind::Table => "table",
            Kind::View => "view",
            Kind::Index => "index",
            Kind::Trigger => "trigger",
        }
    }
    /// Something that belongs to a type, and is used through it.
    pub fn member(self) -> bool {
        matches!(self, Kind::Method | Kind::Field | Kind::Variant)
    }
    pub(crate) fn holds(self) -> bool {
        matches!(self, Kind::Class | Kind::Interface | Kind::Enum | Kind::Type | Kind::Part | Kind::Table)
    }
}

/// Something with a name in a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub kind: Kind,
    /// Where the name stands: its line and the bytes within that line.
    pub line: usize,
    pub at: Range<usize>,
    /// The first and last line of the whole thing.
    pub lines: Range<usize>,
    pub depth: usize,
    /// The type it belongs to.
    pub owner: Option<String>,
    /// Inside a function, so nothing outside can use it.
    pub inner: bool,
    /// Only announced here, and written out somewhere else.
    pub promise: bool,
    pub(crate) start: usize,
}
impl Item {
    /// Something in a text that Hexcomb wrote itself. Its name starts its first line.
    pub fn new(name: String, kind: Kind, lines: Range<usize>) -> Item {
        let (line, at) = (lines.start, 0..name.len());
        Item { name, kind, line, at, lines, depth: 0, owner: None, inner: false, promise: false, start: 0 }
    }
}

/// A place that breaks the rules of the language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mistake {
    pub line: usize,
    pub at: Range<usize>,
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub items: Vec<Item>,
    pub mistakes: Vec<Mistake>,
}

/// Reads one file. `None` means that it is too large.
pub fn read(text: &str, language: Language) -> Option<Read> {
    let tree = parse(text, language)?;
    Some(Read { items: items(tree.root_node(), text, language), mistakes: wrong(tree.root_node(), text, language) })
}

/// Only the mistakes, for when nobody asks what the file contains.
pub fn mistakes(text: &str, language: Language) -> Vec<Mistake> {
    parse(text, language).map_or(vec![], |t| wrong(t.root_node(), text, language))
}

pub(crate) fn text_of<'t>(n: Node, text: &'t str) -> &'t str {
    &text[n.byte_range()]
}
/// The bytes a node takes up on its first line.
pub(crate) fn on_line(n: Node, text: &str) -> Range<usize> {
    let from = n.start_position().column;
    let len = text_of(n, text).split(['\n', '\r']).next().map_or(0, str::len);
    from..from + len
}

// ---- Mistakes ---------------------------------------------------------------------------------------------------------

/// The most mistakes worth showing in one file. After the first few, the rest are usually consequences.
const MOST: usize = 50;

fn wrong(root: Node, text: &str, language: Language) -> Vec<Mistake> {
    let mut out: Vec<Mistake> = vec![];
    if is_marked(text) {
        let marks = ["<<<<<<< ", "||||||| ", ">>>>>>> "];
        for (line, l) in text.lines().enumerate() {
            if marks.iter().any(|m| l.starts_with(m)) || l == "=======" {
                out.push(Mistake { line, at: 0..l.len(), what: "A mark from an unfinished merge".into() })
            }
        }
        out.truncate(MOST);
        return out;
    }
    let trust = trust(language);
    if !root.has_error() || trust == Trust::Nothing {
        return out;
    }
    // Everything after a forgotten bracket looks wrong to a parser, so that comes first.
    out = brackets(root, text, language);
    if out.is_empty() && trust == Trust::Full {
        walk(root, &mut |n| {
            if n.is_missing() {
                let p = n.start_position();
                // The place is where the parser gave up, often on the next line. People look at the end of the line before.
                let before = text[..n.start_byte()].trim_end();
                let line = p.row - text[before.len()..n.start_byte()].matches('\n').count();
                let from = before.len() - before.rfind('\n').map_or(0, |i| i + 1);
                let what = if n.is_named() { n.kind().replace('_', " ") } else { format!("“{}”", n.kind()) };
                out.push(Mistake { line, at: from.saturating_sub(1)..from, what: format!("Something is missing here: {what}") });
            } else if n.is_error() {
                let first = std::iter::successors(Some(n), |x| x.child(0)).last().unwrap_or(n);
                // In the text of a page, `&` may stand alone.
                if text_of(first, text) == "&" && n.parent().is_some_and(|p| p.kind().starts_with("jsx_")) {
                    return false;
                }
                let what = match text_of(first, text).split_whitespace().next() {
                    Some(t) if t.chars().count() <= 30 => format!("“{t}” doesn't fit here"),
                    _ => "This doesn't fit here".to_string(),
                };
                let at = if first.byte_range().is_empty() { on_line(n, text) } else { on_line(first, text) };
                out.push(Mistake { line: first.start_position().row, at, what });
                return false;
            }
            n.has_error() && out.len() < MOST
        })
    }
    out.sort_by_key(|m| (m.line, m.at.start));
    out.dedup_by_key(|m| m.line);
    out
}

/// How far a grammar can be trusted to know what is wrong. Measured on tens of thousands of files that are known to work.
#[derive(PartialEq)]
enum Trust {
    /// Reports less than 1 in 100 of them.
    Full,
    /// Knows too little of the language, but a forgotten bracket is still a forgotten bracket.
    Brackets,
    /// Macros and templates make correct files look wrong.
    Nothing,
}
fn trust(l: Language) -> Trust {
    use Language::*;
    match l {
        // One grammar for all dialects of SQL can't know what is right in any of them.
        C | Cpp | Html | Markdown | Sql | Cypher => Trust::Nothing,
        Css | Swift | Kotlin | Scala | CSharp | Ruby | Dart | GraphQl | Prisma => Trust::Brackets,
        _ => Trust::Full,
    }
}

fn is_marked(text: &str) -> bool {
    let has = |m: &str| text.starts_with(m) || text.contains(&format!("\n{m}"));
    has("<<<<<<< ") && has(">>>>>>> ")
}

/// Brackets without a partner. Where several could be the guilty one, the indentation decides, as people would.
fn brackets(root: Node, text: &str, language: Language) -> Vec<Mistake> {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |row: usize| lines.get(row).map_or(0, |l| l.len() - l.trim_start().len());
    let mut all: Vec<(char, usize, usize)> = vec![];
    let mut patterns = false;
    walk(root, &mut |n| {
        patterns |= language == Language::Shell && n.kind() == "case";
        if n.child_count() == 0 && !n.is_missing() && !n.is_named() {
            let p = n.start_position();
            let c = match n.kind() {
                "(" | "[" | "{" | ")" | "]" | "}" => n.kind().chars().next(),
                "${" | "#{" | "@{" | "$(" | "#[" | "?[" | "{|" | "\\(" | "<%(" | "%w(" | "%i(" => {
                    n.kind().chars().last().filter(|c| "([{".contains(*c))
                }
                _ => None,
            };
            if let Some(c) = c {
                all.push((c, p.row, p.column + n.kind().len() - 1))
            }
        }
        true
    });
    // In a shell script, each pattern of a `case` ends with `)`, and nothing opens it. They can't be told from others for sure.
    if patterns {
        all.retain(|b| !"()".contains(b.0))
    }
    let close = |c: char| match c {
        '(' => ')',
        '[' => ']',
        _ => '}',
    };
    let mut open: Vec<(char, usize, usize)> = vec![];
    let (mut never, mut extra) = (vec![], vec![]);
    let count = |c: char| all.iter().filter(|b| b.0 == c).count();
    // How many of each kind are left over: opening ones if positive, closing ones if negative.
    let left = |o: char| count(o) as isize - count(close(o)) as isize;
    let left = [left('('), left('['), left('{')];
    if left == [0; 3] {
        return vec![];
    }
    let over = |c: char| left[usize::from(c != ')') + usize::from(c == '}')] < 0;
    for b in all {
        if "([{".contains(b.0) {
            open.push(b);
            continue;
        }
        // A bracket at the start of a line, further left than the line that opened the last one, closes something before that.
        let first = lines.get(b.1).is_some_and(|l| l[..b.2.min(l.len())].trim().is_empty());
        // One that stands further right than the line it would belong to has lost its partner in between.
        if first && over(b.0) && open.last().is_some_and(|o| o.1 < b.1 && indent(o.1) < indent(b.1)) {
            extra.push(b);
            continue;
        }
        while let Some(o) = open.last().copied()
            && (close(o.0) != b.0 || first && o.1 < b.1 && indent(b.1) < indent(o.1))
            && open.iter().rev().skip(1).any(|p| close(p.0) == b.0 && (!first || indent(p.1) <= indent(b.1)))
        {
            never.push(o);
            open.pop();
        }
        match open.last() {
            Some(o) if close(o.0) == b.0 => drop(open.pop()),
            _ => extra.push(b),
        }
    }
    never.extend(open);
    let say = |b: &(char, usize, usize), what: String| Mistake { line: b.1, at: b.2..b.2 + 1, what };
    let never = never.iter().map(|b| say(b, format!("This “{}” is never closed", b.0)));
    never.chain(extra.iter().map(|b| say(b, format!("Nothing opens this “{}”", b.0)))).take(MOST).collect()
}
