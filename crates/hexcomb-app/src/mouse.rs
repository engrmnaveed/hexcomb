//! What the mouse does. Every click ends in the same actions as the keys, so nothing can only be done with a mouse.
//!
//! While drawing, the interface says what sits where. A click then looks up what is under the pointer.
use crate::{
    App, Area, Body, Mode, NONE, Pane, Rect, Root, Spot, Stop, Tab,
    jobs::Source,
    keys::{Cmd, Key},
    menu::{self, Item},
};
use hexcomb_diff::{Side, Take};
use hexcomb_text::{Buffer, Pos, width};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

/// Something on screen that answers to the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A window, wherever nothing more specific is.
    Window(Pane),
    Title(Pane),
    Row(Pane, usize),
    /// The triangle that opens a row, or the box that ticks it.
    Fold(Pane, usize),
    /// A line of text, and how far it is scrolled to the right. `NONE` stands for its line number.
    Text(Pane, usize, usize),
    /// A line of code in a comparison: the line on screen, whether it is the old version, and how far it is scrolled.
    Code(usize, bool, usize),
    /// The mark beside a changed line in a comparison.
    Mark(usize),
    /// The line above a function that says who uses it.
    Users(usize),
    /// The arrow beside a change in a comparison, which takes that change back.
    Back(usize),
    /// An arrow in the graph: the place where its line starts, and the one it leads to.
    Jump(usize, u32),
    /// The arrow that takes one side of a part into the result of a merge.
    Take(usize, Side),
    Tab(usize),
    CloseTab(usize),
    Control(Spot),
    /// A window's icon on the left edge.
    Icon(Pane),
    Hide(Area),
    Edge(Edge),
    Run(Cmd),
    /// The cross on an offer that doesn't have to be answered now.
    NotNow,
    /// A menu in the top bar, and an item in an open menu with its depth.
    Bar(usize),
    Item(usize, usize),
    Choice(usize),
    /// A switch in Find in Files: match case, whole words, pattern.
    Switch(u8),
    /// The field for what to find, or for what to put there.
    Typing(Stop),
    /// Whether a line is among those that are replaced.
    Tick(usize),
    Button(usize),
    Field,
    /// The rest of whatever is open over the windows.
    Popup,
}

/// A border that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Git,
    Branches,
    Files,
    Message,
    Details,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    Press,
    /// A click with Ctrl or Alt held, to follow a name.
    Follow,
    /// The right button.
    Menu,
    Middle,
    Drag,
    Release,
    /// Lines to scroll, down if positive.
    Wheel(i32),
    /// Columns to scroll, right if positive.
    Sideways(i32),
}

enum Drag {
    /// Which border, and which of its two cells was taken hold of.
    Edge(Edge, i32),
    /// Where the selection starts.
    Text(Pane, Pos),
}

/// The last click: when, where, what it hit, and how many quick clicks in a row that makes.
#[derive(Clone, Copy)]
struct Click {
    at: Instant,
    place: (u16, u16),
    hit: (Rect, Target),
    times: u8,
}

/// Two clicks on the same thing within this time are a double click.
const TWICE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Pointer {
    /// A mouse has been used, so its buttons are worth showing. Until then the screen stays as it is for the keyboard.
    pub used: bool,
    /// Where a right click opened a menu.
    pub menu: Option<(u16, u16)>,
    targets: RefCell<Vec<(Rect, Target)>>,
    drag: Option<Drag>,
    last: Option<Click>,
    /// Where and when a click opened a question.
    asked: Option<(Instant, u16, u16)>,
}
impl Pointer {
    /// Ends a drag, because a key may change what is being dragged.
    pub(crate) fn let_go(&mut self) {
        self.drag = None
    }
    /// Forgets what was where, before drawing again.
    pub fn clear(&self) {
        self.targets.borrow_mut().clear()
    }
    /// Says that something sits here, on top of anything said before.
    pub fn hot(&self, r: Rect, t: Target) {
        if r.w > 0 && r.h > 0 {
            self.targets.borrow_mut().push((r, t))
        }
    }
    pub fn under(&self, x: u16, y: u16) -> Option<(Rect, Target)> {
        self.targets.borrow().iter().rev().find(|t| t.0.contains(x, y)).copied()
    }
    /// Where something is, for tests.
    pub fn place(&self, t: Target) -> Option<Rect> {
        self.targets.borrow().iter().rev().find(|x| x.1 == t).map(|x| x.0)
    }
}

