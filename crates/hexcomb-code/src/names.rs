//! What a name in a file refers to, as far as that file can tell.
use crate::{Item, parse, read, role, walk};
use hexcomb_text::Language;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, ops::Range};
use tree_sitter::Node;

/// A name on a line, in bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub name: String,
    pub line: usize,
    pub at: Range<usize>,
}

/// How a name is used, which says something about what it can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Form {
    Call,
    /// Reached through something else, as in `tree.grow`.
    Member,
    /// Both: `tree.grow()`.
    MemberCall,
    Type,
    Macro,
    Plain,
}
impl Form {
    pub fn member(self) -> bool {
        matches!(self, Form::Member | Form::MemberCall)
    }
}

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

/// Something that only a part of the file can see: a parameter, or a variable in a function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    pub spot: Spot,
    /// The part of the file that can see it, in bytes.
    pub scope: Range<usize>,
    /// Members of a type are visible inside it without further ado, but others may use them too.
    pub member: bool,
}

/// A name under the cursor, with everything its own file says about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    pub spot: Spot,
    pub form: Form,
    /// What it is reached through: `a.b` in `a.b.c`. Empty if that isn't a plain name.
    pub through: Vec<String>,
    /// The name is defined right here.
    pub defines: Option<Item>,
    pub local: Option<Local>,
    pub import: Option<Import>,
    /// The type whose code this is in.
    pub inside: Option<String>,
    /// How whatever it is reached through was declared, in the words of the code. It often names the type.
    pub hint: String,
    /// Other members that are used together with it. Only the right type has them all.
    pub beside: Vec<String>,
}

/// Whether a node is a name, and not a keyword, a sign or a piece of text.
pub(crate) fn is_name(n: Node, language: Language) -> bool {
    if n.child_count() > 0 || !n.is_named() {
        return false;
    }
    match n.kind() {
        "identifier"
        | "type_identifier"
        | "field_identifier"
        | "property_identifier"
        | "private_property_identifier"
        | "shorthand_property_identifier"
        | "shorthand_property_identifier_pattern"
        | "shorthand_field_identifier"
        | "simple_identifier"
        | "package_identifier"
        | "namespace_identifier"
        | "statement_identifier"
        | "implicit_parameter" => true,
        "constant" | "instance_variable" | "class_variable" | "global_variable" => language == Language::Ruby,
        "name" => matches!(language, Language::Php | Language::GraphQl),
        "variable_name" => language == Language::Shell,
        "word" => language == Language::Shell && n.parent().is_some_and(|p| matches!(p.kind(), "command_name" | "function_definition")),
        _ => false,
    }
}

fn spot(n: Node, text: &str) -> Spot {
    let p = n.start_position();
    Spot { name: text[n.byte_range()].to_string(), line: p.row, at: p.column..p.column + n.byte_range().len() }
}

/// The name at a place in a file, and what the file says about it. A place right behind a name counts as well. If there is none, it
/// is the next one on the line.
pub fn under(text: &str, language: Language, line: usize, at: usize) -> Option<Use> {
    let tree = parse(text, language)?;
    let root = tree.root_node();
    let find = |at: usize| {
        let p = tree_sitter::Point { row: line, column: at };
        root.descendant_for_point_range(p, p).filter(|n| is_name(*n, language))
    };
    let next = || {
        let mut first = None;
        walk(root, &mut |x| {
            let row = x.start_position().row;
            if first.is_none() && row == line && x.start_position().column >= at && is_name(x, language) {
                first = Some(x)
            }
            first.is_none() && row <= line && x.end_position().row >= line
        });
        first
    };
    let n = find(at).or_else(|| find(at.checked_sub(1)?)).or_else(next)?;
    let items = read(text, language)?.items;
    let (form, through) = form(n, text, language);
    let beside = if form.member() { beside(root, n, &through, text, language) } else { vec![] };
    let spot = spot(n, text);
    let defines = items.iter().find(|i| i.start == n.start_byte()).cloned();
    let me = matches!(through.first().map(String::as_str), Some("self" | "this" | "Self" | "static" | "$this")) && through.len() == 1;
    let around = items.iter().rfind(|i| i.start <= n.start_byte() && i.lines.start <= line && line <= i.lines.end);
    let inside = around.and_then(|i| i.owner.clone().filter(|_| !holds(i)).or_else(|| name_of(i)));
    let local = if form.member() { None } else { local(root, n, text, language) };
    let imports = imports(root, text, language);
    let find = |name: &str| imports.iter().find(|i| i.0 == name).map(|i| i.1.clone());
    let import = if local.as_ref().is_some_and(|l| !l.member) || me {
        None
    } else if std::iter::successors(Some(n), |n| n.parent()).take(8).any(|p| brings_in(p.kind())) {
        // The line that brings a name in says itself where it comes from.
        imports.iter().map(|i| &i.1).find(|i| i.name == spot.name).cloned().or_else(|| find(&spot.name)).or_else(|| {
            // A step on the way there, as `tree` in `use crate::tree::plant`.
            (!through.is_empty()).then(|| Import { says: through.join("::"), path: through.clone(), up: 0, name: spot.name.clone() })
        })
    } else if let Some(tag) = tag(n) {
        // An attribute belongs to its component, wherever that comes from. Lower-case tags belong to the browser.
        let t = &text[tag.byte_range()];
        let html = t.starts_with(char::is_lowercase) && !t.contains('.');
        let browser = || Import { says: format!("the HTML tag <{t}>"), path: vec![t.into()], up: 0, name: spot.name.clone() };
        if html { Some(browser()) } else { find(t.split('.').next().unwrap_or(t)).map(|i| Import { name: spot.name.clone(), ..i }) }
    } else if let Some(first) = through.first() {
        find(first)
            .map(|mut i| {
                // `use std::fs` and then `fs::read`: the path goes on with what the name stood for.
                if !i.name.is_empty() {
                    i.path.push(std::mem::take(&mut i.name));
                }
                i.path.extend(through[1..].iter().cloned());
                i.name = spot.name.clone();
                i
            })
            .or_else(|| {
                // Rust allows a whole path without bringing it in first.
                (language == Language::Rust && is_path(n, text)).then(|| Import {
                    says: through.join("::"),
                    path: through.clone(),
                    up: 0,
                    name: spot.name.clone(),
                })
            })
    } else {
        find(&spot.name)
    };
    let hint = match through.last() {
        None if tag(n).is_some() => tag(n).map_or(String::new(), |t| text[t.byte_range()].to_string() + "Props Props"),
        _ if me => String::new(),
        Some(t) => declared(root, n, t, text, language).unwrap_or_default(),
        None => String::new(),
    };
    Some(Use { spot, form, through, defines, local, import, inside, hint, beside })
}

