//! Reading and saving the files people edit.
use std::{
    fs,
    io::{self, Write},
    path::Path,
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
    if !force && stamp(p) != known {
        return Err(Unsaved::ChangedOnDisk);
    }
    write(p, text.as_bytes()).map(|()| stamp(p)).map_err(Unsaved::Failed)
}

pub(crate) fn write(p: &Path, text: &[u8]) -> io::Result<()> {
    // Save through a link to the real file, instead of replacing the link.
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let name = p.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
    let temp = p.with_file_name(format!(".{name}.hexcomb-{}", std::process::id()));
    let done = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        f.write_all(text)?;
        if let Ok(m) = fs::metadata(&p) {
            f.set_permissions(m.permissions())?
        }
        f.sync_all()?;
        fs::rename(&temp, &p)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

/// Moves a file or a folder with everything in it, also to another disk. It never replaces anything, and if it can't copy all of it,
/// everything stays where it was.
pub fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?
    }
    match fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
        r => return r,
    }
    copy_all(from, to).inspect_err(|_| drop(remove_all(to)))?;
    remove_all(from).map_err(|e| {
        let t = format!("a copy was made in {}, but not everything could be removed: {e}", to.display());
        io::Error::new(e.kind(), t)
    })
}
fn remove_all(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    if m.is_symlink() {
        let at = fs::read_link(from)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(at, to);
        #[cfg(windows)]
        return if from.is_dir() { std::os::windows::fs::symlink_dir(at, to) } else { std::os::windows::fs::symlink_file(at, to) };
    }
    if m.is_file() {
        return fs::copy(from, to).map(drop);
    }
    if !m.is_dir() {
        return Err(io::Error::other(format!("{} is neither a file nor a folder", from.display())));
    }
    fs::create_dir(to)?;
    for f in fs::read_dir(from)? {
        let f = f?;
        copy_all(&f.path(), &to.join(f.file_name()))?
    }
    fs::set_permissions(to, m.permissions())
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
