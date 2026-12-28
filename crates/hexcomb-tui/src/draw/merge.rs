//! The window for conflicts: yours, theirs and the result.
use super::*;

/// Who a line of a merge belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Ours,
    Result,
    Theirs,
}

/// Three versions next to each other: ours, the result and theirs. In a narrow window, one after the other.
pub(super) fn merge(b: &mut Buffer, a: &mut App, i: R, focus: bool) {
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
