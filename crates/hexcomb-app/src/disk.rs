//! Reading and saving the files people edit.
use crate::{atomic, moving};
use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Enough to notice that a file has changed on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    time: Option<SystemTime>,
    size: u64,
}

impl Stamp {
    /// For two files that belong together.
    pub fn with(self, other: Stamp) -> Stamp {
        Stamp { time: self.time.max(other.time), size: self.size + other.size }
    }
}

pub fn stamp(p: &Path) -> Option<Stamp> {
    fs::metadata(p).ok().map(|m| Stamp { time: m.modified().ok(), size: m.len() })
}

/// What is in a file, or why it can only be looked at.
pub enum Content {
    Text(String),
    Plain { text: String, why: &'static str },
}

pub fn read(p: &Path) -> io::Result<(Content, Option<Stamp>)> {
    let before = stamp(p);
    if before.is_some_and(|s| s.size > 10 << 20) {
        return Ok((Content::Plain { text: String::new(), why: "This file is too large to open" }, before));
    }
    Ok((decode(fs::read(p)?), before))
}

pub fn decode(b: Vec<u8>) -> Content {
    if is_binary(&b) {
        return Content::Plain { text: String::new(), why: "This is a binary file" };
    }
    match String::from_utf8(b) {
        Ok(t) => Content::Text(t),
        Err(e) => Content::Plain {
            text: String::from_utf8_lossy(e.as_bytes()).into_owned(),
            why: "This file isn't UTF-8 text, so it can only be read",
        },
    }
}

pub fn is_binary(b: &[u8]) -> bool {
    b[..b.len().min(8000)].contains(&0)
}

pub enum Unsaved {
    ChangedOnDisk,
    /// Another program is writing into it right now. Only Windows can tell.
    InUse,
    Failed(io::Error),
}

/// Saves a file completely or not at all, and never over changes it doesn't know about. Returns the state in which it was saved. If
/// somebody writes into it right afterwards, its state is another one by then.
pub fn save(p: &Path, text: &str, known: Option<Stamp>, force: bool) -> Result<Option<Stamp>, Unsaved> {
    if force { write(p, text.as_bytes()).map_err(Unsaved::Failed) } else { write_over(p, text.as_bytes(), known, None) }
}

/// Writes a file completely or not at all, whatever is in it.
pub(crate) fn write(p: &Path, text: &[u8]) -> io::Result<Option<Stamp>> {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let temp = prepare(&p, text)?;
    let ours = stamp(&temp);
    fs::rename(&temp, &p).inspect_err(|_| drop(fs::remove_file(&temp))).map(|()| ours)
}

/// The same, but only over the state that is known. Whatever somebody else writes up to the last moment stays. `copy` is where a
/// copy of the old version lies already, if there is one.
pub(crate) fn write_over(p: &Path, text: &[u8], known: Option<Stamp>, copy: Option<&Path>) -> Result<Option<Stamp>, Unsaved> {
    // Save through a link to the real file, instead of replacing the link.
    let p = &p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if stamp(p) != known {
        return Err(Unsaved::ChangedOnDisk);
    }
    let temp = &prepare(p, text).map_err(Unsaved::Failed)?;
    let drop_ours = |e: Unsaved| {
        let _ = fs::remove_file(temp);
        Err(e)
    };
    // Until now the text went to the disk, and that takes a while.
    if stamp(p) != known {
        return drop_ours(Unsaved::ChangedOnDisk);
    }
    let ours = stamp(temp);
    if known.is_none() {
        return match atomic::rename_new(temp, p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => drop_ours(Unsaved::ChangedOnDisk),
            r => r.map(|()| ours).map_err(Unsaved::Failed).or_else(drop_ours),
        };
    }
    match atomic::exchange(temp, p) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            return take_place(temp, p, known).map(|()| ours).or_else(drop_ours);
        }
        Err(e) => return drop_ours(Unsaved::Failed(e)),
    }
    // The old version has the other name now, so there is still time to see what came into it at the very last moment.
    if stamp(temp) == known {
        // A program that has it open can still write into it. As the copy, it keeps that too.
        if copy.is_none_or(|c| fs::rename(temp, c).is_err()) {
            let _ = fs::remove_file(temp);
        }
        return Ok(ours);
    }
    atomic::exchange(temp, p).map_err(|e| Unsaved::Failed(kept_at(temp, e)))?;
    if stamp(temp) != ours {
        // And something came into ours in the meantime, too.
        return Err(Unsaved::Failed(kept_at(temp, io::Error::other("somebody else wrote into it at the same moment"))));
    }
    drop_ours(Unsaved::ChangedOnDisk)
}
/// Puts the new version in the place of the old one, where the two can't change places. Between the last look and the renaming, somebody
/// could still write into the old one.
#[cfg(not(windows))]
fn take_place(temp: &Path, p: &Path, known: Option<Stamp>) -> Result<(), Unsaved> {
    if stamp(p) != known {
        return Err(Unsaved::ChangedOnDisk);
    }
    fs::rename(temp, p).map_err(Unsaved::Failed)
}
/// Windows can keep everybody else from writing into the old one until the new one is there.
#[cfg(windows)]
fn take_place(temp: &Path, p: &Path, known: Option<Stamp>) -> Result<(), Unsaved> {
    let held = hold(p, std::time::Duration::from_millis(200))?;
    if stamp(p) != known {
        return Err(Unsaved::ChangedOnDisk);
    }
    if fs::rename(temp, p).is_ok() {
        return Ok(());
    }
    // Some disks, most of them in a network, can't rename over a file that is open, not even over one that only we hold.
    drop(held);
    if stamp(p) != known {
        return Err(Unsaved::ChangedOnDisk);
    }
    fs::rename(temp, p).map_err(Unsaved::Failed)
}
/// While the answer lives, others can read a file, rename and delete it, but nobody can write into it. If somebody is writing right
/// now, it waits for a moment. `None` if this file can't be held at all.
#[cfg(windows)]
fn hold(p: &Path, patience: std::time::Duration) -> Result<Option<fs::File>, Unsaved> {
    use std::os::windows::fs::OpenOptionsExt;
    const READING_AND_DELETING: u32 = 1 | 4;
    const IN_USE: i32 = 32;
    let start = std::time::Instant::now();
    loop {
        match fs::OpenOptions::new().read(true).share_mode(READING_AND_DELETING).open(p) {
            Ok(f) => return Ok(Some(f)),
            Err(e) if e.raw_os_error() != Some(IN_USE) => return Ok(None),
            Err(_) if start.elapsed() > patience => return Err(Unsaved::InUse),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}
fn kept_at(p: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{e}. One version of it is in {}", p.display()))
}

/// Writes a text beside its file, with the same rights, and makes sure that it is really on the disk.
fn prepare(p: &Path, text: &[u8]) -> io::Result<PathBuf> {
    let temp = aside(p)?;
    let done = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        f.write_all(text)?;
        if let Ok(m) = fs::metadata(p) {
            f.set_permissions(m.permissions())?
        }
        f.sync_all()
    })();
    done.map(|()| temp.clone()).inspect_err(|_| drop(fs::remove_file(&temp)))
}
/// A name in the same folder that nobody has, and that nobody gets again. Numbers of processes come back, in containers very soon.
pub(crate) fn aside(p: &Path) -> io::Result<PathBuf> {
    let folder = p.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = |_| folder.join(format!(".hexcomb-{}-{}", std::process::id(), RandomState::new().build_hasher().finish()));
    (0..100).map(name).find(|t| fs::symlink_metadata(t).is_err()).ok_or(io::ErrorKind::AlreadyExists.into())
}

