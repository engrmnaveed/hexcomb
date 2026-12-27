//! Gets grammars and the reader for databases and spreadsheets from our releases, and the languages' tools from their makers. Only the
//! first two are downloaded without being told to. Tools come only after the user said yes. The interface hears everything that
//! happens here.
//!
//! The address and the checksum of every file are part of Hexcomb. Nothing in a project can change them. The system's own `curl`
//! or `wget` does the work, as in our installer, so the user's proxy and certificates count.
use crate::packs::{Part, forget_older_readers};
use hexcomb_tools::Tool;
use serde::Deserialize;
use sha2::{Digest, Sha256, Sha512};
use std::{
    collections::HashMap,
    fs,
    io::{self, ErrorKind::NotFound},
    path::{Path, PathBuf},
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
    /// Other releases have addresses of their own.
    #[serde(default)]
    also: Vec<Shop>,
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
        let read = |t| serde_json::from_str::<Shop>(t).unwrap_or_default();
        Shop { also: vec![read(include_str!("../reader.json"))], ..read(include_str!("../grammars.json")) }
    }
    /// A file, and the address of the release that has it.
    fn find(&self, name: &str) -> Option<(&File, &str)> {
        self.files.get(name).map(|f| (f, self.from.as_str())).or_else(|| self.also.iter().find_map(|s| s.find(name)))
    }
    fn name(p: Part) -> String {
        format!("{}-{}-{}.gz", p.id(), std::env::consts::OS, std::env::consts::ARCH)
    }
    /// How large the download for this computer is, if there is one.
    pub fn size(&self, p: Part) -> Option<u64> {
        self.find(&Self::name(p)).map(|f| f.0.size)
    }

    /// Downloads a program, checks it, and puts its program in place. `so_far` hears about the progress.
    pub fn fetch(&self, p: Part, program: &Path, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        let name = Self::name(p);
        let (file, from) = self.find(&name).ok_or("there is none for this kind of computer")?;
        let folder = program.parent().ok_or("there is no place to keep it")?;
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        fs::create_dir_all(folder).map_err(trouble)?;
        // Two windows of Hexcomb may fetch the same file at the same time.
        let part = folder.join(format!(".{}-{}", p.id(), std::process::id()));
        let _clean = Remove(&part);
        load(&format!("{from}{name}"), &part, file.size, stop, so_far)?;
        let packed = fs::read(&part).map_err(trouble)?;
        if hex(&Sha256::digest(&packed)) != file.sha256 {
            return Err("what arrived is not what we published, so it was thrown away".into());
        }
        let whole = gunzip(&packed).filter(|w| w.len() as u64 == file.unpacked).ok_or("what arrived could not be unpacked")?;
        write_program(&part, &whole).map_err(trouble)?;
        match fs::rename(&part, program) {
            // The other window was quicker. On Windows, a program that runs can't be replaced.
            Err(_) if program.is_file() => {}
            r => r.map_err(trouble)?,
        }
        match p {
            Part::Grammar(_) => forget_older(folder),
            Part::Reader => forget_older_readers(program),
        }
        Ok(())
    }
}

