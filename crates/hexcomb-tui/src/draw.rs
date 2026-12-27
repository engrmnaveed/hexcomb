//! Draws the app in a terminal. It decides how things look, never what a key does.
mod bars;
mod look;
mod panes;

pub use look::{plainer, simpler};

use bars::{bottom, strip, top};
use hexcomb_app::{
    App, Area, Body, BranchRow, Dialog, DiffLine, Doings, MergeLine, MergeView, Mode, NONE, Pane, Picking, ReviewRow, Root, Spot, Target,
    Tick, ToolView, Wrong, count,
    diff::{From, How, Side, Take, words},
    full_date,
    git::{FileChange, Kind, NONE as NOWHERE, RefKind, What},
    jobs::Source,
    keys::{Cmd, Scope},
    langs::{Tool, Weight},
    menu::{self, Item},
    notes::agents::State,
    reader::Is,
    tables::whole,
    text::{Class, clean, width},
    view, when, window, wrap,
};
use look::*;
use panes::{pane, row};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect as R,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Widget},
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Draws everything. Afterwards the app knows how large the screen is.
pub fn draw(f: &mut Frame, a: &mut App) {
    let full = f.area();
    a.size = (full.width, full.height);
    let b = f.buffer_mut();
    Block::new().style(s(TEXT).bg(BACK)).render(full, b);
    let panes = a.layout();
    // Later targets lie on top of earlier ones: windows, their borders, then what is in them.
    a.pointer.clear();
    panes.iter().for_each(|(p, r)| a.pointer.hot(*r, Target::Window(*p)));
    a.edges().into_iter().for_each(|(r, e)| a.pointer.hot(r, Target::Edge(e)));
    if panes.is_empty() {
        put(b, 0, 0, full.width, "Make this window a little larger");
        return;
    }
    let mut caret = None;
    for (p, r) in &panes {
        // The window at the top right of its area carries the button that hides the area.
        let (y, x) = panes.iter().filter(|q| q.0.area() == p.area()).fold((u16::MAX, 0), |m, q| (m.0.min(q.1.y), m.1.max(q.1.x + q.1.w)));
        let hides = a.pointer.used && p.area() != Area::Editor && r.y == y && r.x + r.w == x;
        if let Some(at) = pane(b, a, *p, R::new(r.x, r.y, r.w, r.h), hides) {
            caret = Some(at)
        }
    }
    strip(b, a, full);
    if let Mode::Nav { at } = a.mode {
        point(b, at, panes.iter().find(|p| p.0 == at).map(|p| R::new(p.1.x, p.1.y, p.1.w, p.1.h)).unwrap_or_default(), full)
    }
    top(b, a, full.width);
    bottom(b, a, full);
    if !matches!(a.mode, Mode::Work) {
        caret = None
    }
    match &a.mode {
        Mode::Menu { root, path } => menus(b, a, *root, path, &panes),
        Mode::Pick { .. } => caret = pick(b, a, full),
        Mode::Find => caret = finder(b, a, full),
        Mode::Leads => caret = leads(b, a, full),
        Mode::Tasks { sel } => tasks(b, a, full, *sel),
        Mode::Tools { sel } => tools(b, a, full, *sel),
        Mode::Record { top } => {
            let t = record(b, a, full, *top);
            a.mode = Mode::Record { top: t }
        }
        Mode::Work if a.offering() => offer(b, a, full),
        Mode::Help { top } => {
            let t = help(b, a, full, *top);
            a.mode = Mode::Help { top: t }
        }
        _ => {}
    }
    if let Some(d) = &a.dialog {
        caret = dialog(b, a, d, full)
    }
    if let Some(at) = caret
        && full.contains(at.into())
    {
        f.set_cursor_position(at)
    }
}

/// Everything steps back except the window being pointed at.
fn point(b: &mut Buffer, at: Pane, keep: R, full: R) {
    for y in 1..full.height.saturating_sub(1) {
        for x in 4..full.width {
            let edge = x == keep.x || x + 1 == keep.right() || y == keep.y || y + 1 == keep.bottom();
            let inside = keep.contains((x, y).into());
            let cell = &mut b[(x, y)];
            if !inside {
                cell.fg = FAINT;
                cell.modifier = Modifier::empty();
                if cell.bg != BACK {
                    cell.bg = c(0x141518)
                }
            } else if edge {
                cell.reset();
                cell.set_symbol(" ").set_bg(PANEL);
            }
        }
    }
    Block::bordered()
        .border_type(BorderType::Thick)
        .border_style(bold(HONEY))
        .title(Span::styled(format!(" {} ", at.title()), bold(BACK).bg(HONEY)))
        .render(keep, b)
}

fn tabs(a: &App, r: R, focus: bool) -> Vec<Span<'static>> {
    if a.tabs.is_empty() {
        return vec![Span::styled(" Editor ", if focus { bold(TEXT) } else { s(DIM) })];
    }
    // Start late enough that the current tab always fits.
    let close = if a.pointer.used { "× " } else { "" };
    let name = |i: usize| format!(" {}{} {close}", cut(&a.tabs[i].title, 36), if a.tabs[i].dirty() { " ●" } else { "" });
    let room = (r.width as usize).saturating_sub(6);
    let mut first = a.tab;
    let mut used = width(&name(a.tab));
    while first > 0 && used + width(&name(first - 1)) < room {
        first -= 1;
        used += width(&name(first)) + 1
    }
    let mut out = vec![];
    if first > 0 {
        out.push(Span::styled("‹", s(DIM)))
    }
    let mut used = 0;
    let mut x = r.x + 1 + u16::from(first > 0);
    for i in first..a.tabs.len() {
        let n = name(i);
        used += width(&n) + 1;
        if used > room && i > a.tab {
            out.push(Span::styled("›", s(DIM)));
            break;
        }
        if i > first {
            out.push(Span::styled("│", s(EDGE)))
        }
        let st = if i != a.tab {
            s(DIM)
        } else if focus {
            bold(WHITE).add_modifier(Modifier::UNDERLINED)
        } else {
            s(TEXT).add_modifier(Modifier::UNDERLINED)
        };
        x += u16::from(i > first);
        let w = (width(&n) as u16).min(r.right().saturating_sub(x + 1));
        a.pointer.hot(area(R::new(x, r.y, w, 1)), Target::Tab(i));
        if a.pointer.used && w > 3 {
            a.pointer.hot(area(R::new(x + w - 2, r.y, 2, 1)), Target::CloseTab(i))
        }
        x += w;
        out.push(Span::styled(n.strip_suffix(close).unwrap_or(&n).to_string(), st));
        out.push(Span::styled(close, s(DIM)))
    }
    out
}

/// How the exact place of something wrong looks. What was there before steps back, and what isn't used only fades.
fn broken(w: &Wrong) -> Style {
    match w.weight {
        Weight::Unused => s(DIM),
        Weight::Warning => Style::new().add_modifier(Modifier::UNDERLINED).fg(HONEY),
        Weight::Error => s(if w.old { DIM } else { RED }).add_modifier(Modifier::UNDERLINED),
    }
}
/// The colour of a line number next to what is wrong, if it is worth one.
fn alarm(all: &[Wrong]) -> Option<Color> {
    let worst = all.iter().filter(|w| w.weight != Weight::Unused).min_by_key(|w| (w.old, w.weight))?;
    Some(if worst.old {
        DIM
    } else if worst.weight == Weight::Error {
        RED
    } else {
        HONEY
    })
}

fn selected(sel: Option<(hexcomb_app::text::Pos, hexcomb_app::text::Pos)>, y: usize, l: &str) -> Vec<(Range<usize>, Style)> {
    let Some((a, z)) = sel.filter(|(a, z)| y >= a.line && y <= z.line) else { return vec![] };
    let from = if y == a.line { a.at } else { 0 };
    let to = if y == z.line { z.at } else { l.len() + 1 };
    vec![(from..to, Style::new().bg(c(0x2f5596)))]
}

