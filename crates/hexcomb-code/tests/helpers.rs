//! How Hexcomb treats helper programs that misbehave. Small shell scripts take their place here.
#![cfg(unix)]
use hexcomb_code::Grammars;
use hexcomb_text::{Language, Pack};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Instant};

struct Shed(PathBuf);
impl Drop for Shed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// A folder with a script in the place of the Kotlin grammar. It notes every start.
fn shed(name: &str, script: &str) -> (Shed, Grammars) {
    let d = std::env::temp_dir().join(format!("hexcomb-helpers-{name}-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let g = Grammars::new(Some(d.clone()));
    let p = g.program(Pack::Kotlin).unwrap();
    fs::write(&p, format!("#!/bin/sh\necho x >>starts\n{script}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    (Shed(d), g)
}
fn starts(s: &Shed) -> usize {
    fs::read_to_string(s.0.join("starts")).map_or(0, |t| t.lines().count())
}

#[test]
fn a_helper_that_crashes_is_left_alone_after_a_while() {
    let (s, g) = shed("crash", "exit 1");
    for _ in 0..10 {
        assert!(g.colour("val a = 1", Language::Kotlin).is_none());
    }
    assert_eq!(starts(&s), 3, "it gets three chances");
}

#[test]
fn a_helper_that_went_to_rest_is_started_again() {
    // It answers one question with “nothing”, and then ends as if nobody had asked for a while.
    let (s, g) = shed("rest", "head -c 4 >/dev/null; printf '\\004\\000\\000\\000null'; exit 0");
    for _ in 0..5 {
        assert!(g.colour("val a = 1", Language::Kotlin).is_none());
    }
    assert!(starts(&s) >= 5, "it isn't taken for a crash, but only {} starts", starts(&s));
}

#[test]
fn a_helper_can_start_right_after_it_was_saved() {
    let (s, g) = shed("busy", "head -c 4 >/dev/null; printf '\\004\\000\\000\\000null'; exit 0");
    let still_open = fs::OpenOptions::new().append(true).open(g.program(Pack::Kotlin).unwrap()).unwrap();
    std::thread::scope(|t| {
        t.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(still_open)
        });
        assert!(g.colour("val a = 1", Language::Kotlin).is_none());
    });
    assert_eq!(starts(&s), 1, "Linux refuses at first");
}

#[test]
fn nonsense_does_no_harm() {
    for (name, script) in [
        // A length that can't be true, an answer that stops in the middle, and one that isn't an answer.
        ("long", "printf '\\377\\377\\377\\377'; cat >/dev/null"),
        ("short", "printf '\\100\\000\\000\\000{'; exit 0"),
        ("other", "printf '\\002\\000\\000\\000{}'; cat >/dev/null"),
    ] {
        let (_s, g) = shed(name, script);
        let t = Instant::now();
        assert!(g.read("val a = 1", Language::Kotlin).is_none(), "{name}");
        assert!(g.mistakes("val a = 1", Language::Kotlin).is_none(), "{name}: nobody knows, and that is not the same as none");
        assert!(t.elapsed().as_secs() < 20, "{name} must not make anyone wait");
    }
}

#[test]
fn what_is_part_of_hexcomb_needs_no_helper() {
    let (s, g) = shed("own", "exit 1");
    assert!(g.knows(Language::Rust) && g.knows(Language::Kotlin) && !g.knows(Language::Scala));
    assert!(g.colour("fn a() {}", Language::Rust).is_some());
    assert!(g.colour("object A", Language::Scala).is_none());
    assert_eq!(starts(&s), 0);
}
