//! Hexcomb's terminal interface: keys in, picture out. Everything it knows comes from `hexcomb-app`.
mod clip;
mod draw;

pub use draw::draw;

use hexcomb_app::{
    App, Effect,
    git::Repo,
    jobs::{Event as Answer, Runner},
    keys::{Key, Keymap, Press, Terminal},
    notes::state_folder,
};
use ratatui::crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers as M,
        KeyboardEnhancementFlags as F, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::supports_keyboard_enhancement,
};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::mpsc::{RecvTimeoutError, channel},
    thread,
    time::Instant,
};

enum Msg {
    Key(Press),
    Paste(String),
    Redraw,
    Gone,
    Done(Answer),
}

/// Turns a terminal's key into ours. Cmd counts as Ctrl, for terminals that pass it on.
pub fn translate(k: KeyEvent, every_key: bool) -> Option<Press> {
    if k.kind == KeyEventKind::Release {
        return None;
    }
    let (ctrl, alt, mut shift) =
        (k.modifiers.intersects(M::CONTROL | M::SUPER), k.modifiers.contains(M::ALT), k.modifiers.contains(M::SHIFT));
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

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default().to_lowercase()
}
fn full_colour() -> bool {
    matches!(env("COLORTERM").as_str(), "truecolor" | "24bit")
        || ["direct", "kitty", "ghostty", "alacritty", "wezterm"].iter().any(|t| env("TERM").contains(t))
        || ["iterm.app", "wezterm", "ghostty", "vscode"].contains(&env("TERM_PROGRAM").as_str())
}

/// The user's own keys, from a file such as `~/.config/hexcomb/keys.json`.
fn own_keys() -> (Keymap, Vec<String>) {
    let home = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let Some(p) = home("XDG_CONFIG_HOME").or_else(|| Some(home("HOME")?.join(".config"))).map(|d| d.join("hexcomb/keys.json")) else {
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

/// Opens a project and runs until the user quits.
pub fn run(folder: &Path, open: Option<(String, Option<usize>)>) -> Result<(), String> {
    let (repo, problem) = match Repo::open(folder) {
        Ok(r) => (Some(r), None),
        // No repository at all is fine. One that can't be opened deserves an explanation.
        Err(e) => (None, folder.ancestors().any(|d| d.join(".git").exists()).then(|| format!("Git can't be used in this project: {e}"))),
    };
    let root = repo.as_ref().map_or_else(|| folder.to_path_buf(), |r| r.root().to_path_buf());
    let mut term = ratatui::try_init().map_err(|e| format!("Hexcomb needs a terminal to run in: {e}"))?;
    let every_key = supports_keyboard_enhancement().unwrap_or(false);
    let restore = move || {
        if every_key {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        let _ = execute!(io::stdout(), DisableBracketedPaste);
    };
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        restore();
        before(p)
    }));
    if every_key {
        let _ = execute!(io::stdout(), PushKeyboardEnhancementFlags(F::DISAMBIGUATE_ESCAPE_CODES));
    }
    let _ = execute!(io::stdout(), EnableBracketedPaste);
    let (keymap, bad) = own_keys();
    let terminal = Terminal { every_key, mac: cfg!(target_os = "macos"), zellij: std::env::var_os("ZELLIJ").is_some() };
    let mut app = App::new(root.clone(), repo.clone(), state_folder(), terminal, keymap);
    if let Some(b) = bad.first() {
        app.say(format!("Your keys file: {b}"))
    }
    if let Some(p) = problem {
        app.say(p)
    }
    if let Some((f, l)) = open {
        app.open_file(&f, l)
    }
    let (tx, rx) = channel();
    let sink = tx.clone();
    let runner = Runner::new(root, repo, move |e| drop(sink.send(Msg::Done(e))));
    thread::spawn(move || {
        loop {
            let m = match event::read() {
                Ok(Event::Key(k)) => match translate(k, every_key) {
                    Some(p) => Msg::Key(p),
                    None => continue,
                },
                Ok(Event::Paste(t)) => Msg::Paste(t),
                Ok(Event::Resize(..)) => Msg::Redraw,
                Ok(_) => continue,
                Err(_) => Msg::Gone,
            };
            let end = matches!(m, Msg::Gone);
            if tx.send(m).is_err() || end {
                return;
            }
        }
    });
    let colour = full_colour();
    let mut end = Ok(());
    while !app.quit {
        for j in app.jobs.drain(..) {
            runner.submit(j)
        }
        let drawn = term.draw(|f| {
            draw(f, &mut app);
            if !colour {
                for c in &mut f.buffer_mut().content {
                    (c.fg, c.bg) = (draw::simpler(c.fg), draw::simpler(c.bg))
                }
            }
        });
        if let Err(e) = drawn {
            end = Err(format!("The terminal stopped responding: {e}"));
            break;
        }
        // Sleeps until something happens, then handles everything waiting before drawing once.
        let first = match rx.recv_timeout(app.next_tick().saturating_duration_since(Instant::now())) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => {
                app.tick();
                None
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        for m in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())).take(500) {
            match m {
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
    end
}
