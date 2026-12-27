//! Hexcomb's terminal interface: keys and clicks in, picture out. Everything it knows comes from `hexcomb-app`.
pub mod ask;
mod clip;
mod draw;

pub use draw::draw;
pub use hexcomb_app::git::real;
pub use hexcomb_app::{
    beside, connect,
    notes::{agents::State, state_folder},
};

use hexcomb_app::{
    App, Effect, Mouse,
    git::Repo,
    jobs::{Event as Answer, Runner, broke_off},
    keys::{Key, Keymap, Press, Terminal},
};
use ratatui::crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers as M, KeyboardEnhancementFlags as F, MouseButton, MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags,
        PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::supports_keyboard_enhancement,
};
use std::{
    collections::HashMap,
    io::{self, IsTerminal, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::mpsc::{RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

enum Msg {
    Key(Press),
    Paste(String),
    /// What the mouse did, where, and whether Shift was held.
    Mouse(Mouse, u16, u16, bool),
    Redraw,
    Gone,
    Done(Answer),
}

/// Passes on what the terminal reports, until one of them is gone.
fn listen_to_keys(tx: &Sender<Msg>, every_key: bool) {
    let mut next = None;
    loop {
        let m = match next.take().map_or_else(event::read, Ok) {
            Ok(Event::Key(k)) => {
                let Some(p) = translate(k, every_key) else { continue };
                let mut run = vec![p];
                // Windows types pasted text key by key, faster than any person, so what is waiting is looked at together.
                while cfg!(windows) && event::poll(Duration::from_millis(if run.len() > 4 { 5 } else { 0 })).unwrap_or(false) {
                    match event::read() {
                        Ok(Event::Key(k)) => run.extend(translate(k, every_key)),
                        Ok(e) => {
                            next = Some(e);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                match pasted(&run) {
                    Some(t) => Msg::Paste(t),
                    None => {
                        let last = run.pop();
                        if run.into_iter().any(|p| tx.send(Msg::Key(p)).is_err()) {
                            return;
                        }
                        Msg::Key(last.unwrap())
                    }
                }
            }
            Ok(Event::Paste(t)) => Msg::Paste(t),
            Ok(Event::Mouse(m)) => match point(m) {
                Some(what) => Msg::Mouse(what, m.column, m.row, m.modifiers.contains(M::SHIFT)),
                None => continue,
            },
            Ok(Event::Resize(..)) => Msg::Redraw,
            Ok(_) => continue,
            Err(_) => Msg::Gone,
        };
        let end = matches!(m, Msg::Gone);
        if tx.send(m).is_err() || end {
            return;
        }
    }
}

/// Turns a terminal's key into ours. Cmd counts as Ctrl, for terminals that pass it on.
pub fn translate(k: KeyEvent, every_key: bool) -> Option<Press> {
    if k.kind == KeyEventKind::Release {
        return None;
    }
    let (mut ctrl, mut alt, mut shift) =
        (k.modifiers.intersects(M::CONTROL | M::SUPER), k.modifiers.contains(M::ALT), k.modifiers.contains(M::SHIFT));
    // Windows reports the AltGr key as Ctrl with Alt. On many keyboards it types characters such as @ and {.
    if cfg!(windows) && ctrl && alt && matches!(k.code, KeyCode::Char(c) if !c.is_ascii_alphanumeric()) {
        (ctrl, alt) = (false, false)
    }
    let key = match k.code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => {
            shift = true;
            Key::Tab
        }
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::F(n) => Key::F(n),
        // Older terminals have no code of their own for these, and the library names them after digits.
        KeyCode::Char(c @ ('4' | '5' | '7')) if ctrl && !every_key => Key::Char(match c {
            '4' => '\\',
            '5' => ']',
            _ => '/',
        }),
        KeyCode::Char(c) if ctrl || alt => {
            shift |= c.is_uppercase();
            Key::Char(c.to_ascii_lowercase())
        }
        KeyCode::Char(c) => {
            shift = false;
            Key::Char(c)
        }
        _ => return None,
    };
    Some(Press { key, ctrl, alt, shift })
}

/// Whether this terminal passes the Command key on without being set up for it. VS Code and iTerm2 keep it, although they
/// can tell every other key apart.
fn passes_command(var: impl Fn(&str) -> Option<String>) -> bool {
    var("TERM_PROGRAM").is_some_and(|p| p == "ghostty") || var("TERM").is_some_and(|t| t == "xterm-kitty")
}

/// Turns a terminal's mouse event into ours.
pub fn point(m: MouseEvent) -> Option<Mouse> {
    // On a Mac, Ctrl with a click means the right button. Elsewhere it follows a name, as Alt does everywhere.
    let ctrl = m.modifiers.contains(M::CONTROL);
    let right = ctrl && cfg!(target_os = "macos");
    let side = m.modifiers.contains(M::SHIFT);
    Some(match m.kind {
        MouseEventKind::Down(MouseButton::Left) if right => Mouse::Menu,
        MouseEventKind::Down(MouseButton::Left) if ctrl || m.modifiers.contains(M::ALT) => Mouse::Follow,
        MouseEventKind::Down(MouseButton::Left) => Mouse::Press,
        MouseEventKind::Down(MouseButton::Right) => Mouse::Menu,
        MouseEventKind::Down(MouseButton::Middle) => Mouse::Middle,
        MouseEventKind::Drag(MouseButton::Left) => Mouse::Drag,
        MouseEventKind::Up(MouseButton::Left) => Mouse::Release,
        MouseEventKind::ScrollDown if side => Mouse::Sideways(6),
        MouseEventKind::ScrollUp if side => Mouse::Sideways(-6),
        MouseEventKind::ScrollDown => Mouse::Wheel(3),
        MouseEventKind::ScrollUp => Mouse::Wheel(-3),
        MouseEventKind::ScrollRight => Mouse::Sideways(6),
        MouseEventKind::ScrollLeft => Mouse::Sideways(-6),
        _ => return None,
    })
}

/// Asks the terminal to report clicks, drags and the wheel. Without a mouse, nothing ever arrives, so this is safe everywhere.
/// Plain movement is left out, because it would wake Hexcomb for nothing.
fn listen(mouse: bool) {
    // Windows has a call of its own for this.
    if cfg!(windows) {
        let _ = if mouse { execute!(io::stdout(), EnableMouseCapture) } else { execute!(io::stdout(), DisableMouseCapture) };
        return;
    }
    let codes = if mouse { "\x1b[?1000h\x1b[?1002h\x1b[?1006h" } else { "\x1b[?1006l\x1b[?1002l\x1b[?1000l" };
    let mut out = io::stdout();
    let _ = out.write_all(codes.as_bytes()).and_then(|()| out.flush());
}

/// The text, if keys that arrived together can only have been pasted: many at once, or a line break with more after it.
fn pasted(run: &[Press]) -> Option<String> {
    let text: Option<String> = (run.iter())
        .map(|p| match p.key {
            _ if p.ctrl || p.alt => None,
            Key::Char(c) => Some(c),
            Key::Enter if !p.shift => Some('\n'),
            Key::Tab if !p.shift => Some('\t'),
            _ => None,
        })
        .collect();
    text.filter(|t| t.chars().count() >= 10 || t.trim_end_matches('\n').contains('\n') && t.chars().count() >= 4)
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default().to_lowercase()
}
fn full_colour() -> bool {
    cfg!(windows)
        || matches!(env("COLORTERM").as_str(), "truecolor" | "24bit")
        || ["direct", "kitty", "ghostty", "alacritty", "wezterm"].iter().any(|t| env("TERM").contains(t))
        || ["iterm.app", "wezterm", "ghostty", "vscode"].contains(&env("TERM_PROGRAM").as_str())
}

/// The window that Windows itself opens for programs, unless Windows Terminal took its place. It can't borrow symbols from other fonts.
fn classic_console() -> bool {
    cfg!(windows) && ["WT_SESSION", "TERM_PROGRAM", "TERM", "ConEmuANSI"].iter().all(|v| env(v).is_empty())
}

/// The user's own keys, from a file such as `~/.config/hexcomb/keys.json`.
fn own_keys() -> (Keymap, Vec<String>) {
    let home = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let usual = || if cfg!(windows) { home("APPDATA") } else { Some(home("HOME")?.join(".config")) };
    let Some(p) = home("XDG_CONFIG_HOME").or_else(usual).map(|d| d.join("hexcomb").join("keys.json")) else {
        return Keymap::with(&HashMap::new());
    };
    match std::fs::read_to_string(&p) {
        Err(_) => Keymap::with(&HashMap::new()),
        Ok(t) => match hexcomb_app::keys::read_own(&t) {
            Ok(own) => Keymap::with(&own),
            Err(e) => {
                let (k, _) = Keymap::with(&HashMap::new());
                (k, vec![format!("{} could not be read: {e}", p.display())])
            }
        },
    }
}

/// The top folder of the project that contains a folder.
pub fn project(folder: &Path) -> PathBuf {
    Repo::open(folder).map_or_else(|_| folder.to_path_buf(), |r| r.root().to_path_buf())
}

/// What to show first.
pub enum Start {
    Project,
    /// A file, and a line in it.
    File(String, Option<usize>),
    /// What changed in this folder. The name is that of the program which the user came from.
    Review(Option<String>),
}

/// Opens a project and runs until the user quits.
pub fn run(folder: &Path, start: Start) -> Result<(), String> {
    // Keys can come even if the picture goes into a file or to another program. Then it would wait for somebody who sees nothing.
    if !io::stdout().is_terminal() {
        return Err("Hexcomb needs a terminal to run in, but its output goes somewhere else. Programs can use hexcomb --status".into());
    }
    let (repo, problem) = match Repo::open(folder) {
        Ok(r) => (Some(r), None),
        // No repository at all is fine. One that can't be opened deserves an explanation.
        Err(e) => (None, folder.ancestors().any(|d| d.join(".git").exists()).then(|| format!("Git can't be used in this project: {e}"))),
    };
    let root = repo.as_ref().map_or_else(|| folder.to_path_buf(), |r| r.root().to_path_buf());
    let mut term = ratatui::try_init().map_err(|e| format!("Hexcomb needs a terminal to run in: {e}"))?;
    let extended = supports_keyboard_enhancement().unwrap_or(false);
    // Windows reports every key by itself, without being asked.
    let every_key = extended || cfg!(windows);
    let restore = move || {
        if extended {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        listen(false);
        if !cfg!(windows) {
            let _ = execute!(io::stdout(), DisableBracketedPaste);
        }
    };
    let (before, main) = (std::panic::take_hook(), thread::current().id());
    std::panic::set_hook(Box::new(move |p| {
        // Only this thread takes Hexcomb down with it. On all others the screen stays as it is, and the app says what broke off.
        if thread::current().id() == main {
            restore();
            before(p)
        } else {
            broke_off(p)
        }
    }));
    if extended {
        let _ = execute!(io::stdout(), PushKeyboardEnhancementFlags(F::DISAMBIGUATE_ESCAPE_CODES));
    }
    // On Windows the markers around pasted text would arrive as keys. `pasted` recognises it there.
    if !cfg!(windows) {
        let _ = execute!(io::stdout(), EnableBracketedPaste);
    }
    let (keymap, bad) = own_keys();
    let (zellij, tmux) = (std::env::var_os("ZELLIJ").is_some(), std::env::var_os("TMUX").is_some());
    let mac = cfg!(target_os = "macos");
    let terminal = Terminal {
        every_key,
        mac,
        command: mac && extended && !zellij && !tmux && passes_command(|n| std::env::var(n).ok()),
        zellij,
        tmux,
        windows_terminal: std::env::var_os("WT_SESSION").is_some(),
    };
    let mut app = App::new(root.clone(), repo.clone(), state_folder(), terminal, keymap);
    if let Some(b) = bad.first() {
        app.say(format!("Your keys file: {b}"))
    }
    if let Some(p) = problem {
        app.say(p)
    }
    // Whoever comes from an agent's program has the plugin already.
    app.places = connect::Places::here();
    if !matches!(start, Start::Review(Some(_))) {
        app.find_hosts(false)
    }
    match start {
        Start::Project => {}
        Start::File(f, l) => app.open_file(&f, l),
        Start::Review(who) => app.start_with_review(who.as_deref()),
    }
    let (tx, rx) = channel();
    if let Some(s) = state_folder() {
        // There may be a lot to finish or to remove, and nobody has to wait for that.
        let sink = tx.clone();
        thread::spawn(move || {
            let _ = sink.send(Msg::Done(Answer::Recovered(hexcomb_app::moving::finish(&s))));
            hexcomb_app::disk::forget_old_copies(&s)
        });
    }
    let sink = tx.clone();
    let runner = Runner::new(root, repo, app.grammars.clone(), app.toolbox.clone(), move |e| drop(sink.send(Msg::Done(e))));
    // If one key ends this thread, the next one starts it again. Without it, no key would do anything any more.
    thread::spawn(move || while catch_unwind(AssertUnwindSafe(|| listen_to_keys(&tx, every_key))).is_err() {});
    let (colour, classic) = (full_colour(), classic_console());
    let mut end = Ok(());
    let (mut listening, mut later) = (false, None);
    while !app.quit {
        if listening != app.settings.mouse {
            listening = app.settings.mouse;
            listen(listening)
        }
        for j in app.jobs.drain(..) {
            runner.submit(j)
        }
        let drawn = term.draw(|f| {
            draw(f, &mut app);
            for c in &mut f.buffer_mut().content {
                if !colour {
                    (c.fg, c.bg) = (draw::simpler(c.fg), draw::simpler(c.bg))
                }
                if classic && let Some(s) = draw::plainer(c.symbol()) {
                    c.set_symbol(s);
                }
            }
        });
        if let Err(e) = drawn {
            end = Err(format!("The terminal stopped responding: {e}"));
            break;
        }
        // Sleeps until something happens, then handles everything waiting before drawing once.
        let wait = app.next_tick().saturating_duration_since(Instant::now());
        let first = match later.take().map_or_else(|| rx.recv_timeout(wait), Ok) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => {
                app.tick();
                None
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        for (n, m) in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())).take(500).enumerate() {
            // A click means what the user saw, so anything that came before it is drawn first.
            if n > 0 && matches!(m, Msg::Mouse(Mouse::Press | Mouse::Follow | Mouse::Menu | Mouse::Middle, ..)) {
                later = Some(m);
                break;
            }
            match m {
                Msg::Mouse(what, x, y, shift) => app.mouse(what, x, y, shift),
                Msg::Key(p) => app.press(p),
                Msg::Paste(t) => app.paste(&t),
                Msg::Done(e) => app.take(e),
                Msg::Redraw => {}
                Msg::Gone => app.quit = true,
            }
            for e in std::mem::take(&mut app.effects) {
                match e {
                    Effect::Copy(t) => clip::copy(&t),
                    Effect::Paste => {
                        let t = clip::paste().unwrap_or_else(|| app.clipboard().to_string());
                        app.paste(&t)
                    }
                }
            }
        }
    }
    restore();
    ratatui::restore();
    hexcomb_app::moving::wind_down(Duration::from_secs(3));
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pasting_is_told_apart_from_typing() {
        let run = |t: &str| {
            let key = |c| match c {
                '\n' => Key::Enter,
                '\t' => Key::Tab,
                c => Key::Char(c),
            };
            pasted(&t.chars().map(|c| Press::from(key(c))).collect::<Vec<_>>())
        };
        for typed in ["j", "ab", "jjjj", "a\n", "yes\n"] {
            assert_eq!(run(typed), None, "{typed:?}")
        }
        for text in ["fn one() {}", "a\n\tb\n", "one\ntwo"] {
            assert_eq!(run(text).as_deref(), Some(text))
        }
        let mut keys: Vec<Press> = "a long line of text".chars().map(|c| Key::Char(c).into()).collect();
        keys.push(Press::parse("Ctrl+S").unwrap());
        assert_eq!(pasted(&keys), None, "commands are never swallowed");
    }
    #[test]
    fn keys_mean_the_same_in_every_terminal() {
        let press = |code, m, every| translate(KeyEvent::new(code, m), every);
        let c = KeyCode::Char;
        for (code, m, every, means) in [
            (c('k'), M::CONTROL, true, "Ctrl+K"),
            // Some report the letter as it would be typed, others only that Shift is held.
            (c('K'), M::CONTROL, true, "Ctrl+Shift+K"),
            (c('k'), M::CONTROL | M::SHIFT, true, "Ctrl+Shift+K"),
            (c('k'), M::SUPER, true, "Ctrl+K"),
            (c('X'), M::ALT | M::SHIFT, true, "Alt+Shift+X"),
            (KeyCode::BackTab, M::NONE, true, "Shift+Tab"),
            (KeyCode::F(7), M::SHIFT, true, "Shift+F7"),
            (KeyCode::PageDown, M::CONTROL, true, "Ctrl+Page Down"),
            // Older ones have no other way to say these.
            (c('4'), M::CONTROL, false, "Ctrl+\\"),
            (c('5'), M::CONTROL, false, "Ctrl+]"),
            (c('7'), M::CONTROL, false, "Ctrl+/"),
            (c('7'), M::CONTROL, true, "Ctrl+7"),
        ] {
            assert_eq!(press(code, m, every), Press::parse(means), "{code:?} {m:?}");
        }
        // Whoever types a capital letter doesn't hold a second key for anything else.
        assert_eq!(press(c('A'), M::SHIFT, true), Some(Key::Char('A').into()));
        assert_eq!(press(KeyCode::CapsLock, M::NONE, true), None);
        let up = KeyEvent::new_with_kind(c('a'), M::NONE, KeyEventKind::Release);
        assert_eq!(translate(up, true), None, "letting a key go is nothing");
        // On Windows, AltGr looks like Ctrl with Alt.
        let at = press(c('@'), M::CONTROL | M::ALT, true).unwrap();
        assert_eq!((at.ctrl, at.alt), if cfg!(windows) { (false, false) } else { (true, true) });
    }
    #[test]
    fn the_mouse_means_the_same_everywhere_but_for_ctrl_on_a_mac() {
        let mac = cfg!(target_os = "macos");
        for (kind, modifiers, means) in [
            (MouseEventKind::Down(MouseButton::Left), M::NONE, Some(Mouse::Press)),
            (MouseEventKind::Down(MouseButton::Left), M::SHIFT, Some(Mouse::Press)),
            (MouseEventKind::Down(MouseButton::Left), M::ALT, Some(Mouse::Follow)),
            (MouseEventKind::Down(MouseButton::Left), M::CONTROL, Some(if mac { Mouse::Menu } else { Mouse::Follow })),
            (MouseEventKind::Down(MouseButton::Right), M::NONE, Some(Mouse::Menu)),
            (MouseEventKind::Down(MouseButton::Middle), M::NONE, Some(Mouse::Middle)),
            (MouseEventKind::Drag(MouseButton::Left), M::NONE, Some(Mouse::Drag)),
            (MouseEventKind::Up(MouseButton::Left), M::NONE, Some(Mouse::Release)),
            (MouseEventKind::ScrollUp, M::NONE, Some(Mouse::Wheel(-3))),
            (MouseEventKind::ScrollDown, M::SHIFT, Some(Mouse::Sideways(6))),
            (MouseEventKind::ScrollLeft, M::NONE, Some(Mouse::Sideways(-6))),
            (MouseEventKind::Moved, M::NONE, None),
        ] {
            assert_eq!(point(MouseEvent { kind, column: 1, row: 1, modifiers }), means, "{kind:?} {modifiers:?}");
        }
    }
    #[test]
    fn only_some_terminals_pass_the_command_key_on() {
        let with = |name: &'static str, value: &'static str| passes_command(move |n| (n == name).then(|| value.to_string()));
        assert!(with("TERM_PROGRAM", "ghostty") && with("TERM", "xterm-kitty"));
        assert!(!with("TERM_PROGRAM", "iTerm.app") && !with("TERM_PROGRAM", "vscode") && !with("TERM", "xterm-256color"));
    }
    #[test]
    fn every_symbol_that_consolas_lacks_has_a_stand_in() {
        for s in ["↗", "↙", "⌕", "⎇", "▎", "▤", "◆", "◉", "◎", "☰", "✎", "✓", "✗", "⟳", "↻", "◇"] {
            let p = draw::plainer(s).unwrap_or_else(|| panic!("{s} has no stand-in"));
            assert_eq!((p.chars().count(), draw::plainer(p)), (1, None));
        }
    }
}
