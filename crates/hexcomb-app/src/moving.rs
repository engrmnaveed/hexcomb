//! Moving files and folders, also to another disk. That takes a while there, and nothing may get lost meanwhile, whoever writes into
//! them, and whenever Hexcomb ends.
//!
//! On the way to another disk, everything first moves into a box beside it, `.hexcomb-(pid)-(n)`, where nobody finds it any more who
//! would go on writing. Git ignores what is in a box. Then it is copied into another box at the other end, and gets its place there.
//! Before all that, a note in Hexcomb's own folder says what is on its way, and the next start finishes it or puts it back.
use crate::{
    atomic,
    disk::{Stamp, aside, stamp},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    time::{Duration, Instant},
};

/// What could not be removed after all of it was copied: where it is now, and why.
pub type Rest = Option<(PathBuf, io::Error)>;
/// The name of the note about something that is on its way.
const NOTE: &str = ".hexcomb-moving";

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

/// Moves a file or a folder with everything in it. It never covers anything, and if not all of it can be copied to another disk,
/// everything stays where it was. The folder `notes` gets the note about it.
pub fn move_to(from: &Path, to: &Path, notes: &Path) -> io::Result<Rest> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?
    }
    match atomic::rename_new(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => carry(from, to, notes),
        r => r.map(|()| None),
    }
}
fn carry(from: &Path, to: &Path, notes: &Path) -> io::Result<Rest> {
    if there(to) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let trip = Trip { from: from.into(), away: boxed(from)?, part: boxed(to)?, to: to.into() };
    let note = notes.join(NOTE);
    let mine = trip.write_down(&note)?;
    let r = trip.pack().and_then(|()| trip.copy()).map(|known| trip.unpack(&|p| known.get(p).is_some_and(|s| *s == state(p))));
    drop(mine);
    let _ = fs::remove_file(note);
    r
}

/// Something on its way to another disk. In which part of the way it is shows in what is there.
#[derive(Serialize, Deserialize, Debug)]
struct Trip {
    from: PathBuf,
    /// Its place in the box beside `from`.
    away: PathBuf,
    /// The place of the copy, in the box beside `to`, until the copy is complete.
    part: PathBuf,
    to: PathBuf,
}
impl Trip {
    /// The note is locked for as long as this program works on it, however that ends.
    fn write_down(&self, note: &Path) -> io::Result<File> {
        let mut f = File::create_new(note)?;
        // Some disks know no locks. Then only this program can finish it.
        let _ = f.try_lock();
        f.write_all(serde_json::to_string(self)?.as_bytes())?;
        f.sync_all()?;
        Ok(f)
    }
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
    fn put_back(&self) -> io::Result<()> {
        if there(&self.part) {
            let _ = remove_if(&self.part, &|_| true);
        }
        drop_box(&self.part);
        let r = atomic::rename_new(&self.away, &self.from);
        drop_box(&self.away);
        r
    }
    /// Removes what is known to be in the copy, and nothing else. A program can still be at work in the folder.
    fn unpack(&self, known: &dyn Fn(&Path) -> bool) -> Rest {
        let why = remove_if(&self.away, known);
        drop_box(&self.away);
        why.map(|e| (self.away.clone(), e))
    }
}

