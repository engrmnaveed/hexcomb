//! Adding the plugin from the command line: at once with `--connect`, or after a question, which is what the installer does.
use hexcomb_app::connect::{self, Found, GUIDE, Host, Places};
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use std::{
    io::{IsTerminal, Write},
    path::Path,
    sync::mpsc::Receiver,
    time::Duration,
};

/// Whoever has gone away by then is asked in Hexcomb some other time.
const PATIENCE: Duration = Duration::from_secs(120);
/// What was typed or pasted before the question was there is no answer to it.
const EARLIER: Duration = Duration::from_millis(300);

struct Look {
    honey: &'static str,
    green: &'static str,
    dim: &'static str,
    bold: &'static str,
    off: &'static str,
}
fn look() -> Look {
    if !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return Look { honey: "", green: "", dim: "", bold: "", off: "" };
    }
    Look { honey: "\x1b[33m", green: "\x1b[32m", dim: "\x1b[2m", bold: "\x1b[1m", off: "\x1b[0m" }
}

/// Adds the plugin wherever it is missing, or in one program. Says whether all went well.
pub fn connect(only: Option<Host>) -> bool {
    let Some(p) = Places::here() else {
        eprintln!("There is no home folder to look in. By hand: {GUIDE}");
        return false;
    };
    let all: Vec<Found> = connect::look(&p).into_iter().filter(|f| only.is_none_or(|h| h == f.host)).collect();
    if all.is_empty() {
        match only {
            Some(h) => eprintln!("{} was not found on this computer. By hand: {GUIDE}", h.name()),
            None => eprintln!("Neither Claude nor Codex was found on this computer. By hand: {GUIDE}"),
        }
        return false;
    }
    let (there, new): (Vec<Found>, Vec<Found>) = all.into_iter().partition(|f| f.added);
    if !there.is_empty() {
        println!("  Hexcomb is in {} already.", connect::names(&there))
    }
    for f in there.iter().filter(|f| !f.allowed) {
        println!("\n  {}", f.host.next().replace('\n', "\n  "))
    }
    add(&new, &p)
}
/// Takes the plugin out again. Nothing to take out is fine.
pub fn disconnect(only: Option<Host>) -> bool {
    let Some(p) = Places::here() else { return true };
    let l = look();
    connect::look(&p).iter().filter(|f| f.added && only.is_none_or(|h| h == f.host)).fold(true, |good, f| {
        let done = connect::remove(f, &p);
        match &done {
            Ok(()) => println!("  {}✓{} Hexcomb is no longer in {}", l.green, l.off, f.host.name()),
            Err(e) => println!("  {}!{} It could not be taken out of {}: {e}", l.honey, l.off, f.host.name()),
        }
        good && done.is_ok()
    })
}
fn add(all: &[Found], p: &Places) -> bool {
    let l = look();
    all.iter().fold(true, |good, f| {
        let name = f.host.name();
        println!("  {}Adding Hexcomb to {name}…{}", l.dim, l.off);
        match connect::add(f, p) {
            Ok(()) => {
                println!("  {}✓{} Hexcomb is in {name} now\n\n  {}", l.green, l.off, f.host.next().replace('\n', "\n  "));
                good
            }
            Err(e) => {
                println!("  {}!{} It could not be added to {name}: {e}\n    By hand: {GUIDE}", l.honey, l.off);
                false
            }
        }
    })
}

/// Asks once whether to add the plugin, if there is anything to ask and somebody to answer. `state` is the folder for Hexcomb's own files.
pub fn offer(state: Option<&Path>) {
    let (Some(p), Some(state), true) = (Places::here(), state, std::io::stdout().is_terminal()) else { return };
    let asked = connect::asked(state);
    let new: Vec<Found> = connect::look(&p).into_iter().filter(|f| !f.added && !asked.iter().any(|a| a == f.host.name())).collect();
    if new.is_empty() {
        return;
    }
    let (l, names) = (look(), connect::names(&new));
    // The installer hides it while it draws.
    print!("\x1b[?25h");
    println!("  {}{}You use {names}. Add Hexcomb to {}?{}", l.bold, l.honey, connect::them(&new), l.off);
    println!("  {}", connect::WHY.replace(", and your", ",\n  and your"));
    println!("  {}Its plugin comes from Hexcomb's page on GitHub, and you can remove it at any time.{}\n", l.dim, l.off);
    let Some(keys) = keys() else { return };
    let mut no = false;
    for f in &new {
        let to = if new.len() == 1 { String::new() } else { format!("Add to {}? ", f.host.name()) };
        print!("  {to}Press {}y{} for yes or {}n{} for no: ", l.bold, l.off, l.bold, l.off);
        let _ = std::io::stdout().flush();
        let answer = answer(&keys);
        println!(
            "{}\n",
            if answer == Some(true) {
                "yes"
            } else if answer.is_some() {
                "no"
            } else {
                ""
            }
        );
        if answer.is_none() {
            return;
        }
        let one = std::slice::from_ref(f);
        connect::remember(state, one);
        if answer == Some(true) {
            add(one, &p);
            println!()
        }
        no |= answer == Some(false)
    }
    if no {
        println!("  If you change your mind: {}hexcomb --connect{}\n", l.bold, l.off)
    }
}

/// Waits for y or n. Nothing else is an answer.
fn answer(keys: &Receiver<char>) -> Option<bool> {
    enable_raw_mode().ok()?;
    std::thread::sleep(EARLIER);
    while keys.try_recv().is_ok() {}
    let end = std::time::Instant::now() + PATIENCE;
    let said = loop {
        match keys.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) {
            Ok('y' | 'Y') => break Some(true),
            Ok('n' | 'N' | '\u{3}' | '\u{1b}') => break Some(false),
            Ok(_) => {}
            Err(_) => break None,
        }
    };
    let _ = disable_raw_mode();
    said
}
/// The keys that are pressed. The script that installs Hexcomb comes through the standard input, so the terminal itself is asked.
#[cfg(unix)]
fn keys() -> Option<Receiver<char>> {
    let mut tty = std::fs::File::open("/dev/tty").ok()?;
    let (send, keys) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = [0; 64];
        while let Ok(n @ 1..) = std::io::Read::read(&mut tty, &mut b) {
            // An arrow key begins like Esc, but more follows at once.
            let all = if n > 1 && b[0] == 0x1b { &[] } else { &b[..n] };
            if all.iter().any(|c| send.send(*c as char).is_err()) {
                return;
            }
        }
    });
    Some(keys)
}
#[cfg(windows)]
fn keys() -> Option<Receiver<char>> {
    use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let (send, keys) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(e) = read() {
            let Event::Key(k) = e else { continue };
            let c = match k.code {
                _ if k.kind != KeyEventKind::Press => continue,
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => '\u{3}',
                KeyCode::Char(c) => c,
                KeyCode::Esc => '\u{1b}',
                _ => continue,
            };
            if send.send(c).is_err() {
                return;
            }
        }
    });
    Some(keys)
}
