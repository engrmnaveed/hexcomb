//! A comparison, in two columns or in one, with what is marked, commented and written in it.
use super::*;

pub(super) fn compare(b: &mut Buffer, a: &mut App, i: R, focus: bool) -> Option<(u16, u16)> {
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
            DiffLine::Users(u) => {
                let Some(u) = d.users.get(*u).map(|x| (*u, x)) else { continue };
                a.pointer.hot(area(R::new(i.x, yy, i.width, 1)), Target::Users(u.0));
                if here {
                    b.set_style(R::new(i.x, yy, i.width, 1), Style::new().bg(SELECT))
                }
                // It starts where the function below it does.
                let line = if u.1.gone { d.data.old.line(u.1.line) } else { d.data.new.line(u.1.line) };
                let deep = width(&line[..line.len() - line.trim_start().len()]).saturating_sub(t_side);
                let x = digits as u16 + 2 + if two { 0 } else { before } + deep.min(w / 3) as u16;
                let colour = if u.1.alarming() { HONEY } else { DIM };
                if two {
                    let bar = Span::styled(if here { "▌" } else { "│" }, s(if here { HONEY } else { EDGE }));
                    put(b, i.x + (w as u16 - between) / 2, yy, 1, bar)
                }
                put(b, i.x + x, yy, i.width.saturating_sub(x), Span::styled(d.users_say(k).unwrap_or_default(), s(colour)));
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