/// Finishes what an earlier Hexcomb was about when it ended, or puts it back. Returns what the user should know about it.
pub fn finish(state: &Path) -> Vec<String> {
    let mut said = vec![];
    for d in fs::read_dir(state.join("deleted")).into_iter().flatten().flatten() {
        let note = d.path().join(NOTE);
        let Ok(mut f) = File::options().read(true).write(true).open(&note) else { continue };
        // Whoever holds the lock is still working on it.
        if f.try_lock().is_err() {
            continue;
        }
        let mut text = String::new();
        let Ok(t) = f.read_to_string(&mut text).map_err(io::Error::other).and_then(|_| Ok(serde_json::from_str::<Trip>(&text)?)) else {
            continue;
        };
        // The disk may not be there right now.
        if ![&t.from, &t.to].iter().all(|p| p.parent().is_some_and(Path::exists)) {
            continue;
        }
        let what = t.from.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !there(&t.away) {
            // It had not begun, or it was done.
            drop_box(&t.away);
            drop_box(&t.part)
        } else if there(&t.to) && !there(&t.part) {
            drop_box(&t.part);
            let copy = |p: &Path| {
                p.strip_prefix(&t.away).map_or(t.to.clone(), |r| if r.as_os_str().is_empty() { t.to.clone() } else { t.to.join(r) })
            };
            if let Some((rest, why)) = t.unpack(&|p| same(p, &copy(p)).unwrap_or(false)) {
                said.push(format!(
                    "Hexcomb ended while it moved {what}. It is in {} now, but something is still in {}: {why}",
                    t.to.display(),
                    rest.display()
                ))
            }
        } else {
            said.push(match t.put_back() {
                Ok(()) => format!("Hexcomb ended while it moved {what}, so it is back in {}", t.from.parent().unwrap_or(&t.from).display()),
                Err(why) => {
                    let why = if why.kind() == io::ErrorKind::AlreadyExists { "something else is there".into() } else { why.to_string() };
                    format!("Hexcomb ended while it moved {what}. It is in {} now, and could not go back: {why}", t.away.display())
                }
            })
        }
        drop(f);
        let _ = fs::remove_file(note);
    }
    said
}
/// Whether something is on its way to or from this folder of copies.
pub(crate) fn under_way(folder: &Path) -> bool {
    there(&folder.join(NOTE))
}

// ---- Boxes ----------------------------------------------------------------------------------------------------------------
fn boxed(p: &Path) -> io::Result<PathBuf> {
    Ok(aside(p)?.join(p.file_name().ok_or(io::ErrorKind::InvalidInput)?))
}
fn make_box(inner: &Path) -> io::Result<()> {
    let b = inner.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir(b)?;
    // What Git ignored before must not be taken into a commit from here.
    fs::write(b.join(".gitignore"), "*\n").inspect_err(|_| drop(fs::remove_dir(b)))
}
/// Removes a box if nothing is in it any more.
fn drop_box(inner: &Path) {
    if let Some(b) = inner.parent().filter(|_| !there(inner)) {
        let _ = fs::remove_file(b.join(".gitignore"));
        let _ = fs::remove_dir(b);
    }
}

// ---- Copying and removing -------------------------------------------------------------------------------------------------
/// What was copied, and for files the state in which they were.
type Known = HashMap<PathBuf, Option<Stamp>>;

