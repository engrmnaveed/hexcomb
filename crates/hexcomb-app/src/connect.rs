//! Adding Hexcomb's plugin to the programs that people talk to their agents in.
//!
//! Hexcomb never writes into their settings. It runs their own commands for plugins, only after a yes, and never inside a project,
//! because a project can have settings for these programs too.
use crate::settings::{self, Settings};
use hexcomb_text::clean;
use hexcomb_tools::on_the_computer;
use std::{
    env, fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Where the plugins come from. A test can take them from a folder.
const SOURCE: &str = "engrmnaveed/hexcomb";
pub const GUIDE: &str = "https://github.com/engrmnaveed/hexcomb#use-it-beside-claude-or-codex";
const PLUGIN: &str = "hexcomb@hexcomb";
/// What our list of plugins is called there.
const MARKETPLACE: &str = "hexcomb";
/// Getting the plugin takes seconds. Whoever has a slow line gets a few minutes.
const PATIENCE: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Claude,
    Codex,
}
impl Host {
    pub const ALL: [Host; 2] = [Host::Claude, Host::Codex];
    pub fn name(self) -> &'static str {
        match self {
            Host::Claude => "Claude",
            Host::Codex => "Codex",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Host::ALL.into_iter().find(|h| h.name().eq_ignore_ascii_case(s))
    }
    /// What to do once the plugin is there.
    pub fn next(self) -> &'static str {
        match self {
            Host::Claude => {
                "Start a new chat in Claude. When there is something to review, a line above the prompt says so. /hexcomb opens Hexcomb at any time."
            }
            Host::Codex => {
                "Codex runs nothing from a plugin before you allow it, so two steps are left:\n1. Quit ChatGPT completely and open it again.\n2. In a new chat, choose Review hooks, or open Settings › Hooks, and trust Hexcomb. In a terminal, Codex asks when it starts.\nThen a note says when there is something to review, and $hexcomb hands over your comments."
            }
        }
    }
}

/// Where to look for these programs.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub home: PathBuf,
    /// The folders for their settings.
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// Where Claude's desktop app keeps its own copies of Claude Code, one for each version.
    pub app: PathBuf,
    /// Where the command can be that OpenAI's desktop app has for Codex.
    pub codex_apps: Vec<PathBuf>,
    /// Whether the PATH counts as well.
    pub path: bool,
}
impl Places {
    pub fn here() -> Option<Self> {
        let set = |k: &str| env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute());
        let home = set(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
        let data = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else if cfg!(windows) {
            set("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"))
        } else {
            set("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"))
        };
        let codex_apps = if cfg!(target_os = "macos") {
            // The app was called Codex at first, and its command has moved once.
            let apps = [PathBuf::from("/Applications"), home.join("Applications")];
            let apps = apps.iter().flat_map(|d| ["ChatGPT.app", "Codex.app"].map(|a| d.join(a).join("Contents/Resources")));
            apps.flat_map(|r| [r.join("codex-cli/bin/codex"), r.join("codex")]).collect()
        } else if cfg!(windows) {
            let own = set("LOCALAPPDATA").map(|d| d.join("Programs/OpenAI/Codex/bin/codex.exe"));
            set("CODEX_CLI_PATH").into_iter().chain(own).collect()
        } else {
            vec![]
        };
        Some(Places {
            codex_apps,
            claude: set("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")),
            codex: set("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
            app: data.join("Claude/claude-code"),
            path: true,
            home,
        })
    }
}

/// One of these programs, as it is on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub host: Host,
    /// What its commands can be run with. Some people have only an app that keeps its commands to itself.
    pub program: Option<PathBuf>,
    /// The plugin is there already.
    pub added: bool,
    /// The user has allowed it to run. Codex asks for that separately, and is quiet about it in its app.
    pub allowed: bool,
}

