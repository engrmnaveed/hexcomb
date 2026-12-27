//! What a file brings in from others, and what it calls that. Each language has a function of its own.
use crate::walk;
use hexcomb_text::Language;
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

/// Where a name was brought in from, as in `use std::fs` or `import { a } from "./b"`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// The path as it was written, for showing.
    pub says: String,
    pub path: Vec<String>,
    /// How many folders up it starts, if it starts from this file. 1 is the file's own folder.
    pub up: usize,
    /// The name it has where it comes from. Empty stands for the whole thing.
    pub name: String,
}

/// Whether a node is a line that brings names in.
pub(crate) fn brings_in(k: &str) -> bool {
    matches!(
        k,
        "import_statement"
            | "import_from_statement"
            | "use_declaration"
            | "import_declaration"
            | "import_spec"
            | "import_header"
            | "library_import"
            | "using_directive"
            | "namespace_use_declaration"
    )
}

/// What was found so far.
struct Lines<'t> {
    text: &'t str,
    out: Vec<(String, Import)>,
}
impl Lines<'_> {
    fn text(&self, n: Node) -> String {
        self.text[n.byte_range()].to_string()
    }
    fn field(&self, n: Node, f: &str) -> Option<String> {
        n.child_by_field_name(f).map(|x| self.text(x))
    }
    fn add(&mut self, here: String, import: Import) {
        self.out.push((here, import))
    }
    /// Adds what stands at the end of a path. Without a name of its own, it is called the same here.
    fn end_of(&mut self, says: String, mut path: Vec<String>, here: Option<String>) {
        let name = path.pop().unwrap_or_default();
        self.add(here.unwrap_or(name.clone()), Import { says, path, up: 0, name })
    }
}

/// The name something has here, and where it comes from.
pub(crate) fn imports(root: Node, text: &str, language: Language) -> Vec<(String, Import)> {
    use Language::*;
    // Each reads a line that brings names in, and returns whether it was one.
    let line: fn(&mut Lines, Node) -> bool = match language {
        Rust => rust,
        JavaScript | TypeScript | Tsx => script,
        Python => python,
        Go => go,
        Java => java,
        Php => php,
        Kotlin => kotlin,
        Scala => scala,
        Dart => dart,
        // Most of their lines bring in everything from a file or a package, without naming it. So none is read.
        C | Cpp | Swift | CSharp | Ruby | Shell => return vec![],
        Css | Html | Json | Toml | Yaml | Markdown | Sql | Cypher | GraphQl | Prisma => return vec![],
    };
    let mut all = Lines { text, out: vec![] };
    // They stand at the top, or in functions in a few languages. Deep expressions never hold one.
    walk(root, &mut |n| !line(&mut all, n) && n.is_named());
    all.out
}

fn parts(path: &str, by: char) -> Vec<String> {
    path.split(by).map(String::from).collect()
}

fn rust(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "use_declaration" {
        return false;
    }
    if let Some(a) = n.child_by_field_name("argument") {
        rust_use(l, a, &[], 0)
    }
    true
}
fn rust_use(l: &mut Lines, n: Node, so_far: &[String], deep: usize) {
    // Nobody writes this many braces inside each other, and without a limit they could end Hexcomb.
    if deep > 100 {
        return;
    }
    let text = l.text;
    let parts = |n: Node| text[n.byte_range()].split("::").map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect::<Vec<_>>();
    let with = |more: Vec<String>| so_far.iter().cloned().chain(more).collect::<Vec<_>>();
    let path = || with(n.child_by_field_name("path").map(parts).unwrap_or_default());
    let (path, here) = match n.kind() {
        "scoped_use_list" => {
            if let Some(x) = n.child_by_field_name("list") {
                rust_use(l, x, &path(), deep + 1)
            }
            return;
        }
        "use_list" => {
            let mut c = n.walk();
            n.named_children(&mut c).for_each(|x| rust_use(l, x, so_far, deep + 1));
            return;
        }
        "use_as_clause" => (path(), l.field(n, "alias")),
        "self" => (so_far.to_vec(), None),
        "identifier" | "scoped_identifier" => (with(parts(n)), None),
        _ => return,
    };
    l.end_of(path.join("::"), path, here)
}

fn script(l: &mut Lines, n: Node) -> bool {
    match n.kind() {
        "import_statement" => {
            let Some(from) = l.field(n, "source") else { return true };
            let (path, up, says) = script_path(&from);
            walk(n, &mut |x| {
                let import = |name: String| Import { says: says.clone(), path: path.clone(), up, name };
                match x.kind() {
                    "import_specifier" => {
                        let name = l.field(x, "name").unwrap_or_default();
                        l.add(l.field(x, "alias").unwrap_or(name.clone()), import(name));
                        return false;
                    }
                    "namespace_import" => {
                        if let Some(a) = x.named_child(0) {
                            l.add(l.text(a), import(String::new()))
                        }
                    }
                    "identifier" if x.parent().is_some_and(|p| p.kind() == "import_clause") => l.add(l.text(x), import("default".into())),
                    _ => {}
                }
                true
            });
            true
        }
        "variable_declarator" => {
            if let (Some(name), Some(v)) = (n.child_by_field_name("name"), l.field(n, "value"))
                && let Some(from) = v.strip_prefix("require(").and_then(|v| v.strip_suffix(')'))
            {
                let (path, up, says) = script_path(from);
                walk(name, &mut |x| {
                    let whole = x.kind() == "identifier" && x.id() == name.id();
                    if whole || x.kind() == "shorthand_property_identifier_pattern" {
                        let name = if whole { String::new() } else { l.text(x) };
                        l.add(l.text(x), Import { says: says.clone(), path: path.clone(), up, name })
                    }
                    true
                })
            }
            // The value can be a function with lines of its own.
            false
        }
        _ => false,
    }
}
fn script_path(quoted: &str) -> (Vec<String>, usize, String) {
    let says = quoted.trim_matches(['"', '\'', '`']).to_string();
    let mut up = usize::from(says.starts_with('.'));
    let mut path = vec![];
    for p in says.split('/') {
        match p {
            "." | "" => {}
            ".." => up += 1,
            p => path.push(p.to_string()),
        }
    }
    // Files are often named with the ending they will have later.
    if let Some(l) = path.last_mut()
        && let Some((stem, end)) = l.rsplit_once('.')
        && ["js", "ts", "jsx", "tsx", "mjs", "cjs", "mts", "cts"].contains(&end)
    {
        *l = stem.to_string()
    }
    (path, up, says)
}