impl App {
    pub fn mouse(&mut self, m: Mouse, x: u16, y: u16, shift: bool) {
        self.pointer.used = true;
        self.last_key = std::time::Instant::now();
        match m {
            Mouse::Press => self.click(x, y, shift),
            Mouse::Follow => {
                self.click(x, y, false);
                self.pointer.drag = None;
                if self.uncovered() && matches!(self.pointer.under(x, y), Some((_, Target::Text(Pane::Editor, _, s))) if s != NONE)
                    || self.uncovered() && matches!(self.pointer.under(x, y), Some((_, Target::Code(..))))
                {
                    self.run(Cmd::Definition)
                }
            }
            Mouse::Menu => self.right_click(x, y),
            Mouse::Middle => {
                if let (Some((_, Target::Tab(i) | Target::CloseTab(i))), true) = (self.pointer.under(x, y), self.uncovered())
                    && i < self.tabs.len()
                {
                    self.close_tab(i)
                }
            }
            Mouse::Drag => match self.pointer.drag {
                Some(Drag::Edge(e, grip)) => self.windows.pull(self.here(), e, if e.upright() { x } else { y } as i32 - grip),
                Some(Drag::Text(p, from)) => self.stretch_selection(p, from, x, y),
                None => {}
            },
            Mouse::Release => {
                if let Some(Drag::Edge(..)) = self.pointer.drag.take() {
                    self.keep_settings()
                }
            }
            Mouse::Wheel(by) => self.wheel(x, y, by),
            Mouse::Sideways(by) => {
                if self.uncovered() && self.pane_at(x, y) == Some(Pane::Editor) {
                    self.scroll_sideways(by)
                }
            }
        }
        self.mind_reader()
    }

    /// Whether the windows can be reached, with nothing open over them.
    fn uncovered(&self) -> bool {
        self.dialog.is_none() && matches!(self.mode, Mode::Work | Mode::Nav { .. })
    }
    fn pane_at(&self, x: u16, y: u16) -> Option<Pane> {
        self.layout().into_iter().find(|p| p.1.contains(x, y)).map(|p| p.0)
    }
    /// Goes to a window without disturbing it if it is already in use.
    fn enter_pane(&mut self, p: Pane) {
        if self.focus == p {
            self.find.clear()
        } else {
            self.go(p)
        }
        if p == Pane::Message {
            self.commit.spot = Spot::Text
        }
    }

