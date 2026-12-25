//! Gets a grammar from our releases. This is the only place where Hexcomb uses the network without being told to, so it is short,
//! and it tells the interface everything it does.
//!
//! The address and the checksum of every file are part of Hexcomb. Nothing in a project can change them. The system's own `curl`
//! or `wget` does the work, as in our installer, so the user's proxy and certificates count.
use hexcomb_text::Pack;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{self, ErrorKind::NotFound},
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::Duration,
};

/// What can be fetched, and from where.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Shop {
    /// The address that comes before the name of a file.
    from: String,
    files: HashMap<String, File>,
}
#[derive(Clone, Debug, Deserialize)]
struct File {
    /// How large the download is, and the program in it.
    size: u64,
    unpacked: u64,
    sha256: String,
}

impl Shop {
    /// The one that Hexcomb was made with.
    pub fn ours() -> Shop {
        serde_json::from_str(include_str!("../grammars.json")).unwrap_or_default()
    }
    fn name(p: Pack) -> String {
        format!("{}-{}-{}.gz", p.id(), std::env::consts::OS, std::env::consts::ARCH)
    }
    /// How large the download for this computer is, if there is one.
    pub fn size(&self, p: Pack) -> Option<u64> {
        self.files.get(&Self::name(p)).map(|f| f.size)
    }

    /// Downloads a grammar, checks it, and puts its program in place. `so_far` hears about the progress.
    pub fn fetch(&self, p: Pack, program: &Path, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        let name = Self::name(p);
        let file = self.files.get(&name).ok_or("there is none for this kind of computer")?;
        let folder = program.parent().ok_or("there is no place to keep it")?;
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        fs::create_dir_all(folder).map_err(trouble)?;
        // Two windows of Hexcomb may fetch the same file at the same time.
        let part = folder.join(format!(".{}-{}", p.id(), std::process::id()));
        let _clean = Remove(&part);
        load(&format!("{}{name}", self.from), &part, file.size, stop, so_far)?;
        let packed = fs::read(&part).map_err(trouble)?;
        let sum: String = Sha256::digest(&packed).iter().map(|b| format!("{b:02x}")).collect();
        if sum != file.sha256 {
            return Err("what arrived is not what we published, so it was thrown away".into());
        }
        let mut whole = vec![0; file.unpacked as usize];
        let gzip = zlib_rs::InflateConfig { window_bits: 16 + 15 };
        let (got, code) = zlib_rs::decompress_slice(&mut whole, &packed, gzip);
        if code != zlib_rs::ReturnCode::Ok || got.len() as u64 != file.unpacked {
            return Err("what arrived could not be unpacked".into());
        }
        fs::write(&part, &whole).map_err(trouble)?;
        #[cfg(unix)]
        fs::set_permissions(&part, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(trouble)?;
        match fs::rename(&part, program) {
            // The other window was quicker. On Windows, a program that runs can't be replaced.
            Err(_) if program.is_file() => {}
            r => r.map_err(trouble)?,
        }
        forget_older(folder);
        Ok(())
    }
}

/// Removes what earlier versions of Hexcomb had fetched. Each kept it in a folder named after a number.
fn forget_older(folder: &Path) {
    let number = |p: &Path| p.file_name()?.to_str()?.parse::<u32>().ok();
    let (Some(now), Some(all)) = (number(folder), folder.parent().and_then(|d| fs::read_dir(d).ok())) else { return };
    for d in all.flatten().map(|d| d.path()).filter(|d| number(d).is_some_and(|n| n < now)) {
        let _ = fs::remove_dir_all(d);
    }
}

struct Remove<'a>(&'a Path);
impl Drop for Remove<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

fn quiet(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c
}

/// Starts whatever this computer has for downloading.
fn start(address: &str, to: &Path, size: u64) -> Result<Child, String> {
    let mut c = quiet("curl");
    c.args(["--fail", "--silent", "--show-error", "--location", "--connect-timeout", "20", "--max-time", "900"]);
    if address.starts_with("https:") {
        c.args(["--proto", "=https"]);
    }
    c.args(["--max-filesize", &size.to_string(), "--output"]).arg(to).arg(address);
    match c.spawn() {
        Ok(c) => return Ok(c),
        Err(e) if e.kind() != NotFound => return Err(format!("curl could not be started: {e}")),
        _ => {}
    }
    // These few options work with every wget, also with the small one of Alpine.
    let mut c = quiet("wget");
    c.args(["-q", "-T", "20", "-O"]).arg(to).arg(address);
    c.spawn().map_err(|e| {
        if e.kind() == NotFound { "neither curl nor wget is installed".into() } else { format!("wget could not be started: {e}") }
    })
}

fn load(address: &str, to: &Path, size: u64, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
    let mut c = start(address, to, size)?;
    let status = loop {
        if stop.load(Relaxed) {
            let _ = c.kill();
            let _ = c.wait();
            return Err("stopped".into());
        }
        match c.try_wait() {
            Ok(None) => {}
            Ok(Some(s)) => break s,
            Err(e) => return Err(e.to_string()),
        }
        so_far(fs::metadata(to).map_or(0, |m| m.len()).min(size));
        thread::sleep(Duration::from_millis(100))
    };
    if status.success() {
        return Ok(());
    }
    let mut said = String::new();
    if let Some(mut e) = c.stderr.take() {
        let _ = io::Read::read_to_string(&mut e, &mut said);
    }
    // The numbers are the same for every curl: no such host, no answer, too slow, and an answer that isn't the file.
    Err(match status.code() {
        Some(5..=7 | 28 | 35 | 52 | 56) => "there is no connection to github.com".into(),
        Some(22) => "it isn't there. A newer Hexcomb may know where it is now".into(),
        _ => said.lines().last().map_or("the download stopped".into(), |l| l.trim_start_matches("curl: ").to_string()),
    })
}
