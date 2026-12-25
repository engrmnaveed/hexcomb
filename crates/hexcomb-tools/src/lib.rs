//! The languages' own tools. They know more about code than its names: types, everything that is wrong, and the one right
//! definition.
//!
//! Each tool is a program that Hexcomb starts only after the user has said yes. It is asked through pipes, in the language that
//! all such tools share (the Language Server Protocol). Hexcomb asks and waits for the answer. It never lets a tool change files.
mod client;
mod find;
mod judge;
mod memory;
mod settings;
mod watch;

pub use client::{Change, Client, Problem, Spot, Weight};
pub use find::{Found, Whose, find, without_packages};
pub use judge::{judge, own_rules};
pub use memory::{memory_of, of_this_computer};
pub use settings::{is_settings, old_settings};
pub use watch::Watch;

use hexcomb_text::Language;

/// Languages with a tool that Hexcomb can offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tool {
    TypeScript,
    Python,
    Php,
}
impl Tool {
    pub const ALL: [Tool; 3] = [Tool::TypeScript, Tool::Python, Tool::Php];
    pub fn of(l: Language) -> Option<Tool> {
        match l {
            Language::TypeScript | Language::Tsx | Language::JavaScript => Some(Tool::TypeScript),
            Language::Python => Some(Tool::Python),
            Language::Php => Some(Tool::Php),
            _ => None,
        }
    }
    /// Its name in files and in the list of downloads.
    pub fn id(self) -> &'static str {
        match self {
            Tool::TypeScript => "typescript",
            Tool::Python => "python",
            Tool::Php => "php",
        }
    }
    /// The language it is for.
    pub fn name(self) -> &'static str {
        match self {
            Tool::TypeScript => "TypeScript",
            Tool::Python => "Python",
            Tool::Php => "PHP",
        }
    }
    /// What the program itself is called, and who makes it.
    pub fn made(self) -> (&'static str, &'static str) {
        match self {
            Tool::TypeScript => ("TypeScript", "Microsoft"),
            Tool::Python => ("ty", "Astral"),
            Tool::Php => ("PHPantom", "its open-source community"),
        }
    }
    /// How much memory it took in our measurements, in megabytes, from a small to a large project.
    pub fn memory(self) -> (u32, u32) {
        match self {
            Tool::TypeScript => (160, 390),
            Tool::Python => (200, 280),
            Tool::Php => (40, 500),
        }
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
        }
    }
    pub(crate) fn args(self) -> &'static [&'static str] {
        match self {
            Tool::TypeScript => &["--lsp", "--stdio"],
            Tool::Python => &["server"],
            Tool::Php => &["--stdio"],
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
        Language::Json => "jsonc",
        _ => "plaintext",
    }
}
