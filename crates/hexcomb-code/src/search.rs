//! Finds a name in a whole project, and works out which of the places was meant.
//!
//! There is no index. Only files that contain the name are read, at the moment someone asks. That costs nothing at the start,
//! keeps nothing in memory, and is never out of date while agents are changing files.
use crate::{
    Form, Import, Item, Kind, LARGEST, Use,
    habits::habits,
    imports::brings_in,
    is_code,
    items::items,
    names::{declared_scope, form, is_name},
    parse,
    shape::{Call, call},
    walk,
};
use hexcomb_search::Names;
use hexcomb_text::Language;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, ops::Range, path::Path, sync::atomic::AtomicBool};
use tree_sitter::Node;

/// A place where a name stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    pub line: usize,
    /// The bytes of the name within its line.
    pub at: Range<usize>,
    /// The line without its indentation, and where the name is in it.
    pub text: String,
    pub mark: Range<usize>,
    /// What is defined here. `None` if the name is only used.
    pub defines: Option<Kind>,
    pub owner: Option<String>,
    pub promise: bool,
    /// Used through something else, as in `tree.grow`.
    pub member: bool,
    /// Brought in from another file here.
    pub import: bool,
    /// How many of the members that were used together its type has.
    pub kin: usize,
    /// How it is used here. The helpers for other languages don't tell that.
    #[serde(skip)]
    pub call: Call,
}

/// Languages that use each other's names.
pub fn related(a: Language, b: Language) -> bool {
    let family = |l| habits(l).family;
    a == b || family(a).is_some() && family(a) == family(b)
}

/// Finds a name in one file. Variables that only a part of the file can see are left out, because they are something else.
pub fn look_in(path: &str, text: &str, language: Language, name: &str, beside: &[String]) -> Vec<Place> {
    let mut out = vec![];
    let Some(tree) = parse(text, language) else { return out };
    let mut found: Vec<Node> = vec![];
    walk(tree.root_node(), &mut |n| {
        if n.byte_range().len() < name.len() {
            return false;
        }
        if n.byte_range().len() == name.len() && is_name(n, language) && &text[n.byte_range()] == name {
            found.push(n)
        }
        true
    });
    if found.is_empty() {
        return out;
    }
    let items = items(tree.root_node(), text, language);
    let kin = |owner: &str| beside.iter().filter(|b| items.iter().any(|i| i.name == **b && i.owner.as_deref() == Some(owner))).count();
    let at: HashMap<usize, &Item> = items.iter().filter(|i| i.kind != Kind::Part).map(|i| (i.start, i)).collect();
    let scopes: Vec<Range<usize>> = found.iter().filter_map(|n| declared_scope(*n, text, language)).collect();
    for n in found {
        let item = at.get(&n.start_byte());
        let member = form(n, text, language).0.member();
        let own = scopes.iter().any(|s| s.contains(&n.start_byte()));
        if item.is_some_and(|i| i.inner) || own && !member && item.is_none() {
            continue;
        }
        let from = n.start_byte() - n.start_position().column;
        let whole = text[from..].split(['\n', '\r']).next().unwrap_or("");
        let at = n.start_position().column..n.start_position().column + name.len();
        let kin = item.and_then(|i| i.owner.as_deref()).map_or(0, kin);
        let call = if item.is_none() { call(n, text, language) } else { Call::default() };
        let (text, mark) = excerpt(whole, &at);
        out.push(Place {
            call,
            path: path.to_string(),
            line: n.start_position().row,
            mark,
            text,
            at,
            defines: item.map(|i| i.kind),
            owner: item.and_then(|i| i.owner.clone()),
            promise: item.is_some_and(|i| i.promise),
            member,
            kin,
            import: item.is_none() && std::iter::successors(Some(n), |n| n.parent()).take(8).any(|p| brings_in(p.kind())),
        })
    }
    out
}

