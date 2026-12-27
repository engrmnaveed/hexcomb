//! Reading and saving the files people edit.
use crate::atomic;
use std::{
    collections::HashMap,
    fs,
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
    Failed(io::Error),
}

/// Saves a file completely or not at all, and never over changes it doesn't know about.
pub fn save(p: &Path, text: &str, known: Option<Stamp>, force: bool) -> Result<Option<Stamp>, Unsaved> {
    if force { write(p, text.as_bytes()).map_err(Unsaved::Failed) } else { write_over(p, text.as_bytes(), known, None) }.map(|()| stamp(p))
}

/// Writes a file completely or not at all, whatever is in it.
pub(crate) fn write(p: &Path, text: &[u8]) -> io::Result<()> {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let temp = prepare(&p, text)?;
    fs::rename(&temp, &p).inspect_err(|_| drop(fs::remove_file(&temp)))
}

/// The same, but only over the state that is known. Whatever somebody else writes up to the last moment stays. `copy` is where a
/// copy of the old version lies already, if there is one.
pub(crate) fn write_over(p: &Path, text: &[u8], known: Option<Stamp>, copy: Option<&Path>) -> Result<(), Unsaved> {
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
    if known.is_none() {
        return match atomic::rename_new(temp, p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => drop_ours(Unsaved::ChangedOnDisk),
            r => r.map_err(Unsaved::Failed).or_else(drop_ours),
        };
    }
    let ours = stamp(temp);
    match atomic::exchange(temp, p) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return fs::rename(temp, p).map_err(Unsaved::Failed).or_else(drop_ours),
        Err(e) => return drop_ours(Unsaved::Failed(e)),
    }
    // The old version has the other name now, so there is still time to see what came into it at the very last moment.
    if stamp(temp) == known {
        // A program that has it open can still write into it. As the copy, it keeps that too.
        if copy.is_none_or(|c| fs::rename(temp, c).is_err()) {
            let _ = fs::remove_file(temp);
        }
        return Ok(());
    }
    atomic::exchange(temp, p).map_err(|e| Unsaved::Failed(kept_at(temp, e)))?;
    if stamp(temp) != ours {
        // And something came into ours in the meantime, too.
        return Err(Unsaved::Failed(kept_at(temp, io::Error::other("somebody else wrote into it at the same moment"))));
    }
    drop_ours(Unsaved::ChangedOnDisk)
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
/// A name in the same folder that nobody has.
fn aside(p: &Path) -> io::Result<PathBuf> {
    let folder = p.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = |n: u32| folder.join(format!(".hexcomb-{}-{n}", std::process::id()));
    (0..).map(name).find(|t| fs::symlink_metadata(t).is_err()).ok_or(io::ErrorKind::AlreadyExists.into())
}

/// What could not be removed after all of it was copied: where it is now, and why.
pub type Rest = Option<(PathBuf, io::Error)>;