/// Draws one line of code: its colours, then any marks on top. `side` is how far it is scrolled to the right.
fn code(b: &mut Buffer, r: R, line: &str, colours: &[(u16, Class)], side: usize, marks: &[(Range<usize>, Style)], base: Style) {
    let mut spans = colours.iter();
    let (mut end, mut st, mut col) = (0usize, base, 0usize);
    let last = side + r.width as usize;
    for (i, g) in line.grapheme_indices(true) {
        while i >= end {
            match spans.next() {
                Some((n, k)) => {
                    end += *n as usize;
                    st = if *k == Class::Plain { base } else { base.patch(class(*k)) }
                }
                None => {
                    end = usize::MAX;
                    st = base
                }
            }
        }
        let n = width(g);
        if col >= last {
            return;
        }
        if col + n > side {
            let mut st = st;
            for (m, x) in marks {
                if m.contains(&i) {
                    st = st.patch(*x)
                }
            }
            let t = clean(g);
            let skip = side.saturating_sub(col);
            let t = if skip > 0 { " ".repeat(n - skip) } else { t };
            let x = r.x + (col.max(side) - side) as u16;
            b.set_stringn(x, r.y, &t, (last - col.max(side)).min(n), st);
        }
        col += n
    }
    // A selection that goes on to the next line shows one cell past the end.
    if col >= side
        && col < last
        && let Some((_, x)) = marks.iter().find(|(m, _)| m.end > line.len() && m.contains(&line.len()))
    {
        b.set_style(R::new(r.x + (col - side) as u16, r.y, 1, 1), *x)
    }
}

/// Draws a line with the things that were found in it. If the first is too far to the right, the line starts later, after three dots.
fn found(b: &mut Buffer, r: R, line: &str, marks: &[(Range<usize>, Style)]) {
    let to = |i: usize| line.get(..i).map_or(0, width);
    let side = marks.first().map_or(0, |(m, _)| {
        let (from, end, room) = (to(m.start), to(m.end), r.width as usize);
        if end <= room { 0 } else { from.saturating_sub(room.saturating_sub(end - from) / 2) }
    });
    code(b, r, line, &[], side, marks, s(TEXT));
    if side > 0 {
        put(b, r.x, r.y, 1, Span::styled("…", s(DIM)))
    }
}

fn editor(b: &mut Buffer, a: &mut App, i: R, focus: bool) -> Option<(u16, u16)> {
    let (w, h) = (i.width as usize, i.height as usize);
    if a.tabs.is_empty() {
        let k = |x: Cmd| a.key_for(x);
        let nav = a.keymap.shown(Cmd::Nav, &a.term).unwrap_or("Esc").to_string();
        let tips = [
            ("Move between windows", format!("{nav}, then arrows")),
            ("Open the menu", format!("{nav}, then M")),
            ("Find a file", k(Cmd::GoToFile)),
            ("Next change to review", k(Cmd::NextToReview)),
            ("All keys", k(Cmd::Help)),
        ];
        for (y, (n, k)) in tips.iter().enumerate() {
            put(
                b,
                i.x + (w / 2).saturating_sub(22) as u16,
                i.y + (h / 2).saturating_sub(3) as u16 + y as u16,
                50,
                vec![Span::styled(fit(n, 24), s(DIM)), Span::styled(k.clone(), s(BLUE))],
            )
        }
        return None;
    }
    let tab = a.tab;
    if matches!(a.tabs[tab].body, Body::Diff(_)) {
        return compare(b, a, i, focus);
    }
    if matches!(a.tabs[tab].body, Body::Merge(_)) {
        merge(b, a, i, focus);
        return None;
    }
    if let Some(n) = a.tabs[tab].file().and_then(|f| a.no_tables(f.table.as_ref()?)) {
        told(b, i, n);
        return None;
    }
    let t = &mut a.tabs[tab];
    let Body::File(f) = &mut t.body else { return None };
    let lines = f.buffer.lines();
    let highest = f.table.as_ref().map_or(lines.len() as u64, |v| v.paper.highest());
    let gutter = (highest.to_string().len() + 3).max(6) as u16;
    let room = w.saturating_sub(gutter as usize + 1).max(1);
    if let Some(why) = f.why.filter(|_| f.table.is_none())
        && lines.len() == 1
        && lines[0].is_empty()
    {
        put(b, i.x + 1, i.y, i.width.saturating_sub(1), Span::styled(why, s(DIM)));
        return None;
    }
    let caret = f.buffer.caret;
    let col = width(&lines[caret.line][..caret.at]);
    let mut line = caret.line;
    let mut range = view(&mut line, &mut t.top, &mut t.loose, lines.len(), h);
    // The names of the columns stay in sight.
    let above = |top: usize| f.table.as_ref().filter(|_| h > 2)?.paper.head_above(top);
    if above(t.top).is_some() && line == t.top && t.loose.is_none() {
        t.top -= 1;
        range = t.top..(t.top + h).min(lines.len())
    }
    let head = above(t.top);
    if t.loose.is_none() {
        if col < t.side {
            t.side = col.saturating_sub(4)
        }
        if col >= t.side + room {
            t.side = col + 5 - room.min(col + 5)
        }
    }
    let sel = f.buffer.selection();
    for (y, k) in range.clone().enumerate() {
        let yy = i.y + y as u16;
        let k = head.filter(|_| y == 0).unwrap_or(k);
        a.pointer.hot(area(R::new(i.x, yy, gutter.min(i.width), 1)), Target::Text(Pane::Editor, k, NONE));
        a.pointer.hot(area(R::new(i.x + gutter, yy, i.width.saturating_sub(gutter), 1)), Target::Text(Pane::Editor, k, t.side));
        let here = k == caret.line;
        if here && focus {
            b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(c(0x21242b)))
        }
        if y == 0 && head.is_some() {
            b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(REST))
        }
        let wrong = f.wrong(k);
        let alarm = alarm(&wrong);
        let number = if let Some(c) = alarm.filter(|c| *c != DIM) {
            bold(c)
        } else if here {
            s(TEXT)
        } else {
            s(FAINT)
        };
        let shown = match &f.table {
            Some(v) => v.paper.number(k).map_or(String::new(), |n| n.to_string()),
            None => (k + 1).to_string(),
        };
        put(b, i.x, yy, gutter, Span::styled(format!("{shown:>0$} ", gutter as usize - 2), number));
        if let Some(c) = alarm {
            put(b, i.x + gutter - 1, yy, 1, Span::styled(if c == HONEY { "!" } else { "✗" }, s(c)))
        }
        let mut marks: Vec<_> = wrong.iter().rev().map(|w| (w.at.clone(), broken(w))).collect();
        marks.extend(selected(sel, k, &lines[k]));
        code(b, R::new(i.x + gutter, yy, i.width.saturating_sub(gutter), 1), &lines[k], f.colours.line(k), t.side, &marks, s(TEXT))
    }
    (focus && range.contains(&caret.line) && (t.side..t.side + room + 1).contains(&col))
        .then(|| (i.x + gutter + (col - t.side) as u16, i.y + (caret.line - t.top) as u16))
}

/// Says why there is nothing to see, and what the user can do about it.
fn told(b: &mut Buffer, i: R, (why, then): (String, String)) {
    let lines = wrap(&why, i.width.saturating_sub(2).max(1) as usize).into_iter().map(|l| (l, TEXT)).chain([(then, DIM)]);
    for (y, (l, c)) in lines.take(i.height as usize).enumerate() {
        put(b, i.x + 1, i.y + y as u16, i.width.saturating_sub(1), Span::styled(l, s(c)))
    }
}

