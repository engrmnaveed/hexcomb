#[cfg(test)]
use crate::tests;
use crate::{Error, Repo, Result};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
};

/// What a command said, for showing to the user.
pub(crate) fn said(out: &Output) -> String {
    let all = [&out.stderr[..], &out.stdout[..]].map(|b| String::from_utf8_lossy(b).trim().to_string());
    all.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n")
}

/// Git in a folder, with nothing left of what Hexcomb itself was started with.
fn git(program: &Path, folder: &Path) -> Command {
    let mut c = Command::new(program);
    c.arg("-C").arg(folder).args(["--no-pager", "--literal-pathspecs", "-c", "core.quotePath=false", "-c", "log.showSignature=false"]);
    // Hexcomb may itself have been started by Git, for example from a hook. Its own settings must not leak in.
    for v in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_SHALLOW_FILE",
        "GIT_NAMESPACE",
        "GIT_REPLACE_REF_BASE",
        "GIT_GRAFT_FILE",
        "GIT_EXTERNAL_DIFF",
        "GIT_CONFIG",
    ] {
        c.env_remove(v);
    }
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("GIT_SEQUENCE_EDITOR", "true");
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    away_from_the_terminal(&mut c);
    c
}

fn go(mut c: Command, input: Option<&[u8]>) -> Result<Output> {
    let missing = |e: std::io::Error| {
        Error(if e.kind() == std::io::ErrorKind::NotFound {
            "Git is not installed, or not on your PATH".into()
        } else {
            format!("Could not run Git: {e}")
        })
    };
    let Some(input) = input else { return c.output().map_err(missing) };
    let mut child = c.stdin(Stdio::piped()).spawn().map_err(missing)?;
    let mut pipe = child.stdin.take().unwrap();
    std::thread::scope(|s| {
        s.spawn(move || drop(pipe.write_all(input)));
        child.wait_with_output().map_err(missing)
    })
}

impl Repo {
    fn command(&self, folder: &Path) -> Result<Command> {
        if self.trusted() { Ok(git(Path::new("git"), folder)) } else { alone(folder) }
    }
    /// For whatever may start programs that the project names.
    pub(crate) fn must_be_trusted(&self) -> Result<()> {
        if self.trusted() { Ok(()) } else { Err(Error("Trust this project first: File › Trust This Project".into())) }
    }

    /// Asks Git a question. This never changes anything, not even Git's own caches.
    pub(crate) fn ask<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S]) -> Result<Vec<u8>> {
        let out = self.ask_any(folder, args)?;
        if out.status.success() { Ok(out.stdout) } else { Err(Error(said(&out))) }
    }

    /// Asks for a list of files, with those that were renamed. For that, Git compares texts, and a partial clone may lack some that Git
    /// can't get before the project is trusted. Then a renamed file is one that is gone and one that is new, which needs no texts.
    pub(crate) fn ask_for_files(&self, folder: &Path, args: &[&str]) -> Result<Vec<u8>> {
        let out = self.ask(folder, args);
        if out.is_ok() || self.trusted() {
            return out;
        }
        let plain = args.iter().map(|a| if ["-M", "--renames"].contains(a) { "--no-renames" } else { a });
        self.ask(folder, &plain.collect::<Vec<_>>()).or(out)
    }

    pub(crate) fn ask_any<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S]) -> Result<Output> {
        let mut c = self.command(folder)?;
        c.env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C").args(args);
        let out = go(c, None)?;
        // Git ends this way when it doesn't know an option, which only happens if it is too old for Hexcomb.
        if out.status.code() == Some(129) {
            let mut c = self.command(folder)?;
            c.arg("--version");
            let has = go(c, None).map(|o| String::from_utf8_lossy(&o.stdout).trim().replace("git version ", "")).unwrap_or_default();
            return Err(Error(format!("Hexcomb needs Git 2.38 or newer. This computer has {has}")));
        }
        Ok(out)
    }

    /// Makes a change with the user's own Git. Refused until the project is trusted.
    pub(crate) fn act<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S], input: Option<&[u8]>) -> Result<Output> {
        self.must_be_trusted()?;
        let mut c = self.command(folder)?;
        c.args(args);
        let out = go(c, input)?;
        if out.status.success() { Ok(out) } else { Err(Error(said(&out))) }
    }
}

// ---- A project that isn't trusted -------------------------------------------------------------------------------------

/// Variables that hold these two values, for settings that Git reads from them.
const NOTHING: &str = "HEXCOMB_NOTHING";
const NO: &str = "HEXCOMB_NO";

