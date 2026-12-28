//! An open file: its tabs, its lines with colours and errors, and tables from databases and spreadsheets.
use super::*;

pub(super) fn tabs(a: &App, r: R, focus: bool) -> Vec<Span<'static>> {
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
pub(super) fn broken(w: &Wrong) -> Style {
    match w.weight {
        Weight::Unused => s(DIM),
        Weight::Warning => Style::new().add_modifier(Modifier::UNDERLINED).fg(HONEY),
        Weight::Error => s(if w.old { DIM } else { RED }).add_modifier(Modifier::UNDERLINED),
    }
}
/// The colour of a line number next to what is wrong, if it is worth one.
pub(super) fn alarm(all: &[Wrong]) -> Option<Color> {
    let worst = all.iter().filter(|w| w.weight != Weight::Unused).min_by_key(|w| (w.old, w.weight))?;
    Some(if worst.old {
        DIM
    } else if worst.weight == Weight::Error {
        RED
    } else {
        HONEY
    })
}

pub(super) fn selected(sel: Option<(hexcomb_app::text::Pos, hexcomb_app::text::Pos)>, y: usize, l: &str) -> Vec<(Range<usize>, Style)> {
    let Some((a, z)) = sel.filter(|(a, z)| y >= a.line && y <= z.line) else { return vec![] };
    let from = if y == a.line { a.at } else { 0 };
    let to = if y == z.line { z.at } else { l.len() + 1 };
    vec![(from..to, Style::new().bg(c(0x2f5596)))]
}

/// Draws one line of code: its colours, then any marks on top. `side` is how far it is scrolled to the right.
pub(super) fn code(b: &mut Buffer, r: R, line: &str, colours: &[(u16, Class)], side: usize, marks: &[(Range<usize>, Style)], base: Style) {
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
pub(super) fn found(b: &mut Buffer, r: R, line: &str, marks: &[(Range<usize>, Style)]) {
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

pub(super) fn editor(b: &mut Buffer, a: &mut App, i: R, focus: bool) -> Option<(u16, u16)> {
    let (w, h) = (i.width as usize, i.height as usize);
    if a.tabs.is_empty() {
        let k = |x: Cmd| a.key_for(x);
        let nav = a.keymap.shown(Cmd::Nav, &a.term).unwrap_or("Esc").to_string();
        let tips = [
            ("The project's files", format!("{nav}, then 1")),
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
pub(super) fn told(b: &mut Buffer, i: R, (why, then): (String, String)) {
    let lines = wrap(&why, i.width.saturating_sub(2).max(1) as usize).into_iter().map(|l| (l, TEXT)).chain([(then, DIM)]);
    for (y, (l, c)) in lines.take(i.height as usize).enumerate() {
        put(b, i.x + 1, i.y + y as u16, i.width.saturating_sub(1), Span::styled(l, s(c)))
    }
}