/// The tag that an attribute stands in, as in `<Tree age={1} />`.
fn tag(n: Node) -> Option<Node> {
    n.parent().filter(|p| p.kind() == "jsx_attribute")?.parent()?.child_by_field_name("name")
}

/// Members used in the same way in this file: `tree.age` beside `tree.kind`, or keys and attributes standing together.
fn beside(root: Node, n: Node, through: &[String], text: &str, language: Language) -> Vec<String> {
    let name = &text[n.byte_range()];
    let mut out: Vec<String> = vec![];
    let mut add = |x: Node| {
        let t = &text[x.byte_range()];
        if t != name && out.len() < 40 && !out.iter().any(|o| o == t) {
            out.push(t.to_string())
        }
    };
    if let Some(by) = through.last() {
        walk(root, &mut |x| {
            let before = &text[..x.start_byte()];
            if is_name(x, language) && before.ends_with(['.', '>', ':']) && {
                let word = before.trim_end_matches(['.', '>', ':', '-', '?', '!']);
                word.ends_with(by.as_str()) && form(x, text, language).1 == through
            } {
                add(x)
            }
            true
        })
    } else if let Some(all) = std::iter::successors(n.parent(), |p| p.parent()).take(3).find(|p| {
        matches!(
            p.kind(),
            "object"
                | "object_pattern"
                | "jsx_opening_element"
                | "jsx_self_closing_element"
                | "field_initializer_list"
                | "struct_pattern"
                | "literal_value"
                | "argument_list"
                | "value_arguments"
        )
    }) {
        let mut c = all.walk();
        for part in all.named_children(&mut c) {
            let mut x = part;
            while let Some(y) = x.child(0).filter(|_| !is_name(x, language)) {
                x = y
            }
            if is_name(x, language) && form(x, text, language).0.member() || x.kind().starts_with("shorthand_") {
                add(x)
            }
        }
    }
    out
}

fn holds(i: &Item) -> bool {
    use crate::Kind::*;
    matches!(i.kind, Class | Interface | Enum | Part)
}
fn name_of(i: &Item) -> Option<String> {
    if holds(i) { Some(i.name.rsplit([' ', ':']).next()?.split('<').next()?.to_string()) } else { i.owner.clone() }
}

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

fn is_path(n: Node, text: &str) -> bool {
    text[..n.start_byte()].trim_end().ends_with("::")
}

