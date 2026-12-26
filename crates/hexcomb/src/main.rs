//! The `hexcomb` command.
use hexcomb_tui::{Start, State, ask, beside, connect::Host};
use std::path::{Path, PathBuf};

const HELP: &str = "Hexcomb: review, history and quick edits for people who work with coding agents

Usage: hexcomb [folder or file[:line]]
       hexcomb --review [folder]

Without a name, Hexcomb opens the current folder.
Inside, press Ctrl+N to move around, then M for the menu. Ctrl+Q quits.

  -r, --review     Start with what changed in the folder
  -h, --help       Show this help
  -V, --version    Show the version

  --connect [claude|codex]    Use Hexcomb beside Claude and Codex: adds its plugin to them
  --disconnect [claude|codex] Take the plugin out again

For other programs, such as a plugin for a coding agent:

  --status [folder]           What waits for review in the folder, and new comments for the agent, as JSON
  --sent <numbers> [folder]   The agent has these comments now. The numbers are those from --status, with commas
  --hook                      Acts on an event that Codex or Claude Code hands to its hooks, from the standard input
  --agent <state> [folder]    What an agent does there now: working, waiting for the user, done, or gone
  --offer                     Asks once whether to add the plugin, if Claude or Codex is here. For the installer
  --from <name>               With --review, --agent or --hook: the name of the agent, for the user
  --session <id>              With --agent: which session, if there are several in one folder
  --why <text>                With --agent waiting: what for
  --for <minutes>             With --agent: for how long that is true if nothing else is said";

/// An event can hold a whole file that an agent has written.
const MOST_EVENT: u64 = 64 << 20;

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
    if take(&mut args, &["--offer"]) {
        return ask::offer(hexcomb_tui::state_folder().as_deref());
    }
    for (name, act) in [("--connect", ask::connect as fn(Option<Host>) -> bool), ("--disconnect", ask::disconnect)] {
        if take(&mut args, &[name]) {
            let only = args.first().map(|a| Host::parse(a).unwrap_or_else(|| fail(&format!("{name} knows claude and codex"))));
            std::process::exit(i32::from(!act(only)));
        }
    }
    if take(&mut args, &["-V", "--version"]) {
        return println!("hexcomb {}", env!("CARGO_PKG_VERSION"));
    }
    let (from, sent) = (value(&mut args, "--from"), value(&mut args, "--sent"));
    let (agent, session) = (value(&mut args, "--agent"), value(&mut args, "--session"));
    let (why, minutes) = (value(&mut args, "--why"), value(&mut args, "--for"));
    let (review, status) = (take(&mut args, &["-r", "--review"]), take(&mut args, &["--status"]));
    let hook = take(&mut args, &["--hook"]);
    if let Some(a) = args.iter().find(|a| a.starts_with('-') && !Path::new(a).exists()) {
        fail(&format!("There is no option {a}. Try hexcomb --help"))
    }
    if args.len() > 1 {
        fail("Hexcomb opens one project at a time. Try hexcomb --help")
    }
    if hook {
        // Whatever goes wrong here must not get in the agent's way, so it is said, but it isn't a failure.
        let mut event = String::new();
        let read = std::io::Read::read_to_string(&mut std::io::Read::take(std::io::stdin(), MOST_EVENT), &mut event);
        let who = from.as_deref().unwrap_or("An agent");
        return match read.map_err(|e| e.to_string()).and_then(|_| beside::hear(hexcomb_tui::state_folder(), who, &event)) {
            Ok(Some(answer)) => println!("{answer}"),
            Ok(None) => {}
            Err(e) => eprintln!("{e}"),
        };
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
    if let Some(state) = agent {
        let known = State::parse(&state);
        if known.is_none() && state != "gone" {
            fail("--agent needs one of working, waiting, done or gone")
        }
        let Ok(minutes) = minutes.map(|m| m.parse()).transpose() else { fail("--for needs a number of minutes") };
        let who = (from.as_deref().unwrap_or("An agent"), session.as_deref().unwrap_or(""));
        let said = beside::tell(&folder, hexcomb_tui::state_folder(), who, known, why.as_deref().unwrap_or(""), minutes);
        return said.unwrap_or_else(|e| fail(&e));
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