    fn click(&mut self, x: u16, y: u16, shift: bool) {
        let open = self.dialog.is_some();
        // The second half of a double click must not answer a question that the first half opened.
        if open && self.pointer.asked.is_some_and(|(at, a, b)| (a, b) == (x, y) && at.elapsed() < TWICE) {
            return;
        }
        self.pointer.asked = (!open).then(|| (Instant::now(), x, y));
        self.choose(x, y, shift)
    }
    fn choose(&mut self, x: u16, y: u16, shift: bool) {
        self.note = None;
        self.pointer.drag = None;
        let now = Instant::now();
        let last = self.pointer.last.filter(|l| now - l.at < TWICE);
        let mut hit = self.pointer.under(x, y);
        // Going to a window can resize the others, which moves something else under the pointer. The second half of a
        // double click still belongs to what the first half hit.
        if let Some(l) = last.filter(|l| l.times == 1 && l.place == (x, y) && self.uncovered())
            && matches!(l.hit.1, Target::Title(_) | Target::Row(..) | Target::Fold(..) | Target::Text(..) | Target::Code(..))
        {
            hit = Some(l.hit)
        }
        let times = match (hit, last) {
            // A third click means something only in text, where it selects the line.
            (Some((_, t)), Some(l)) if t == l.hit.1 => l.times % if matches!(t, Target::Text(..)) { 3 } else { 2 } + 1,
            _ => 1,
        };
        self.pointer.last = hit.map(|hit| Click { at: now, place: (x, y), hit, times });
        let target = hit.map(|h| h.1);
        if let Some(d) = &mut self.dialog {
            match target {
                Some(Target::Button(i)) if i < d.buttons.len() => {
                    (d.at, d.in_field) = (i, d.in_field && i == 0);
                    self.dialog_key(Key::Enter.into())
                }
                Some(Target::Field) => d.in_field = true,
                _ => {}
            }
            return;
        }
        match &mut self.mode {
            Mode::Work => {}
            Mode::Nav { .. } => self.mode = Mode::Work,
            Mode::Menu { root, path } => {
                let (root, path) = (*root, path.clone());
                return self.click_menu(root, path, target);
            }
            Mode::Pick { sel, hits, .. } => {
                return match target {
                    Some(Target::Choice(i)) if i < hits.len() => {
                        *sel = i;
                        self.press(Key::Enter.into())
                    }
                    Some(Target::Popup | Target::Choice(_)) => {}
                    _ => self.mode = Mode::Work,
                };
            }
            Mode::Find => {
                return match target {
                    // While replacing, a click chooses a line and changes nothing yet.
                    Some(Target::Choice(i)) if i < self.finder.hits.len() && self.finder.replacing => {
                        (self.finder.sel, self.finder.stop) = (i, Stop::Hits)
                    }
                    Some(Target::Tick(i)) if i < self.finder.hits.len() => {
                        (self.finder.sel, self.finder.stop) = (i, Stop::Hits);
                        self.finder.toggle(i)
                    }
                    Some(Target::Typing(s)) => self.finder.stop = s,
                    Some(Target::Choice(i)) if i < self.finder.hits.len() => {
                        self.finder.sel = i;
                        self.press(Key::Enter.into())
                    }
                    Some(Target::Switch(n)) => {
                        let q = &mut self.finder.query;
                        let s = [&mut q.case, &mut q.word, &mut q.regex].into_iter().nth(n as usize);
                        if let Some(s) = s {
                            *s = !*s
                        }
                        self.search()
                    }
                    Some(Target::Popup | Target::Choice(_) | Target::Tick(_)) => {}
                    _ => self.mode = Mode::Work,
                };
            }
            Mode::Leads => {
                return match target {
                    Some(Target::Choice(i)) if i < self.leads.shown.len() => {
                        self.leads.sel = i;
                        self.press(Key::Enter.into())
                    }
                    Some(Target::Popup | Target::Choice(_)) => {}
                    _ => self.press(Key::Esc.into()),
                };
            }
            Mode::Tasks { sel } => {
                return match target {
                    // The first click chooses, and one on the cross stops.
                    Some(Target::Choice(i)) => *sel = i,
                    Some(Target::Button(i)) if self.tasks.get(i).is_some_and(|t| t.failed.is_some()) => self.try_again(i),
                    Some(Target::Button(i)) => self.stop_task(i),
                    Some(Target::Popup) => {}
                    _ => self.mode = Mode::Work,
                };
            }
            Mode::Tools { sel } => {
                return match target {
                    // The first click chooses, and a second one on the same turns it on or off.
                    Some(Target::Choice(i)) if *sel == i => self.press(Key::Enter.into()),
                    Some(Target::Choice(i)) => *sel = i,
                    Some(Target::Popup) => {}
                    _ => self.mode = Mode::Work,
                };
            }
            Mode::Help { .. } | Mode::Record { .. } => {
                if target != Some(Target::Popup) {
                    self.mode = Mode::Work
                }
                return;
            }
        }
        let Some((r, t)) = hit else { return };
        match t {
            Target::Window(p) => self.enter_pane(p),
            Target::Title(p) => {
                self.enter_pane(p);
                if times == 2 {
                    self.run(Cmd::Maximise)
                }
            }
            Target::Row(p, i) => {
                self.enter_pane(p);
                if i < self.rows(p) {
                    self.select(i);
                    if times == 2 && p != Pane::Editor {
                        self.enter()
                    }
                }
            }
            Target::Fold(p, i) => {
                self.enter_pane(p);
                if i < self.rows(p) {
                    self.select(i);
                    if p == Pane::Commit { self.toggle_file() } else { self.enter() }
                }
            }
            Target::Text(p, line, side) => {
                self.click_text(p, line, column(side, x, r.x), times, shift);
                if times == 2 && p == Pane::Editor && self.table_enter() {
                    self.pointer.drag = None
                }
            }
            Target::Code(i, old, side) => {
                self.enter_pane(Pane::Editor);
                if old {
                    self.stop_writing()
                }
                self.select(i);
                if times == 2 && self.table_enter() {
                    return;
                }
                let column = column(side, x, r.x);
                self.point_at_word(i, old, column);
                self.click_code(i, old, column, times, shift)
            }
            Target::Mark(i) => {
                self.enter_pane(Pane::Editor);
                self.select(i);
                match self.tab().and_then(Tab::diff).map(|d| &d.source) {
                    // The user points at what comes next, so the view stays put.
                    Some(Source::Review { .. }) => self.mark_change(false),
                    Some(Source::Work) => self.tick_change(),
                    _ => {}
                }
            }
            Target::Users(k) => {
                self.enter_pane(Pane::Editor);
                self.open_users(k)
            }
            Target::Back(c) => {
                self.enter_pane(Pane::Editor);
                if let Some(d) = self.diff_mut()
                    && let Some(k) = d.start(c)
                {
                    d.sel = k
                }
                self.take_back_change(Some(c))
            }
            Target::Jump(from, to) => {
                self.enter_pane(Pane::Log);
                self.along(from, to)
            }
            Target::Take(chunk, side) => {
                self.enter_pane(Pane::Editor);
                self.decide(chunk, Take::One(side))
            }
            Target::Tab(i) if i < self.tabs.len() => {
                self.tab = i;
                self.enter_pane(Pane::Editor);
                if times == 2 {
                    self.run(Cmd::Maximise)
                }
            }
            Target::CloseTab(i) if i < self.tabs.len() => self.close_tab(i),
            Target::Control(s) => {
                self.enter_pane(Pane::Message);
                self.commit.spot = s;
                self.message_key(Key::Enter.into())
            }
            Target::Icon(p) => {
                let shown = self.layout().iter().any(|q| q.0.area() == p.area() && q.0.left() == p.left());
                if shown { self.hide(p.area()) } else { self.go(p) }
            }
            Target::Hide(a) => self.hide(a),
            Target::Edge(e) => self.pointer.drag = Some(Drag::Edge(e, if e.upright() { x - r.x } else { y - r.y } as i32)),
            Target::Run(c) => self.run(c),
            Target::NotNow => self.offer = None,
            _ => {}
        }
    }