fn compare(b: &mut Buffer, a: &mut App, i: R, focus: bool) -> Option<(u16, u16)> {
    let (w, h, tab) = (i.width as usize, i.height as usize, a.tab);
    // Only changes in a file on the disk can be taken back, so only they have an arrow.
    let arrows = a.tabs[tab].diff().is_some_and(|d| a.can_take_back(d));
    if a.tabs[tab].diff().is_some_and(|d| d.ready && d.data.needs_reader)
        && let Some(n) = a.no_reader()
    {
        told(b, i, n);
        return None;
    }
    let t = &mut a.tabs[tab];
    let Body::Diff(d) = &mut t.body else { return None };
    if !d.ready {
        put(b, i.x + 1, i.y, i.width.saturating_sub(1), Span::styled("Comparing…", s(DIM)));
        return None;
    }
    let done: Vec<bool> = match d.source {
        Source::Review { .. } => d.data.prints.iter().map(|p| a.notes.reviewed(p)).collect(),
        Source::Work => d.data.staged.clone(),
        Source::Commit { .. } => vec![],
    };
    let mut i = i;
    let mut h = h;
    if let Some(why) = &d.data.why {
        let ok = done.first() == Some(&true) && matches!(d.source, Source::Review { .. });
        for l in wrap(why, w.saturating_sub(2).max(1)).into_iter().take(h) {
            put(
                b,
                i.x + 1,
                i.y,
                i.width.saturating_sub(1),
                vec![Span::styled(l, s(TEXT)), Span::styled(if ok { "  ✓ reviewed" } else { "" }, s(GREEN))],
            );
            i.y += 1;
            i.height -= 1;
            h -= 1
        }
        if h == 0 || d.data.changes.is_empty() && d.data.new.lines() == 0 && !d.writes() {
            return None;
        }
    }
    // A change far to the right of a wide table comes into view.
    if std::mem::take(&mut d.arrived)
        && let Some(p) = d.data.papers.as_deref()
        && let Some(DiffLine::Code(r)) = d.lines.get(d.sel)
        && let Some(c) = r.change.map(|c| &d.data.changes[c]).filter(|c| c.old.len() == c.new.len())
    {
        let k = r.old.map(|o| o - c.old.start).or(r.new.map(|n| n - c.new.start)).unwrap_or(0);
        let place = p.marks(c.old.start + k, c.new.start + k).and_then(|(x, y)| {
            let at = |m: Vec<Range<usize>>, l: &str| m.first().map(|m| (width(&l[..m.start]), width(&l[..m.end])));
            at(y, d.data.new.line(c.new.start + k)).or(at(x, d.data.old.line(c.old.start + k)))
        });
        if let Some((from, to)) = place {
            let half = if !d.unified && w >= 60 { (w - 3) / 2 } else { w.saturating_sub(3) };
            let room = half.saturating_sub(p.old.highest().max(p.new.highest()).to_string().len().max(3) + 2);
            t.side = if to <= room { 0 } else { from.saturating_sub(room.saturating_sub(to - from) / 2) }
        }
    }
    let papers = d.data.papers.as_deref();
    let highest = papers.map_or(d.data.old.lines().max(d.data.new.lines()) as u64, |p| p.old.highest().max(p.new.highest()));
    let digits = highest.to_string().len().max(3);
    let two = !d.unified && w >= 60;
    // Between the two sides: a line, the arrow, the mark, and some space.
    let between: u16 = if arrows { 5 } else { 3 };
    let before: u16 = if arrows { 4 } else { 3 };
    let n = d.lines.len();
    // The caret stays in sight while someone writes.
    let caret = d.edit.as_ref().filter(|_| d.writes()).map(|e| e.buffer.caret);
    let selection = d.edit.as_ref().filter(|_| d.writes()).and_then(|e| e.buffer.selection());
    let column = caret.map(|c| width(d.data.new.line(c.line).get(..c.at).unwrap_or_default()));
    if let (Some(col), None) = (column, t.loose) {
        let all =
            if two { i.width.saturating_sub((w as u16).saturating_sub(between) / 2 + between) } else { i.width.saturating_sub(before) };
        let room = (all as usize).saturating_sub(digits + 3).max(1);
        if col < t.side {
            t.side = col.saturating_sub(4)
        }
        if col >= t.side + room {
            t.side = col + 5 - room.min(col + 5)
        }
    }
    let t_side = t.side;
    let mut cursor = None;
    let mut range = view(&mut d.sel, &mut t.top, &mut t.loose, n, h);
    // The names of the columns stay in sight.
    let above = |top: usize| -> Option<usize> {
        let p = papers.filter(|_| h > 2)?;
        let DiffLine::Code(r) = d.lines[top..].iter().find(|l| matches!(l, DiffLine::Code(_)))? else { return None };
        let side = r.new.is_some();
        let head = if side { p.new.head_above(r.new?) } else { p.old.head_above(r.old?) }?;
        d.lines[..top].iter().rposition(|l| matches!(l, DiffLine::Code(r) if if side { r.new } else { r.old } == Some(head)))
    };
    if n > 0 && above(t.top).is_some() && d.sel == t.top && t.loose.is_none() {
        t.top -= 1;
        range = t.top..(t.top + h).min(n)
    }
    let head = if n > 0 { above(t.top) } else { None };
    let now = d.change();
    for (y, k) in range.enumerate() {
        let yy = i.y + y as u16;
        let pinned = y == 0 && head.is_some();
        let k = head.filter(|_| pinned).unwrap_or(k);
        let here = k == d.sel && focus;
        a.pointer.hot(area(R::new(i.x, yy, i.width, 1)), Target::Row(Pane::Editor, k));
        let r = match &d.lines[k] {
            DiffLine::Note { text, last, .. } => {
                b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(if here { SELECT } else { c(0x2b2718) }));
                put(
                    b,
                    i.x,
                    yy,
                    i.width,
                    vec![Span::styled(if *last { "    ╰ " } else { "    │ " }, s(HONEY)), Span::styled(clean(text), s(c(0xe8dcc0)))],
                );
                continue;
            }
            DiffLine::Code(r) => *r,
        };
        let first = r.change.filter(|c| {
            let above = d.lines[..k].iter().rev().find_map(|l| if let DiffLine::Code(r) = l { Some(r.change) } else { None });
            arrows && above != Some(Some(*c))
        });
        if r.change.is_some() && !matches!(d.source, Source::Commit { .. }) {
            let x = if two { (i.width - between) / 2 } else { 0 };
            a.pointer.hot(area(R::new(i.x + x, yy, if two { between } else { before }, 1)), Target::Mark(k));
            if let Some(c) = first {
                a.pointer.hot(area(R::new(i.x + x, yy, 2 + u16::from(two), 1)), Target::Back(c))
            }
        }
        let ok = r.change.is_some_and(|c| done.get(c) == Some(&true));
        let kind = r.change.map(|c| &d.data.changes[c]);
        let both = kind.is_some_and(|c| !c.old.is_empty() && !c.new.is_empty());
        let (lb, rb) = if ok && matches!(d.source, Source::Review { .. }) {
            (Some(DONE), Some(DONE))
        } else if kind.is_none() {
            (None, None)
        } else if two && r.old.is_some() && r.new.is_some() {
            (Some(CHANGED), Some(CHANGED))
        } else {
            (Some(if r.old.is_some() { REMOVED } else { EMPTY }), Some(if r.new.is_some() { ADDED } else { EMPTY }))
        };
        // In one column, the matching line is somewhere else in the same change.
        let partner = |old: bool| {
            let c = kind.filter(|_| both)?;
            if old {
                let k = r.old? - c.old.start;
                (k < c.new.len()).then(|| c.new.start + k)
            } else {
                let k = r.new? - c.new.start;
                (k < c.old.len()).then(|| c.old.start + k)
            }
        };
        let marks = |old: bool| -> Vec<(Range<usize>, Style)> {
            let (Some(me), Some(other)) = (if old { r.old } else { r.new }, partner(old)) else { return vec![] };
            let cells = papers.and_then(|p| if old { p.marks(me, other) } else { p.marks(other, me) });
            let (x, z) = if let Some(m) = cells {
                m
            } else if old {
                hexcomb_app::diff::words(d.data.old.line(me), d.data.new.line(other))
            } else {
                hexcomb_app::diff::words(d.data.old.line(other), d.data.new.line(me))
            };
            let st = Style::new().bg(if ok && !matches!(d.source, Source::Work) {
                c(0x2b4236)
            } else if two {
                c(0x3b5f9e)
            } else if old {
                c(0x7a3b42)
            } else {
                c(0x2f6b45)
            });
            (if old { x } else { z }).into_iter().map(|m| (m, st)).collect()
        };
        let mark = match (&d.source, r.change) {
            (_, None) => Span::raw(" "),
            (Source::Work, Some(_)) => Span::styled(if ok { "✓" } else { "·" }, s(if ok { GREEN } else { DIM })),
            (_, Some(_)) => Span::styled(
                if ok { "✓" } else { "▎" },
                s(if ok {
                    GREEN
                } else if r.change == now && focus {
                    HONEY
                } else {
                    BLUE
                }),
            ),
        };
        let mut half = |x: u16, w: u16, old: bool, bg: Option<Color>| {
            if let Some(bg) = bg.or(pinned.then_some(REST)) {
                b.set_style(R::new(x, yy, w, 1), Style::new().bg(bg))
            }
            let Some(n) = (if old { r.old } else { r.new }) else { return };
            let (t, col) = if old { (d.data.old.line(n), d.old_colours.line(n)) } else { (d.data.new.line(n), d.new_colours.line(n)) };
            let g = digits as u16 + 2;
            let wrong = if old { vec![] } else { d.wrong(n) };
            let here = here && (caret.is_none() || !old);
            let number = if let Some(c) = alarm(&wrong) {
                bold(c)
            } else if here {
                s(TEXT)
            } else {
                s(FAINT)
            };
            let shown = match papers {
                Some(p) => if old { &p.old } else { &p.new }.number(n).map_or(String::new(), |n| n.to_string()),
                None => (n + 1).to_string(),
            };
            put(b, x, yy, g.min(w), Span::styled(format!("{shown:>digits$} "), number));
            if w > g {
                let mut marks = marks(old);
                marks.extend(wrong.iter().rev().map(|w| (w.at.clone(), broken(w))));
                // The word that a click chose, for going to its definition.
                if let Some((_, _, at)) = d.word.filter(|w| here && w.0 == k && w.1 == old && caret.is_none())
                    && let Some(rest) = t.get(at..)
                {
                    let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').map_or(t.len(), |e| at + e);
                    marks.push((at..end, Style::new().add_modifier(Modifier::UNDERLINED)))
                }
                a.pointer.hot(area(R::new(x + g, yy, w - g, 1)), Target::Code(k, old, t_side));
                if !old {
                    marks.extend(selected(selection, n, t));
                    if let (Some(c), Some(col)) = (caret.filter(|c| c.line == n), column)
                        && (t_side..t_side + (w - g) as usize).contains(&col)
                        && c.at <= t.len()
                    {
                        cursor = Some((x + g + (col - t_side) as u16, yy))
                    }
                }
                code(b, R::new(x + g, yy, w - g, 1), t, col, t_side, &marks, s(TEXT))
            }
        };
        let now_here = r.change == now && focus;
        let arrow = Span::styled(if first.is_some() { "»" } else { " " }, if now_here { bold(HONEY) } else { s(BLUE) });
        if two {
            let mid = (w as u16 - between) / 2;
            half(i.x, mid, true, lb);
            half(i.x + mid + between, i.width.saturating_sub(mid + between), false, rb);
            let bar = Span::styled(if here { "▌" } else { "│" }, s(if here { HONEY } else { EDGE }));
            let space = Span::raw(" ");
            let all = if arrows { vec![bar, arrow, space.clone(), mark, space] } else { vec![bar, mark, space] };
            put(b, i.x + mid, yy, between, all)
        } else {
            let old = r.new.is_none();
            half(i.x + before, i.width.saturating_sub(before), old, if old { lb } else { rb });
            let sign = match (kind.is_some(), old) {
                (false, _) => " ",
                (_, true) => "-",
                _ => "+",
            };
            let bar = Span::styled(if here { "▌" } else { " " }, s(HONEY));
            let sign = Span::styled(sign, s(DIM));
            put(b, i.x, yy, before, if arrows { vec![bar, arrow, mark, sign] } else { vec![bar, mark, sign] })
        }
    }
    cursor.filter(|_| focus)
}