/// Whether a name with this text before it can be a definition. This is only a quick look, to avoid reading files for nothing, so it
/// says yes whenever that is possible.
pub(crate) fn may_define(language: Language, before: &[u8]) -> bool {
    use Language::*;
    let c_like = matches!(language, C | Cpp);
    let script = matches!(language, JavaScript | TypeScript | Tsx);
    let before = if language == Php { before.strip_suffix(b"$").unwrap_or(before) } else { before };
    let b = before.trim_ascii_end();
    let Some(last) = b.last() else { return true };
    // Whatever comes first on its line can be anything.
    if language == Shell || before[b.len()..].contains(&b'\n') {
        return true;
    }
    match last {
        // In C++, a function can be written out behind the name of its type. Python defines `self.age`.
        b'.' => {
            // Kotlin adds functions to other types: `fun String.shout()`. In SQL, a table can stand behind its schema.
            let line = b.rsplit(|c| *c == b'\n').next().unwrap_or(b);
            b.ends_with(b"self.")
                || script && b.ends_with(b"...")
                || language == Kotlin && line.windows(4).any(|w| w == b"fun ")
                || language == Sql && line.to_ascii_lowercase().windows(6).any(|w| w == b"create")
        }
        b':' if b.ends_with(b"::") => language == Cpp,
        b':' => c_like || script || language == Python,
        b'>' => !b.ends_with(b"->"),
        // Pointers, generators, embedded types and functions that return a reference.
        b'*' | b'&' => c_like || script || matches!(language, Go | Php | CSharp),
        b'[' => script,
        b'/' | b'!' => b.ends_with(b"*/") || b.ends_with(b"macro_rules!") || language == GraphQl && *last == b'!',
        // `case class Tree(age: Int)` and `CREATE TABLE trees (id INT)`.
        b'(' if matches!(language, Scala | Sql) => true,
        // The type before can say that a value may be missing: `string? name`.
        b'?' if matches!(language, CSharp | Dart) => true,
        b'=' | b'(' | b'+' | b'-' | b'%' | b'<' | b'|' | b'^' | b'~' | b'?' => language == Cpp && *last == b'~',
        c if c.is_ascii_alphabetic() => {
            let word = b.rsplit(|c| !c.is_ascii_alphanumeric() && *c != b'_').next().unwrap_or(b);
            let used: &[&[u8]] = &[
                b"return",
                b"await",
                b"new",
                b"in",
                b"if",
                b"while",
                b"match",
                b"throw",
                b"yield",
                b"not",
                b"and",
                b"or",
                b"is",
                b"extends",
                b"implements",
                b"instanceof",
                b"typeof",
                b"switch",
                b"raise",
                b"defer",
                b"go",
                b"range",
                b"try",
                b"else",
                b"do",
            ];
            !used.contains(&word)
        }
        _ => true,
    }
}

/// A line as it stands in a list, and where the name is in there. Long lines are cut down to the part around it, because the whole of
/// a bundled file can be one line, and a list of thousands of them would fill the memory.
pub fn excerpt(line: &str, at: &Range<usize>) -> (String, Range<usize>) {
    let lead = line.len() - line.trim_start().len();
    let first = line.floor_char_boundary(if at.start > 160 { at.start - 60 } else { lead.min(at.start) });
    let last = line.ceil_char_boundary((first + 300).max(at.end).min(line.len()));
    (line[first..last].trim_end().to_string(), at.start - first..at.end - first)
}

/// Goes through every file of a project that can use a name and contains it. Several threads hand over what they find.
pub(crate) fn look(
    root: &Path,
    name: &str,
    language: Language,
    definitions: bool,
    stop: &[&AtomicBool],
    found: impl Fn(String, String, Language) + Sync,
) {
    if name.is_empty() || !is_code(language) {
        return;
    }
    let of = |p: &str| Language::of(p).filter(|l| related(*l, language));
    let counts = |p: &str, before: &[u8]| !definitions || may_define(of(p).unwrap_or(language), before);
    hexcomb_search::with_word(
        root,
        name,
        LARGEST as u64,
        stop,
        |p| of(p).is_some(),
        counts,
        |path, text| {
            if let Some(l) = of(&path) {
                found(path, text, l)
            }
        },
    )
}

/// Where a name leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Nowhere, and why.
    Nowhere(String),
    /// To this place. If not `sure`, only the name says so.
    Go(Place, bool),
    /// To one of these, the most likely first.
    Choose(Vec<Place>),
}

/// Whether what is brought in can come from this file.
pub fn leads_to(i: &Import, from: &str, to: &str, language: Language) -> bool {
    // `crate::sow` and `super::sow` don't say which file they mean.
    let near = i.up == 0 && !i.path.is_empty() && i.path.iter().all(|p| matches!(p.as_str(), "crate" | "self" | "super"));
    near || fits(i, from, to, language) > 0
}

