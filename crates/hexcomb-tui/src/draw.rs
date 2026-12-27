//! Draws the app in a terminal. It decides how things look, never what a key does.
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

const fn c(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
const BACK: Color = c(0x101114);
const PANEL: Color = c(0x18191d);
const POPUP: Color = c(0x26282e);
const EDGE: Color = c(0x2e3138);
const RAISED: Color = c(0x474b55);
const FAINT: Color = c(0x4b4f58);
const TEXT: Color = c(0xced2da);
const DIM: Color = c(0x7d828d);
const WHITE: Color = c(0xffffff);
const BLUE: Color = c(0x5b9bf8);
const SELECT: Color = c(0x27447a);
const REST: Color = c(0x2a2d34);
const MINE: Color = c(0x1b2136);
const HONEY: Color = c(0xf5b83d);
const GREEN: Color = c(0x6cb47a);
const RED: Color = c(0xe0696b);
const RUST: Color = c(0xc98a55);
const ADDED: Color = c(0x1f3a29);
const REMOVED: Color = c(0x44272b);
const CHANGED: Color = c(0x222f49);
const EMPTY: Color = c(0x1d1e22);
const DONE: Color = c(0x1b2420);
const CLASH: Color = c(0x3d2629);
const LANES: [Color; 8] = [c(0x7fae3f), c(0x8a7bea), c(0x35a78a), c(0xc45fc0), c(0xd49a3a), c(0x4a9fe0), c(0xd96a6a), c(0x5fb8c4)];

fn s(f: Color) -> Style {
    Style::new().fg(f)
}
fn bold(f: Color) -> Style {
    s(f).add_modifier(Modifier::BOLD)
}
fn cut(t: &str, w: usize) -> String {
    if width(t) <= w {
        return t.into();
    }
    let (mut o, mut n) = (String::new(), 0);
    for g in t.graphemes(true) {
        let k = width(g);
        if n + k + 1 > w {
            break;
        }
        o.push_str(g);
        n += k
    }
    if w > 0 {
        o.push('…')
    }
    o
}
/// The same place, for the app, which knows nothing about this library.
fn area(r: R) -> hexcomb_app::Rect {
    hexcomb_app::Rect { x: r.x, y: r.y, w: r.width, h: r.height }
}
fn fit(t: &str, w: usize) -> String {
    let t = cut(t, w);
    let n = width(&t);
    format!("{t}{}", " ".repeat(w.saturating_sub(n)))
}
fn put(b: &mut Buffer, x: u16, y: u16, w: u16, l: impl Into<Line<'static>>) {
    if b.area.contains((x, y).into()) {
        b.set_line(x, y, &l.into(), w.min(b.area.right() - x));
    }
}
fn right(b: &mut Buffer, r: R, y: u16, l: Line<'static>) {
    let w = (l.width() as u16).min(r.width);
    put(b, r.right().saturating_sub(w), y, w, l)
}
fn state(k: Kind) -> Color {
    match k {
        Kind::Added => GREEN,
        Kind::New => RED,
        Kind::Deleted => DIM,
        Kind::Conflict => RED,
        _ => BLUE,
    }
}
fn letter(k: Kind) -> &'static str {
    match k {
        Kind::Added => "A",
        Kind::New => "N",
        Kind::Deleted => "D",
        Kind::Conflict => "!",
        Kind::Renamed => "R",
        Kind::Changed => "M",
    }
}
fn class(k: Class) -> Style {
    match k {
        Class::Plain => s(TEXT),
        Class::Keyword => s(c(0xd08a5b)),
        Class::Text => s(c(0x7fb07a)),
        Class::Comment => s(DIM),
        Class::Number => s(c(0x4fb3c0)),
        Class::Heading => bold(c(0xc98be0)),
        Class::Function => s(c(0x6da8f5)),
        Class::Type => s(c(0x5fb8a8)),
        Class::Constant => s(c(0xc792d8)),
        Class::Property => s(c(0xc792b8)),
        Class::Tag => s(c(0xd9b56a)),
        Class::Attribute => s(c(0xb8b06a)),
        Class::Link => s(BLUE).add_modifier(Modifier::UNDERLINED),
        Class::Punctuation => s(c(0xa9aeb8)),
    }
}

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