    fn click_menu(&mut self, root: Root, mut path: Vec<usize>, target: Option<Target>) {
        match target {
            Some(Target::Item(depth, n)) if (1..=path.len()).contains(&depth) => {
                path.truncate(depth);
                path[depth - 1] = n;
                if !matches!(menu::level(root.items(), &path).get(n), None | Some(Item::Line)) {
                    self.menu_key(root, path, Key::Enter)
                }
            }
            Some(Target::Bar(i)) if i < menu::MENUS.len() && root != Root::Bar(i) => {
                self.mode = Mode::Menu { root: Root::Bar(i), path: vec![NONE] }
            }
            Some(Target::Popup) => {}
            _ => self.mode = Mode::Work,
        }
    }

    /// Chooses what is under the pointer, and shows what can be done with it.
    fn right_click(&mut self, x: u16, y: u16) {
        self.note = None;
        if !self.uncovered() {
            if self.dialog.is_none() {
                self.mode = Mode::Work
            }
            return;
        }
        self.mode = Mode::Work;
        let Some((r, t)) = self.pointer.under(x, y) else { return };
        let p = match t {
            Target::Row(p, i) | Target::Fold(p, i) if i < self.rows(p) => {
                self.enter_pane(p);
                self.select(i);
                p
            }
            Target::Mark(i) if i < self.rows(Pane::Editor) => {
                self.enter_pane(Pane::Editor);
                self.select(i);
                Pane::Editor
            }
            Target::Code(i, old, side) if i < self.rows(Pane::Editor) => {
                self.enter_pane(Pane::Editor);
                self.select(i);
                self.point_at_word(i, old, column(side, x, r.x));
                Pane::Editor
            }
            Target::Text(p, line, side) => {
                self.enter_pane(p);
                // A selection stays, because the user most likely wants to do something with it.
                if self.selected_text().is_none() {
                    self.click_text(p, line, column(side, x, r.x), 1, false);
                    self.pointer.drag = None
                }
                p
            }
            Target::Window(p) | Target::Title(p) => {
                self.enter_pane(p);
                p
            }
            _ => return,
        };
        if p != Pane::Editor || !self.tabs.is_empty() {
            self.run(Cmd::Context);
            self.pointer.menu = Some((x, y))
        }
    }