/// How well a file fits what an import says: 0 for not at all.
fn fits(i: &Import, from: &str, to: &str, language: Language) -> usize {
    let parts = |p: &str| p.split('/').map(plain).collect::<Vec<_>>();
    let stem = to.rsplit_once('.').map_or(to, |s| if s.1.contains('/') { to } else { s.0 });
    let mut to = parts(stem);
    // A file that speaks for its folder. In Go, every file does.
    if to.len() > 1 && language == Language::Go
        || to.len() > 1 && ["index", "mod", "__init__", "lib", "main"].contains(&to[to.len() - 1].as_str())
    {
        to.pop();
    }
    // The version at the end of a Go path is no folder.
    let version = |p: &str| language == Language::Go && p.len() > 1 && p.starts_with('v') && p[1..].bytes().all(|b| b.is_ascii_digit());
    let mut want: Vec<String> = i
        .path
        .iter()
        .filter(|p| !version(p))
        .map(|p| plain(p))
        .filter(|p| !["crate", "self", "super", "@", "~"].contains(&p.as_str()))
        .collect();
    if i.up > 0 {
        let mut here = parts(from);
        here.truncate(here.len().saturating_sub(i.up));
        here.append(&mut want);
        // What is brought in may be a file of its own, as in `from . import tree`.
        let deeper = here.iter().cloned().chain([plain(&i.name)]).collect::<Vec<_>>();
        return if to == here || to == deeper {
            20
        } else if to.starts_with(&here) && !here.is_empty() {
            4
        } else {
            0
        };
    }
    // The start of a path often has another name in the project, so the end counts.
    let end = |want: &[String]| (0..want.len()).find(|k| to.ends_with(&want[*k..])).map_or(0, |k| want.len() - k);
    let within =
        |want: &[String]| (0..want.len()).find(|k| to.windows(want.len() - k).any(|w| *w == want[*k..])).map_or(0, |k| want.len() - k);
    let mut with_name = want.clone();
    with_name.push(plain(&i.name));
    let whole = end(&want).max(end(&with_name).saturating_sub(1).max(usize::from(end(&with_name) > 1)));
    if whole > 0 { whole * 3 + 1 } else { within(&want) }
}

/// Whether code can use the members of its own type without saying so, as in `grow()` instead of `this.grow()`.
pub fn bare_members(l: Language) -> bool {
    habits(l).bare_members
}

/// Names are written in different ways in code and in folders.
fn plain(p: &str) -> String {
    p.replace('-', "_").to_lowercase()
}

/// Whether a text has this word, and not only as a part of another one.
pub fn says(words: &str, word: &str) -> bool {
    words.match_indices(word).any(|(i, _)| {
        let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !part(words[..i].chars().next_back()) && !part(words[i + word.len()..].chars().next())
    })
}

fn is_test(p: &str) -> bool {
    let p = p.to_lowercase();
    ["test", "spec", "mock", "fixture", "example", "vendor/", "dist/", ".min.", "third_party", "bench"].iter().any(|t| p.contains(t))
}

/// The name to look for in other files. It can have another one here, as in `import { a as b }`.
pub fn wanted(u: &Use) -> &str {
    match &u.import {
        Some(i) if u.through.is_empty() && !matches!(i.name.as_str(), "" | "default") => &i.name,
        _ => &u.spot.name,
    }
}

/// The file that an import means, if the project has it.
fn file(i: &Import, from: &str, language: Language, files: &Names) -> Option<Place> {
    let all = files.iter().filter(|f| *f != from && Language::of(f).is_some_and(|l| related(l, language)));
    // In some languages, a name can be a file of its own: `use crate::tree`.
    let whole = habits(language).files_are_names.then(|| {
        let path = i.path.iter().chain([&i.name]).filter(|p| !p.is_empty()).cloned().collect();
        Import { path, name: String::new(), ..i.clone() }
    });
    let fit = |f: &str| fits(i, from, f, language).max(whole.as_ref().map_or(0, |w| fits(w, from, f, language)));
    let (n, path) = all.map(|f| (fit(f), f)).max_by_key(|f| (f.0, std::cmp::Reverse(f.1.len())))?;
    let enough = if i.up > 0 { 20 } else { 4 };
    (n >= enough).then(|| Place {
        path: path.to_string(),
        line: 0,
        at: 0..0,
        text: String::new(),
        mark: 0..0,
        defines: Some(Kind::Module),
        owner: None,
        promise: false,
        member: false,
        import: false,
        kin: 0,
        call: Call::default(),
    })
}

