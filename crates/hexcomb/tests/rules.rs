//! The rules from docs/architecture/crates.md that a program can check.
use std::{collections::BTreeSet, process::Command};

/// The systems Hexcomb is made for.
const SYSTEMS: [&str; 4] = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc"];

/// Every package that a crate really uses on those systems, however deep, with its licence. Tools used only for tests don't count.
/// Packages for the other systems may have to be downloaded first, so this can't insist on working offline.
fn uses(name: &str) -> BTreeSet<(String, String)> {
    // Grammars are chosen with features, and all of them count.
    let all: &[&str] = if name == "hexcomb-grammar" { &["--all-features"] } else { &[] };
    let args = ["tree", "--locked", "--edges", "normal,build", "--prefix", "none", "--format", "{p}|{l}", "-p", name];
    let out = Command::new(env!("CARGO")).args(args).args(all).args(SYSTEMS.map(|s| format!("--target={s}"))).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let all = String::from_utf8_lossy(&out.stdout).into_owned();
    all.lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(p, l)| (p.split(' ').next().unwrap().to_string(), l.trim_end_matches(" (*)").to_string()))
        .collect()
}

#[test]
fn nothing_below_the_interface_knows_about_a_screen() {
    let has = |c: &str, what: &str| uses(c).iter().any(|p| p.0 == what);
    for c in [
        "hexcomb-app",
        "hexcomb-tools",
        "hexcomb-code",
        "hexcomb-review",
        "hexcomb-git",
        "hexcomb-search",
        "hexcomb-tables",
        "hexcomb-text",
        "hexcomb-diff",
        "hexcomb-reader",
    ] {
        for screen in ["ratatui", "ratatui-core", "crossterm", "gpui", "winit", "wgpu", "hexcomb-tui"] {
            assert!(!has(c, screen), "{c} must not depend on {screen}");
        }
    }
    assert!(has("hexcomb-tui", "ratatui"), "this check must be able to see dependencies");
}

/// Once, a test reached the settings of whoever ran it. So there is one place that starts Hexcomb and Git for tests, with nothing of
/// the user's in reach.
#[test]
fn tests_start_hexcomb_and_git_only_through_the_desk() {
    fn all(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for p in std::fs::read_dir(d).into_iter().flatten().map(|e| e.unwrap().path()) {
            if p.is_dir() {
                all(&p, out)
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p)
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = vec![];
    std::fs::read_dir(crates).unwrap().for_each(|c| all(&c.unwrap().path().join("tests"), &mut files));
    let words = ["App::new(", "Command::new(\"git\")", "Places::here("];
    let count = |p: &std::path::Path| {
        let text = std::fs::read_to_string(p).unwrap();
        words.iter().filter(|w| text.contains(**w)).count()
    };
    let (desk, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| p.ends_with("tests/desk/mod.rs"));
    assert_eq!((desk.len(), count(&desk[0])), (1, 2), "this check must be able to see it");
    // This file has the words itself.
    let bad: Vec<_> = others.iter().filter(|p| !p.ends_with("tests/rules.rs") && count(p) > 0).collect();
    assert!(others.len() > 8 && bad.is_empty(), "use what crates/hexcomb-tui/tests/desk/mod.rs offers: {bad:?}");
}

#[test]
fn every_dependency_has_a_licence_we_can_ship() {
    const FINE: [&str; 11] = [
        "MIT",
        "MIT-0",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "Unlicense",
        "Unicode-3.0",
        "CC0-1.0",
    ];
    let mut used = uses("hexcomb");
    assert!(used.len() > 100, "this check must be able to see dependencies");
    used.extend(uses("hexcomb-grammar"));
    assert!(used.iter().any(|p| p.0 == "tree-sitter-kotlin-sg"), "the grammars that are downloaded count too");
    used.extend(uses("hexcomb-reader"));
    assert!(used.iter().any(|p| p.0 == "libsqlite3-sys"), "and so does the reader");
    // One choice is enough where a licence offers several, and all parts are needed where it joins them.
    let plain = |s: &str| s.replace(['(', ')'], "").trim().to_string();
    let fine = |l: &str| l.replace('/', " OR ").split(" OR ").any(|o| o.split(" AND ").all(|a| FINE.contains(&plain(a).as_str())));
    // Used unchanged, as a separate library, MPL-2.0 is fine too. Each one is listed here on purpose.
    let known = |p: &str, l: &str| l == "MPL-2.0" && ["nucleo-matcher"].contains(&p);
    let bad: Vec<_> = used.iter().filter(|(p, l)| !fine(l) && !known(p, l)).collect();
    assert!(bad.is_empty(), "look at these licences first: {bad:#?}");
}

#[test]
fn every_crate_is_published_after_those_it_needs() {
    let top = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let script = std::fs::read_to_string(top.join("scripts/publish-crates.sh")).unwrap();
    let list = script.lines().find_map(|l| l.strip_prefix("for name in ")).unwrap().trim_end_matches("; do");
    let order: Vec<String> = list.split(' ').map(|n| if n == "''" { "hexcomb".into() } else { format!("hexcomb-{n}") }).collect();
    let mut all: Vec<String> =
        std::fs::read_dir(top.join("crates")).unwrap().map(|d| d.unwrap().file_name().into_string().unwrap()).collect();
    // The grammars that Hexcomb downloads are published in another way.
    all.retain(|c| !std::fs::read_to_string(top.join("crates").join(c).join("Cargo.toml")).unwrap().contains("\npublish = false"));
    let mut listed = order.clone();
    all.sort();
    listed.sort();
    assert_eq!(all, listed, "scripts/publish-crates.sh must name every crate");
    for (i, name) in order.iter().enumerate() {
        let folder = top.join("crates").join(name);
        assert!(folder.join("LICENSE").exists(), "{name} needs the licence too: ln -s ../../LICENSE crates/{name}/LICENSE");
        let manifest = std::fs::read_to_string(folder.join("Cargo.toml")).unwrap();
        let needs = manifest.split("[dev-dependencies]").next().unwrap();
        for need in needs.lines().filter_map(|l| l.split_once(" = {")).map(|l| l.0).filter(|n| n.starts_with("hexcomb")) {
            assert!(order[..i].iter().any(|o| o == need), "{need} must be published before {name}");
        }
    }
}