/// Git for questions about a project that nobody has trusted. It may read, and start nothing.
///
/// Two locks, and each holds without the other. The system lets this Git start no program at all, where it can. And whatever the
/// project's settings could start is switched off. These settings are read each time and for this very folder, because worktrees
/// can have their own, and anyone may change them while Hexcomb is open.
fn alone(folder: &Path) -> Result<Command> {
    let read_only = || {
        let mut c = git(program(), folder);
        for off in [
            "core.fsmonitor=false",
            "core.hooksPath=/dev/null",
            "status.submoduleSummary=false",
            "diff.ignoreSubmodules=all",
            // Only a project's own `.git` counts.
            "safe.bareRepository=explicit",
        ] {
            c.args(["-c", off]);
        }
        // Git may not get anything from elsewhere. Older versions know only the second one.
        c.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "none");
        c.env(NOTHING, "").env(NO, "false");
        start_nothing(&mut c);
        c
    };
    #[cfg(test)]
    if tests::OPEN.get() == Some(tests::Lock::Settings) {
        let mut c = git(program(), folder);
        start_nothing(&mut c);
        return Ok(c);
    }
    let mut list = read_only();
    list.args(["config", "--includes", "--list", "--name-only", "-z"]);
    let out = go(list, None)?;
    // Without the names, nobody knows what the next question would start.
    if !out.status.success() {
        return Err(Error(said(&out)));
    }
    let mut c = read_only();
    for (name, value) in out.stdout.split(|b| *b == 0).filter_map(switch_off) {
        // Unlike `-c`, this takes a name as it is, whatever is in it.
        let mut all = OsString::from("--config-env=");
        all.push(os(name)?);
        all.push(format!("={value}"));
        c.arg(all);
    }
    Ok(c)
}

/// What to set so that a setting starts nothing, and to which value. `None` for settings that never do.
fn switch_off(name: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    let is = |start: &str, end: &str| name.starts_with(start.as_bytes()) && name.ends_with(end.as_bytes());
    if [".clean", ".smudge", ".process"].iter().any(|end| is("filter.", end)) {
        Some((name.to_vec(), NOTHING))
    } else if is("filter.", ".required") {
        Some((name.to_vec(), NO))
    } else if is("hook.", ".command") {
        Some(([&name[..name.len() - "command".len()], b"enabled"].concat(), NO))
    } else {
        None
    }
}
#[cfg(unix)]
fn os(name: Vec<u8>) -> Result<OsString> {
    Ok(std::os::unix::ffi::OsStringExt::from_vec(name))
}
/// Windows can pass on only text. What can't be switched off by its name must not be asked.
#[cfg(not(unix))]
fn os(name: Vec<u8>) -> Result<OsString> {
    let odd = |_| Error("This project has settings with odd names, so Git isn't asked about it until you trust it".into());
    String::from_utf8(name).map(OsString::from).map_err(odd)
}

/// Git's own program. What is called `git` can be a stand-in that starts others to find it, and here it couldn't.
fn program() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let usual = PathBuf::from("git");
        if !cfg!(unix) {
            return usual;
        }
        // Asked at the top, away from every project.
        let mut c = git(&usual, Path::new("/"));
        c.arg("--exec-path");
        let said = c.output().map(|o| o.stdout).unwrap_or_default();
        let real = Path::new(String::from_utf8_lossy(&said).trim()).join("git");
        if real.is_absolute() && real.is_file() { real } else { usual }
    })
}

/// No process may come from this one. The system refuses, whatever Git was told to start.
#[cfg(unix)]
#[allow(unsafe_code)]
fn start_nothing(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    #[cfg(test)]
    if tests::OPEN.get() == Some(tests::Lock::System) {
        return;
    }
    // Linux counts threads as well, so Git must do without.
    if cfg!(target_os = "linux") {
        c.args(["-c", "core.preloadIndex=false", "-c", "index.threads=1"]);
    }
    // SAFETY: this is a plain system call on a value of its own, and touches no memory of this process.
    unsafe {
        c.pre_exec(|| {
            let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::setrlimit(libc::RLIMIT_NPROC, &none) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        });
    }
}
#[cfg(not(unix))]
fn start_nothing(_: &mut Command) {}

/// Git, its hooks and signing tools may ask for a password straight on the terminal, which would break the screen.
/// A session of its own has no terminal, so they fail with a message instead.
#[cfg(unix)]
#[allow(unsafe_code)]
fn away_from_the_terminal(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: `setsid` is async-signal-safe and touches no memory of this process.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
}
/// On Windows, a program without a console window has nowhere to ask.
#[cfg(windows)]
fn away_from_the_terminal(c: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(c, CREATE_NO_WINDOW);
}
#[cfg(not(any(unix, windows)))]
fn away_from_the_terminal(_: &mut Command) {}
