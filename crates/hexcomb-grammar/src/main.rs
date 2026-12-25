//! A grammar as a program of its own. Hexcomb starts it, asks it about code through pipes, and ends it.
//!
//! It never opens a file, never starts a program and never uses the network. All it knows is what it is asked.
use hexcomb_text::Language;
use std::{
    io,
    process::exit,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// No honest question takes this long. A grammar that is lost in a strange file must not keep anyone waiting.
const LOST: Duration = Duration::from_secs(20);
/// Without questions for this long, it ends to give its memory back. Starting again takes a fraction of a second.
const REST: Duration = Duration::from_secs(120);

fn main() {
    match std::env::args().nth(1).as_deref() {
        // For checking that a file contains what its name says.
        Some("--pack") => {
            let mut all: Vec<&str> = Language::ALL.iter().filter(|l| l.grammar().is_some()).filter_map(|l| Some(l.pack()?.id())).collect();
            all.dedup();
            return println!("{}", all.join(" "));
        }
        Some("--licences") => return println!("{}", include_str!(concat!(env!("OUT_DIR"), "/notices.txt"))),
        _ => {}
    }
    let started = Instant::now();
    // When the last question came or was done, in seconds, and whether it is being answered.
    let state = Arc::new((AtomicU64::new(0), AtomicBool::new(false)));
    let seen = state.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(1));
            let since = started.elapsed().as_secs().saturating_sub(seen.0.load(Relaxed));
            let busy = seen.1.load(Relaxed);
            if busy && since > LOST.as_secs() {
                exit(1)
            }
            if !busy && since > REST.as_secs() {
                exit(0)
            }
        }
    });
    let r = hexcomb_code::serve(io::stdin().lock(), io::stdout().lock(), |busy| {
        state.0.store(started.elapsed().as_secs(), Relaxed);
        state.1.store(busy, Relaxed)
    });
    exit(i32::from(r.is_err()))
}