/// Unpacks a single file. Its size stands at the end.
fn gunzip(packed: &[u8]) -> Option<Vec<u8>> {
    let size = u32::from_le_bytes(*packed.last_chunk()?) as usize;
    let mut whole = vec![0; Some(size).filter(|s| *s < 512 << 20)?];
    let gzip = zlib_rs::InflateConfig { window_bits: 16 + 15 };
    let (got, code) = zlib_rs::decompress_slice(&mut whole, packed, gzip);
    (code == zlib_rs::ReturnCode::Ok && got.len() == size).then_some(whole)
}
fn write_program(to: &Path, whole: &[u8]) -> io::Result<()> {
    fs::write(to, whole)?;
    #[cfg(unix)]
    fs::set_permissions(to, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    Ok(())
}
/// Unpacks an archive. The system's `tar` can do that, except for ZIP files on Linux.
fn unpack(folder: &Path, archive: &Path, packed: &[u8], to: &str) -> Result<(), String> {
    if cfg!(target_os = "linux") && archive.extension().is_some_and(|e| e == "zip") {
        return unzip(packed, &folder.join(to)).ok_or("it could not be unpacked".into());
    }
    untar(folder, archive, to, None)
}
/// Unpacks a ZIP file. `None` if anything about it is odd.
fn unzip(b: &[u8], to: &Path) -> Option<()> {
    let n = |at: usize, len: usize| b.get(at..at + len).map(|b| b.iter().rev().fold(0usize, |n, b| n << 8 | *b as usize));
    // The list of files is at the end, behind it a short record that says where the list begins.
    let end = (0..b.len().saturating_sub(21)).rev().take(66_000).find(|i| b[*i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (n(end + 10, 2)?, n(end + 16, 4)?);
    for _ in 0..count {
        if !b.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (how, small, large) = (n(at + 10, 2)?, n(at + 20, 4)?, n(at + 24, 4)?);
        let (name, more, remark, mode, start) = (n(at + 28, 2)?, n(at + 30, 2)?, n(at + 32, 2)?, n(at + 40, 2)?, n(at + 42, 4)?);
        let path = std::str::from_utf8(b.get(at + 46..at + 46 + name)?).ok()?;
        at += 46 + name + more + remark;
        // Nothing may land outside the folder.
        if !Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_))) || path.contains('\\') || large > 1 << 30 {
            return None;
        }
        let file = to.join(path);
        if path.ends_with('/') {
            fs::create_dir_all(file).ok()?;
            continue;
        }
        let data = start + 30 + n(start + 26, 2)? + n(start + 28, 2)?;
        let packed = b.get(data..data + small)?;
        let whole = match how {
            0 => packed.to_vec(),
            8 => {
                let mut whole = vec![0; large];
                let (got, code) = zlib_rs::decompress_slice(&mut whole, packed, zlib_rs::InflateConfig { window_bits: -15 });
                (code == zlib_rs::ReturnCode::Ok && got.len() == large).then_some(())?;
                whole
            }
            _ => return None,
        };
        fs::create_dir_all(file.parent()?).ok()?;
        if mode & 0o111 != 0 { write_program(&file, &whole).ok()? } else { fs::write(&file, &whole).ok()? }
    }
    Some(())
}
/// Unpacks an archive, or only one folder of it.
fn untar(folder: &Path, archive: &Path, to: &str, only: Option<&str>) -> Result<(), String> {
    // Every system has this program. On Windows, it can open ZIP files too.
    let mut c = quiet(if cfg!(windows) { r"C:\Windows\System32\tar.exe" } else { "tar" });
    c.current_dir(folder).arg("-xf").arg(archive.file_name().unwrap_or_default()).args(["-C", to]).args(only);
    let o = c.output().map_err(|e| format!("it could not be unpacked: {e}"))?;
    if !o.status.success() {
        let said = String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("").to_string();
        return Err(format!("it could not be unpacked: {said}"));
    }
    Ok(())
}

fn hex(sum: &[u8]) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The languages' tools that Hexcomb offers, as their makers publish them. `scripts/tools.py` writes the list.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Makers(HashMap<String, Made>);
#[derive(Clone, Debug, Deserialize)]
struct Made {
    version: String,
    #[serde(default)]
    files: HashMap<String, Archive>,
    /// For a tool that is published only as source code: how the user's own Go builds it.
    module: Option<Module>,
    /// The source code of the language itself, if the tool needs it.
    source: Option<Source>,
}
/// It is published for every version of the language, each with its own checksum beside it. `{}` stands for the version.
#[derive(Clone, Debug, Deserialize)]
struct Source {
    url: String,
    /// About how much there is to download.
    size: u64,
    /// The folder in it that counts.
    folder: String,
}
#[derive(Clone, Debug, Deserialize)]
struct Module {
    path: String,
    /// The checksum of its source code, as Go writes it. The program that comes out names it too.
    sum: String,
    /// How much Go downloads for it.
    size: u64,
    /// The oldest Go that can build it. An older one gets this one first, which is another download of about `newer` bytes.
    go: (u32, u32),
    newer: u64,
}
#[derive(Clone, Debug, Deserialize)]
struct Archive {
    url: String,
    size: u64,
    /// The kind of checksum, and the checksum: `sha256:0123…`
    sum: String,
    /// A file that the program can't run without. Some are not made for every Linux.
    needs: Option<PathBuf>,
}

