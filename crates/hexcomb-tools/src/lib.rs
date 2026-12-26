//! The languages' own tools. They know more about code than its names: types, everything that is wrong, and the one right
//! definition.
//!
//! Each tool is a program that Hexcomb starts only after the user has said yes. It is asked through pipes, in the language that
//! all such tools share (the Language Server Protocol). Hexcomb asks and waits for the answer. It never lets a tool change files.
mod client;
mod cpp;
mod find;
mod judge;
mod memory;
mod rust;
mod settings;
mod watch;

pub use client::{Change, Client, Problem, Spot, Weight};
pub use cpp::{build_lists, gather, is_header};
pub use find::{Found, Whose, find, go, is_covered, on_the_computer, without_packages};
pub use judge::{judge, own_rules};
pub use memory::{memory_of, of_this_computer};
pub use rust::{Rust, prepare, resolves};
pub use settings::{is_settings, old_settings};
pub use watch::Watch;

use hexcomb_text::Language;

/// Languages with a tool that Hexcomb can offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tool {
    TypeScript,
    Python,
    Php,
    Go,
    Swift,
    Rust,
    /// For C as well.
    Cpp,
}
impl Tool {
    pub const ALL: [Tool; 7] = [Tool::TypeScript, Tool::Python, Tool::Php, Tool::Go, Tool::Swift, Tool::Rust, Tool::Cpp];
    pub fn of(l: Language) -> Option<Tool> {
        match l {
            Language::TypeScript | Language::Tsx | Language::JavaScript => Some(Tool::TypeScript),
            Language::Python => Some(Tool::Python),
            Language::Php => Some(Tool::Php),
            Language::Go => Some(Tool::Go),
            Language::Swift => Some(Tool::Swift),
            Language::Rust => Some(Tool::Rust),
            Language::C | Language::Cpp => Some(Tool::Cpp),
            _ => None,
        }
    }
    /// Its name in files and in the list of downloads.
    pub fn id(self) -> &'static str {
        match self {
            Tool::TypeScript => "typescript",
            Tool::Python => "python",
            Tool::Php => "php",
            Tool::Go => "go",
            Tool::Swift => "swift",
            Tool::Rust => "rust",
            Tool::Cpp => "cpp",
        }
    }
    /// The language it is for.
    pub fn name(self) -> &'static str {
        match self {
            Tool::TypeScript => "TypeScript",
            Tool::Python => "Python",
            Tool::Php => "PHP",
            Tool::Go => "Go",
            Tool::Swift => "Swift",
            Tool::Rust => "Rust",
            Tool::Cpp => "C/C++",
        }
    }
    /// What the program itself is called, and who makes it.
    pub fn made(self) -> (&'static str, &'static str) {
        match self {
            Tool::TypeScript => ("TypeScript", "Microsoft"),
            Tool::Python => ("ty", "Astral"),
            Tool::Php => ("PHPantom", "its open-source community"),
            Tool::Go => ("gopls", "the Go team"),
            Tool::Swift => ("sourcekit-lsp", "Apple"),
            Tool::Rust => ("rust-analyzer", "the Rust project"),
            Tool::Cpp => ("clangd", "the LLVM project"),
        }
    }
    /// How much memory it took in our measurements, in megabytes, from a small to a large project.
    pub fn memory(self) -> (u32, u32) {
        match self {
            Tool::TypeScript => (160, 390),
            Tool::Python => (200, 280),
            Tool::Php => (40, 500),
            Tool::Go => (200, 1200),
            Tool::Swift => (40, 340),
            Tool::Rust => (620, 1900),
            Tool::Cpp => (200, 1100),
        }
    }
    /// What it does beyond reading the project, which people should know before they say yes.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Tool::Go => Some("Like Go itself, it downloads modules that the project needs and that aren't here yet."),
            Tool::Swift => Some(
                "It builds the package, in a folder outside the project, and downloads what the package needs. The first time can take minutes.",
            ),
            Tool::Rust => Some(
                "It only reads and builds nothing, so it doesn't know code that macros of other packages write. Like Cargo, it downloads the packages that the project needs.",
            ),
            _ => None,
        }
    }
    /// The file that a project must have for the tool to understand it.
    pub fn needs(self) -> Option<&'static str> {
        match self {
            Tool::Go => Some("go.mod"),
            Tool::Swift => Some("Package.swift"),
            Tool::Rust => Some("Cargo.toml"),
            _ => None,
        }
    }
    /// Whether it says when it is reading the project. Until it is done, it doesn't know every place where a name is used.
    pub(crate) fn tells_progress(self) -> bool {
        matches!(self, Tool::Go | Tool::Swift | Tool::Cpp)
    }
    /// Where the program is in what its makers publish.
    pub fn inside(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Tool::TypeScript, false) => "package/lib/tsc",
            (Tool::TypeScript, true) => "package/lib/tsc.exe",
            (Tool::Python, false) => "ty",
            (Tool::Python, true) => "ty.exe",
            (Tool::Php, false) => "phpantom_lsp",
            (Tool::Php, true) => "phpantom_lsp.exe",
            (Tool::Go, false) => "gopls",
            (Tool::Go, true) => "gopls.exe",
            // This one is never downloaded. It comes with Swift.
            (Tool::Swift, _) => "sourcekit-lsp",
            (Tool::Rust, false) => "rust-analyzer",
            (Tool::Rust, true) => "rust-analyzer.exe",
            (Tool::Cpp, false) => "bin/clangd",
            (Tool::Cpp, true) => "bin/clangd.exe",
        }
    }
    pub(crate) fn args(self) -> &'static [&'static str] {
        match self {
            Tool::TypeScript => &["--lsp", "--stdio"],
            Tool::Python => &["server"],
            Tool::Php => &["--stdio"],
            Tool::Go | Tool::Swift | Tool::Rust => &[],
            // Its own opinions about style are left out, and it lists every usage.
            Tool::Cpp => &["--background-index", "--clang-tidy=0", "--header-insertion=never", "--limit-references=0", "--log=error"],
        }
    }
}

/// What tools call a language.
fn id_of(l: Language) -> &'static str {
    match l {
        Language::TypeScript => "typescript",
        Language::Tsx => "typescriptreact",
        Language::JavaScript => "javascript",
        Language::Python => "python",
        Language::Php => "php",
        Language::Go => "go",
        Language::Swift => "swift",
        Language::Rust => "rust",
        Language::C => "c",
        Language::Cpp => "cpp",
        Language::Json => "jsonc",
        _ => "plaintext",
    }
}
