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
}
