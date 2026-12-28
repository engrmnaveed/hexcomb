//! Every action, its name, and the keys that run it. Most have more than one key, because no single key is free everywhere.
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Insert,
    PageUp,
    PageDown,
    Home,
    End,
    F(u8),
    Char(char),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Press {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl From<Key> for Press {
    fn from(key: Key) -> Self {
        Press { key, ctrl: false, alt: false, shift: false }
    }
}

impl Press {
    /// Reads a key such as `Ctrl+Shift+F`, as written in the keymap.
    pub fn parse(s: &str) -> Option<Press> {
        let mut p = Press::from(Key::Esc);
        let mut rest = s.trim();
        loop {
            let low = rest.to_lowercase();
            if let Some(n) = ["ctrl+", "cmd+"].iter().find(|m| low.starts_with(**m)) {
                p.ctrl = true;
                rest = &rest[n.len()..];
            } else if low.starts_with("alt+") || low.starts_with("option+") {
                p.alt = true;
                rest = rest.split_once('+')?.1;
            } else if low.starts_with("shift+") {
                p.shift = true;
                rest = &rest[6..];
            } else {
                break;
            }
        }
        let low = rest.to_lowercase();
        p.key = match low.as_str() {
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "enter" => Key::Enter,
            "esc" => Key::Esc,
            "tab" => Key::Tab,
            "space" => Key::Char(' '),
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "insert" => Key::Insert,
            "page up" => Key::PageUp,
            "page down" => Key::PageDown,
            "home" => Key::Home,
            "end" => Key::End,
            f if f.len() > 1 && f.starts_with('f') => Key::F(f[1..].parse().ok().filter(|n| (1..=24).contains(n))?),
            c if c.chars().count() == 1 => Key::Char(c.chars().next()?),
            _ => return None,
        };
        Some(p)
    }
    pub fn plain(self) -> bool {
        !self.ctrl && !self.alt
    }
}

/// What the terminal around Hexcomb can deliver.
#[derive(Clone, Debug, Default)]
pub struct Terminal {
    /// It tells every key combination apart (the kitty keyboard protocol).
    pub every_key: bool,
    pub mac: bool,
    /// It passes the Command key of a Mac on, except for the keys it uses itself. Most keep all of them.
    pub command: bool,
    /// Hexcomb runs inside zellij, which keeps some Ctrl keys for itself.
    pub zellij: bool,
    /// The same for tmux, which starts its own commands with Ctrl+B.
    pub tmux: bool,
    pub windows_terminal: bool,
}

impl Terminal {
    /// Whether a key can be expected to arrive as itself. Only such keys are shown on screen.
    pub fn passes(&self, p: Press) -> bool {
        if self.zellij && p.ctrl && !p.alt && !p.shift && matches!(p.key, Key::Char('b' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' | 's' | 't')) {
            return false;
        }
        if self.tmux && p.ctrl && !p.alt && !p.shift && p.key == Key::Char('b') {
            return false;
        }
        // Windows Terminal keeps these for its own tabs, panes and clipboard.
        if self.windows_terminal
            && match p.key {
                Key::Enter | Key::Char(' ') => p.alt,
                Key::Up | Key::Down | Key::Left | Key::Right => p.alt || p.ctrl && p.shift,
                Key::PageUp | Key::PageDown | Key::Home | Key::End => p.ctrl && p.shift,
                Key::Tab => p.ctrl,
                Key::Insert => p.ctrl || p.shift,
                Key::F(n) => n == 11 || n == 4 && p.alt,
                Key::Char(c) if p.ctrl && p.shift => {
                    matches!(c, 'a' | 'c' | 'd' | 'f' | 'k' | 'm' | 'n' | 'p' | 't' | 'v' | 'w' | '1'..='9')
                }
                Key::Char(c) if p.ctrl && p.alt => c.is_ascii_digit(),
                Key::Char(c) => p.ctrl && matches!(c, ',' | '0' | '+' | '-'),
                _ => false,
            }
        {
            return false;
        }
        // On a Mac, Option types special characters unless the user has changed that.
        if self.mac && p.alt {
            return false;
        }
        if self.every_key {
            return true;
        }
        match p.key {
            // Older terminals send Enter for Ctrl+M, Tab for Ctrl+I, and drop Shift from Ctrl combinations.
            Key::Char(c) if p.ctrl => {
                !p.shift && (matches!(c, ' ' | '/' | '\\' | ']') || c.is_ascii_lowercase() && !matches!(c, 'i' | 'm' | 'j' | 'h'))
            }
            Key::Enter | Key::Backspace | Key::Esc => !p.ctrl && !p.shift,
            Key::Tab => !p.ctrl && !p.alt,
            _ => true,
        }
    }
}

/// Whether macOS, Ghostty or kitty uses this key itself when it is pressed with Command instead of Ctrl, as they come.
fn kept_with_command(p: Press) -> bool {
    match p.key {
        Key::Char(c) if p.shift => "adfgimpqtvwz[]/345".contains(c),
        Key::Char(c) => "acdefghjklmnqrtvwz,+-=[]` 0123456789".contains(c),
        Key::F(n) => !matches!(n, 4 | 12),
        _ => true,
    }
}

/// Where a key applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Scope {
    /// Wherever the user is, even in a menu.
    Always,
    /// In any window.
    Work,
    /// While editing text.
    Text,
    /// While looking at differences.
    Diff,
    /// While resolving conflicts.
    Merge,
    /// In the list of commits.
    Log,
    /// Among the files of the project.
    Tree,
}

macro_rules! commands {
    ($($cmd:ident $name:literal $scope:ident [$($key:literal)*])*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum Cmd { $($cmd),* }
        impl Cmd {
            pub const ALL: &'static [Cmd] = &[$(Cmd::$cmd),*];
            pub fn name(self) -> &'static str { match self { $(Cmd::$cmd => $name),* } }
            pub fn scope(self) -> Scope { match self { $(Cmd::$cmd => Scope::$scope),* } }
            fn keys(self) -> &'static [&'static str] { match self { $(Cmd::$cmd => &[$($key),*]),* } }
        }
    };
}