/// Reads how a name is used from what stands around it. This works the same in every language.
pub(crate) fn form(n: Node, text: &str, language: Language) -> (Form, Vec<String>) {
    let before = text[..n.start_byte()].trim_end();
    let before = if language == Language::Php { before.strip_suffix('$').unwrap_or(before) } else { before };
    let after = text[n.end_byte()..].trim_start();
    let parent = n.parent();
    let kind = parent.map_or("", |p| p.kind());
    let call = after.starts_with('(') || after.starts_with("::<") || n.kind() == "word";
    let mark = |b: &str| -> Option<usize> {
        let b = if language == Language::Php { b.strip_suffix('$').unwrap_or(b) } else { b };
        // Elsewhere, an arrow stands before a result.
        let arrows = matches!(language, Language::C | Language::Cpp | Language::Php);
        let all = if arrows { &["?->", "->", "::", "."][..] } else { &["::", "?.", "!.", "."] };
        all.iter().find(|m| b.ends_with(**m)).map(|m| b.len() - m.len())
    };
    // Two dots make a range, and three spread something out.
    if let Some(mut end) = mark(before).filter(|_| !before.ends_with("..")) {
        let mut through = vec![];
        loop {
            let rest = text[..end].trim_end();
            // In Swift, `case .apple` leaves the type out. A chain that goes on in the next line is something else.
            if rest.len() < end && !text[rest.len()..end].contains('\n') {
                through.clear();
                break;
            }
            let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            let from = rest.rfind(|c| !word(c)).map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
            if from == rest.len() {
                // Something other than a plain name, such as a call. Its result isn't known.
                through.clear();
                break;
            }
            through.insert(0, rest[from..].trim_start_matches('$').to_string());
            match mark(rest[..from].trim_end()).filter(|_| !rest[..from].trim_end().ends_with("..")) {
                Some(e) => end = e,
                None => break,
            }
        }
        return (if call { Form::MemberCall } else { Form::Member }, through);
    }
    let member = matches!(n.kind(), "field_identifier" | "property_identifier" | "private_property_identifier" | "shorthand_field_identifier")
        || matches!(kind, "value_argument_label" | "keyword_argument") && role(n, parent.unwrap()) != "value"
        // The key in `Tree{Age: 1}`.
        || kind == "literal_element" && parent.and_then(|p| p.parent()).is_some_and(|k| k.kind() == "keyed_element" && k.child(0).map(|c| c.id()) == parent.map(|p| p.id()));
    let form = if member {
        if call { Form::MemberCall } else { Form::Member }
    } else if language == Language::Rust && after.starts_with('!') && !after.starts_with("!=") {
        Form::Macro
    } else if n.kind() == "type_identifier"
        || matches!(kind, "named_type" | "object_creation_expression" | "base_clause" | "new_expression")
    {
        Form::Type
    } else if call {
        Form::Call
    } else {
        Form::Plain
    };
    (form, vec![])
}

// ---- Names that only a part of the file can see -----------------------------------------------------------------------

/// Patterns that can stand between a name and what declares it.
fn passes(k: &str, role: &str) -> bool {
    match k {
        "tuple_struct_pattern" | "struct_pattern" => role != "type",
        "field_pattern" | "pair_pattern" => matches!(role, "pattern" | "value") || role == "name",
        "assignment_pattern" | "object_assignment_pattern" => role == "left",
        "init_declarator" | "array_declarator" | "function_declarator" => role == "declarator",
        "typed_pattern" | "case_class_pattern" => role == "pattern",
        "tuple_pattern"
        | "ref_pattern"
        | "mut_pattern"
        | "reference_pattern"
        | "captured_pattern"
        | "slice_pattern"
        | "or_pattern"
        | "object_pattern"
        | "array_pattern"
        | "rest_pattern"
        | "pattern_list"
        | "list_pattern"
        | "list_splat_pattern"
        | "dictionary_splat_pattern"
        | "expression_list"
        | "pattern"
        | "pointer_declarator"
        | "reference_declarator"
        | "parenthesized_declarator"
        | "structured_binding_declarator"
        | "left_assignment_list"
        | "destructured_parameter"
        | "identifiers" => true,
        _ => false,
    }
}

