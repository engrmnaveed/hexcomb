//! Decides how much of what a tool says is worth showing. A mark on code that is fine is worse than no mark at all.
use crate::{Problem, Tool, Weight, is_header, watch::folders, without_packages};
use std::{fs, path::Path};

/// Whether a project has rules of its own for this very tool. Then everything counts as the tool says.
pub fn own_rules(t: Tool, root: &Path) -> bool {
    let mentions = |d: &Path| {
        let text = fs::read_to_string(d.join("pyproject.toml")).unwrap_or_default();
        text.contains("[tool.ty]") || text.contains("[tool.ty.")
    };
    match t {
        // Projects in these languages are always checked by the compiler.
        Tool::TypeScript | Tool::Go | Tool::Swift | Tool::Rust | Tool::Cpp => true,
        Tool::Python => folders(root).iter().any(|d| d.join("ty.toml").is_file() || mentions(d)),
        Tool::Php => root.join(".phpantom.toml").is_file(),
    }
}

/// Takes out what can't be known, or is only a guess. `None` means that the tool can't judge this file at all. Also says whether
/// the file's packages are missing.
pub fn judge(t: Tool, root: &Path, main: &Path, path: &str, own_rules: bool, all: Vec<Problem>) -> (Option<Vec<Problem>>, bool) {
    // A template is only half a program. What it uses comes from elsewhere.
    if path.ends_with(".blade.php") {
        return (Some(vec![]), false);
    }
    // A package for iPhones uses modules that a Mac doesn't have. What Swift says after that means nothing.
    if t == Tool::Swift && all.iter().any(|p| p.what.starts_with("No such module")) {
        return (None, true);
    }
    // The same goes for a header or module that isn't there, because the build has yet to write it. And many headers mean something
    // only after others, which clangd can't know. Then nearly everything in them looks wrong.
    if t == Tool::Cpp
        && all.iter().any(|p| p.code.ends_with("_file_not_found") || is_header(path) && p.weight == Weight::Error && !about_types(&p.code))
    {
        return (None, true);
    }
    // This file is part of no package, so the tool never looked at it.
    if t == Tool::Rust && all.iter().any(|p| p.code == "unlinked-file") {
        return (None, false);
    }
    let missing = without_packages(t, root, main, path);
    let fair = |p| match t {
        // No setting of a project makes these right.
        Tool::Rust => rust(p),
        Tool::Cpp => cpp(p),
        _ if own_rules => Some(p),
        // Go and Swift can't be built with these errors either.
        Tool::TypeScript | Tool::Go | Tool::Swift => Some(p),
        Tool::Python => python(p),
        Tool::Php => Some(php(p)),
    };
    (Some(all.into_iter().filter(|p| !missing || certain(t, &p.code)).filter_map(fair).collect()), missing)
}

/// Whether something is wrong even if the project's packages can't be seen.
fn certain(t: Tool, code: &str) -> bool {
    match t {
        // Syntax errors have numbers from 1000 to 1999.
        Tool::TypeScript => code.parse::<u32>().is_ok_and(|n| (1000..2000).contains(&n)),
        Tool::Go | Tool::Swift | Tool::Rust | Tool::Cpp => true,
        Tool::Python => !matches!(code, "import-not-found" | "unresolved-import"),
        // Without a class, everything that has to do with it looks wrong.
        Tool::Php => code == "unknown_variable" || !["unknown_", "type_", "invalid_"].iter().any(|s| code.starts_with(s)),
    }
}

/// In Laravel and Monolog, types that don't fit were wrong about twice in 1,000 lines, and the rest hardly ever.
fn php(mut p: Problem) -> Problem {
    let doubtful = ["type_", "invalid_", "requires_"].iter().any(|s| p.code.starts_with(s));
    if p.weight == Weight::Error && doubtful {
        p.weight = Weight::Warning
    }
    p
}

/// Errors that need all types to be known already, so they mean something in a header too.
fn about_types(code: &str) -> bool {
    let sure =
        ["no_member", "conver", "no_viable", "nonviable", "few_args", "many_args", "invalid_operands", "expected_semi", "redefinition"];
    sure.iter().any(|s| code.contains(s)) && !code.contains("incomplete") || code.starts_with("unused-") || code.starts_with("drv_")
}
/// clangd also has opinions, such as which headers are needed. And it doesn't know every option of other compilers.
fn cpp(p: Problem) -> Option<Problem> {
    (!["unused-includes", "missing-includes"].contains(&p.code.as_str()) && !p.code.starts_with("drv_")).then_some(p)
}

/// In the lightest form, code that macros and build scripts write is unknown. Then these are wrong, and in 84,000 lines of real code
/// nothing else was: a trait that a macro would implement, a type that depends on one, and the macro itself.
fn rust(p: Problem) -> Option<Problem> {
    (!["E0277", "E0282", "E0283", "macro-error", "unresolved-macro-call"].contains(&p.code.as_str())).then_some(p)
}