/// The programs that somebody uses here.
pub fn look(p: &Places) -> Vec<Found> {
    let all = Host::ALL.into_iter().map(|host| {
        let (added, allowed) = added(host, p);
        (Found { host, program: program(host, p), added, allowed }, settings(host, p))
    });
    all.filter(|(f, s)| f.program.is_some() || s.is_dir()).map(|f| f.0).collect()
}
fn settings(host: Host, p: &Places) -> &Path {
    match host {
        Host::Claude => &p.claude,
        Host::Codex => &p.codex,
    }
}
/// Whether the plugin is there, and whether it may run.
fn added(host: Host, p: &Places) -> (bool, bool) {
    let read = |name: &str| fs::read_to_string(settings(host, p).join(name)).unwrap_or_default();
    match host {
        Host::Claude => {
            let all: serde_json::Value = serde_json::from_str(&read("settings.json")).unwrap_or_default();
            let there = all["enabledPlugins"].as_object().is_some_and(|o| o.iter().any(|(k, v)| k.starts_with("hexcomb@") && *v != false));
            (there, there)
        }
        Host::Codex => {
            let text = read("config.toml");
            let has = |start: &str| text.lines().any(|l| l.trim_start().starts_with(start));
            let there = has("[plugins.\"hexcomb@");
            (there, there && has("[hooks.state.\"hexcomb@"))
        }
    }
}
fn program(host: Host, p: &Places) -> Option<PathBuf> {
    let name = host.name().to_lowercase();
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    let own = [p.home.join(".local/bin"), p.home.join(".claude/local")].map(|d| d.join(&file));
    // An app that wasn't started from a terminal doesn't always know the whole PATH.
    let usual = ["/opt/homebrew/bin", "/usr/local/bin"].map(|d| Path::new(d).join(&file));
    let first = p.path.then(|| on_the_computer(&name)).flatten();
    first.or_else(|| own.into_iter().find(|f| f.is_file())).or_else(|| usual.into_iter().find(|f| p.path && f.is_file())).or_else(|| {
        match host {
            Host::Claude => from_the_app(&p.app, &file),
            Host::Codex => p.codex_apps.iter().find(|f| f.is_file()).cloned(),
        }
    })
}
/// The newest copy of Claude Code that the desktop app has.
fn from_the_app(app: &Path, file: &str) -> Option<PathBuf> {
    fn within(d: &Path, file: &str, deep: usize) -> Option<PathBuf> {
        let all: Vec<PathBuf> = fs::read_dir(d).ok()?.flatten().map(|e| e.path()).collect();
        let here = all.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| n == file)).cloned();
        here.or_else(|| all.iter().filter(|p| deep > 0 && p.is_dir()).find_map(|p| within(p, file, deep - 1)))
    }
    let version = |p: &Path| -> Option<Vec<u32>> { p.file_name()?.to_str()?.split('.').map(|n| n.parse().ok()).collect() };
    let mut all: Vec<(Vec<u32>, PathBuf)> =
        fs::read_dir(app).ok()?.flatten().filter_map(|e| Some((version(&e.path())?, e.path()))).collect();
    all.sort();
    all.iter().rev().find_map(|(_, d)| within(d, file, 5))
}

/// Adds the plugin. The error says what the program said, in one line.
pub fn add(f: &Found, p: &Places) -> Result<(), String> {
    let program = f.program.as_ref().ok_or_else(|| format!("{}'s own command for plugins wasn't found", f.host.name()))?;
    let run = |args: &[&str]| run(program, args, &p.home);
    // It may be known already, and that is no reason to stop.
    let source = env::var("HEXCOMB_PLUGINS").unwrap_or_else(|_| SOURCE.into());
    let known = run(&["plugin", "marketplace", "add", &source]);
    let done = run(&["plugin", if f.host == Host::Claude { "install" } else { "add" }, PLUGIN]);
    done.map_err(|e| known.err().unwrap_or(e))
}
/// Takes the plugin out again, and the place where it came from, unless something else of the user's comes from there too.
pub fn remove(f: &Found, p: &Places) -> Result<(), String> {
    let program = f.program.as_ref().ok_or_else(|| format!("{}'s own command for plugins wasn't found", f.host.name()))?;
    run(program, &["plugin", if f.host == Host::Claude { "uninstall" } else { "remove" }, PLUGIN], &p.home)?;
    if !still_used(f.host, p) {
        // The plugin is gone, and that is what counts. An address in a list does nothing.
        let _ = run(program, &["plugin", "marketplace", "remove", MARKETPLACE], &p.home);
    }
    Ok(())
}
/// Whether any plugin from our marketplace is left, for the user or for a single project. With the marketplace, Claude would remove it
/// too, and all that it had saved. So this looks for the bare name, and what can't be read counts as a yes.
fn still_used(host: Host, p: &Places) -> bool {
    let files: &[&str] = match host {
        Host::Claude => &["settings.json", "plugins/installed_plugins.json"],
        Host::Codex => &["config.toml"],
    };
    files.iter().any(|name| match fs::read_to_string(settings(host, p).join(name)) {
        Ok(t) => ['"', '\''].iter().any(|q| t.contains(&format!("@{MARKETPLACE}{q}"))),
        Err(e) => e.kind() != ErrorKind::NotFound,
    })
}
fn run(program: &Path, args: &[&str], home: &Path) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).current_dir(home).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Nothing may ask for a password behind Hexcomb's back. The plugin can be had without one.
    c.env("GIT_TERMINAL_PROMPT", "0");
    if env::var_os("GIT_SSH_COMMAND").is_none() {
        c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    let mut child = c.spawn().map_err(|e| format!("{} could not be started: {e}", program.display()))?;
    // Both are read while it runs, so that it never waits for somebody to listen.
    fn listen(r: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut b = vec![];
            let _ = r.map(|r| r.take(1 << 20).read_to_end(&mut b));
            String::from_utf8_lossy(&b).into_owned()
        })
    }
    let (out, err) = (listen(child.stdout.take()), listen(child.stderr.take()));
    let end = Instant::now() + PATIENCE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it took too long".into());
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        return Ok(());
    }
    let last = |t: &str| t.lines().map(str::trim).rfind(|l| !l.is_empty()).map(clean);
    Err(last(&err).or_else(|| last(&out)).unwrap_or_else(|| format!("it ended with {status}")))
}

