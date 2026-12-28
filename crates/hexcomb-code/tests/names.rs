//! Where names lead. In the samples, `▸` stands before the name someone asks about and `◂` before the place it should lead to.
use hexcomb_code::{Answer, Form, Kind, Place, best, look_in, read, under, uses_inside, wanted};
use hexcomb_search::Names;
use hexcomb_text::Language::{self, *};

/// Takes the marks out and says where they were: line and byte.
fn marks(sample: &str) -> (String, (usize, usize), Option<(usize, usize)>) {
    let (mut text, mut from, mut to) = (String::new(), None, None);
    for c in sample.chars() {
        let here = (text.matches('\n').count(), text.len() - text.rfind('\n').map_or(0, |i| i + 1));
        match c {
            '▸' => from = Some(here),
            '◂' => to = Some(here),
            c => text.push(c),
        }
    }
    (text, from.expect("a place to start from"), to)
}

#[test]
fn local_names_lead_to_where_they_are_declared() {
    let all: &[(Language, &str)] = &[
        (Rust, "fn a(◂n: u8) { ▸n }"),
        (Rust, "fn a(n: u8) { let ◂n = n + 1; ▸n }"),
        (Rust, "fn a(◂n: u8) { let n = ▸n + 1; }"),
        (Rust, "fn a() { let ◂n = 1; { let n = 2; } ▸n }"),
        (Rust, "fn a() { if let Some(◂k) = b { ▸k } }"),
        (Rust, "fn a() { for (i, ◂k) in b { ▸k } }"),
        (Rust, "fn a() { b.map(|◂k| ▸k + 1) }"),
        (Rust, "fn a() { match b { Some(◂k) if k > 1 => ▸k, k => 1 } }"),
        (Rust, "fn a() { let P { x: ◂y, .. } = b; ▸y }"),
        (Rust, "fn a<◂T>(t: ▸T) {}"),
        (Rust, "fn a() { let ◂n = 1; println!(\"{}\", ▸n) }"),
        (Rust, "fn a() { fn ◂b() {} ▸b() }"),
        (TypeScript, "const f = (◂a: A) => ▸a"),
        (TypeScript, "function f({ a, b: ◂c = 1 }: P, ...r) { return ▸c }"),
        (TypeScript, "function f({ ◂a }: P) { return ▸a }"),
        (TypeScript, "function f() { for (const ◂i of a) { ▸i } }"),
        (TypeScript, "function f() { try {} catch (◂e) { ▸e } }"),
        (TypeScript, "function f() { if (a) { var ◂x = 1 } return ▸x }"),
        (TypeScript, "function f() { const [◂x, y] = a; return () => ▸x }"),
        (Tsx, "function F() { const ◂go = () => 1; return <a onClick={▸go} /> }"),
        (JavaScript, "function f(◂a) { return { ▸a } }"),
        (Python, "def f(◂a, b=1):\n    return ▸a"),
        (Python, "def f():\n    if a:\n        ◂x = 1\n    return ▸x"),
        (Python, "def f():\n    with open(p) as ◂g:\n        ▸g.read()"),
        (Python, "def f():\n    return [▸q for ◂q in r]"),
        (Python, "def f():\n    for i, (j, ◂k) in r:\n        ▸k"),
        (Go, "package a\nfunc (◂t *T) F(n int) { ▸t.x() }"),
        (Go, "package a\nfunc F() { if ◂err := f(); err != nil { use(▸err) } }"),
        (Go, "package a\nfunc F() { for i, ◂k := range x { use(▸k) } }"),
        (Go, "package a\nfunc F() { var ◂z int; use(▸z) }"),
        (Java, "class A { int f(int ◂n) { return ▸n; } }"),
        (Java, "class A { void f() { for (T ◂t : k) { use(▸t); } } }"),
        (Java, "class A { void f() { k.map(◂x -> ▸x); } }"),
        (Java, "class A { int ◂age; int f() { return ▸age; } }"),
        (C, "int f(int ◂n) { return ▸n; }"),
        (C, "int f() { int *p = 0, ◂k[3]; return ▸k[0]; }"),
        (Cpp, "void f() { for (auto &◂k : v) use(▸k); }"),
        (Cpp, "void f() { auto [a, ◂b] = g(); use(▸b); }"),
        (Swift, "func f(by ◂n: Int) -> Int { return ▸n }"),
        (Swift, "func f() { guard let ◂z = a else { return }\n  use(▸z) }"),
        (Swift, "func f() { a.map { ◂x in ▸x } }"),
        (Swift, "struct A { var ◂age = 1\n  func f() -> Int { ▸age } }"),
        (Php, "<?php function f($a) { ◂$x = 1; $g = fn($y) => ▸$x; }"),
        (Php, "<?php function f(◂$a) { return ▸$a; }"),
        (Shell, "◂top=1\nf() { echo \"$▸top\"; }"),
        (Shell, "f() { local ◂n=$1; echo \"${▸n}\"; }"),
    ];
    for (language, sample) in all {
        let (text, from, to) = marks(sample);
        let to = to.unwrap();
        // In PHP the marks stand before the `$`, which isn't part of the name.
        let skip = usize::from(*language == Php);
        let u = under(&text, *language, from.0, from.1 + skip).unwrap_or_else(|| panic!("no name in {sample}"));
        let l = u.local.unwrap_or_else(|| panic!("nothing found in {sample}"));
        assert_eq!((l.spot.line, l.spot.at.start), (to.0, to.1 + skip), "{sample}");
    }
}