/// Who a line of a merge belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Ours,
    Result,
    Theirs,
}

/// Three versions next to each other: ours, the result and theirs. In a narrow window, one after the other.
fn merge(b: &mut Buffer, a: &mut App, i: R, focus: bool) {
    a.fit_merge(i.width as usize);
    let tab = a.tab;
    let t = &mut a.tabs[tab];
    let Body::Merge(m) = &mut t.body else { return };
    if !m.ready {
        return put(b, i.x + 1, i.y, i.width.saturating_sub(1), Span::styled("Reading both versions…", s(DIM)));
    }
    let n = m.merge.open();
    let middle = match (n, m.merge.conflicts()) {
        (0, 0) => Span::styled("Result · no conflicts", s(GREEN)),
        (0, _) => Span::styled("Result · every conflict has an answer", s(GREEN)),
        _ => Span::styled(format!("Result · {} left", count(n, "conflict")), s(HONEY)),
    };
    let names = [format!("{} · yours", m.names[0]), format!("{} · theirs", m.names[1])];
    b.set_style(R::new(i.x, i.y, i.width, 1), Style::new().bg(REST));
    let columns = if m.narrow { [(i.x, 0), (i.x, i.width), (i.x, 0)] } else { thirds(i) };
    for (k, l) in [(0, Span::styled(names[0].clone(), s(TEXT))), (1, middle), (2, Span::styled(names[1].clone(), s(TEXT)))] {
        put(b, columns[k].0 + 1, i.y, columns[k].1.saturating_sub(1), l)
    }
    let i = R::new(i.x, i.y + 1, i.width, i.height.saturating_sub(1));
    if i.height == 0 {
        return;
    }
    let digits = [&m.merge.base, &m.merge.ours, &m.merge.theirs].iter().map(|t| t.lines()).max().unwrap_or(0).to_string().len().max(3);
    let side = t.side;
    let range = view(&mut m.sel, &mut t.top, &mut t.loose, m.lines.len(), i.height as usize);
    let now = m.chunk();
    // The result has line numbers of its own. What isn't decided yet has none.
    let decided = |l: &MergeLine| matches!(l, MergeLine::Row(r) if r.out.is_some_and(|o| !matches!(o, From::Base(_))));
    let mut lines = m.lines[..range.start].iter().filter(|l| decided(l)).count();
    for (y, k) in range.enumerate() {
        let yy = i.y + y as u16;
        let here = k == m.sel && focus;
        a.pointer.hot(area(R::new(i.x, yy, i.width, 1)), Target::Row(Pane::Editor, k));
        let line = m.lines[k];
        lines += usize::from(decided(&line));
        let number = |n: usize| Span::styled(format!("{:>digits$} ", n + 1), s(if here { TEXT } else { FAINT }));
        let bar = Span::styled(if here { "▌" } else { " " }, s(HONEY));
        let first = line.chunk().is_some_and(|c| m.start(c) == Some(k));
        let gutter = digits as u16 + 2;
        let r = match line {
            MergeLine::Row(r) => r,
            MergeLine::Head { chunk, side } => {
                let (name, key) = if side == Side::Ours { (&names[0], Cmd::TakeYours) } else { (&names[1], Cmd::TakeTheirs) };
                b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(CLASH));
                a.pointer.hot(area(R::new(i.x + 1, yy, i.width - 1, 1)), Target::Take(chunk, side));
                let key = a.keymap.shown(key, &a.term).unwrap_or("menu").to_string();
                let text = Span::styled(format!("» {}", cut(name, i.width as usize / 2)), bold(HONEY));
                put(b, i.x, yy, i.width, vec![bar, text, Span::styled(format!("   {key} takes this"), s(DIM))]);
                continue;
            }
            MergeLine::Of { chunk, side: of, line } => {
                b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(CLASH));
                put(b, i.x, yy, gutter + 1, vec![bar, number(line)]);
                let (text, colours) = (m.merge.side(of).line(line), m.colours[if of == Side::Ours { 1 } else { 2 }].line(line));
                let r = R::new(i.x + gutter + 1, yy, i.width.saturating_sub(gutter + 1), 1);
                code(b, r, text, colours, side, &changed(m, chunk, of, line), s(TEXT));
                continue;
            }
            MergeLine::Decided { chunk } => {
                b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(DONE));
                put(b, i.x, yy, i.width, vec![bar, Span::styled(format!("✓ {}", decision(m, chunk, &names)), s(GREEN))]);
                continue;
            }
        };
        let how = r.chunk.map(|c| (m.merge.chunks[c].how, &m.merge.takes[c]));
        // What each column looks like: a conflict stands out until it has an answer.
        let back = |of: Column, filled: bool| match how {
            None => None,
            Some((How::Conflict, Take::Open)) => Some(CLASH),
            Some(_) if !filled => Some(EMPTY),
            Some((How::Conflict, _)) if of == Column::Result => Some(DONE),
            Some((h, take)) => {
                let from = |s: Side| h == How::Same || matches!(take, Take::One(t) if *t == s) || matches!(take, Take::Both(_));
                let used = match of {
                    Column::Ours => from(Side::Ours),
                    Column::Theirs => from(Side::Theirs),
                    Column::Result => true,
                };
                Some(if used { ADDED } else { EMPTY })
            }
        };
        let mut show = |of: Column, x: u16, w: u16| {
            let what = match of {
                Column::Ours => r.ours.map(|l| (l, m.merge.ours.line(l), m.colours[1].line(l))),
                Column::Theirs => r.theirs.map(|l| (l, m.merge.theirs.line(l), m.colours[2].line(l))),
                Column::Result => r.out.map(|o| {
                    let (l, colours) = match o {
                        From::Base(l) => (l, m.colours[0].line(l)),
                        From::Ours(l) => (l, m.colours[1].line(l)),
                        From::Theirs(l) => (l, m.colours[2].line(l)),
                        From::Own(l) => (l, &[][..]),
                    };
                    (l, m.text(r.chunk, o), colours)
                }),
            };
            if let Some(bg) = back(of, what.is_some()) {
                b.set_style(R::new(x, yy, w, 1), Style::new().bg(bg))
            }
            let Some((l, text, colours)) = what else { return };
            // The text from before is only there to compare with, so it steps back.
            let old = matches!((of, r.out), (Column::Result, Some(From::Base(_))));
            let marks = match (of, r.chunk) {
                (Column::Ours, Some(c)) => changed(m, c, Side::Ours, l),
                (Column::Theirs, Some(c)) => changed(m, c, Side::Theirs, l),
                _ => vec![],
            };
            if !old {
                put(b, x, yy, gutter.min(w), number(if of == Column::Result { lines - 1 } else { l }))
            }
            if w > gutter {
                let r = R::new(x + gutter, yy, w - gutter, 1);
                if old { code(b, r, text, &[], side, &marks, s(DIM)) } else { code(b, r, text, colours, side, &marks, s(TEXT)) }
            }
        };
        if m.narrow {
            show(Column::Result, i.x + 2, i.width.saturating_sub(2));
            let sign = match how {
                Some((How::Conflict, _)) => Span::styled("✓", s(GREEN)),
                Some(_) => Span::styled("+", s(BLUE)),
                None => Span::raw(" "),
            };
            put(b, i.x, yy, 2, vec![bar, sign]);
            continue;
        }
        let [ours, out, theirs] = columns;
        show(Column::Ours, ours.0, ours.1);
        show(Column::Result, out.0, out.1);
        show(Column::Theirs, theirs.0, theirs.1);
        for (side, x) in [(Side::Ours, ours.0 + ours.1), (Side::Theirs, out.0 + out.1)] {
            let mark = match (how, r.chunk) {
                (Some((h, take)), Some(c)) if first => {
                    a.pointer.hot(area(R::new(x, yy, 3, 1)), Target::Take(c, side));
                    let taken = matches!(take, Take::One(t) if *t == side) || matches!(take, Take::Both(_));
                    let arrow = if side == Side::Ours { "»" } else { "«" };
                    let colour = if *take == Take::Open { if now == Some(c) { HONEY } else { RED } } else { DIM };
                    if taken || h == How::Same { Span::styled("✓", s(GREEN)) } else { Span::styled(arrow, bold(colour)) }
                }
                _ => Span::raw(" "),
            };
            let edge = Span::styled(if here { "▌" } else { "│" }, s(if here { HONEY } else { EDGE }));
            put(b, x, yy, 3, vec![edge, mark, Span::raw(" ")])
        }
    }
}