/// Moves a file or a folder with everything in it, also to another disk. It never covers anything, and if not all of it can be
/// copied, everything stays where it was.
pub fn move_to(from: &Path, to: &Path) -> io::Result<Rest> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?
    }
    match atomic::rename_new(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
        r => return r.map(|()| None),
    }
    // Copying takes a while. Under another name, nobody finds it any more who would go on writing into it.
    let away = aside(from)?;
    atomic::rename_new(from, &away)?;
    let part = aside(to)?;
    if let Err(e) = copy_all(&away, &part).and_then(|()| atomic::rename_new(&part, to)) {
        let _ = remove_all(&part);
        return Err(match atomic::rename_new(&away, from) {
            Ok(()) => e,
            Err(_) => io::Error::new(e.kind(), format!("{e}. It is in {} now", away.display())),
        });
    }
    Ok(remove_all(&away).err().map(|e| (away, e)))
}
fn remove_all(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

/// Copies everything, and again whatever changed meanwhile. A program can still have a file open whose name is another one now.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let (mut done, mut folders) = (HashMap::new(), vec![]);
    for _ in 0..20 {
        if copy_news(from, to, &mut done, &mut folders)? == 0 {
            break;
        }
    }
    // Only now, because nothing could be put into a folder that is only for reading.
    folders.into_iter().rev().try_for_each(|(p, rights)| fs::set_permissions(p, rights))
}
fn copy_news(
    from: &Path,
    to: &Path,
    done: &mut HashMap<PathBuf, Option<Stamp>>,
    folders: &mut Vec<(PathBuf, fs::Permissions)>,
) -> io::Result<usize> {
    let m = fs::symlink_metadata(from)?;
    if m.is_dir() {
        let mut n = 0;
        if done.insert(from.into(), None).is_none() {
            fs::create_dir(to)?;
            folders.push((to.into(), m.permissions()));
            n += 1
        }
        for f in fs::read_dir(from)? {
            let f = f?;
            match copy_news(&f.path(), &to.join(f.file_name()), done, folders) {
                // Its own program has just removed it.
                Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(f.path()).is_err() => {}
                r => n += r?,
            }
        }
        return Ok(n);
    }
    if m.is_symlink() {
        if done.insert(from.into(), None).is_none() {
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
    if done.insert(from.into(), now) == Some(now) {
        return Ok(0);
    }
    // A file that is only for reading can't be copied over.
    let _ = fs::remove_file(to);
    fs::copy(from, to)?;
    // It is the same file as before, so whoever remembers its state should recognise it.
    if let Ok(t) = m.modified() {
        let rights = m.permissions();
        let f = if cfg!(unix) { fs::File::open(to) } else { fs::OpenOptions::new().write(true).open(to) };
        let _ = f.and_then(|f| f.set_modified(t));
        fs::set_permissions(to, rights)?
    }
    Ok(1)
}

/// Removes copies that were kept for longer than anyone wants them back. Each folder has the time of its step as its name, and
/// whatever is called something else is left alone.
pub fn forget_old_copies(state: &Path) {
    let old = |name: &str| {
        let time = name.split(" (").next().unwrap_or("");
        let time = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H.%M.%S");
        time.is_ok_and(|t| chrono::Local::now().naive_local() - t > chrono::TimeDelta::days(30))
    };
    for kind in ["deleted", "replaced"] {
        for f in fs::read_dir(state.join(kind)).into_iter().flatten().flatten() {
            if f.file_type().is_ok_and(|t| t.is_dir()) && f.file_name().to_str().is_some_and(old) {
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
    fn everything_is_copied_or_nothing_goes() {
        let d = std::env::temp_dir().join(format!("hexcomb-move-{}", std::process::id()));
        let from = d.join("from");
        fs::create_dir_all(from.join("deep/empty")).unwrap();
        fs::write(from.join("deep/a"), "a").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("nowhere", from.join("link")).unwrap();
        // This is what happens between two disks.
        copy_all(&from, &d.join("copy")).unwrap();
        assert_eq!(fs::read_to_string(d.join("copy/deep/a")).unwrap(), "a");
        assert!(d.join("copy/deep/empty").is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::read_link(d.join("copy/link")).unwrap(), Path::new("nowhere"));
            // Something in it can't be read, so the whole of it can't be copied.
            fs::set_permissions(from.join("deep/a"), fs::Permissions::from_mode(0o000)).unwrap();
            // The administrator can read everything.
            if fs::read(from.join("deep/a")).is_err() {
                assert!(copy_all(&from, &d.join("second")).is_err());
            }
            fs::set_permissions(from.join("deep/a"), fs::Permissions::from_mode(0o644)).unwrap()
        }
        assert_eq!((files_in(&from, 99), files_in(&from, 1)), (if cfg!(unix) { 2 } else { 1 }, 1));
        assert_eq!(move_to(&from, &d.join("copy")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        move_to(&from, &d.join("new/place")).unwrap();
        assert!(!from.exists() && d.join("new/place/deep/a").exists());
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
