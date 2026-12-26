//! Finds a tool that is already there: first the project's own, then the computer's, then the one Hexcomb downloaded.
use crate::{Tool, memory::of_this_computer, rust, watch::folders};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

/// Where a tool comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Project,
    Computer,
    Hexcomb,
}

/// A tool that can be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub program: PathBuf,
    pub version: String,
    pub whose: Whose,
    /// What it should find in its environment.
    pub settings: Vec<(String, String)>,
    /// Words to start it with, besides those that it always needs.
    pub args: Vec<String>,
    /// What it is told in its first message.
    pub options: Value,
}

/// Looks for a tool for a folder. `main` is the project's own folder, which may have what an agent's folder doesn't.
/// `ours` is the program that Hexcomb would download, and its version. The project's own is left out unless `own` is set.
///
/// `own` means that the user trusts this project. This never runs anything from it, and only reads which version is installed there.
pub fn find(tool: Tool, root: &Path, main: &Path, own: bool, ours: Option<(PathBuf, String)>) -> Option<Found> {
    let places = || [root, main].into_iter().filter(|_| own).flat_map(folders);
    let there = match tool {
        Tool::TypeScript => {
            let mut own = places().map(|d| d.join("node_modules/typescript"));
            own.find_map(|d| typescript(&d))
                .map(|p| (p, Whose::Project))
                .or_else(|| Some((on_the_computer("tsc").and_then(|p| typescript(&package_of(&p)?))?, Whose::Computer)))
        }
        Tool::Python => {
            let name = format!("ty{}", env::consts::EXE_SUFFIX);
            let mut own = places().flat_map(|d| environments(&d));
            own.find_map(|v| Some((v.join(BIN).join(&name), installed(&v)?)))
                .filter(|p| p.0.is_file())
                .map(|p| (p, Whose::Project))
                .or_else(|| version_of(on_the_computer("ty")?, &["--version"], "ty ").map(|p| (p, Whose::Computer)))
        }
        // Nobody installs this one in a project.
        Tool::Php => {
            on_the_computer("phpantom_lsp").and_then(|p| version_of(p, &["--version"], "phpantom_lsp ")).map(|p| (p, Whose::Computer))
        }
        Tool::Go => {
            // It asks Go about everything, so it is of no use alone.
            go()?;
            gopls().and_then(|p| version_of(p, &["version"], "golang.org/x/tools/gopls v")).map(|p| (p, Whose::Computer))
        }
        // It runs the project's Package.swift, so it is only for projects that the user said to trust.
        Tool::Swift => own.then(swift)?.map(|p| (p, Whose::Computer)),
        // A project can name programs that Cargo runs, and even its own Rust.
        Tool::Rust => {
            own.then(|| on_the_computer("cargo"))??;
            rust::analyzer().and_then(|p| version_of(p, &["--version"], "rust-analyzer ")).map(|p| (p, Whose::Computer))
        }
        // How a project is compiled comes from the project, and could ask for more than reading.
        Tool::Cpp => own.then(clangd)?.map(|p| (p, Whose::Computer)),
    };
    let ours = || ours.filter(|o| o.0.is_file()).map(|o| (o, Whose::Hexcomb));
    let ((program, version), whose) = there.or_else(ours)?;
    // Without this, gopls only sends errors when it wants to.
    let options = if tool == Tool::Go { json!({ "pullDiagnostics": true }) } else { Value::Null };
    Some(Found { program, version, whose, settings: settings(tool, root, main), args: vec![], options })
}

const BIN: &str = if cfg!(windows) { "Scripts" } else { "bin" };

/// Python environments right in a folder.
fn environments(d: &Path) -> Vec<PathBuf> {
    [".venv", "venv"].map(|v| d.join(v)).into_iter().filter(|v| v.join("pyvenv.cfg").is_file()).collect()
}