fn top(b: &mut Buffer, a: &App, w: u16) {
    if let Mode::Menu { root: Root::Bar(open), .. } = a.mode {
        put(b, 1, 0, 3, Span::styled("☰", s(HONEY)));
        a.pointer.hot(hexcomb_app::Rect { x: 0, y: 0, w, h: 1 }, Target::Window(a.focus));
        let mut x = 4;
        for (i, (n, _)) in menu::MENUS.iter().enumerate() {
            put(b, x, 0, w, Span::styled(format!(" {n} "), if i == open { s(WHITE).bg(SELECT) } else { s(TEXT) }));
            let nw = width(n) as u16 + 2;
            a.pointer.hot(hexcomb_app::Rect { x, y: 0, w: nw, h: 1 }, Target::Bar(i));
            x += nw
        }
        return;
    }
    let initial = a.name.chars().next().unwrap_or('H').to_uppercase().to_string();
    let mut l = vec![
        Span::styled("☰  ", s(DIM)),
        Span::styled(format!(" {initial} "), bold(BACK).bg(HONEY)),
        Span::styled(format!(" {} ", cut(&a.name, 40)), bold(TEXT)),
    ];
    let mut hot = vec![(0, 4, Cmd::Menu)];
    let so_far = |l: &[Span]| 1 + l.iter().map(|s| s.width() as u16).sum::<u16>();
    if a.repo.is_some() {
        let from = so_far(&l);
        let head = &a.log.head;
        let branch =
            head.branch.clone().unwrap_or_else(|| head.commit.map_or("no commits yet".into(), |c| format!("at {}", &c.to_string()[..8])));
        l.push(Span::styled("  ⎇ ", s(DIM)));
        l.push(Span::styled(clean(&cut(&branch, 40)), s(TEXT)));
        if let Some(t) = a.tracking.iter().find(|t| Some(&t.branch) == head.branch.as_ref()) {
            if t.behind > 0 {
                l.push(Span::styled(format!(" ↙{}", t.behind), s(BLUE)))
            }
            if t.ahead > 0 {
                l.push(Span::styled(format!(" ↗{}", t.ahead), s(GREEN)))
            }
        }
        hot.push((from, so_far(&l), Cmd::Branches))
    }
    if let Some(u) = &a.unfinished {
        let from = so_far(&l);
        let what = match u.what {
            What::Merge => "Merging",
            What::Rebase => "Rebasing",
            What::CherryPick => "Cherry-picking",
            What::Revert => "Reverting",
        };
        let left = a.conflicts().count();
        let left = if left == 0 { "nothing left to resolve".into() } else { format!("{} to resolve", count(left, "file")) };
        l.push(Span::styled(format!("   ⇄ {what} {} · {left} ", clean(&cut(&u.theirs, 30))), s(HONEY)));
        hot.push((from, so_far(&l), Cmd::Resolve))
    }
    if !a.trusted() {
        let from = so_far(&l);
        l.push(Span::styled("   Safe mode ", s(RUST)));
        hot.push((from, so_far(&l), Cmd::Trust))
    }
    let nav = a.keymap.shown(Cmd::Nav, &a.term).unwrap_or("Esc");
    let direct = a.keymap.shown(Cmd::Menu, &a.term);
    let menu = match direct {
        Some("F10") if a.term.mac => format!("{nav} M"),
        Some(k) => k.to_string(),
        None => format!("{nav} M"),
    };
    let hint = format!("Menu {menu}   Navigate {nav} ");
    let hw = width(&hint) as u16;
    // The languages' tools. They are worth more than hints, but not more than what stands before them.
    for (word, asks) in a.tool_words() {
        let from = so_far(&l);
        let word = format!("   {}{word}", if asks { "◇ " } else { "" });
        if from + width(&word) as u16 >= w {
            break;
        }
        let failed = word.ends_with("failed");
        l.push(Span::styled(
            word,
            s(if asks {
                HONEY
            } else if failed {
                RED
            } else {
                DIM
            }),
        ));
        hot.push((from, so_far(&l), Cmd::Tools))
    }
    let l = Line::from(l);
    let used = l.width() as u16 + 1;
    put(b, 1, 0, w, l);
    if used + hw + 2 < w {
        let half = w - hw + width(&menu) as u16 + 6;
        hot.extend([(w - hw, half, Cmd::Menu), (half, w, Cmd::Nav)]);
        put(b, w - hw, 0, hw, Span::styled(hint, s(DIM)))
    }
    for (from, to, c) in hot {
        a.pointer.hot(hexcomb_app::Rect { x: from, y: 0, w: to - from, h: 1 }, Target::Run(c))
    }
}

