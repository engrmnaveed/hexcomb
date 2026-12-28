//! What a function takes from those who call it, and what a call gives. Only numbers are compared, because nobody can judge types by
//! their names. Whatever can't be counted for certain stays open.
use crate::{names::is_name, parse, walk};
use hexcomb_text::Language;
use std::ops::Range;
use tree_sitter::{Node, Point};

/// What those who call a function have to know about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Its inputs and its result as they are written, without blanks, remarks and what only matters inside.
    pub says: String,
    /// The fewest and the most inputs that a call can give. `None` if that can't be told from the text.
    pub takes: Option<(usize, usize)>,
    /// It belongs to a value, which stands before the dot and isn't counted.
    pub own: bool,
}
impl Shape {
    /// Whether a call with so many inputs fits. `None` if nobody can tell. Through the name of its type, the value is given as well.
    pub fn fits(&self, gives: usize, through_type: bool) -> Option<bool> {
        let more = usize::from(self.own && through_type);
        self.takes.map(|(least, most)| gives >= least + more && gives <= most.saturating_add(more))
    }
}

/// How a name is used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    /// From the line of the name to the end of the call.
    pub lines: Range<usize>,
    /// The number of inputs. `None` if it isn't called, or if they can't be counted.
    pub gives: Option<usize>,
}

fn part<'a>(n: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut c = n.walk();
    n.children(&mut c).find(|x| x.kind() == kind)
}
/// Everything with a name in the grammar, except remarks.
fn parts(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c).filter(|x| !x.kind().contains("comment")).collect()
}

// ---- Calls ----------------------------------------------------------------------------------------------------------------
pub(crate) fn call(n: Node, text: &str, l: Language) -> Call {
    let row = n.start_position().row;
    let alone = Call { lines: row..row + 1, gives: None };
    let mut x = n;
    while let Some(p) = x.parent() {
        match p.kind() {
            "call_expression"
            | "call"
            | "method_invocation"
            | "function_call_expression"
            | "member_call_expression"
            | "nullsafe_member_call_expression"
            | "scoped_call_expression" => {
                // In Swift, they stand in a part of their own, and a block can follow them.
                let suffix = part(p, "call_suffix");
                let given = p.child_by_field_name("arguments").or_else(|| part(suffix?, "value_arguments"));
                let Some(given) = given.filter(|a| a.start_byte() >= n.end_byte()) else { return alone };
                let block = suffix.is_some_and(|s| part(s, "lambda_literal").is_some());
                return Call { lines: row..given.end_position().row + 1, gives: count(given, l).filter(|_| !block) };
            }
            // Macros get single words. In those that everybody knows, a call still is one.
            "token_tree" if x == n => {
                let given = n.next_sibling().filter(|a| a.kind() == "token_tree" && text[a.byte_range()].starts_with('('));
                let Some(given) = given.filter(|_| plain_macro(p, text)) else { return alone };
                return Call { lines: row..given.end_position().row + 1, gives: count_words(given, text) };
            }
            "generic_function" | "template_function" | "template_method" if x.start_byte() == p.start_byte() => x = p,
            "scoped_identifier"
            | "qualified_identifier"
            | "field_expression"
            | "member_expression"
            | "selector_expression"
            | "attribute"
            | "navigation_expression"
            | "navigation_suffix"
                if x.end_byte() == p.end_byte() =>
            {
                x = p
            }
            _ => return alone,
        }
    }
    alone
}
fn count(given: Node, l: Language) -> Option<usize> {
    if !matches!(given.kind(), "arguments" | "argument_list" | "value_arguments") || given.has_error() {
        return None;
    }
    // One of these stands for any number.
    let many = |k: &str| {
        matches!(
            k,
            "spread_element"
                | "list_splat"
                | "dictionary_splat"
                | "variadic_unpacking"
                | "variadic_argument"
                | "variadic_placeholder"
                | "parameter_pack_expansion"
        )
    };
    let all = parts(given);
    // In Go, everything that one call returns can be given to another one.
    let handed_on = l == Language::Go && all.len() == 1 && all[0].kind() == "call_expression";
    let open = handed_on || all.iter().any(|x| many(x.kind()) || x.named_child(0).is_some_and(|y| many(y.kind())));
    (!open).then_some(all.len())
}
fn plain_macro(n: Node, text: &str) -> bool {
    let m = std::iter::successors(Some(n), |n| n.parent()).find(|n| n.kind() == "macro_invocation");
    let name = m.and_then(|m| m.child_by_field_name("macro")).map_or("", |m| &text[m.byte_range()]);
    const PLAIN: &str = " assert assert_eq assert_ne debug_assert debug_assert_eq debug_assert_ne dbg eprint eprintln format matches panic \
                         print println vec write writeln ";
    PLAIN.contains(&format!(" {name} "))
}
fn count_words(given: Node, text: &str) -> Option<usize> {
    let mut c = given.walk();
    let all: Vec<&str> = given.children(&mut c).filter(|x| !x.kind().contains("comment")).map(|x| &text[x.byte_range()]).collect();
    let inside = all.get(1..all.len().checked_sub(1)?)?;
    // A comma can also belong to one of these.
    if inside.iter().any(|w| ["|", "||", "<", "::<", "$"].contains(w)) {
        return None;
    }
    Some(inside.split(|w| *w == ",").filter(|p| !p.is_empty()).count())
}