#[test]
fn what_is_not_local_is_not_taken_for_it() {
    for (language, sample) in [
        (Rust, "fn a() { { let n = 1; } ▸n }"),
        (Rust, "fn a(age: u8) { t.▸age }"),
        (Rust, "fn a() -> ▸Tree { let tree = 1; }"),
        (Rust, "fn a() { match b { ▸LIMIT => 1 } }"),
        (TypeScript, "function f(age) { return t.▸age }"),
        (TypeScript, "function f(age) { return { ▸age: 1 } }"),
        (Python, "def f(age):\n    return g(▸age=1)"),
        (Python, "x = 1\ndef f():\n    return ▸x"),
        (Go, "package a\nfunc F(Age int) { _ = Tree{▸Age: 1} }"),
        (Java, "class A { void f(int grow) { t.▸grow(); } }"),
        (Cpp, "class Tree { Tree(int a); ▸Tree next(); };"),
        (Php, "<?php function f($age) { return $this->▸age; }"),
        (Shell, "echo $▸HOME"),
    ] {
        let (text, from, _) = marks(sample);
        let u = under(&text, language, from.0, from.1).unwrap_or_else(|| panic!("no name in {sample}"));
        assert_eq!(u.local, None, "{sample}");
    }
}

#[test]
fn a_name_says_how_it_is_used_and_where_it_comes_from() {
    let ask = |language, sample: &str| {
        let (text, from, _) = marks(sample);
        under(&text, language, from.0, from.1).unwrap()
    };
    let u = ask(Rust, "use std::fs;\nfn a() { fs::▸read(p) }");
    assert_eq!((u.form, u.through.join("."), u.import.unwrap().path.join(".")), (Form::MemberCall, "fs".into(), "std.fs".into()));
    let u = ask(Rust, "use crate::a::{b::C, d as e};\nfn a() { ▸e() }");
    assert_eq!((u.form, wanted(&u), u.import.as_ref().unwrap().path.join(".")), (Form::Call, "d", "crate.a".into()));
    let u = ask(Rust, "impl Tree { fn a(&self) { self.▸grow() } }");
    assert_eq!((u.form, u.inside.as_deref(), u.import), (Form::MemberCall, Some("Tree"), None));
    let u = ask(Rust, "fn a() { for i in 0..▸n {} }");
    assert_eq!(u.form, Form::Plain, "two dots are a range");
    let u = ask(Rust, "fn a(t: &Tree) { t.▸grow() }");
    assert_eq!(u.hint, "t: &Tree");
    let u = ask(TypeScript, "import * as api from '../lib/api.js';\napi.▸get()");
    let i = u.import.unwrap();
    assert_eq!((i.up, i.path.join("."), i.name), (2, "lib.api".into(), "get".into()));
    let u = ask(TypeScript, "import Tree from './tree';\nnew ▸Tree()");
    assert_eq!((wanted(&u), u.import.as_ref().unwrap().name.as_str()), ("Tree", "default"));
    let u = ask(Python, "from .a.b import c as d\n▸d()");
    assert_eq!((wanted(&u), u.import.as_ref().unwrap().up), ("c", 1));
    let u = ask(Python, "import os.path as p\np.▸join(a)");
    assert_eq!(u.import.unwrap().path.join("."), "os.path");
    let u = ask(Go, "package a\nimport \"x.com/y/util/v2\"\nfunc F() { util.▸Max(1) }");
    assert_eq!(u.import.unwrap().path.join("/"), "x.com/y/util/v2");
    let u = ask(Java, "import a.b.Tree;\nclass A { ▸Tree t; }");
    assert_eq!((u.form, u.import.unwrap().path.join(".")), (Form::Type, "a.b".into()));
    let u = ask(Php, "<?php\nuse App\\Models\\{User, Role as R};\nfunction f() { return new ▸R(); }");
    assert_eq!((wanted(&u), u.import.as_ref().unwrap().path.join(".")), ("Role", "App.Models".into()));
    let u = ask(Tsx, "import { Tree } from './tree';\nconst a = <Tree ▸age={1} kind=\"x\" />");
    assert_eq!((u.import.unwrap().path.join("."), u.beside), ("tree".into(), vec!["kind".to_string()]));
    let u = ask(TypeScript, "a(tree.kind, tree.▸age, tree.kind, other.x)");
    assert_eq!(u.beside, ["kind"]);
}