/// Removes copies that were kept for longer than anyone wants them back. Each folder has the time of its step as its name, and
/// whatever is called something else is left alone.
pub fn forget_old_copies(state: &Path) {
    let old = |name: &str| {
        let time = name.split(" (").next().unwrap_or("");
        let time = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H.%M.%S");
        time.is_ok_and(|t| chrono::Local::now().naive_local() - t > chrono::TimeDelta::days(30))
    };
    let busy = moving::under_way(state);
    for kind in ["deleted", "replaced"] {
        for f in fs::read_dir(state.join(kind)).into_iter().flatten().flatten() {
            if f.file_type().is_ok_and(|t| t.is_dir())
                && f.file_name().to_str().is_some_and(old)
                && !f.file_name().to_str().is_some_and(|n| busy.contains(n))
            {
                let _ = fs::remove_dir_all(f.path());
            }
        }
    }
}

/// How many files are in a folder and those inside it, up to a limit. Links are not followed.
pub fn files_in(folder: &Path, most: usize) -> usize {
    let (mut n, mut folders) = (0, vec![folder.to_path_buf()]);
    while let Some(d) = folders.pop() {
        for f in fs::read_dir(d).into_iter().flatten().flatten() {
            if f.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push(f.path())
            } else {
                n += 1
            }
            if n >= most {
                return most;
            }
        }
    }
    n
}

