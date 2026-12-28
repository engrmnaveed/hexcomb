//! Moving files and folders, also to another disk. That takes a while there, and nothing may get lost meanwhile, whoever writes into
//! them, and whenever Hexcomb ends.
//!
//! On the way to another disk, everything first moves into a box beside it, `.hexcomb-(pid)-(n)`, where nobody finds it any more who
//! would go on writing. Git ignores what is in a box. Then it is copied into another box at the other end, and gets its place there.
//! Before all that, a note in Hexcomb's own folder says what is on its way, and the next start finishes it or puts it back.
//!
//! The next start does that without a question, so nobody else may be able to write such a note. Nothing from a project ever gets into
//! the folder `moving`, and a note can't say what to remove: that is always a box, or what is the same in the copy.
use crate::{
    atomic,
    disk::{Stamp, aside, stamp},
};
use hexcomb_git::real;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    time::{Duration, Instant},
};

/// What could not be removed after all of it was copied: where it is now, and why.
pub type Rest = Option<(PathBuf, io::Error)>;
/// Notes are kept that long if the disk they are about isn't there.
const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

static ENDING: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Lives as long as something changes files.
pub(crate) struct Busy(());
pub(crate) fn busy() -> Busy {
    BUSY.fetch_add(1, SeqCst);
    Busy(())
}
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, SeqCst);
    }
}
/// Hexcomb ends. Whatever is on its way goes back, and that gets a moment. If it isn't enough, the next start does it.
pub fn wind_down(patience: Duration) {
    ENDING.store(true, SeqCst);
    let start = Instant::now();
    while BUSY.load(SeqCst) > 0 && start.elapsed() < patience {
        std::thread::sleep(Duration::from_millis(5))
    }
}
pub(crate) fn ending() -> bool {
    ENDING.load(SeqCst)
}

fn there(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Moves a file or a folder with everything in it to a folder of copies, `deleted/(date)`. Nothing is ever covered, and if not all of
/// it can be copied to another disk, everything stays where it was.
pub fn put_away(place: &Path, keep: &Path, path: &str) -> io::Result<Rest> {
    go(place, keep, path, false)
}
/// Moves it out of there again, to any place.
pub fn bring_back(keep: &Path, path: &str, place: &Path) -> io::Result<Rest> {
    go(place, keep, path, true)
}
fn go(place: &Path, keep: &Path, path: &str, back: bool) -> io::Result<Rest> {
    let kept = keep.join(path);
    let (from, to) = if back { (kept.as_path(), place) } else { (place, kept.as_path()) };
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?
    }
    match atomic::rename_new(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => carry(place, keep, path, back),
        r => r.map(|()| None),
    }
}
fn carry(place: &Path, keep: &Path, path: &str, back: bool) -> io::Result<Rest> {
    let odd = || io::Error::from(io::ErrorKind::InvalidInput);
    let (state, date) = (keep.ancestors().nth(2).ok_or_else(odd)?, keep.file_name().ok_or_else(odd)?);
    let name = |p: &Path| Some(aside(p).ok()?.file_name()?.to_str()?.to_string());
    let place = real(place.parent().ok_or_else(odd)?)?.join(place.file_name().ok_or_else(odd)?);
    let boxes = [name(&place).ok_or_else(odd)?, name(&keep.join(path)).ok_or_else(odd)?];
    let note = Note { back, place, kept: Path::new(date).join(path), boxes };
    let trip = note.trip(state).ok_or_else(odd)?;
    if there(&trip.to) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let (file, mine) = note.write_down(state)?;
    let r = trip.pack().and_then(|()| trip.copy()).map(|known| trip.unpack(&|p| known.get(p).is_some_and(|s| *s == state_of(p))));
    // If it could not even go back, the next start tries again.
    if r.is_ok() || !there(&trip.away) {
        let _ = fs::remove_file(file);
    }
    drop(mine);
    r
}

