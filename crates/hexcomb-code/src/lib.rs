//! Reads code just well enough to find your way in it: what a file contains, where a name is defined and used, and where
//! something breaks the rules of the language.
//!
//! It goes by names and structure alone and never runs anything, so it works in every project and on every branch. The price is
//! that it can't always tell two things with the same name apart. This crate must never write anything.
mod grammars;
mod habits;
mod imports;
mod items;
mod names;
mod read;
mod search;
mod shape;

pub use grammars::{Grammars, VERSION, serve, start};
pub use imports::Import;
pub use names::{Form, Local, Spot, Use, under, uses_inside};
pub use read::{Item, Kind, Mistake, Read, mistakes, read};
pub use search::{Answer, Place, bare_members, best, excerpt, leads_to, look_in, related, says, wanted};
pub use shape::{Call, Shape, shapes};

use hexcomb_text::Language;
use tree_sitter::{Node, Parser, Tree};

/// Files larger than this are left alone, as with colours.
const LARGEST: usize = 1_500_000;

fn parse(text: &str, language: Language) -> Option<Tree> {
    if text.len() > LARGEST {
        return None;
    }
    let mut p = Parser::new();
    p.set_language(&language.grammar()?).ok()?;
    p.parse(text, None)
}

/// Visits a node and everything in it, in the order of the text. The visitor says whether to look inside.
fn walk<'a>(n: Node<'a>, f: &mut impl FnMut(Node<'a>) -> bool) {
    let mut c = n.walk();
    loop {
        if f(c.node()) && c.goto_first_child() {
            continue;
        }
        while !c.goto_next_sibling() {
            if !c.goto_parent() {
                return;
            }
        }
    }
}

/// What role a node plays in its parent, if the grammar has a name for that.
fn role<'a>(n: Node<'a>, parent: Node<'a>) -> &'a str {
    let mut c = parent.walk();
    if c.goto_first_child() {
        loop {
            if c.node().id() == n.id() {
                return c.field_name().unwrap_or("");
            }
            if !c.goto_next_sibling() {
                break;
            }
        }
    }
    ""
}

