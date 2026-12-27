//! Every grammar that is downloaded, tested as part of a program and as the program itself.
//!
//! `cargo test -p hexcomb-grammar --all-features`
#![cfg(all(feature = "csharp", feature = "dart", feature = "kotlin", feature = "queries", feature = "ruby", feature = "scala"))]
use hexcomb_code::{Grammars, Kind, look_in, mistakes, read, under};
use hexcomb_text::{Class, Language, Pack, colour};
use std::{fs, path::PathBuf, process::Command};

/// Takes the marks out of a sample: `▸` stands before the name someone asks about and `◂` before the place it leads to.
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
    (text, from.unwrap(), to)
}
fn outline(language: Language, text: &str) -> String {
    let r = read(text, language).unwrap();
    assert_eq!(r.mistakes, [], "{text}");
    let line = |i: &hexcomb_code::Item| format!("{}{} {}", "  ".repeat(i.depth), i.kind.name(), i.name);
    r.items.iter().filter(|i| !i.inner).map(line).collect::<Vec<_>>().join("\n")
}
/// The kind of a word in a text, by its colour.
fn class(language: Language, text: &str, word: &str) -> Class {
    let c = colour(text, language, None).unwrap();
    let at = text.find(word).unwrap();
    let (line, from) = (text[..at].matches('\n').count(), at - text[..at].rfind('\n').map_or(0, |i| i + 1));
    let mut end = 0;
    let part = c.line(line).iter().find(|p| {
        end += p.0 as usize;
        from < end
    });
    part.map_or(Class::Plain, |p| p.1)
}

/// Checks samples where a name is local, and some where it isn't.
fn leads(language: Language, local: &[&str], other: &[&str]) {
    for sample in local {
        let (text, from, to) = marks(sample);
        let u = under(&text, language, from.0, from.1).unwrap_or_else(|| panic!("no name in {sample}"));
        let l = u.local.unwrap_or_else(|| panic!("nothing found in {sample}"));
        assert_eq!(Some((l.spot.line, l.spot.at.start)), to, "{sample}");
    }
    for sample in other {
        let (text, from, _) = marks(sample);
        assert_eq!(under(&text, language, from.0, from.1).unwrap_or_else(|| panic!("no name in {sample}")).local, None, "{sample}");
    }
}

#[test]
fn every_language_in_the_program_has_colours() {
    let here: Vec<_> = Language::ALL.iter().filter(|l| l.grammar().is_some()).collect();
    assert_eq!(here.len(), 9);
    for l in here {
        assert!(colour("x", *l, None).is_some(), "{l:?}");
        let remark = format!("{} hello\n", l.comment().unwrap());
        assert_eq!(class(*l, &remark, "hello"), Class::Comment, "{l:?}")
    }
    assert_eq!(class(Language::Kotlin, "package a\n", "package"), Class::Keyword);
}

mod kotlin {
    use super::*;
    use Language::Kotlin;

    #[test]
    fn local_names() {
        leads(
            Kotlin,
            &[
                "fun a(◂n: Int) = ▸n",
                "fun a() {\n  val ◂x = 1\n  use(▸x)\n}",
                "fun a() {\n  val (p, ◂q) = f()\n  use(▸q)\n}",
                "fun a() {\n  for (◂i in k) use(▸i)\n}",
                "fun a() {\n  for ((k, ◂v) in m) use(▸v)\n}",
                "fun a() {\n  k.map { ◂x -> ▸x.age }\n}",
                "fun a() {\n  try { f() } catch (◂e: Exception) { log(▸e) }\n}",
                "fun a() {\n  when (val ◂w = f()) {\n    is Tree -> ▸w\n    else -> 0\n  }\n}",
                "class A {\n  val ◂age = 1\n  fun f() = ▸age\n}",
                "fun a() {\n  fun ◂b() = 1\n  ▸b()\n}",
            ],
            &["fun a(age: Int) = t.▸age", "class A(val age: Int) {\n  fun f() = ▸age\n}", "fun a(t: ▸Tree) = 1"],
        )
    }

    #[test]
    fn outline_and_imports() {
        let text = "import a.c.Tree\nimport a.c.Bush as B\n\nclass Farm(val name: String, n: Int) : Plant() {\n    val age = 1\n    companion object {\n        const val MAX = 3\n    }\n    constructor() : this(\"\", 1)\n    fun grow(by: Int): Int {\n        val hidden = 1\n        return by\n    }\n}\nenum class Kind(val id: Int) {\n    APPLE(1), PEAR(2);\n}\ninterface Grows {\n    fun grow(n: Int): Int\n}\nobject One\nfun String.shout() = this\nval top = 1\ntypealias Trees = List<Tree>\n";
        assert_eq!(
            outline(Kotlin, text),
            "class Farm\n  field name\n  field age\n  field MAX\n  method constructor\n  method grow\nenum Kind\n  field id\n  variant APPLE\n  variant PEAR\ninterface Grows\n  method grow\nclass One\nfunction shout\nconstant top\ntype Trees"
        );
        let (text, from, _) = marks("import a.c.Bush as B\nfun f() = ▸B()");
        let i = under(&text, Kotlin, from.0, from.1).unwrap().import.unwrap();
        assert_eq!((i.path.join("."), i.name), ("a.c".into(), "Bush".into()));
    }

