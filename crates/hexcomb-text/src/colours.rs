use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicUsize;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// What a piece of code is. The interface decides which colour that gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Class {
    #[default]
    Plain,
    Keyword,
    Text,
    Comment,
    Number,
    Function,
    Type,
    Constant,
    Property,
    Tag,
    Attribute,
    Heading,
    Link,
    Punctuation,
}

/// Names used by the language definitions, and what they mean here. The most specific name wins.
const NAMES: &[(&str, Class)] = &[
    ("keyword", Class::Keyword),
    ("conditional", Class::Keyword),
    ("repeat", Class::Keyword),
    ("include", Class::Keyword),
    ("string", Class::Text),
    ("character", Class::Text),
    ("text.literal", Class::Text),
    ("escape", Class::Constant),
    ("string.escape", Class::Constant),
    ("comment", Class::Comment),
    ("number", Class::Number),
    ("float", Class::Number),
    ("function", Class::Function),
    ("method", Class::Function),
    ("constructor", Class::Type),
    ("type", Class::Type),
    ("module", Class::Type),
    ("constant", Class::Constant),
    ("boolean", Class::Constant),
    ("property", Class::Property),
    ("variable", Class::Plain),
    ("variable.builtin", Class::Keyword),
    ("variable.member", Class::Property),
    ("tag", Class::Tag),
    ("attribute", Class::Attribute),
    ("label", Class::Attribute),
    ("text.title", Class::Heading),
    ("markup.heading", Class::Heading),
    ("text.uri", Class::Link),
    ("text.reference", Class::Link),
    ("punctuation", Class::Punctuation),
    ("punctuation.special", Class::Keyword),
    ("operator", Class::Plain),
];

macro_rules! languages {
    ($($feature:literal, $pack:expr => { $($name:ident, $say:literal, [$($ext:literal),*], $comment:expr, $lang:expr, $colours:expr, $inside:expr;)* })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Language { $($($name),*),* }
        impl Language {
            /// Picks a language from a file name.
            pub fn of(path: &str) -> Option<Self> {
                let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
                let ext = name.rsplit_once('.').map_or(name.as_str(), |e| e.1);
                $($(if [$($ext),*].contains(&ext) { return Some(Language::$name) })*)*
                None
            }
            pub fn name(self) -> &'static str { match self { $($(Language::$name => $say),*),* } }
            /// The program that knows this language, if Hexcomb itself doesn't.
            pub fn pack(self) -> Option<Pack> { match self { $($(Language::$name => $pack),*),* } }
            /// The rules for reading this language, if this program has them.
            pub fn grammar(self) -> Option<tree_sitter::Language> {
                match self { $($(Language::$name => {
                    #[cfg(feature = $feature)]
                    { Some($lang.into()) }
                    #[cfg(not(feature = $feature))]
                    { None }
                }),*),* }
            }
            /// How a one-line comment starts.
            pub fn comment(self) -> Option<&'static str> { match self { $($(Language::$name => $comment),*),* } }
            fn setup(self) -> Option<&'static HighlightConfiguration> {
                match self { $($(Language::$name => {
                    #[cfg(feature = $feature)]
                    {
                        static SETUP: std::sync::LazyLock<Option<HighlightConfiguration>> = std::sync::LazyLock::new(|| {
                            // Some rules also say where a spelling checker should look, which would hide the colour.
                            let rules = $colours.replace("@spell", "");
                            let mut c = HighlightConfiguration::new($lang.into(), $say, &rules, $inside, "").ok()?;
                            c.configure(&NAMES.iter().map(|n| n.0).collect::<Vec<_>>());
                            Some(c)
                        });
                        SETUP.as_ref()
                    }
                    #[cfg(not(feature = $feature))]
                    { None }
                }),*),* }
            }
            pub const ALL: &'static [Language] = &[$($(Language::$name),*),*];
        }
    };
}

