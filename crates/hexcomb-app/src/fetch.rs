//! Gets grammars from our releases, and the languages' tools from their makers. Grammars are the only thing that Hexcomb downloads
//! without being told to. Tools come only after the user said yes. The interface hears everything that happens here.
//!
//! The address and the checksum of every file are part of Hexcomb. Nothing in a project can change them. The system's own `curl`
//! or `wget` does the work, as in our installer, so the user's proxy and certificates count.
use hexcomb_text::Pack;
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
        if hex(&Sha256::digest(&packed)) != file.sha256 {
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
        let a = self.0.get(t.id())?.files.get(&format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH))?;
        a.needs.as_ref().is_none_or(|n| n.exists()).then_some(a)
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
        // Every system has this program. On Windows, it can open ZIP files too.
        let tar = if cfg!(windows) { r"C:\Windows\System32\tar.exe" } else { "tar" };
        let mut c = quiet(tar);
        c.current_dir(folder).arg("-xf").arg(part.file_name().unwrap_or_default()).arg("-C").arg(&mine);
        let o = c.output().map_err(|e| format!("it could not be unpacked: {e}"))?;
        if !o.status.success() {
            let said = String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("").to_string();
            return Err(format!("it could not be unpacked: {said}"));
        }
        self.settle(t, folder, &open)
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

/// Removes what earlier versions of Hexcomb had fetched. Each kept it in a folder named after a number.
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