    #[test]
    fn only_brackets_count_as_mistakes() {
        assert_eq!(mistakes("fun a() {\n    if (b) {\n        c()\n}\n", Kotlin)[0].what, "This “{” is never closed");
        assert_eq!(mistakes("class A { fun f() {} }\n", Kotlin), [], "the grammar can't read this, but it is fine");
    }

    #[test]
    fn colours() {
        let text = "class Farm { val name = \"x\" // hi\n fun grow() = 12 }";
        let all = ["class", "\"x\"", "hi", "grow", "12"].map(|w| class(Kotlin, text, w));
        assert_eq!(all, [Class::Keyword, Class::Text, Class::Comment, Class::Function, Class::Number]);
    }
}

#[test]
fn scala() {
    use Language::Scala;
    leads(
        Scala,
        &[
            "object A { def f(◂n: Int) = ▸n }",
            "object A { def f() = { val ◂x = 1; use(▸x) } }",
            "object A { def f() = for { ◂t <- kids } yield ▸t }",
            "object A { def f() = kids.map(◂x => ▸x.age) }",
            "object A { def f(a: Int) = a match { case ◂z if z > 1 => ▸z } }",
            "object A { def f() = try g() catch { case ◂e: Ex => log(▸e) } }",
            "class A { val ◂age = 1; def f() = ▸age }",
        ],
        &["object A { def f(age: Int) = t.▸age }", "object A { def f(a: Int) = a match { case ▸Max => 1 } }"],
    );
    assert_eq!(
        outline(
            Scala,
            "class Farm(val name: String) extends Plant {\n  val age = 1\n  def grow(by: Int): Int = { val next = 1; next }\n  type Id = Int\n}\nobject One { def apply() = 1 }\ntrait Grows { def h: Int }\nenum Kind { case A, B }\n"
        ),
        "class Farm\n  field name\n  field age\n  method grow\n  type Id\nclass One\n  method apply\ninterface Grows\n  method h\nenum Kind\n  variant A\n  variant B"
    );
    let (text, from, _) = marks("import a.c.{Tree, Bush => B}\nobject A { def f() = new ▸B() }");
    let i = under(&text, Scala, from.0, from.1).unwrap().import.unwrap();
    assert_eq!((i.path.join("."), i.name), ("a.c".into(), "Bush".into()));
    assert_eq!(class(Scala, "object A { def f() = 12 }", "object"), Class::Keyword);
}

#[test]
fn csharp() {
    use Language::CSharp;
    leads(
        CSharp,
        &[
            "class A { int F(int ◂n) { return ▸n; } }",
            "class A { int F() { var ◂x = 1; return ▸x; } }",
            "class A { void F() { foreach (var ◂t in kids) { Use(▸t); } } }",
            "class A { void F() { for (int ◂i = 0; i < 3; i++) { Use(▸i); } } }",
            "class A { void F() { kids.Select(◂x => ▸x.Age); } }",
            "class A { void F() { try {} catch (Ex ◂e) { Log(▸e); } } }",
            "class A { void F() { if (o is Tree ◂q) { Use(▸q); } } }",
            "class A { int ◂age = 1; int F() { return ▸age; } }",
            "class A { void F() { int ◂Inner() => 1; ▸Inner(); } }",
        ],
        &["class A { void F(int age) { Use(t.▸age); } }", "class A { ▸Tree F(int tree) { return null; } }"],
    );
    assert_eq!(
        outline(
            CSharp,
            "namespace A.B;\npublic class Farm : Plant {\n  private int age = 1, b;\n  public string Name { get; set; }\n  public Farm(int n) { age = n; }\n  public int Grow(int by) { var next = 1; return next; }\n  enum Kind { A, B = 2 }\n  delegate void D(int x);\n}\ninterface IGrows { int G(int n); }\nstruct S { public int X; }\nrecord P(int Y);\n"
        ),
        "class Farm\n  field age\n  field b\n  field Name\n  method Farm\n  method Grow\n  enum Kind\n    variant A\n    variant B\n  type D\ninterface IGrows\n  method G\nclass S\n  field X\nclass P\n  field Y"
    );
    assert_eq!(class(CSharp, "class A { int F() { return 12; } }", "class"), Class::Keyword);
}