impl Makers {
    /// The list that Hexcomb was made with.
    pub fn ours() -> Makers {
        serde_json::from_str(include_str!("../tools.json")).unwrap_or_default()
    }
    fn archive(&self, t: Tool) -> Option<&Archive> {
        let files = &self.0.get(t.id())?.files;
        let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        // Some makers have one more for Alpine and others like it. What a program needs tells which one runs here.
        let all = [files.get(&system), files.get(&format!("{system}-musl"))];
        all.into_iter().flatten().find(|a| a.needs.as_ref().is_none_or(|n| n.exists()))
    }
    /// How large the download for this computer is, if there is one.
    pub fn size(&self, t: Tool) -> Option<u64> {
        if let Some(m) = self.module(t) {
            let old = hexcomb_tools::go()?.version < m.go;
            return Some(m.size + if old { m.newer } else { 0 });
        }
        self.archive(t).map(|a| a.size)
    }
    fn module(&self, t: Tool) -> Option<&Module> {
        self.0.get(t.id())?.module.as_ref()
    }
    /// Whether it is built on this computer after the download.
    pub fn builds(&self, t: Tool) -> bool {
        self.module(t).is_some()
    }
    pub fn version(&self, t: Tool) -> &str {
        self.0.get(t.id()).map_or("", |m| &m.version)
    }
    /// Where a tool belongs, in the folder for all of them.
    fn home(&self, t: Tool, folder: &Path) -> PathBuf {
        folder.join(format!("{}-{}", t.id(), self.version(t)))
    }
    /// The program of a tool that was downloaded, and its version.
    pub fn program(&self, t: Tool, folder: &Path) -> Option<(PathBuf, String)> {
        let home = self.home(t, folder);
        // Some makers put everything into one more folder.
        let deeper = fs::read_dir(&home).ok()?.flatten().map(|d| d.path().join(t.inside()));
        let program = std::iter::once(home.join(t.inside())).chain(deeper).find(|p| p.is_file())?;
        Some((program, self.version(t).to_string()))
    }

    /// Downloads a tool, checks it, and unpacks it into the folder for all of them.
    pub fn fetch(&self, t: Tool, folder: &Path, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        if let Some(m) = self.module(t) {
            return self.build(t, m, folder, stop, so_far);
        }
        let a = self.archive(t).ok_or("there is none for this kind of computer")?;
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        fs::create_dir_all(folder).map_err(trouble)?;
        let mine = format!(".{}-{}", t.id(), std::process::id());
        // The ending tells the unpacker what it is.
        let single = a.url.ends_with(".gz") && !a.url.ends_with(".tar.gz");
        let part = folder.join(format!("{mine}{}", if a.url.ends_with(".zip") { ".zip" } else { ".tar.gz" }));
        let open = folder.join(&mine);
        let _clean = (Remove(&part), Remove(&open));
        load(&a.url, &part, a.size, stop, so_far)?;
        let packed = fs::read(&part).map_err(trouble)?;
        let sum = match a.sum.split_once(':') {
            Some(("sha256", _)) => format!("sha256:{}", hex(&Sha256::digest(&packed))),
            Some(("sha512", _)) => format!("sha512:{}", hex(&Sha512::digest(&packed))),
            _ => String::new(),
        };
        if sum != a.sum {
            return Err("what arrived is not what its makers published, so it was thrown away".into());
        }
        let _ = fs::remove_dir_all(&open);
        fs::create_dir_all(&open).map_err(trouble)?;
        if single {
            // Nothing but the program itself.
            let whole = gunzip(&packed).ok_or("what arrived could not be unpacked")?;
            write_program(&open.join(t.inside()), &whole).map_err(trouble)?
        } else {
            unpack(folder, &part, &packed, &mine)?
        }
        self.settle(t, folder, &open)
    }

    /// How large the source code of a language is, if a tool needs it.
    pub fn source_size(&self, t: Tool) -> Option<u64> {
        Some(self.0.get(t.id())?.source.as_ref()?.size)
    }
    /// Downloads the source code of a version of a language into a folder of its own.
    pub fn fetch_source(&self, t: Tool, version: &str, home: &Path, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        let s = self.0.get(t.id()).and_then(|m| m.source.as_ref()).ok_or("nobody publishes its source code")?;
        let folder = home.parent().ok_or("there is no place to keep it")?;
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        fs::create_dir_all(folder).map_err(trouble)?;
        let mine = format!(".{}-{}", t.id(), std::process::id());
        let (part, sum, open) = (folder.join(format!("{mine}.tar.gz")), folder.join(format!("{mine}.sum")), folder.join(&mine));
        let _clean = (Remove(&part), Remove(&sum), Remove(&open));
        let url = s.url.replace("{}", version);
        load(&format!("{url}.sha256"), &sum, 4096, stop, &|_| {})?;
        // The size differs a little from version to version.
        load(&url, &part, s.size * 3, stop, &|n| so_far(n.min(s.size)))?;
        let right = fs::read_to_string(&sum).map_err(trouble)?;
        if right.split_whitespace().next() != Some(&hex(&Sha256::digest(fs::read(&part).map_err(trouble)?))) {
            return Err("what arrived is not what its makers published, so it was thrown away".into());
        }
        let _ = fs::remove_dir_all(&open);
        fs::create_dir_all(&open).map_err(trouble)?;
        let inside = s.folder.replace("{}", version);
        untar(folder, &part, &mine, Some(&inside))?;
        fs::create_dir_all(home).map_err(trouble)?;
        let last = home.join(open.join(&inside).file_name().unwrap_or_default());
        match fs::rename(open.join(&inside), &last) {
            // Another window was quicker.
            Err(_) if last.is_dir() => Ok(()),
            r => r.map_err(trouble),
        }
    }

