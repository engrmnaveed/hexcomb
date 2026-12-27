//! What a file contains, for its outline and for finding definitions. Each language has a function of its own, because each grammar
//! has its own names for the same things.
use crate::{
    Item, Kind,
    Kind::*,
    read::{on_line, text_of},
    walk,
};
use hexcomb_text::Language;
use tree_sitter::Node;

/// A node that may define something, what surrounds it, and what was found in it.
struct Here<'a, 't> {
    n: Node<'a>,
    /// What the grammar calls it.
    k: &'a str,
    text: &'t str,
    /// The type or the like that it stands directly in.
    owner: Option<&'t str>,
    /// Inside a function, so nothing outside can use it.
    inner: bool,
    /// Everything around it, from the outside in: where that ends, and its name if things belong to it.
    around: &'t [(usize, Option<String>)],
    /// What was found in the file before.
    before: &'t [Item],
    found: Vec<(Kind, Node<'a>)>,
    /// The type that it belongs to, if that isn't the one around it.
    of: Option<String>,
    /// Only announced here, and written out somewhere else.
    promise: bool,
    /// What to call it, if that isn't just the text of its name.
    called: Option<String>,
}
impl<'a, 't> Here<'a, 't> {
    fn field(&self, f: &str) -> Option<Node<'a>> {
        self.n.child_by_field_name(f)
    }
    fn fields(&self, f: &str) -> Vec<Node<'a>> {
        self.n.children_by_field_name(f, &mut self.n.walk()).collect()
    }
    /// The first child of a kind. Some grammars have no name for the place where a name stands.
    fn first(&self, kind: &str) -> Option<Node<'a>> {
        self.n.named_children(&mut self.n.walk()).find(|x| x.kind() == kind)
    }
    fn has(&self, kind: &str) -> bool {
        self.n.children(&mut self.n.walk()).any(|x| x.kind() == kind)
    }
    fn parent(&self) -> &'a str {
        self.n.parent().map_or("", |p| p.kind())
    }
    /// The nearest type around it, even with a function in between.
    fn nearest(&self) -> Option<&'t str> {
        nearest(self.around)
    }
    /// One kind for what belongs to a type, and another one for the rest.
    fn member(&self, inside: Kind, outside: Kind) -> Kind {
        if self.owner.is_some() { inside } else { outside }
    }
    fn add(&mut self, kind: Kind, names: impl IntoIterator<Item = Node<'a>>) {
        self.found.extend(names.into_iter().map(|x| (kind, x)))
    }
    /// Adds what the grammar itself calls the name.
    fn name(&mut self, kind: Kind) {
        self.add(kind, self.field("name"))
    }
}

fn nearest(around: &[(usize, Option<String>)]) -> Option<&str> {
    around.iter().rev().find_map(|a| a.1.as_deref())
}