fn strip(b: &mut Buffer, a: &App, r: R) {
    let here = a.here();
    let git = a.repo.is_some();
    let mut item = |y: u16, p: Pane, key: &str, icon: &str, on: bool, focus: bool, alert: &str| {
        let st = if focus {
            s(WHITE).bg(SELECT)
        } else if on {
            s(TEXT).bg(REST)
        } else {
            s(DIM)
        };
        if y > 0 && y + 1 < r.height {
            a.pointer.hot(hexcomb_app::Rect { x: 0, y, w: 4, h: 1 }, Target::Icon(p));
            put(b, 0, y, 4, Line::from(vec![Span::styled(format!("{key} {icon}"), st), Span::styled(alert.to_string(), st.fg(HONEY))]))
        }
    };
    use hexcomb_app::Left;
    let l = |x: Left| (a.left == Some(x) || here.left() == Some(x), here.left() == Some(x));
    let (p, v, m) = (l(Left::Project), l(Left::Review), l(Left::Commit));
    let todo = a.review.works.iter().any(|w| a.work_todo(w).1 > 0);
    let dot = |yes: bool| if yes { "•" } else { " " };
    item(2, Pane::Project, "1", "▤", p.0, p.1, " ");
    if git {
        item(4, Pane::Review, "2", "◎", v.0, v.1, if a.is_awaited() { "!" } else { dot(todo) });
        item(6, Pane::Commit, "0", "✓", m.0, m.1, dot(!a.commit.status.is_empty()));
        item(r.height.saturating_sub(3), Pane::Log, "9", "⎇", a.show_git, here.area() == Area::Git, " ")
    }
}