/// A project of a few files, and what a name in the first of them leads to.
fn asks(files: &[(&str, &str)]) -> Answer {
    let (text, from, _) = marks(files[0].1);
    let language = Language::of(files[0].0).unwrap();
    let u = under(&text, language, from.0, from.1).unwrap();
    assert_eq!(u.local, None);
    let all: Vec<Place> = std::iter::once((files[0].0, text.as_str()))
        .chain(files[1..].iter().copied())
        .filter(|f| Language::of(f.0) == Some(language))
        .flat_map(|(p, t)| look_in(p, t, language, wanted(&u), &u.beside))
        .collect();
    best(&u, files[0].0, language, &all, &Names::new(files.iter().map(|f| f.0.to_string())))
}

#[test]
fn the_right_one_of_several_definitions_is_found() {
    let go = |files: &[(&str, &str)]| match asks(files) {
        Answer::Go(p, sure) => (p.path, p.line + 1, sure),
        a => panic!("{:?}\n{a:?}", files[0]),
    };
    let to = |p: &str, l| (p.to_string(), l, true);
    // By import.
    assert_eq!(
        go(&[
            ("src/a.ts", "import { plant } from './b';\n▸plant()"),
            ("src/b.ts", "export function plant() {}"),
            ("lib/b.ts", "export function plant() {}")
        ]),
        to("src/b.ts", 1)
    );
    assert_eq!(
        go(&[("app/a.py", "from app.trees import plant\n▸plant()"), ("x.py", "def plant(): 1"), ("app/trees.py", "\ndef plant(): 1")]),
        to("app/trees.py", 2)
    );
    assert_eq!(
        go(&[
            ("cmd/a.go", "package a\nimport \"x.com/p/tree\"\nfunc F() { tree.▸Plant() }"),
            ("bush/b.go", "package bush\nfunc Plant() {}"),
            ("tree/b.go", "package tree\nfunc Plant() {}")
        ]),
        to("tree/b.go", 2)
    );
    assert_eq!(
        go(&[
            ("src/a.rs", "use crate::tree::plant;\nfn a() { ▸plant() }"),
            ("src/bush.rs", "pub fn plant() {}"),
            ("src/tree.rs", "pub fn plant() {}")
        ]),
        to("src/tree.rs", 1)
    );
    // By type.
    let two = ("src/b.rs", "struct Tree;\nimpl Tree { fn grow() {} }\nstruct Bush;\nimpl Bush { fn grow() {} }");
    assert_eq!(go(&[("src/a.rs", "fn a() { Bush::▸grow() }"), two]), to("src/b.rs", 4));
    assert_eq!(go(&[("src/a.rs", "fn a(t: &Tree) { t.▸grow() }"), two]), to("src/b.rs", 2));
    assert_eq!(go(&[("src/a.rs", "impl Bush { fn b(&self) { self.▸grow() } }"), two]), to("src/b.rs", 4));
    // By what is used together.
    assert_eq!(
        go(&[("a.ts", "f(s.kind, s.▸age, s.rows)"), ("b.ts", "interface A { age: 1 }\ninterface B { age: 1; kind: 2; rows: 3 }")]),
        to("b.ts", 2)
    );
    // In the same file, before all others.
    assert_eq!(go(&[("a.py", "def f(): ▸g()\n\ndef g(): 1"), ("b.py", "def g(): 1")]), to("a.py", 3));
    // The body, not the announcement.
    assert_eq!(
        go(&[("a.c", "void a() { ▸grow(1); }"), ("grow.h", "int grow(int n);"), ("grow.c", "int grow(int n) { return n; }")]).0,
        "grow.c"
    );
    // A whole file.
    assert_eq!(go(&[("src/a.ts", "import * as ▸b from './b';"), ("src/b.ts", "")]), to("src/b.ts", 1));
    assert_eq!(
        go(&[("src/a.rs", "use crate::▸tree::plant;"), ("src/tree.rs", "pub fn plant() {}"), ("b/bush.rs", "")]),
        to("src/tree.rs", 1)
    );
    assert_eq!(go(&[("app/a.py", "from app import ▸trees"), ("app/trees.py", "")]), to("app/trees.py", 1));
    assert_eq!(go(&[("src/lib.rs", "mod ▸tree;"), ("src/tree.rs", ""), ("tree.rs", "")]), to("src/tree.rs", 1));
    // Only the name says so.
    assert_eq!(go(&[("a.ts", "f().▸age"), ("b.ts", "interface A { age: 1 }")]), ("b.ts".into(), 1, false));
}

