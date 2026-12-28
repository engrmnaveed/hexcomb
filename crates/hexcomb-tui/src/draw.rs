//! Draws the app in a terminal. It decides how things look, never what a key does.
mod bars;
mod compare;
mod editor;
mod look;
mod merge;
mod panes;
mod popups;

pub use look::{plainer, simpler};

use bars::{bottom, strip, top};
use compare::compare;
use editor::{alarm, broken, code, editor, found, selected, tabs, told};
use hexcomb_app::{
    App, Area, Body, BranchRow, Dialog, DiffLine, Doings, MergeLine, MergeView, Mode, NONE, Pane, Picking, ReviewRow, Root, Spot, Stop,
    Target, Tick, ToolView, Wrong, count,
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
use merge::merge;
use panes::{pane, row};
use popups::{dialog, finder, help, leads, menus, offer, pick, record, tasks, tools};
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
    a.windows.size = (full.width, full.height);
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
