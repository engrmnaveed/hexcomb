//! What a file contains, and where it breaks the rules of its language.
use crate::{parse, walk};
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
    fn holds(self) -> bool {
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
    let items = if language == Language::Markdown { headings(tree.root_node(), text) } else { items(tree.root_node(), text, language) };
    Some(Read { items, mistakes: wrong(tree.root_node(), text, language) })
}

/// Only the mistakes, for when nobody asks what the file contains.
pub fn mistakes(text: &str, language: Language) -> Vec<Mistake> {
    parse(text, language).map_or(vec![], |t| wrong(t.root_node(), text, language))
}

fn text_of<'t>(n: Node, text: &'t str) -> &'t str {
    &text[n.byte_range()]
}
/// The bytes a node takes up on its first line.
fn on_line(n: Node, text: &str) -> Range<usize> {
    let from = n.start_position().column;
    let len = text_of(n, text).split(['\n', '\r']).next().map_or(0, str::len);
    from..from + len
}

/// The last line of a node. Some include the line break that ends them.
fn last(n: Node) -> usize {
    let (a, b) = (n.start_position(), n.end_position());
    if b.column == 0 && b.row > a.row { b.row - 1 } else { b.row }
}

fn headings(root: Node, text: &str) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    walk(root, &mut |n| {
        if !matches!(n.kind(), "atx_heading" | "setext_heading") {
            return matches!(n.kind(), "document" | "section");
        }
        let mut c = n.walk();
        let level = n.children(&mut c).find_map(|m| {
            let k = m.kind().strip_suffix("_marker").or(m.kind().strip_suffix("_underline"))?;
            k.chars().last()?.to_digit(10)
        });
        if let (Some(level), Some(h)) = (level, n.child_by_field_name("heading_content")) {
            let name = text_of(h, text).trim().to_string();
            out.push(Item {
                name,
                kind: Kind::Heading,
                line: h.start_position().row,
                at: on_line(h, text),
                lines: n.start_position().row..n.start_position().row,
                depth: level as usize - 1,
                owner: None,
                inner: false,
                promise: false,
                start: h.start_byte(),
            })
        }
        false
    });
    // The outline starts at the left, whatever level the document starts with.
    let least = out.iter().map(|i| i.depth).min().unwrap_or(0);
    out.iter_mut().for_each(|i| i.depth -= least);
    out
}

/// Whether a node is the body of something that runs, so names in it are private to it.
pub(crate) fn runs(k: &str) -> bool {
    matches!(
        k,
        "function_item"
            | "closure_expression"
            | "function_declaration"
            | "generator_function_declaration"
            | "function_expression"
            | "arrow_function"
            | "method_definition"
            | "function_definition"
            | "lambda"
            | "method_declaration"
            | "func_literal"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "lambda_expression"
            | "anonymous_function"
            | "init_declaration"
            | "deinit_declaration"
            | "lambda_literal"
            | "computed_property"
            | "static_initializer"
            | "secondary_constructor"
            | "anonymous_initializer"
            | "getter"
            | "setter"
            | "local_function_statement"
            | "method"
            | "singleton_method"
            | "do_block"
    )
}

/// Digs through what surrounds a name in C: pointers, arrays, parameters. Returns the name and the type it belongs to.
fn dig(mut n: Node) -> Option<(Node, Option<Node>)> {
    let mut owner = None;
    loop {
        n = match n.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "operator_name" => return Some((n, owner)),
            "destructor_name" => return Some((n, owner)),
            "qualified_identifier" => {
                owner = n.child_by_field_name("scope");
                n.child_by_field_name("name")?
            }
            "template_function" | "template_type" => n.child_by_field_name("name")?,
            "reference_declarator" | "parenthesized_declarator" | "attributed_declarator" => n.named_child(0)?,
            _ => n.child_by_field_name("declarator")?,
        }
    }
}
fn is_function(mut n: Node) -> bool {
    loop {
        if n.kind() == "function_declarator" {
            // `int (*f)(int)` is a variable that points to a function.
            return n.child_by_field_name("declarator").is_none_or(|d| d.kind() != "parenthesized_declarator");
        }
        let next = if n.kind() == "reference_declarator" { n.named_child(0) } else { n.child_by_field_name("declarator") };
        match next {
            Some(d) => n = d,
            None => return false,
        }
    }
}