#[test]
fn ruby() {
    use Language::Ruby;
    leads(
        Ruby,
        &[
            "def f(◂n)\n  ▸n\nend",
            "def f(a, ◂b = 1)\n  ▸b\nend",
            "def f\n  ◂x = 1\n  use(▸x)\nend",
            "def f\n  a, ◂c = g\n  ▸c\nend",
            "def f\n  kids.each { |◂t| use(▸t) }\nend",
            "def f\n  kids.each do |t, (u, ◂v)|\n    ▸v\n  end\nend",
            "def f\n  g\nrescue Ex => ◂e\n  log(▸e)\nend",
        ],
        &["def f(age)\n  t.▸age\nend", "def f\n  ▸Tree.new\nend", "def f\n  @age = 1\n  ▸@age\nend"],
    );
    assert_eq!(
        outline(
            Ruby,
            "module Farm\n  MAX = 3\n  class Tree < Plant\n    def initialize(age)\n      @age = age\n      x = 1\n    end\n    def grow\n      @age = 2\n    end\n    def self.make; end\n  end\nend\ndef top; end\n"
        ),
        "module Farm\n  constant MAX\n  class Tree\n    method initialize\n      field @age\n    method grow\n    method make\nfunction top"
    );
    assert_eq!(class(Ruby, "def f\n  \"x\"\nend", "def"), Class::Keyword);
    // A list of words opens a bracket as well, whichever one it is written with.
    for list in ["%w(one two)", "%i(one two)", "%w[one two]", "%w{one}\nb = %I(x y)"] {
        let wrong = |rest: &str| mistakes(&format!("a = {list}\n{rest}"), Ruby).into_iter().map(|m| m.what).collect::<Vec<_>>();
        assert_eq!(wrong("def f\n  g(1\nend\n"), ["This “(” is never closed"], "{list}");
        assert_eq!(wrong("def f\n  [1, 2\nend\n"), ["This “[” is never closed"], "{list}");
        assert!(wrong("def f\n  g(1)\nend\n").is_empty(), "{list}");
    }
}

#[test]
fn dart() {
    use Language::Dart;
    leads(
        Dart,
        &[
            "int f(int ◂n) { return ▸n; }",
            "int f() { var ◂x = 1; return ▸x; }",
            "void f() { for (var ◂t in kids) { use(▸t); } }",
            "void f() { for (int ◂i = 0; i < 3; i++) { use(▸i); } }",
            "void f() { kids.map((◂x) => ▸x.age); }",
            "void f() { try {} catch (◂e) { log(▸e); } }",
            "class A { int f(int ◂n) { return ▸n; } }",
            "class A { int ◂age = 1; int f() { return ▸age; } }",
        ],
        &["void f(int age) { use(t.▸age); }", "▸Tree f(int tree) { return g(); }"],
    );
    assert_eq!(
        outline(
            Dart,
            "class Farm extends Plant {\n  final int age;\n  static const max = 3;\n  Farm(this.age);\n  int grow(int by) { var next = 1; return next; }\n  int get h => 1;\n  void g();\n}\nenum Kind { a, b }\nmixin M { void f() {} }\nextension E on String { int g() => 1; }\ntypedef F = int Function(int);\nint top = 1;\nvoid plant(Tree t) {}\n"
        ),
        "class Farm\n  field age\n  field max\n  method Farm\n  method grow\n  method h\n  method g\nenum Kind\n  variant a\n  variant b\nclass M\n  method f\npart E\n  method g\ntype F\nvariable top\nfunction plant"
    );
    let (text, from, _) = marks("import '../tree.dart' as t;\nvoid f() { t.▸plant(); }");
    let i = under(&text, Dart, from.0, from.1).unwrap().import.unwrap();
    assert_eq!((i.path.join("/"), i.up, i.name), ("tree".into(), 2, "plant".into()));
    assert_eq!(class(Dart, "class A { int f() { return 12; } }", "class"), Class::Keyword);
}

mod queries {
    use super::*;
    use Language::{Cypher, GraphQl, Prisma, Sql};

