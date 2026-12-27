# What happens, step by step

*One of the pages about the [architecture](README.md). Each diagram follows one thing from its beginning to its end.*

1. [Starting, until the first screen](#starting-until-the-first-screen)
2. [A key press, until it is drawn](#a-key-press-until-it-is-drawn)
3. [Reviewing a change, and handing over comments](#reviewing-a-change-and-handing-over-comments)
4. [An agent's edit, until it shows](#an-agents-edit-until-it-shows)
5. [A language's tool, from the offer to an answer](#a-languages-tool-from-the-offer-to-an-answer)
6. [Installing](#installing)
7. [Removing](#removing)

## Starting, until the first screen

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    participant M as main
    participant R as run (tui)
    participant A as App
    participant L as Runner, 10 lanes
    participant T as Terminal
    M->>M: read the options
    M->>R: run(folder, Start)
    R->>R: Repo::open
    R->>T: full screen, which<br/>keys can you tell apart?
    R->>R: own_keys: keys.json
    R->>A: App::new
    A->>A: read Notes, settings,<br/>agents, the top folder
    A->>A: queue Files, History,<br/>Ignored, Pulse
    opt not trusted
        A->>A: open the dialog<br/>"Trust …?"
    end
    R->>A: find_hosts: queue Hosts
    R->>L: Runner::new
    R->>R: start the<br/>input thread
    R->>L: submit all jobs
    R->>T: draw the first picture
    L-->>R: Event::History, the<br/>newest 400 commits
    R->>A: take
    R->>T: draw
    L-->>R: Files, Status, Review,<br/>the whole History …
    R->>T: draw after each batch
```

`Repo::open` only reads, and runs nothing from the project. Everything before the first picture reads a few small files, so it doesn't depend on the size of the project. With `--review`, `App::start_with_review` opens the first change that nobody has looked at, as soon as `Event::Review` says what there is.

## A key press, until it is drawn

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    participant T as Terminal
    participant I as Input thread
    participant R as run (tui)
    participant A as App
    participant K as Keymap
    T->>I: the key's code
    I->>I: translate:<br/>a Press
    I->>R: Msg::Key
    R->>A: press(Press)
    alt a dialog
        A->>A: dialog_key
    else another mode
        A->>A: menu_key,<br/>pick_key …
    else Mode::Work
        A->>K: find(scope, Press)
        K-->>A: Cmd, or nothing
        A->>A: why_not(Cmd):<br/>can it be used now?
        A->>A: run(Cmd), or<br/>type the letter
    end
    A->>A: change the state,<br/>queue jobs, effects
    R->>R: effects: clipboard
    Note over R,A: first all that waits,<br/>up to 500 messages
    R->>R: submit the queued jobs
    R->>A: draw(App): cells
    R->>T: only the cells that changed
```

A click goes the same way as `Msg::Mouse`. `Pointer` knows from the last drawing what sits under it, and `App` then does what the key for it would do. If something else came before a click, the screen is drawn in between, because a click means what the user saw.

## Reviewing a change, and handing over comments

With the plugin for Claude, in its desktop app:

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    actor U as You
    participant C as Claude
    participant P as Plugin
    participant H as hexcomb --review
    participant N as Notes file
    C->>P: turn.complete
    P->>P: --status:<br/>to_review, print
    P-->>U: "3 changes to review"
    U->>P: Review in Hexcomb
    P->>H: opens it in the<br/>app's terminal panel
    H-->>U: the first change that needs a look
    U->>H: Space
    H->>N: mark: its Print
    U->>H: C, and a comment
    H->>N: comment
    loop every 2 seconds
        P->>N: a newer time?
    end
    P->>P: --status:<br/>comments, text
    P-->>U: "1 comment"
    U->>P: Send to Claude
    P->>C: comments, as a prompt
    P->>N: hexcomb --sent 1
    H->>N: look_again
    H-->>U: the comment says "✓ sent"
```

- **In a terminal,** Hexcomb takes the place of Claude Code until it quits. The plugin then puts the comments into the prompt, and `--sent` follows when you submit it.
- **With Codex,** the plugin has no code of its own. Codex hands every event to `hexcomb --hook`, and `beside::hear` answers. When Codex stops, the answer says what there is to review. When your prompt contains `$hexcomb`, the answer brings the comments, and they count as sent.
- **With any other agent,** *Copy Comments for an Agent* puts the same text on the clipboard.

## An agent's edit, until it shows

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    participant G as Agent
    participant D as Disk
    participant A as App
    participant P as Lane 2, Pulse
    participant C as Lane 1, Compare
    G->>D: changes a file
    Note over D,A: within 3 seconds:<br/>App::tick
    A->>D: check_files: is an<br/>open file newer?
    A->>D: notes.look_again
    A->>P: Job::Pulse
    P->>P: refs and HEAD<br/>as before?
    opt a new commit or branch
        P-->>A: Event::Moved:<br/>read the history again
    end
    P->>P: git status
    P-->>A: Event::Status
    P->>P: git status and diff in<br/>each worktree, new Prints
    P-->>A: Event::Review
    A->>A: count what<br/>needs a look
    opt this file is open
        A->>C: Job::Compare
        C-->>A: Event::Compared, Painted
        A->>A: keep the line,<br/>place the comments
    end
    P-->>A: Event::Pulsed
    A->>A: when to look next
```

`Bench::known` keeps the fingerprints of files that haven't changed, so a look costs little when little has changed. A look never writes anything, not even Git's index, because an agent's Git may need it at that moment. The Review window's part is left out while nobody can see it. An open file with changes that aren't saved is never replaced. It says "Changed on disk", and saving asks which version to keep.

## A language's tool, from the offer to an answer

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    actor U as You
    participant A as App
    participant L as Lane 7, downloads
    participant T as Lane 8, Toolbox
    participant S as The tool
    Note over A,L: Event::Files: tools that<br/>the project could use
    A->>T: Order::Seek
    T-->>A: Event::Sought:<br/>is it here, how large?
    A-->>U: the offer in the corner
    U->>A: yes: Ctrl+N, L, Enter
    A->>A: Notes::set_tool
    opt not on this computer
        A->>L: Order::Get
        L->>L: Makers::fetch,<br/>checksum
        L-->>A: Event::Got
    end
    U->>A: opens a file for it
    A->>T: Order::Start
    T->>S: start, initialize
    T-->>A: Event::Started
    A->>T: Order::Check, with the text
    T->>T: Watch::look: what<br/>changed on the disk?
    T->>S: changed, show, problems
    S-->>T: all that is wrong
    T->>T: judge: what is<br/>worth showing?
    T-->>A: Event::Checked
    A-->>U: marks, "✗ 2 errors"
```

After that, `mind_tools` asks again when the text has changed, and `tools_tick` with each look for changes. Definitions and usages go through lane 6. They ask the tool if it runs for this folder, and fall back to names if it has no answer in time: a second for a definition, five for usages.

## Installing

One command, the same for a first installation and for an update. This is macOS and Linux. On Windows, `install.ps1` does the same steps with PowerShell's own means.

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    actor U as You
    participant S as install.sh
    participant G as GitHub releases
    participant F as ~/.local/bin
    participant H as hexcomb
    U->>S: curl …/hexcomb | sh
    S->>S: which system,<br/>which processor?
    S->>F: hexcomb --version, before
    S->>G: hexcomb-(target).tar.gz
    S->>G: its .sha256
    S->>S: compare it,<br/>unpack one file
    S->>F: copy: .hexcomb-new-(pid)
    S->>H: does --version run?
    S->>F: rename it to hexcomb
    S->>F: hxc, a link, if it is free
    opt if needed
        S->>S: add it to the PATH,<br/>in the shell's settings
    end
    S-->>U: how to start it
    opt in a terminal
        S->>H: --offer
        H-->>U: Add Hexcomb to Claude or Codex? y or n
    end
```

- Everything runs from the last line of the script, so a download that stops halfway does nothing.
- The new program replaces the old one in one step. A copy that is running keeps working.
- With bash, two settings files can get the line: `.bashrc`, and the one for login shells.
- **On Windows,** the folder is `%LOCALAPPDATA%\Programs\Hexcomb`, `hxc.exe` is a second name for the same file, and the PATH is changed in the user's part of the registry. A program that runs can't be replaced there, so it is moved aside first, as `hexcomb.old-(id)`.

## Removing

```mermaid
%%{init: {"sequence": {"actorMargin": 18, "width": 118, "messageMargin": 32, "boxMargin": 6}}}%%
sequenceDiagram
    actor U as You
    participant S as install.sh --uninstall
    participant H as hexcomb
    participant F as Files
    U->>S: the same command with --uninstall
    S->>F: remove the link hxc, if it is ours
    S->>H: --disconnect
    H->>H: claude plugin uninstall, codex plugin remove
    S->>F: remove hexcomb
    S->>F: take our line out of the shell's files
    S->>F: remove grammars and tools from Hexcomb's folder
    S-->>U: marks and comments are still in …
```

The line in the shell's file is removed only if it is exactly the one that was added. It stays if other programs are in the same folder. [Data on disk](data.md) lists what stays.
