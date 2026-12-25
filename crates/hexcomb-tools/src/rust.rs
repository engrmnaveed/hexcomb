//! What Rust's tool must be told so that it changes neither the project nor the user's Rust.
//!
//! Left alone, rust-analyzer has `rustup` install Rust's source code, Cargo writes a `Cargo.lock` into projects that have none, and
//! `rustup` downloads whole versions of Rust that a project asks for. None of that was agreed to.
use crate::{
    Found,
    find::{on_the_computer, said_in},
    watch::folders,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The Rust that a project uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rust {
    /// Such as 1.100.0. Versions before their release have more to it: 1.101.0-nightly.
    pub version: String,
    /// Whether its own source code is installed. Without it, the tool knows nothing about the standard library, so it finds no errors.
    pub has_source: bool,
}
impl Rust {
    /// Asks the user's Rust, in the project's folder, because a project can name the version it wants.
    pub fn of(root: &Path) -> Option<Rust> {
        let rustc = on_the_computer("rustc")?;
        let ask = |args: &[&str]| said_in(root, &rustc, args, &[("RUSTUP_AUTO_INSTALL", "0")]);
        let version = ask(&["--version"])?.strip_prefix("rustc ")?.split_whitespace().next()?.to_string();
        let home = PathBuf::from(ask(&["--print", "sysroot"])?.trim());
        Some(Rust { version, has_source: home.join("lib/rustlib/src/rust/library/std").is_dir() })
    }
    fn at_least(&self, minor: u32) -> bool {
        let mut n = self.version.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
        (n.next().unwrap_or(0), n.next().unwrap_or(0)) >= (1, minor)
    }
    /// Whether its makers keep its source code under its version. They do so for everything that was released.
    pub fn is_release(&self) -> bool {
        self.version.split('.').all(|n| n.parse::<u32>().is_ok())
    }
}

/// The user's own rust-analyzer. That of `rustup` is only a stand-in, which may or may not have a real one behind it.
pub(crate) fn analyzer() -> Option<PathBuf> {
    let p = on_the_computer("rust-analyzer")?;
    let rustup = p.with_file_name(format!("rustup{}", std::env::consts::EXE_SUFFIX));
    if !rustup.is_file() {
        return Some(p);
    }
    let real = said_in(&std::env::temp_dir(), &rustup, &["which", "rust-analyzer"], &[("RUSTUP_AUTO_INSTALL", "0")])?;
    Some(PathBuf::from(real.trim())).filter(|p| p.is_file())
}

/// Whether every part of a project has a `Cargo.lock`, right there or in a folder above.
fn is_locked(root: &Path) -> bool {
    let parts = folders(root).into_iter().filter(|d| d.join("Cargo.toml").is_file());
    parts.into_iter().all(|d| d.ancestors().take_while(|a| a.starts_with(root)).any(|a| a.join("Cargo.lock").is_file()))
}

/// Gets the tool ready for a project. `source` is where Hexcomb keeps Rust's source code, if it isn't installed, and `notes` a folder
/// of ours for this project.
pub fn prepare(f: &mut Found, root: &Path, rust: &Rust, source: Option<&Path>, notes: &Path) {
    let mut set = |k: &str, v: String| f.settings.push((k.into(), v));
    // There is no such program, so nothing can be installed.
    set("RUSTUP", notes.join("no-rustup").to_string_lossy().into_owned());
    set("RUSTUP_AUTO_INSTALL", "0".into());
    if let Some(s) = source {
        set("RUST_SRC_PATH", s.to_string_lossy().into_owned())
    }
    if rust.at_least(97) {
        // This counts only where a project has no lock file. The tool takes a copy of one that is there.
        set("CARGO_RESOLVER_LOCKFILE_PATH", notes.join("Cargo.lock").to_string_lossy().into_owned())
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    f.options = json!({
        // The lightest form: it only reads. Nothing is built, and no program of the project runs.
        "checkOnSave": false,
        "cachePriming": { "enable": false },
        "procMacro": { "enable": false },
        "cargo": { "buildScripts": { "enable": false }, "noDeps": !resolves(rust, root) },
        "diagnostics": { "experimental": { "enable": true } },
        "numThreads": threads,
    });
}
/// Whether packages from elsewhere can be looked up without a change to the project's lock file. Older versions of Cargo have no way
/// to keep it in another place.
pub fn resolves(rust: &Rust, root: &Path) -> bool {
    rust.at_least(97) || rust.at_least(82) && is_locked(root)
}
/// Whether the tool was started without the packages from elsewhere.
pub(crate) fn is_alone(options: &Value) -> bool {
    options["cargo"]["noDeps"] == true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Whose;
    use std::fs;

    fn rust(v: &str) -> Rust {
        Rust { version: v.into(), has_source: true }
    }

    #[test]
    fn versions_are_understood() {
        assert!(rust("1.100.0").at_least(97) && !rust("1.96.1").at_least(97) && rust("2.0.0").at_least(97));
        assert!(rust("1.100.0").is_release() && !rust("1.101.0-nightly").is_release() && !rust("1.101.0-beta.2").is_release());
        assert!(rust("1.101.0-nightly").at_least(97));
    }

    #[test]
    fn a_project_never_gets_a_lock_file() {
        let d = std::env::temp_dir().join(format!("hexcomb-rust-{}", std::process::id()));
        fs::create_dir_all(d.join("api")).unwrap();
        fs::write(d.join("api/Cargo.toml"), "").unwrap();
        let start = |v: &str| {
            let mut f = Found {
                program: "x".into(),
                version: String::new(),
                whose: Whose::Computer,
                settings: vec![],
                args: vec![],
                options: Value::Null,
            };
            prepare(&mut f, &d, &rust(v), None, Path::new("/notes"));
            let lock = f.settings.iter().any(|s| s.0 == "CARGO_RESOLVER_LOCKFILE_PATH");
            assert!(f.settings.iter().any(|s| s.0 == "RUSTUP"));
            (lock, is_alone(&f.options))
        };
        assert_eq!([start("1.100.0"), start("1.90.0"), start("1.80.0")], [(true, false), (false, true), (false, true)]);
        fs::write(d.join("Cargo.lock"), "").unwrap();
        assert_eq!([start("1.100.0"), start("1.90.0"), start("1.80.0")], [(true, false), (false, false), (false, true)]);
        fs::remove_dir_all(&d).unwrap();
    }
}
