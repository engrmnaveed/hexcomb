//! Asks the right program about code. Most grammars are part of Hexcomb. The others live in small helper programs made from this
//! same code, which take questions and give answers through pipes.
//!
//! A helper is started when it is needed and ends by itself when nobody asks anything for a while, or when Hexcomb ends. If it
//! crashes, only the answer is lost.
use crate::{Local, Mistake, Place, Read, Spot, Use, look_in, mistakes, read, search, under, uses_inside};
use hexcomb_text::{Colours, Language, Pack, colour};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    borrow::Cow,
    collections::HashMap,
    io::{self, Read as _, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Condvar, Mutex, atomic::AtomicBool},
    time::Duration,
};

/// Everything a helper can be asked. `VERSION` must go up whenever this changes, or anything in the answers.
#[derive(Serialize, Deserialize)]
struct Question<'a> {
    language: Language,
    text: Cow<'a, str>,
    what: What<'a>,
}
#[derive(Serialize, Deserialize)]
enum What<'a> {
    Colours,
    Read,
    Mistakes,
    Under { line: usize, at: usize },
    UsesInside(Cow<'a, Local>),
    LookIn { path: Cow<'a, str>, name: Cow<'a, str>, beside: Cow<'a, [String]> },
}

/// Which helpers this program can talk to. They are kept in a folder with this number.
pub const VERSION: u32 = 1;

/// The most copies of one helper. Searching a project asks from several threads.
const MOST: usize = 3;
/// After this many crashes in a row, a helper is left alone until Hexcomb starts again.
const PATIENCE: usize = 3;
/// No question or answer is larger than this, so a larger number means that something is broken.
const LARGEST: usize = 256 << 20;

struct Helper {
    child: Child,
    to: ChildStdin,
    from: ChildStdout,
}
/// Starts a helper program, to talk to it through pipes.
pub fn start(program: &Path) -> io::Result<Child> {
    let mut c = Command::new(program);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Never in the project, so nothing there can get in the way.
    c.current_dir(program.parent().unwrap_or(Path::new("/")));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    // Linux doesn't start a file that someone may still write to. Right after a download, that can be another program that Hexcomb
    // started at the same moment. It lets go of the file almost at once.
    let mut tries = 0;
    loop {
        match c.spawn() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 100 => tries += 1,
            r => return r,
        }
        std::thread::sleep(Duration::from_millis(10))
    }
}
impl Helper {
    fn start(program: &Path) -> io::Result<Helper> {
        let mut child = start(program)?;
        let pipes = (child.stdin.take(), child.stdout.take());
        let (Some(to), Some(from)) = pipes else { return Err(io::ErrorKind::BrokenPipe.into()) };
        Ok(Helper { child, to, from })
    }
    fn ask(&mut self, question: &[u8]) -> io::Result<Vec<u8>> {
        send(&mut self.to, question)?;
        receive(&mut self.from)?.ok_or(io::ErrorKind::UnexpectedEof.into())
    }
    /// Whether it ended on its own terms, because nobody had asked anything for a while. If it hasn't ended, it does now.
    fn retired(mut self) -> bool {
        drop((self.to, self.from));
        for _ in 0..50 {
            match self.child.try_wait() {
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                r => return r.is_ok_and(|s| s.is_some_and(|s| s.success())),
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        false
    }
}

fn send(to: &mut impl Write, message: &[u8]) -> io::Result<()> {
    to.write_all(&(message.len() as u32).to_le_bytes())?;
    to.write_all(message)?;
    to.flush()
}
/// `None` means that the other side is gone.
fn receive(from: &mut impl io::Read) -> io::Result<Option<Vec<u8>>> {
    let mut size = [0; 4];
    match from.read_exact(&mut size) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        r => r?,
    }
    let size = u32::from_le_bytes(size) as usize;
    if size > LARGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut message = vec![];
    from.take(size as u64).read_to_end(&mut message)?;
    if message.len() < size { Err(io::ErrorKind::UnexpectedEof.into()) } else { Ok(Some(message)) }
}

/// What a helper program does: answers questions until there are none left. `busy` hears when it starts on one, and when it is done.
pub fn serve(mut from: impl io::Read, mut to: impl Write, busy: impl Fn(bool)) -> io::Result<()> {
    while let Some(q) = receive(&mut from)? {
        busy(true);
        let q: Question = serde_json::from_slice(&q)?;
        let (text, l) = (q.text.as_ref(), q.language);
        let answer = match q.what {
            What::Colours => serde_json::to_vec(&colour(text, l, None)),
            What::Read => serde_json::to_vec(&read(text, l)),
            What::Mistakes => serde_json::to_vec(&mistakes(text, l)),
            What::Under { line, at } => serde_json::to_vec(&under(text, l, line, at)),
            What::UsesInside(local) => serde_json::to_vec(&uses_inside(text, l, &local)),
            What::LookIn { path, name, beside } => serde_json::to_vec(&look_in(&path, text, l, &name, &beside)),
        };
        send(&mut to, &answer?)?;
        busy(false)
    }
    Ok(())
}

#[derive(Default)]
struct Crew {
    idle: Vec<Helper>,
    /// How many there are, busy ones included.
    all: usize,
    crashes: usize,
}

/// All grammars there are: those inside Hexcomb, and the helpers in a folder.
#[derive(Default)]
pub struct Grammars {
    folder: Option<PathBuf>,
    crews: Mutex<HashMap<Pack, Crew>>,
    back: Condvar,
}

impl Grammars {
    /// `folder` is where helper programs are kept.
    pub fn new(folder: Option<PathBuf>) -> Self {
        Grammars { folder, ..Grammars::default() }
    }
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
    /// Where the program for a pack belongs.
    pub fn program(&self, p: Pack) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(format!("{}{}", p.file(), std::env::consts::EXE_SUFFIX)))
    }
    pub fn has(&self, p: Pack) -> bool {
        self.program(p).is_some_and(|f| f.is_file())
    }
    /// Whether anything can be said about a language right now.
    pub fn knows(&self, l: Language) -> bool {
        l.grammar().is_some() || l.pack().is_some_and(|p| self.has(p))
    }

    /// Whether it is worth asking about a language now. A helper that crashed too often is left alone.
    pub fn works(&self, l: Language) -> bool {
        let patient = |p| self.crews.lock().unwrap().get(&p).is_none_or(|c| c.crashes < PATIENCE);
        self.knows(l) && (l.grammar().is_some() || l.pack().is_some_and(patient))
    }

    pub fn colour(&self, text: &str, l: Language) -> Option<Colours> {
        if l.grammar().is_some() { colour(text, l, None) } else { self.ask(l, text, What::Colours)? }
    }
    pub fn read(&self, text: &str, l: Language) -> Option<Read> {
        if l.grammar().is_some() { read(text, l) } else { self.ask(l, text, What::Read)? }
    }
    /// The syntax errors in a text. `None` if nobody knows, because the grammar isn't here or its helper crashed.
    pub fn mistakes(&self, text: &str, l: Language) -> Option<Vec<Mistake>> {
        // No grammar reads a text that is too large, and asking again would change nothing.
        if l.grammar().is_some() || text.len() > crate::LARGEST {
            return Some(mistakes(text, l));
        }
        self.ask(l, text, What::Mistakes)
    }
    pub fn under(&self, text: &str, l: Language, line: usize, at: usize) -> Option<Use> {
        if l.grammar().is_some() { under(text, l, line, at) } else { self.ask(l, text, What::Under { line, at })? }
    }
    pub fn uses_inside(&self, text: &str, l: Language, local: &Local) -> Vec<Spot> {
        if l.grammar().is_some() {
            uses_inside(text, l, local)
        } else {
            self.ask(l, text, What::UsesInside(Cow::Borrowed(local))).unwrap_or_default()
        }
    }
    pub fn look_in(&self, path: &str, text: &str, l: Language, name: &str, beside: &[String]) -> Vec<Place> {
        if l.grammar().is_some() {
            return look_in(path, text, l, name, beside);
        }
        self.ask(l, text, What::LookIn { path: path.into(), name: name.into(), beside: beside.into() }).unwrap_or_default()
    }
    /// Finds a name in every file of a project that can use it. Results arrive file by file, in no particular order.
    /// Looking only for definitions is quicker, because files that merely use the name can be skipped.
    #[allow(clippy::too_many_arguments)]
    pub fn look(
        &self,
        root: &Path,
        name: &str,
        language: Language,
        definitions: bool,
        beside: &[String],
        stop: &[&AtomicBool],
        found: impl Fn(Vec<Place>) + Sync,
    ) {
        search::look(root, name, language, definitions, stop, |path, text, l| {
            let mut places = self.look_in(&path, &text, l, name, beside);
            if definitions {
                places.retain(|p| p.defines.is_some())
            }
            if !places.is_empty() {
                found(places)
            }
        })
    }

    fn ask<T: DeserializeOwned>(&self, language: Language, text: &str, what: What) -> Option<T> {
        let pack = language.pack()?;
        let program = self.program(pack)?;
        if text.len() > crate::LARGEST || !program.is_file() {
            return None;
        }
        let question = serde_json::to_vec(&Question { language, text: text.into(), what }).ok()?;
        // The second time is for a helper that ended just now. Several may have, so each gets its turn.
        for _ in 0..=MOST {
            let mut h = self.hire(pack, &program)?;
            let answer = h.ask(&question);
            if let Some(a) = answer.as_ref().ok().and_then(|a| serde_json::from_slice(a).ok()) {
                self.with(pack, |c| {
                    c.idle.push(h);
                    c.crashes = 0
                });
                return Some(a);
            }
            // An answer that makes no sense is as bad as none.
            let crashed = !h.retired() || answer.is_ok();
            self.with(pack, |c| {
                c.all -= 1;
                c.crashes += usize::from(crashed)
            });
            if crashed {
                return None;
            }
        }
        None
    }
    fn with(&self, p: Pack, f: impl FnOnce(&mut Crew)) {
        f(self.crews.lock().unwrap().entry(p).or_default());
        self.back.notify_all()
    }
    /// A helper that is free, or a new one. Waits if there are enough of them already.
    fn hire(&self, p: Pack, program: &Path) -> Option<Helper> {
        let mut crews = self.crews.lock().unwrap();
        loop {
            let c = crews.entry(p).or_default();
            if c.crashes >= PATIENCE {
                return None;
            }
            if let Some(h) = c.idle.pop() {
                return Some(h);
            }
            if c.all < MOST {
                c.all += 1;
                break;
            }
            crews = self.back.wait(crews).unwrap()
        }
        drop(crews);
        let h = Helper::start(program);
        if h.is_err() {
            self.with(p, |c| {
                c.all -= 1;
                c.crashes += 1
            })
        }
        h.ok()
    }
}
