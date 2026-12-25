//! Finds a tool that is already there: first the project's own, then the computer's, then the one Hexcomb downloaded.
use crate::{Tool, memory::of_this_computer, watch::folders};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
}

/// Looks for a tool for a folder. `main` is the project's own folder, which may have what an agent's folder doesn't.
/// `ours` is the program that Hexcomb would download, and its version. The project's own is left out unless `own` is set.
///
/// This never runs anything from the project. It only reads which version is installed there.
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
                .or_else(|| version_of(on_the_computer("ty"), "ty ").map(|p| (p, Whose::Computer)))
        }
        // Nobody installs this one in a project.
        Tool::Php => version_of(on_the_computer("phpantom_lsp"), "phpantom_lsp ").map(|p| (p, Whose::Computer)),
    };
    let ours = || ours.filter(|o| o.0.is_file()).map(|o| (o, Whose::Hexcomb));
    let ((program, version), whose) = there.or_else(ours)?;
    Some(Found { program, version, whose, settings: settings(tool, root, main) })
}

const BIN: &str = if cfg!(windows) { "Scripts" } else { "bin" };

/// Python environments right in a folder.
fn environments(d: &Path) -> Vec<PathBuf> {
    [".venv", "venv"].map(|v| d.join(v)).into_iter().filter(|v| v.join("pyvenv.cfg").is_file()).collect()
}

fn settings(tool: Tool, root: &Path, main: &Path) -> Vec<(String, String)> {
    match tool {
        // It is written in Go, which likes to take more memory than it needs. This makes it clean up in time.
        Tool::TypeScript => {
            let all = of_this_computer().unwrap_or(8 << 30);
            vec![("GOMEMLIMIT".into(), (all / 4).clamp(512 << 20, 3 << 30).to_string())]
        }
        // An agent's folder rarely has an environment of its own.
        // It looks for one only right in the folder it is started in, and not in a part of the project.
        Tool::Python if env::var_os("VIRTUAL_ENV").is_none() && environments(root).is_empty() => {
            let all: Vec<PathBuf> = [root, main].into_iter().flat_map(folders).flat_map(|d| environments(&d)).collect();
            all.first().map(|v| ("VIRTUAL_ENV".into(), v.to_string_lossy().into_owned())).into_iter().collect()
        }
        Tool::Python | Tool::Php => vec![],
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
/// Asks the user's own program for its version.
fn version_of(program: Option<PathBuf>, name: &str) -> Option<(PathBuf, String)> {
    let program = program?;
    let o = Command::new(&program).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    // Something else could have the same short name.
    let version = said.strip_prefix(name)?.split_whitespace().next()?.to_string();
    version.starts_with(|c: char| c.is_ascii_digit()).then_some((program, version))
}

fn on_the_computer(name: &str) -> Option<PathBuf> {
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
