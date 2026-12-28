//! Whatever opens over the windows: menus, lists to choose from, questions, help and whole rows.
use super::*;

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

pub(super) fn menus(b: &mut Buffer, a: &App, root: Root, path: &[usize], panes: &[(Pane, hexcomb_app::Rect)]) {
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

pub(super) fn pick(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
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

/// Finding in files, and with `replacing` a second line for what comes in the place of what was found.
pub(super) fn finder(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
    let f = &a.finder;
    let title = match (f.replacing, f.file()) {
        (false, _) => " Find in Files ".to_string(),
        (true, None) => " Replace in Files ".into(),
        (true, Some(id)) => {
            let t = a.tabs.iter().find(|t| t.id == id).map_or(String::new(), |t| cut(&t.title, 40));
            format!(" Replace in {t} ")
        }
    };
    let i = popup(b, a, centred(full, (full.width * 8 / 10).clamp(60, 150), (full.height * 7 / 10).max(12)), &title);
    if i.height < 5 {
        return None;
    }
    let here = |s: Stop| f.replacing && f.stop == s;
    let walks = here(Stop::Switches);
    let sw = |t: &str, on: bool| {
        let st = if on { s(WHITE).bg(SELECT) } else { s(if walks { TEXT } else { DIM }) };
        Span::styled(format!(" {t} "), if walks { st.add_modifier(Modifier::UNDERLINED) } else { st })
    };
    let flags = Line::from(vec![sw("Cc", f.query.case), sw("W", f.query.word), sw(".*", f.query.regex)]);
    let fw = flags.width() as u16;
    put(b, i.x + 1, i.y, 2, Span::styled("⌕", s(HONEY)));
    let what = R::new(i.x + 3, i.y, i.width.saturating_sub(fw + 5), 1);
    a.pointer.hot(area(what), Target::Typing(Stop::What));
    let mut at = field(b, what, &f.field, !f.replacing || here(Stop::What));
    let mut x = i.right().saturating_sub(fw);
    for (n, t) in flags.spans.iter().enumerate() {
        a.pointer.hot(area(R::new(x, i.y, t.width() as u16, 1)), Target::Switch(n as u8));
        x += t.width() as u16
    }
    right(b, R::new(i.x, i.y, i.width, 1), i.y, flags);
    let mut y = i.y + 1;
    let swap = f.replacing.then(|| f.swap());
    if f.replacing {
        put(b, i.x + 1, y, 2, Span::styled("→", s(HONEY)));
        let with = R::new(i.x + 3, y, i.width.saturating_sub(4), 1);
        a.pointer.hot(area(with), Target::Typing(Stop::With));
        if f.with.value().is_empty() {
            put(b, with.x + 1, y, with.width, Span::styled("Nothing, so what was found goes away", s(FAINT)))
        }
        at = field(b, with, &f.with, here(Stop::With)).or(at);
        y += 1
    }
    let wrong = swap.as_ref().and_then(|w| w.as_ref().err()).filter(|_| !f.query.text.is_empty());
    let info = if let Some(p) = f.problem.as_ref().or(wrong) {
        Span::styled(format!(" {} ", clean(p)), s(RED))
    } else if f.busy {
        Span::styled(format!(" Searching… {} so far ", f.hits.len()), s(HONEY))
    } else if f.replacing {
        let n = f.chosen().count();
        let lines = if n == f.hits.len() { count(n, "line") } else { format!("{n} of {}", count(f.hits.len(), "line")) };
        Span::styled(
            match f.stop {
                Stop::Switches => " C matches capitals, W finds whole words, X takes the text as a pattern ".to_string(),
                _ if f.query.text.is_empty() => " Type what goes. Tab leads to what comes instead, to the list and to the switches ".into(),
                _ if f.hits.is_empty() => " Nothing found ".into(),
                Stop::What => format!(" {lines}. Enter goes on to what comes instead "),
                Stop::With => format!(" {lines}. Enter replaces, and Tab goes to the list "),
                Stop::Hits => format!(" {lines}. Space leaves one out, A all of them. Enter replaces "),
            },
            s(DIM),
        )
    } else if f.query.text.is_empty() {
        Span::styled(" Tab changes: match case, whole words, pattern ", s(DIM))
    } else {
        Span::styled(
            format!(
                " {} in {}{} ",
                count(f.total.hits, "match").replace("matchs", "matches"),
                count(f.total.files, "file"),
                if f.total.more { ". There are more, so try a longer text" } else { ". Ctrl+R replaces" }
            ),
            s(DIM),
        )
    };
    put(b, i.x, y, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
    put(b, i.x + 2, y, i.width.saturating_sub(2), info);
    let list = R::new(i.x, y + 1, i.width, i.bottom().saturating_sub(y + 1));
    let (mut sel, mut top) = (f.sel, 0);
    for (y, k) in window(&mut sel, &mut top, f.hits.len(), list.height as usize).enumerate() {
        let h = &f.hits[k];
        let yy = list.y + y as u16;
        a.pointer.hot(area(R::new(list.x, yy, list.width, 1)), Target::Choice(k));
        let place = if f.file().is_some() {
            format!("{} ", h.line)
        } else {
            format!("{}:{} ", cut(&clean(&h.path), list.width as usize / 2), h.line)
        };
        let pw = width(&place) as u16;
        row(b, list, y, k == sel, !f.replacing || here(Stop::Hits), "");
        let mut lead = 1;
        let mut marks: Vec<_> = h.ranges.iter().map(|r| (r.0 as usize..r.1 as usize, s(BACK).bg(HONEY))).collect();
        let mut text = std::borrow::Cow::from(&h.text);
        if let Some(swap) = &swap {
            lead = 4;
            let off = f.is_off(h);
            put(b, list.x + 1, yy, 2, Span::styled(if off { "·" } else { "✓" }, s(if off { FAINT } else { GREEN })));
            a.pointer.hot(area(R::new(list.x, yy, 3, 1)), Target::Tick(k));
            if let (Ok(swap), false) = (swap, off) { (text, marks) = becomes(h, swap) } else { marks = vec![] }
        }
        found(b, R::new(list.x + lead, yy, list.width.saturating_sub(pw + lead + 2), 1), &text, &marks);
        right(b, list, yy, Line::styled(place, s(DIM)))
    }
    at
}

/// A line with what goes, crossed out, and what comes in its place right behind it.
fn becomes(
    h: &hexcomb_app::search::Hit,
    swap: &hexcomb_app::search::Swap,
) -> (std::borrow::Cow<'static, str>, Vec<(std::ops::Range<usize>, Style)>) {
    // Of a very long line, only the part on screen is known here.
    let (line, from) = h.whole.as_deref().map_or((h.text.as_str(), 0), |l| (l, h.from as usize));
    let end = from + h.text.len();
    let (mut text, mut marks, mut at) = (String::new(), vec![], from);
    for (r, new) in swap.parts(line.as_bytes()) {
        if r.start < at || r.end > end {
            continue;
        }
        text += &line[at..r.start];
        let old = text.len();
        text += &line[r.clone()];
        marks.push((old..text.len(), s(RED).add_modifier(Modifier::CROSSED_OUT)));
        let start = text.len();
        text += &clean(&String::from_utf8_lossy(&new));
        marks.push((start..text.len(), s(BACK).bg(GREEN)));
        at = r.end
    }
    text += &line[at..end];
    marks.retain(|m| !m.0.is_empty());
    (text.into(), marks)
}

/// The places a name leads to: the code on the left, where it is on the right.
/// One row in the list of those who use a changed function.
enum Used<'a> {
    Head(&'static str, usize),
    Place(usize),
    Note(&'a str),
    Space,
}
/// Who uses a function that some work changed. Those that the work left as they are come first.
fn beside(b: &mut Buffer, a: &App, full: R, about: &hexcomb_app::Beside) {
    let l = &a.leads;
    let left = about.changed.iter().filter(|c| !**c).count();
    let mut rows: Vec<Used> = vec![];
    let parts = !about.changed.is_empty();
    for (k, i) in l.shown.iter().enumerate() {
        if !parts {
        } else if k == 0 && left > 0 {
            rows.push(Used::Head("Not changed", left))
        } else if k == left {
            if k > 0 {
                rows.push(Used::Space)
            }
            rows.push(Used::Head("Changed too", l.shown.len() - left))
        }
        rows.push(Used::Place(k));
        rows.extend(a.comments_on_place(&l.places[*i]).flat_map(|c| c.text.trim().lines().map(Used::Note)))
    }
    let high = (rows.len() as u16 + 4).clamp(8, (full.height * 7 / 10).max(8));
    let i = popup(b, a, centred(full, (full.width * 8 / 10).clamp(60, 120), high), &format!(" Usages of {} ", cut(&l.name, 40)));
    if i.height < 3 {
        return;
    }
    let list = R::new(i.x, i.y, i.width, i.height - 1);
    let mut sel = rows.iter().position(|r| matches!(r, Used::Place(k) if *k == l.sel)).unwrap_or(0);
    let on = sel;
    // Its heading comes into view with the first place.
    let mut top = 0;
    for (y, n) in window(&mut sel, &mut top, rows.len(), list.height as usize).enumerate() {
        let yy = list.y + y as u16;
        match &rows[n] {
            Used::Space => {}
            Used::Head(t, n) => put(b, list.x + 1, yy, list.width - 1, Span::styled(format!("{t}  {n}"), s(DIM))),
            Used::Note(t) => put(b, list.x + 5, yy, list.width.saturating_sub(5), Span::styled(format!("╰ {}", clean(t)), s(c(0xe8dcc0)))),
            Used::Place(k) => {
                let p = &l.places[l.shown[*k]];
                a.pointer.hot(area(R::new(list.x, yy, list.width, 1)), Target::Choice(*k));
                row(b, list, y, n == on, true, "");
                let changed = about.changed.get(l.shown[*k]) == Some(&true);
                let sign = match (changed, about.alarming) {
                    (true, _) => Span::styled("✓", s(GREEN)),
                    (_, true) => Span::styled("!", s(HONEY)),
                    _ => Span::raw(" "),
                };
                put(b, list.x + 1, yy, 2, sign);
                let place = Line::from(Span::styled(format!("{}:{} ", cut(&clean(&p.path), list.width as usize / 2), p.line + 1), s(DIM)));
                let pw = place.width() as u16;
                found(b, R::new(list.x + 3, yy, list.width.saturating_sub(pw + 5), 1), &p.text, &[(p.mark.clone(), bold(HONEY))]);
                right(b, list, yy, place)
            }
        }
    }
    let doubt = if l.exact { "" } else { "Found by name, so some may mean something else   " };
    let more = if l.more { "There are more   " } else { "" };
    let comment = if about.branch.is_some() { "C comment   " } else { "" };
    let keys = format!(" {more}{doubt}Enter open   {comment}Esc back to the change ");
    put(b, i.x, i.bottom() - 1, i.width, Span::styled("─".repeat(i.width as usize), s(c(0x3a3d45))));
    put(b, i.x + 2, i.bottom() - 1, i.width.saturating_sub(2), Span::styled(keys, s(DIM)))
}

pub(super) fn leads(b: &mut Buffer, a: &App, full: R) -> Option<(u16, u16)> {
    let l = &a.leads;
    if let Some(x) = &l.beside {
        beside(b, a, full, x);
        return None;
    }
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
pub(super) fn tasks(b: &mut Buffer, a: &App, full: R, sel: usize) {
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
pub(super) fn tools(b: &mut Buffer, a: &App, full: R, sel: usize) {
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
pub(super) fn offer(b: &mut Buffer, a: &App, full: R) {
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

pub(super) fn dialog(b: &mut Buffer, a: &App, d: &Dialog, full: R) -> Option<(u16, u16)> {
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

pub(super) fn help(b: &mut Buffer, a: &App, full: R, top: usize) -> usize {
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
        ("IN THE PROJECT WINDOW", Scope::Tree),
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
    if a.settings.mouse {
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
pub(super) fn record(b: &mut Buffer, a: &App, full: R, top: usize) -> usize {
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