/// Whether something in this role of this node becomes a new name there.
fn declares(k: &str, role: &str, language: Language) -> bool {
    if language == Language::Kotlin {
        // This grammar has no names for roles. The first simple name in one of these is the new one.
        return matches!(
            k,
            "variable_declaration" | "parameter" | "catch_block" | "type_parameter" | "class_parameter" | "function_declaration"
        );
    }
    let more = match language {
        Language::Scala => match k {
            "val_definition" | "var_definition" | "case_clause" => role == "pattern",
            "binding" => role == "name",
            "enumerator" => role.is_empty(),
            _ => false,
        },
        Language::CSharp => match k {
            "foreach_statement" => role == "left",
            "catch_declaration" | "declaration_pattern" | "declaration_expression" | "local_function_statement" => role == "name",
            _ => false,
        },
        Language::Ruby => match k {
            "method_parameters" | "block_parameters" | "exception_variable" | "lambda_parameters" => role.is_empty(),
            "optional_parameter" | "keyword_parameter" | "splat_parameter" | "hash_splat_parameter" | "block_parameter" => role == "name",
            "for" => role == "pattern",
            _ => false,
        },
        Language::Dart => match k {
            "initialized_variable_declaration" | "for_statement" | "initialized_identifier" | "static_final_declaration" => role == "name",
            "formal_parameter" => role.is_empty(),
            "catch_clause" => role == "exception",
            _ => false,
        },
        _ => false,
    };
    if more {
        return true;
    }
    match k {
        "let_declaration" | "parameter" | "for_expression" | "let_condition" | "required_parameter" | "optional_parameter" => {
            role == "pattern" || k == "parameter" && role == "name"
        }
        "variable_declarator"
        | "const_parameter"
        | "type_parameter"
        | "default_parameter"
        | "typed_default_parameter"
        | "named_expression"
        | "var_spec"
        | "const_spec"
        | "parameter_declaration"
        | "variadic_parameter_declaration"
        | "type_parameter_declaration"
        | "formal_parameter"
        | "catch_formal_parameter"
        | "enhanced_for_statement"
        | "resource"
        | "instanceof_expression"
        | "lambda_parameter"
        | "function_item"
        | "function_declaration"
        | "class_declaration"
        | "function_definition"
        | "class_definition"
        | "struct_item"
        | "enum_item"
        | "generator_function_declaration" => {
            role == "name"
                || k == "parameter_declaration" && role == "declarator"
                || matches!(k, "type_parameter" | "type_parameter_declaration") && role.is_empty()
        }
        "closure_parameters"
        | "formal_parameters"
        | "lambda_parameters"
        | "parameters"
        | "typed_parameter"
        | "inferred_parameters"
        | "as_pattern_target" => role.is_empty(),
        "match_pattern" => role != "condition",
        "arrow_function" | "catch_clause" => role == "parameter",
        "for_in_statement"
        | "assignment"
        | "for_statement"
        | "for_in_clause"
        | "short_var_declaration"
        | "range_clause"
        | "receive_statement" => role == "left" || k == "for_statement" && role == "item",
        "type_switch_statement" => role == "alias",
        "lambda_expression" => role == "parameters",
        "declaration" | "optional_parameter_declaration" | "for_range_loop" => role == "declarator",
        _ => role == "bound_identifier",
    }
}

/// Whether names declared somewhere inside this node stay inside it.
fn encloses(k: &str, language: Language, whole: bool) -> bool {
    // In Dart, a signature is only the start of a function.
    if language == Language::Dart && matches!(k, "function_signature" | "method_signature") {
        return false;
    }
    if language == Language::CSharp && k == "declaration_list" {
        return true;
    }
    if language == Language::Python {
        return matches!(
            k,
            "function_definition"
                | "lambda"
                | "list_comprehension"
                | "set_comprehension"
                | "dictionary_comprehension"
                | "generator_expression"
        );
    }
    let function = crate::items::runs(k)
        || matches!(
            k,
            "function_signature_item"
                | "function_signature"
                | "method_signature"
                | "abstract_method_signature"
                | "function_type"
                | "method_elem"
                | "protocol_function_declaration"
                | "impl_item"
                | "trait_item"
                | "struct_item"
                | "enum_item"
                | "type_item"
                | "class_declaration"
                | "interface_declaration"
                | "type_alias_declaration"
                | "record_declaration"
                | "type_spec"
                | "template_declaration"
        );
    function
        || !whole
            && matches!(
                k,
                "block"
                    | "statement_block"
                    | "compound_statement"
                    | "match_arm"
                    | "for_expression"
                    | "while_expression"
                    | "if_expression"
                    | "for_in_statement"
                    | "for_statement"
                    | "catch_clause"
                    | "if_statement"
                    | "while_statement"
                    | "type_switch_statement"
                    | "expression_switch_statement"
                    | "communication_case"
                    | "type_case"
                    | "expression_case"
                    | "default_case"
                    | "enhanced_for_statement"
                    | "try_with_resources_statement"
                    | "for_range_loop"
                    | "switch_block_statement_group"
                    | "control_structure_body"
                    | "case_clause"
                    | "template_body"
                    | "foreach_statement"
                    | "try_statement"
                    | "when_expression"
                    | "when_entry"
                    | "class_body"
                    | "enum_class_body"
                    | "field_declaration_list"
                    | "statements"
                    | "switch_entry"
                    | "catch_block"
            )
}

