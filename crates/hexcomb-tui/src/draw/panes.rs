//! The windows with lists: project, review, commit, log, branches, files and details, each with its frame.
use super::*;

pub(super) fn row(b: &mut Buffer, r: R, y: usize, on: bool, focus: bool, l: impl Into<Line<'static>>) {
    let y = r.y + y as u16;
    if on {
        b.set_style(R::new(r.x, y, r.width, 1), Style::new().bg(if focus { SELECT } else { REST }))
    }
    put(b, r.x, y, r.width, l)
}

/// Marks typed search letters inside a name.
fn marked(t: &str, find: &str, st: Style) -> Vec<Span<'static>> {
    let low = t.to_lowercase();
    if !find.is_empty()
        && low.len() == t.len()
        && let Some(i) = low.find(&find.to_lowercase())
    {
        let e = i + find.to_lowercase().len();
        if t.is_char_boundary(i) && t.is_char_boundary(e) {
            return vec![
                Span::styled(t[..i].to_string(), st),
                Span::styled(t[i..e].to_string(), s(BACK).bg(HONEY)),
                Span::styled(t[e..].to_string(), st),
            ];
        }
    }
    vec![Span::styled(t.to_string(), st)]
}

/// Draws one window. Returns where the text cursor belongs, if it is in there.
pub(super) fn pane(b: &mut Buffer, a: &mut App, p: Pane, r: R, hides: bool) -> Option<(u16, u16)> {
    let focus = a.focus == p && !matches!(a.mode, Mode::Nav { .. }) && a.dialog.is_none();
    let head = if focus { bold(TEXT) } else { s(DIM) };
    let left = match p {
        Pane::Branches => vec![Span::styled(" Git ", bold(TEXT)), Span::styled(" Branches ", head)],
        Pane::Editor => tabs(a, r, focus),
        _ => vec![Span::styled(format!(" {} ", p.title()), head)],
    };
    if p != Pane::Editor || a.tabs.is_empty() {
        let w = left.iter().map(|s| s.width() as u16).sum::<u16>().min(r.width.saturating_sub(2));
        a.pointer.hot(area(R::new(r.x + 1, r.y, w, 1)), Target::Title(p))
    }
    // What stands at the right of the title, and what a click on each part does.
    let mut ends: Vec<(Span, Option<Target>)> = vec![];
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(s(if focus { BLUE } else { EDGE }))
        .style(Style::new().bg(PANEL))
        .title(Line::from(left));
    if p == Pane::Log && r.width > 40 {
        let f = &a.log.filter;
        let chip = |n: &str, v: &str| {
            if v.is_empty() {
                Span::styled(format!(" {n} ▾ "), s(DIM))
            } else {
                Span::styled(format!(" {n}: {} ", cut(&clean(v), 18)), s(HONEY))
            }
        };
        let days = f.days.map_or(String::new(), |d| if d == 1 { "last day".into() } else { format!("last {d} days") });
        if r.width > 80 || !f.is_empty() {
            ends.extend([
                (chip("Text", &f.text), Some(Target::Run(Cmd::FilterText))),
                (chip("Branch", &f.branch), Some(Target::Run(Cmd::FilterBranch))),
                (chip("User", &f.user), Some(Target::Run(Cmd::FilterUser))),
                (chip("Date", &days), Some(Target::Run(Cmd::FilterDays))),
                (chip("Path", &f.path), Some(Target::Run(Cmd::FilterPath))),
            ])
        }
    }
    if p == Pane::Commit && !a.commit.status.is_empty() {
        let n = a.commit.status.iter().filter(|s| s.staged).count();
        ends.push((Span::styled(format!(" {n} of {} ticked ", a.commit.status.len()), s(DIM)), None))
    }
    if hides {
        ends.push((Span::styled(" × ", s(DIM)), Some(Target::Hide(p.area()))))
    }
    if !ends.is_empty() {
        let mut x = r.right().saturating_sub(1 + ends.iter().map(|e| e.0.width() as u16).sum::<u16>());
        for (t, to) in &ends {
            let w = t.width() as u16;
            if let Some(to) = to
                && x > r.x
            {
                a.pointer.hot(area(R::new(x, r.y, w, 1)), *to)
            }
            x += w
        }
        block = block.title(Line::from(ends.into_iter().map(|e| e.0).collect::<Vec<_>>()).right_aligned())
    }
    let i = block.inner(r);
    block.render(r, b);
    if i.width < 4 || i.height == 0 {
        return None;
    }
    let (w, h) = (i.width as usize, i.height as usize);
    let find = if a.focus == p { a.find.clone() } else { String::new() };
    let quiet = |b: &mut Buffer, t: &str| {
        for (y, l) in wrap(t, w.saturating_sub(2)).into_iter().take(h).enumerate() {
            put(b, i.x + 1, i.y + y as u16, i.width.saturating_sub(1), Span::styled(l, s(DIM)))
        }
    };
    match p {
        Pane::Project => {
            for (y, k) in a.project.list.view(a.project.tree.len(), h).enumerate() {
                let t = &a.project.tree[k];
                spot(a, p, i, y, k, t.dir.then_some(t.depth as u16 * 2));
                let col = match a.project.colour_of(&t.path) {
                    None => TEXT,
                    Some(None) => RUST,
                    Some(Some(k)) => state(k),
                };
                let mut l = vec![
                    Span::styled(format!("{}{} ", "  ".repeat(t.depth), if t.dir { if t.open { "▾" } else { "▸" } } else { " " }), s(DIM)),
                    Span::styled(if t.dir { "▪ " } else { "  " }, s(DIM)),
                ];
                l.extend(marked(&t.name, &find, s(col)));
                row(b, i, y, k == a.project.list.sel, focus, l)
            }
        }
        Pane::Review => {
            if let Some(e) = &a.review.problem {
                quiet(b, e)
            } else if !a.review.loaded {
                quiet(b, "Looking for work to review…")
            }
            let n = a.review.rows.len();
            for (y, k) in a.review.list.view(n, h).enumerate() {
                let on = k == a.review.list.sel;
                let folds = matches!(a.review.rows[k], ReviewRow::Work(w) if !a.review.works[w].files.is_empty());
                spot(a, p, i, y, k, folds.then_some(0));
                work_row(b, a, i, y, a.review.rows[k], on, focus, &find)
            }
        }
        Pane::Commit => {
            if a.commit.rows.is_empty() {
                quiet(b, if a.commit.loaded { "Nothing to commit. All your work is saved in Git." } else { "Looking for changes…" })
            }
            for (y, k) in a.commit.list.view(a.commit.rows.len(), h).enumerate() {
                let t = &a.commit.rows[k];
                spot(a, p, i, y, k, Some(t.depth as u16 * 2));
                let clash = t.leaf && a.commit.status[t.files[0]].kind == Kind::Conflict;
                let (tick, col) = match a.tick_of(&t.files) {
                    _ if clash => ("[!] ", RED),
                    Tick::On => ("[✓] ", GREEN),
                    Tick::Part => ("[–] ", HONEY),
                    Tick::Off => ("[ ] ", DIM),
                };
                let mut l = vec![Span::raw("  ".repeat(t.depth)), Span::styled(tick, s(col))];
                file_name(&mut l, t, t.leaf.then(|| a.commit.status[t.files[0]].kind), &find);
                row(b, i, y, k == a.commit.list.sel, focus, l)
            }
        }
        Pane::Message => return message(b, a, i, focus),
        Pane::Branches => {
            if a.repo.is_none() {
                quiet(b, "This folder isn't a Git project.")
            }
            let n = a.log.branch_rows.len();
            for (y, k) in a.log.branch_list.view(n, h).enumerate() {
                spot(a, p, i, y, k, matches!(a.log.branch_rows[k], BranchRow::Group(..)).then_some(0));
                let l = branch_row(a, a.log.branch_rows[k], w, &find);
                row(b, i, y, k == a.log.branch_list.sel, focus, l)
            }
        }
        Pane::Log => log(b, a, i, focus, &find),
        Pane::Files => {
            if a.log.file_rows.is_empty()
                && let Some(c) = a.log.selected_commit()
            {
                quiet(b, if a.log.details.contains_key(&c.id) { "No changed files" } else { "Loading…" })
            }
            let range = a.log.file_list.view(a.log.file_rows.len(), h);
            let kinds: Option<&Vec<FileChange>> = a.log.selected_commit().and_then(|c| a.log.details.get(&c.id));
            for (y, k) in range.enumerate() {
                let t = &a.log.file_rows[k];
                spot(a, p, i, y, k, None);
                let mut l = vec![Span::raw("  ".repeat(t.depth))];
                file_name(&mut l, t, kinds.and_then(|d| d.get(t.files[0])).filter(|_| t.leaf).map(|f| f.kind), &find);
                row(b, i, y, k == a.log.file_list.sel, focus, l)
            }
        }
        Pane::Details => details(b, a, i),
        Pane::Editor => return editor(b, a, i, focus),
    }
    None
}