/// What isn't part of Hexcomb: some grammars, and what reads databases and spreadsheets. Each is a small program that is downloaded
/// when a project needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pack {
    Kotlin,
    Scala,
    CSharp,
    Ruby,
    Dart,
    /// SQL and other languages for asking databases.
    Queries,
    /// Not a grammar: it reads databases and spreadsheets.
    Reader,
}
impl Pack {
    /// All grammars.
    pub const ALL: [Pack; 6] = [Pack::Kotlin, Pack::Scala, Pack::CSharp, Pack::Ruby, Pack::Dart, Pack::Queries];
    /// Its name in files and addresses.
    pub fn id(self) -> &'static str {
        match self {
            Pack::Kotlin => "kotlin",
            Pack::Scala => "scala",
            Pack::CSharp => "csharp",
            Pack::Ruby => "ruby",
            Pack::Dart => "dart",
            Pack::Queries => "queries",
            Pack::Reader => "reader",
        }
    }
    /// The name of its program. Grammars are kept in a folder for their version, and the reader has its version in its name.
    pub fn file(self) -> &'static str {
        if self == Pack::Reader { "reader-1" } else { self.id() }
    }
    pub fn name(self) -> &'static str {
        match self {
            Pack::Kotlin => "Kotlin",
            Pack::Scala => "Scala",
            Pack::CSharp => "C#",
            Pack::Ruby => "Ruby",
            Pack::Dart => "Dart",
            Pack::Queries => "SQL and other queries",
            Pack::Reader => "a reader for databases and spreadsheets",
        }
    }
}

languages! {
    "inside", None => {
        Rust, "Rust", ["rs"], Some("//"), tree_sitter_rust::LANGUAGE, tree_sitter_rust::HIGHLIGHTS_QUERY, "";
        JavaScript, "JavaScript", ["js", "mjs", "cjs", "jsx"], Some("//"), tree_sitter_javascript::LANGUAGE, format!("{}\n{}", tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY), "";
        TypeScript, "TypeScript", ["ts", "mts", "cts"], Some("//"), tree_sitter_typescript::LANGUAGE_TYPESCRIPT, format!("{}\n{}", tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY), "";
        Tsx, "TSX", ["tsx"], Some("//"), tree_sitter_typescript::LANGUAGE_TSX, format!("{}\n{}\n{}", tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY), "";
        Python, "Python", ["py", "pyi"], Some("#"), tree_sitter_python::LANGUAGE, tree_sitter_python::HIGHLIGHTS_QUERY, "";
        Go, "Go", ["go"], Some("//"), tree_sitter_go::LANGUAGE, tree_sitter_go::HIGHLIGHTS_QUERY, "";
        Java, "Java", ["java"], Some("//"), tree_sitter_java::LANGUAGE, tree_sitter_java::HIGHLIGHTS_QUERY, "";
        C, "C", ["c", "h"], Some("//"), tree_sitter_c::LANGUAGE, tree_sitter_c::HIGHLIGHT_QUERY, "";
        Cpp, "C++", ["cpp", "cc", "cxx", "hpp", "hh", "hxx"], Some("//"), tree_sitter_cpp::LANGUAGE, format!("{}\n{}", tree_sitter_cpp::HIGHLIGHT_QUERY, tree_sitter_c::HIGHLIGHT_QUERY), "";
        Swift, "Swift", ["swift"], Some("//"), tree_sitter_swift::LANGUAGE, tree_sitter_swift::HIGHLIGHTS_QUERY, "";
        Php, "PHP", ["php"], Some("//"), tree_sitter_php::LANGUAGE_PHP, tree_sitter_php::HIGHLIGHTS_QUERY, "";
        Shell, "Shell", ["sh", "bash", "zsh"], Some("#"), tree_sitter_bash::LANGUAGE, tree_sitter_bash::HIGHLIGHT_QUERY, "";
        Css, "CSS", ["css"], None, tree_sitter_css::LANGUAGE, tree_sitter_css::HIGHLIGHTS_QUERY, "";
        Html, "HTML", ["html", "htm"], None, tree_sitter_html::LANGUAGE, tree_sitter_html::HIGHLIGHTS_QUERY, tree_sitter_html::INJECTIONS_QUERY;
        Json, "JSON", ["json", "jsonc"], None, tree_sitter_json::LANGUAGE, tree_sitter_json::HIGHLIGHTS_QUERY, "";
        Toml, "TOML", ["toml", "lock"], Some("#"), tree_sitter_toml_ng::LANGUAGE, tree_sitter_toml_ng::HIGHLIGHTS_QUERY, "";
        Yaml, "YAML", ["yml", "yaml"], Some("#"), tree_sitter_yaml::LANGUAGE, tree_sitter_yaml::HIGHLIGHTS_QUERY, "";
        Markdown, "Markdown", ["md", "markdown"], None, tree_sitter_md::LANGUAGE, tree_sitter_md::HIGHLIGHT_QUERY_BLOCK, tree_sitter_md::INJECTION_QUERY_BLOCK;
    }
    "kotlin", Some(Pack::Kotlin) => {
        Kotlin, "Kotlin", ["kt", "kts"], Some("//"), tree_sitter_kotlin_sg::LANGUAGE, format!("{}\n\"package\" @keyword", tree_sitter_kotlin_sg::HIGHLIGHTS_QUERY), "";
    }
    "scala", Some(Pack::Scala) => {
        Scala, "Scala", ["scala", "sc", "sbt"], Some("//"), tree_sitter_scala::LANGUAGE, tree_sitter_scala::HIGHLIGHTS_QUERY, "";
    }
    "csharp", Some(Pack::CSharp) => {
        CSharp, "C#", ["cs", "csx"], Some("//"), tree_sitter_c_sharp::LANGUAGE, tree_sitter_c_sharp::HIGHLIGHTS_QUERY, "";
    }
    "ruby", Some(Pack::Ruby) => {
        Ruby, "Ruby", ["rb", "rake", "gemspec", "ru", "gemfile", "rakefile"], Some("#"), tree_sitter_ruby::LANGUAGE, tree_sitter_ruby::HIGHLIGHTS_QUERY, "";
    }
    "dart", Some(Pack::Dart) => {
        Dart, "Dart", ["dart"], Some("//"), tree_sitter_dart::LANGUAGE, tree_sitter_dart::HIGHLIGHTS_QUERY, "";
    }
    "queries", Some(Pack::Queries) => {
        Sql, "SQL", ["sql", "psql", "pgsql", "mysql", "ddl", "dml"], Some("--"), tree_sitter_sequel::LANGUAGE, tree_sitter_sequel::HIGHLIGHTS_QUERY, "";
        Cypher, "Cypher", ["cypher", "cyp"], Some("//"), tree_sitter_cypher::LANGUAGE, tree_sitter_cypher::HIGHLIGHTS_QUERY, "";
        GraphQl, "GraphQL", ["graphql", "gql", "graphqls"], Some("#"), tree_sitter_graphql::LANGUAGE, GRAPHQL, "";
        Prisma, "Prisma", ["prisma"], Some("//"), tree_sitter_prisma_io::LANGUAGE, PRISMA, "";
    }
}