/// Moves or copies files aside before they are rolled back, so nothing is lost for good.
pub fn keep_copies(from: &Path, to: &Path, paths: &[String], remove: bool) -> io::Result<()> {
    for path in paths {
        let (a, b) = (from.join(path), to.join(path));
        let Ok(m) = fs::symlink_metadata(&a) else { continue };
        if let Some(d) = b.parent() {
            fs::create_dir_all(d)?
        }
        if m.is_symlink() {
            fs::write(&b, fs::read_link(&a)?.to_string_lossy().as_bytes())?
        } else {
            fs::copy(&a, &b)?;
        }
        if remove {
            fs::remove_file(&a)?
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_is_careful() {
        let d = std::env::temp_dir().join(format!("hexcomb-disk-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("a.sh");
        fs::write(&p, "one").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink(&p, d.join("link")).unwrap();
        }
        let known = stamp(&p);
        let link = d.join(if cfg!(unix) { "link" } else { "a.sh" });
        let s = save(&link, "two", known, false).ok().unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o755);
        }
        fs::write(&p, "someone else").unwrap();
        assert!(matches!(save(&p, "three", s, false), Err(Unsaved::ChangedOnDisk)));
        assert_eq!(fs::read_to_string(&p).unwrap(), "someone else");
        save(&p, "three", s, true).ok().unwrap();
        assert_eq!(fs::read_dir(&d).unwrap().count(), if cfg!(unix) { 2 } else { 1 }, "no temporary files stay behind");
        keep_copies(&d, &d.join("kept"), &["a.sh".into(), "missing".into()], true).unwrap();
        assert!(!p.exists() && d.join("kept/a.sh").exists());
        assert!(matches!(decode(vec![0xff, 0xfe, b'a']), Content::Plain { .. }));
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    #[cfg(windows)]
    fn nobody_can_write_in_between_on_windows() {
        let d = std::env::temp_dir().join(format!("hexcomb-hold-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("a.txt");
        fs::write(&p, "one").unwrap();
        let write = || fs::OpenOptions::new().append(true).open(&p);
        // While it is held, others can't write, but the new version can take its place.
        let held = hold(&p, std::time::Duration::ZERO).ok().flatten().unwrap();
        assert!(write().is_err() && fs::read_to_string(&p).unwrap() == "one");
        fs::write(d.join("new"), "two").unwrap();
        fs::rename(d.join("new"), &p).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        drop(held);
        // Somebody who has it open for writing keeps it, until they are done.
        let mut theirs = write().unwrap();
        assert!(matches!(save(&p, "three", stamp(&p), false), Err(Unsaved::InUse)));
        theirs.write_all(b" and theirs").unwrap();
        drop(theirs);
        assert!(matches!(save(&p, "three", None, false), Err(Unsaved::ChangedOnDisk)));
        assert_eq!(fs::read_to_string(&p).unwrap(), "two and theirs");
        assert!(save(&p, "three", stamp(&p), false).is_ok());
        // Whoever writes only for a moment is waited for, and what they wrote is noticed.
        let (known, theirs) = (stamp(&p), write().unwrap());
        let t = std::thread::spawn(move || {
            let mut theirs = theirs;
            std::thread::sleep(std::time::Duration::from_millis(60));
            theirs.write_all(b" more").unwrap()
        });
        assert!(matches!(save(&p, "four", known, false), Err(Unsaved::ChangedOnDisk)));
        t.join().unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "three more");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "nothing of ours is left beside it");
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn files_are_counted_up_to_a_limit() {
        let d = std::env::temp_dir().join(format!("hexcomb-count-{}", std::process::id()));
        fs::create_dir_all(d.join("deep/empty")).unwrap();
        ["a", "deep/b"].iter().for_each(|f| fs::write(d.join(f), "").unwrap());
        assert_eq!((files_in(&d, 99), files_in(&d, 1)), (2, 1));
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn only_old_copies_are_forgotten() {
        let d = std::env::temp_dir().join(format!("hexcomb-forget-{}", std::process::id()));
        let ago = |days| (chrono::Local::now() - chrono::TimeDelta::days(days)).format("%Y-%m-%d %H.%M.%S").to_string();
        let names = [ago(0), ago(29), format!("{} (2)", ago(29)), ago(31), format!("{} (3)", ago(400)), "2020".into(), "mine".into()];
        for kind in ["deleted", "replaced", "rolled-back"] {
            names.iter().for_each(|n| fs::create_dir_all(d.join(kind).join(n)).unwrap())
        }
        forget_old_copies(&d);
        let left = |kind: &str| names.iter().filter(|n| d.join(kind).join(n).exists()).count();
        assert_eq!([left("deleted"), left("replaced"), left("rolled-back")], [5, 5, 7]);
        fs::remove_dir_all(&d).unwrap();
    }
}
