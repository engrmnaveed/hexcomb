//! Where each window sits, and how to move between them.
use crate::{App, Edge, keys::Key};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pane {
    Project,
    Review,
    Commit,
    Message,
    Editor,
    Branches,
    Log,
    Files,
    Details,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Left,
    Editor,
    Git,
}
/// Which window is open on the left. As in JetBrains, they share one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Left {
    Project,
    Review,
    Commit,
}

impl Pane {
    pub const ALL: [Pane; 9] =
        [Pane::Project, Pane::Review, Pane::Commit, Pane::Message, Pane::Editor, Pane::Branches, Pane::Log, Pane::Files, Pane::Details];
    pub fn area(self) -> Area {
        match self {
            Pane::Project | Pane::Review | Pane::Commit | Pane::Message => Area::Left,
            Pane::Editor => Area::Editor,
            _ => Area::Git,
        }
    }
    pub fn left(self) -> Option<Left> {
        match self {
            Pane::Project => Some(Left::Project),
            Pane::Review => Some(Left::Review),
            Pane::Commit | Pane::Message => Some(Left::Commit),
            _ => None,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Pane::Project => "Project",
            Pane::Review => "Review",
            Pane::Commit => "Commit",
            Pane::Message => "Commit Message",
            Pane::Editor => "Editor",
            Pane::Branches => "Branches",
            Pane::Log => "Log",
            Pane::Files => "Changed Files",
            Pane::Details => "Commit Details",
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}
impl Rect {
    pub fn contains(&self, x: u16, y: u16) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// How far the user has moved each border from where it would be.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Moved {
    pub left: i16,
    pub git: i16,
    pub branches: i16,
    pub files: i16,
    pub message: i16,
    pub details: i16,
}
impl Edge {
    /// Whether the border stands upright, so it moves left and right.
    pub fn upright(self) -> bool {
        matches!(self, Edge::Left | Edge::Branches | Edge::Files)
    }
}
/// A size with the user's change, kept within limits. The upper limit wins on a tiny screen.
fn moved(size: u16, by: i16, least: u16, most: u16) -> u16 {
    (size as i32 + by as i32).max(least as i32).min(most as i32) as u16
}

/// The narrow strip of icons on the left edge.
pub const STRIP: u16 = 4;

/// Which windows are open, and how large the user made them.
///
/// All of this is calculation. It doesn't know what is in the windows, and is told which one is in use.
pub struct Windows {
    /// The size of the screen.
    pub size: (u16, u16),
    pub left: Option<Left>,
    /// The one that was there last, for bringing it back.
    pub last_left: Left,
    pub show_git: bool,
    /// The area that has the screen for itself.
    pub max: Option<Area>,
    pub moved: Moved,
}

impl Windows {
    pub(crate) fn new() -> Self {
        Windows { size: (120, 40), left: Some(Left::Project), last_left: Left::Project, show_git: true, max: None, moved: Moved::default() }
    }
    pub(crate) fn show_left(&mut self, l: Left) {
        (self.left, self.last_left) = (Some(l), l)
    }
    /// Brings a window onto the screen, even if another one has it for itself.
    pub(crate) fn show(&mut self, p: Pane) {
        self.max = self.max.filter(|m| *m == p.area());
        match p.left() {
            Some(l) => self.show_left(l),
            None => self.show_git |= p.area() == Area::Git,
        }
    }
    pub(crate) fn hide(&mut self, a: Area) {
        match a {
            Area::Left => self.left = None,
            Area::Git => self.show_git = false,
            Area::Editor => {}
        }
        self.max = None
    }
    /// Gives an area the screen for itself, or brings the others back.
    pub(crate) fn maximise(&mut self, a: Area) {
        self.max = if self.max.is_some() { None } else { Some(a) }
    }

    /// Everything as at the start. Without a repository there is no Git window.
    pub(crate) fn restore(&mut self, git: bool) {
        *self = Windows { left: Some(self.last_left), show_git: git, max: None, moved: Moved::default(), ..*self }
    }

    /// Where each window sits. Small screens show fewer at once, but always `here`, the one in use.
    pub(crate) fn layout(&self, here: Pane) -> Vec<(Pane, Rect)> {
        let (w, h) = self.size;
        if w < 20 || h < 8 {
            return vec![];
        }
        let (x, y, w, h) = (STRIP, 1, w - STRIP, h - 2);
        let (left, git) = (here.left().or(self.left), self.show_git || here.area() == Area::Git);
        let mut out = vec![];
        let gh = match self.max {
            Some(Area::Git) => h,
            Some(_) => 0,
            None if !git => 0,
            None if h < 32 => {
                let usual = if here.area() == Area::Git { h * 2 / 3 } else { h * 2 / 5 };
                if h < 16 { usual } else { moved(usual, self.moved.git, 5, h - 6) }
            }
            None => moved(h * 54 / 100, self.moved.git, 8, h - 6),
        };
        let th = h - gh;
        if th > 0 {
            let only = self.max.filter(|m| *m != Area::Git).or((w < 90).then_some(if here.area() == Area::Left {
                Area::Left
            } else {
                Area::Editor
            }));
            let lw = match (left, only) {
                (None, _) | (_, Some(Area::Editor | Area::Git)) => 0,
                (_, Some(Area::Left)) => w,
                _ => moved((w * 24 / 100).clamp(28, 56), self.moved.left, 18, w / 2),
            };
            match left {
                Some(Left::Commit) if lw > 0 => {
                    let mh = if th < 14 { 0 } else { moved((th / 3).clamp(6, 12), self.moved.message, 4, th - 5) };
                    if mh == 0 {
                        out.push((if here == Pane::Message { Pane::Message } else { Pane::Commit }, Rect { x, y, w: lw, h: th }))
                    } else {
                        out.push((Pane::Commit, Rect { x, y, w: lw, h: th - mh }));
                        out.push((Pane::Message, Rect { x, y: y + th - mh, w: lw, h: mh }))
                    }
                }
                Some(l) if lw > 0 => out.push((if l == Left::Project { Pane::Project } else { Pane::Review }, Rect { x, y, w: lw, h: th })),
                _ => {}
            }
            if lw < w {
                out.push((Pane::Editor, Rect { x: x + lw, y, w: w - lw, h: th }))
            }
        }
        if gh > 0 {
            let (y, wide) = (y + th, w >= 130);
            let bw = if wide {
                moved((w * 18 / 100).clamp(24, 40), self.moved.branches, 14, w * 2 / 5)
            } else if here == Pane::Branches {
                moved(w * 2 / 5, self.moved.branches, 14.min(w), w * 3 / 4)
            } else {
                0
            };
            let rw = if wide {
                moved((w * 27 / 100).clamp(34, 64), self.moved.files, 18, w * 2 / 5)
            } else if bw == 0 && w >= 60 {
                moved(w * 2 / 5, self.moved.files, 18, w * 3 / 4)
            } else if matches!(here, Pane::Files | Pane::Details) {
                w
            } else {
                0
            };
            if bw > 0 {
                out.push((Pane::Branches, Rect { x, y, w: bw, h: gh }))
            }
            if w > bw + rw {
                out.push((Pane::Log, Rect { x: x + bw, y, w: w - bw - rw, h: gh }))
            }
            if rw > 0 {
                let rx = x + w - rw;
                if gh < 14 {
                    out.push((if here == Pane::Details { Pane::Details } else { Pane::Files }, Rect { x: rx, y, w: rw, h: gh }))
                } else {
                    let fh = moved(gh * 52 / 100, self.moved.details, 4, gh - 4);
                    out.push((Pane::Files, Rect { x: rx, y, w: rw, h: fh }));
                    out.push((Pane::Details, Rect { x: rx, y: y + fh, w: rw, h: gh - fh }))
                }
            }
        }
        out
    }

    /// The borders between windows, each two cells thick, which can be dragged.
    pub(crate) fn edges(&self, here: Pane) -> Vec<(Rect, Edge)> {
        let all = self.layout(here);
        let find = |p: Pane| all.iter().find(|x| x.0 == p).map(|x| x.1);
        let side = |r: Rect, e| (Rect { x: r.x - 1, w: 2, ..r }, e);
        let above = |r: Rect, e| (Rect { y: r.y - 1, h: 2, ..r }, e);
        let git = all.iter().filter(|p| p.0.area() == Area::Git).map(|p| p.1).reduce(|a, b| Rect { w: a.w.max(b.x + b.w - a.x), ..a });
        let mut out = vec![];
        if let (Some(e), true) = (find(Pane::Editor), all.iter().any(|p| p.0.area() == Area::Left)) {
            out.push(side(e, Edge::Left))
        }
        if let (Some(g), true) = (git, all.iter().any(|p| p.0.area() != Area::Git)) {
            out.push(above(g, Edge::Git))
        }
        if let (Some(l), Some(_)) = (find(Pane::Log), find(Pane::Branches)) {
            out.push(side(l, Edge::Branches))
        }
        if let (Some(f), Some(l)) = (find(Pane::Files).or(find(Pane::Details)), find(Pane::Log)) {
            out.push(side(Rect { h: l.h, ..f }, Edge::Files))
        }
        if let (Some(m), Some(_)) = (find(Pane::Message), find(Pane::Commit)) {
            out.push(above(m, Edge::Message))
        }
        if let (Some(d), Some(_)) = (find(Pane::Details), find(Pane::Files)) {
            out.push(above(d, Edge::Details))
        }
        out
    }

    /// Makes a window larger or smaller, by the border that belongs to it. Together these reach every border.
    pub(crate) fn grow(&mut self, p: Pane, by: i32) {
        let own = match p {
            Pane::Branches => (Edge::Branches, by),
            Pane::Files => (Edge::Files, -by),
            Pane::Details => (Edge::Details, -by),
            Pane::Message => (Edge::Message, -by),
            Pane::Editor => (Edge::Git, by),
            Pane::Log => (Edge::Git, -by),
            Pane::Project | Pane::Review | Pane::Commit => (Edge::Left, by),
        };
        // On a small screen a window may have no border of its own. Then the whole area changes.
        let area = if p.area() == Area::Left { (Edge::Left, by) } else { (Edge::Git, -by) };
        let edges = self.edges(p);
        let hit = [own, area].into_iter().find_map(|(e, by)| edges.iter().find(|x| x.1 == e).map(|x| (x.0, e, by)));
        if let Some((r, e, by)) = hit {
            self.pull(p, e, if e.upright() { r.x } else { r.y } as i32 + by)
        }
    }

    /// Moves a border so that it starts at a column or row, as far as there is room.
    pub(crate) fn pull(&mut self, here: Pane, e: Edge, to: i32) {
        let at = |w: &Windows| w.edges(here).into_iter().find(|x| x.1 == e).map(|x| if e.upright() { x.0.x } else { x.0.y } as i32);
        let Some(was) = at(self) else { return };
        // These windows are on the far side of their border, so they grow when it moves back.
        let sign = if matches!(e, Edge::Git | Edge::Files | Edge::Message) { -1 } else { 1 };
        let old = self.moved;
        let set = |w: &mut Windows, by: i32| {
            w.moved = old;
            let m = match e {
                Edge::Left => &mut w.moved.left,
                Edge::Git => &mut w.moved.git,
                Edge::Branches => &mut w.moved.branches,
                Edge::Files => &mut w.moved.files,
                Edge::Message => &mut w.moved.message,
                Edge::Details => &mut w.moved.details,
            };
            *m = (*m as i32 + sign * by).clamp(-1000, 1000) as i16
        };
        set(self, to - was);
        // Past the limit, only the part that had an effect counts. Otherwise dragging back would do nothing at first.
        let now = at(self).unwrap_or(was);
        set(self, now - was)
    }

    /// The nearest window in a direction, preferring the one that shares the longest edge.
    pub(crate) fn neighbour(&self, from: Pane, dir: Key) -> Option<Pane> {
        let all = self.layout(from);
        let a = all.iter().find(|p| p.0 == from)?.1;
        // Two halves of one window share a place when there is no room for both. Up and Down go between them first.
        let folded = |p: Pane| all.iter().all(|x| x.0 != p);
        match (from, dir) {
            (Pane::Commit, Key::Down) if folded(Pane::Message) => return Some(Pane::Message),
            (Pane::Message, Key::Up) if folded(Pane::Commit) => return Some(Pane::Commit),
            (Pane::Files, Key::Down) if folded(Pane::Details) => return Some(Pane::Details),
            (Pane::Details, Key::Up) if folded(Pane::Files) => return Some(Pane::Files),
            _ => {}
        }
        let seen = all
            .iter()
            .filter(|p| p.0 != from)
            .filter_map(|&(p, b)| {
                let (gap, s1, e1, s2, e2) = match dir {
                    Key::Left => (a.x.checked_sub(b.x + b.w)?, a.y, a.y + a.h, b.y, b.y + b.h),
                    Key::Right => (b.x.checked_sub(a.x + a.w)?, a.y, a.y + a.h, b.y, b.y + b.h),
                    Key::Up => (a.y.checked_sub(b.y + b.h)?, a.x, a.x + a.w, b.x, b.x + b.w),
                    Key::Down => (b.y.checked_sub(a.y + a.h)?, a.x, a.x + a.w, b.x, b.x + b.w),
                    _ => return None,
                };
                let shared = e1.min(e2).saturating_sub(s1.max(s2));
                (shared > 0).then_some(((gap, std::cmp::Reverse(shared)), p))
            })
            .min_by_key(|t| t.0)
            .map(|t| t.1);
        // Some windows are folded away on a small screen, or hidden. Moving towards one brings it back.
        let left = || match self.left.unwrap_or(self.last_left) {
            Left::Project => Pane::Project,
            Left::Review => Pane::Review,
            Left::Commit => Pane::Commit,
        };
        seen.or(match (from, dir) {
            (Pane::Editor, Key::Left) => Some(left()),
            (Pane::Editor, Key::Down) => Some(Pane::Log),
            (Pane::Commit, Key::Down) => Some(Pane::Message),
            (Pane::Message, Key::Up) => Some(Pane::Commit),
            (p, Key::Right) if p.area() == Area::Left => Some(Pane::Editor),
            (p, Key::Down) if p.area() == Area::Left => Some(Pane::Branches),
            (Pane::Log, Key::Left) => Some(Pane::Branches),
            (Pane::Log, Key::Right) => Some(Pane::Files),
            (Pane::Branches, Key::Right) | (Pane::Files | Pane::Details, Key::Left) => Some(Pane::Log),
            (Pane::Files, Key::Down) => Some(Pane::Details),
            (Pane::Details, Key::Up) => Some(Pane::Files),
            (Pane::Branches, Key::Up) => Some(left()),
            (Pane::Log | Pane::Files, Key::Up) => Some(Pane::Editor),
            _ => None,
        })
    }
}

impl App {
    /// Where each window sits now.
    pub fn layout(&self) -> Vec<(Pane, Rect)> {
        self.windows.layout(self.here())
    }
    /// The borders between them, which can be dragged.
    pub fn edges(&self) -> Vec<(Rect, Edge)> {
        self.windows.edges(self.here())
    }
    /// How many rows of a window fit on screen.
    pub fn page(&self, p: Pane) -> usize {
        self.layout().iter().find(|x| x.0 == p).map_or(10, |x| x.1.h.saturating_sub(3).max(1) as usize)
    }
}