/// Where the three columns of a merge are: their left edges and widths.
fn thirds(i: R) -> [(u16, u16); 3] {
    let w = i.width.saturating_sub(6) / 3;
    [(i.x, w), (i.x + w + 3, w), (i.x + 2 * (w + 3), i.width.saturating_sub(2 * (w + 3)))]
}

/// The words that one side changed in a line, compared with the text from before.
fn changed(m: &MergeView, chunk: usize, side: Side, line: usize) -> Vec<(Range<usize>, Style)> {
    let c = &m.merge.chunks[chunk];
    let k = line - m.merge.lines_of(chunk, side).start;
    if k >= c.base.len() {
        return vec![];
    }
    let marks = words(m.merge.base.line(c.base.start + k), m.merge.side(side).line(line)).1;
    let bg = if c.how == How::Conflict && m.merge.takes[chunk] == Take::Open { self::c(0x7a3b42) } else { self::c(0x2f6b45) };
    marks.into_iter().map(|r| (r, Style::new().bg(bg))).collect()
}

/// What was decided for a part, in words.
fn decision(m: &MergeView, chunk: usize, names: &[String; 2]) -> String {
    match &m.merge.takes[chunk] {
        Take::One(Side::Ours) => format!("Taken: {}", names[0]),
        Take::One(Side::Theirs) => format!("Taken: {}", names[1]),
        Take::Both(Side::Ours) => format!("Taken: both, {} first", names[0]),
        Take::Both(Side::Theirs) => format!("Taken: both, {} first", names[1]),
        Take::Own(_) => "Written by you".into(),
        Take::Open => String::new(),
    }
}

// ---- Things that open over the windows ---------------------------------------------------------------------------------

fn popup(b: &mut Buffer, a: &App, r: R, t: &str) -> R {
    let r = r.intersection(b.area);
    a.pointer.hot(area(r), Target::Popup);
    Clear.render(r, b);
    let k = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(s(RAISED))
        .style(s(TEXT).bg(POPUP))
        .title(Span::styled(t.to_string(), bold(TEXT)));
    let i = k.inner(r);
    k.render(r, b);
    i
}

