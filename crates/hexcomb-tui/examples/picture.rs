//! Draws Hexcomb into an SVG file after playing some keys, for looking at the design without a terminal.
//!
//! cargo run --example picture -- 200x56 "f8 space" out.svg path/to/project
//!
//! Besides keys, it knows `type:some_text`, `click:x,y`, `right:x,y`, `wheel:x,y,lines` and `drag:x,y,x,y`.
use hexcomb_app::{
    App, Mouse,
    git::Repo,
    jobs::Bench,
    keys::{Keymap, Press, Terminal},
};
use hexcomb_tui::draw;
use ratatui::{
    Terminal as Screen,
    backend::TestBackend,
    style::{Color, Modifier},
};
use std::sync::{Mutex, atomic::AtomicBool};

fn settle(app: &mut App, bench: &mut Bench) {
    loop {
        if app.jobs.is_empty() && app.next_tick() <= std::time::Instant::now() {
            app.tick();
        }
        if app.jobs.is_empty() {
            return;
        }
        for j in std::mem::take(&mut app.jobs) {
            let out = Mutex::new(vec![]);
            bench.run(j, &AtomicBool::new(false), &|e| out.lock().unwrap().push(e));
            out.into_inner().unwrap().into_iter().for_each(|e| app.take(e));
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (w, h) = a[0].split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())).unwrap();
    let repo = Repo::open(a[3].as_ref()).unwrap();
    let term = Terminal { every_key: a[1].contains("newterm"), mac: true, ..Terminal::default() };
    let mut app =
        App::new(repo.root().into(), Some(repo.clone()), Some(std::env::var("HEXCOMB_STATE_DIR").unwrap().into()), term, Keymap::default());
    // Another list of grammars, to try them before they are published.
    if let Ok(f) = std::env::var("HEXCOMB_SHOP") {
        app.shop = std::sync::Arc::new(serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap())
    }
    let mut bench = Bench::new(repo.root().into(), Some(repo), app.grammars.clone(), app.toolbox.clone());
    app.windows.size = (w, h);
    if !a[1].contains("asktrust") {
        app.press(Press::parse("Enter").unwrap())
    }
    settle(&mut app, &mut bench);
    let mut screen = Screen::new(TestBackend::new(w, h)).unwrap();
    screen.draw(|f| draw(f, &mut app)).unwrap();
    for t in a[1].split_whitespace().filter(|t| !matches!(*t, "newterm" | "asktrust")) {
        let n = |s: &str| s.split(',').map(|n| n.parse::<i32>().unwrap()).collect::<Vec<_>>();
        let mut at = |m, v: &[i32]| app.mouse(m, v[0] as u16, v[1] as u16, false);
        match t.split_once(':') {
            Some(("type", s)) => s.replace('_', " ").chars().for_each(|c| app.press(Press::from(hexcomb_app::keys::Key::Char(c)))),
            Some(("click", s)) => {
                at(Mouse::Press, &n(s));
                at(Mouse::Release, &n(s))
            }
            Some(("right", s)) => at(Mouse::Menu, &n(s)),
            Some(("wheel", s)) => at(Mouse::Wheel(n(s)[2]), &n(s)),
            Some(("drag", s)) => {
                at(Mouse::Press, &n(s));
                at(Mouse::Drag, &n(s)[2..]);
                at(Mouse::Release, &n(s)[2..])
            }
            _ => app.press(Press::parse(t).unwrap_or_else(|| panic!("no key {t}"))),
        }
        settle(&mut app, &mut bench);
        screen.draw(|f| draw(f, &mut app)).unwrap();
    }
    let caret = app.dialog.is_some().then(|| screen.get_cursor_position().unwrap());
    let b = screen.backend().buffer();
    let hex = |c: Color, d: &str| if let Color::Rgb(r, g, b) = c { format!("#{r:02x}{g:02x}{b:02x}") } else { d.into() };
    let (cw, ch) = (8.4, 18.0);
    let mut o = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {0} {1}' width='{0}' height='{1}' font-family='Menlo, monospace' font-size='14'><rect width='100%' height='100%' fill='#101114'/>",
        w as f64 * cw,
        h as f64 * ch
    );
    for y in 0..h {
        for x in 0..w {
            let bg = hex(b[(x, y)].bg, "#101114");
            if bg != "#101114" {
                o += &format!(
                    "<rect x='{:.1}' y='{:.1}' width='{:.1}' height='{:.1}' fill='{bg}'/>",
                    x as f64 * cw,
                    y as f64 * ch,
                    cw + 0.3,
                    ch + 0.3
                )
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let c = &b[(x, y)];
            if c.symbol().trim().is_empty() {
                continue;
            }
            let extra = format!(
                "{}{}",
                if c.modifier.contains(Modifier::BOLD) { " font-weight='bold'" } else { "" },
                if c.modifier.contains(Modifier::UNDERLINED) { " text-decoration='underline'" } else { "" }
            );
            o += &format!(
                "<text x='{:.1}' y='{:.1}' fill='{}'{extra}>{}</text>",
                x as f64 * cw,
                y as f64 * ch + 13.8,
                hex(c.fg, "#ced2da"),
                c.symbol().replace('&', "&amp;").replace('<', "&lt;")
            );
        }
    }
    if let Some(p) = caret {
        o += &format!("<rect x='{:.1}' y='{:.1}' width='2' height='{ch}' fill='#fff'/>", p.x as f64 * cw, p.y as f64 * ch)
    }
    std::fs::write(&a[2], o + "</svg>").unwrap();
}