/// If this name is declared here, the node that declares it and the part of the file that can see it.
fn declared_by<'a>(n: Node<'a>, text: &str, language: Language) -> Option<(Node<'a>, Node<'a>)> {
    let mut at = n;
    let by = loop {
        let p = at.parent()?;
        let r = role(at, p);
        if declares(p.kind(), r, language) {
            break p;
        }
        // `Tree grow(int n);` announces a function, which is no variable.
        let works = p.kind() == "function_declarator" && at.kind() != "parenthesized_declarator";
        if !passes(p.kind(), r) || works {
            return None;
        }
        at = p
    };
    let k = by.kind();
    if language == Language::Kotlin {
        let mut c = by.walk();
        let parts: Vec<Node> = by.named_children(&mut c).collect();
        let name = parts.iter().find(|x| matches!(x.kind(), "simple_identifier" | "type_identifier"));
        // `class Tree(val age: Int)` makes a member, which others can use too.
        let member = k == "class_parameter" && parts.iter().any(|x| x.kind() == "binding_pattern_kind");
        if name.is_none_or(|x| x.id() != at.id()) || member {
            return None;
        }
    }
    let first = text[n.byte_range()].chars().next()?;
    // `for { t <- kids }` makes a name of the first one only. `@age = 1` and `MAX = 1` in Ruby aren't local.
    if k == "enumerator" && by.named_child(0).is_none_or(|x| x.id() != at.id())
        || language == Language::Ruby && !first.is_lowercase() && first != '_'
    {
        return None;
    }
    if language == Language::Scala && first.is_uppercase() && k == "case_clause" {
        return None;
    }
    // In a pattern, `None` and `LIMIT` are looked up, not declared.
    if language == Language::Rust
        && first.is_uppercase()
        && !matches!(k, "type_parameter" | "struct_item" | "enum_item" | "const_parameter")
    {
        return None;
    }
    // An enum case in a Swift pattern, as in `.apple(let age)`.
    if language == Language::Swift && text[..n.start_byte()].ends_with('.') {
        return None;
    }
    // A function's own name can be seen around it, not only in it. The same goes for what `guard let` finds.
    let own = (role(at, by) == "name" || language == Language::Kotlin)
        && (crate::items::runs(k) || matches!(k, "class_declaration" | "class_definition" | "struct_item" | "enum_item"));
    // In Dart, what `catch` finds is used in the block after it.
    let after = k == "guard_statement" || k == "catch_clause" && language == Language::Dart;
    let mut s = if own || after { by.parent()? } else { by };
    let script = matches!(language, Language::JavaScript | Language::TypeScript | Language::Tsx);
    let whole = script && by.parent().is_some_and(|p| p.kind() == "variable_declaration");
    while !encloses(s.kind(), language, whole) || k == "guard_statement" && s.id() == by.id() {
        // The parameters of a function that is only announced mean nothing outside its brackets.
        let announced = s.kind() == "function_declarator" && !defines_function(s);
        let constructor = language == Language::Dart && s.kind() == "declaration" && k == "formal_parameter";
        if announced || constructor {
            break;
        }
        s = s.parent()?
    }
    Some((by, s))
}

/// Whether this holds the members of a type. They can be used without further ado inside it, and through it elsewhere.
fn is_body(k: &str, language: Language) -> bool {
    matches!(k, "class_body" | "enum_class_body" | "field_declaration_list" | "template_body")
        || k == "declaration_list" && language == Language::CSharp
}

/// The part of the file that can see what is declared here, if this isn't the whole file or a type.
pub(crate) fn declared_scope(n: Node, text: &str, language: Language) -> Option<Range<usize>> {
    if matches!(language, Language::Php | Language::Shell) {
        let variable = n.kind() == "variable_name" || n.parent().is_some_and(|p| p.kind() == "variable_name");
        return (variable && language == Language::Php).then(|| n.byte_range());
    }
    let (_, s) = declared_by(n, text, language)?;
    (!is_body(s.kind(), language)).then(|| s.byte_range())
}

/// Whether a function's body follows its name and parameters, in C.
fn defines_function(n: Node) -> bool {
    let whole = std::iter::successors(n.parent(), |n| n.parent()).find(|n| !n.kind().ends_with("_declarator"));
    whole.is_some_and(|n| n.kind() == "function_definition")
}

/// Finds where a name used here is declared, if only a part of the file can see it.
fn local(root: Node, n: Node, text: &str, language: Language) -> Option<Local> {
    if matches!(language, Language::Php | Language::Shell) {
        return first_use(root, n, text, language);
    }
    seen_from(n, &declarations(root, &text[n.byte_range()], text, language), text, language)
}

/// A name where it is declared, what declares it, and the part of the file that can see it.
type Declaration<'a> = (Node<'a>, Node<'a>, Node<'a>);