    // ---- Text ---------------------------------------------------------------------------------------------------
    fn buffer_of(&mut self, p: Pane) -> Option<&mut Buffer> {
        match p {
            Pane::Message => Some(&mut self.commit.message),
            Pane::Editor => self.tab_mut()?.open_text_mut(),
            _ => None,
        }
    }
    fn click_text(&mut self, p: Pane, line: usize, col: usize, times: u8, shift: bool) {
        self.enter_pane(p);
        let Some(b) = self.buffer_of(p) else { return };
        let was = b.start();
        b.go_to(line, col);
        let mut from = b.caret;
        match times {
            2 => b.select_word(),
            3 => b.select_line(),
            _ if shift => {
                from = was;
                b.select(from, b.caret)
            }
            _ => {}
        }
        self.pointer.drag = Some(Drag::Text(p, from))
    }
    /// A click in the text of a comparison. In the user's own files, it puts the caret there, and what is typed next goes in.
    /// The work of agents is more likely to get a comment or a mark, so only a key starts writing there.
    fn click_code(&mut self, k: usize, old: bool, column: usize, times: u8, shift: bool) {
        let Some(d) = self.tab().and_then(Tab::diff) else { return };
        let line = d.lines.get(k).and_then(|l| if let crate::DiffLine::Code(r) = l { r.new } else { None }).filter(|_| !old);
        let Some(line) = line else { return self.stop_writing() };
        if !d.writes() {
            if d.source != Source::Work || d.data.papers.is_some() {
                return;
            }
            self.write_here(Some((line, column)))
        }
        if self.tab().and_then(Tab::diff).is_some_and(|d| d.writes()) {
            self.click_text(Pane::Editor, line, column, times, shift);
            self.settle_caret()
        }
    }
    /// Remembers the word under the pointer in a comparison, so it can be followed.
    fn point_at_word(&mut self, k: usize, old: bool, col: usize) {
        let Some(d) = self.diff_mut() else { return };
        let line = match d.lines.get(k) {
            Some(crate::DiffLine::Code(r)) if old => r.old.map(|n| d.data.old.line(n)),
            Some(crate::DiffLine::Code(r)) => r.new.map(|n| d.data.new.line(n)),
            _ => None,
        };
        let part = |c: char| c.is_alphanumeric() || c == '_';
        d.word = line
            .and_then(|l| {
                let at = hexcomb_text::byte_at(l, col);
                l[at..]
                    .starts_with(part)
                    .then(|| l[..at].rfind(|c| !part(c)).map_or(0, |i| i + l[i..].chars().next().map_or(1, char::len_utf8)))
            })
            .map(|at| (k, old, at))
    }
    /// Selects up to the pointer. Beyond the window's edge, the text scrolls along.
    fn stretch_selection(&mut self, p: Pane, from: Pos, x: u16, y: u16) {
        let lines: Vec<(Rect, usize, usize)> = self
            .pointer
            .targets
            .borrow()
            .iter()
            .filter_map(|(r, t)| match t {
                Target::Text(q, line, side) if *q == p && *side != NONE => Some((*r, *line, *side)),
                Target::Code(k, false, side) if p == Pane::Editor => match self.tab().and_then(Tab::diff)?.lines.get(*k)? {
                    crate::DiffLine::Code(r2) => Some((*r, r2.new?, *side)),
                    crate::DiffLine::Note { .. } | crate::DiffLine::Users(_) => None,
                },
                _ => None,
            })
            .collect();
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else { return };
        let (r, line, side) = if y < first.0.y {
            (first.0, first.1.saturating_sub(1), first.2)
        } else if y >= last.0.y + last.0.h {
            (last.0, last.1 + 1, last.2)
        } else {
            *lines.iter().find(|l| l.0.y == y).unwrap_or(last)
        };
        if let Some(b) = self.buffer_of(p) {
            b.go_to(line, column(side, x, r.x));
            b.select(from, b.caret)
        }
        if p == Pane::Editor
            && let Some(d) = self.diff_mut()
        {
            d.follow_caret()
        }
    }