/// These two grammars come without rules for colours.
#[cfg(feature = "queries")]
const GRAPHQL: &str = r#"
(comment) @comment
(description) @comment
(string_value) @string
(int_value) @number
(float_value) @number
(boolean_value) @boolean
(null_value) @boolean
(enum_value (name) @constant)
(named_type (name) @type)
(object_type_definition (name) @type)
(interface_type_definition (name) @type)
(input_object_type_definition (name) @type)
(enum_type_definition (name) @type)
(union_type_definition (name) @type)
(scalar_type_definition (name) @type)
(object_type_extension (name) @type)
(field_definition (name) @property)
(input_value_definition (name) @property)
(field (name) @property)
(argument (name) @property)
(operation_definition (name) @function)
(fragment_name (name) @function)
(directive "@" @attribute (name) @attribute)
(directive_definition "@" @attribute (name) @attribute)
(variable) @variable.builtin
["type" "interface" "enum" "input" "union" "scalar" "directive" "extend" "implements" "schema" "fragment" "on" "query" "mutation" "subscription"] @keyword
["{" "}" "(" ")" "[" "]" ":" "=" "|" "!"] @punctuation
"#;
#[cfg(feature = "queries")]
const PRISMA: &str = r#"
(comment) @comment
(developer_comment) @comment
(number) @number
(string) @string
[(false) (true)] @boolean
(enumeral) @constant
(model_declaration (identifier) @type)
(enum_declaration (identifier) @type)
(type_declaration (identifier) @type)
(column_declaration (identifier) @property)
(column_type (identifier) @type)
(attribute (identifier) @attribute)
(attribute (call_expression (identifier) @attribute))
(block_attribute_declaration (identifier) @attribute)
(block_attribute_declaration (call_expression (identifier) @attribute))
["datasource" "enum" "generator" "model" "type" "view"] @keyword
["{" "}" "(" ")" "[" "]" "="] @punctuation
["@" "@@"] @attribute
"#;

/// Finds the language of code written inside another file, such as a script in a web page.
fn inside(name: &str) -> Option<&'static HighlightConfiguration> {
    let l = match name.to_lowercase().as_str() {
        "rust" => Language::Rust,
        "javascript" => Language::JavaScript,
        "typescript" => Language::TypeScript,
        "python" => Language::Python,
        "shell" | "console" => Language::Shell,
        "c++" => Language::Cpp,
        "golang" => Language::Go,
        n => Language::of(&format!("x.{n}"))?,
    };
    l.setup()
}