/// What the next start needs to know. It says as little as possible, and everything else follows from it.
#[derive(Serialize, Deserialize, Debug)]
struct Note {
    /// Whether it is on its way back from the copies.
    back: bool,
    /// Where it belongs, or shall go.
    place: PathBuf,
    /// Its place in the folder `deleted`.
    kept: PathBuf,
    /// The names of the boxes beside these two.
    boxes: [String; 2],
}
impl Note {
    /// The note is locked for as long as this program works on it, however that ends. It gets its name only when it is complete and
    /// locked, so nobody ever sees it otherwise.
    fn write_down(&self, state: &Path) -> io::Result<(PathBuf, File)> {
        let all = state.join("moving");
        fs::create_dir_all(&all)?;
        let name = |n: u32| all.join(format!("{}-{n}.new", std::process::id()));
        let new = (0..).map(name).find(|p| !there(p) && !there(&p.with_extension("json"))).ok_or(io::ErrorKind::AlreadyExists)?;
        let mut f = File::create_new(&new)?;
        // Another start may just be looking at it, so this waits. Where a disk knows no locks, nobody else gets one either, and leaves
        // it alone.
        let _ = f.lock();
        let file = new.with_extension("json");
        let done = f.write_all(serde_json::to_string(self)?.as_bytes()).and_then(|()| f.sync_all()).and_then(|()| fs::rename(&new, &file));
        done.inspect_err(|_| drop(fs::remove_file(&new)))?;
        Ok((file, f))
    }
    /// The four places, or nothing if this can't be a note of ours.
    fn trip(&self, state: &Path) -> Option<Trip> {
        let plain = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
        let climbs = |p: &Path| p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir));
        if !plain(&self.kept) || self.kept.components().count() < 2 || !self.place.is_absolute() || climbs(&self.place) {
            return None;
        }
        let kept = state.join("deleted").join(&self.kept);
        let inner = |p: &Path, name: &str| is_name(name).then_some(p.parent()?.join(name).join(p.file_name()?));
        let (here, copy) = (inner(&self.place, &self.boxes[0])?, inner(&kept, &self.boxes[1])?);
        let place = self.place.clone();
        Some(if self.back {
            Trip { from: kept, away: copy, part: here, to: place }
        } else {
            Trip { from: place, away: here, part: copy, to: kept }
        })
    }
}

/// Something on its way to another disk. On which part of the way it is shows in what is there.
#[derive(Debug)]
struct Trip {
    from: PathBuf,
    /// Its place in the box beside `from`.
    away: PathBuf,
    /// The place of the copy, in the box beside `to`, until the copy is complete.
    part: PathBuf,
    to: PathBuf,
}
impl Trip {
    fn pack(&self) -> io::Result<()> {
        make_box(&self.away)?;
        atomic::rename_new(&self.from, &self.away).inspect_err(|_| drop_box(&self.away))
    }
    /// Returns everything that was copied, in the state in which it was. If anything fails, all of it goes back.
    fn copy(&self) -> io::Result<Known> {
        let r = make_box(&self.part).and_then(|()| copy_all(&self.away, &self.part));
        match r.and_then(|known| atomic::rename_new(&self.part, &self.to).map(|()| known)) {
            Ok(known) => {
                drop_box(&self.part);
                Ok(known)
            }
            Err(e) => match self.put_back() {
                Ok(()) => Err(e),
                Err(_) => Err(io::Error::new(e.kind(), format!("{e}. It is in {} now", self.away.display()))),
            },
        }
    }
    /// The user's own files come first, and only then the copy goes.
    fn put_back(&self) -> io::Result<()> {
        let r = atomic::rename_new(&self.away, &self.from);
        drop_box(&self.away);
        self.drop_copy();
        r
    }
    /// Removes a copy that isn't complete, as far as it is one. In a project, somebody may have found it and changed something.
    fn drop_copy(&self) {
        if is_box(&self.part) {
            let first = if there(&self.from) { &self.from } else { &self.away };
            let _ = remove_if(&self.part, &|p| begins_like(p, &beside(p, &self.part, first)).unwrap_or(false));
        }
        drop_box(&self.part)
    }
    /// Removes what is known to be in the copy, and nothing else. A program can still be at work in the folder.
    fn unpack(&self, known: &dyn Fn(&Path) -> bool) -> Rest {
        let why = remove_if(&self.away, known);
        drop_box(&self.away);
        why.map(|e| (self.away.clone(), e))
    }
}
/// The place in one folder that belongs to one in another.
fn beside(p: &Path, of: &Path, other: &Path) -> PathBuf {
    p.strip_prefix(of).ok().filter(|r| !r.as_os_str().is_empty()).map_or(other.into(), |r| other.join(r))
}