fn state(p: &Path) -> Option<Stamp> {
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
    let (m, n) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
    if m.is_symlink() || n.is_symlink() {
        return Ok(m.is_symlink() && n.is_symlink() && fs::read_link(a)? == fs::read_link(b)?);
    }
    if !m.is_file() || !n.is_file() || m.len() != n.len() {
        return Ok(false);
    }
    let (a, b) = (File::open(a)?, File::open(b)?);
    let part = |f: &File| {
        let mut v = vec![];
        f.take(1 << 16).read_to_end(&mut v).map(|_| v)
    };
    loop {
        let (x, y) = (part(&a)?, part(&b)?);
        if x != y || x.is_empty() {
            return Ok(x == y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A folder in a project, and the place where its copy goes.
    fn begin(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("hexcomb-moving-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (from, notes) = (d.join("farm/big"), d.join("state/deleted/2026-01-01 10.00.00"));
        fs::create_dir_all(from.join("deep/empty")).unwrap();
        fs::create_dir_all(&notes).unwrap();
        fs::write(from.join("a"), "a").unwrap();
        fs::write(from.join("deep/b"), "b").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("nowhere", from.join("link")).unwrap();
        (d, from, notes.join("big"), notes)
    }
    fn trip(from: &Path, to: &Path) -> Trip {
        Trip { from: from.into(), away: boxed(from).unwrap(), part: boxed(to).unwrap(), to: to.into() }
    }
    fn names(p: &Path) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(p).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
    fn complete(p: &Path) -> bool {
        let link = !cfg!(unix) || fs::read_link(p.join("link")).is_ok_and(|l| l == Path::new("nowhere"));
        link && p.join("deep/empty").is_dir()
            && fs::read(p.join("a")).is_ok_and(|b| b == b"a")
            && fs::read(p.join("deep/b")).is_ok_and(|b| b == b"b")
    }

    #[test]
    fn everything_arrives_or_nothing_goes() {
        let (d, from, to, notes) = begin("all");
        assert!(carry(&from, &to, &notes).unwrap().is_none());
        assert!(complete(&to) && names(&d.join("farm")).is_empty() && names(&notes) == ["big"]);
        // And back again, but not over something.
        fs::write(&from, "taken").unwrap();
        assert_eq!(carry(&to, &from, &notes).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        fs::remove_file(&from).unwrap();
        assert!(carry(&to, &from, &notes).unwrap().is_none());
        assert!(complete(&from) && names(&d.join("farm")) == ["big"] && names(&notes).is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Something in it can't be read, so the whole of it can't be copied. The administrator can read everything.
            fs::set_permissions(from.join("deep/b"), fs::Permissions::from_mode(0o000)).unwrap();
            if fs::read(from.join("deep/b")).is_err() {
                assert!(carry(&from, &to, &notes).is_err());
                assert!(names(&d.join("farm")) == ["big"] && names(&notes).is_empty());
            }
            fs::set_permissions(from.join("deep/b"), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(complete(&from));
        }
        fs::remove_dir_all(&d).unwrap()
    }

    #[test]
    fn what_comes_after_the_copying_stays() {
        let (d, from, to, _) = begin("late");
        let t = trip(&from, &to);
        t.pack().unwrap();
        assert_eq!(names(&d.join("farm")).len(), 1, "only the box is there");
        assert_eq!(fs::read_to_string(t.away.parent().unwrap().join(".gitignore")).unwrap(), "*\n");
        let known = t.copy().unwrap();
        // A program that still works in the folder makes a file, and writes into another one.
        fs::write(t.away.join("deep/new"), "new").unwrap();
        fs::write(t.away.join("a"), "a and more").unwrap();
        let (rest, why) = t.unpack(&|p| known.get(p).is_some_and(|s| *s == state(p))).unwrap();
        assert_eq!((names(&rest), names(&rest.join("deep"))), (vec!["a".to_string(), "deep".into()], vec!["new".to_string()]));
        assert_eq!(why.to_string(), "something new came into it");
        assert!(complete(&to));
        fs::remove_dir_all(&d).unwrap()
    }

    #[test]
    fn the_next_start_finishes_what_was_under_way() {
        let (d, from, to, notes) = begin("next");
        let state = d.join("state");
        let t = trip(&from, &to);
        let note = notes.join(NOTE);
        // While it is at work, nobody else touches it.
        let mine = t.write_down(&note).unwrap();
        t.pack().unwrap();
        make_box(&t.part).unwrap();
        fs::create_dir(&t.part).unwrap();
        fs::write(t.part.join("a"), "a").unwrap();
        assert!(finish(&state).is_empty() && t.away.exists() && under_way(&notes));
        // It ends in the middle of copying.
        drop(mine);
        assert_eq!(finish(&state), [format!("Hexcomb ended while it moved big, so it is back in {}", d.join("farm").display())]);
        assert!(complete(&from) && names(&d.join("farm")) == ["big"] && names(&notes).is_empty());
        // It ends in the middle of removing, and a program has made something new.
        let mine = t.write_down(&note).unwrap();
        t.pack().unwrap();
        t.copy().unwrap();
        fs::remove_file(t.away.join("a")).unwrap();
        fs::write(t.away.join("deep/new"), "new").unwrap();
        drop(mine);
        let said = finish(&state);
        assert!(said.len() == 1 && said[0].contains("but something is still in"), "{said:?}");
        assert!(complete(&to) && names(&t.away) == ["deep"] && names(&t.away.join("deep")) == ["new"]);
        // If its place is taken by now, it stays in its box.
        fs::remove_dir_all(d.join("farm")).unwrap();
        fs::create_dir(d.join("farm")).unwrap();
        fs::rename(&to, &from).unwrap();
        let mine = t.write_down(&note).unwrap();
        t.pack().unwrap();
        fs::write(&from, "new").unwrap();
        drop(mine);
        assert!(finish(&state)[0].contains("could not go back"));
        assert!(complete(&t.away) && fs::read_to_string(&from).unwrap() == "new");
        // A disk that isn't there now may come back.
        drop(Trip { from: d.join("gone/x"), away: d.join("gone/box/x"), ..t }.write_down(&note).unwrap());
        assert!(finish(&state).is_empty() && under_way(&notes));
        fs::remove_dir_all(&d).unwrap()
    }
}