fn settings(tool: Tool, root: &Path, main: &Path) -> Vec<(String, String)> {
    match tool {
        // Both are written in Go, which likes to take more memory than it needs. This makes them clean up in time.
        Tool::TypeScript | Tool::Go => {
            let all = of_this_computer().unwrap_or(8 << 30);
            let mut v = vec![("GOMEMLIMIT".to_string(), (all / 4).clamp(512 << 20, 3 << 30).to_string())];
            // gopls starts `go`, wherever we found that.
            if tool == Tool::Go && on_the_computer("go").is_none() {
                let path = env::var_os("PATH").unwrap_or_default();
                let own = go().and_then(|g| Some(g.program.parent()?.to_path_buf()));
                if let Ok(p) = env::join_paths(env::split_paths(&path).chain(own)) {
                    v.push(("PATH".into(), p.to_string_lossy().into_owned()))
                }
            }
            v
        }
        // An agent's folder rarely has an environment of its own.
        // It looks for one only right in the folder it is started in, and not in a part of the project.
        Tool::Python if env::var_os("VIRTUAL_ENV").is_none() && environments(root).is_empty() => {
            let all: Vec<PathBuf> = [root, main].into_iter().flat_map(folders).flat_map(|d| environments(&d)).collect();
            all.first().map(|v| ("VIRTUAL_ENV".into(), v.to_string_lossy().into_owned())).into_iter().collect()
        }
        Tool::Python | Tool::Php | Tool::Swift | Tool::Rust | Tool::Cpp => vec![],
    }
}

/// The program of an installed TypeScript package. Only version 7 and newer can be asked in this way.
fn typescript(package: &Path) -> Option<(PathBuf, String)> {
    let v: serde_json::Value = serde_json::from_slice(&fs::read(package.join("package.json")).ok()?).ok()?;
    let version = v["version"].as_str()?.to_string();
    if version.split('.').next()?.parse::<u32>().ok()? < 7 {
        return None;
    }
    let os = match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        o => o,
    };
    let cpu = if env::consts::ARCH == "aarch64" { "arm64" } else { "x64" };
    // Some package managers only link to the real place, and the program is next to that one.
    let real = fs::canonicalize(package).ok()?;
    let name = format!("@typescript/typescript-{os}-{cpu}/lib/tsc{}", env::consts::EXE_SUFFIX);
    [real.parent()?.join(&name), real.join("node_modules").join(&name)].into_iter().find(|p| p.is_file()).map(|p| (p, version))
}
/// The package that a command such as `tsc` belongs to.
fn package_of(program: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(program).ok()?;
    let up = real.ancestors().find(|d| d.file_name().is_some_and(|n| n == "typescript") && d.join("package.json").is_file());
    // On Windows, the command is a script beside the packages.
    up.map(Path::to_path_buf).or_else(|| Some(program.parent()?.join("node_modules/typescript")))
}

/// The version of `ty` in a Python environment. Its installer leaves a folder such as `ty-1.5.0.dist-info`.
fn installed(environment: &Path) -> Option<String> {
    let libs = fs::read_dir(environment.join("lib")).into_iter().flatten().flatten().map(|d| d.path().join("site-packages"));
    let all = libs.chain([environment.join("Lib/site-packages")]).filter_map(|d| fs::read_dir(d).ok()).flatten().flatten();
    all.filter_map(|d| Some(d.file_name().to_str()?.strip_prefix("ty-")?.strip_suffix(".dist-info")?.to_string())).next()
}
/// What the user's own program says when it is started with these words.
fn said(program: &Path, args: &[&str]) -> Option<String> {
    // Not in the project, because some programs read settings where they are started.
    said_in(&env::temp_dir(), program, args, &[])
}
pub(crate) fn said_in(folder: &Path, program: &Path, args: &[&str], settings: &[(&str, &str)]) -> Option<String> {
    let mut c = Command::new(program);
    c.args(args).envs(settings.iter().copied()).current_dir(folder).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let o = c.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}
/// Asks the user's own program for its version.
fn version_of(program: PathBuf, args: &[&str], name: &str) -> Option<(PathBuf, String)> {
    let said = said(&program, args)?;
    // Something else could have the same short name.
    let version = said.strip_prefix(name)?.split_whitespace().next()?.to_string();
    version.starts_with(|c: char| c.is_ascii_digit()).then_some((program, version))
}