pub(crate) fn items(root: Node, text: &str, language: Language) -> Vec<Item> {
    use Language::*;
    let look: fn(&mut Here) = match language {
        Rust => rust,
        JavaScript | TypeScript | Tsx => script,
        Python => python,
        Go => go,
        Java => java,
        C | Cpp => c,
        Swift => swift,
        Php => php,
        Shell => shell,
        Kotlin => kotlin,
        Scala => scala,
        CSharp => csharp,
        Ruby => ruby,
        Dart => dart,
        Sql => sql,
        GraphQl => graphql,
        Prisma => prisma,
        Markdown => return headings(root, text),
        Css | Html | Json | Toml | Yaml | Cypher => return vec![],
    };
    let mut out: Vec<Item> = vec![];
    let mut around: Vec<(usize, Option<String>)> = vec![];
    // Where the function ends that hides what is in it.
    let mut hidden = 0;
    walk(root, &mut |n| {
        if !n.is_named() || n.child_count() == 0 {
            return true;
        }
        let start = n.start_byte();
        while around.last().is_some_and(|a| a.0 <= start) {
            around.pop();
        }
        let owner = around.last().and_then(|a| a.1.as_deref());
        let (k, inner) = (n.kind(), start < hidden);
        let mut h = Here { n, k, text, owner, inner, around: &around, before: &out, found: vec![], of: None, promise: false, called: None };
        look(&mut h);
        let Here { found, of, promise, called, .. } = h;
        if runs(k) && !inner {
            hidden = n.end_byte()
        }
        let depth = around.len();
        let more: Vec<Item> = found
            .iter()
            .map(|(kind, x)| Item {
                name: called.clone().unwrap_or_else(|| text_of(*x, text).to_string()),
                kind: *kind,
                line: x.start_position().row,
                at: on_line(*x, text),
                lines: n.start_position().row..last(n),
                depth,
                // A parameter of a constructor can be a field of the type around it.
                owner: of.clone().or_else(|| if *kind == Field { nearest(&around) } else { owner }.map(String::from)),
                // Members of a type that is written inside a function can still be used through it.
                inner: inner && !kind.member(),
                promise,
                start: x.start_byte(),
            })
            // An empty name stands where the parser had to guess.
            .filter(|i| !i.name.is_empty())
            .collect();
        out.extend(more);
        let holds = found.iter().any(|f| f.0.holds());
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

/// The last line of a node. Some include the line break that ends them.
fn last(n: Node) -> usize {
    let (a, b) = (n.start_position(), n.end_position());
    if b.column == 0 && b.row > a.row { b.row - 1 } else { b.row }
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

// ---- One function for each language -------------------------------------------------------------------------------------

fn rust(h: &mut Here) {
    match h.k {
        "function_item" | "function_signature_item" => {
            h.promise = h.k == "function_signature_item";
            h.name(h.member(Method, Function))
        }
        "struct_item" | "union_item" => h.name(Class),
        "enum_item" => h.name(Enum),
        "trait_item" => h.name(Interface),
        "type_item" | "associated_type" => h.name(Type),
        "const_item" | "static_item" if !h.inner => h.name(Constant),
        "mod_item" => {
            h.promise = h.field("body").is_none();
            h.name(Module)
        }
        "macro_definition" => h.name(Macro),
        "enum_variant" => h.name(Variant),
        "field_declaration" => h.name(Field),
        "impl_item" => {
            let whole = |f: &str| h.field(f).map(|x| text_of(x, h.text).split_whitespace().collect::<Vec<_>>().join(" "));
            let this = whole("type").unwrap_or_default();
            h.called = Some(whole("trait").map_or(format!("impl {this}"), |t| format!("impl {t} for {this}")));
            h.add(Part, h.field("type"))
        }
        _ => {}
    }
}

fn script(h: &mut Here) {
    match h.k {
        "function_declaration" | "generator_function_declaration" => h.name(Function),
        "function_signature" => {
            h.promise = true;
            h.name(Function)
        }
        "class_declaration" | "abstract_class_declaration" | "class" => h.name(Class),
        "interface_declaration" => h.name(Interface),
        "type_alias_declaration" => h.name(Type),
        "enum_declaration" => h.name(Enum),
        "method_definition" => h.name(Method),
        "method_signature" | "abstract_method_signature" => {
            h.promise = true;
            h.name(Method)
        }
        "property_signature" | "public_field_definition" => h.name(Field),
        "field_definition" => h.add(Field, h.field("property")),
        "enum_assignment" => h.name(Variant),
        "enum_body" => {
            let mut c = h.n.walk();
            h.add(Variant, h.n.named_children(&mut c).filter(|x| x.kind() == "property_identifier"))
        }
        "internal_module" => h.name(Module),
        "variable_declarator" => {
            let works = h.field("value").is_some_and(|v| matches!(v.kind(), "arrow_function" | "function_expression"));
            if works || !h.inner {
                let fixed = h.n.parent().is_some_and(|p| p.child(0).is_some_and(|c| c.kind() == "const"));
                let kind = if works {
                    Function
                } else if fixed {
                    Constant
                } else {
                    Variable
                };
                h.add(kind, h.field("name").map(pattern).unwrap_or_default())
            }
        }
        "required_parameter" if h.has("accessibility_modifier") || h.has("readonly") => h.add(Field, h.field("pattern")),
        _ => {}
    }
}

/// The names a pattern introduces, as in `const { a, b: [c] } = …`.
fn pattern(n: Node) -> Vec<Node> {
    let mut out = vec![];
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
    });
    out
}

fn python(h: &mut Here) {
    match h.k {
        "function_definition" => h.name(h.member(Method, Function)),
        "class_definition" => h.name(Class),
        "type_alias_statement" => h.add(Type, h.n.named_child(0).and_then(|x| x.named_child(0))),
        "assignment" => {
            let Some(l) = h.field("left") else { return };
            if l.kind() == "attribute" {
                // Only the first `self.x = …` of a class counts, usually the one in `__init__`.
                let own = l.child_by_field_name("object").is_some_and(|o| text_of(o, h.text) == "self");
                if let (true, Some(to), Some(a)) = (own, h.nearest(), l.child_by_field_name("attribute")) {
                    let known = h.before.iter().rev().any(|i| i.owner.as_deref() == Some(to) && i.name == text_of(a, h.text));
                    if !known {
                        h.of = Some(to.to_string());
                        h.add(Field, [a])
                    }
                }
            } else if !h.inner {
                h.add(h.member(Field, Variable), pattern(l))
            }
        }
        _ => {}
    }
}

fn go(h: &mut Here) {
    match h.k {
        "function_declaration" => h.name(Function),
        "method_declaration" => {
            let mut to = None;
            if let Some(r) = h.field("receiver") {
                walk(r, &mut |x| {
                    if to.is_none() && x.kind() == "type_identifier" {
                        to = Some(text_of(x, h.text).to_string())
                    }
                    to.is_none()
                })
            }
            h.of = to;
            h.name(Method)
        }
        "type_spec" => h.name(match h.field("type").map(|t| t.kind()) {
            Some("struct_type") => Class,
            Some("interface_type") => Interface,
            _ => Type,
        }),
        "type_alias" => h.name(Type),
        "const_spec" if !h.inner => h.add(Constant, h.fields("name")),
        "var_spec" if !h.inner => h.add(Variable, h.fields("name")),
        "field_declaration" => h.add(Field, h.fields("name")),
        "method_elem" => {
            h.promise = true;
            h.name(Method)
        }
        _ => {}
    }
}

fn java(h: &mut Here) {
    match h.k {
        "class_declaration" | "record_declaration" => h.name(Class),
        "interface_declaration" | "annotation_type_declaration" => h.name(Interface),
        "enum_declaration" => h.name(Enum),
        "enum_constant" => h.name(Variant),
        "method_declaration" => {
            h.promise = h.field("body").is_none();
            h.name(Method)
        }
        "constructor_declaration" => h.name(Method),
        "variable_declarator" if h.parent() == "field_declaration" => h.name(Field),
        "variable_declarator" if h.parent() == "constant_declaration" => h.name(Constant),
        "formal_parameter" if in_a_record(h.n) => h.name(Field),
        _ => {}
    }
}
/// Whether this is a parameter in the first line of a record, in Java and C#.
fn in_a_record(n: Node) -> bool {
    n.parent().and_then(|p| p.parent()).is_some_and(|p| p.kind() == "record_declaration")
}

/// C and C++.
fn c(h: &mut Here) {
    let declares = match h.k {
        "function_definition" => Some((Function, true)),
        "declaration" if !h.inner => Some((Variable, false)),
        "field_declaration" => Some((Field, false)),
        _ => None,
    };
    if let Some((bare, body)) = declares {
        let mut c = h.n.walk();
        let far = h.n.children(&mut c).any(|x| x.kind() == "storage_class_specifier" && text_of(x, h.text) == "extern");
        for d in h.fields("declarator") {
            let Some((x, to)) = dig(d) else { continue };
            let works = is_function(d);
            let kind = match works {
                false => bare,
                true if to.is_some() => Method,
                true => h.member(Method, Function),
            };
            h.add(kind, [x]);
            h.of = to.map(|t| text_of(t, h.text).to_string()).or(h.of.take());
            h.promise = !body && (far || works)
        }
    }
    match h.k {
        "type_definition" => h.add(Type, h.fields("declarator").into_iter().filter_map(|d| Some(dig(d)?.0))),
        "struct_specifier" | "class_specifier" | "union_specifier" if h.field("body").is_some() => h.name(Class),
        "enum_specifier" if h.field("body").is_some() => h.name(Enum),
        "enumerator" => h.name(Variant),
        "preproc_def" | "preproc_function_def" => h.name(Macro),
        "namespace_definition" => h.name(Module),
        "alias_declaration" | "concept_definition" => h.name(Type),
        _ => {}
    }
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

fn swift(h: &mut Here) {
    match h.k {
        "class_declaration" => {
            let mut x = h.field("name");
            while let Some(y) = x.filter(|y| y.child_count() > 0) {
                x = y.named_child(0)
            }
            let kind = match h.field("declaration_kind").map_or("", |x| text_of(x, h.text)) {
                "extension" => Part,
                "enum" => Enum,
                _ => Class,
            };
            h.add(kind, x)
        }
        "protocol_declaration" => h.name(Interface),
        "function_declaration" => h.name(h.member(Method, Function)),
        "protocol_function_declaration" => {
            h.promise = true;
            h.name(Method)
        }
        "init_declaration" => h.add(Method, h.n.child(0).filter(|x| x.kind() == "init")),
        "property_declaration" | "protocol_property_declaration" if !h.inner => {
            let mut all = vec![];
            if let Some(x) = h.field("name") {
                walk(x, &mut |y| {
                    if y.kind() == "simple_identifier" {
                        all.push(y)
                    }
                    true
                })
            }
            h.add(h.member(Field, Variable), all)
        }
        "enum_entry" => h.add(Variant, h.fields("name").into_iter().filter(|x| x.kind() == "simple_identifier")),
        "typealias_declaration" | "associatedtype_declaration" => h.name(Type),
        "macro_declaration" => h.add(Macro, h.first("simple_identifier")),
        _ => {}
    }
}

fn php(h: &mut Here) {
    match h.k {
        "function_definition" => h.name(Function),
        "method_declaration" => {
            h.promise = h.field("body").is_none();
            h.name(Method)
        }
        "class_declaration" | "trait_declaration" => h.name(Class),
        "interface_declaration" => h.name(Interface),
        "enum_declaration" => h.name(Enum),
        "enum_case" => h.name(Variant),
        "const_element" => h.add(h.member(Field, Constant), h.n.named_child(0)),
        "property_element" | "property_promotion_parameter" => h.add(Field, h.field("name").and_then(|v| v.named_child(0))),
        _ => {}
    }
}

fn shell(h: &mut Here) {
    match h.k {
        "function_definition" => h.name(Function),
        // A variable begins where it is first set.
        "variable_assignment" if !h.inner => {
            let known = |x: &Node| h.before.iter().any(|i| i.kind == Variable && i.name == text_of(*x, h.text));
            h.add(Variable, h.field("name").filter(|x| !known(x)))
        }
        _ => {}
    }
}

fn kotlin(h: &mut Here) {
    match h.k {
        "class_declaration" => {
            let kind = if h.has("interface") {
                Interface
            } else if h.has("enum_class_body") || h.has("enum") {
                Enum
            } else {
                Class
            };
            h.add(kind, h.first("type_identifier"))
        }
        "object_declaration" | "companion_object" => h.add(Class, h.first("type_identifier")),
        "type_alias" => h.add(Type, h.first("type_identifier")),
        "enum_entry" => h.add(Variant, h.first("simple_identifier")),
        "function_declaration" => {
            h.promise = h.first("function_body").is_none();
            h.add(h.member(Method, Function), h.first("simple_identifier"))
        }
        "secondary_constructor" => h.add(Method, h.n.child(0).filter(|x| x.kind() == "constructor")),
        "class_parameter" if h.first("binding_pattern_kind").is_some() => h.add(Field, h.first("simple_identifier")),
        "property_declaration" if !h.inner => {
            let fixed = h.first("binding_pattern_kind").is_some_and(|b| text_of(b, h.text) == "val");
            let kind = h.member(Field, if fixed { Constant } else { Variable });
            let mut c = h.n.walk();
            for v in h.n.named_children(&mut c).filter(|x| x.kind() == "variable_declaration") {
                h.add(kind, v.named_child(0).filter(|x| x.kind() == "simple_identifier"))
            }
        }
        _ => {}
    }
}

fn scala(h: &mut Here) {
    match h.k {
        "class_definition" | "object_definition" => h.name(Class),
        "trait_definition" => h.name(Interface),
        "enum_definition" => h.name(Enum),
        "simple_enum_case" | "full_enum_case" => h.name(Variant),
        "function_definition" | "function_declaration" => {
            h.promise = h.k == "function_declaration";
            h.name(h.member(Method, Function))
        }
        "class_parameter" => h.name(Field),
        "type_definition" => h.name(Type),
        "given_definition" if !h.inner => h.name(Constant),
        "val_definition" | "var_definition" | "val_declaration" | "var_declaration" if !h.inner => {
            let kind = h.member(Field, if h.k.starts_with("val") { Constant } else { Variable });
            h.add(kind, h.field("pattern").or(h.field("name")).map(pattern).unwrap_or_default())
        }
        _ => {}
    }
}

fn csharp(h: &mut Here) {
    match h.k {
        "class_declaration" | "struct_declaration" | "record_declaration" => h.name(Class),
        "interface_declaration" => h.name(Interface),
        "enum_declaration" => h.name(Enum),
        "enum_member_declaration" => h.name(Variant),
        "method_declaration" | "constructor_declaration" => {
            h.promise = h.field("body").is_none();
            h.name(Method)
        }
        "local_function_statement" => h.name(Function),
        "property_declaration" => h.name(Field),
        "delegate_declaration" => h.name(Type),
        "variable_declarator" if !h.inner => h.name(Field),
        "parameter" if in_a_record(h.n) => h.name(Field),
        _ => {}
    }
}

fn ruby(h: &mut Here) {
    match h.k {
        "class" => h.name(Class),
        "module" => h.name(Module),
        "method" | "singleton_method" => h.name(h.member(Method, Function)),
        "assignment" => {
            let Some(l) = h.field("left") else { return };
            // Only the first `@age = …` of a class counts, usually the one in `initialize`.
            let known = |to: &str| h.before.iter().any(|i| i.owner.as_deref() == Some(to) && i.name == text_of(l, h.text));
            if l.kind() == "constant" {
                h.add(Constant, [l])
            } else if let Some(to) = h.nearest().filter(|t| l.kind() == "instance_variable" && !known(t)) {
                h.of = Some(to.to_string());
                h.add(Field, [l])
            }
        }
        _ => {}
    }
}

fn dart(h: &mut Here) {
    match h.k {
        "class_declaration" | "mixin_declaration" => h.name(Class),
        "extension_declaration" => h.name(Part),
        "enum_declaration" => h.name(Enum),
        "enum_entry" => h.name(Variant),
        "type_alias" => h.add(Type, h.first("type_identifier")),
        "method_declaration" | "function_declaration" | "declaration" if !h.inner => {
            // The name stands in a signature, one or two levels down.
            let mut c = h.n.walk();
            let mut s = h.field("signature").or_else(|| h.n.named_children(&mut c).find(|x| x.kind().ends_with("_signature")));
            while let Some(x) = s.filter(|x| x.child_by_field_name("name").is_none()) {
                s = x.named_child(0)
            }
            h.promise = h.k == "declaration" && s.is_some_and(|s| s.kind() != "constructor_signature");
            h.add(h.member(Method, Function), s.and_then(|s| s.child_by_field_name("name")))
        }
        "initialized_identifier" | "static_final_declaration" if !h.inner => h.name(h.member(Field, Variable)),
        _ => {}
    }
}

fn sql(h: &mut Here) {
    let kind = match h.k {
        "create_table" => Table,
        "create_view" | "create_materialized_view" => View,
        "create_function" | "create_procedure" => Function,
        "create_type" => Type,
        "create_trigger" => Trigger,
        "create_index" => return h.add(Index, h.field("column")),
        "column_definition" => {
            // A column that is added later still belongs to its table.
            let table = std::iter::successors(h.n.parent(), |p| p.parent()).find(|p| p.kind() == "alter_table");
            h.of = table.and_then(called_in_sql).map(|x| text_of(x, h.text).to_string());
            return h.name(Field);
        }
        _ => return,
    };
    h.add(kind, called_in_sql(h.n))
}
/// The name of a table or the like, without its schema.
fn called_in_sql(n: Node) -> Option<Node> {
    n.named_children(&mut n.walk()).find(|x| x.kind() == "object_reference")?.child_by_field_name("name")
}

fn graphql(h: &mut Here) {
    let kind = match h.k {
        "object_type_definition" | "input_object_type_definition" => Class,
        "object_type_extension" | "input_object_type_extension" | "interface_type_extension" => Part,
        "interface_type_definition" => Interface,
        "enum_type_definition" => Enum,
        "union_type_definition" | "scalar_type_definition" => Type,
        "field_definition" => Field,
        "input_value_definition" if h.parent() == "input_fields_definition" => Field,
        "enum_value" => Variant,
        "operation_definition" | "directive_definition" => Function,
        "fragment_name" if h.parent() == "fragment_definition" => Function,
        _ => return,
    };
    h.add(kind, h.first("name"))
}

fn prisma(h: &mut Here) {
    let kind = match h.k {
        "model_declaration" => Table,
        "view_declaration" => View,
        "type_declaration" => Class,
        "enum_declaration" => Enum,
        "enumeral" => Variant,
        "column_declaration" => Field,
        _ => return,
    };
    h.add(kind, h.first("identifier"))
}

/// Markdown.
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
