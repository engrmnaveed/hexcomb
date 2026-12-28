# Data on disk

*One of the pages about the [architecture](README.md). It answers one question: which files does Hexcomb write, where, and what removes them?*

Hexcomb keeps its own files in one folder, outside every project. It writes into a project only what you save, roll back or let Git do.

## Hexcomb's own folder

| System | Where it is |
|---|---|
| macOS | `~/Library/Application Support/Hexcomb` |
| Linux | `$XDG_STATE_HOME/hexcomb`, or `~/.local/state/hexcomb` |
| Windows | `%LOCALAPPDATA%\Hexcomb` |
| Any, for tests | `$HEXCOMB_STATE_DIR` |

`state_folder` in `hexcomb-review` decides that. If there is no such place, Hexcomb still runs, but marks and comments can't be kept.

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 14, "rankSpacing": 80, "subGraphTitleMargin": {"top": 4, "bottom": 12}}}}%%
flowchart LR
    notesw["<b>Notes</b><br/>hexcomb-review"]
    agentsw["<b>agents</b><br/>hexcomb-review"]
    appw["<b>App</b><br/>hexcomb-app"]
    fetchw["<b>fetch</b><br/>hexcomb-app"]
    subgraph folder["Hexcomb's own folder"]
        notes["(project).json"]
        damaged["(project).damaged.json"]
        agents["agents/(session).json"]
        settings["settings.json"]
        rolled["rolled-back/(date)/"]
        gone["deleted/(date)/<br/>replaced/(date)/<br/>moving/"]
        builds["tools/builds/(folder)/"]
        grammars["grammars/"]
        tools["tools/(name)-(version)/"]
    end
    stays["stays until you delete it"]
    expires["goes when it is out of date"]
    month["goes after a month without use"]
    days["goes after 30 days"]
    newer["goes with a newer version,<br/>or with Hexcomb"]

    notesw --> notes & damaged
    agentsw --> agents
    appw --> settings & rolled & gone & builds
    fetchw --> grammars & tools
    notes & damaged & settings & rolled --> stays
    agents --> expires
    builds --> month
    gone --> days
    grammars & tools --> newer

    classDef store fill:#dde2ea,stroke:#5f6570,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class notes,damaged,agents,settings,rolled,gone,builds,grammars,tools store
    class folder group
```

| File | What is in it | Format |
|---|---|---|
| `(project).json` | One for each repository, shared by all of its worktrees: whether it is trusted, which changes are reviewed and since when, comments, a commit message that isn't used yet, and which languages' tools are wanted. The name is a fingerprint of the path of its `.git` folder | JSON, readable only by you on macOS and Linux |
| `(project).damaged.json` | The file from before, if it made no sense. Hexcomb says so when it opens the project, and puts it aside with the next change. A second one is called `damaged-2` | As it was |
| `notes.lock` | Nothing. Whoever changes a `(project).json` holds it meanwhile | Empty |
| `agents/(session).json` | What one session of an agent does: worktree, name, state, why it waits, since when, and until when that is believed. The name is a fingerprint of the folder and the session | JSON |
| `settings.json` | The same for all projects: the sizes of the windows, whether the mouse and automatic downloads are on, and which programs you were asked about | JSON |
| `rolled-back/(date)/` | Copies of files before they are rolled back, or before a conflict's result replaces what someone wrote by hand. They have the same paths as in the project | Copies |
| `deleted/(date)/` | What was deleted in the Project window, moved here as it was. The start of Hexcomb removes what is older than 30 days | As it was |
| `moving/(pid)-(number).json` | What is on its way to or from `deleted` on another disk. It goes when that is done. If the disk is gone, it waits for up to a year, and is then called `.told` | Written under another name first, and locked while its program runs |
| `replaced/(date)/` | Copies of files before text in them was replaced all over the project. They go after 30 days as well | Copies |
| `grammars/1/` | The programs for packs of grammars (`kotlin`, `scala`, `csharp`, `ruby`, `dart`, `queries`). The number is that of the way they talk. When a new one comes, the older folder goes | Programs |
| `grammars/reader-2` | The program for databases and spreadsheets, with a number of its own. Up to 0.8.6 it was in `grammars/1/`. The first start of a newer Hexcomb moves it, and removes older ones | Program |
| `tools/(name)-(version)/` | A language's tool, as its makers publish it | Programs |
| `tools/sources/rust-(version)/` | The source code of the Rust language, if it isn't installed | Text |
| `tools/builds/(folder)/` | What a tool would otherwise write into the project: Swift's build, a `Cargo.lock`, a copy of `compile_commands.json`. `used` notes the last use | Whatever the tool writes |

## Your own settings

| File | Where it is | Who writes it |
|---|---|---|
| `keys.json` | `~/.config/hexcomb/` (or `$XDG_CONFIG_HOME/hexcomb/`), on Windows `%APPDATA%\hexcomb\` | Only you. Hexcomb reads it at the start. [Interface](../interface.md) shows the format |

## In a project

| What | When | How |
|---|---|---|
| A file you edited, or one in which text is replaced | You save it, or replace something in the project | Written beside it as `.hexcomb-(pid)-(number)`, and then the two change places in one step, so it is there completely or not at all. If the file has changed since it was opened, saving asks first. That also counts for what somebody writes during the saving, except for the last moment on Windows |
| Files and folders | You create, rename, move or delete them in the Project window | Renamed in one step that fails if something has that name already. If Hexcomb's own folder is on another disk, what you delete first moves into a box beside it, `.hexcomb-(pid)-(number)`, which Git ignores. There it is copied, and only what is in the copy is removed. A note in Hexcomb's folder `moving` says what is on its way. If Hexcomb ends in the middle, the next start finishes it or puts it back, and says so |
| Files that Git changes | You start an action: tick, commit, switch, merge, roll back | Your own Git |
| Objects in `.git` | You tick single changes of a file, or save the result of a merge | `git hash-object -w` |

## What the installer writes

| What | macOS and Linux | Windows | Removed by |
|---|---|---|---|
| The program | `~/.local/bin/hexcomb` | `%LOCALAPPDATA%\Programs\Hexcomb\hexcomb.exe` | Removing Hexcomb |
| The short name | `hxc`, a link beside it | `hxc.exe`, a second name for the same file | Removing Hexcomb, if it is ours |
| The PATH | One line in the settings of your shell, marked `# Added by the Hexcomb installer` | An entry in your user's `Path` | Removing Hexcomb, if nothing else is in the folder |

**The plugins** are added and removed by Claude's and Codex's own commands, which keep them in their own folders.

## What stays after Hexcomb is removed

Removing takes away the program, the line in the shell's settings, the plugins, `grammars` and `tools`. It leaves your work: marks, comments, settings, copies of files you rolled back, and `keys.json`. It says where they are. To remove the rest too, delete Hexcomb's own folder.

With the plugins, the address they came from leaves the lists of Claude and Codex as well. It stays if another plugin of yours comes from there, because Claude would remove that one too.

## Two windows at the same time

- Every change to `(project).json` waits for its turn (`notes.lock`), reads the file again, changes one thing and writes it completely or not at all. If the file can't be read, it isn't written either. Other windows notice the new time of the file within 3 seconds.
- `settings.json` is written whole by the window that changed something last. `hexcomb --offer` changes only its own part of it.
- Two windows can fetch the same grammar at once. Each downloads into a file of its own, and the first one to finish wins.
