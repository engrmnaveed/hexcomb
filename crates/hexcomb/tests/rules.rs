//! The rules from docs/architecture.md that a program can check.
use std::{collections::BTreeSet, process::Command};

/// The systems Hexcomb is made for.
const SYSTEMS: [&str; 4] = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc"];

/// Every package that a crate really uses on those systems, however deep, with its licence. Tools used only for tests don't count.
/// Packages for the other systems may have to be downloaded first, so this can't insist on working offline.
fn uses(name: &str) -> BTreeSet<(String, String)> {
    let args = ["tree", "--locked", "--edges", "normal,build", "--prefix", "none", "--format", "{p}|{l}", "-p", name];
    let out = Command::new(env!("CARGO")).args(args).args(SYSTEMS.map(|s| format!("--target={s}"))).output().unwrap();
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
    for c in ["hexcomb-app", "hexcomb-review", "hexcomb-git", "hexcomb-search", "hexcomb-text", "hexcomb-diff"] {
        for screen in ["ratatui", "ratatui-core", "crossterm", "gpui", "winit", "wgpu", "hexcomb-tui"] {
            assert!(!has(c, screen), "{c} must not depend on {screen}");
        }
    }
    assert!(has("hexcomb-tui", "ratatui"), "this check must be able to see dependencies");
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
    let used = uses("hexcomb");
    assert!(used.len() > 100, "this check must be able to see dependencies");
    // One choice is enough where a licence offers several, and all parts are needed where it joins them.
    let plain = |s: &str| s.replace(['(', ')'], "").trim().to_string();
    let fine = |l: &str| l.replace('/', " OR ").split(" OR ").any(|o| o.split(" AND ").all(|a| FINE.contains(&plain(a).as_str())));
    // Used unchanged, as a separate library, MPL-2.0 is fine too. Each one is listed here on purpose.
    let known = |p: &str, l: &str| l == "MPL-2.0" && ["nucleo-matcher"].contains(&p);
    let bad: Vec<_> = used.iter().filter(|(p, l)| !fine(l) && !known(p, l)).collect();
    assert!(bad.is_empty(), "look at these licences first: {bad:#?}");
}