/// The Go of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Go {
    pub program: PathBuf,
    /// Such as 1 and 27.
    pub version: (u32, u32),
}
/// Looks for Go once. It is asked for its version, which takes a moment, so the first call belongs into the background.
pub fn go() -> Option<&'static Go> {
    static GO: OnceLock<Option<Go>> = OnceLock::new();
    GO.get_or_init(|| {
        let usual = if cfg!(windows) { r"C:\Program Files\Go\bin\go.exe" } else { "/usr/local/go/bin/go" };
        let program = on_the_computer("go").or_else(|| Some(PathBuf::from(usual)).filter(|p| p.is_file()))?;
        let version = go_version(&said(&program, &["version"])?)?;
        Some(Go { program, version })
    })
    .as_ref()
}
/// Reads `go version go1.27.5 linux/amd64`.
fn go_version(said: &str) -> Option<(u32, u32)> {
    let mut n = said.strip_prefix("go version go")?.split(|c: char| !c.is_ascii_digit()).map(|n| n.parse().ok());
    Some((n.next()??, n.next()??))
}
/// The user's own gopls. `go install` puts it into a folder that isn't always in the PATH.
fn gopls() -> Option<PathBuf> {
    let name = format!("gopls{}", env::consts::EXE_SUFFIX);
    let bin = |v: &str| env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let places = [bin("GOBIN"), bin("GOPATH").map(|p| p.join("bin")), bin(home).map(|p| p.join("go/bin"))];
    on_the_computer("gopls").or_else(|| places.into_iter().flatten().map(|p| p.join(&name)).find(|p| p.is_file()))
}
/// The user's own clangd. Systems put their own name before its version: `Apple clangd version 21.0.0`.
fn clangd() -> Option<(PathBuf, String)> {
    let program = if cfg!(target_os = "macos") { from_apple("clangd")? } else { on_the_computer("clangd")? };
    let said = said(&program, &["--version"])?;
    let version = said.split_once("clangd version ")?.1.split(|c: char| c.is_whitespace() || c == '-').next()?.to_string();
    Some((program, version))
}
/// A program of Apple's developer tools. Without these, a program of that name is there too, but only asks to install them.
fn from_apple(name: &str) -> Option<PathBuf> {
    said(Path::new("/usr/bin/xcode-select"), &["-p"])?;
    Some(PathBuf::from(said(Path::new("/usr/bin/xcrun"), &["-f", name])?.trim())).filter(|p| p.is_file())
}
/// Swift's tool, which comes with Swift, and the version of Swift.
fn swift() -> Option<(PathBuf, String)> {
    let (program, said) = if cfg!(target_os = "macos") {
        (from_apple("sourcekit-lsp")?, said(Path::new("/usr/bin/xcrun"), &["swift", "--version"])?)
    } else {
        (on_the_computer("sourcekit-lsp")?, said(&on_the_computer("swift")?, &["--version"])?)
    };
    let version = said.split_once("Swift version ")?.1.split_whitespace().next()?.to_string();
    program.is_file().then_some((program, version))
}

/// Whether a file is part of something that the tool understands. It would call most of the others wrong.
pub fn is_covered(tool: Tool, root: &Path, path: &str) -> bool {
    let file = root.join(path);
    let above = || file.ancestors().skip(1).take_while(|d| d.starts_with(root));
    tool.needs().is_none_or(|n| above().any(|d| d.join(n).is_file()))
}