fn notes(state: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(state.join("moving")).into_iter().flatten().flatten().map(|f| f.path())
}
/// Finishes what an earlier Hexcomb was about when it ended, or puts it back. Returns what the user should know about it.
pub fn finish(state: &Path) -> Vec<String> {
    let mut said = vec![];
    for file in notes(state) {
        let Ok(mut f) = File::options().read(true).write(true).open(&file) else { continue };
        // Whoever holds the lock is still working on it.
        if f.try_lock().is_err() {
            continue;
        }
        let age = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        let kind = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        let mut text = String::new();
        let trip = f.read_to_string(&mut text).ok().and_then(|_| serde_json::from_str::<Note>(&text).ok()).and_then(|n| n.trip(state));
        // One without its final name was never acted on.
        let old = age > if kind == "new" { Duration::from_secs(60) } else { YEAR };
        let (true, false, Some(t)) = (matches!(kind, "json" | "told"), old, trip) else {
            if old {
                let _ = fs::remove_file(&file);
            }
            continue;
        };
        // The disk may not be there right now.
        if ![&t.from, &t.to].iter().all(|p| p.parent().is_some_and(Path::exists)) {
            continue;
        }
        let what = t.from.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Whether this is over, and what to say. What isn't over is said only once.
        let (over, say) = if there(&t.away) {
            if there(&t.to) && !there(&t.part) {
                drop_box(&t.part);
                let rest = t.unpack(&|p| same(p, &beside(p, &t.away, &t.to)).unwrap_or(false));
                let to = t.to.display();
                (true, rest.map(|(p, why)| format!("It is in {to} now, but something is still in {}: {why}", p.display())))
            } else {
                match t.put_back() {
                    Ok(()) => (true, Some(format!("It is back in {}", t.from.parent().unwrap_or(&t.from).display()))),
                    Err(why) => {
                        let why =
                            if why.kind() == io::ErrorKind::AlreadyExists { "something else is there".into() } else { why.to_string() };
                        (false, Some(format!("It is in {} now, and could not go back: {why}", t.away.display())))
                    }
                }
            }
        } else if there(&t.from) {
            // It had not begun, or it went back already. What the copy has and this doesn't may be all that is left of it, and stays.
            drop_box(&t.away);
            t.drop_copy();
            (true, None)
        } else if there(&t.to) && !there(&t.part) {
            // Most likely all is done. But if the disk is gone, there can be a rest on it.
            (false, None)
        } else {
            let part = if there(&t.part) { format!(" What was copied until then is in {}.", t.part.display()) } else { String::new() };
            (
                false,
                Some(format!(
                    "It was in {}, and isn't there any more. If that disk comes back, the next start puts it back.{part}",
                    t.away.display()
                )),
            )
        };
        if let Some(s) = say.filter(|_| over || kind != "told") {
            said.push(format!("Hexcomb ended while it moved {what}. {s}"))
        }
        let _ = if over { fs::remove_file(&file) } else { fs::rename(&file, file.with_extension("told")) };
    }
    said
}
/// The folders of copies that something is still on its way to or from.
pub(crate) fn under_way(state: &Path) -> HashSet<String> {
    let note = |p: PathBuf| serde_json::from_slice::<Note>(&fs::read(p).ok()?).ok();
    // With a complete copy and nothing else, it is most likely done, and the copy is as old as any other.
    let done = |n: &Note| n.trip(state).is_none_or(|t| there(&t.to) && !there(&t.part) && !there(&t.away));
    let date = |n: Note| Some(n.kept.components().next()?.as_os_str().to_str()?.to_string());
    notes(state).filter_map(note).filter(|n| !done(n)).filter_map(date).collect()
}