/// Works out which definition a name leads to, from all the places with that name and the files of the project.
pub fn best(u: &Use, from: &str, language: Language, places: &[Place], files: &Names) -> Answer {
    // `mod tree;` stands for a file.
    if let Some(d) = u.defines.as_ref().filter(|d| d.kind == Kind::Module && d.promise) {
        let stem = from.rsplit('/').next().unwrap_or(from).trim_end_matches(".rs");
        let path = if matches!(stem, "mod" | "lib" | "main") { vec![d.name.clone()] } else { vec![stem.to_string(), d.name.clone()] };
        let there = file(&Import { path, up: 1, ..Import::default() }, from, language, files);
        return there.map_or_else(|| Answer::Nowhere(format!("The file of “{}” isn't in this project", d.name)), |p| Answer::Go(p, true));
    }
    let knows = |part: &str| files.iter().any(|f| f.split(['/', '.']).any(|x| plain(x) == part));
    let name = &u.spot.name;
    let me = u.through.len() == 1 && matches!(u.through[0].as_str(), "self" | "this" | "Self" | "static" | "parent" | "super");
    let mut all: Vec<(i32, bool, &Place)> = places
        .iter()
        .filter(|p| p.defines.is_some() && !(p.path == from && p.line == u.spot.line && p.at == u.spot.at))
        .map(|p| {
            let kind = p.defines.unwrap_or(Kind::Variable);
            let owner = p.owner.as_deref();
            let (mut n, mut sure) = (0, false);
            // Some languages let code use the members of its own type without saying so.
            let bare = bare_members(language);
            let mine = owner.is_some() && owner == u.inside.as_deref();
            match u.form {
                Form::Macro => n += if kind == Kind::Macro { 60 } else { -60 },
                Form::Type => {
                    n += if matches!(kind, Kind::Class | Kind::Interface | Kind::Enum | Kind::Type) { 30 } else { -30 };
                }
                Form::Member | Form::MemberCall => {
                    n += if kind.member() { 40 } else { 0 };
                    let calls = matches!(kind, Kind::Method | Kind::Function | Kind::Class);
                    n += if (u.form == Form::MemberCall) == calls { 10 } else { -5 };
                }
                Form::Call | Form::Plain => {
                    n += if !kind.member() {
                        20
                    } else if bare && mine {
                        60
                    } else {
                        -30
                    };
                    n += if u.form == Form::Call && matches!(kind, Kind::Function | Kind::Method | Kind::Class) { 10 } else { 0 };
                }
            }
            if let Some(o) = owner {
                if me && mine || u.through.last().is_some_and(|t| t == o) {
                    (n, sure) = (n + 120, true)
                } else if says(&u.hint, o) {
                    (n, sure) = (n + 90, true)
                }
                n += 15 * p.kin.min(6) as i32;
                sure |= p.kin >= 3 || p.kin > 0 && p.kin == u.beside.len()
            }
            if let Some(i) = &u.import {
                let f = fits(i, from, &p.path, language);
                if f > 0 {
                    (n, sure) = (n + 60 + f as i32 * 4, sure || f > 3)
                }
            }
            if p.path == from {
                n += if u.form.member() { 15 } else { 60 };
                sure |= !u.form.member() && (!kind.member() || bare && mine) && u.import.is_none()
            }
            let shared = from.split('/').zip(p.path.split('/')).take_while(|(a, b)| a == b).count() as i32;
            let far = from.split('/').count() as i32 + p.path.split('/').count() as i32 - 2 * shared;
            n += 3 * shared.min(5) - far.min(8);
            if is_test(&p.path) && !is_test(from) {
                n -= 15
            }
            (n - if p.promise { 5 } else { 0 }, sure, p)
        })
        .collect();
    all.sort_by(|a, b| (b.0, &a.2.path, a.2.line).cmp(&(a.0, &b.2.path, b.2.line)));
    // Where something is written out in full, its announcements elsewhere are of no interest.
    if matches!(language, Language::C | Language::Cpp | Language::TypeScript | Language::Tsx) {
        let full: Vec<(Option<&str>, i32)> = all.iter().filter(|p| !p.2.promise).map(|p| (p.2.owner.as_deref(), p.0)).collect();
        all.retain(|p| !p.2.promise || !full.iter().any(|f| f.0 == p.2.owner.as_deref() && f.1 >= p.0 - 60))
    }
    // What is brought in as a whole, or under a name of its own, is best answered with its file.
    if let Some(i) = &u.import
        && !all.iter().any(|p| p.1)
        && (u.through.is_empty() || all.is_empty())
        && let Some(p) = file(i, from, language, files)
    {
        return Answer::Go(p, true);
    }
    let outside = u.import.as_ref().filter(|i| {
        let first = i.path.first().map_or("", String::as_str);
        let part = if language == Language::Go { i.path.last().map_or("", String::as_str) } else { first };
        let given = language == Language::Rust && matches!(first, "std" | "core" | "alloc");
        given || i.up == 0 && !matches!(first, "crate" | "self" | "super" | "@" | "~" | "" | "Self") && !knows(&plain(part))
    });
    if let Some(i) = outside
        && (all.is_empty() || !all.iter().any(|p| p.1) || matches!(i.path.first().map(String::as_str), Some("std" | "core" | "alloc")))
    {
        // A type of this project reached through its own name is no library, even if the import can't be followed.
        return Answer::Nowhere(format!("“{name}” comes from {}, which is outside this project", i.says));
    }
    let Some(top) = all.first() else {
        return Answer::Nowhere(format!("“{name}” isn't defined in this project"));
    };
    let next = all.get(1).map_or(i32::MIN / 2, |p| p.0);
    if all.len() == 1 || top.1 && top.0 >= next + 25 {
        return Answer::Go(top.2.clone(), top.1);
    }
    Answer::Choose(all.into_iter().map(|p| p.2.clone()).collect())
}
