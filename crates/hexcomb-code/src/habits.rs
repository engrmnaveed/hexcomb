//! What sets the languages apart, as far as that fits in a few words. A new language needs an entry here, and the compiler asks for it.
//!
//! What needs the grammar's own words for things is where it is used: what a file contains in `items`, what it brings in in `imports`,
//! which names are declared where in `names`, and what can stand before a definition in `search`.
use hexcomb_text::Language;

#[derive(Clone, Copy)]
pub(crate) struct Habits {
    /// Names lead somewhere. Data and prose have only an outline or errors.
    pub code: bool,
    /// Languages of one family use each other's names.
    pub family: Option<Family>,
    /// How far the grammar can be trusted to know what is wrong.
    pub trust: Trust,
    /// Code can use the members of its own type without saying so, as in `grow()` instead of `this.grow()`.
    pub bare_members: bool,
    /// `->` leads to a member. Elsewhere, it stands before a result.
    pub arrows: bool,
    /// Nothing declares a variable. It begins where it is first used.
    pub first_use: bool,
    /// What is brought in can be a file of its own, as in `use crate::tree`.
    pub files_are_names: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Family {
    Script,
    C,
    Java,
}

/// Measured on tens of thousands of files that are known to work.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Trust {
    /// Reports less than 1 in 100 of them.
    Full,
    /// Knows too little of the language, but a forgotten bracket is still a forgotten bracket.
    Brackets,
    /// Macros and templates make correct files look wrong. And one grammar for all dialects of SQL can't know what is right in any of them.
    Nothing,
}

pub(crate) fn habits(l: Language) -> Habits {
    use Language::*;
    let trust =
        |trust| Habits { code: true, family: None, trust, bare_members: false, arrows: false, first_use: false, files_are_names: false };
    let (full, brackets, nothing) = (trust(Trust::Full), trust(Trust::Brackets), trust(Trust::Nothing));
    match l {
        Rust | Python => Habits { files_are_names: true, ..full },
        JavaScript | TypeScript | Tsx => Habits { family: Some(Family::Script), ..full },
        Go => full,
        Java => Habits { family: Some(Family::Java), bare_members: true, files_are_names: true, ..full },
        C => Habits { family: Some(Family::C), arrows: true, ..nothing },
        Cpp => Habits { family: Some(Family::C), arrows: true, bare_members: true, ..nothing },
        Swift | CSharp | Ruby | Dart => Habits { bare_members: true, ..brackets },
        Php => Habits { arrows: true, first_use: true, ..full },
        Shell => Habits { first_use: true, ..full },
        Kotlin => Habits { family: Some(Family::Java), bare_members: true, files_are_names: true, ..brackets },
        Scala => Habits { family: Some(Family::Java), bare_members: true, ..brackets },
        Sql => nothing,
        GraphQl | Prisma => brackets,
        Json | Toml | Yaml => Habits { code: false, ..full },
        Css => Habits { code: false, ..brackets },
        Html | Markdown | Cypher => Habits { code: false, ..nothing },
    }
}
