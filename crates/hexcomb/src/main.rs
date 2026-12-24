//! The `hexcomb` command.
use std::path::{Path, PathBuf};

const HELP: &str = "Hexcomb: review, history and quick edits for people who work with coding agents

Usage: hexcomb [folder or file[:line]]

Without a name, Hexcomb opens the current folder.
Inside, press Ctrl+N to move around, then M for the menu. Ctrl+Q quits.

  -h, --help       Show this help
  -V, --version    Show the version";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => return println!("{HELP}"),
        Some("-V" | "--version") => return println!("hexcomb {}", env!("CARGO_PKG_VERSION")),
        Some(a) if a.starts_with('-') => fail(&format!("There is no option {a}. Try hexcomb --help")),
        _ => {}
    }
    if args.len() > 1 {
        fail("Hexcomb opens one project at a time. Try hexcomb --help")
    }
    let (path, line) = target(args.first().map_or(".", String::as_str));
    let Ok(path) = hexcomb_tui::real(&path) else { fail(&format!("There is nothing at {}", path.display())) };
    let (folder, file) = if path.is_dir() { (path, None) } else { (path.parent().unwrap_or(Path::new("/")).to_path_buf(), Some(path)) };
    // A file is opened by its place in the project, so its tab matches the project tree.
    let open = file.map(|f| {
        let root = hexcomb_tui::project(&folder);
        let name = f.strip_prefix(&root).map(Path::to_path_buf).unwrap_or(f).to_string_lossy().into_owned();
        (if cfg!(windows) { name.replace('\\', "/") } else { name }, line)
    });
    if let Err(e) = hexcomb_tui::run(&folder, open) {
        fail(&e)
    }
}

/// Splits `main.rs:12` into a file and a line, unless a file really has that name.
fn target(arg: &str) -> (PathBuf, Option<usize>) {
    if !Path::new(arg).exists()
        && let Some((p, l)) = arg.rsplit_once(':')
        && let Ok(l) = l.parse::<usize>()
    {
        return (p.into(), Some(l.saturating_sub(1)));
    }
    (arg.into(), None)
}

fn fail(e: &str) -> ! {
    eprintln!("{e}");
    std::process::exit(1)
}