/// Every place where a name is declared. This reads the whole file, so it is done once for a name and not for each use.
fn declarations<'a>(root: Node<'a>, name: &str, text: &str, language: Language) -> Vec<Declaration<'a>> {
    let mut all = vec![];
    walk(root, &mut |x| {
        if is_name(x, language) && x.byte_range().len() == name.len() && &text[x.byte_range()] == name {
            all.extend(declared_by(x, text, language).map(|(by, scope)| (x, by, scope)))
        }
        true
    });
    all
}
/// The declaration that a use of the name means.
fn seen_from(n: Node, all: &[Declaration], text: &str, language: Language) -> Option<Local> {
    let mut best: Option<(usize, Node, Node)> = None;
    for &(x, by, scope) in all.iter().filter(|d| d.2.byte_range().contains(&n.start_byte())) {
        // `let x = x + 1` uses the older `x`.
        let early = x.start_byte() > n.start_byte()
            || x.id() != n.id() && by.byte_range().contains(&n.start_byte()) && !crate::items::runs(by.kind()) && is_value(by, n);
        // The smallest scope wins, then what was declared last before this place.
        let rank = |s: Node, early: bool| (usize::from(early), s.byte_range().len());
        if best.is_none_or(|b| {
            rank(scope, early) < (b.0, b.2.byte_range().len()) || rank(scope, early) == (b.0, b.2.byte_range().len()) && !early
        }) {
            best = Some((usize::from(early), x, scope))
        }
    }
    let (_, x, scope) = best?;
    let member = is_body(scope.kind(), language);
    Some(Local { spot: spot(x, text), scope: scope.byte_range(), member })
}

/// Whether a place is in the value of a declaration, and not in the pattern that receives it.
fn is_value(by: Node, n: Node) -> bool {
    by.child_by_field_name("value").or(by.child_by_field_name("right")).is_some_and(|v| v.byte_range().contains(&n.start_byte()))
}

fn variable(n: Node) -> bool {
    n.kind() == "variable_name" || n.parent().is_some_and(|p| p.kind() == "variable_name")
}
/// The function around a variable, or the whole file.
fn first_scope(n: Node, language: Language) -> Option<Node> {
    let mut scope = Some(n).filter(|n| variable(*n))?;
    loop {
        match scope.parent() {
            None => break,
            Some(p) => scope = p,
        }
        // Short functions in PHP see everything around them.
        if language == Language::Php && matches!(scope.kind(), "function_definition" | "method_declaration" | "anonymous_function") {
            break;
        }
    }
    Some(scope)
}
/// In PHP and in shell scripts, a variable begins where it is first used.
fn first_use(root: Node, n: Node, text: &str, language: Language) -> Option<Local> {
    let scope = first_scope(n, language)?;
    let name = &text[n.byte_range()];
    let mut first = None;
    walk(if language == Language::Shell { root } else { scope }, &mut |x| {
        if first.is_none()
            && is_name(x, language)
            && variable(x)
            && &text[x.byte_range()] == name
            && !text[..x.start_byte()].ends_with("::$")
        {
            first = Some(x)
        }
        first.is_none()
    });
    // Variables like `$1` and `$HOME` come from outside the script.
    let given = language == Language::Shell
        && first.is_some_and(|f| f.parent().is_none_or(|p| !matches!(p.kind(), "variable_assignment" | "for_statement")));
    first.filter(|_| !given && name != "this").map(|x| Local { spot: spot(x, text), scope: scope.byte_range(), member: false })
}

/// The words that declare a variable, for guessing its type: `tree: Tree` or `const tree = new Tree(1)`.
fn declared(root: Node, n: Node, name: &str, text: &str, language: Language) -> Option<String> {
    let mut best: Option<(usize, Node)> = None;
    walk(root, &mut |x| {
        if is_name(x, language) && &text[x.byte_range()] == name && x.start_byte() < n.start_byte() {
            if let Some((by, scope)) = declared_by(x, text, language) {
                if scope.byte_range().contains(&n.start_byte()) && best.is_none_or(|b| scope.byte_range().len() <= b.0) {
                    best = Some((scope.byte_range().len(), by))
                }
            } else if let Some(p) = x
                .parent()
                .filter(|p| matches!(p.kind(), "field_declaration" | "public_field_definition" | "property_signature" | "simple_parameter"))
            {
                // A field of the same name says as much, but weighs less.
                if best.is_none() {
                    best = Some((usize::MAX, p))
                }
            }
        }
        true
    });
    let by = best?.1;
    // The type often stands one level up.
    let more = matches!(by.kind(), "pattern" | "as_pattern_target" | "variable_declaration")
        || by.kind() == "variable_declarator" && language == Language::Java;
    let by = if more { by.parent()? } else { by };
    Some(text[by.byte_range()].lines().next().unwrap_or("").chars().take(200).collect())
}

/// Every place in a file where the same local name is used, itself included.
pub fn uses_inside(text: &str, language: Language, l: &Local) -> Vec<Spot> {
    let mut out = vec![];
    let Some(tree) = parse(text, language) else { return out };
    let root = tree.root_node();
    let first = matches!(language, Language::Php | Language::Shell);
    let all = if first { vec![] } else { declarations(root, &l.spot.name, text, language) };
    // In PHP and shell scripts, the answer is the same for all uses in one function.
    let mut firsts: HashMap<usize, Option<Local>> = HashMap::new();
    let mut declared = |n: Node| {
        if !first {
            return seen_from(n, &all, text, language);
        }
        let scope = first_scope(n, language)?;
        firsts.entry(scope.id()).or_insert_with(|| first_use(root, n, text, language)).clone()
    };
    walk(root, &mut |x| {
        if x.end_byte() <= l.scope.start || x.start_byte() >= l.scope.end {
            return false;
        }
        if is_name(x, language)
            && text[x.byte_range()] == l.spot.name
            && !form(x, text, language).0.member()
            && declared(x).is_some_and(|o| o.spot == l.spot || o.scope == l.scope)
        {
            out.push(spot(x, text))
        }
        true
    });
    out
}