/// Most Python projects never had their types checked, or by another tool that disagrees now and then. In well-known packages,
/// guesses such as “this could be None” were wrong hundreds of times, and unknown names almost never.
fn python(mut p: Problem) -> Option<Problem> {
    let sure = [
        "invalid-syntax",
        "unresolved-reference",
        "import-not-found",
        "unresolved-import",
        "missing-module-member",
        "missing-argument",
        "unknown-argument",
        "too-many-positional-arguments",
    ];
    let guess = ["missing-union-attribute", "index-out-of-bounds", "not-iterable", "not-subscriptable", "not-callable"];
    let guess = guess.contains(&p.code.as_str()) || ["possibly-", "lost-", "incompatible-"].iter().any(|s| p.code.starts_with(s));
    if guess && p.weight != Weight::Unused {
        return None;
    }
    if p.weight == Weight::Error && !sure.contains(&p.code.as_str()) {
        p.weight = Weight::Warning
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_is_judged_with_care() {
        let d = std::env::temp_dir().join(format!("hexcomb-judge-php-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let codes = ["unknown_variable", "type_mismatch_return", "unknown_class"];
        let all = codes.map(|c| Problem { line: 0, at: 0..1, weight: Weight::Error, what: c.into(), code: c.into() }).to_vec();
        let judged = |p: &str| judge(Tool::Php, &d, &d, p, false, all.clone()).0.unwrap().iter().map(|p| p.weight).collect::<Vec<_>>();
        assert_eq!(judged("a.php"), [Weight::Error, Weight::Warning, Weight::Error]);
        assert_eq!(judged("views/a.blade.php"), []);
        fs::write(d.join("composer.json"), r#"{ "require": { "psr/log": "^3" } }"#).unwrap();
        assert_eq!(judged("a.php"), [Weight::Error], "the packages aren't there");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rust_says_nothing_about_generated_code() {
        let d = std::env::temp_dir();
        let judged = |codes: &[&str]| {
            let p = |c: &&str| Problem { line: 0, at: 0..1, weight: Weight::Error, what: String::new(), code: c.to_string() };
            let (all, _) = judge(Tool::Rust, &d, &d, "a.rs", true, codes.iter().map(p).collect());
            all.map(|a| a.into_iter().map(|p| p.code).collect::<Vec<_>>())
        };
        assert_eq!(judged(&["E0308", "E0277", "E0599", "macro-error"]).unwrap(), ["E0308", "E0599"]);
        assert_eq!(judged(&["unlinked-file"]), None);
    }

    #[test]
    fn c_and_cpp_leave_opinions_out() {
        let d = std::env::temp_dir();
        let judged = |file: &str, codes: &[&str]| {
            let p = |c: &&str| Problem { line: 0, at: 0..1, weight: Weight::Error, what: String::new(), code: c.to_string() };
            let (all, missing) = judge(Tool::Cpp, &d, &d, file, true, codes.iter().map(p).collect());
            (all.map(|a| a.into_iter().map(|p| p.code).collect::<Vec<_>>()), missing)
        };
        assert_eq!(judged("a.c", &["no_member", "unused-includes", "drv_unknown_argument"]), (Some(vec!["no_member".into()]), false));
        assert_eq!(judged("a.c", &["no_member", "pp_file_not_found"]), (None, true));
        assert_eq!(judged("a.c", &["undeclared_var_use"]).0.unwrap().len(), 1);
        assert_eq!(judged("a.h", &["no_member", "typecheck_nonviable_condition"]).0.unwrap().len(), 2);
        assert_eq!(judged("a.h", &["no_member", "undeclared_var_use"]), (None, true));
    }

    #[test]
    fn swift_says_nothing_about_what_it_cannot_see() {
        let d = std::env::temp_dir();
        let p = |what: &str| Problem { line: 0, at: 0..1, weight: Weight::Error, what: what.into(), code: "null".into() };
        let wrong = p("Cannot convert value of type 'String' to specified type 'Int'");
        assert_eq!(judge(Tool::Swift, &d, &d, "a.swift", true, vec![wrong.clone()]), (Some(vec![wrong.clone()]), false));
        assert_eq!(judge(Tool::Swift, &d, &d, "a.swift", true, vec![p("No such module 'UIKit'"), wrong]), (None, true));
    }

    #[test]
    fn guesses_are_left_out_unless_the_project_wants_them() {
        let d = std::env::temp_dir().join(format!("hexcomb-judge-{}", std::process::id()));
        fs::create_dir_all(d.join(".venv")).unwrap();
        fs::write(d.join(".venv/pyvenv.cfg"), "").unwrap();
        let codes =
            ["invalid-syntax", "unresolved-reference", "invalid-assignment", "missing-union-attribute", "incompatible-method-override"];
        let all = codes.map(|c| Problem { line: 0, at: 0..1, weight: Weight::Error, what: c.into(), code: c.into() }).to_vec();
        let judged = |own: bool| {
            let (all, missing) = judge(Tool::Python, &d, &d, "a.py", own, all.clone());
            assert!(!missing);
            all.unwrap().into_iter().map(|p| p.weight).collect::<Vec<_>>()
        };
        assert_eq!(judged(false), [Weight::Error, Weight::Error, Weight::Warning]);
        assert!(!own_rules(Tool::Python, &d));
        fs::write(d.join("pyproject.toml"), "[tool.mypy]\nstrict = true\n[tool.tyrant]\n").unwrap();
        assert!(!own_rules(Tool::Python, &d));
        fs::write(d.join("pyproject.toml"), "[tool.ty.rules]\nall = \"error\"\n").unwrap();
        assert!(own_rules(Tool::Python, &d) && own_rules(Tool::TypeScript, &d));
        assert_eq!(judged(true), [Weight::Error; 5]);
        fs::remove_dir_all(&d).unwrap();
    }
}
