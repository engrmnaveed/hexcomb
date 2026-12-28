//! What a key or pasted text means, depending on where the user is.
use super::*;

impl App {
    pub fn press(&mut self, p: Press) {
        self.last_key = Instant::now();
        self.press_key(p);
        self.mind_reader();
        self.mind_tools();
        self.mind_users()
    }
    fn press_key(&mut self, p: Press) {
        self.note = None;
        // The first Esc closes the offer in the corner, and nothing else.
        if p == Key::Esc.into() && self.offering() {
            self.offer = None;
            return;
        }
        self.pointer.let_go();
        // Someone who goes on doesn't want to be taken elsewhere a moment later.
        if matches!(self.mode, Mode::Work) {
            self.drop_question()
        }
        if self.dialog.is_some() {
            return self.dialog_key(p);
        }
        if let Some(c) = self.keymap.find(Scope::Always, p) {
            let again = matches!((&self.mode, c), (Mode::Menu { .. }, Cmd::Menu) | (Mode::Nav { .. }, Cmd::Nav));
            if again {
                self.mode = Mode::Work
            } else {
                self.run(c)
            }
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Work) {
            Mode::Work => {
                self.follow();
                self.work_key(p)
            }
            Mode::Nav { at } => self.nav_key(at, p),
            Mode::Menu { root, path } => self.menu_key(root, path, p.key),
            Mode::Pick { what, field, sel, hits } => self.pick_key(what, field, sel, hits, p),
            Mode::Find => self.finder_key(p),
            Mode::Leads => self.leads_key(p),
            Mode::Tasks { sel } => self.tasks_key(sel, p),
            Mode::Tools { sel } => self.tools_key(sel, p),
            Mode::Record { top } => self.record_key(top, p),
            Mode::Help { top } => match p.key {
                Key::Down => self.mode = Mode::Help { top: top + 1 },
                Key::Up => self.mode = Mode::Help { top: top.saturating_sub(1) },
                Key::PageDown => self.mode = Mode::Help { top: top + 10 },
                Key::PageUp => self.mode = Mode::Help { top: top.saturating_sub(10) },
                _ => {}
            },
        }
    }

