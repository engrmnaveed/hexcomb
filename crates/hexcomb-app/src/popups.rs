//! Things that open over the windows: text fields, lists to pick from, search in files, and questions.
use crate::{
    FileAct, FileStep, Pane, Stop,
    connect::Host,
    jobs::Act,
    keys::{Key, Press},
    menu::{self, Item},
};
use hexcomb_git::{Filter, Id};
use hexcomb_review::Comment;
use hexcomb_search::{Hit, Query, Total};
use hexcomb_text::{Buffer, Move};
use std::collections::HashSet;

/// An open menu starts with nothing highlighted, so Left and Right move freely between menus.
pub const NONE: usize = usize::MAX;

/// Which menu is open: one from the top bar, or the actions for a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Root {
    Bar(usize),
    Here(Pane, menu::Shows),
}
impl Root {
    pub fn items(self) -> &'static [Item] {
        match self {
            Root::Bar(i) => menu::MENUS[i].1,
            Root::Here(p, shows) => menu::here(p, shows),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picking {
    File,
    Action,
    Recent,
    Branch,
    BranchFilter,
    /// What the open file contains.
    Structure,
    /// One of the names on a line of a comparison.
    Name,
}

pub enum Mode {
    Work,
    Nav {
        at: Pane,
    },
    Menu {
        root: Root,
        path: Vec<usize>,
    },
    Pick {
        what: Picking,
        field: Field,
        sel: usize,
        hits: Vec<usize>,
    },
    Find,
    /// The places a name leads to.
    Leads,
    /// What goes on in the background.
    Tasks {
        sel: usize,
    },
    /// The languages' own tools, to turn them on and off.
    Tools {
        sel: usize,
    },
    Help {
        top: usize,
    },
    /// One row of a table with everything in it.
    Record {
        top: usize,
    },
}

/// Moves and edits that work the same wherever text is typed. Returns false if the key means something else.
pub fn edit(b: &mut Buffer, p: Press, lines: bool, page: usize, mac: bool) -> bool {
    if p.ctrl && !p.alt && matches!(p.key, Key::Char('a' | 'A')) {
        b.select_all();
        return true;
    }
    let jump = p.ctrl || (p.alt && mac);
    let m = match p.key {
        Key::Left if jump => Move::WordLeft,
        Key::Right if jump => Move::WordRight,
        // Mac terminals send these for Option with an arrow.
        Key::Char('b') if p.alt && !p.ctrl => Move::WordLeft,
        Key::Char('f') if p.alt && !p.ctrl => Move::WordRight,
        Key::Left if !p.alt => Move::Left,
        Key::Right if !p.alt => Move::Right,
        Key::Up if lines && p.plain() => Move::Up(1),
        Key::Down if lines && p.plain() => Move::Down(1),
        Key::PageUp if lines && p.plain() => Move::Up(page),
        Key::PageDown if lines && p.plain() => Move::Down(page),
        Key::Home if p.ctrl => Move::Top,
        Key::End if p.ctrl => Move::Bottom,
        Key::Home => Move::LineStart,
        Key::End => Move::LineEnd,
        Key::Backspace => {
            if p.ctrl || p.alt {
                b.erase(Move::WordLeft)
            } else {
                b.backspace()
            }
            return true;
        }
        Key::Char('h') if p.ctrl => {
            b.erase(Move::WordLeft);
            return true;
        }
        Key::Delete => {
            if p.ctrl {
                b.erase(Move::WordRight)
            } else {
                b.delete()
            }
            return true;
        }
        Key::Enter if lines && p.plain() => {
            b.new_line();
            return true;
        }
        // In every terminal this makes a new line, even where Enter means something else.
        Key::Char('j') if lines && p.ctrl => {
            b.new_line();
            return true;
        }
        Key::Char(c) if p.plain() => {
            b.type_char(c);
            return true;
        }
        _ => return false,
    };
    b.go(m, p.shift);
    true
}

/// A place to type, of one line or several.
pub struct Field {
    pub text: Buffer,
    pub lines: bool,
    /// Code needs more room, and Enter for its own lines.
    pub code: bool,
}
impl Default for Field {
    fn default() -> Self {
        Field::new("")
    }
}
impl Field {
    pub fn new(start: &str) -> Self {
        let mut text = Buffer::new(start);
        if start.is_empty() {
            text.go(Move::Bottom, false)
        } else {
            text.select_all()
        }
        Field { text, lines: false, code: false }
    }
    pub fn lines(start: &str) -> Self {
        let mut text = Buffer::new(start);
        text.go(Move::Bottom, false);
        Field { text, lines: true, code: false }
    }
    pub fn code(start: &str) -> Self {
        Field { text: Buffer::new(start), lines: true, code: true }
    }
    pub fn value(&self) -> String {
        self.text.plain()
    }
    pub fn press(&mut self, p: Press, mac: bool) -> bool {
        edit(&mut self.text, p, self.lines, 5, mac)
    }
    pub fn paste(&mut self, s: &str) {
        if self.lines {
            self.text.insert(s)
        } else {
            self.text.insert(s.trim_end_matches(['\n', '\r']).split(['\n', '\r']).next().unwrap_or(""))
        }
    }
}

/// Search in files. It stays as it was when closed and opened again.
pub struct Finder {
    pub field: Field,
    pub query: Query,
    pub hits: Vec<Hit>,
    pub sel: usize,
    pub run: u64,
    pub busy: bool,
    pub total: Total,
    pub problem: Option<String>,
    /// What to put in the place of what was found, if that is what the user is here for.
    pub replacing: bool,
    pub with: Field,
    pub stop: Stop,
    /// Lines that stay as they are.
    pub off: HashSet<(String, u32)>,
    /// Only this tab is searched, as it is on screen.
    pub(crate) here: Option<u64>,
    /// The user has changed files since this was found.
    pub(crate) old: bool,
}
impl Default for Finder {
    fn default() -> Self {
        Finder {
            field: Field::new(""),
            query: Query::default(),
            hits: vec![],
            sel: 0,
            run: 0,
            busy: false,
            total: Total::default(),
            problem: None,
            replacing: false,
            with: Field::new(""),
            stop: Stop::What,
            off: HashSet::new(),
            old: false,
            here: None,
        }
    }
}

/// What a button does.
#[derive(Clone, Debug)]
pub enum Then {
    Close,
    Quit,
    /// The commit message could not be kept.
    QuitWithoutDraft,
    SaveAllAndQuit,
    Do(Act),
    Trust(bool),
    CloseTab {
        id: u64,
        save: bool,
    },
    SaveAnyway(u64),
    LoadAgain(u64),
    SaveMerge(u64),
    OwnPart {
        tab: u64,
        chunk: usize,
    },
    Comment(Comment),
    ClearComments(String),
    MarkAll(String),
    GoToLine,
    FindText,
    Filter(Filter),
    FilterText,
    FilterUser,
    FilterPath,
    NewBranch(Id),
    /// Makes a file or a folder with the name that was typed.
    Make {
        folder: String,
        dir: bool,
    },
    Rename(String),
    Files(FileAct),
    /// Goes on without this step, so that the ones before it can be taken back.
    Forget(FileStep),
    /// Replaces what is chosen in the search, or saves these tabs first and searches again.
    Replace,
    SaveFirst(Vec<u64>),
    /// Goes from the question what to find to the one what to put there.
    ReplaceText,
    /// Adds the plugin to one program, or to all that were asked about.
    Connect(Option<Host>),
}

/// A question, with an optional field and buttons.
pub struct Dialog {
    pub title: String,
    pub body: Vec<String>,
    pub field: Option<Field>,
    pub buttons: Vec<(String, Then)>,
    pub at: usize,
    pub in_field: bool,
}
impl Dialog {
    pub fn new(title: impl Into<String>, body: impl Into<String>, buttons: Vec<(&str, Then)>) -> Self {
        let body: String = body.into();
        Dialog {
            title: title.into(),
            body: body.lines().map(hexcomb_text::clean).collect(),
            field: None,
            buttons: buttons.into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
            at: 0,
            in_field: false,
        }
    }
    pub fn field(mut self, f: Field) -> Self {
        self.field = Some(f);
        self.in_field = true;
        self
    }
    /// Starts on the button that changes nothing, for questions where a quick Enter would be costly.
    pub fn careful(mut self) -> Self {
        self.at = self.buttons.len() - 1;
        self
    }
}