fn python(l: &mut Lines, n: Node) -> bool {
    let mut c = n.walk();
    let names = n.children_by_field_name("name", &mut c);
    match n.kind() {
        "import_statement" => {
            for x in names {
                // `import a.b` brings in `a`, and `a.b.c` then spells out the rest.
                let first = |t: String| t.split('.').next().unwrap_or("").to_string();
                let (says, here) = match l.field(x, "alias") {
                    Some(a) => (l.field(x, "name").unwrap_or_default(), a),
                    None => (first(l.text(x)), first(l.text(x))),
                };
                l.add(here, Import { path: parts(&says, '.'), says, up: 0, name: String::new() })
            }
            true
        }
        "import_from_statement" => {
            let from = l.field(n, "module_name").unwrap_or_default();
            let rest = from.trim_start_matches('.');
            let up = from.len() - rest.len();
            let path: Vec<String> = rest.split('.').filter(|p| !p.is_empty()).map(String::from).collect();
            for x in names {
                let name = l.field(x, "name").unwrap_or_else(|| l.text(x));
                let here = l.field(x, "alias").unwrap_or(name.clone());
                l.add(here, Import { says: from.clone(), path: path.clone(), up, name })
            }
            true
        }
        _ => false,
    }
}

fn go(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "import_spec" {
        return false;
    }
    let says = l.field(n, "path").unwrap_or_default().trim_matches(['"', '`']).to_string();
    let path = parts(&says, '/');
    // The last part may be a version, as in `chi/v5`.
    let version = |p: &str| p.len() > 1 && p.starts_with('v') && p[1..].bytes().all(|b| b.is_ascii_digit());
    let last = path.iter().rev().find(|p| !version(p)).cloned().unwrap_or_default();
    l.add(l.field(n, "name").unwrap_or(last), Import { says, path, up: 0, name: String::new() });
    true
}

fn java(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "import_declaration" {
        return false;
    }
    if let Some(x) = n.named_child(0) {
        let says = l.text(x);
        l.end_of(says.clone(), parts(&says, '.'), None)
    }
    true
}

fn php(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "namespace_use_declaration" {
        return false;
    }
    let mut c = n.walk();
    let group: String = n.named_children(&mut c).filter(|x| x.kind() == "namespace_name").map(|x| l.text(x) + "\\").collect();
    walk(n, &mut |x| {
        if x.kind() != "namespace_use_clause" {
            return true;
        }
        let says = group.clone() + &x.named_child(0).map(|x| l.text(x)).unwrap_or_default();
        l.end_of(says.clone(), parts(says.trim_start_matches('\\'), '\\'), l.field(x, "alias"));
        false
    });
    true
}

fn kotlin(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "import_header" {
        return false;
    }
    let mut c = n.walk();
    let all: Vec<Node> = n.named_children(&mut c).collect();
    let one = |kind: &str| all.iter().find(|x| x.kind() == kind);
    if let (Some(whole), None) = (one("identifier"), one("wildcard_import")) {
        let says = l.text(*whole);
        let path = says.split('.').map(|p| p.trim().to_string()).collect();
        let here = one("import_alias").and_then(|x| x.named_child(0)).map(|x| l.text(x));
        l.end_of(says, path, here)
    }
    true
}

fn scala(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "import_declaration" {
        return false;
    }
    let mut c = n.walk();
    let path: Vec<String> = n.children_by_field_name("path", &mut c).filter(|x| x.is_named()).map(|x| l.text(x)).collect();
    let mut c = n.walk();
    match n.named_children(&mut c).last() {
        Some(last) if last.kind() == "namespace_selectors" => walk(last, &mut |x| {
            let (name, here) = match x.kind() {
                "identifier" => (l.text(x), l.text(x)),
                "arrow_renamed_identifier" | "as_renamed_identifier" => {
                    (l.field(x, "name").unwrap_or_default(), l.field(x, "alias").unwrap_or_default())
                }
                _ => return true,
            };
            l.add(here, Import { says: format!("{}.{name}", path.join(".")), path: path.clone(), up: 0, name });
            false
        }),
        Some(last) if last.kind() == "identifier" => l.end_of(path.join("."), path, None),
        _ => {}
    }
    true
}

/// Only what gets a name of its own, as in `import 'tree.dart' as t`. The other lines bring in everything.
fn dart(l: &mut Lines, n: Node) -> bool {
    if n.kind() != "import_specification" {
        return false;
    }
    if let (Some(says), Some(here)) = (l.field(n, "uri"), l.field(n, "alias")) {
        let says = says.trim_matches(['\'', '"']).to_string();
        let inside = says.split_once(':').is_none();
        let path = says.rsplit(':').next().unwrap_or("").trim_end_matches(".dart").split('/').map(String::from);
        let up = usize::from(inside) + says.matches("../").count();
        let path = path.filter(|p| !matches!(p.as_str(), "." | "..")).collect();
        l.add(here, Import { says, path, up, name: String::new() })
    }
    true
}
