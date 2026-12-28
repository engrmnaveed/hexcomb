//! What a name in a file refers to, as far as that file can tell.
use crate::{
    Import, Item,
    habits::habits,
    imports::{brings_in, imports},
    parse, read, role, walk,
};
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
    // What others can use isn't local in the place where it is defined, such as a method of a type.
    // Variables in shell scripts and in PHP begin where they are first used, and stay in their file or function.
    let outside = !habits(language).first_use && defines.as_ref().is_some_and(|d| !d.inner);
    let local = local.filter(|l| l.member || l.spot != spot || !outside);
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
        let arrows = habits(language).arrows;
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
    // In Rust, nobody sees a method without `self.` or the name of its type, not even the methods beside it.
    if language == Language::Rust && own && s.parent().is_some_and(|p| matches!(p.kind(), "impl_item" | "trait_item")) {
        return None;
    }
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
    if habits(language).first_use {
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
    if habits(language).first_use {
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
    let first = habits(language).first_use;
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
