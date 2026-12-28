//! The line at the top, the one at the bottom, and the icons at the left edge.
use super::*;

pub(super) fn top(b: &mut Buffer, a: &App, w: u16) {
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
        if let Some(t) = head.branch.as_ref().and_then(|b| a.log.track(b)) {
            if t.behind > 0 {
                l.push(Span::styled(format!(" ↙{}", t.behind), s(BLUE)))
            }
            if t.ahead > 0 {
                l.push(Span::styled(format!(" ↗{}", t.ahead), s(GREEN)))
            }
        }
        hot.push((from, so_far(&l), Cmd::Branches))
    }
    if let Some(u) = &a.merging.unfinished {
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

pub(super) fn strip(b: &mut Buffer, a: &App, r: R) {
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
    let l = |x: Left| (a.windows.left == Some(x) || here.left() == Some(x), here.left() == Some(x));
    let (p, v, m) = (l(Left::Project), l(Left::Review), l(Left::Commit));
    let todo = a.review.works.iter().any(|w| a.work_todo(w).1 > 0);
    let dot = |yes: bool| if yes { "•" } else { " " };
    item(2, Pane::Project, "1", "▤", p.0, p.1, " ");
    if git {
        item(4, Pane::Review, "2", "◎", v.0, v.1, if a.is_awaited() { "!" } else { dot(todo) });
        item(6, Pane::Commit, "0", "✓", m.0, m.1, dot(!a.commit.status.is_empty()));
        item(r.height.saturating_sub(3), Pane::Log, "9", "⎇", a.windows.show_git, here.area() == Area::Git, " ")
    }
}

pub(super) fn bottom(b: &mut Buffer, a: &App, r: R) {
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
    let far = if a.focus == Pane::Log && matches!(a.mode, Mode::Work) { a.log.far() } else { vec![] };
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
    let left = l.width() as u16;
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
                        let users = a.users_here().map_or(String::new(), |_| format!("{} usages   ", k(Cmd::Usages)));
                        format!("{unsaved}{what}{users}{own}F7 next   {more}")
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
        Pane::Project => "Enter open   + new   type to search   Esc editor ".into(),
        Pane::Details => "Esc editor ".into(),
    };
    let t = hint();
    let wrong = if a.focus == Pane::Editor { wrong } else { String::new() };
    // What is wrong here matters more than hints. If it is long, only the number of errors stays beside it.
    let told = if a.focus == Pane::Editor { a.mistake_here().map_or(0, |w| width(&clean(&w.what)) as u16 + 5) } else { 0 };
    let t = if told + width(&t) as u16 + width(&wrong) as u16 >= r.width { String::new() } else { t };
    let tw = width(&t) as u16 + width(&wrong) as u16;
    if told > 0 && told + tw >= r.width {
        put(b, r.width.saturating_sub(tw + 4), y, 4, Span::styled("…   ", s(DIM)))
    }
    let lw = if told > 0 { told.min(r.width.saturating_sub(tw + 1)) } else { left + 2 };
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