// ---- Functions ------------------------------------------------------------------------------------------------------------
/// The shapes of the functions whose names stand at these places, each a line and a byte in it.
pub fn shapes(text: &str, l: Language, names: &[(usize, usize)]) -> Vec<Option<Shape>> {
    let Some(tree) = parse(text, l).filter(|_| !names.is_empty()) else { return vec![None; names.len()] };
    let root = tree.root_node();
    let one = |&(row, column): &(usize, usize)| {
        let p = Point { row, column };
        let n = root.descendant_for_point_range(p, p).filter(|n| is_name(*n, l))?;
        shape(n, text, l)
    };
    names.iter().map(one).collect()
}
fn shape(n: Node, text: &str, l: Language) -> Option<Shape> {
    let mut x = n;
    for _ in 0..6 {
        x = x.parent()?;
        let f = x.child_by_field_name("value").unwrap_or(x);
        // `row => row + 1`
        if let Some(p) = f.child_by_field_name("parameter") {
            let most = if l == Language::JavaScript { usize::MAX } else { 1 };
            return Some(Shape { says: format!("( {} )", plain(p, text)), takes: Some((1, most)), own: false });
        }
        if l == Language::Swift && matches!(x.kind(), "function_declaration" | "protocol_function_declaration") {
            return Some(swift(x, text));
        }
        let Some(p) = f.child_by_field_name("parameters") else { continue };
        // In C, the result stands before the name.
        let whole = std::iter::successors(Some(x), |x| x.parent()).find(|x| !x.kind().ends_with("_declarator"));
        let result = ["return_type", "result"].iter().find_map(|k| f.child_by_field_name(k));
        let result = result.or_else(|| whole?.child_by_field_name("type")).map_or(String::new(), |r| plain(r, text));
        let (takes, own) = takes(p, text, l);
        return Some(Shape { says: format!("{} -> {result}", plain(p, text)), takes, own });
    }
    None
}

/// The words of a part, without what makes no difference to others.
fn plain(n: Node, text: &str) -> String {
    let mut out: Vec<&str> = vec![];
    walk(n, &mut |x| {
        let k = x.kind();
        let around = x.parent().map_or("", |p| p.kind());
        // A name that is written anew inside, such as `mut row` and `final int row`.
        let inside = matches!(k, "mutable_specifier" | "modifiers") && matches!(around, "parameter" | "mut_pattern" | "formal_parameter");
        if k.contains("comment") || k == "lifetime" || inside {
            return false;
        }
        if x.child_count() == 0 {
            let w = text[x.byte_range()].trim();
            // The last comma only depends on how the lines are broken.
            if matches!(w, ")" | "]" | "}" | ">") && out.last() == Some(&",") {
                out.pop();
            }
            if !w.is_empty() {
                out.push(w)
            }
        }
        true
    });
    out.join(" ")
}

fn takes(all: Node, text: &str, l: Language) -> (Option<(usize, usize)>, bool) {
    let (mut least, mut most, mut own) = (0usize, 0usize, false);
    if all.has_error() {
        return (None, false);
    }
    let python = l == Language::Python;
    let method = python.then(|| in_python(all, text));
    if method.as_ref().is_some_and(|m| m.unknown) {
        return (None, false);
    }
    let all = parts(all);
    // `int sow()` says nothing about the inputs in C, and `int sow(void)` that there are none.
    if l == Language::C && all.is_empty() {
        return (Some((0, usize::MAX)), false);
    }
    for (i, p) in all.iter().enumerate() {
        let k = p.kind();
        let first = p.named_child(0).map_or("", |x| x.kind());
        let word = &text[p.byte_range()];
        let rest = |k: &str| {
            matches!(
                k,
                "list_splat_pattern"
                    | "dictionary_splat_pattern"
                    | "rest_pattern"
                    | "variadic_parameter"
                    | "variadic_parameter_declaration"
                    | "spread_parameter"
            )
        };
        if matches!(k, "attribute_item" | "keyword_separator" | "positional_separator" | "receiver_parameter") || first == "this" {
            continue;
        }
        if k == "self_parameter" {
            own = true;
            continue;
        }
        if i == 0 && method.as_ref().is_some_and(|m| m.takes_itself) {
            own = !method.as_ref().is_some_and(|m| m.of_the_type);
            continue;
        }
        if rest(k) || rest(first) {
            most = usize::MAX;
            continue;
        }
        if matches!(l, Language::C | Language::Cpp) && word == "void" {
            continue;
        }
        let n = if l == Language::Go { p.children_by_field_name("name", &mut p.walk()).count().max(1) } else { 1 };
        most = most.saturating_add(n);
        let default = matches!(k, "default_parameter" | "typed_default_parameter" | "assignment_pattern" | "optional_parameter")
            || p.child_by_field_name("value").or(p.child_by_field_name("default_value")).is_some();
        if !default {
            least += n
        }
    }
    // These two languages don't mind if somebody gives more.
    if matches!(l, Language::JavaScript | Language::Php) {
        most = usize::MAX
    }
    (Some((least, most)), own)
}