fn bottom(b: &mut Buffer, a: &App, r: R) {
    let y = r.height.saturating_sub(1);
    let key = |k: &str| Span::styled(format!(" {k} "), s(BACK).bg(HONEY));
    let say = |t: &str| Span::styled(format!(" {t}  "), s(TEXT));
    if let Some(n) = &a.note {
        return put(b, 0, y, r.width, Span::styled(format!(" {n}"), s(HONEY)));
    }
    let keys = |name: &str, list: &[(&str, &str)]| {
        let mut l = vec![Span::styled(format!(" {name}  "), bold(HONEY))];
        for (k, t) in list {
            l.push(key(k));
            l.push(say(t))
        }
        Line::from(l)
    };
    let far = if a.focus == Pane::Log && matches!(a.mode, Mode::Work) { a.far() } else { vec![] };
    let l = match &a.mode {
        Mode::Nav { .. } => keys(
            "NAVIGATE",
            &[
                ("←↑↓→", "choose"),
                ("Enter", "go in"),
                ("1", "Project"),
                ("2", "Review"),
                ("0", "Commit"),
                ("9", "Git"),
                ("M", "menu"),
                ("/", "file"),
                ("F", "text"),
                ("A", "action"),
                ("Z", "maximise"),
                ("X", "hide"),
                ("+ -", "size"),
                ("?", "help"),
                ("Esc", "back"),
            ],
        ),
        Mode::Menu { .. } => {
            keys("MENU", &[("←→", "menus and submenus"), ("↑↓", "items"), ("Enter", "run"), ("A–Z", "jump to item"), ("Esc", "back")])
        }
        _ if !a.find.is_empty() => Line::from(vec![
            Span::styled(format!(" Search: {}", clean(&a.find)), s(HONEY)),
            Span::styled("   ↑↓ next match   Esc clear", s(DIM)),
        ]),
        _ if !far.is_empty() => {
            let far = far.into_iter().map(|(ch, c)| {
                let key = a.keymap.shown(if ch == '↓' { Cmd::ParentCommit } else { Cmd::ChildCommit }, &a.term).unwrap_or("menu");
                format!(" {ch} {} · {} · {}   {key}: go there ", cut(&clean(&c.subject), 44), cut(&clean(&c.author), 20), when(c.committed))
            });
            Line::styled(far.collect::<Vec<_>>().join("  "), s(HONEY))
        }
        _ if a.focus == Pane::Editor && a.mistake_here().is_some() => {
            let (sign, colour, what) = a.mistake_here().map_or((' ', DIM, String::new()), |w| match w.weight {
                Weight::Error => ('✗', RED, w.what),
                Weight::Warning => ('!', HONEY, w.what),
                Weight::Unused => ('·', DIM, w.what),
            });
            Line::styled(format!(" {sign} {}", clean(&what)), s(colour))
        }
        _ if a.focus == Pane::Review && a.agent_here().is_some() => {
            let x = a.agent_here().map_or((DIM, String::new()), |x| (if x.state == State::Waiting { HONEY } else { DIM }, a.says(x)));
            Line::styled(format!(" {}", x.1), s(x.0))
        }
        _ => {
            let path = a.tab().map_or(String::new(), |t| format!(" › {}", clean(&t.path).trim_start_matches('/').replace('/', " › ")));
            // Whoever reviews should know that more may come.
            let reviews =
                a.focus == Pane::Editor && a.tab().and_then(|t| t.diff()).is_some_and(|d| matches!(d.source, Source::Review { .. }));
            let agent = a.agent_here().filter(|x| reviews && x.state != State::Done);
            let mut l = Line::styled(format!(" {}{path}", a.name), s(DIM));
            if let Some(x) = agent {
                l.push_span(Span::styled(format!("   {}", a.says(x)), s(if x.state == State::Waiting { HONEY } else { GREEN })))
            }
            l
        }
    };
    put(b, 0, y, r.width, l);
    if !matches!(a.mode, Mode::Work) {
        return;
    }
    let k = |c: Cmd| a.keymap.shown(c, &a.term).unwrap_or("menu").to_string();
    let nav = k(Cmd::Nav);
    let loading = a.loading();
    let load = match loading.as_slice() {
        [] => String::new(),
        [t] => format!("⟳ {}   ", t.says()),
        [t, more @ ..] => format!("⟳ {}, and {} more   ", t.says(), more.len()),
    };
    let wrong = match a.mistakes() {
        0 => String::new(),
        n => format!("✗ {} {}   ", count(n, "error"), k(Cmd::NextError)),
    };
    let hint = || match a.focus {
        Pane::Editor => match a.tab().map(|t| (t, &t.body)) {
            Some((t, Body::Diff(d))) => {
                let what = match d.source {
                    Source::Review { .. } => "Space reviewed   C comment   ",
                    Source::Work => "Space tick   ",
                    _ => "",
                };
                let unsaved = if t.dirty() { format!("Not saved   {} save   ", k(Cmd::Save)) } else { String::new() };
                if let Some(e) = d.edit.as_ref().filter(|_| d.writes()) {
                    let c = e.buffer.caret;
                    let column = width(&e.buffer.lines()[c.line][..c.at]) + 1;
                    return format!("{unsaved}{}:{column}   F7 next   Esc done editing ", c.line + 1);
                }
                if d.data.papers.is_some() {
                    format!("{what}Enter whole row   F7 next   {} open   U columns   {nav} navigate ", k(Cmd::EditSource))
                } else {
                    let own = a.can_take_back(d);
                    let own = if own { format!("{} edit   {} roll back   ", k(Cmd::EditHere), k(Cmd::TakeBack)) } else { String::new() };
                    {
                        let more = if r.width < 150 { String::new() } else { format!("U columns   {nav} navigate ") };
                        format!("{unsaved}{what}{own}F7 next   {more}")
                    }
                }
            }
            Some((_, Body::File(f))) if let Some(v) = &f.table => {
                let line = f.buffer.caret.line;
                let row = v.paper.spot(line).map_or(String::new(), |s| format!("{}   ", cut(&clean(&s), 40)));
                let enter = if v.paper.number(line).is_some() { "Enter whole row   " } else { "" };
                format!("{row}{enter}{}   {nav} navigate ", v.kind.name())
            }
            Some((_, Body::File(f))) => {
                let p = f.buffer.caret;
                let col = width(&f.buffer.lines()[p.line][..p.at]) + 1;
                let warn = if f.clash { "Changed on disk   " } else { "" };
                format!(
                    "{warn}{}{}:{col}   {}   {nav} navigate ",
                    f.why.map_or(String::new(), |_| "Read only   ".into()),
                    p.line + 1,
                    f.language.map_or("Text", |l| l.name())
                )
            }
            Some((_, Body::Merge(m))) => {
                let left = m.merge.open();
                let left = if left == 0 { String::new() } else { format!("{left} left   ") };
                let short = r.width < 110;
                let (write, save) = (k(Cmd::WritePart), k(Cmd::Save));
                if short {
                    format!("{left}Y T B {write}   F8 next   {save} save ")
                } else {
                    format!("{left}Y yours   T theirs   B both   {write} write   F8 next   {save} save   U columns ")
                }
            }
            None => format!("{nav} navigate "),
        },
        Pane::Log => format!("{}   Enter files   Tab next   Esc editor ", count(a.log.graph.len(), "commit")),
        Pane::Files => "Enter compare   Tab next   Esc editor ".into(),
        Pane::Branches => "Enter find in log   Shift+F10 actions   Tab next   Esc editor ".into(),
        Pane::Review => "Enter open   Space reviewed   Shift+F10 actions   F8 next to review ".into(),
        Pane::Commit if a.conflicts().next().is_some() => "Enter resolve or compare   Space tick   Shift+F10 actions   Esc editor ".into(),
        Pane::Commit => "Space tick   Enter compare   Tab message   Esc editor ".into(),
        Pane::Message => "Tab buttons   Esc editor ".into(),
        Pane::Project => "Enter open   type to search   Esc editor ".into(),
        Pane::Details => "Esc editor ".into(),
    };
    let t = hint();
    let wrong = if a.focus == Pane::Editor { wrong } else { String::new() };
    let path = a.tab().map_or(0, |t| width(&t.path) + 3 * t.path.matches('/').count()) as u16 + width(&a.name) as u16 + 5;
    // What is wrong here matters more than hints. If it is long, only the number of errors stays beside it.
    let told = if a.focus == Pane::Editor { a.mistake_here().map_or(0, |w| width(&clean(&w.what)) as u16 + 5) } else { 0 };
    let t = if told + width(&t) as u16 + width(&wrong) as u16 >= r.width { String::new() } else { t };
    let tw = width(&t) as u16 + width(&wrong) as u16;
    if told > 0 && told + tw >= r.width {
        put(b, r.width.saturating_sub(tw + 4), y, 4, Span::styled("…   ", s(DIM)))
    }
    let lw = if told > 0 { told.min(r.width.saturating_sub(tw + 1)) } else { path };
    let ends = |w: u16| r.width.saturating_sub(w);
    let used = if tw + lw < r.width { tw } else { 0 };
    if used > 0 {
        let at = ends(tw);
        a.pointer.hot(area(R::new(at, y, width(&wrong) as u16, 1)), Target::Run(Cmd::NextError));
        put(b, at, y, tw, vec![Span::styled(wrong, s(RED)), Span::styled(t, s(DIM))])
    }
    // What is loading matters more than hints, so it takes their place where there is no room for both.
    if !load.is_empty() {
        let w = width(&load) as u16;
        let at = if used + lw + w < r.width { ends(used + w) } else { ends(w) };
        put(b, at, y, r.width - at, Span::raw(" ".repeat((r.width - at) as usize * usize::from(at == ends(w)))));
        put(b, at, y, w, Span::styled(load, s(HONEY)));
        a.pointer.hot(area(R::new(at, y, w, 1)), Target::Run(Cmd::Tasks))
    }
}