#[test]
fn names_from_outside_are_not_confused_with_ours() {
    let ours = ("src/b.rs", "struct T;\nimpl T { pub fn read() {} }\npub fn read() {}");
    for (sample, says) in
        [(("src/a.rs", "use std::fs;\nfn a() { fs::▸read(p) }"), "std::fs"), (("src/a.rs", "use serde::▸read;"), "serde::read")]
    {
        let a = asks(&[sample, ours]);
        assert!(matches!(&a, Answer::Nowhere(w) if w.contains(says) && w.contains("outside")), "{a:?}");
    }
    let a = asks(&[("a.tsx", "const a = <div ▸className=\"x\" />"), ("b.tsx", "interface P { className: string }")]);
    assert!(matches!(&a, Answer::Nowhere(w) if w.contains("<div>")), "{a:?}");
    assert_eq!(asks(&[("a.ts", "▸nothing()")]), Answer::Nowhere("“nothing” isn't defined in this project".into()));
}

#[test]
fn places_leave_out_other_things_with_the_same_name() {
    let text = "use tree::grow;\nfn a(grow: u8) { grow }\nfn b() { grow(); t.grow(); } // grow\nconst S: &str = \"grow\";\nfn grow() {}\n";
    let all = look_in("a.rs", text, Rust, "grow", &[]);
    let short: Vec<_> = all.iter().map(|p| (p.line + 1, p.at.start, p.defines, p.member, p.import)).collect();
    assert_eq!(
        short,
        [(1, 10, None, true, true), (3, 9, None, false, false), (3, 19, None, true, false), (5, 3, Some(Kind::Function), false, false)]
    );
    assert_eq!((all[1].text.as_str(), &all[1].text[all[1].mark.clone()]), ("fn b() { grow(); t.grow(); } // grow", "grow"));
}

#[test]
fn uses_of_a_local_name_stay_in_its_scope() {
    let (text, from, _) = marks("fn a(▸n: u8) { n + 1; { let n = 2; n } n; t.n }\nfn b(n: u8) { n }");
    let l = under(&text, Rust, from.0, from.1).unwrap().local.unwrap();
    assert_eq!(uses_inside(&text, Rust, &l).iter().map(|s| (s.line, s.at.start)).collect::<Vec<_>>(), [(0, 5), (0, 14), (0, 38)]);
}