commands! {
    Nav "Navigation Mode" Always ["Ctrl+N" "F6"]
    Menu "Main Menu" Always ["Ctrl+M" "F10" "Alt+\\"]
    Quit "Exit" Always ["Ctrl+Q"]
    Context "Actions Here" Work ["Alt+Enter" "Shift+F10"]
    Help "Keyboard Help" Work ["F1"]
    GoToFile "Go to File…" Work ["Ctrl+Shift+N" "Ctrl+P"]
    FindAction "Find Action…" Work ["Ctrl+Shift+A"]
    Recent "Recent Files…" Work ["Ctrl+E"]
    FindInFiles "Find in Files…" Work ["Ctrl+Shift+F"]
    Project "Project" Work ["Alt+1"]
    Review "Review" Work ["Alt+2"]
    CommitWindow "Commit…" Work ["Alt+0" "Ctrl+K"]
    Git "Git Log" Work ["Alt+9"]
    Hide "Hide This Window" Work ["Shift+Esc"]
    Maximise "Maximise This Area" Work ["Ctrl+Shift+F12"]
    Restore "Restore Default Layout" Work ["Shift+F12"]
    NextTab "Next Tab" Work ["Alt+Right" "Ctrl+Page Down"]
    PrevTab "Previous Tab" Work ["Alt+Left" "Ctrl+Page Up"]
    CloseTab "Close Tab" Work ["Ctrl+F4" "Ctrl+W"]
    Reload "Reload from Disk" Work ["Ctrl+Alt+Y" "F5"]
    Connect "Use Beside Claude or Codex…" Work []
    Trust "Trust This Project…" Work []
    NewFile "New File or Folder…" Tree ["+" "Alt+Insert"]
    Rename "Rename or Move…" Tree ["Shift+F6"]
    Delete "Delete…" Tree ["Delete" "Backspace"]
    Save "Save" Work ["Ctrl+S"]
    Undo "Undo" Text ["Ctrl+Z"]
    Redo "Redo" Text ["Ctrl+Shift+Z" "Ctrl+R"]
    Cut "Cut" Text ["Ctrl+X"]
    Copy "Copy" Work ["Ctrl+C"]
    Paste "Paste" Text ["Ctrl+V"]
    SelectAll "Select All" Text ["Ctrl+A"]
    Duplicate "Duplicate Line" Text ["Ctrl+D"]
    DeleteLine "Delete Line" Text ["Ctrl+Y"]
    Comment "Comment with Line Comment" Text ["Ctrl+/"]
    Find "Find…" Work ["Ctrl+F"]
    FindNext "Find Next" Work ["F3"]
    FindPrev "Find Previous" Work ["Shift+F3"]
    Replace "Replace…" Work ["Ctrl+Alt+R"]
    ReplaceInFiles "Replace in Files…" Work ["Ctrl+Shift+R"]
    GoToLine "Go to Line…" Work ["Ctrl+G"]
    Definition "Go to Definition" Work ["Ctrl+B" "F12"]
    Usages "Find Usages" Work ["Alt+F7" "Ctrl+U"]
    Structure "File Structure…" Work ["Ctrl+F12" "Ctrl+L"]
    Back "Back" Work ["Ctrl+Alt+Left" "Ctrl+O" "Ctrl+["]
    Forward "Forward" Work ["Ctrl+Alt+Right" "Ctrl+]"]
    NextError "Next Error" Work ["F2"]
    PrevError "Previous Error" Work ["Shift+F2"]
    NextDiff "Next Difference" Work ["F7"]
    PrevDiff "Previous Difference" Work ["Shift+F7"]
    Mouse "Mouse On or Off" Work []
    Tasks "Background Tasks" Work []
    Tools "Language Tools" Work []
    Downloads "Automatic Downloads On or Off" Work []
    WholeRow "Show Whole Row" Work []
    Unified "One or Two Columns" Diff ["U"]
    EditHere "Edit Here" Diff ["E"]
    TakeBack "Roll Back This Change" Diff ["R"]
    EditSource "Jump to Source" Diff ["F4"]
    Mark "Mark Reviewed, or Tick for Commit" Diff ["Space"]
    AddComment "Add Comment…" Diff ["C"]
    TakeYours "Take Yours" Merge ["Y"]
    TakeTheirs "Take Theirs" Merge ["T"]
    TakeBoth "Take Both" Merge ["B"]
    WritePart "Write This Part Yourself…" Merge ["F4" "E"]
    Resolve "Resolve Conflicts…" Work []
    FileYours "Take Yours for the Whole File" Work []
    FileTheirs "Take Theirs for the Whole File" Work []
    FinishMerge "Finish the Merge…" Work []
    CancelMerge "Cancel the Merge…" Work []
    NextToReview "Next Change to Review" Work ["F8"]
    MarkFile "Mark Whole File Reviewed" Work []
    MarkAll "Mark All as Reviewed" Work []
    CopyComments "Copy Comments for an Agent" Work []
    ClearComments "Remove All Comments Here…" Work []
    MergeReviewed "Merge This Work…" Work []
    Rollback "Roll Back Changes…" Work ["Ctrl+Alt+Z"]
    Push "Push…" Work ["Ctrl+Shift+K"]
    Update "Update Project" Work ["Ctrl+T"]
    Fetch "Fetch" Work []
    Branches "Branches…" Work []
    NewBranch "New Branch from Selected Commit…" Work []
    SwitchBranch "Switch to Selected Branch" Work []
    MergeBranch "Merge Selected Branch into Current…" Work []
    CurrentBranch "Go to Current Branch" Work []
    ChangedFiles "Show Changed Files" Work []
    FullMessage "Read Full Message" Work []
    ParentCommit "Go to Parent Commit" Log ["Right"]
    ChildCommit "Go to Child Commit" Log ["Left"]
    MergedCommit "Go to Merged Branch" Log ["Shift+Right"]
    JumpBack "Back to Before the Jump" Log ["Backspace"]
    CopyId "Copy Commit Id" Work []
    FilterText "By Text or Id…" Work []
    FilterUser "By User…" Work []
    FilterBranch "By Branch…" Work []
    FilterPath "By File or Folder…" Work []
    FilterDays "By Date…" Work []
    FilterClear "Show Everything Again" Work []
}