/// Whether this is code, where names lead somewhere. Data and prose have only an outline or errors.
pub fn is_code(l: Language) -> bool {
    habits::habits(l).code
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexcomb_text::Language::*;

    /// One forgotten word must not make the rest of a correct script look wrong.
    #[test]
    fn patterns_in_a_shell_script_are_no_lost_brackets() {
        let wrong = |t: &str| mistakes(t, Shell).into_iter().map(|m| (m.line + 1, m.what)).collect::<Vec<_>>();
        let case = "case $1 in\n  a) one ;;\n  b|c) two ;;\nesac\n";
        assert_eq!(wrong(&format!("{case}if true; then\n  three\n")), [(6, "Something is missing here: “fi”".to_string())]);
        assert_eq!(wrong(&format!("f() {{\n{case}")), [(1, "This “{” is never closed".to_string())]);
        assert_eq!(wrong("a=$(ls\necho 1\n"), [(1, "This “(” is never closed".to_string())]);
        assert_eq!(wrong(case), []);
    }

    /// Other tools know most languages better, but none helps with these.
    #[test]
    fn all_kinds_of_types_can_stand_before_a_name() {
        for (language, before) in [
            (CSharp, "class A { public string? "),
            (CSharp, "unsafe class A { int* "),
            (Dart, "  final String? "),
            (GraphQl, "type Tree { age: Int! "),
            (Sql, "CREATE TABLE trees ("),
        ] {
            assert!(search::may_define(language, before.as_bytes()), "{before}");
        }
        assert!(!search::may_define(Tsx, b"a ? "), "a condition");
        assert!(!search::may_define(CSharp, b"plant("), "a value");
    }

    /// An agent or a machine can write code that nobody would. It may not be understood, but it must not end Hexcomb.
    #[test]
    fn code_can_be_nested_as_deep_as_it_likes() {
        let deep = |before: &str, open: &str, middle: &str, close: &str, after: &str| {
            format!("{before}{}{middle}{}{after}", open.repeat(20_000), close.repeat(20_000))
        };
        for (language, text) in [
            (JavaScript, deep("const ", "[", "a", "=1]", " = b\nlet last = 1\n")),
            (Tsx, deep("function f(", "{a: ", "a", "}", ") {}\nlet last = 1\n")),
            (JavaScript, deep("x = ", "(", "a", ")", "\nlet last = 1\n")),
            (Rust, deep("use a::", "{", "b", "}", ";\nfn last() {}\n")),
            (Rust, deep("use ", "a::{", "b", "}", ";\nfn last() {}\n")),
            (Python, deep("", "(", "a", ")", " = 1\nlast = 1\n")),
        ] {
            let r = read(&text, language).unwrap();
            assert!(r.items.iter().any(|i| i.name == "last"), "{language:?}: what follows is still found");
            imports::imports(parse(&text, language).unwrap().root_node(), &text, language);
        }
    }

    /// The grammar for Swift has no name for the place where a macro's name stands.
    #[test]
    fn macros_in_swift_are_found() {
        let text = "@freestanding(expression) macro shout() -> Int = #externalMacro(module: \"M\", type: \"L\")\n";
        let all = read(text, Swift).unwrap().items;
        assert_eq!(all.iter().map(|i| (i.name.as_str(), i.kind)).collect::<Vec<_>>(), [("shout", Kind::Macro)]);
        let places = look_in("a.swift", &format!("{text}let n = #shout()\n"), Swift, "shout", &[]);
        assert_eq!(places.iter().map(|p| (p.line, p.defines)).collect::<Vec<_>>(), [(0, Some(Kind::Macro)), (1, None)]);
    }

    /// The quick look must never rule out what the thorough one finds.
    #[test]
    fn no_definition_is_ruled_out_by_what_stands_before_it() {
        let samples = [
            (
                Rust,
                "mod a { pub(crate) const N: u8 = 1; }\nenum K { A, B { x: u8 }, C(u8) }\n#[a]\nstruct T { pub b: u8, c: u8 }\nmacro_rules! m { () => {} }\n/* x */ fn f() {}\n// return\nstatic S: u8 = 1; unsafe fn g() {} async fn h() {} union U { a: u8 }",
            ),
            (
                Tsx,
                "export const f = () => 1, n = 2;\nconst { a, b: c, d: [e], ...r } = f();\nclass A { #p = 1; static async *run() {} constructor(private readonly db: Db) {} get v() { return 1 } }\ntype T = { k?: 1; readonly z: 2 }\nenum E { P, Q = 2 }\nexport default function g() {}",
            ),
            (Python, "N, M = 1, 2\nclass A:\n    k: int = 1\n    @property\n    async def f(self):\n        self.a = 1\nif N: Z = 1\n"),
            (
                Go,
                "package a\nconst (\n A = 1\n B\n)\nvar x, y int\ntype T[K any] struct { X, Y int; *Z }\ntype I interface { F() }\nfunc (t *T[K]) G() {}\nfunc H() {}",
            ),
            (
                Java,
                "class A<T> { List<T> x, y; int[] z; A() {} @Over public static <K> Map<K, T> f() {} enum K { P, Q(1) } }\nrecord R(int a, List<T> b) {}\ninterface I { int N = 1; }",
            ),
            (
                Cpp,
                "#define N 1\nnamespace a { class T { public: T(); ~T(); int *g(int n); T &h(); int x = 0, *y; std::vector<int> v; }; }\nint a::T::g(int n) { return n; }\ntypedef struct { int z; } P;\nint (*q)(int);\nenum { E1, E2 };",
            ),
            (
                Swift,
                "struct T { let a: Int\n  static var b = 1\n  init() {}\n  func f() {} }\nenum K { case p(Int), q; indirect case r }\nextension T { static let m = 1 }\nprotocol P { func g()\n var w: Int { get } }",
            ),
            (
                Php,
                "<?php\nconst N = 1;\nabstract class A { const M = 1; private ?int $x = 0; public function __construct(private readonly int $n) {} abstract function q(); }\nfunction &f() {}\nenum K: string { case B = 'a'; }",
            ),
            (Shell, "a=1\nexport b=2\nf() { :; }\nfunction g { :; }\n[ -n \"$a\" ] && c=1\n"),
        ];
        for (language, text) in samples {
            let r = read(text, language).unwrap();
            assert!(r.items.len() > 4, "{language:?}");
            for i in r.items.iter().filter(|i| i.kind != Kind::Part && !i.inner) {
                assert!(search::may_define(language, &text.as_bytes()[..i.start]), "{language:?}: {} {}", i.kind.name(), i.name);
            }
        }
    }
}
