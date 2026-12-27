//! Hexcomb starts this program for one question, and it ends with the answer. See `hexcomb-tables` for what they say.
//!
//! It never uses the network, never starts another program and never writes a file.
use hexcomb_reader::FOR_SQLITE;
use hexcomb_tables::{Answer, Kind, Question, VERSION};
use std::{
    alloc::System,
    io::{self, Read, Write},
    process::exit,
    thread,
    time::Duration,
};

/// A small file can claim to be huge. Rather than fill the computer's memory, the reader gives up.
const MOST: usize = 1536 << 20;
#[global_allocator]
static MEMORY: cap::Cap<System> = cap::Cap::new(System, MOST);
/// Hexcomb gives up before this. The reader must not go on alone.
const LOST: Duration = Duration::from_secs(120);

fn main() {
    match std::env::args().nth(1).as_deref() {
        // For checking that a file contains what its name says.
        Some("--version") => return println!("reader {VERSION}"),
        Some("--licences") => return println!("{}", include_str!(concat!(env!("OUT_DIR"), "/notices.txt"))),
        _ => {}
    }
    thread::spawn(|| {
        thread::sleep(LOST);
        exit(1)
    });
    exit(i32::from(run().is_err()))
}

fn run() -> io::Result<()> {
    let mut from = io::stdin().lock();
    let mut size = [0; 8];
    from.read_exact(&mut size)?;
    let mut question = vec![];
    (&mut from).take(u64::from_le_bytes(size)).read_to_end(&mut question)?;
    let answer = match serde_json::from_slice::<Question>(&question) {
        Ok(q) => {
            // SQLite has a share of its own.
            if hexcomb_reader::kind(&q) == Kind::Database {
                let _ = MEMORY.set_limit(MOST - FOR_SQLITE);
            }
            hexcomb_reader::answer(q, &mut from)
        }
        Err(e) => Answer::Trouble(format!("The question makes no sense: {e}")),
    };
    // What was read is not needed any more, and the system is quicker at cleaning up than we are.
    let mut to = io::BufWriter::with_capacity(1 << 16, io::stdout().lock());
    serde_json::to_writer(&mut to, &answer)?;
    to.flush()
}