    /// Lets the user's own Go download a tool and build it. Go compares everything with its public list of checksums, and the tool
    /// itself is compared with ours once more. What Go needs only for this is thrown away afterwards.
    fn build(&self, t: Tool, m: &Module, folder: &Path, stop: &AtomicBool, so_far: &dyn Fn(u64)) -> Result<(), String> {
        let go = hexcomb_tools::go().ok_or("Go isn't installed on this computer")?;
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        let work = folder.join(format!(".{}-{}", t.id(), std::process::id()));
        let _clean = Remove(&work);
        let _ = fs::remove_dir_all(&work);
        let open = work.join("bin");
        fs::create_dir_all(&open).map_err(trouble)?;
        let said = work.join("said");
        let mut c = quiet(&go.program.to_string_lossy());
        c.arg("install").arg(format!("{}@v{}", m.path, self.version(t))).current_dir(&work);
        c.env("GOBIN", &open).env("GOPATH", work.join("path")).env("GOCACHE", work.join("cache"));
        // Its folders must be removable again, and nothing here should depend on a compiler for C.
        c.env("GOFLAGS", "-modcacherw").env("GOWORK", "off").env("GO111MODULE", "on").env("CGO_ENABLED", "0");
        for other in ["GOOS", "GOARCH", "GOMODCACHE"] {
            c.env_remove(other);
        }
        c.stderr(fs::File::create(&said).map_err(trouble)?);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut c = c.spawn().map_err(|e| format!("Go could not be started: {e}"))?;
        let arrives = work.join("path/pkg/mod/cache/download");
        let size = self.size(t).unwrap_or(m.size);
        let status = loop {
            if stop.load(Relaxed) {
                end_all(&mut c);
                return Err("stopped".into());
            }
            match c.try_wait() {
                Ok(None) => {}
                Ok(Some(s)) => break s,
                Err(e) => return Err(e.to_string()),
            }
            so_far(weigh(&arrives).min(size));
            thread::sleep(Duration::from_millis(500))
        };
        if !status.success() {
            let said = fs::read_to_string(&said).unwrap_or_default();
            let why = said.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("go: downloading")).unwrap_or("it gave no reason");
            return Err(format!("Go could not build it: {}", why.trim_start_matches("go: ")));
        }
        let o = quiet(&go.program.to_string_lossy()).args(["version", "-m"]).arg(open.join(t.inside())).stdout(Stdio::piped()).output();
        let said = o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let right = |l: &str| l.split_whitespace().eq(["mod", &m.path, &format!("v{}", self.version(t)), &m.sum]);
        if !said.lines().any(right) {
            return Err("what arrived is not what its makers published, so it was thrown away".into());
        }
        self.settle(t, folder, &open)
    }

    /// Puts a finished tool from its first folder into its place, and removes older versions.
    fn settle(&self, t: Tool, folder: &Path, open: &Path) -> Result<(), String> {
        let trouble = |e: io::Error| format!("it could not be saved: {e}");
        let home = self.home(t, folder);
        // Something may have taken the program away and left the rest.
        if self.program(t, folder).is_none() {
            let _ = fs::remove_dir_all(&home);
        }
        match fs::rename(open, &home) {
            // Another window was quicker.
            Err(_) if self.program(t, folder).is_some() => {}
            r => r.map_err(trouble)?,
        }
        if self.program(t, folder).is_none() {
            let _ = fs::remove_dir_all(&home);
            return Err("the program is not in what its makers published".into());
        }
        // Older versions aren't needed any more. If one still runs in another window, Windows keeps it until next time.
        let older = |n: &str| n.starts_with(&format!("{}-", t.id())) && Some(n) != home.file_name().and_then(|n| n.to_str());
        for d in fs::read_dir(folder).into_iter().flatten().flatten().filter(|d| older(&d.file_name().to_string_lossy())) {
            let _ = fs::remove_dir_all(d.path());
        }
        Ok(())
    }
}