/// A program that can be started by its name.
pub fn on_the_computer(name: &str) -> Option<PathBuf> {
    let ends: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ""] } else { &[""] };
    env::split_paths(&env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .flat_map(|d| ends.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// Whether the packages that a file needs aren't installed where the tool looks for them. Then most of what it calls an error
/// isn't one. That is usual in an agent's folder.
pub fn without_packages(tool: Tool, root: &Path, main: &Path, path: &str) -> bool {
    match tool {
        Tool::TypeScript => {
            let file = root.join(path);
            let Some(own) = file.ancestors().skip(1).take_while(|d| d.starts_with(root)).find(|d| d.join("package.json").is_file()) else {
                return false;
            };
            let v: serde_json::Value =
                fs::read(own.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let needs = ["dependencies", "devDependencies"].iter().any(|k| v[k].as_object().is_some_and(|o| !o.is_empty()));
            needs && !own.ancestors().any(|d| d.join("node_modules").is_dir())
        }
        Tool::Php => {
            let file = root.join(path);
            let own = file.ancestors().skip(1).take_while(|d| d.starts_with(root)).find(|d| d.join("composer.json").is_file());
            let Some(own) = own else { return false };
            let v: serde_json::Value =
                fs::read(own.join("composer.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            // PHP itself and its extensions aren't packages. Only those have a slash in their name.
            let needs = ["require", "require-dev"].iter().filter_map(|k| v[k].as_object()).flatten().any(|(n, _)| n.contains('/'));
            needs && !own.join("vendor/composer").is_dir()
        }
        // Go says so itself, and Swift gets them.
        Tool::Go | Tool::Swift | Tool::Rust | Tool::Cpp => false,
        Tool::Python => {
            let set = |k: &str| env::var_os(k).is_some_and(|v| !v.is_empty());
            !set("VIRTUAL_ENV") && !set("CONDA_PREFIX") && [root, main].into_iter().flat_map(folders).all(|d| environments(&d).is_empty())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl Folder {
        fn new(name: &str) -> Folder {
            let d = env::temp_dir().join(format!("hexcomb-find-{name}-{}", std::process::id()));
            fs::create_dir_all(&d).unwrap();
            Folder(fs::canonicalize(d).unwrap())
        }
        fn put(&self, p: &str, t: &str) -> PathBuf {
            let f = self.0.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(&f, t).unwrap();
            f
        }
    }
    fn tsc() -> String {
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else if cfg!(windows) {
            "win32"
        } else {
            env::consts::OS
        };
        let cpu = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
        format!("@typescript/typescript-{os}-{cpu}/lib/tsc{}", env::consts::EXE_SUFFIX)
    }

    #[test]
    fn the_projects_own_tool_comes_first() {
        let d = Folder::new("own");
        let old = d.put("node_modules/typescript/package.json", r#"{"version": "5.9.3"}"#);
        let ours = d.put("ours/tsc", "");
        let find = |root: &Path| find(Tool::TypeScript, root, &d.0, true, Some((ours.clone(), "7.1.2".into())));
        let f = find(&d.0).unwrap();
        assert!(f.whose != Whose::Project, "version 5 can't be asked");
        assert!(f.settings.iter().any(|s| s.0 == "GOMEMLIMIT"));
        fs::write(old, r#"{"version": "7.2.0"}"#).unwrap();
        assert!(find(&d.0).unwrap().whose != Whose::Project, "the program itself is missing");
        let own = d.put(&format!("node_modules/{}", tsc()), "");
        for root in [&d.0, &d.0.join("agents/one")] {
            let f = find(root).unwrap();
            assert_eq!((f.whose, f.version.as_str(), &f.program), (Whose::Project, "7.2.0", &own), "also for an agent's folder");
        }
        let f = super::find(Tool::TypeScript, &d.0, &d.0, false, None);
        assert!(f.is_none_or(|f| f.whose == Whose::Computer), "not in a folder that nobody said to trust");
        // One level down, where the web part of a project often is.
        let e = Folder::new("web");
        e.put("web/node_modules/typescript/package.json", r#"{"version": "7.0.1"}"#);
        e.put(&format!("web/node_modules/{}", tsc()), "");
        assert_eq!(super::find(Tool::TypeScript, &e.0, &e.0, true, None).unwrap().version, "7.0.1");
    }

    #[test]
    fn the_projects_ty_is_found_without_running_it() {
        let d = Folder::new("ty");
        d.put(".venv/pyvenv.cfg", "");
        // If anyone ran this, there would be no version.
        let program = d.put(&format!(".venv/{BIN}/ty{}", env::consts::EXE_SUFFIX), "not a program");
        assert!(find(Tool::Python, &d.0, &d.0, true, None).is_none_or(|f| f.whose != Whose::Project));
        let lib = if cfg!(windows) { "Lib/site-packages" } else { "lib/python3.15/site-packages" };
        d.put(&format!(".venv/{lib}/ty-1.4.2.dist-info/METADATA"), "");
        let f = find(Tool::Python, &d.0, &d.0, true, None).unwrap();
        assert_eq!((f.program, f.version.as_str(), f.whose), (program, "1.4.2", Whose::Project));
    }

    #[test]
    fn go_and_swift_need_a_file_that_says_what_belongs_together() {
        assert_eq!(go_version("go version go1.27.5 darwin/arm64\n"), Some((1, 27)));
        assert_eq!(go_version("go version go1.28rc1 linux/amd64"), Some((1, 28)));
        assert_eq!(go_version("a game called go"), None);
        let d = Folder::new("covered");
        d.put("api/go.mod", "module x");
        d.put("Package.swift", "");
        let covered = |t: Tool, p: &str| is_covered(t, &d.0, p);
        assert!(covered(Tool::Go, "api/cmd/a.go") && !covered(Tool::Go, "a.go") && !covered(Tool::Go, "web/a.go"));
        assert!(covered(Tool::Swift, "Sources/A/a.swift") && covered(Tool::Python, "a.py"));
        assert!(!is_covered(Tool::Swift, &d.0.join("api"), "a.swift"), "only what is in the project counts");
        assert!(find(Tool::Swift, &d.0, &d.0, false, None).is_none(), "nobody said to trust this folder");
    }

    #[test]
    fn missing_packages_are_noticed() {
        let d = Folder::new("packages");
        d.put("web/package.json", r#"{"dependencies": {"react": "1"}}"#);
        d.put("lib/package.json", r#"{"name": "lib"}"#);
        let missing = |p: &str| without_packages(Tool::TypeScript, &d.0, &d.0, p);
        assert!(missing("web/src/a.tsx") && !missing("lib/a.ts") && !missing("a.ts"));
        d.put("web/node_modules/x", "");
        assert!(!missing("web/src/a.tsx"));
        let php = |p: &str| without_packages(Tool::Php, &d.0, &d.0, p);
        d.put("shop/composer.json", r#"{"require": {"php": "^8.2", "ext-json": "*"}}"#);
        assert!(!php("shop/a.php"), "this needs nothing but PHP");
        d.put("shop/composer.json", r#"{"require": {"laravel/framework": "^12"}}"#);
        assert!(php("shop/src/a.php") && !php("a.php"));
        d.put("shop/vendor/composer/installed.json", "{}");
        assert!(!php("shop/src/a.php"));
        if env::var_os("VIRTUAL_ENV").is_none() && env::var_os("CONDA_PREFIX").is_none() {
            assert!(without_packages(Tool::Python, &d.0, &d.0, "a.py"));
            d.put(".venv/pyvenv.cfg", "");
            assert!(!without_packages(Tool::Python, &d.0, &d.0, "a.py"));
        }
    }

    #[test]
    fn an_agents_folder_uses_the_projects_environment() {
        if env::var_os("VIRTUAL_ENV").is_some() {
            return;
        }
        let d = Folder::new("venv");
        d.put("main/.venv/pyvenv.cfg", "");
        d.put("agent/a.py", "");
        let (main, agent) = (d.0.join("main"), d.0.join("agent"));
        assert_eq!(settings(Tool::Python, &main, &main), []);
        let v = main.join(".venv").to_string_lossy().into_owned();
        assert_eq!(settings(Tool::Python, &agent, &main), [("VIRTUAL_ENV".to_string(), v)]);
        d.put("mono/backend/.venv/pyvenv.cfg", "");
        let mono = d.0.join("mono");
        let v = mono.join("backend/.venv").to_string_lossy().into_owned();
        assert_eq!(settings(Tool::Python, &mono, &mono), [("VIRTUAL_ENV".to_string(), v)], "also in a part of the project");
    }
}