/// The colours of a file, line by line, as lengths in bytes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Colours {
    lines: Vec<Box<[(u16, Class)]>>,
}

impl Colours {
    /// For text that Hexcomb wrote itself. Each line needs lengths for all of its bytes.
    pub fn new(lines: Vec<Box<[(u16, Class)]>>) -> Self {
        Colours { lines }
    }
    pub fn line(&self, i: usize) -> &[(u16, Class)] {
        self.lines.get(i).map_or(&[], |l| l)
    }

    /// Keeps colours next to their lines while newer ones are worked out after an edit.
    pub fn shift(&mut self, line: usize, before: usize, after: usize) {
        if after > before && line < self.lines.len() {
            let at = line + 1;
            self.lines.splice(at..at, vec![Box::default(); after - before]);
        } else if before > after {
            let from = (line + 1).min(self.lines.len());
            self.lines.drain(from..(from + before - after).min(self.lines.len()));
        }
    }
}

/// Files larger than this stay plain, to protect memory.
const LARGEST: usize = 1_500_000;

/// Works out the colours of a file. `stop` can be set from another thread to give up early.
pub fn colour(text: &str, language: Language, stop: Option<&AtomicUsize>) -> Option<Colours> {
    if text.len() > LARGEST {
        return None;
    }
    let mut painter = Highlighter::new();
    let events = painter
        .highlight(language.setup()?, text.as_bytes(), None, stop, |name| -> Option<&HighlightConfiguration> { inside(name) })
        .ok()?;
    let mut lines: Vec<Box<[(u16, Class)]>> = vec![];
    let mut line: Vec<(u16, Class)> = vec![];
    let mut stack: Vec<Class> = vec![];
    for e in events {
        match e.ok()? {
            HighlightEvent::HighlightStart(h) => stack.push(NAMES[h.0].1),
            HighlightEvent::HighlightEnd => drop(stack.pop()),
            HighlightEvent::Source { start, end } => {
                let class = stack.last().copied().unwrap_or_default();
                for part in text.as_bytes()[start..end].split_inclusive(|b| *b == b'\n') {
                    let ends = part.last() == Some(&b'\n');
                    let mut n = part.len() - usize::from(ends);
                    while n > 0 {
                        let k = n.min(u16::MAX as usize);
                        match line.last_mut() {
                            Some(l) if l.1 == class && l.0 as usize + k <= u16::MAX as usize => l.0 += k as u16,
                            _ => line.push((k as u16, class)),
                        }
                        n -= k;
                    }
                    if ends {
                        lines.push(std::mem::take(&mut line).into());
                    }
                }
            }
        }
    }
    lines.push(line.into());
    Some(Colours { lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_loads_or_has_a_program_of_its_own() {
        for l in Language::ALL {
            assert_eq!(l.grammar().is_some(), l.pack().is_none(), "{l:?}");
            assert_eq!(l.setup().is_some(), l.pack().is_none(), "{l:?}");
        }
        assert_eq!(Language::ALL.iter().filter(|l| l.grammar().is_some()).count(), 18, "those that are part of Hexcomb");
    }

    #[test]
    fn colours_cover_every_byte_of_every_line() {
        let text = "/// Hi\nfn main() {\n    let é = \"漢\"; // x\n\n    go(12);\n}\n";
        let c = colour(text, Language::Rust, None).unwrap();
        for (i, l) in text.split('\n').enumerate() {
            assert_eq!(c.line(i).iter().map(|s| s.0 as usize).sum::<usize>(), l.len(), "line {i}");
        }
        assert_eq!(c.line(1)[0], (2, Class::Keyword));
        assert_eq!(c.line(0)[0].1, Class::Comment);
        assert!(c.line(4).contains(&(2, Class::Function)) && c.line(2).iter().any(|s| s.1 == Class::Text));
    }

    #[test]
    fn markdown_colours_code_inside_it() {
        let c = colour("# Title\n\n```rust\nfn a() {}\n```\n", Language::Markdown, None).unwrap();
        assert!(c.line(0).iter().any(|s| s.1 == Class::Heading));
        assert_eq!(c.line(3)[0], (2, Class::Keyword));
    }

    #[test]
    fn languages_come_from_file_names() {
        assert_eq!(Language::of("src/a.b.RS"), Some(Language::Rust));
        assert_eq!(Language::of("Cargo.lock"), Some(Language::Toml));
        assert_eq!(Language::of("README"), None);
    }
}