    // ---- The wheel ----------------------------------------------------------------------------------------------
    /// Scrolls whatever is under the pointer. Selections and the window in use stay as they are.
    fn wheel(&mut self, x: u16, y: u16, by: i32) {
        if self.dialog.is_some() {
            return;
        }
        let key = if by > 0 { Key::Down } else { Key::Up };
        match &mut self.mode {
            Mode::Menu { .. } => return,
            Mode::Pick { .. } | Mode::Find | Mode::Leads | Mode::Tasks { .. } | Mode::Tools { .. } => {
                let note = self.note.take();
                (0..by.abs()).for_each(|_| self.press(key.into()));
                self.note = note;
                return;
            }
            Mode::Help { top } | Mode::Record { top } => return *top = top.saturating_add_signed(by as isize),
            Mode::Work | Mode::Nav { .. } => {}
        }
        let to = |top: &mut usize| *top = top.saturating_add_signed(by as isize);
        let list = match self.pane_at(x, y) {
            Some(Pane::Project) => &mut self.project.list,
            Some(Pane::Review) => &mut self.review.list,
            Some(Pane::Commit) => &mut self.commit.list,
            Some(Pane::Branches) => &mut self.log.branch_list,
            Some(Pane::Log) => &mut self.log.list,
            Some(Pane::Files) => &mut self.log.file_list,
            Some(Pane::Details) => return to(&mut self.log.message_top),
            Some(Pane::Editor) => {
                if let Some(t) = self.tab_mut() {
                    t.loose = Some(t.at());
                    to(&mut t.top)
                }
                return;
            }
            Some(Pane::Message) | None => return,
        };
        list.loose = Some(list.sel);
        to(&mut list.top)
    }
    fn scroll_sideways(&mut self, by: i32) {
        let page = self.page(Pane::Editor);
        let Some(t) = self.tab_mut() else { return };
        t.loose = Some(t.at());
        let far = match &t.body {
            Body::File(f) => f.buffer.lines().iter().skip(t.top).take(page + 2).map(|l| width(l)).max().unwrap_or(0).saturating_sub(8),
            Body::Diff(_) | Body::Merge(_) => usize::MAX,
        };
        t.side = t.side.saturating_add_signed(by as isize).min(far.max(t.side))
    }
    /// Back to following the selection, because the user went on with the keyboard.
    pub(crate) fn follow(&mut self) {
        match self.focus {
            Pane::Project => self.project.list.loose = None,
            Pane::Review => self.review.list.loose = None,
            Pane::Commit => self.commit.list.loose = None,
            Pane::Branches => self.log.branch_list.loose = None,
            Pane::Log => self.log.list.loose = None,
            Pane::Files => self.log.file_list.loose = None,
            Pane::Editor => {
                if let Some(t) = self.tab_mut() {
                    t.loose = None
                }
            }
            Pane::Message | Pane::Details => {}
        }
    }
}

/// The screen column of a line that is under the pointer.
fn column(side: usize, x: u16, left: u16) -> usize {
    if side == NONE { 0 } else { (side + x as usize).saturating_sub(left as usize) }
}