/// What stands around a function in Python.
struct InPython {
    takes_itself: bool,
    /// The type itself comes first, whichever way it is called.
    of_the_type: bool,
    /// Something before it can make anything of it, such as `@property`.
    unknown: bool,
}
fn in_python(inputs: Node, text: &str) -> InPython {
    let f = inputs.parent();
    let around = f.and_then(|f| f.parent());
    let decorated = around.filter(|d| d.kind() == "decorated_definition");
    let marks: Vec<&str> = decorated.map_or(vec![], |d| {
        parts(d).iter().filter(|x| x.kind() == "decorator").map(|x| text[x.byte_range()].trim_start_matches('@').trim()).collect()
    });
    let known = ["staticmethod", "classmethod", "abstractmethod", "abc.abstractmethod", "override", "typing.override"];
    let outer = if decorated.is_some() { around.and_then(|d| d.parent()) } else { around };
    let method = outer.and_then(|b| b.parent()).is_some_and(|c| c.kind() == "class_definition");
    InPython {
        takes_itself: method && !marks.contains(&"staticmethod"),
        of_the_type: marks.contains(&"classmethod"),
        unknown: marks.iter().any(|m| !known.contains(m)),
    }
}

/// In Swift, the inputs stand right in the function, and a default behind its input.
fn swift(f: Node, text: &str) -> Shape {
    let (mut least, mut most, mut says) = (0usize, 0usize, String::new());
    let mut c = f.walk();
    let mut more = c.goto_first_child();
    while more {
        let n = c.node();
        match (c.field_name(), n.kind()) {
            (_, "parameter") => {
                (least, most) = (least + 1, most.saturating_add(1));
                if text[n.byte_range()].ends_with("...") || n.next_sibling().is_some_and(|x| text[x.byte_range()].starts_with("...")) {
                    (least, most) = (least - 1, usize::MAX)
                }
            }
            (Some("default_value"), _) => least = least.saturating_sub(1),
            (Some("body"), _) => break,
            _ => {}
        }
        if n.start_byte() >= f.child_by_field_name("name").map_or(0, |n| n.end_byte()) {
            says += &plain(n, text);
            says.push(' ')
        }
        more = c.goto_next_sibling()
    }
    Shape { says, takes: (!f.has_error()).then_some((least, most)), own: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexcomb_text::Language::*;

    fn one(l: Language, text: &str) -> Shape {
        let (row, line) = text.lines().enumerate().find(|t| t.1.contains("sow")).unwrap();
        shapes(text, l, &[(row, line.find("sow").unwrap())]).remove(0).unwrap_or_else(|| panic!("{l:?}: {text}"))
    }
    const ANY: usize = usize::MAX;

    #[test]
    fn inputs_are_counted_as_each_language_means_them() {
        for (l, text, takes, own) in [
            (Rust, "fn sow() {}", (0, 0), false),
            (Rust, "impl A { fn sow<T>(&mut self, #[x] mut a: u8, (b, c): (u8, u8)) -> u8 { 1 } }", (2, 2), true),
            (TypeScript, "function sow(this: A, a: number, b?: string, c = 1) {}", (1, 3), false),
            (TypeScript, "const sow = async (a: A, { b }: P = {}, ...c: B[]) => 1", (1, ANY), false),
            (TypeScript, "class A { sow(a: number): void {} }", (1, 1), false),
            (JavaScript, "const sow = row => row + 1", (1, ANY), false),
            (JavaScript, "function sow(a, b = 1) {}", (1, ANY), false),
            (Python, "class A:\n  def sow(self, a, b: int, c=1, *, d: int = 2): pass", (2, 4), true),
            (Python, "class A:\n  @classmethod\n  def sow(cls, a): pass", (1, 1), false),
            (Python, "class A:\n  @staticmethod\n  def sow(a): pass", (1, 1), false),
            (Python, "def sow(a, *b, c, **d): pass", (2, ANY), false),
            (Go, "package a\nfunc (t *T) sow(a, b int, c string) {}", (3, 3), false),
            (Go, "package a\nfunc sow(int, ...string) {}", (1, ANY), false),
            (Java, "class A { int sow(final int a, String... b) { return 1; } }", (1, ANY), false),
            (C, "int *sow(int a, char *b) { return 0; }", (2, 2), false),
            (C, "int sow(void) { return 0; }", (0, 0), false),
            (C, "int sow() { return 0; }", (0, ANY), false),
            (Cpp, "int A::sow(int a, int b = 1) { return 0; }", (1, 2), false),
            (Swift, "func sow(_ a: Int, in b: Int = 1) -> Int { return 1 }", (1, 2), false),
            (Swift, "func sow(_ a: Int...) {}", (0, ANY), false),
            (Php, "<?php function sow($a, ?int &$b = null) {}", (1, ANY), false),
        ] {
            let s = one(l, text);
            assert_eq!((s.takes, s.own), (Some(takes), own), "{l:?}: {text}")
        }
        assert_eq!(one(Python, "class A:\n  @property\n  def sow(self): pass").takes, None, "it is no longer called at all");
    }

    #[test]
    fn what_a_call_gives_is_counted_only_if_that_is_certain() {
        for (l, text, gives, lines) in [
            (Rust, "fn c() { a::sow::<u8>(1, 2); }", Some(2), 0..1),
            (Rust, "fn c() {\n  a.b.sow(\n    1, // one\n    2,\n  )?;\n}", Some(2), 1..5),
            (Rust, "fn c() { assert_eq!(a.sow(1, f(2, 3)), 3); }", Some(2), 0..1),
            (Rust, "fn c() { println!(\"{}\", sow()); }", Some(0), 0..1),
            (Rust, "fn c() { assert!(sow(|a, b| a)); }", None, 0..1),
            (Rust, "fn c() { route!(sow(1)); }", None, 0..1),
            (Rust, "fn c() { x.map(sow) }", None, 0..1),
            (TypeScript, "a?.sow(1, x => x)", Some(2), 0..1),
            (TypeScript, "sow(1, ...a)", None, 0..1),
            (TypeScript, "sow.call(1)", None, 0..1),
            (Python, "m.sow(1, x=2)", Some(2), 0..1),
            (Python, "sow(*a)", None, 0..1),
            (Python, "sow(x for x in y)", None, 0..1),
            (Go, "package a\nvar x = b.sow(1, f())", Some(2), 1..2),
            (Go, "package a\nvar x = sow(f())", None, 1..2),
            (Java, "class B { int b = A.sow(1, () -> 2); }", Some(2), 0..1),
            (C, "int b(void) { return sow(1); }", Some(1), 0..1),
            (Cpp, "int b() { return x->sow<int>(1); }", Some(1), 0..1),
            (Swift, "let b = a.sow(row: 1, 2)", Some(2), 0..1),
            (Swift, "let b = a.sow(1) { 2 }", None, 0..1),
            (Php, "<?php $a->sow(1, n: 2);", Some(2), 0..1),
            (Php, "<?php sow(...$a);", None, 0..1),
        ] {
            let all = crate::look_in("b", text, l, "sow", &[]);
            assert_eq!(all.len(), 1, "{l:?}: {text}");
            assert_eq!((all[0].call.gives, all[0].call.lines.clone()), (gives, lines), "{l:?}: {text}")
        }
    }

    #[test]
    fn only_what_matters_to_others_makes_a_difference() {
        let same = |l, a: &str, b: &str| assert_eq!(one(l, a).says, one(l, b).says, "{l:?}: {a} / {b}");
        same(
            Rust,
            "fn sow(a: u8, b: &u8) -> u8 { 1 }",
            "pub(crate) const fn sow<'a>(\n  mut a: u8, // the row\n  b: &'a u8,\n) -> u8 { 2 }",
        );
        same(TypeScript, "function sow(a: number) { return 1 }", "export const sow = (a: number) => { return 2 }");
        same(Python, "def sow(a, b='(', c='http://x'):\n  return 1", "def sow(a, b='(', c='http://x'):\n  return 2");
        same(JavaScript, "const sow = row => row + 1", "const sow = row => row + 2");
        same(Java, "class A { int sow(int a) { return 1; } }", "class A { public static int sow(final int a) { return 1; } }");
        assert_ne!(one(Rust, "fn sow(a: &mut u8) {}").says, one(Rust, "fn sow(a: &u8) {}").says);
        assert_ne!(one(C, "int sow(int a) { return 1; }").says, one(C, "long sow(int a) { return 1; }").says);
    }
}