/// Says where a row is, and where its triangle or box is, if it has one.
fn spot(a: &App, p: Pane, i: R, y: usize, k: usize, fold: Option<u16>) {
    let y = i.y + y as u16;
    a.pointer.hot(area(R::new(i.x, y, i.width, 1)), Target::Row(p, k));
    if let Some(x) = fold {
        let x = x.min(i.width);
        a.pointer.hot(area(R::new(i.x + x, y, (i.width - x).min(if p == Pane::Commit { 4 } else { 2 }), 1)), Target::Fold(p, k))
    }
}

fn file_name(l: &mut Vec<Span<'static>>, t: &hexcomb_app::TreeRow, kind: Option<Kind>, find: &str) {
    match kind {
        Some(k) => {
            l.push(Span::styled(format!("{} ", letter(k)), s(state(k))));
            l.extend(marked(&t.label, find, s(state(k))))
        }
        None => {
            l.push(Span::styled("▾ ", s(DIM)));
            l.extend(marked(&t.label, find, s(TEXT)));
            l.push(Span::styled(format!("  {}", count(t.files.len(), "file")), s(DIM)))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn work_row(b: &mut Buffer, a: &App, r: R, y: usize, at: ReviewRow, on: bool, focus: bool, find: &str) {
    let w = r.width as usize;
    match at {
        ReviewRow::Work(k) => {
            let v = &a.review.works[k];
            let (all, left) = a.work_todo(v);
            let mut end = vec![];
            let notes = a.comments_on(&v.branch);
            if notes > 0 {
                end.push(Span::styled(format!("✎{notes} "), s(HONEY)))
            }
            let agent = a.agent_of(v).map(|x| x.state);
            // The name tells agents apart, so if there is no room for everything, the words after it get shorter.
            let (long, short, look) = if v.problem.is_some() {
                ("can't be read ".into(), "✗ ".into(), s(RED))
            } else if agent == Some(State::Waiting) {
                ("waits for you ".into(), "waits ".into(), bold(HONEY))
            } else if all == 0 {
                ("no changes ".into(), String::new(), s(DIM))
            } else if left == 0 {
                ("✓ reviewed ".into(), "✓ ".into(), s(GREEN))
            } else {
                (format!("{left} to review "), format!("{left} "), s(HONEY))
            };
            let taken = width(&clean(&v.branch)) + 5 + end.iter().map(Span::width).sum::<usize>();
            end.push(Span::styled(if taken + width(&long) <= w { long } else { short }, look));
            let wrong: usize = v.broken.values().sum();
            if wrong > 0 {
                end.insert(0, Span::styled(format!("✗{wrong} "), s(RED)))
            }
            let end = Line::from(end);
            let room = w.saturating_sub(end.width() + 5);
            let mark = if v.files.is_empty() {
                "  "
            } else if a.review.open.contains(&v.branch) {
                "▾ "
            } else {
                "▸ "
            };
            let mut l = vec![
                Span::styled(mark, s(DIM)),
                match agent {
                    Some(State::Waiting) => Span::styled("! ", bold(HONEY)),
                    Some(State::Working) => Span::styled("▶ ", s(GREEN)),
                    _ if v.folder.is_some() => Span::styled("◆ ", s(BLUE)),
                    _ => Span::styled("⎇ ", s(DIM)),
                },
            ];
            l.extend(marked(&cut(&clean(&v.branch), room), find, bold(TEXT)));
            row(b, r, y, on, focus, l);
            right(b, r, r.y + y as u16, end)
        }
        ReviewRow::File(k, f) => {
            let (file, prints) = &a.review.works[k].files[f];
            let (all, left) = a.todo(prints);
            let mut end = Line::from(if left == 0 {
                Span::styled("✓ ", s(GREEN))
            } else {
                Span::styled(format!("{left}{} ", if left == all { String::new() } else { format!(" of {all}") }), s(HONEY))
            });
            if let Some(n) = a.review.works[k].broken.get(&file.path) {
                end.spans.insert(0, Span::styled(format!("✗{n} "), s(RED)))
            }
            let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
            let mut l = vec![Span::raw("    "), Span::styled(format!("{} ", letter(file.kind)), s(state(file.kind)))];
            let room = w.saturating_sub(8 + end.width());
            let name = cut(&clean(name), room);
            let rest = room.saturating_sub(width(&name) + 2);
            l.extend(marked(&name, find, s(if left == 0 { DIM } else { state(file.kind) })));
            if rest > 3 {
                l.push(Span::styled(format!("  {}", cut(&clean(dir), rest)), s(FAINT)))
            }
            row(b, r, y, on, focus, l);
            right(b, r, r.y + y as u16, end)
        }
    }
}

fn branch_row(a: &App, r: BranchRow, w: usize, find: &str) -> Vec<Span<'static>> {
    match r {
        BranchRow::Head => vec![Span::styled("  HEAD (Current Branch)", s(TEXT))],
        BranchRow::Group(k, n) => vec![
            Span::styled(if a.log.is_closed(k) { "▸ " } else { "▾ " }, s(DIM)),
            Span::styled(
                match k {
                    RefKind::Local => "Local",
                    RefKind::Remote => "Remote",
                    RefKind::Tag => "Tags",
                },
                s(TEXT),
            ),
            Span::styled(format!("  {n}"), s(FAINT)),
        ],
        BranchRow::Branch(x) => {
            let v = &a.log.refs[x];
            let head = v.kind == RefKind::Local && a.log.head.branch.as_ref() == Some(&v.name);
            let t = Some(v).filter(|v| v.kind == RefKind::Local).and_then(|v| a.log.track(&v.name));
            let cap = |n: u32| if n > 99 { "99+".to_string() } else { n.to_string() };
            let down = t.filter(|t| t.behind > 0).map_or(String::new(), |t| format!(" ↙{}", cap(t.behind)));
            let up = t.filter(|t| t.ahead > 0).map_or(String::new(), |t| format!(" ↗{}", cap(t.ahead)));
            let mut l = vec![Span::styled(
                if head {
                    "  ◆ "
                } else if v.kind == RefKind::Tag {
                    "  ⌂ "
                } else {
                    "  ⎇ "
                },
                s(if head { HONEY } else { DIM }),
            )];
            l.extend(marked(&cut(&clean(&v.name), w.saturating_sub(4 + width(&down) + width(&up))), find, s(TEXT)));
            l.push(Span::styled(down, s(BLUE)));
            l.push(Span::styled(up, s(GREEN)));
            l
        }
    }
}

fn log(b: &mut Buffer, a: &mut App, i: R, focus: bool, find: &str) {
    let (w, h, n) = (i.width as usize, i.height as usize, a.log.graph.len());
    if n == 0 {
        let t = if let Some(e) = &a.log.problem {
            e.clone()
        } else if a.repo.is_none() {
            "This folder isn't a Git project.".into()
        } else if a.log.busy {
            "Searching…".into()
        } else if !a.log.filter.is_empty() {
            "No commits match this filter.".into()
        } else if a.log.loaded {
            "No commits here yet.".into()
        } else {
            "Loading history…".into()
        };
        return put(b, i.x + 1, i.y, i.width.saturating_sub(1), Span::styled(cut(&t, w - 1), s(DIM)));
    }
    let range = a.log.list.view(n, h);
    let cells = a.log.graph.cells(&a.log.history, range.clone());
    let gw = cells.iter().map(Vec::len).max().unwrap_or(1).min(if w > 110 { 24 } else { 12 }) + 2;
    let (aw, dw) = (if w >= 84 { 17 } else { 0 }, if w >= 60 { 23 } else { 0 });
    let head = a.log.head.commit.and_then(|c| a.log.history.row(c));
    for (y, k) in range.enumerate() {
        spot(a, Pane::Log, i, y, k, None);
        let Some(c) = a.log.commit_at(k) else { continue };
        let at = a.log.graph.row(k);
        let on = k == a.log.list.sel;
        if !on && a.log.mine.get(at) == Some(&true) {
            b.set_style(R::new(i.x, i.y + y as u16, i.width, 1), Style::new().bg(MINE))
        }
        let mut l: Vec<Span> = vec![Span::raw(" ")];
        let mut used = 1;
        for (n, x) in cells[y].iter().take(gw - 2).enumerate() {
            if x.to != NOWHERE {
                // The arrow belongs to the line that starts in the row above, or ends in the row below.
                let from = if x.ch == '↓' { k.saturating_sub(1) } else { k + 1 };
                let at = R::new(i.x + 1 + n as u16, i.y + y as u16, 2, 1).intersection(i);
                a.pointer.hot(area(at), Target::Jump(from, x.to));
                l.push(Span::styled(x.ch.to_string(), bold(LANES[x.lane as usize % LANES.len()])));
                used += 1;
                continue;
            }
            l.push(Span::styled(
                if x.ch == '●' && head == Some(at) { '◉' } else { x.ch }.to_string(),
                s(LANES[x.lane as usize % LANES.len()]),
            ));
            used += 1
        }
        l.push(Span::raw(" ".repeat(gw.saturating_sub(used))));
        let room = w.saturating_sub(gw + aw + dw + 1);
        let tags = a.log.labels.get(&at).map_or(String::new(), |t| cut(&format!("⌂ {}", t.join(", ")), (room / 2).min(34)));
        let tw = if tags.is_empty() { 0 } else { width(&tags) + 2 };
        let subject = cut(&clean(&c.subject), room.saturating_sub(tw));
        let pad = room.saturating_sub(tw + width(&subject));
        let quiet = s(if on { TEXT } else { DIM });
        l.extend(marked(&subject, find, s(TEXT)));
        l.push(Span::raw(" ".repeat(pad)));
        if tw > 0 {
            l.push(Span::styled(format!(" {tags} "), s(HONEY)))
        }
        if aw > 0 {
            l.push(Span::styled(format!(" {}", fit(&clean(&c.author), aw - 1)), quiet))
        }
        if dw > 0 {
            l.push(Span::styled(format!(" {}", fit(&when(c.committed), dw - 1)), quiet))
        }
        row(b, i, y, on, focus, l)
    }
}

fn details(b: &mut Buffer, a: &mut App, i: R) {
    let Some(c) = a.log.selected_commit() else { return };
    let w = (i.width as usize).saturating_sub(2).max(1);
    let mut l: Vec<(String, Style)> = wrap(&c.subject, w).into_iter().map(|t| (t, bold(TEXT))).collect();
    l.push(Default::default());
    if !c.body.is_empty() {
        l.extend(wrap(&c.body, w).into_iter().map(|t| (t, s(TEXT))));
        l.push(Default::default())
    }
    l.extend(
        wrap(&format!("{} {} <{}> on {}", &c.id.to_string()[..10], c.author, c.email, full_date(c.authored)), w)
            .into_iter()
            .map(|t| (t, s(DIM))),
    );
    if c.committer != c.author || (c.committed - c.authored).abs() > 60 {
        l.extend(wrap(&format!("committed by {} on {}", c.committer, full_date(c.committed)), w).into_iter().map(|t| (t, s(FAINT))))
    }
    if let Some(t) = a.log.history.row(c.id).and_then(|r| a.log.labels.get(&r)) {
        l.extend(wrap(&t.join(", "), w).into_iter().map(|t| (t, s(HONEY))))
    }
    a.log.message_top = a.log.message_top.min(l.len().saturating_sub(i.height as usize));
    for (y, (t, st)) in l.into_iter().skip(a.log.message_top).take(i.height as usize).enumerate() {
        put(b, i.x + 1, i.y + y as u16, i.width.saturating_sub(1), Span::styled(t, st))
    }
}

fn message(b: &mut Buffer, a: &mut App, i: R, focus: bool) -> Option<(u16, u16)> {
    let m = &a.commit;
    let h = i.height.saturating_sub(1).max(1);
    let caret = m.message.caret;
    let top = (caret.line + 1).saturating_sub(h as usize);
    let side = (width(&m.message.lines()[caret.line][..caret.at]) + 3).saturating_sub(i.width as usize);
    if m.message.lines().iter().all(|l| l.is_empty()) {
        put(b, i.x + 1, i.y, i.width.saturating_sub(1), Span::styled("What did you change, and why?", s(FAINT)))
    }
    let sel = m.message.selection();
    for (y, l) in m.message.lines().iter().enumerate().skip(top).take(h as usize) {
        a.pointer.hot(area(R::new(i.x + 1, i.y + (y - top) as u16, i.width.saturating_sub(1), 1)), Target::Text(Pane::Message, y, side));
        code(b, R::new(i.x + 1, i.y + (y - top) as u16, i.width.saturating_sub(1), 1), l, &[], side, &selected(sel, y, l), s(TEXT))
    }
    if i.height > 1 {
        let y = i.bottom().saturating_sub(1);
        let btn = |t: String, me: Spot| {
            Span::styled(format!(" {t} "), if focus && m.spot == me { s(WHITE).bg(SELECT) } else { s(TEXT).bg(REST) })
        };
        let mut x = i.x;
        for (t, me) in [
            (btn(format!("[{}] Amend", if m.amend { "✓" } else { " " }), Spot::Amend), Spot::Amend),
            (btn("Commit".into(), Spot::Commit), Spot::Commit),
            (btn(if i.width < 44 { "Push".into() } else { "Commit and Push".into() }, Spot::Push), Spot::Push),
        ] {
            let w = (t.width() as u16).min(i.right().saturating_sub(x));
            put(b, x, y, w, t);
            a.pointer.hot(area(R::new(x, y, w, 1)), Target::Control(me));
            x += w + 1
        }
    }
    (focus && m.spot == Spot::Text)
        .then(|| (i.x + 1 + (width(&m.message.lines()[caret.line][..caret.at]) - side) as u16, i.y + (caret.line - top) as u16))
}