// ---- Names from other files --------------------------------------------------------------------------------------------

/// The name something has here, and where it comes from.
pub(crate) fn imports(root: Node, text: &str, language: Language) -> Vec<(String, Import)> {
    let mut out = vec![];
    let t = |n: Node| text[n.byte_range()].to_string();
    let field = |n: Node, f: &str| n.child_by_field_name(f).map(t);
    walk(root, &mut |n| {
        match n.kind() {
            "import_statement" if language == Language::Python => {
                let mut c = n.walk();
                for x in n.children_by_field_name("name", &mut c) {
                    let (whole, here) = match x.child_by_field_name("alias") {
                        Some(a) => (field(x, "name").unwrap_or_default(), t(a)),
                        // `import a.b` brings in `a`, and `a.b.c` then spells out the rest.
                        None => (t(x).split('.').next().unwrap_or("").to_string(), t(x).split('.').next().unwrap_or("").to_string()),
                    };
                    out.push((
                        here,
                        Import { says: whole.clone(), path: whole.split('.').map(String::from).collect(), up: 0, name: String::new() },
                    ))
                }
                false
            }
            "import_statement" => {
                let Some(from) = field(n, "source") else { return false };
                let (path, up, says) = script_path(&from);
                walk(n, &mut |x| {
                    let import = |name: String| Import { says: says.clone(), path: path.clone(), up, name };
                    match x.kind() {
                        "import_specifier" => {
                            let name = field(x, "name").unwrap_or_default();
                            out.push((field(x, "alias").unwrap_or(name.clone()), import(name)));
                            return false;
                        }
                        "namespace_import" => out.extend(x.named_child(0).map(|a| (t(a), import(String::new())))),
                        "identifier" if x.parent().is_some_and(|p| p.kind() == "import_clause") => {
                            out.push((t(x), import("default".into())))
                        }
                        _ => {}
                    }
                    true
                });
                false
            }
            "variable_declarator" if matches!(language, Language::JavaScript | Language::TypeScript | Language::Tsx) => {
                if let (Some(name), Some(v)) = (n.child_by_field_name("name"), field(n, "value"))
                    && let Some(from) = v.strip_prefix("require(").and_then(|v| v.strip_suffix(')'))
                {
                    let (path, up, says) = script_path(from);
                    walk(name, &mut |x| {
                        let whole = x.kind() == "identifier" && x.id() == name.id();
                        if whole || x.kind() == "shorthand_property_identifier_pattern" {
                            let name = if whole { String::new() } else { t(x) };
                            out.push((t(x), Import { says: says.clone(), path: path.clone(), up, name }))
                        }
                        true
                    })
                }
                true
            }
            "import_from_statement" => {
                let from = field(n, "module_name").unwrap_or_default();
                let up = from.len() - from.trim_start_matches('.').len();
                let path: Vec<String> = from.trim_start_matches('.').split('.').filter(|p| !p.is_empty()).map(String::from).collect();
                let mut c = n.walk();
                for x in n.children_by_field_name("name", &mut c) {
                    let name = field(x, "name").unwrap_or_else(|| t(x));
                    let here = field(x, "alias").unwrap_or(name.clone());
                    out.push((here, Import { says: from.clone(), path: path.clone(), up, name }))
                }
                false
            }
            "use_declaration" if language == Language::Rust => {
                if let Some(a) = n.child_by_field_name("argument") {
                    rust_use(a, &[], 0, text, &mut out)
                }
                false
            }
            "import_spec" => {
                let says = field(n, "path").unwrap_or_default().trim_matches(['"', '`']).to_string();
                let path: Vec<String> = says.split('/').map(String::from).collect();
                // The last part may be a version, as in `chi/v5`.
                let version = |p: &str| p.len() > 1 && p.starts_with('v') && p[1..].bytes().all(|b| b.is_ascii_digit());
                let last = path.iter().rev().find(|p| !version(p)).cloned().unwrap_or_default();
                out.push((field(n, "name").unwrap_or(last), Import { says, path, up: 0, name: String::new() }));
                false
            }
            "import_declaration" if language == Language::Java => {
                if let Some(x) = n.named_child(0) {
                    let says = t(x);
                    let mut path: Vec<String> = says.split('.').map(String::from).collect();
                    let name = path.pop().unwrap_or_default();
                    let whole = Import { says, path, up: 0, name: name.clone() };
                    out.push((name, whole))
                }
                false
            }
            "import_declaration" if language == Language::Scala => {
                let mut c = n.walk();
                let path: Vec<String> = n.children_by_field_name("path", &mut c).filter(|x| x.is_named()).map(t).collect();
                let mut c = n.walk();
                let last = n.named_children(&mut c).last();
                match last.map(|x| x.kind()) {
                    Some("namespace_selectors") => walk(last.unwrap(), &mut |x| {
                        let (name, here) = match x.kind() {
                            "identifier" => (t(x), t(x)),
                            "arrow_renamed_identifier" | "as_renamed_identifier" => {
                                (field(x, "name").unwrap_or_default(), field(x, "alias").unwrap_or_default())
                            }
                            _ => return true,
                        };
                        out.push((here, Import { says: format!("{}.{name}", path.join(".")), path: path.clone(), up: 0, name }));
                        false
                    }),
                    Some("identifier") => {
                        let mut path = path;
                        let says = path.join(".");
                        let name = path.pop().unwrap_or_default();
                        out.push((name.clone(), Import { says, path, up: 0, name }))
                    }
                    _ => {}
                }
                false
            }
            "import_specification" => {
                if let (Some(says), Some(here)) = (field(n, "uri"), field(n, "alias")) {
                    let says = says.trim_matches(['\'', '"']).to_string();
                    let inside = says.split_once(':').is_none();
                    let path = says.rsplit(':').next().unwrap_or("").trim_end_matches(".dart").split('/').map(String::from);
                    let up = usize::from(inside) + says.matches("../").count();
                    let path = path.filter(|p| !matches!(p.as_str(), "." | "..")).collect();
                    out.push((here, Import { says, path, up, name: String::new() }))
                }
                false
            }
            "import_header" => {
                let mut c = n.walk();
                let parts: Vec<Node> = n.named_children(&mut c).collect();
                let whole = parts.iter().find(|x| x.kind() == "identifier");
                if let Some(whole) = whole.filter(|_| !parts.iter().any(|x| x.kind() == "wildcard_import")) {
                    let says = t(*whole);
                    let mut path: Vec<String> = says.split('.').map(|p| p.trim().to_string()).collect();
                    let name = path.pop().unwrap_or_default();
                    let alias = parts.iter().find(|x| x.kind() == "import_alias").and_then(|x| x.named_child(0));
                    out.push((alias.map_or(name.clone(), t), Import { says, path, up: 0, name }))
                }
                false
            }
            "namespace_use_declaration" => {
                let mut c = n.walk();
                let group: String = n.named_children(&mut c).filter(|x| x.kind() == "namespace_name").map(|x| t(x) + "\\").collect();
                walk(n, &mut |x| {
                    if x.kind() != "namespace_use_clause" {
                        return true;
                    }
                    let alias = field(x, "alias");
                    let says = group.clone() + &x.named_child(0).map(t).unwrap_or_default();
                    let mut path: Vec<String> = says.trim_start_matches('\\').split('\\').map(String::from).collect();
                    let name = path.pop().unwrap_or_default();
                    out.push((alias.unwrap_or(name.clone()), Import { says, path, up: 0, name }));
                    false
                });
                false
            }
            // Imports stand at the top, or in functions in a few languages. Deep expressions never hold one.
            _ => n.is_named(),
        }
    });
    out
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

fn rust_use(n: Node, so_far: &[String], deep: usize, text: &str, out: &mut Vec<(String, Import)>) {
    // Nobody writes this many braces inside each other, and without a limit they could end Hexcomb.
    if deep > 100 {
        return;
    }
    let parts = |n: Node| text[n.byte_range()].split("::").map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect::<Vec<_>>();
    let with = |more: Vec<String>| so_far.iter().cloned().chain(more).collect::<Vec<_>>();
    let mut add = |mut path: Vec<String>, here: Option<String>| {
        let says = path.join("::");
        let name = path.pop().unwrap_or_default();
        out.push((here.unwrap_or(name.clone()), Import { says, path, up: 0, name }))
    };
    match n.kind() {
        "scoped_use_list" => {
            let path = with(n.child_by_field_name("path").map(parts).unwrap_or_default());
            if let Some(l) = n.child_by_field_name("list") {
                rust_use(l, &path, deep + 1, text, out)
            }
        }
        "use_list" => {
            let mut c = n.walk();
            for x in n.named_children(&mut c) {
                rust_use(x, so_far, deep + 1, text, out)
            }
        }
        "use_as_clause" => {
            let here = n.child_by_field_name("alias").map(|a| text[a.byte_range()].to_string());
            add(with(n.child_by_field_name("path").map(parts).unwrap_or_default()), here)
        }
        "self" => add(so_far.to_vec(), None),
        "identifier" | "scoped_identifier" => add(with(parts(n)), None),
        _ => {}
    }
}