/// The names a pattern introduces, as in `const { a, b: [c] } = …`.
fn pattern<'a>(n: Node<'a>, out: &mut Vec<Node<'a>>) {
    // Values that only stand in for a missing one, as `1` in `[a = 1]`. The last one here is always the next to come. This function
    // must not call itself, because code can be nested deeper than that would allow.
    let mut values: Vec<usize> = vec![];
    walk(n, &mut |x| {
        if values.last() == Some(&x.id()) {
            values.pop();
            return false;
        }
        match x.kind() {
            "identifier" | "shorthand_property_identifier_pattern" | "type_identifier" => out.push(x),
            "assignment_pattern" | "object_assignment_pattern" => values.extend(x.child_by_field_name("right").map(|v| v.id())),
            "attribute" | "subscript" | "member_expression" => return false,
            _ => {}
        }
        true
    })
}

pub(crate) fn items(root: Node, text: &str, language: Language) -> Vec<Item> {
    use Kind::*;
    let mut out: Vec<Item> = vec![];
    // What surrounds the current node: where it ends, and its name if things belong to it.
    let mut around: Vec<(usize, Option<String>)> = vec![];
    let mut hidden = 0;
    walk(root, &mut |n| {
        if !n.is_named() || n.child_count() == 0 {
            return true;
        }
        let start = n.start_byte();
        while around.last().is_some_and(|a| a.0 <= start) {
            around.pop();
        }
        let inner = start < hidden;
        let k = n.kind();
        let owner = around.last().and_then(|a| a.1.clone());
        let field = |f: &str| n.child_by_field_name(f);
        let fields = |f: &str| {
            let mut c = n.walk();
            n.children_by_field_name(f, &mut c).collect::<Vec<_>>()
        };
        let parent = || n.parent().map_or("", |p| p.kind());
        let mut found: Vec<(Kind, Node)> = vec![];
        let (mut of, mut promise) = (None, false);
        // Some grammars have no name for the place where a name stands.
        let first = |kind: &str| {
            let mut c = n.walk();
            n.named_children(&mut c).find(|x| x.kind() == kind)
        };
        macro_rules! name {
            ($kind:expr) => {{
                let kind = $kind;
                found.extend(field("name").map(|x| (kind, x)))
            }};
        }
        match language {
            Language::Rust => match k {
                "function_item" | "function_signature_item" => {
                    promise = k == "function_signature_item";
                    name!(if owner.is_some() { Method } else { Function })
                }
                "struct_item" | "union_item" => name!(Class),
                "enum_item" => name!(Enum),
                "trait_item" => name!(Interface),
                "type_item" | "associated_type" => name!(Type),
                "const_item" | "static_item" if !inner => name!(Constant),
                "mod_item" => {
                    promise = field("body").is_none();
                    name!(Module)
                }
                "macro_definition" => name!(Macro),
                "enum_variant" => name!(Variant),
                "field_declaration" => name!(Field),
                "impl_item" => found.extend(field("type").map(|x| (Part, x))),
                _ => {}
            },
            Language::JavaScript | Language::TypeScript | Language::Tsx => match k {
                "function_declaration" | "generator_function_declaration" => name!(Function),
                "function_signature" => {
                    promise = true;
                    name!(Function)
                }
                "class_declaration" | "abstract_class_declaration" | "class" => name!(Class),
                "interface_declaration" => name!(Interface),
                "type_alias_declaration" => name!(Type),
                "enum_declaration" => name!(Enum),
                "method_definition" => name!(Method),
                "method_signature" | "abstract_method_signature" => {
                    promise = true;
                    name!(Method)
                }
                "property_signature" | "public_field_definition" => name!(Field),
                "field_definition" => found.extend(field("property").map(|x| (Field, x))),
                "enum_assignment" => name!(Variant),
                "enum_body" => {
                    let mut c = n.walk();
                    found.extend(n.named_children(&mut c).filter(|x| x.kind() == "property_identifier").map(|x| (Variant, x)))
                }
                "internal_module" => name!(Module),
                "variable_declarator" => {
                    let works = field("value").is_some_and(|v| matches!(v.kind(), "arrow_function" | "function_expression"));
                    if works || !inner {
                        let mut all = vec![];
                        field("name").into_iter().for_each(|x| pattern(x, &mut all));
                        let fixed = n.parent().is_some_and(|p| p.child(0).is_some_and(|c| c.kind() == "const"));
                        let kind = if works {
                            Function
                        } else if fixed {
                            Constant
                        } else {
                            Variable
                        };
                        found.extend(all.into_iter().map(|x| (kind, x)))
                    }
                }
                "required_parameter" => {
                    let mut c = n.walk();
                    if n.children(&mut c).any(|x| matches!(x.kind(), "accessibility_modifier" | "readonly")) {
                        found.extend(field("pattern").map(|x| (Field, x)))
                    }
                }
                _ => {}
            },
            Language::Python => match k {
                "function_definition" => name!(if owner.is_some() { Method } else { Function }),
                "class_definition" => name!(Class),
                "type_alias_statement" => found.extend(n.named_child(0).and_then(|x| x.named_child(0)).map(|x| (Type, x))),
                "assignment" => {
                    if let Some(l) = field("left") {
                        if l.kind() == "attribute" {
                            // Only the first `self.x = …` of a class counts, usually the one in `__init__`.
                            let own = l.child_by_field_name("object").is_some_and(|o| text_of(o, text) == "self");
                            let to = around.iter().rev().find_map(|a| a.1.clone());
                            if let (true, Some(to), Some(a)) = (own, to, l.child_by_field_name("attribute")) {
                                let known = out.iter().rev().any(|i| i.owner.as_ref() == Some(&to) && i.name == text_of(a, text));
                                if !known {
                                    of = Some(to);
                                    found.push((Field, a))
                                }
                            }
                        } else if !inner {
                            let mut all = vec![];
                            pattern(l, &mut all);
                            found.extend(all.into_iter().map(|x| (if owner.is_some() { Field } else { Variable }, x)))
                        }
                    }
                }
                _ => {}
            },
            Language::Go => match k {
                "function_declaration" => name!(Function),
                "method_declaration" => {
                    let mut to = None;
                    if let Some(r) = field("receiver") {
                        walk(r, &mut |x| {
                            if to.is_none() && x.kind() == "type_identifier" {
                                to = Some(text_of(x, text).to_string())
                            }
                            to.is_none()
                        })
                    }
                    of = to;
                    name!(Method)
                }
                "type_spec" => name!(match field("type").map(|t| t.kind()) {
                    Some("struct_type") => Class,
                    Some("interface_type") => Interface,
                    _ => Type,
                }),
                "type_alias" => name!(Type),
                "const_spec" if !inner => found.extend(fields("name").into_iter().map(|x| (Constant, x))),
                "var_spec" if !inner => found.extend(fields("name").into_iter().map(|x| (Variable, x))),
                "field_declaration" => found.extend(fields("name").into_iter().map(|x| (Field, x))),
                "method_elem" => {
                    promise = true;
                    name!(Method)
                }
                _ => {}
            },
            Language::Java => match k {
                "class_declaration" | "record_declaration" => name!(Class),
                "interface_declaration" | "annotation_type_declaration" => name!(Interface),
                "enum_declaration" => name!(Enum),
                "enum_constant" => name!(Variant),
                "method_declaration" => {
                    promise = field("body").is_none();
                    name!(Method)
                }
                "constructor_declaration" => name!(Method),
                "variable_declarator" if parent() == "field_declaration" => name!(Field),
                "variable_declarator" if parent() == "constant_declaration" => name!(Constant),
                "formal_parameter" if n.parent().and_then(|p| p.parent()).is_some_and(|p| p.kind() == "record_declaration") => name!(Field),
                _ => {}
            },
            Language::C | Language::Cpp => {
                let declares = match k {
                    "function_definition" => Some((Function, true)),
                    "declaration" if !inner => Some((Variable, false)),
                    "field_declaration" => Some((Field, false)),
                    _ => None,
                };
                if let Some((bare, body)) = declares {
                    let mut c = n.walk();
                    let far = n.children(&mut c).any(|x| x.kind() == "storage_class_specifier" && text_of(x, text) == "extern");
                    for d in fields("declarator") {
                        let Some((x, to)) = dig(d) else { continue };
                        let works = is_function(d);
                        let member = to.is_some() || owner.is_some();
                        found.push((
                            if !works {
                                bare
                            } else if member {
                                Method
                            } else {
                                Function
                            },
                            x,
                        ));
                        of = to.map(|t| text_of(t, text).to_string()).or(of);
                        promise = !body && (far || works)
                    }
                }
                match k {
                    "type_definition" => {
                        for d in fields("declarator") {
                            found.extend(dig(d).map(|x| (Type, x.0)))
                        }
                    }
                    "struct_specifier" | "class_specifier" | "union_specifier" if field("body").is_some() => name!(Class),
                    "enum_specifier" if field("body").is_some() => name!(Enum),
                    "enumerator" => name!(Variant),
                    "preproc_def" | "preproc_function_def" => name!(Macro),
                    "namespace_definition" => name!(Module),
                    "alias_declaration" | "concept_definition" => name!(Type),
                    _ => {}
                }
            }
            Language::Swift => match k {
                "class_declaration" => {
                    let what = field("declaration_kind").map_or("", |x| text_of(x, text));
                    let mut x = field("name");
                    while let Some(y) = x.filter(|y| y.child_count() > 0) {
                        x = y.named_child(0)
                    }
                    let kind = match what {
                        "extension" => Part,
                        "enum" => Enum,
                        _ => Class,
                    };
                    found.extend(x.map(|x| (kind, x)))
                }
                "protocol_declaration" => name!(Interface),
                "function_declaration" => name!(if owner.is_some() { Method } else { Function }),
                "protocol_function_declaration" => {
                    promise = true;
                    name!(Method)
                }
                "init_declaration" => found.extend(n.child(0).filter(|x| x.kind() == "init").map(|x| (Method, x))),
                "property_declaration" | "protocol_property_declaration" if !inner => {
                    let mut all = vec![];
                    field("name").into_iter().for_each(|x| {
                        walk(x, &mut |y| {
                            if y.kind() == "simple_identifier" {
                                all.push(y)
                            }
                            true
                        })
                    });
                    found.extend(all.into_iter().map(|x| (if owner.is_some() { Field } else { Variable }, x)))
                }
                "enum_entry" => found.extend(fields("name").into_iter().filter(|x| x.kind() == "simple_identifier").map(|x| (Variant, x))),
                "typealias_declaration" | "associatedtype_declaration" => name!(Type),
                "macro_declaration" => found.extend(first("simple_identifier").map(|x| (Macro, x))),
                _ => {}
            },
            Language::Php => match k {
                "function_definition" => name!(Function),
                "method_declaration" => {
                    promise = field("body").is_none();
                    name!(Method)
                }
                "class_declaration" | "trait_declaration" => name!(Class),
                "interface_declaration" => name!(Interface),
                "enum_declaration" => name!(Enum),
                "enum_case" => name!(Variant),
                "const_element" => found.extend(n.named_child(0).map(|x| (if owner.is_some() { Field } else { Constant }, x))),
                "property_element" | "property_promotion_parameter" => {
                    found.extend(field("name").and_then(|v| v.named_child(0)).map(|x| (Field, x)))
                }
                _ => {}
            },
            Language::Shell => match k {
                "function_definition" => name!(Function),
                "variable_assignment" if !inner => {
                    if let Some(x) = field("name").filter(|x| !out.iter().any(|i| i.kind == Variable && i.name == text_of(*x, text))) {
                        found.push((Variable, x))
                    }
                }
                _ => {}
            },
            Language::Kotlin => {
                let has = |kind: &str| {
                    let mut c = n.walk();
                    n.children(&mut c).any(|x| x.kind() == kind)
                };
                match k {
                    "class_declaration" => {
                        let kind = if has("interface") {
                            Interface
                        } else if has("enum_class_body") || has("enum") {
                            Enum
                        } else {
                            Class
                        };
                        found.extend(first("type_identifier").map(|x| (kind, x)))
                    }
                    "object_declaration" => found.extend(first("type_identifier").map(|x| (Class, x))),
                    "companion_object" => found.extend(first("type_identifier").map(|x| (Class, x))),
                    "type_alias" => found.extend(first("type_identifier").map(|x| (Type, x))),
                    "enum_entry" => found.extend(first("simple_identifier").map(|x| (Variant, x))),
                    "function_declaration" => {
                        promise = first("function_body").is_none();
                        found.extend(first("simple_identifier").map(|x| (if owner.is_some() { Method } else { Function }, x)))
                    }
                    "secondary_constructor" => found.extend(n.child(0).filter(|x| x.kind() == "constructor").map(|x| (Method, x))),
                    "class_parameter" if first("binding_pattern_kind").is_some() => {
                        found.extend(first("simple_identifier").map(|x| (Field, x)))
                    }
                    "property_declaration" if !inner => {
                        let mut c = n.walk();
                        let fixed = first("binding_pattern_kind").is_some_and(|b| text_of(b, text) == "val");
                        let kind = match (&owner, fixed) {
                            (Some(_), _) => Field,
                            (None, true) => Constant,
                            _ => Variable,
                        };
                        for v in n.named_children(&mut c).filter(|x| x.kind() == "variable_declaration") {
                            found.extend(v.named_child(0).filter(|x| x.kind() == "simple_identifier").map(|x| (kind, x)))
                        }
                    }
                    _ => {}
                }
            }
            Language::Scala => match k {
                "class_definition" | "object_definition" => name!(Class),
                "trait_definition" => name!(Interface),
                "enum_definition" => name!(Enum),
                "simple_enum_case" | "full_enum_case" => name!(Variant),
                "function_definition" | "function_declaration" => {
                    promise = k == "function_declaration";
                    name!(if owner.is_some() { Method } else { Function })
                }
                "class_parameter" => name!(Field),
                "type_definition" => name!(Type),
                "given_definition" if !inner => name!(Constant),
                "val_definition" | "var_definition" | "val_declaration" | "var_declaration" if !inner => {
                    let mut all = vec![];
                    field("pattern").or(field("name")).into_iter().for_each(|x| pattern(x, &mut all));
                    let kind = match owner {
                        Some(_) => Field,
                        None if k.starts_with("val") => Constant,
                        None => Variable,
                    };
                    found.extend(all.into_iter().map(|x| (kind, x)))
                }
                _ => {}
            },
            Language::CSharp => match k {
                "class_declaration" | "struct_declaration" | "record_declaration" => name!(Class),
                "interface_declaration" => name!(Interface),
                "enum_declaration" => name!(Enum),
                "enum_member_declaration" => name!(Variant),
                "method_declaration" | "constructor_declaration" => {
                    promise = field("body").is_none();
                    name!(Method)
                }
                "local_function_statement" => name!(Function),
                "property_declaration" => name!(Field),
                "delegate_declaration" => name!(Type),
                "variable_declarator" if !inner => name!(Field),
                "parameter" if n.parent().and_then(|p| p.parent()).is_some_and(|p| p.kind() == "record_declaration") => name!(Field),
                _ => {}
            },
            Language::Ruby => match k {
                "class" => name!(Class),
                "module" => name!(Module),
                "method" | "singleton_method" => name!(if owner.is_some() { Method } else { Function }),
                "assignment" => {
                    if let Some(l) = field("left") {
                        // Only the first `@age = …` of a class counts, usually the one in `initialize`.
                        let to = around.iter().rev().find_map(|a| a.1.clone());
                        let known = |to: &str| out.iter().any(|i| i.owner.as_deref() == Some(to) && i.name == text_of(l, text));
                        if l.kind() == "constant" {
                            found.push((Constant, l))
                        } else if l.kind() == "instance_variable" && to.as_ref().is_some_and(|t| !known(t)) {
                            of = to;
                            found.push((Field, l))
                        }
                    }
                }
                _ => {}
            },
            Language::Dart => match k {
                "class_declaration" | "mixin_declaration" => name!(Class),
                "extension_declaration" => name!(Part),
                "enum_declaration" => name!(Enum),
                "enum_entry" => name!(Variant),
                "type_alias" => found.extend(first("type_identifier").map(|x| (Type, x))),
                "method_declaration" | "function_declaration" | "declaration" if !inner => {
                    // The name stands in a signature, one or two levels down.
                    let mut s = field("signature").or_else(|| n.named_children(&mut n.walk()).find(|x| x.kind().ends_with("_signature")));
                    while let Some(x) = s.filter(|x| x.child_by_field_name("name").is_none()) {
                        s = x.named_child(0)
                    }
                    promise = k == "declaration" && s.is_some_and(|s| s.kind() != "constructor_signature");
                    let kind = if owner.is_some() { Method } else { Function };
                    found.extend(s.and_then(|s| s.child_by_field_name("name")).map(|x| (kind, x)))
                }
                "initialized_identifier" | "static_final_declaration" if !inner => name!(if owner.is_some() { Field } else { Variable }),
                _ => {}
            },
            Language::Sql => {
                let whole = || first("object_reference").and_then(|o| o.child_by_field_name("name"));
                match k {
                    "create_table" => found.extend(whole().map(|x| (Table, x))),
                    "create_view" | "create_materialized_view" => found.extend(whole().map(|x| (View, x))),
                    "create_index" => found.extend(field("column").map(|x| (Index, x))),
                    "create_function" | "create_procedure" => found.extend(whole().map(|x| (Function, x))),
                    "create_type" => found.extend(whole().map(|x| (Type, x))),
                    "create_trigger" => found.extend(whole().map(|x| (Trigger, x))),
                    "column_definition" => {
                        // A column that is added later still belongs to its table.
                        of = std::iter::successors(n.parent(), |p| p.parent())
                            .find(|p| p.kind() == "alter_table")
                            .and_then(|a| {
                                let mut c = a.walk();
                                a.named_children(&mut c).find(|x| x.kind() == "object_reference")?.child_by_field_name("name")
                            })
                            .map(|x| text_of(x, text).to_string());
                        name!(Field)
                    }
                    _ => {}
                }
            }
            Language::GraphQl => {
                let kind = match k {
                    "object_type_definition" | "input_object_type_definition" => Some(Class),
                    "object_type_extension" | "input_object_type_extension" | "interface_type_extension" => Some(Part),
                    "interface_type_definition" => Some(Interface),
                    "enum_type_definition" => Some(Enum),
                    "union_type_definition" | "scalar_type_definition" => Some(Type),
                    "field_definition" => Some(Field),
                    "input_value_definition" if parent() == "input_fields_definition" => Some(Field),
                    "enum_value" => Some(Variant),
                    "operation_definition" | "directive_definition" => Some(Function),
                    "fragment_name" if parent() == "fragment_definition" => Some(Function),
                    _ => None,
                };
                found.extend(kind.and_then(|k| Some((k, first("name")?))))
            }
            Language::Prisma => {
                let kind = match k {
                    "model_declaration" => Some(Table),
                    "view_declaration" => Some(View),
                    "type_declaration" => Some(Class),
                    "enum_declaration" => Some(Enum),
                    "enumeral" => Some(Variant),
                    "column_declaration" => Some(Field),
                    _ => None,
                };
                found.extend(kind.and_then(|k| Some((k, first("identifier")?))))
            }
            _ => {}
        }
        if runs(k) && !inner {
            hidden = n.end_byte()
        }
        let holds = found.iter().any(|f| f.0.holds());
        let depth = around.len();
        for (kind, x) in &found {
            let mut name = text_of(*x, text).to_string();
            if *kind == Part && language == Language::Rust {
                let whole = |f: &str| n.child_by_field_name(f).map(|x| text_of(x, text).split_whitespace().collect::<Vec<_>>().join(" "));
                let this = whole("type").unwrap_or_default();
                name = whole("trait").map_or(format!("impl {this}"), |t| format!("impl {t} for {this}"))
            }
            // An empty name stands where the parser had to guess.
            if name.is_empty() {
                continue;
            }
            out.push(Item {
                name,
                kind: *kind,
                line: x.start_position().row,
                at: on_line(*x, text),
                lines: n.start_position().row..last(n),
                depth,
                // A parameter of a constructor can be a field of the type around it.
                owner: of.clone().or_else(|| if *kind == Field { around.iter().rev().find_map(|a| a.1.clone()) } else { owner.clone() }),
                // Members of a type that is written inside a function can still be used through it.
                inner: inner && !kind.member(),
                promise,
                start: x.start_byte(),
            })
        }
        if holds || found.iter().any(|f| matches!(f.0, Function | Method | Module)) {
            // The owner's own name, without what is written around it, as in `impl<T> Tree<T>`.
            let own = holds.then(|| found[0].1).map(|mut x| {
                while let Some(y) = x.child_by_field_name("type").or(x.child_by_field_name("name")) {
                    x = y
                }
                text_of(x, text).to_string()
            });
            around.push((n.end_byte(), own))
        }
        true
    });
    out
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