/// A bundled file has thousands of uses of one short name. Nobody should wait for them.
#[test]
fn many_uses_of_a_name_take_no_time() {
    let many = |one: &dyn Fn(usize) -> String| (0..3000).map(one).collect::<String>();
    for (language, text) in [
        (JavaScript, format!("function f(▸e){{{}}}\n", many(&|i| format!("e(e.a{i});g{i}=function(){{return e+{i}}};")))),
        (Php, format!("<?php\nfunction f($▸e) {{\n{}}}\n", many(&|i| format!("g($e, $e->a{i});\n")))),
        (Shell, format!("▸e=1\n{}", many(&|i| format!("echo $e a{i} \"$e\"\n")))),
    ] {
        let (text, from, _) = marks(&text);
        let l = under(&text, language, from.0, from.1).unwrap().local.unwrap();
        let start = std::time::Instant::now();
        assert!(uses_inside(&text, language, &l).len() > 6000, "{language:?}");
        // It is well under a second here. A slow computer in a test without optimisation still gets its chance.
        assert!(start.elapsed().as_secs() < 20, "{language:?} took {:?}", start.elapsed());
    }
}

fn outline(language: Language, text: &str) -> String {
    let r = read(text, language).unwrap();
    assert_eq!(r.mistakes, [], "{text}");
    r.items
        .iter()
        .filter(|i| !i.inner)
        .map(|i| format!("{}{} {}", "  ".repeat(i.depth), i.kind.name(), i.name))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn outlines_show_what_a_file_contains() {
    assert_eq!(
        outline(
            Rust,
            "mod a { const N: u8 = 1; }\nenum K { A, B { x: u8 } }\nimpl<T> Show for Tree<T> { fn go() { let x = 1; fn hidden() {} } }\nmacro_rules! m { () => {} }"
        ),
        "module a\n  constant N\nenum K\n  variant A\n  variant B\n  field x\npart impl Show for Tree<T>\n  method go\nmacro m"
    );
    assert_eq!(
        outline(
            TypeScript,
            "export const f = () => { const x = 1 }, n = 2;\nclass A { #p = 1; constructor(private db: Db) {} get v() { return 1 } }\ntype T = { a: 1 }\nenum E { A, B = 2 }"
        ),
        "function f\nconstant n\nclass A\n  field #p\n  method constructor\n    field db\n  method v\ntype T\n  field a\nenum E\n  variant A\n  variant B"
    );
    assert_eq!(
        outline(
            Python,
            "N = 1\nclass A:\n    k = 1\n    def __init__(self):\n        self.a = 1\n        b = 2\n    def f(self):\n        self.a = 2\n"
        ),
        "variable N\nclass A\n  field k\n  method __init__\n    field a\n  method f"
    );
    assert_eq!(
        outline(
            Go,
            "package a\nconst A = 1\ntype T struct { X, Y int }\ntype I interface { F() }\nfunc (t *T) G() { x := 1 }\nfunc H() {}"
        ),
        "constant A\nclass T\n  field X\n  field Y\ninterface I\n  method F\nmethod G\nfunction H"
    );
    assert_eq!(
        outline(
            Java,
            "class A { int x, y; A() {} void f() { int z; } enum K { P } }\nrecord R(int a) {}\ninterface I { int N = 1; void g(); }"
        ),
        "class A\n  field x\n  field y\n  method A\n  method f\n  enum K\n    variant P\nclass R\n  field a\ninterface I\n  constant N\n  method g"
    );
    assert_eq!(
        outline(
            Cpp,
            "#define N 1\nnamespace a { class T { public: T(); int g(int n) const; int x = 0; }; }\nint a::T::g(int n) const { int y; return n; }\ntypedef struct { int z; } P;\nint *h(void) { return 0; }"
        ),
        "macro N\nmodule a\n  class T\n    method T\n    method g\n    field x\nmethod g\ntype P\n  field z\nfunction h"
    );
    assert_eq!(
        outline(
            Swift,
            "struct T { let a: Int\n  init() {}\n  func f(n: Int) { let b = 1 } }\nenum K { case p(Int), q }\nextension T { static let m = 1 }\nprotocol P { func g() }"
        ),
        "class T\n  field a\n  method init\n  method f\nenum K\n  variant p\n  variant q\npart T\n  field m\ninterface P\n  method g"
    );
    assert_eq!(
        outline(
            Php,
            "<?php\nconst N = 1;\nclass A { const M = 1; private int $x = 0; function __construct(private int $n) { $y = 1; } }\nfunction f() {}"
        ),
        "constant N\nclass A\n  field M\n  field x\n  method __construct\n    field n\nfunction f"
    );
    assert_eq!(outline(Shell, "a=1\nf() { b=2; }\na=3\n"), "variable a\nfunction f");
    assert_eq!(outline(Markdown, "## One\n\n### Two\n\nThree\n-----\n\n```\n# no\n```\n"), "heading One\n  heading Two\nheading Three");
}

#[test]
fn mistakes_are_named_where_a_person_would_look() {
    let find = |language, text: &str| {
        read(text, language).unwrap().mistakes.into_iter().map(|m| format!("{}:{} {}", m.line + 1, m.at.start, m.what)).collect::<Vec<_>>()
    };
    assert_eq!(find(Rust, "fn a() {\n    if b {\n        c();\n}\n\nfn d() {}\n"), ["2:9 This “{” is never closed"]);
    assert_eq!(find(Rust, "fn a() {\n    b(c;\n}\n"), ["2:5 This “(” is never closed"]);
    assert_eq!(find(TypeScript, "function a() {\n  b()\n}}\n"), ["3:1 Nothing opens this “}”"]);
    let lost = "fn a() {\n    if b\n        c();\n    }\n    d();\n}\n\nfn e() {}\n";
    assert_eq!(find(Rust, lost), ["4:4 Nothing opens this “}”"], "and not the last one in the file");
    assert_eq!(find(Rust, "fn a() {\n    let b = 1\n    let c = 2;\n}\n"), ["2:12 Something is missing here: “;”"]);
    assert_eq!(find(Python, "def a():\n    return 1 +* 2\n").len(), 1);
    assert_eq!(find(Json, "{\n  \"a\": 1,\n  \"b\": 2,\n}\n").len(), 1);
    assert_eq!(find(Rust, "fn a() {}\n<<<<<<< ours\nfn b() {}\n=======\n>>>>>>> theirs\n").len(), 3);
    for fine in ["const a = <p>Tactics & Subs</p>;", "const a = `${b({ c: 1 })}`;"] {
        assert_eq!(find(Tsx, fine), [""; 0], "{fine}")
    }
    assert_eq!(find(C, "#ifdef A\nint f() {\n#else\nint f(int a) {\n#endif\n}\n"), [""; 0], "macros make C impossible to judge");
}

/// Everybody can use a method of a type, so asking for its usages where it is defined must not stop at the end of the type.
#[test]
fn what_belongs_to_a_type_is_not_local_where_it_is_defined() {
    let local = |l: Language, text: &str, name: &str| {
        let (line, t) = text.lines().enumerate().find(|(_, t)| t.contains(name)).unwrap();
        let u = under(text, l, line, t.find(name).unwrap()).unwrap();
        assert!(u.defines.is_some(), "{l:?}: {name}");
        u.local.is_some_and(|l| !l.member)
    };
    for (l, text) in [
        (Language::Rust, "impl Store {\n    pub fn plant(&self) {}\n}\n"),
        (Language::Rust, "trait Grow {\n    fn plant(&self);\n}\n"),
        (Language::Rust, "impl Store {\n    const plant: u8 = 1;\n}\n"),
        (Language::Java, "class Store {\n  void plant() {}\n}\n"),
        (Language::Java, "interface Store {\n  void plant();\n}\n"),
        (Language::TypeScript, "class Store {\n  plant() {}\n}\n"),
        (Language::TypeScript, "interface Store {\n  plant(): void\n}\n"),
        (Language::Python, "class Store:\n    def plant(self):\n        pass\n"),
        (Language::Go, "package a\nfunc (s *Store) plant() {}\n"),
        (Language::Go, "package a\ntype Store interface {\n  plant()\n}\n"),
        (Language::Cpp, "class Store {\npublic:\n  void plant() {}\n};\n"),
        (Language::Swift, "struct Store {\n  func plant() {}\n}\n"),
        (Language::Swift, "protocol Store {\n  func plant()\n}\n"),
        (Language::Php, "<?php\nclass Store {\n  function plant() {}\n}\n"),
    ] {
        assert!(!local(l, text, "plant"), "{l:?}\n{text}")
    }
    // A function in a function still is.
    assert!(local(Language::Rust, "fn a() {\n    fn plant() {}\n    plant()\n}\n", "plant"));
    // And a method doesn't take the place of a function with the same name.
    let text = "fn plant() {}\nimpl Store {\n    fn plant(&self) {\n        plant()\n    }\n}\n";
    assert_eq!(under(text, Language::Rust, 3, 8).unwrap().local, None);
}