// ---- Boxes ----------------------------------------------------------------------------------------------------------------
/// The name that `aside` gives.
fn is_name(n: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    n.strip_prefix(".hexcomb-").and_then(|r| r.split_once('-')).is_some_and(|(a, b)| number(a) && number(b))
}
fn make_box(inner: &Path) -> io::Result<()> {
    let b = inner.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir(b)?;
    // What Git ignored before must not be taken into a commit from here.
    fs::write(b.join(".gitignore"), "*\n").inspect_err(|_| drop(fs::remove_dir(b)))
}
/// Whether something is in a box that Hexcomb has made.
fn is_box(inner: &Path) -> bool {
    let Some(b) = inner.parent().filter(|b| fs::symlink_metadata(b).is_ok_and(|m| m.is_dir())) else { return false };
    b.file_name().and_then(|n| n.to_str()).is_some_and(is_name) && fs::read(b.join(".gitignore")).is_ok_and(|t| t == b"*\n")
}
/// Removes a box if nothing is in it any more, also one that was only half made.
fn drop_box(inner: &Path) {
    let Some(b) = inner.parent().filter(|b| b.file_name().and_then(|n| n.to_str()).is_some_and(is_name) && !there(inner)) else { return };
    let made = is_box(inner);
    if made {
        let _ = fs::remove_file(b.join(".gitignore"));
    }
    // This removes only an empty folder.
    if fs::remove_dir(b).is_err() && made {
        let _ = fs::write(b.join(".gitignore"), "*\n");
    }
}

// ---- Copying and removing -------------------------------------------------------------------------------------------------
/// What was copied, and for files the state in which they were.
type Known = HashMap<PathBuf, Option<Stamp>>;

fn state_of(p: &Path) -> Option<Stamp> {
    fs::symlink_metadata(p).ok().filter(|m| m.is_file()).and_then(|_| stamp(p))
}

/// Copies everything, and again whatever changed meanwhile. A program can still have a file open whose name is another one now.
fn copy_all(from: &Path, to: &Path) -> io::Result<Known> {
    let (mut known, mut folders) = (Known::new(), vec![]);
    for _ in 0..20 {
        if copy_news(from, to, &mut known, &mut folders)? == 0 {
            break;
        }
    }
    // Only now, because nothing could be put into a folder that is only for reading.
    folders.into_iter().rev().try_for_each(|(p, rights)| fs::set_permissions(p, rights))?;
    Ok(known)
}
fn copy_news(from: &Path, to: &Path, known: &mut Known, folders: &mut Vec<(PathBuf, fs::Permissions)>) -> io::Result<usize> {
    if ending() {
        return Err(io::Error::other("Hexcomb ends"));
    }
    let m = fs::symlink_metadata(from)?;
    if m.is_dir() {
        let mut n = 0;
        if known.insert(from.into(), None).is_none() {
            fs::create_dir(to)?;
            folders.push((to.into(), m.permissions()));
            n += 1
        }
        for f in fs::read_dir(from)? {
            let f = f?;
            match copy_news(&f.path(), &to.join(f.file_name()), known, folders) {
                // Its own program has just removed it.
                Err(e) if e.kind() == io::ErrorKind::NotFound && !there(&f.path()) => {}
                r => n += r?,
            }
        }
        return Ok(n);
    }
    if m.is_symlink() {
        if known.insert(from.into(), None).is_none() {
            let at = fs::read_link(from)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(at, to)?;
            #[cfg(windows)]
            if from.is_dir() { std::os::windows::fs::symlink_dir(at, to) } else { std::os::windows::fs::symlink_file(at, to) }?;
            return Ok(1);
        }
        return Ok(0);
    }
    if !m.is_file() {
        return Err(io::Error::other(format!("{} is neither a file nor a folder", from.display())));
    }
    let now = stamp(from);
    if known.insert(from.into(), now) == Some(now) {
        return Ok(0);
    }
    // A file that is only for reading can't be copied over.
    let _ = fs::remove_file(to);
    fs::copy(from, to)?;
    // It is the same file as before, so whoever remembers its state should recognise it.
    if let Ok(t) = m.modified() {
        let rights = m.permissions();
        let f = if cfg!(unix) { File::open(to) } else { File::options().write(true).open(to) };
        let _ = f.and_then(|f| f.set_modified(t));
        fs::set_permissions(to, rights)?
    }
    Ok(1)
}