/// The programs that the user has been asked about already.
pub fn asked(state: &Path) -> Vec<String> {
    Settings::read(Some(state)).asked
}
pub fn remember(state: &Path, all: &[Found]) {
    // If it can't be kept, the question comes once more. That is no reason to stop.
    let _ = settings::remember(state, all.iter().map(|f| f.host.name().to_string()));
}

/// "Claude", "Codex", or "Claude and Codex".
pub fn names(all: &[Found]) -> String {
    all.iter().map(|f| f.host.name()).collect::<Vec<_>>().join(" and ")
}
/// How to go on speaking about them.
pub fn them(all: &[Found]) -> &'static str {
    if all.len() == 1 { "it" } else { "them" }
}
/// Why somebody would want the plugin, for every place where it is offered.
pub const WHY: &str =
    "A line in the chat tells you when there are changes to review, Hexcomb opens beside it, and your comments go back without copying.";

#[cfg(test)]
mod tests {
    use super::*;

    struct Desk(Places);
    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.home);
        }
    }
    fn desk(name: &str) -> Desk {
        let home = env::temp_dir().join(format!("hexcomb-connect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let codex_apps = vec![home.join("Old.app/codex"), home.join("New.app/codex")];
        Desk(Places { claude: home.join(".claude"), codex: home.join(".codex"), app: home.join("app"), codex_apps, path: false, home })
    }
    fn put(p: PathBuf, text: &str) -> PathBuf {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn only_what_somebody_uses_is_found() {
        let d = desk("found");
        let p = &d.0;
        assert_eq!(look(p), []);
        put(p.codex.join("config.toml"), "model = \"x\"\n");
        assert_eq!(look(p), [Found { host: Host::Codex, program: None, added: false, allowed: false }]);
        let app = put(p.home.join("New.app/codex"), "");
        assert_eq!(look(p)[0].program, Some(app), "many people only have the desktop app");
        put(p.codex.join("config.toml"), "model = \"x\"\n\n[plugins.\"hexcomb@hexcomb\"]\nenabled = true\n");
        assert!(look(p)[0].added && !look(p)[0].allowed, "Codex doesn't run it yet");
        put(
            p.codex.join("config.toml"),
            "[plugins.\"hexcomb@hexcomb\"]\nenabled = true\n\n[hooks.state.\"hexcomb@hexcomb:hooks/hooks.json:stop:0:0\"]\ntrusted_hash = \"x\"\n",
        );
        assert!(look(p)[0].allowed);
        // The newest copy counts, and 2.1.10 is newer than 2.1.9. Other files beside them don't matter.
        let file = format!("claude{}", env::consts::EXE_SUFFIX);
        put(p.app.join("2.1.9/ab/claude.app/Contents/MacOS").join(&file), "");
        let new = put(p.app.join("2.1.10/cd/claude.app/Contents/MacOS").join(&file), "");
        put(p.app.join("predownload-version"), "2.1.11");
        assert_eq!(look(p)[0], Found { host: Host::Claude, program: Some(new), added: false, allowed: false });
        let own = put(p.home.join(".local/bin").join(&file), "");
        assert_eq!(look(p)[0].program, Some(own), "the user's own comes first");
        for (text, there) in [
            ("{\"enabledPlugins\": {\"hexcomb@hexcomb\": true}}", true),
            ("{\"enabledPlugins\": {\"hexcomb@hexcomb\": false, \"other@hexcomb\": true}}", false),
            ("not JSON", false),
        ] {
            put(p.claude.join("settings.json"), text);
            assert_eq!(look(p)[0].added, there, "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn their_own_commands_add_it_away_from_every_project() {
        use std::os::unix::fs::PermissionsExt;
        let d = desk("add");
        let p = &d.0;
        let script = |name: &str, text: &str| {
            let f = put(p.home.join(".local/bin").join(name), &format!("#!/bin/sh\n{text}\n"));
            fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        };
        script("codex", "echo fetching; [ \"$2\" = add ] && { echo; echo 'No network \x1b[31mhere' >&2; exit 3; }; exit 0");
        let log = p.home.join("log");
        script("claude", &format!("echo \"$PWD|$*|$GIT_TERMINAL_PROMPT\" >> '{}'", log.display()));
        let all = look(p);
        assert_eq!(names(&all), "Claude and Codex");
        assert_eq!(add(&all[0], p), Ok(()));
        let real = fs::canonicalize(&p.home).unwrap();
        let said = fs::read_to_string(log).unwrap().replace(&*real.to_string_lossy(), "HOME").replace(&*p.home.to_string_lossy(), "HOME");
        assert_eq!(said, "HOME|plugin marketplace add engrmnaveed/hexcomb|0\nHOME|plugin install hexcomb@hexcomb|0\n");
        let e = add(&all[1], p).unwrap_err();
        assert!(e.starts_with("No network") && !e.contains('\x1b'), "{e}");
        assert!(add(&Found { program: None, ..all[0].clone() }, p).is_err());
    }

    /// Claude removes every plugin of a marketplace together with it.
    #[cfg(unix)]
    #[test]
    fn nothing_else_of_the_users_goes_with_the_plugin() {
        use std::os::unix::fs::PermissionsExt;
        let d = desk("remove");
        let p = &d.0;
        let log = p.home.join("log");
        for name in ["claude", "codex"] {
            let f = put(p.home.join(".local/bin").join(name), &format!("#!/bin/sh\necho \"$*\" >>'{}'\n", log.display()));
            fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (settings, installed, config) =
            (p.claude.join("settings.json"), p.claude.join("plugins/installed_plugins.json"), p.codex.join("config.toml"));
        let gone = |host: Host| {
            let _ = fs::remove_file(&log);
            assert_eq!(remove(look(p).iter().find(|f| f.host == host).unwrap(), p), Ok(()));
            let all: Vec<String> = fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
            let first = if host == Host::Claude { "plugin uninstall hexcomb@hexcomb" } else { "plugin remove hexcomb@hexcomb" };
            assert_eq!(all[0], first);
            assert!(all[1..].iter().all(|l| l == "plugin marketplace remove hexcomb"), "{all:?}");
            all.len() == 2
        };
        // Nothing else is there, or it comes from somewhere else.
        assert!(gone(Host::Claude) && gone(Host::Codex));
        put(settings.clone(), "{\"enabledPlugins\":{\"hexcomb@other\":true},\"extraKnownMarketplaces\":{\"hexcomb\":{}}}");
        put(installed.clone(), "{\"plugins\":{\"hexcomb@other\":[]}}");
        put(
            config.clone(),
            "[marketplaces.hexcomb]\n\n[plugins.\"x@other\"]\n[hooks.state.\"hexcomb@hexcomb:hooks/hooks.json:stop:0:0\"]\n",
        );
        assert!(gone(Host::Claude) && gone(Host::Codex));
        // Another one from us, even one that is turned off, or that only one project has.
        put(settings.clone(), "{\"enabledPlugins\":{\"other@hexcomb\":false}}");
        put(config.clone(), "[plugins.\"other@hexcomb\"]\nenabled = false\n");
        assert!(!gone(Host::Claude) && !gone(Host::Codex));
        put(settings.clone(), "{}");
        put(installed.clone(), "{\"plugins\":{\"other@hexcomb\":[{\"scope\":\"project\"}]}}");
        put(config.clone(), "[plugins.'other@hexcomb']\n");
        assert!(!gone(Host::Claude) && !gone(Host::Codex));
        // Nobody can say.
        fs::remove_file(&installed).unwrap();
        fs::create_dir(&installed).unwrap();
        fs::write(&config, [0xff, 0xfe]).unwrap();
        assert!(!gone(Host::Claude) && !gone(Host::Codex));
    }
}