struct Shortcut {
    press: Press,
    name: String,
    /// The same with Command, for a Mac.
    command: String,
}

/// Which keys run which action.
pub struct Keymap {
    keys: HashMap<Cmd, Vec<Shortcut>>,
    by_press: HashMap<(Scope, Press), Cmd>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::with(&HashMap::new()).0
    }
}

impl Keymap {
    /// The default keys, with the user's own choices in place of some. Also returns what could not be understood.
    pub fn with(own: &HashMap<String, Vec<String>>) -> (Self, Vec<String>) {
        let mut bad: Vec<String> =
            own.keys().filter(|n| !Cmd::ALL.iter().any(|c| c.name() == *n)).map(|n| format!("there is no action called “{n}”")).collect();
        let mut m = Keymap { keys: HashMap::new(), by_press: HashMap::new() };
        for c in Cmd::ALL {
            let names: Vec<String> = own.get(c.name()).cloned().unwrap_or_else(|| c.keys().iter().map(|k| k.to_string()).collect());
            let mut list = vec![];
            for n in names {
                match Press::parse(&n) {
                    Some(p) => {
                        m.by_press.insert((c.scope(), p), *c);
                        list.push(Shortcut { press: p, command: n.replacen("Ctrl+", "Cmd+", 1), name: n })
                    }
                    None => bad.push(format!("“{n}” is not a key")),
                }
            }
            m.keys.insert(*c, list);
        }
        bad.sort();
        (m, bad)
    }
    pub fn find(&self, scope: Scope, p: Press) -> Option<Cmd> {
        self.by_press.get(&(scope, p)).copied()
    }
    /// The first key for an action that this terminal can deliver.
    pub fn shown(&self, c: Cmd, t: &Terminal) -> Option<&str> {
        self.arriving(c, t).next()
    }
    /// All keys for an action that this terminal can deliver, as they should be written on this computer.
    pub fn arriving(&self, c: Cmd, t: &Terminal) -> impl Iterator<Item = &str> {
        self.keys[&c].iter().filter(|k| t.passes(k.press)).map(move |k| {
            // Every Mac terminal pastes with Cmd+V by itself, and the text then arrives here.
            let pastes = t.mac && c == Cmd::Paste && k.press == Press { ctrl: true, ..Key::Char('v').into() };
            let command = pastes || t.command && k.press.ctrl && !kept_with_command(k.press);
            if command { k.command.as_str() } else { k.name.as_str() }
        })
    }
    /// Whether an action has keys that this terminal can't deliver.
    pub fn some_missing(&self, c: Cmd, t: &Terminal) -> bool {
        self.keys[&c].iter().any(|k| !t.passes(k.press))
    }
}