/// Removes everything that is `known`, and the folders that are empty then. Returns the first reason why something stayed.
fn remove_if(p: &Path, known: &dyn Fn(&Path) -> bool) -> Option<io::Error> {
    let Ok(m) = fs::symlink_metadata(p) else { return None };
    let new = || io::Error::other("something new came into it");
    if m.is_dir() {
        let mut why = None;
        match fs::read_dir(p) {
            Ok(all) => all.flatten().for_each(|f| why = why.take().or(remove_if(&f.path(), known))),
            Err(e) => return Some(e),
        }
        return why.or_else(|| fs::remove_dir(p).err()).map(|e| if e.kind() == io::ErrorKind::DirectoryNotEmpty { new() } else { e });
    }
    if !known(p) {
        return Some(new());
    }
    let r = fs::remove_file(p);
    #[cfg(windows)]
    let r = r.or_else(|_| {
        // Files that are only for reading can't be removed there.
        let mut rights = m.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        fs::set_permissions(p, rights).and_then(|()| fs::remove_file(p))
    });
    r.err()
}

/// Whether two files, or two links, are the same.
fn same(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(begins_like(a, b)? && fs::symlink_metadata(a)?.len() == fs::symlink_metadata(b)?.len())
}
/// Whether a file is the same as another one, as far as it goes. A copy that broke off is like that.
fn begins_like(a: &Path, b: &Path) -> io::Result<bool> {
    let (m, n) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
    if m.is_symlink() || n.is_symlink() {
        return Ok(m.is_symlink() && n.is_symlink() && fs::read_link(a)? == fs::read_link(b)?);
    }
    // A link on the way could lead back to the very same file, and that isn't a copy.
    if !m.is_file() || !n.is_file() || m.len() > n.len() || a.canonicalize()? == b.canonicalize()? {
        return Ok(false);
    }
    let (a, b) = (File::open(a)?, File::open(b)?);
    let part = |f: &File, most: usize| {
        let mut v = vec![];
        f.take(most as u64).read_to_end(&mut v).map(|_| v)
    };
    loop {
        let x = part(&a, 1 << 16)?;
        if x.is_empty() || x != part(&b, x.len())? {
            return Ok(x.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATE: &str = "2026-01-01 10.00.00";
    /// A folder in a project, and the folder for its copy.
    struct Farm {
        top: PathBuf,
        state: PathBuf,
        keep: PathBuf,
        big: PathBuf,
    }
    impl Drop for Farm {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.top);
        }
    }
    impl Farm {
        fn new(name: &str) -> Farm {
            let top = std::env::temp_dir().join(format!("hexcomb-moving-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&top);
            fs::create_dir_all(&top).unwrap();
            let top = real(&top).unwrap();
            let (big, state) = (top.join("farm/big"), top.join("state"));
            let keep = state.join("deleted").join(DATE);
            fs::create_dir_all(big.join("deep/empty")).unwrap();
            fs::create_dir_all(&keep).unwrap();
            fs::write(big.join("a"), "a").unwrap();
            fs::write(big.join("deep/b"), "b").unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink("nowhere", big.join("link")).unwrap();
            Farm { top, state, keep, big }
        }
        fn note(&self, back: bool) -> Note {
            let boxes = [".hexcomb-1-0".into(), ".hexcomb-1-1".into()];
            Note { back, place: self.big.clone(), kept: Path::new(DATE).join("big"), boxes }
        }
        fn farm(&self) -> Vec<String> {
            names(&self.top.join("farm"))
        }
        fn notes(&self) -> Vec<String> {
            names(&self.state.join("moving"))
        }
    }
    fn names(p: &Path) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(p).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
    fn text(p: &Path) -> String {
        fs::read_to_string(p).unwrap_or_default()
    }
    fn complete(p: &Path) -> bool {
        let link = !cfg!(unix) || fs::read_link(p.join("link")).is_ok_and(|l| l == Path::new("nowhere"));
        link && p.join("deep/empty").is_dir() && text(&p.join("a")) == "a" && text(&p.join("deep/b")) == "b"
    }

    #[test]
    fn everything_arrives_or_nothing_goes() {
        let f = Farm::new("all");
        assert!(carry(&f.big, &f.keep, "big", false).unwrap().is_none());
        assert!(complete(&f.keep.join("big")) && f.farm().is_empty() && names(&f.keep) == ["big"] && f.notes().is_empty());
        // And back again, but not over something.
        fs::write(&f.big, "taken").unwrap();
        assert_eq!(carry(&f.big, &f.keep, "big", true).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        fs::remove_file(&f.big).unwrap();
        assert!(carry(&f.big, &f.keep, "big", true).unwrap().is_none());
        assert!(complete(&f.big) && f.farm() == ["big"] && names(&f.keep).is_empty() && f.notes().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Something in it can't be read, so the whole of it can't be copied. The administrator can read everything.
            fs::set_permissions(f.big.join("deep/b"), fs::Permissions::from_mode(0o000)).unwrap();
            if fs::read(f.big.join("deep/b")).is_err() {
                assert!(carry(&f.big, &f.keep, "big", false).is_err());
                assert!(f.farm() == ["big"] && names(&f.keep).is_empty() && f.notes().is_empty());
            }
            fs::set_permissions(f.big.join("deep/b"), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(complete(&f.big));
        }
    }

    #[test]
    fn what_comes_after_the_copying_stays() {
        let f = Farm::new("late");
        let t = f.note(false).trip(&f.state).unwrap();
        t.pack().unwrap();
        assert_eq!((f.farm(), text(&f.top.join("farm/.hexcomb-1-0/.gitignore"))), (vec![".hexcomb-1-0".to_string()], "*\n".into()));
        let known = t.copy().unwrap();
        // A program that still works in the folder makes a file, and writes into another one.
        fs::write(t.away.join("deep/new"), "new").unwrap();
        fs::write(t.away.join("a"), "a and more").unwrap();
        let (rest, why) = t.unpack(&|p| known.get(p).is_some_and(|s| *s == state_of(p))).unwrap();
        assert_eq!((names(&rest), names(&rest.join("deep"))), (vec!["a".to_string(), "deep".into()], vec!["new".to_string()]));
        assert_eq!(why.to_string(), "something new came into it");
        assert!(complete(&f.keep.join("big")) && is_box(&t.away), "and Git still ignores it");
    }

    #[test]
    fn the_next_start_puts_back_what_was_not_copied_yet() {
        for back in [false, true] {
            let f = Farm::new(if back { "back" } else { "out" });
            if back {
                fs::rename(&f.big, f.keep.join("big")).unwrap()
            }
            let t = f.note(back).trip(&f.state).unwrap();
            // While it is at work, nobody else touches it, and its copies are not old, whatever their date says.
            let (_, mine) = f.note(back).write_down(&f.state).unwrap();
            t.pack().unwrap();
            make_box(&t.part).unwrap();
            fs::create_dir(&t.part).unwrap();
            fs::write(t.part.join("a"), "a").unwrap();
            assert!(finish(&f.state).is_empty() && t.away.exists() && t.part.exists());
            if cfg!(unix) {
                assert!(under_way(&f.state).contains(DATE))
            }
            // It ends in the middle of copying.
            drop(mine);
            let home = t.from.parent().unwrap().display();
            assert_eq!(finish(&f.state), [format!("Hexcomb ended while it moved big. It is back in {home}")]);
            assert!(complete(&t.from) && f.notes().is_empty() && !t.part.parent().unwrap().exists());
            assert_eq!((f.farm().len(), names(&f.keep).len()), if back { (0, 1) } else { (1, 0) });
        }
    }

    #[test]
    fn the_next_start_removes_only_what_is_in_the_copy() {
        let f = Farm::new("rest");
        let t = f.note(false).trip(&f.state).unwrap();
        drop(f.note(false).write_down(&f.state).unwrap());
        t.pack().unwrap();
        t.copy().unwrap();
        fs::remove_file(t.away.join("a")).unwrap();
        fs::write(t.away.join("deep/new"), "new").unwrap();
        fs::write(t.away.join("deep/b"), "B").unwrap();
        let said = finish(&f.state);
        assert!(said.len() == 1 && said[0].contains("but something is still in"), "{said:?}");
        assert!(complete(&t.to) && names(&t.away) == ["deep"] && names(&t.away.join("deep")) == ["b", "new"] && f.notes().is_empty());
        // Now it is over. A note that stays because of a crash at the very end doesn't keep the copy for longer.
        fs::remove_dir_all(t.away.parent().unwrap()).unwrap();
        drop(f.note(false).write_down(&f.state).unwrap());
        assert!(finish(&f.state).is_empty() && f.notes() == [format!("{}-0.told", std::process::id())]);
        assert!(!under_way(&f.state).contains(DATE));
        // If what looks like the copy is only a link to the same files, nothing goes at all.
        #[cfg(unix)]
        {
            let f = Farm::new("link");
            let t = f.note(false).trip(&f.state).unwrap();
            drop(f.note(false).write_down(&f.state).unwrap());
            t.pack().unwrap();
            std::os::unix::fs::symlink(&t.away, &t.to).unwrap();
            finish(&f.state);
            assert!(text(&t.away.join("a")) == "a" && text(&t.away.join("deep/b")) == "b");
        }
    }

    #[test]
    fn a_copy_that_broke_off_goes_unless_somebody_worked_on_it() {
        for changed in [false, true] {
            let f = Farm::new(if changed { "worked-on" } else { "broke-off" });
            fs::write(f.big.join("a"), "a long text").unwrap();
            fs::rename(&f.big, f.keep.join("big")).unwrap();
            let t = f.note(true).trip(&f.state).unwrap();
            drop(f.note(true).write_down(&f.state).unwrap());
            t.pack().unwrap();
            make_box(&t.part).unwrap();
            fs::create_dir_all(t.part.join("deep")).unwrap();
            fs::write(t.part.join("a"), "a long").unwrap();
            fs::write(t.part.join("deep/b"), if changed { "my own words" } else { "" }).unwrap();
            assert!(finish(&f.state)[0].contains("It is back in"));
            assert_eq!(text(&t.from.join("a")), "a long text");
            assert_eq!(
                (t.part.join("a").exists(), text(&t.part.join("deep/b"))),
                (false, if changed { "my own words".into() } else { String::new() })
            );
            assert_eq!(f.farm().len(), usize::from(changed), "{:?}", f.farm());
        }
    }

    #[test]
    fn what_is_missing_or_taken_is_said_once_and_can_come_back() {
        let f = Farm::new("gone");
        let t = f.note(false).trip(&f.state).unwrap();
        drop(f.note(false).write_down(&f.state).unwrap());
        t.pack().unwrap();
        make_box(&t.part).unwrap();
        fs::create_dir(&t.part).unwrap();
        fs::write(t.part.join("a"), "a").unwrap();
        // The folder where a disk belongs can be there without the disk.
        let (farm, disk) = (f.top.join("farm"), f.top.join("disk"));
        fs::rename(&farm, &disk).unwrap();
        fs::create_dir(&farm).unwrap();
        let said = finish(&f.state);
        assert!(said.len() == 1 && said[0].contains("isn't there any more") && said[0].contains(&t.part.display().to_string()), "{said:?}");
        assert!(finish(&f.state).is_empty() && t.part.exists() && under_way(&f.state).contains(DATE));
        fs::remove_dir(&farm).unwrap();
        assert!(finish(&f.state).is_empty() && !f.notes().is_empty(), "or the folder isn't there either");
        // The disk is back, but something else is in the place by now.
        fs::rename(&disk, &farm).unwrap();
        fs::write(&f.big, "new").unwrap();
        finish(&f.state);
        assert!(complete(&t.away) && text(&f.big) == "new" && !f.notes().is_empty());
        fs::remove_file(&f.big).unwrap();
        assert!(finish(&f.state)[0].contains("It is back in"));
        assert!(complete(&f.big) && f.farm() == ["big"] && f.notes().is_empty() && !under_way(&f.state).contains(DATE));
        // A copy may be all that is left, so it stays if there is any doubt. An empty box doesn't.
        drop(f.note(false).write_down(&f.state).unwrap());
        fs::create_dir(t.away.parent().unwrap()).unwrap();
        make_box(&t.part).unwrap();
        fs::write(&t.part, "a part").unwrap();
        assert!(finish(&f.state).is_empty() && f.notes().is_empty() && text(&t.part) == "a part" && f.farm() == ["big"]);
        // Where there is no doubt, nothing stays.
        fs::remove_dir_all(t.part.parent().unwrap()).unwrap();
        drop(f.note(false).write_down(&f.state).unwrap());
        make_box(&t.part).unwrap();
        fs::create_dir(&t.part).unwrap();
        fs::write(t.part.join("a"), "a").unwrap();
        assert!(finish(&f.state).is_empty() && names(&f.keep).is_empty() && complete(&f.big));
    }

    #[test]
    fn a_note_can_never_lead_to_anything_but_a_box() {
        let f = Farm::new("forged");
        let precious = f.top.join("precious");
        fs::create_dir(&precious).unwrap();
        fs::write(precious.join("a.txt"), "years of work").unwrap();
        // A file from a project ends up among the copies, whatever it is called, and nobody reads it there.
        let four = |a: &str| f.top.join(a).to_string_lossy().into_owned();
        let old = serde_json::json!({ "from": four("x"), "away": four("other"), "part": four("precious"), "to": four("y") }).to_string();
        for name in [".hexcomb-moving", "1-1.json", "moving"] {
            fs::write(f.top.join("farm").join(name), &old).unwrap();
            put_away(&f.top.join("farm").join(name), &f.keep, name).unwrap();
        }
        assert!(finish(&f.state).is_empty() && f.notes().is_empty());
        // Even one in the right folder does no harm if it isn't one of ours.
        let good = |n: Note| n.trip(&f.state).is_some();
        assert!(good(f.note(false)) && good(f.note(true)));
        let names = ["..", "", "precious", ".hexcomb-1", ".hexcomb-1-", ".hexcomb-1-0/../precious", ".hexcomb-a-0", "/", ".hexcomb-1-0/x"];
        for b in names {
            assert!(!good(Note { boxes: [b.into(), ".hexcomb-1-1".into()], ..f.note(false) }), "{b}");
            assert!(!good(Note { boxes: [".hexcomb-1-1".into(), b.into()], ..f.note(true) }), "{b}");
        }
        for k in ["../../precious/a", "/precious/a", DATE, "", "x/../../../precious/a"] {
            assert!(!good(Note { kept: k.into(), ..f.note(true) }), "{k}")
        }
        // Joining would resolve this in some paths on Windows.
        let climbs = ["farm", "..", "precious"].iter().fold(four(""), |p, n| format!("{p}{}{n}", std::path::MAIN_SEPARATOR));
        for p in [Path::new("precious"), Path::new(&climbs), Path::new("/"), Path::new("")] {
            assert!(!good(Note { place: p.into(), ..f.note(true) }), "{p:?}")
        }
        fs::create_dir_all(f.state.join("moving")).unwrap();
        fs::write(f.state.join("moving/1-1.json"), &old).unwrap();
        fs::write(f.state.join("moving/1-2.json"), "{").unwrap();
        assert!(finish(&f.state).is_empty());
        // A folder that is only called like a box isn't one.
        let mut n = f.note(true);
        n.place = f.top.join("farm/precious");
        let t = n.trip(&f.state).unwrap();
        fs::create_dir_all(&t.part).unwrap();
        fs::write(t.part.join("a.txt"), "years of work").unwrap();
        fs::rename(&f.big, &t.from).unwrap();
        drop(n.write_down(&f.state).unwrap());
        finish(&f.state);
        assert_eq!((text(&t.part.join("a.txt")), text(&precious.join("a.txt"))), ("years of work".into(), "years of work".into()));
    }
}
