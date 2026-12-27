//! What the system does in one step, so that nobody else can come in between.
//!
//! Agents write files all the time. Looking first and acting afterwards leaves a gap, and whatever they write in it would be lost.
use std::{fs, io, path::Path};

/// Gives a file or folder another name, but only if nothing has that name yet. Then the error is `AlreadyExists`.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match system::rename_new(from, to) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        r => return r,
    }
    // Some disks, most of them in a network, know no such thing. A second name for a file is refused if it is taken.
    if fs::symlink_metadata(from)?.is_file() && fs::hard_link(from, to).is_ok() {
        return fs::remove_file(from);
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Lets two files change places. The error is `Unsupported` where the system or the disk can't do that.
pub fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    system::exchange(a, b)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
mod system {
    #[cfg(target_os = "linux")]
    use libc::{RENAME_EXCHANGE as EXCHANGE, RENAME_NOREPLACE as NEW};
    #[cfg(target_os = "macos")]
    use libc::{RENAME_EXCL as NEW, RENAME_SWAP as EXCHANGE};
    use std::{ffi::CString, io, os::unix::ffi::OsStrExt, path::Path};

    fn rename(from: &Path, to: &Path, how: libc::c_uint) -> io::Result<()> {
        let text = |p: &Path| CString::new(p.as_os_str().as_bytes());
        let (from, to) = (text(from)?, text(to)?);
        // SAFETY: both are texts that end with a zero, and they live longer than the call. The system is asked directly, because the
        // library in our small builds doesn't know this call.
        #[cfg(target_os = "linux")]
        let r = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), how) };
        // SAFETY: the same.
        #[cfg(target_os = "macos")]
        let r = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), how) };
        if r == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        // Each system and each disk has its own way to say that it can't.
        let cannot = e.raw_os_error().is_some_and(|n| [libc::EINVAL, libc::ENOSYS, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&n));
        Err(if cannot { io::ErrorKind::Unsupported.into() } else { e })
    }
    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        rename(from, to, NEW)
    }
    pub fn exchange(a: &Path, b: &Path) -> io::Result<()> {
        rename(a, b, EXCHANGE)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::{io, os::windows::ffi::OsStrExt, path::Path};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, how: u32) -> i32;
    }
    /// The form that also works for long paths. Only the folder has to exist for that.
    fn text(p: &Path) -> Vec<u16> {
        let full = p.parent().and_then(|d| d.canonicalize().ok()).zip(p.file_name()).map(|(d, n)| d.join(n));
        full.as_deref().unwrap_or(p).as_os_str().encode_wide().chain([0]).collect()
    }
    /// Without any wishes, Windows refuses to replace something, and to go to another disk.
    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (text(from), text(to));
        // SAFETY: both are texts that end with a zero, and they live longer than the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
    pub fn exchange(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod system {
    use std::{io, path::Path};
    pub fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub use rename_new as exchange;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_covered_and_two_files_can_change_places() {
        let d = std::env::temp_dir().join(format!("hexcomb-atomic-{}", std::process::id()));
        fs::create_dir_all(d.join("folder/deep")).unwrap();
        fs::create_dir_all(d.join("empty")).unwrap();
        let (a, b) = (d.join("a"), d.join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let read = |p: &Path| fs::read_to_string(p).unwrap();
        for (from, to) in [("a", "b"), ("folder", "empty"), ("a", "folder"), ("folder", "a")] {
            assert_eq!(rename_new(&d.join(from), &d.join(to)).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "{from} to {to}")
        }
        assert_eq!((read(&a), read(&b)), ("a".into(), "b".into()));
        rename_new(&d.join("folder"), &d.join("Ordner")).unwrap();
        rename_new(&a, &d.join("Ordner/deep/ä b")).unwrap();
        assert_eq!(read(&d.join("Ordner/deep/ä b")), "a");
        assert_eq!(rename_new(&a, &b).unwrap_err().kind(), io::ErrorKind::NotFound);
        fs::write(&a, "a").unwrap();
        match exchange(&a, &b) {
            Ok(()) => assert_eq!((read(&a), read(&b)), ("b".into(), "a".into())),
            // Everywhere else it is a mistake here if this doesn't work.
            Err(e) => assert!(cfg!(windows) && e.kind() == io::ErrorKind::Unsupported, "{e}"),
        }
        #[cfg(unix)]
        {
            // A link counts as something, also if it leads nowhere.
            std::os::unix::fs::symlink("nowhere", d.join("link")).unwrap();
            assert_eq!(rename_new(&a, &d.join("link")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        }
        fs::remove_dir_all(&d).unwrap();
    }
}