/// Reads the user's own keys: action names, each with a list of keys.
pub fn read_own(json: &str) -> Result<HashMap<String, Vec<String>>, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_key_means_two_things_in_the_same_place() {
        let mut seen: HashMap<Press, Vec<Cmd>> = HashMap::new();
        for c in Cmd::ALL {
            for k in c.keys() {
                seen.entry(Press::parse(k).unwrap_or_else(|| panic!("{k}"))).or_default().push(*c)
            }
        }
        for (p, cmds) in seen {
            for (i, a) in cmds.iter().enumerate() {
                for b in &cmds[i + 1..] {
                    // Only one of these is in use at a time.
                    let one = |s: Scope| matches!(s, Scope::Text | Scope::Diff | Scope::Merge | Scope::Log | Scope::Tree);
                    let apart = a.scope() != b.scope() && one(a.scope()) && one(b.scope());
                    assert!(apart, "{p:?} runs both {a:?} and {b:?}");
                }
            }
        }
    }
    #[test]
    fn old_terminals_show_only_keys_that_work() {
        let (k, old, new) = (Keymap::default(), Terminal::default(), Terminal { every_key: true, ..Terminal::default() });
        assert_eq!((k.shown(Cmd::Menu, &old), k.shown(Cmd::Menu, &new)), (Some("F10"), Some("Ctrl+M")));
        assert_eq!((k.shown(Cmd::Nav, &old), k.shown(Cmd::Nav, &Terminal { zellij: true, ..new.clone() })), (Some("Ctrl+N"), Some("F6")));
        assert_eq!((k.shown(Cmd::GoToFile, &old), k.shown(Cmd::Redo, &old)), (Some("Ctrl+P"), Some("Ctrl+R")));
        assert_eq!(k.shown(Cmd::Context, &Terminal { mac: true, ..old }), Some("Shift+F10"));
        assert_eq!(k.shown(Cmd::Definition, &Terminal { tmux: true, ..new.clone() }), Some("F12"));
        assert_eq!(
            (k.shown(Cmd::Definition, &old), k.shown(Cmd::Back, &Terminal { mac: true, ..new.clone() })),
            (Some("Ctrl+B"), Some("Ctrl+O"))
        );
        let windows = Terminal { windows_terminal: true, ..new.clone() };
        assert_eq!((k.shown(Cmd::Context, &windows), k.shown(Cmd::GoToFile, &windows)), (Some("Shift+F10"), Some("Ctrl+P")));
        assert_eq!((k.shown(Cmd::Menu, &windows), k.shown(Cmd::NextTab, &windows)), (Some("Ctrl+M"), Some("Ctrl+Page Down")));
    }
    #[test]
    fn a_mac_shows_command_only_where_it_arrives() {
        let k = Keymap::default();
        let apple = Terminal { mac: true, ..Terminal::default() };
        let ghostty = Terminal { every_key: true, command: true, ..apple.clone() };
        let shown = |t: &Terminal| {
            [Cmd::Save, Cmd::Cut, Cmd::Paste, Cmd::Copy, Cmd::Structure, Cmd::Quit].map(|c| k.shown(c, t).unwrap().to_string())
        };
        assert_eq!(shown(&apple), ["Ctrl+S", "Ctrl+X", "Cmd+V", "Ctrl+C", "Ctrl+F12", "Ctrl+Q"]);
        assert_eq!(shown(&ghostty), ["Cmd+S", "Cmd+X", "Cmd+V", "Ctrl+C", "Cmd+F12", "Ctrl+Q"]);
        assert_eq!(k.shown(Cmd::Paste, &Terminal::default()), Some("Ctrl+V"));
        // What is shown with Command must run the same action.
        for c in Cmd::ALL {
            for name in k.arriving(*c, &ghostty) {
                assert_eq!(k.find(c.scope(), Press::parse(name).unwrap()), Some(*c), "{name}");
            }
        }
    }
    #[test]
    fn users_can_choose_their_own_keys() {
        let own = HashMap::from([
            ("Navigation Mode".to_string(), vec!["Ctrl+G".to_string(), "F6".to_string()]),
            ("Nonsense".into(), vec![]),
            ("Exit".into(), vec!["Ctrl+Banana".into()]),
        ]);
        let (k, bad) = Keymap::with(&own);
        assert_eq!(k.find(Scope::Always, Press::parse("f6").unwrap()), Some(Cmd::Nav));
        assert_eq!(k.find(Scope::Always, Press::parse("Ctrl+N").unwrap()), None);
        assert_eq!(bad.len(), 2);
    }
}