    pub fn paste(&mut self, s: &str) {
        if let Some(d) = &mut self.dialog {
            if let (Some(f), true) = (&mut d.field, d.in_field) {
                f.paste(s)
            }
            return;
        }
        match &mut self.mode {
            Mode::Pick { what, field, sel, hits } => {
                field.paste(s);
                let (what, q) = (*what, field.value());
                *sel = 0;
                *hits = vec![];
                let h = self.matches(what, &q);
                if let Mode::Pick { hits, .. } = &mut self.mode {
                    *hits = h
                }
            }
            Mode::Find => {
                let f = &mut self.finder;
                match f.stop {
                    Stop::With if f.replacing => f.with.paste(s),
                    Stop::Hits | Stop::Switches if f.replacing => {}
                    _ => {
                        f.field.paste(s);
                        self.search()
                    }
                }
            }
            Mode::Leads => self.leads_paste(s),
            Mode::Work => match self.focus {
                Pane::Editor => self.change(|b| b.insert(s)),
                Pane::Message if self.commit.spot == Spot::Text => self.commit.message.insert(s),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn nav_key(&mut self, at: Pane, p: Press) {
        let stay = |a: &mut App, at| a.mode = Mode::Nav { at };
        match p.key {
            Key::Enter => self.go(at),
            Key::Esc => {}
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let to = self.windows.neighbour(at, p.key).unwrap_or(at);
                stay(self, to)
            }
            Key::Tab => {
                let all: Vec<Pane> = self.windows.layout(at).into_iter().map(|p| p.0).collect();
                let i = all.iter().position(|x| *x == at).unwrap_or(0);
                let n = all.len().max(1);
                let to = all.get((i + if p.shift { n - 1 } else { 1 }) % n).copied().unwrap_or(at);
                stay(self, to)
            }
            Key::Char(c) => match c.to_ascii_lowercase() {
                '1' => self.go(Pane::Project),
                '2' => self.go(Pane::Review),
                '9' => self.go(Pane::Log),
                '0' => self.go(Pane::Commit),
                'e' => self.go(Pane::Editor),
                'm' => self.run(Cmd::Menu),
                '/' => self.run(Cmd::GoToFile),
                'f' => self.run(Cmd::FindInFiles),
                'a' => self.run(Cmd::FindAction),
                'r' => self.run(Cmd::Recent),
                's' => self.run(Cmd::Structure),
                't' => self.run(Cmd::Tasks),
                'l' => self.run(Cmd::Tools),
                '?' | 'h' => self.run(Cmd::Help),
                'q' => self.run(Cmd::Quit),
                '.' => {
                    self.go(at);
                    self.run(Cmd::Context)
                }
                'z' => {
                    self.windows.maximise(at.area());
                    stay(self, at)
                }
                'x' => {
                    let to = if at == Pane::Editor {
                        at
                    } else {
                        self.hide(at.area());
                        Pane::Editor
                    };
                    stay(self, to)
                }
                c @ ('+' | '=' | '-') => {
                    stay(self, at);
                    self.windows.grow(at, if c == '-' { -2 } else { 2 });
                    self.keep_settings()
                }
                _ => stay(self, at),
            },
            _ => stay(self, at),
        }
    }

    pub(crate) fn menu_key(&mut self, root: Root, mut path: Vec<usize>, key: Key) {
        let items = menu::level(root.items(), &path);
        let sel = *path.last().unwrap();
        let n = menu::MENUS.len();
        let step = |from: usize, by: usize| {
            let mut i = if from != NONE {
                from
            } else if by == 1 {
                items.len() - 1
            } else {
                0
            };
            loop {
                i = (i + by) % items.len();
                if !matches!(items[i], Item::Line) {
                    return i;
                }
            }
        };
        let bar = |by: usize| match root {
            Root::Bar(i) => Some(Mode::Menu { root: Root::Bar((i + by) % n), path: vec![NONE] }),
            _ => None,
        };
        match key {
            Key::Down => *path.last_mut().unwrap() = step(sel, 1),
            Key::Up => *path.last_mut().unwrap() = step(sel, items.len() - 1),
            Key::Home => *path.last_mut().unwrap() = step(NONE, 1),
            Key::End => *path.last_mut().unwrap() = step(NONE, items.len() - 1),
            Key::Right => {
                if let Some(Item::Sub(..)) = items.get(sel) {
                    path.push(0)
                } else if let Some(m) = bar(1) {
                    self.mode = m;
                    return;
                }
            }
            Key::Left => {
                if path.len() > 1 {
                    path.pop();
                } else if let Some(m) = bar(n - 1) {
                    self.mode = m;
                    return;
                }
            }
            Key::Esc => {
                if path.len() < 2 {
                    return;
                }
                path.pop();
            }
            Key::Enter => match items.get(sel) {
                None => *path.last_mut().unwrap() = step(NONE, 1),
                Some(Item::Run(c)) => match self.why_not(*c) {
                    None => return self.run(*c),
                    Some(why) => self.say(why),
                },
                Some(Item::Sub(..)) => path.push(0),
                Some(i) => self.say(format!("“{}” is planned, but not here yet", i.name())),
            },
            Key::Char(c) => {
                if let Some(i) = (1..=items.len())
                    .map(|d| (if sel == NONE { items.len() - 1 } else { sel } + d) % items.len())
                    .find(|i| items[*i].name().to_lowercase().starts_with(c.to_ascii_lowercase()))
                {
                    *path.last_mut().unwrap() = i
                }
            }
            _ => {}
        }
        self.mode = Mode::Menu { root, path };
    }

    pub(crate) fn work_key(&mut self, p: Press) {
        let (mac, page) = (self.term.mac, self.page(Pane::Editor));
        let writing = self.focus == Pane::Message && self.commit.spot == Spot::Text;
        let is_diff = self.tab().is_some_and(|t| t.diff().is_some());
        let is_merge = self.tab().is_some_and(|t| t.merge().is_some());
        let writes = self.focus == Pane::Editor && self.tab().and_then(Tab::diff).is_some_and(crate::DiffView::writes);
        let in_file = self.focus == Pane::Editor && (!is_diff || writes) && !is_merge && !self.tabs.is_empty();
        if in_file || writing {
            if let Some(c) = self.keymap.find(Scope::Text, p) {
                return self.run(c);
            }
            // Option with an arrow moves by word on a Mac. Elsewhere Alt with an arrow changes tab.
            if mac && p.alt && matches!(p.key, Key::Left | Key::Right) {
                if writing {
                    edit(&mut self.commit.message, p, true, 5, mac);
                } else {
                    self.look_or_edit(p, page)
                }
                return;
            }
        }
        // While someone writes in a comparison, only keys that don't type anything still mean something else.
        let types = writes && !p.ctrl && !p.alt && !matches!(p.key, Key::F(_));
        if self.focus == Pane::Editor && is_diff && !types {
            let undo = |c: &Cmd| matches!(c, Cmd::Undo | Cmd::Redo);
            if let Some(c) = self.keymap.find(Scope::Diff, typed(p)).or_else(|| self.keymap.find(Scope::Text, p).filter(undo)) {
                return self.run(c);
            }
        }
        if self.focus == Pane::Editor && is_merge {
            let also = |s: Scope, p: Press, all: &[Cmd]| self.keymap.find(s, p).filter(|c| all.contains(c));
            let c = (self.keymap.find(Scope::Merge, typed(p)))
                .or_else(|| also(Scope::Diff, typed(p), &[Cmd::Unified]))
                .or_else(|| also(Scope::Text, p, &[Cmd::Undo, Cmd::Redo]));
            if let Some(c) = c {
                return self.run(c);
            }
        }
        if self.focus == Pane::Project && (self.find.is_empty() || p.key != Key::Backspace) {
            let undo = || self.keymap.find(Scope::Text, p).filter(|c| *c == Cmd::Undo);
            if let Some(c) = self.keymap.find(Scope::Tree, typed(p)).or_else(undo) {
                return self.run(c);
            }
        }
        // While searching, Backspace belongs to the search.
        if self.focus == Pane::Log
            && (self.find.is_empty() || p.key != Key::Backspace)
            && let Some(c) = self.keymap.find(Scope::Log, p)
        {
            return self.run(c);
        }
        if let Some(c) = self.keymap.find(Scope::Work, p) {
            return self.run(c);
        }
        if p.key == Key::Esc && p.plain() {
            return self.step_out();
        }
        if self.focus == Pane::Message {
            return self.message_key(p);
        }
        if in_file {
            if p.key == Key::Tab {
                return self.change(|b| if p.shift { b.untab() } else { b.tab() });
            }
            return self.look_or_edit(p, page);
        }
        match p.key {
            Key::Tab => self.next_pane(p.shift),
            Key::Backspace if !self.find.is_empty() => {
                self.find.pop();
            }
            Key::Char(' ') if self.find.is_empty() && p.plain() => match self.focus {
                Pane::Commit => self.toggle_file(),
                Pane::Review => self.mark_file(),
                Pane::Project | Pane::Branches => self.enter(),
                _ => {}
            },
            Key::Char(_) if p.plain() && self.focus == Pane::Editor => self.hint_writing(),
            Key::Char(c) if p.plain() && self.focus != Pane::Details => {
                self.find.push(c);
                if !self.jump(0, true) {
                    let t = format!("Nothing here matches “{}”", self.find);
                    self.say(t)
                }
            }
            Key::Down if !self.find.is_empty() => {
                self.jump(1, true);
            }
            Key::Up if !self.find.is_empty() => {
                self.jump(1, false);
            }
            Key::Down => self.shift(1),
            Key::Up => self.shift(-1),
            Key::PageDown => self.shift(self.page(self.focus) as isize),
            Key::PageUp => self.shift(-(self.page(self.focus) as isize)),
            Key::Home => self.shift(isize::MIN / 2),
            Key::End => self.shift(isize::MAX / 2),
            Key::Enter => {
                self.find.clear();
                self.enter()
            }
            Key::Right => {
                self.find.clear();
                self.sideways(true)
            }
            Key::Left => {
                self.find.clear();
                self.sideways(false)
            }
            _ => {}
        }
    }

    /// Moves work in every file. Edits only where the file can be changed.
    pub(crate) fn look_or_edit(&mut self, p: Press, page: usize) {
        let mac = self.term.mac;
        let moves = matches!(p.key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End | Key::PageUp | Key::PageDown)
            || (p.alt && matches!(p.key, Key::Char('b' | 'f')));
        if moves {
            if let Some(b) = self.tab_mut().and_then(Tab::open_text_mut) {
                edit(b, p, true, page, mac);
            }
            if self.tab().is_some_and(|t| t.diff().is_some()) {
                self.settle_caret()
            }
        } else if p.key == Key::Enter && p.plain() && self.table_enter() {
        } else if p.plain() || matches!(p.key, Key::Backspace | Key::Delete | Key::Char('j' | 'h')) {
            self.change(|b| {
                edit(b, p, true, page, mac);
            })
        }
    }

    pub(crate) fn message_key(&mut self, p: Press) {
        let i = Spot::ALL.iter().position(|s| *s == self.commit.spot).unwrap_or(0);
        match (self.commit.spot, p.key) {
            (_, Key::Tab) if p.shift => {
                if i == 0 {
                    self.go(Pane::Commit)
                } else {
                    self.commit.spot = Spot::ALL[i - 1]
                }
            }
            (_, Key::Tab) => {
                if i == 3 {
                    self.commit.spot = Spot::Text;
                    self.go(Pane::Commit)
                } else {
                    self.commit.spot = Spot::ALL[i + 1]
                }
            }
            (Spot::Text, Key::Enter) if p.ctrl => self.make_commit(false),
            (Spot::Text, _) => {
                edit(&mut self.commit.message, p, true, 5, self.term.mac);
            }
            (_, Key::Left) if i > 1 => self.commit.spot = Spot::ALL[i - 1],
            (_, Key::Right) if i < 3 => self.commit.spot = Spot::ALL[i + 1],
            (_, Key::Up) => self.commit.spot = Spot::Text,
            (Spot::Amend, Key::Enter | Key::Char(' ')) => self.toggle_amend(),
            (Spot::Commit, Key::Enter | Key::Char(' ')) => self.make_commit(false),
            (Spot::Push, Key::Enter | Key::Char(' ')) => self.make_commit(true),
            _ => {}
        }
    }

    /// Esc steps out one level at a time: search letters, a selection, the full screen, back to the editor, then navigation mode.
    pub(crate) fn step_out(&mut self) {
        if !self.find.is_empty() {
            return self.find.clear();
        }
        if self.focus == Pane::Editor
            && let Some(b) = self.tab_mut().and_then(Tab::open_text_mut).filter(|b| b.selection().is_some())
        {
            return b.select_none();
        }
        if self.focus == Pane::Editor && self.tab().and_then(Tab::diff).is_some_and(crate::DiffView::writes) {
            return self.stop_writing();
        }
        if self.windows.max.is_some() {
            self.windows.max = None
        } else if self.focus != Pane::Editor {
            self.go(Pane::Editor)
        } else {
            self.run(Cmd::Nav)
        }
    }

    pub(crate) fn next_pane(&mut self, back: bool) {
        let ring: &[Pane] = match self.focus.area() {
            Area::Git => &[Pane::Branches, Pane::Log, Pane::Files, Pane::Details],
            Area::Left if self.focus.left() == Some(Left::Commit) => {
                let back_in = back && self.focus == Pane::Commit;
                self.commit.spot = if back_in { Spot::Push } else { Spot::Text };
                &[Pane::Commit, Pane::Message]
            }
            _ => return,
        };
        let i = ring.iter().position(|x| *x == self.focus).unwrap_or(0);
        let n = ring.len();
        self.go(ring[(i + if back { n - 1 } else { 1 }) % n])
    }
}

/// Letters that run actions work the same with Caps Lock on.
fn typed(p: Press) -> Press {
    match p.key {
        Key::Char(c) if p.plain() => Press { key: Key::Char(c.to_ascii_lowercase()), shift: false, ..p },
        _ => p,
    }
}