fn menus(b: &mut Buffer, a: &App, root: Root, path: &[usize], panes: &[(Pane, hexcomb_app::Rect)]) {
    let (mut x, mut y) = match root {
        Root::Bar(i) => (4 + menu::MENUS[..i].iter().map(|m| width(m.0) as u16 + 2).sum::<u16>(), 1),
        Root::Here(..) if a.pointer.menu.is_some() => a.pointer.menu.unwrap_or_default(),
        Root::Here(p, _) => panes.iter().find(|x| x.0 == p).map_or((4, 1), |(_, r)| {
            (r.x + 4, (r.y + 2 + (a.list_of(p).sel.saturating_sub(a.list_of(p).top) as u16).min(r.h / 2)).min(b.area.height / 2))
        }),
    };
    for d in 1..=path.len() {
        let items = menu::level(root.items(), &path[..d]);
        let keys = |i: &Item| if let Item::Run(c) = i { a.keymap.shown(*c, &a.term).unwrap_or("").to_string() } else { String::new() };
        let kw = items.iter().map(|i| width(&keys(i))).max().unwrap_or(0);
        let nw = items.iter().map(|i| width(i.name())).max().unwrap_or(0);
        let w = (nw + kw + 9) as u16;
        let h = items.len() as u16 + 2;
        x = x.min(b.area.width.saturating_sub(w));
        y = y.min(b.area.height.saturating_sub(h + 1)).max(1);
        let i = popup(b, a, R::new(x, y, w, h), "");
        let sel = path[d - 1];
        let room = i.height as usize;
        let skip = if sel != NONE && sel >= room { sel + 1 - room } else { 0 };
        for (n, it) in items.iter().enumerate().skip(skip).take(room) {
            if let Item::Line = it {
                put(b, i.x, i.y + (n - skip) as u16, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
                continue;
            }
            a.pointer.hot(area(R::new(i.x, i.y + (n - skip) as u16, i.width, 1)), Target::Item(d, n));
            let off = match it {
                Item::Later(_) => true,
                Item::Run(c) => a.why_not(*c).is_some(),
                _ => false,
            };
            row(
                b,
                i,
                n - skip,
                sel == n,
                true,
                vec![
                    Span::styled(format!(" {}  ", fit(it.name(), nw)), s(if off { DIM } else { TEXT })),
                    Span::styled(fit(&keys(it), kw), s(DIM)),
                    Span::styled(if let Item::Sub(..) = it { "  ▸" } else { "" }, s(TEXT)),
                ],
            )
        }
        if sel != NONE {
            y += (sel - skip) as u16
        }
        x += w
    }
}

fn field(b: &mut Buffer, r: R, f: &hexcomb_app::Field, on: bool) -> Option<(u16, u16)> {
    let at = f.text.caret;
    let col = width(&f.text.lines()[at.line][..at.at]);
    let side = (col + 2).saturating_sub(r.width as usize);
    let top = (at.line + 1).saturating_sub(r.height as usize);
    let sel = f.text.selection();
    for (y, l) in f.text.lines().iter().enumerate().skip(top).take(r.height as usize) {
        code(b, R::new(r.x, r.y + (y - top) as u16, r.width, 1), l, &[], side, &selected(sel, y, l), s(WHITE))
    }
    (on && r.width > 2 && r.height > 0).then(|| (r.x + col.saturating_sub(side) as u16, r.y + at.line.saturating_sub(top) as u16))
}
fn centred(full: R, w: u16, h: u16) -> R {
    let (w, h) = (w.min(full.width.saturating_sub(2)), h.min(full.height.saturating_sub(2)));
    R::new((full.width.saturating_sub(w)) / 2, ((full.height.saturating_sub(h)) / 3).max(1), w, h)
}

fn pick(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
    let Mode::Pick { what, field: f, sel, hits } = &a.mode else { return None };
    let title = match what {
        Picking::File => " Go to File ",
        Picking::Action => " Find Action ",
        Picking::Recent => " Recent Files ",
        Picking::Branch => " Switch to Branch ",
        Picking::BranchFilter => " Show Only This Branch ",
        Picking::Structure => " File Structure ",
        Picking::Name => " Which Name? ",
    };
    let i = popup(b, a, centred(full, (full.width * 6 / 10).clamp(50, 110), (full.height * 6 / 10).max(10)), title);
    if i.height < 3 {
        return None;
    }
    let typed = f.value();
    put(b, i.x + 1, i.y, 2, Span::styled("⌕", s(HONEY)));
    let at = field(b, R::new(i.x + 3, i.y, i.width.saturating_sub(4), 1), f, true);
    if typed.is_empty() {
        put(
            b,
            i.x + 4,
            i.y,
            i.width.saturating_sub(4),
            Span::styled(if *what == Picking::File { "Part of a name. Add :12 for a line" } else { "Part of a name" }, s(FAINT)),
        )
    }
    put(b, i.x, i.y + 1, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
    let list = R::new(i.x, i.y + 2, i.width, i.height.saturating_sub(2));
    if hits.is_empty() {
        put(
            b,
            list.x + 1,
            list.y,
            list.width,
            Span::styled(if *what == Picking::File && !a.names_ready { "Reading the project…" } else { "Nothing found" }, s(DIM)),
        )
    }
    let (mut sel, mut top) = (*sel, 0);
    let was = sel;
    for (y, k) in window(&mut sel, &mut top, hits.len(), list.height as usize).enumerate() {
        let (name, more) = a.choice(*what, hits[k]);
        let hit = a.matched(&name, &typed);
        let mut l = vec![Span::raw(" ")];
        for (n, ch) in name.chars().enumerate() {
            let on = hit.binary_search(&(n as u32)).is_ok();
            l.push(Span::styled(ch.to_string(), if on { bold(HONEY) } else { s(TEXT) }))
        }
        let key = if *what == Picking::Action {
            menu::actions().get(hits[k]).and_then(|x| a.keymap.shown(x.1, &a.term)).unwrap_or("").to_string()
        } else {
            String::new()
        };
        let room = (list.width as usize).saturating_sub(width(&name) + width(&key) + 6);
        l.push(Span::styled(format!("   {}", cut(&more, room)), s(DIM)));
        row(b, list, y, k == was, true, l);
        a.pointer.hot(area(R::new(list.x, list.y + y as u16, list.width, 1)), Target::Choice(k));
        right(b, R::new(list.x, list.y, list.width.saturating_sub(1), 1), list.y + y as u16, Line::styled(key, s(DIM)))
    }
    at
}

fn finder(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
    let f = &a.finder;
    let i = popup(b, a, centred(full, (full.width * 8 / 10).clamp(60, 150), (full.height * 7 / 10).max(12)), " Find in Files ");
    if i.height < 4 {
        return None;
    }
    let sw = |t: &str, on: bool| Span::styled(format!(" {t} "), if on { s(WHITE).bg(SELECT) } else { s(DIM) });
    let flags = Line::from(vec![sw("Cc", f.query.case), sw("W", f.query.word), sw(".*", f.query.regex)]);
    let fw = flags.width() as u16;
    put(b, i.x + 1, i.y, 2, Span::styled("⌕", s(HONEY)));
    let at = field(b, R::new(i.x + 3, i.y, i.width.saturating_sub(fw + 5), 1), &f.field, true);
    let mut x = i.right().saturating_sub(fw);
    for (n, t) in flags.spans.iter().enumerate() {
        a.pointer.hot(area(R::new(x, i.y, t.width() as u16, 1)), Target::Switch(n as u8));
        x += t.width() as u16
    }
    right(b, R::new(i.x, i.y, i.width, 1), i.y, flags);
    let info = if let Some(p) = &f.problem {
        Span::styled(format!(" {p} "), s(RED))
    } else if f.busy {
        Span::styled(format!(" Searching… {} so far ", f.hits.len()), s(HONEY))
    } else if f.query.text.is_empty() {
        Span::styled(" Tab changes: match case, whole words, pattern ", s(DIM))
    } else {
        Span::styled(
            format!(
                " {} in {}{} ",
                count(f.total.hits, "match").replace("matchs", "matches"),
                count(f.total.files, "file"),
                if f.total.more { ". There are more, so try a longer text" } else { "" }
            ),
            s(DIM),
        )
    };
    put(b, i.x, i.y + 1, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
    put(b, i.x + 2, i.y + 1, i.width.saturating_sub(2), info);
    let list = R::new(i.x, i.y + 2, i.width, i.height.saturating_sub(2));
    let (mut sel, mut top) = (f.sel, 0);
    for (y, k) in window(&mut sel, &mut top, f.hits.len(), list.height as usize).enumerate() {
        let h = &f.hits[k];
        a.pointer.hot(area(R::new(list.x, list.y + y as u16, list.width, 1)), Target::Choice(k));
        let place = format!("{}:{} ", cut(&clean(&h.path), list.width as usize / 2), h.line);
        let pw = width(&place) as u16;
        row(b, list, y, k == sel, true, "");
        let marks: Vec<_> = h.ranges.iter().map(|r| (r.0 as usize..r.1 as usize, s(BACK).bg(HONEY))).collect();
        found(b, R::new(list.x + 1, list.y + y as u16, list.width.saturating_sub(pw + 3), 1), &h.text, &marks);
        right(b, R::new(list.x, list.y, list.width, 1), list.y + y as u16, Line::styled(place, s(DIM)))
    }
    at
}

/// The places a name leads to: the code on the left, where it is on the right.
fn leads(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
    let l = &a.leads;
    let title = format!(" {} {} ", if l.usages { "Usages of" } else { "Which Definition of" }, cut(&l.name, 40));
    let i = popup(b, a, centred(full, (full.width * 8 / 10).clamp(60, 150), (full.height * 7 / 10).max(12)), &title);
    if i.height < 4 {
        return None;
    }
    put(b, i.x + 1, i.y, 2, Span::styled("⌕", s(HONEY)));
    let at = field(b, R::new(i.x + 3, i.y, i.width.saturating_sub(4), 1), &l.field, true);
    if l.field.value().is_empty() {
        put(b, i.x + 4, i.y, i.width.saturating_sub(4), Span::styled("Part of a file name or of the code", s(FAINT)))
    }
    let info = if l.busy {
        Span::styled(format!(" Searching… {} so far. Esc stops ", l.places.len()), s(HONEY))
    } else if !l.usages {
        Span::styled(" The most likely comes first ", s(DIM))
    } else {
        let more = if l.more { ". There are more" } else { "" };
        let files = l.shown.iter().map(|k| &l.places[*k].path).collect::<std::collections::HashSet<_>>().len();
        let doubt = if l.exact { "" } else { ". Found by name, so some may mean something else" };
        Span::styled(format!(" {} in {}{more}{doubt} ", count(l.shown.len(), "place"), count(files, "file")), s(DIM))
    };
    put(b, i.x, i.y + 1, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
    put(b, i.x + 2, i.y + 1, i.width.saturating_sub(2), info);
    let list = R::new(i.x, i.y + 2, i.width, i.height.saturating_sub(2));
    let (mut sel, mut top) = (l.sel, 0);
    for (y, k) in window(&mut sel, &mut top, l.shown.len(), list.height as usize).enumerate() {
        let p = &l.places[l.shown[k]];
        let yy = list.y + y as u16;
        a.pointer.hot(area(R::new(list.x, yy, list.width, 1)), Target::Choice(k));
        row(b, list, y, k == sel, true, "");
        let what = p.defines.map(|d| p.owner.as_ref().map_or(d.name().to_string(), |o| format!("{} of {}", d.name(), cut(&clean(o), 24))));
        let what = what.or(p.import.then(|| "import".into())).map_or(String::new(), |w| format!("{w}   "));
        let place = format!("{}:{} ", cut(&clean(&p.path), list.width as usize / 2), p.line + 1);
        let end = Line::from(vec![Span::styled(what, s(BLUE)), Span::styled(place, s(DIM))]);
        let pw = end.width() as u16;
        found(b, R::new(list.x + 1, yy, list.width.saturating_sub(pw + 3), 1), &p.text, &[(p.mark.clone(), bold(HONEY))]);
        right(b, list, yy, end)
    }
    at
}

/// Everything that goes on in the background, with a cross on what can be stopped.
fn tasks(b: &mut Buffer, a: &App, full: R, sel: usize) {
    let n = a.tasks.len();
    let i = popup(b, a, centred(full, 84, (n as u16).max(1) + 4), " Background Tasks ");
    if n == 0 {
        put(b, i.x + 1, i.y, i.width, Span::styled("Nothing is loading, and nothing else is going on", s(DIM)))
    }
    let list = R::new(i.x, i.y, i.width, i.height.saturating_sub(2));
    for (y, t) in a.tasks.iter().enumerate().take(list.height as usize) {
        let yy = list.y + y as u16;
        a.pointer.hot(area(R::new(list.x, yy, list.width, 1)), Target::Choice(y));
        // What went wrong can be tried again with the button that otherwise stops it.
        let (sign, colour, words, end, button) = match &t.failed {
            Some(why) => (" ✗ ", RED, format!("{}: {why}", t.name), String::new(), " ↻ "),
            None => (" ⟳ ", HONEY, t.says(), format!("{} s ", t.since.elapsed().as_secs()), if t.can_stop() { " × " } else { "   " }),
        };
        let end = Line::from(vec![Span::styled(end, s(DIM)), Span::styled(button, s(if t.failed.is_some() { HONEY } else { RED }))]);
        let room = (list.width as usize).saturating_sub(end.width() + 4);
        row(b, list, y, y == sel, true, vec![Span::styled(sign, s(colour)), Span::styled(cut(&clean(&words), room), s(TEXT))]);
        right(b, list, yy, end);
        if t.can_stop() || t.failed.is_some() {
            a.pointer.hot(area(R::new(list.right() - 3, yy, 3, 1)), Target::Button(y))
        }
    }
    let mut hint = String::new();
    if a.tasks.iter().any(|t| t.can_stop()) {
        hint += " X stops the selected one  "
    }
    if a.tasks.iter().any(|t| t.failed.is_some()) {
        hint += " R tries it again  "
    }
    hint += " Esc back";
    put(b, i.x, i.bottom().saturating_sub(1), i.width, Span::styled(hint, s(DIM)))
}

/// The languages' own tools, with a mark for each one that is on.
fn tools(b: &mut Buffer, a: &App, full: R, sel: usize) {
    let w = 86.min(full.width.saturating_sub(2));
    let inner = w.saturating_sub(4) as usize;
    let v = a.tools.get(sel);
    let mut notes: Vec<(String, Color)> = vec![];
    if let Some(v) = v {
        let (least, most) = v.tool.memory();
        notes.push((format!("It takes about {least} to {most} MB of memory while it runs, and gives it back when nobody is there."), DIM));
        if a.computer.is_some_and(|m| m < 5 << 30) {
            notes.push(("This computer has little memory, so it may get slower.".into(), HONEY))
        }
        if let Some(n) = v.also(&a.toolbox.makers) {
            notes.push((n, DIM))
        }
        if let Some(n) = v.tool.note() {
            notes.push((n.into(), DIM))
        }
        if v.without_packages {
            let missing = match v.tool {
                Tool::Swift => "This file uses modules that aren't on this computer, so only syntax errors are shown.",
                Tool::Cpp => "This file needs headers that aren't there yet, or that it doesn't name itself, so no errors are shown.",
                _ => "The packages that this file needs aren't installed in its folder, so only certain errors are shown.",
            };
            notes.push((missing.into(), HONEY))
        }
        if let Some(why) = &v.trouble {
            notes.push((format!("It shows no errors now, because {why}."), HONEY))
        }
        if let Doings::Failed(why) = &v.now {
            notes.push((format!("It doesn't work, because {why}. Enter tries it again."), RED))
        }
    }
    let about = "They know types, so they see what names alone can't show: wrong types, unknown names, and always the right definition.";
    let about = wrap(about, inner.max(1));
    let notes: Vec<(String, Color)> =
        notes.into_iter().flat_map(|(t, c)| wrap(&t, inner.max(1)).into_iter().map(move |l| (l, c))).collect();
    let h = about.len() + 1 + a.tools.len() * 2 + 1 + notes.len() + 2;
    let i = popup(b, a, centred(full, w, h as u16 + 2), " Language Tools ");
    let mut y = i.y;
    let mut line = |b: &mut Buffer, t: String, c: Color| {
        if y < i.bottom() {
            put(b, i.x + 1, y, i.width.saturating_sub(2), Span::styled(t, s(c)))
        }
        y += 1
    };
    about.into_iter().for_each(|l| line(b, l, TEXT));
    let from = i.y + (h - notes.len() - 3 - a.tools.len() * 2) as u16;
    for (k, v) in a.tools.iter().enumerate() {
        let r = R::new(i.x, from + k as u16 * 2, i.width, 2).intersection(i);
        if r.height < 2 {
            break;
        }
        a.pointer.hot(area(r), Target::Choice(k));
        if k == sel {
            b.set_style(r, Style::new().bg(SELECT))
        }
        let (mark, colour, now) = match (&v.now, v.on) {
            (_, None) => ("◇", HONEY, "not decided yet".to_string()),
            (_, Some(false)) => ("○", DIM, "off".into()),
            (Doings::Failed(_), _) => ("✗", RED, "doesn't work".into()),
            (Doings::Off, _) => ("●", GREEN, "on, and starts with the first file".into()),
            (Doings::Getting, _) => ("⟳", HONEY, "on its way".into()),
            (Doings::Starting, _) => ("⟳", HONEY, "starting".into()),
            (Doings::Ready, _) if v.reads() => ("⟳", HONEY, "reading the project".into()),
            (Doings::Ready, _) => ("●", GREEN, format!("on, {} MB of memory", v.memory >> 20)),
            (Doings::Resting, _) => ("●", DIM, "resting, to give its memory back".into()),
        };
        put(b, r.x + 1, r.y, r.width, vec![Span::styled(format!("{mark} "), s(colour)), Span::styled(v.tool.name(), bold(TEXT))]);
        right(b, r, r.y, Line::styled(format!("{now} "), s(colour)));
        put(b, r.x + 3, r.y + 1, r.width.saturating_sub(3), Span::styled(v.from(&a.toolbox.makers), s(DIM)))
    }
    for (y, (t, c)) in (from + a.tools.len() as u16 * 2 + 1..i.bottom()).zip(notes) {
        put(b, i.x + 1, y, i.width.saturating_sub(2), Span::styled(t, s(c)))
    }
    let open = a.tools.iter().filter(|v| v.on.is_none()).count();
    let on = v.is_some_and(|v| v.on == Some(true) && !matches!(v.now, Doings::Failed(_)));
    let hint = match open {
        0 => format!("Enter turns it {}   Esc back", if on { "off" } else { "on" }),
        1 => "Enter turns it on   N not in this project   Esc later".into(),
        _ => "Enter turns it on   Y all of them   N none in this project   Esc later".into(),
    };
    put(b, i.x + 1, i.bottom().saturating_sub(1), i.width, Span::styled(hint, s(DIM)))
}

/// The offer in the corner. It takes no keys of its own, so nobody has to answer it before going on.
fn offer(b: &mut Buffer, a: &App, full: R) {
    let open: Vec<&ToolView> = a.tools.iter().filter(|v| v.on.is_none()).collect();
    let names: Vec<&str> = open.iter().map(|v| v.tool.name()).collect();
    let w = 58.min(full.width.saturating_sub(2));
    let inner = w.saturating_sub(4).max(1) as usize;
    let mut lines: Vec<(String, Color)> =
        wrap("Finds wrong types and unknown names, and always the right definition.", inner).into_iter().map(|l| (l, TEXT)).collect();
    let about = open.iter().flat_map(|v| [Some(v.from(&a.toolbox.makers)), v.also(&a.toolbox.makers)]).flatten();
    lines.extend(about.flat_map(|t| wrap(&t, inner)).map(|l| (l, DIM)));
    let nav = a.keymap.shown(Cmd::Nav, &a.term).unwrap_or("Esc");
    lines.push((format!("{nav}, then L"), HONEY));
    let h = lines.len() as u16 + 2;
    if full.height < h + 8 || full.width < 50 {
        return;
    }
    let r = R::new(full.width - w - 1, full.height - h - 1, w, h);
    let i = popup(b, a, r, &format!(" Exact answers for {}? ", hexcomb_app::and(&names)));
    a.pointer.hot(area(r), Target::Run(Cmd::Tools));
    for (k, (l, c)) in lines.into_iter().enumerate() {
        put(b, i.x + 1, i.y + k as u16, i.width.saturating_sub(1), Span::styled(l, s(c)))
    }
    put(b, r.right() - 5, r.y, 3, Span::styled(" × ", s(DIM)));
    a.pointer.hot(area(R::new(r.right() - 5, r.y, 3, 1)), Target::NotNow)
}

fn dialog(b: &mut Buffer, a: &App, d: &Dialog, full: R) -> Option<(u16, u16)> {
    let code = d.field.as_ref().is_some_and(|f| f.code);
    let w = if code { 110 } else { 74 }.min(full.width.saturating_sub(2));
    let inner = w.saturating_sub(4) as usize;
    let body: Vec<String> = d.body.iter().flat_map(|l| wrap(l, inner.max(1))).collect();
    let fh = d.field.as_ref().map_or(0, |f| {
        if f.code {
            (f.text.lines().len() as u16 + 3).clamp(8, full.height.saturating_sub(12).max(8))
        } else if f.lines {
            5
        } else {
            1
        }
    });
    let bw = d.buttons.iter().map(|x| width(&x.0) + 3).sum::<usize>();
    let stack = bw > inner;
    let bh = if stack { d.buttons.len() as u16 } else { 1 };
    let extra = u16::from(!body.is_empty()) + if fh > 0 { fh + 1 } else { 0 };
    let r = centred(full, w, body.len() as u16 + extra + bh + 3);
    let i = popup(b, a, r, &format!(" {} ", cut(&clean(&d.title), inner.saturating_sub(2))));
    let mut y = i.y;
    let last = i.bottom().saturating_sub(bh);
    let room = last.saturating_sub(y + extra) as usize;
    for l in body.iter().take(room.max(1)) {
        if y < last {
            put(b, i.x + 1, y, i.width.saturating_sub(2), Span::styled(l.clone(), s(TEXT)));
            y += 1
        }
    }
    if !body.is_empty() {
        y += 1
    }
    let mut caret = None;
    if let Some(f) = &d.field
        && y + fh <= last
    {
        let r = R::new(i.x + 1, y, i.width.saturating_sub(2), fh);
        b.set_style(r, Style::new().bg(c(0x17181c)));
        a.pointer.hot(area(r), Target::Field);
        caret = field(b, R::new(r.x + 1, r.y, r.width.saturating_sub(2), fh), f, d.in_field);
        if f.lines {
            put(
                b,
                i.x + 1,
                y + fh,
                i.width.saturating_sub(2),
                Span::styled(
                    if f.code { "Ctrl+S uses this text. Tab goes to the buttons." } else { "Enter saves. Ctrl+J starts a new line." },
                    s(DIM),
                ),
            )
        }
    }
    let mut x = i.x + 1;
    for (n, (t, _)) in d.buttons.iter().enumerate() {
        let on = !d.in_field && n == d.at || d.in_field && n == 0;
        let st = if on && !d.in_field {
            s(WHITE).bg(SELECT)
        } else if on {
            s(TEXT).bg(c(0x34507f))
        } else {
            s(TEXT).bg(REST)
        };
        let yy = if stack { last + n as u16 } else { last };
        if yy < i.bottom() {
            let w = (width(t) as u16 + 2).min(i.right().saturating_sub(x));
            a.pointer.hot(area(R::new(x, yy, w, 1)), Target::Button(n));
            put(b, x, yy, w, Span::styled(format!(" {t} "), st))
        }
        if !stack {
            x += width(t) as u16 + 3
        }
    }
    caret
}

fn help(b: &mut Buffer, a: &App, full: R, top: usize) -> usize {
    let nav = a.keymap.shown(Cmd::Nav, &a.term).unwrap_or("Esc in the editor");
    let mut l: Vec<(String, String)> = vec![
        ("MOVE".into(), String::new()),
        (format!("{nav}, or Esc in the editor"), "Navigation mode: arrows choose a window, Enter goes in".into()),
        ("Esc".into(), "Step out one level, back to the editor".into()),
        ("Tab, Shift+Tab".into(), "Next or previous part of the same window".into()),
        ("Arrows, Page Up, Page Down".into(), "Move in a list or a file".into()),
        ("Any letters, in a list".into(), "Jump to a match. Up and Down go to the next one".into()),
        ("Enter".into(), "Open what is selected".into()),
        ("Space".into(), "Mark as reviewed, or tick for the next commit".into()),
    ];
    if a.term.mac {
        let (k, t) = if a.term.command {
            ("Cmd instead of Ctrl", "Works for all keys that this terminal doesn't use itself")
        } else {
            ("Ctrl instead of Cmd", "Most terminals keep Cmd. Ghostty and kitty pass it on")
        };
        l.push((k.into(), t.into()))
    }
    l.push(Default::default());
    for (title, scope) in [
        ("ANYWHERE", Scope::Always),
        ("IN ANY WINDOW", Scope::Work),
        ("WHILE EDITING", Scope::Text),
        ("IN A COMPARISON", Scope::Diff),
        ("WHILE RESOLVING CONFLICTS", Scope::Merge),
        ("IN THE LOG", Scope::Log),
    ] {
        l.push((title.into(), String::new()));
        for c in Cmd::ALL.iter().filter(|c| c.scope() == scope) {
            let keys: Vec<&str> = a.keymap.arriving(*c, &a.term).collect();
            if !keys.is_empty() {
                l.push((keys.join(", "), c.name().into()))
            }
        }
        l.push(Default::default())
    }
    if a.mouse {
        let lines = [
            ("Click, double click", "Choose something, or open it"),
            ("Right click", "What can be done with it"),
            (if a.term.mac { "Option and click, on a name" } else { "Ctrl and click, on a name" }, "Go to its definition"),
            ("Wheel", "Scroll what is under the pointer"),
            ("Drag a border", "Make a window larger or smaller"),
            ("Click a window's icon", "Open or hide it"),
            ("Shift and drag", "Select text with the terminal. Some Mac terminals use Option or Fn"),
        ];
        l.push(("WITH A MOUSE".into(), String::new()));
        l.extend(lines.map(|(k, t)| (k.into(), t.into())));
        l.push(Default::default())
    }
    if Cmd::ALL.iter().any(|c| a.keymap.some_missing(*c, &a.term)) {
        l.push(("Some other keys don't reach apps in this terminal, so they are left out here.".into(), String::new()))
    }
    l.push(("Every action is also in the menu, and Find Action finds it by name.".into(), String::new()));
    let i = popup(b, a, centred(full, 92, full.height), " Keyboard Help ");
    let h = i.height as usize;
    let top = top.min(l.len().saturating_sub(h));
    for (y, (k, t)) in l.iter().skip(top).take(h).enumerate() {
        let line: Line = if t.is_empty() {
            let head = k.chars().all(|c| !c.is_lowercase());
            Line::styled(k.clone(), if head { bold(HONEY) } else { s(DIM) })
        } else {
            vec![Span::styled(fit(k, 32), s(BLUE)), Span::styled(t.clone(), s(TEXT))].into()
        };
        put(b, i.x + 2, i.y + y as u16, i.width.saturating_sub(2), line)
    }
    if l.len() > h {
        right(
            b,
            R::new(i.x, i.y, i.width, 1),
            i.bottom().saturating_sub(1),
            Line::styled(if top + h < l.len() { " ↓ more " } else { " ↑ back up " }, s(HONEY)),
        )
    }
    top
}

/// One row with all of its values. In a comparison, those that changed stand next to what they were.
fn record(b: &mut Buffer, a: &App, full: R, top: usize) -> usize {
    let Some(r) = a.record() else { return 0 };
    let w = 100.min(full.width.saturating_sub(4));
    let name = r.fields.iter().map(|f| width(&clean(&f.name))).max().unwrap_or(0).clamp(4, 28);
    let room = (w as usize).saturating_sub(name + 8).max(10);
    let mut l: Vec<Line> = vec![];
    for f in &r.fields {
        let parts = match (&f.old, &f.new) {
            (_, Some(v)) if !f.changed() => vec![(" ", TEXT, v, None)],
            (old, new) => {
                old.iter().map(|v| ("-", RED, v, new.as_ref())).chain(new.iter().map(|v| ("+", GREEN, v, old.as_ref()))).collect()
            }
        };
        let mut first = true;
        for (sign, colour, v, other) in parts {
            let colour = if v.is == Is::Null && !f.changed() { DIM } else { colour };
            for (n, t) in wrap(&whole(v, other), room).into_iter().enumerate() {
                let label = if std::mem::take(&mut first) { cut(&clean(&f.name), name) } else { String::new() };
                l.push(
                    vec![
                        Span::styled(format!(" {}  ", fit(&label, name)), s(if f.changed() { HONEY } else { BLUE })),
                        Span::styled(format!("{} ", if n == 0 { sign } else { " " }), s(colour)),
                        Span::styled(t, s(colour)),
                    ]
                    .into(),
                )
            }
        }
    }
    let i = popup(
        b,
        a,
        centred(full, w, (l.len() as u16 + 4).min(full.height.saturating_sub(2))),
        &format!(" {} ", cut(&clean(&r.title), w as usize - 6)),
    );
    let h = i.height.saturating_sub(2) as usize;
    let top = top.min(l.len().saturating_sub(h));
    let more = l.len() > top + h;
    for (y, line) in l.into_iter().skip(top).take(h).enumerate() {
        put(b, i.x, i.y + y as u16, i.width, line)
    }
    let hint = format!(" {}←→ other rows   C copies   Esc back", if more { "↓ more   " } else { "" });
    put(b, i.x, i.bottom().saturating_sub(1), i.width, Span::styled(hint, s(DIM)));
    top
}
