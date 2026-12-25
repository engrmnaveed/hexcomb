//! Notices what changed on the disk. Agents change files all the time, and tools don't look by themselves.
use crate::{Tool, client::Change};
use hexcomb_text::Language;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant, SystemTime},
};

type Stamp = (Option<SystemTime>, u64);

/// What a folder looked like the last time.
pub struct Watch {
    root: PathBuf,
    tool: Tool,
    files: HashMap<String, Stamp>,
    /// Where installed packages are. They aren't part of the project, but a tool reads them.
    packages: Vec<Stamp>,
    next: Instant,
}

impl Watch {
    pub fn new(tool: Tool, root: &Path, stop: &AtomicBool) -> Watch {
        let mut w = Watch { root: root.to_path_buf(), tool, files: HashMap::new(), packages: vec![], next: Instant::now() };
        w.look(stop);
        w
    }
    /// The files that changed since the last look, and whether other packages are installed now. A tool has to start again then.
    /// Looks at most once a second, and less often in very large projects.
    pub fn look(&mut self, stop: &AtomicBool) -> (Vec<(String, Change)>, bool) {
        if Instant::now() < self.next {
            return (vec![], false);
        }
        let started = Instant::now();
        let mut now = HashMap::new();
        for p in hexcomb_search::files(&self.root, stop).iter().filter(|p| self.matters(p)) {
            now.insert(p.to_string(), stamp(&self.root.join(p)));
        }
        if stop.load(Relaxed) {
            return (vec![], false);
        }
        let mut out: Vec<(String, Change)> = vec![];
        for (p, s) in &now {
            match self.files.get(p) {
                None => out.push((p.clone(), Change::Created)),
                Some(old) if old != s => out.push((p.clone(), Change::Changed)),
                _ => {}
            }
        }
        out.extend(self.files.keys().filter(|p| !now.contains_key(*p)).map(|p| (p.clone(), Change::Deleted)));
        out.sort_by(|a, b| a.0.cmp(&b.0));
        let packages: Vec<Stamp> = self.places().iter().map(|p| stamp(p)).collect();
        let other = packages != self.packages;
        (self.files, self.packages) = (now, packages);
        self.next = Instant::now() + Duration::from_secs(1).max(started.elapsed() * 20);
        (out, other)
    }
    fn matters(&self, p: &str) -> bool {
        // Settings such as tsconfig.json and pyproject.toml change what a tool says.
        let settings: &[&str] = match self.tool {
            Tool::TypeScript => &[".json"],
            Tool::Python => &[".toml"],
            Tool::Php => &["composer.json"],
            Tool::Go => &["go.mod", "go.sum", "go.work"],
            Tool::Swift => &["Package.resolved"],
            Tool::Rust => &["Cargo.toml", "Cargo.lock"],
            Tool::Cpp => &[],
        };
        Language::of(p).and_then(Tool::of) == Some(self.tool) || settings.iter().any(|s| p.ends_with(s))
    }
    /// Files and folders that change when packages are installed.
    fn places(&self) -> Vec<PathBuf> {
        // After a new build, files may be compiled in another way.
        let mut out = if self.tool == Tool::Cpp { crate::build_lists(&self.root) } else { vec![] };
        for d in folders(&self.root) {
            match self.tool {
                Tool::TypeScript => {
                    let m = d.join("node_modules");
                    // npm, pnpm and Yarn each keep a list there.
                    out.extend([".package-lock.json", ".modules.yaml", ".yarn-integrity"].map(|f| m.join(f)));
                    out.push(m)
                }
                Tool::Php => out.push(d.join("vendor/composer/installed.json")),
                // They get packages by themselves.
                Tool::Go | Tool::Swift | Tool::Rust | Tool::Cpp => {}
                Tool::Python => {
                    for v in [".venv", "venv"].map(|v| d.join(v)) {
                        let lib = fs::read_dir(v.join("lib")).into_iter().flatten().flatten().map(|e| e.path().join("site-packages"));
                        out.extend(lib);
                        out.extend([v.join("Lib/site-packages"), v.join("pyvenv.cfg")])
                    }
                }
            }
        }
        out
    }
}

/// A project's folder and those directly in it, where its parts usually are.
pub(crate) fn folders(root: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_name() != "node_modules")
        .map(|e| e.path())
        .take(100)
        .collect();
    all.sort();
    all.insert(0, root.to_path_buf());
    all
}

fn stamp(p: &Path) -> Stamp {
    fs::metadata(p).map_or((None, 0), |m| (m.modified().ok(), if m.is_dir() { 0 } else { m.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_what_agents_do() {
        let d = std::env::temp_dir().join(format!("hexcomb-watch-{}", std::process::id()));
        fs::create_dir_all(d.join("web/node_modules")).unwrap();
        let put = |p: &str, t: &str| fs::write(d.join(p), t).unwrap();
        ["a.ts", "b.ts", "c.py", "tsconfig.json"].iter().for_each(|p| put(p, "x"));
        let no = AtomicBool::new(false);
        let mut w = Watch::new(Tool::TypeScript, &d, &no);
        put("a.ts", "longer");
        assert_eq!(w.look(&no), (vec![], false), "not again within a second");
        put("n.tsx", "");
        put("c.py", "not for this tool");
        fs::remove_file(d.join("b.ts")).unwrap();
        w.next = Instant::now();
        let all = [("a.ts", Change::Changed), ("b.ts", Change::Deleted), ("n.tsx", Change::Created)];
        assert_eq!(w.look(&no), (all.map(|(p, c)| (p.to_string(), c)).to_vec(), false));
        w.next = Instant::now();
        assert_eq!(w.look(&no), (vec![], false));
        put("web/node_modules/.package-lock.json", "{}");
        w.next = Instant::now();
        assert!(w.look(&no).1, "packages were installed");
        fs::remove_dir_all(&d).unwrap();
    }
}