    #[test]
    fn sql_knows_tables_and_their_columns() {
        let text = "CREATE TABLE farm.trees (id INT PRIMARY KEY, kind TEXT);\nCREATE VIEW old AS SELECT id FROM trees;\nCREATE INDEX by_kind ON trees (kind);\nALTER TABLE trees ADD COLUMN age INT;\nCREATE FUNCTION grow(n INT) RETURNS INT AS $$ SELECT n; $$ LANGUAGE sql;\n";
        assert_eq!(outline(Sql, text), "table trees\n  field id\n  field kind\nview old\nindex by_kind\nfield age\nfunction grow");
        let r = read(text, Sql).unwrap();
        assert_eq!(r.items.iter().find(|i| i.name == "age").unwrap().owner.as_deref(), Some("trees"));
        let all = look_in("a.sql", text, Sql, "trees", &[]);
        let short: Vec<_> = all.iter().map(|p| (p.line, p.defines)).collect();
        assert_eq!(short, [(0, Some(Kind::Table)), (1, None), (2, None), (3, None)]);
        assert_eq!(mistakes("SELECT * FORM trees WHERE (", Sql), [], "no dialect is known well enough to judge");
        let all = ["CREATE", "trees", "INT", "id"].map(|w| class(Sql, text, w));
        assert_eq!((all[0], all[2]), (Class::Keyword, Class::Type), "{all:?}");
    }

    #[test]
    fn the_other_query_languages() {
        assert_eq!(
            outline(
                GraphQl,
                "type Tree implements Node { id: ID! rows(first: Int = 10): [Row!]! }\nenum Kind { APPLE }\nquery Trees { trees { ...T } }\nfragment T on Tree { id }\ninput In { a: Int }\n"
            ),
            "class Tree\n  field id\n  field rows\nenum Kind\n  variant APPLE\nfunction Trees\nfunction T\nclass In\n  field a"
        );
        assert_eq!(
            outline(Prisma, "model Tree {\n  id Int @id\n  rows Row[]\n}\nenum Kind {\n  APPLE\n}\n"),
            "table Tree\n  field id\n  field rows\nenum Kind\n  variant APPLE"
        );
        assert_eq!(class(GraphQl, "type Tree { id: ID! }", "Tree"), Class::Type);
        assert_eq!(class(Prisma, "model Tree {\n  id Int @id\n}", "model"), Class::Keyword);
        assert_eq!(class(Cypher, "MATCH (t:Tree) RETURN t", "MATCH"), Class::Keyword);
    }
}

// ---- As a program -----------------------------------------------------------------------------------------------------

/// A folder with this very program in it, under the name of a pack.
struct Shed(PathBuf);
impl Shed {
    fn new(name: &str, pack: Pack) -> (Shed, Grammars) {
        let d = std::env::temp_dir().join(format!("hexcomb-pack-{name}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let g = Grammars::new(Some(d.clone()));
        fs::copy(env!("CARGO_BIN_EXE_hexcomb-grammar"), g.program(pack).unwrap()).unwrap();
        (Shed(d), g)
    }
}
impl Drop for Shed {
    fn drop(&mut self) {
        // Windows keeps a program that still runs.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// Asks through pipes. In these tests the grammar is part of this program too, so another language has to stand in for it.
#[test]
fn the_program_gives_the_same_answers() {
    let (_shed, _) = Shed::new("same", Pack::Kotlin);
    let program = _shed.0.join(format!("kotlin{}", std::env::consts::EXE_SUFFIX));
    let text = "class Farm {\n    val age = 1\n    fun grow(by: Int) = by + age\n}\n// 漢 é\n";
    let mut c = Command::new(program).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let ask = |c: &mut std::process::Child, what: &str| {
        use std::io::{Read, Write};
        let q = format!("{{\"language\":\"Kotlin\",\"text\":{},\"what\":{what}}}", serde_json::to_string(text).unwrap());
        let i = c.stdin.as_mut().unwrap();
        i.write_all(&(q.len() as u32).to_le_bytes()).unwrap();
        i.write_all(q.as_bytes()).unwrap();
        i.flush().unwrap();
        let o = c.stdout.as_mut().unwrap();
        let mut n = [0; 4];
        o.read_exact(&mut n).unwrap();
        let mut b = vec![0; u32::from_le_bytes(n) as usize];
        o.read_exact(&mut b).unwrap();
        String::from_utf8(b).unwrap()
    };
    let same = |a: String, b: String| assert_eq!(a, b);
    same(ask(&mut c, "\"Colours\""), serde_json::to_string(&colour(text, Language::Kotlin, None)).unwrap());
    same(ask(&mut c, "\"Read\""), serde_json::to_string(&read(text, Language::Kotlin)).unwrap());
    same(ask(&mut c, "{\"Under\":{\"line\":2,\"at\":31}}"), serde_json::to_string(&under(text, Language::Kotlin, 2, 31)).unwrap());
    same(
        ask(&mut c, "{\"LookIn\":{\"path\":\"a.kt\",\"name\":\"age\",\"beside\":[]}}"),
        serde_json::to_string(&look_in("a.kt", text, Language::Kotlin, "age", &[])).unwrap(),
    );
    drop(c.stdin.take());
    assert!(c.wait().unwrap().success(), "it ends as soon as nobody can ask any more");
}