fn row(b: &mut Buffer, r: R, y: usize, on: bool, focus: bool, l: impl Into<Line<'static>>) {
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
fn pane(b: &mut Buffer, a: &mut App, p: Pane, r: R, hides: bool) -> Option<(u16, u16)> {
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
            for (y, k) in a.tree_list.view(a.tree.len(), h).enumerate() {
                let t = &a.tree[k];
                spot(a, p, i, y, k, t.dir.then_some(t.depth as u16 * 2));
                let col = match a.colour_of(&t.path) {
                    None => TEXT,
                    Some(None) => RUST,
                    Some(Some(k)) => state(k),
                };
                let mut l = vec![
                    Span::styled(format!("{}{} ", "  ".repeat(t.depth), if t.dir { if t.open { "▾" } else { "▸" } } else { " " }), s(DIM)),
                    Span::styled(if t.dir { "▪ " } else { "  " }, s(DIM)),
                ];
                l.extend(marked(&t.name, &find, s(col)));
                row(b, i, y, k == a.tree_list.sel, focus, l)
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
            let n = a.branch_rows.len();
            for (y, k) in a.branch_list.view(n, h).enumerate() {
                spot(a, p, i, y, k, matches!(a.branch_rows[k], BranchRow::Group(..)).then_some(0));
                let l = branch_row(a, a.branch_rows[k], w, &find);
                row(b, i, y, k == a.branch_list.sel, focus, l)
            }
        }
        Pane::Log => log(b, a, i, focus, &find),
        Pane::Files => {
            if a.file_rows.is_empty()
                && let Some(c) = a.selected_commit()
            {
                quiet(b, if a.details.contains_key(&c.id) { "No changed files" } else { "Loading…" })
            }
            let range = a.file_list.view(a.file_rows.len(), h);
            let kinds: Option<&Vec<FileChange>> = a.selected_commit().and_then(|c| a.details.get(&c.id));
            for (y, k) in range.enumerate() {
                let t = &a.file_rows[k];
                spot(a, p, i, y, k, None);
                let mut l = vec![Span::raw("  ".repeat(t.depth))];
                file_name(&mut l, t, kinds.and_then(|d| d.get(t.files[0])).filter(|_| t.leaf).map(|f| f.kind), &find);
                row(b, i, y, k == a.file_list.sel, focus, l)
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
            Span::styled(if a.is_closed(k) { "▸ " } else { "▾ " }, s(DIM)),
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
            let t = a.tracking.iter().find(|t| v.kind == RefKind::Local && t.branch == v.name);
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
        let Some(c) = a.commit_at(k) else { continue };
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
    let Some(c) = a.selected_commit() else { return };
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
    a.message_top = a.message_top.min(l.len().saturating_sub(i.height as usize));
    for (y, (t, st)) in l.into_iter().skip(a.message_top).take(i.height as usize).enumerate() {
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

/// A stand-in for a symbol that the fonts of the classic Windows console don't have.
pub fn plainer(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "☰" | "▤" => "≡",
        "◎" | "◇" => "◊",
        "◆" => "♦",
        "◉" => "○",
        "⎇" => "├",
        "✓" => "√",
        "✗" => "x",
        "↻" => "»",
        "✎" => "¶",
        "⌕" => "»",
        "⟳" => "~",
        "⏎" => "¶",
        "⋯" => "…",
        "↗" => "↑",
        "↙" => "↓",
        "▎" => "▌",
        _ => return None,
    })
}

/// The nearest colour in the 256-colour palette, for terminals that don't show full colour.
pub fn simpler(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    let steps = [0u8, 95, 135, 175, 215, 255];
    let near = |v: u8| (0..6).min_by_key(|i| steps[*i].abs_diff(v)).unwrap();
    let far = |x: [u8; 3]| [r, g, b].iter().zip(x).map(|(a, b)| (a.abs_diff(b) as u32).pow(2)).sum::<u32>();
    let (x, y, z) = (near(r), near(g), near(b));
    let grey = ((r as u32 + g as u32 + b as u32) / 3).saturating_sub(3) / 10;
    let grey = grey.min(23) as u8;
    let v = 8 + grey * 10;
    if far([v, v, v]) < far([steps[x], steps[y], steps[z]]) {
        Color::Indexed(232 + grey)
    } else {
        Color::Indexed((16 + 36 * x + 6 * y + z) as u8)
    }
}
