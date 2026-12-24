use crate::{Error, Repo, Result};
use std::{
    ffi::OsStr,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

/// What a command said, for showing to the user.
pub(crate) fn said(out: &Output) -> String {
    let all = [&out.stderr[..], &out.stdout[..]].map(|b| String::from_utf8_lossy(b).trim().to_string());
    all.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n")
}

impl Repo {
    fn command(&self, folder: &Path) -> Command {
        let mut c = Command::new("git");
        c.arg("-C").arg(folder).args(["--no-pager", "--literal-pathspecs", "-c", "core.quotePath=false", "-c", "log.showSignature=false"]);
        if !self.trusted() {
            c.args(self.guards.get_or_init(|| guards(&self.root)));
        }
        // Hexcomb may itself have been started by Git, for example from a hook. Its own settings must not leak in.
        for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX", "GIT_OBJECT_DIRECTORY", "GIT_EXTERNAL_DIFF"]
        {
            c.env_remove(v);
        }
        c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("GIT_SEQUENCE_EDITOR", "true");
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        away_from_the_terminal(&mut c);
        c
    }

    fn go(&self, mut c: Command, input: Option<&[u8]>) -> Result<Output> {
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

    /// Asks Git a question. This never changes anything, not even Git's own caches.
    pub(crate) fn ask<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S]) -> Result<Vec<u8>> {
        let out = self.ask_any(folder, args)?;
        if out.status.success() { Ok(out.stdout) } else { Err(Error(said(&out))) }
    }

    pub(crate) fn ask_any<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S]) -> Result<Output> {
        let mut c = self.command(folder);
        c.env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C").args(args);
        let out = self.go(c, None)?;
        // Git ends this way when it doesn't know an option, which only happens if it is too old for Hexcomb.
        if out.status.code() == Some(129) {
            let mut c = self.command(folder);
            c.arg("--version");
            let has = self.go(c, None).map(|o| String::from_utf8_lossy(&o.stdout).trim().replace("git version ", "")).unwrap_or_default();
            return Err(Error(format!("Hexcomb needs Git 2.38 or newer. This computer has {has}")));
        }
        Ok(out)
    }

    /// Makes a change with the user's own Git. Refused until the project is trusted.
    pub(crate) fn act<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S], input: Option<&[u8]>) -> Result<Output> {
        if !self.trusted() {
            return Err(Error("Trust this project first: File › Trust This Project".into()));
        }
        let mut c = self.command(folder);
        c.args(args);
        let out = self.go(c, input)?;
        if out.status.success() { Ok(out) } else { Err(Error(said(&out))) }
    }
}

/// Settings that switch off every program the project itself asks Git to run.
fn guards(root: &Path) -> Vec<String> {
    let mut out: Vec<String> =
        ["core.fsmonitor=false", "core.hooksPath=/dev/null", "status.submoduleSummary=false", "diff.ignoreSubmodules=all"]
            .iter()
            .flat_map(|s| ["-c".to_string(), s.to_string()])
            .collect();
    let mut c = Command::new("git");
    c.arg("-C").arg(root).args(["config", "--includes", "--list", "--name-only", "-z"]).stdin(Stdio::null()).stderr(Stdio::null());
    away_from_the_terminal(&mut c);
    for key in c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default().split('\0') {
        let Some(rest) = key.strip_prefix("filter.") else { continue };
        for (end, off) in [(".clean", ""), (".smudge", ""), (".process", ""), (".required", "false")] {
            if rest.ends_with(end) {
                out.extend(["-c".into(), format!("{key}={off}")]);
            }
        }
    }
    out
}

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
