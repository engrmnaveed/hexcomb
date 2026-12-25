//! The `hexcomb` command.
use hexcomb_tui::{Start, beside};
use std::path::{Path, PathBuf};

const HELP: &str = "Hexcomb: review, history and quick edits for people who work with coding agents

Usage: hexcomb [folder or file[:line]]
       hexcomb --review [folder]

Without a name, Hexcomb opens the current folder.
Inside, press Ctrl+N to move around, then M for the menu. Ctrl+Q quits.

  -r, --review     Start with what changed in the folder
  -h, --help       Show this help
  -V, --version    Show the version

For other programs, such as a plugin for a coding agent:

  --status [folder]           What waits for review in the folder, and new comments for the agent, as JSON
  --sent <numbers> [folder]   The agent has these comments now. The numbers are those from --status, with commas
  --from <name>               With --review: the program that opens Hexcomb";

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let take = |args: &mut Vec<String>, names: &[&str]| -> bool {
        let at = args.iter().position(|a| names.contains(&a.as_str()));
        at.map(|i| args.remove(i)).is_some()
    };
    // A value belongs to the option before it.
    let value = |args: &mut Vec<String>, name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        if i + 1 >= args.len() {
            fail(&format!("{name} needs something after it. Try hexcomb --help"))
        }
        args.remove(i);
        Some(args.remove(i))
    };
    if take(&mut args, &["-h", "--help"]) {
        return println!("{HELP}");
    }
    if take(&mut args, &["-V", "--version"]) {
        return println!("hexcomb {}", env!("CARGO_PKG_VERSION"));
    }
    let (from, sent) = (value(&mut args, "--from"), value(&mut args, "--sent"));
    let (review, status) = (take(&mut args, &["-r", "--review"]), take(&mut args, &["--status"]));
    if let Some(a) = args.iter().find(|a| a.starts_with('-') && !Path::new(a).exists()) {
        fail(&format!("There is no option {a}. Try hexcomb --help"))
    }
    if args.len() > 1 {
        fail("Hexcomb opens one project at a time. Try hexcomb --help")
    }
    let (path, line) = target(args.first().map_or(".", String::as_str));
    let Ok(path) = hexcomb_tui::real(&path) else { fail(&format!("There is nothing at {}", path.display())) };
    let (folder, file) = if path.is_dir() { (path, None) } else { (path.parent().unwrap_or(Path::new("/")).to_path_buf(), Some(path)) };
    if status {
        match beside::status(&folder, hexcomb_tui::state_folder()).and_then(|s| serde_json::to_string(&s).map_err(|e| e.to_string())) {
            Ok(s) => return println!("{s}"),
            Err(e) => fail(&e),
        }
    }
    if let Some(ids) = sent {
        let Ok(ids) = ids.split(',').map(|n| n.trim().parse()).collect::<Result<Vec<u64>, _>>() else { fail("--sent needs numbers") };
        return beside::sent(&folder, hexcomb_tui::state_folder(), &ids).unwrap_or_else(|e| fail(&e));
    }
    // A file is opened by its place in the project, so its tab matches the project tree.
    let open = file.map(|f| {
        let root = hexcomb_tui::project(&folder);
        let name = f.strip_prefix(&root).map(Path::to_path_buf).unwrap_or(f).to_string_lossy().into_owned();
        Start::File(if cfg!(windows) { name.replace('\\', "/") } else { name }, line)
    });
    let start = if review { Start::Review(from) } else { open.unwrap_or(Start::Project) };
    if let Err(e) = hexcomb_tui::run(&folder, start) {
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