/// Removes the grammars that earlier versions of Hexcomb had fetched. Each kept them in a folder named after a number.
fn forget_older(folder: &Path) {
    let number = |p: &Path| p.file_name()?.to_str()?.parse::<u32>().ok();
    let (Some(now), Some(all)) = (number(folder), folder.parent().and_then(|d| fs::read_dir(d).ok())) else { return };
    for d in all.flatten().map(|d| d.path()).filter(|d| number(d).is_some_and(|n| n < now)) {
        let _ = fs::remove_dir_all(d);
    }
}

/// How many bytes the files in a folder have.
fn weigh(d: &Path) -> u64 {
    let all = fs::read_dir(d).into_iter().flatten().flatten();
    all.map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { weigh(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}
/// Ends a program and those that it has started.
fn end_all(c: &mut Child) {
    let id = c.id();
    #[cfg(unix)]
    let _ = quiet("kill").args(["-KILL", "--", &format!("-{id}")]).output();
    #[cfg(windows)]
    let _ = quiet(r"C:\Windows\System32\taskkill.exe").args(["/T", "/F", "/PID", &id.to_string()]).output();
    let _ = c.kill();
    let _ = c.wait();
}

struct Remove<'a>(&'a Path);
impl Drop for Remove<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0).or_else(|_| fs::remove_dir_all(self.0));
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
        Some(5..=7 | 28 | 35 | 52 | 56) => format!("there is no connection to {}", address.split('/').nth(2).unwrap_or("the internet")),
        Some(22) => "it isn't there. A newer Hexcomb may know where it is now".into(),
        _ => said.lines().last().map_or("the download stopped".into(), |l| l.trim_start_matches("curl: ").to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ZIP file as other programs write it, with files that are only stored.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let le = |n: usize, len: usize| n.to_le_bytes()[..len].to_vec();
        let (mut out, mut list) = (vec![], vec![]);
        for (name, data) in files {
            let start = out.len();
            let sizes = [vec![0; 10], le(0, 4), le(data.len(), 4), le(data.len(), 4), le(name.len(), 2)].concat();
            out.extend([&b"PK\x03\x04"[..], &le(20, 2), &sizes[2..], &le(0, 2), name.as_bytes(), data].concat());
            let mode = if name.starts_with("bin/") { 0o100755 } else { 0o100644 };
            list.extend(
                [&b"PK\x01\x02"[..], &le(20, 2), &le(20, 2), &sizes[2..], &le(0, 8), &le(0, 2), &le(mode, 2), &le(start, 4)].concat(),
            );
            list.extend(name.as_bytes())
        }
        let at = out.len();
        let n = le(files.len(), 2);
        let end = [&b"PK\x05\x06"[..], &le(0, 4), &n, &n, &le(list.len(), 4), &le(at, 4), &le(0, 2)].concat();
        [out, list, end].concat()
    }

    #[test]
    fn zip_files_are_unpacked_with_care() {
        let d = std::env::temp_dir().join(format!("hexcomb-zip-{}", std::process::id()));
        let z = zip(&[("bin/", b""), ("bin/tool", b"run me"), ("lib/deep/a.h", b"text")]);
        assert!(unzip(&z, &d).is_some());
        assert_eq!(fs::read(d.join("bin/tool")).unwrap(), b"run me");
        assert_eq!(fs::read(d.join("lib/deep/a.h")).unwrap(), b"text");
        #[cfg(unix)]
        {
            let mode = |p: &str| std::os::unix::fs::PermissionsExt::mode(&fs::metadata(d.join(p)).unwrap().permissions()) & 0o111;
            assert!(mode("bin/tool") != 0 && mode("lib/deep/a.h") == 0);
        }
        for bad in ["../out", "/tmp/out", "a/../../out", "a\\b"] {
            assert!(unzip(&zip(&[(bad, b"x")]), &d).is_none(), "{bad}");
        }
        for cut in [0, 10, z.len() / 2, z.len() - 1] {
            assert!(unzip(&z[..cut], &d).is_none());
        }
        fs::remove_dir_all(&d).unwrap();
    }
}
