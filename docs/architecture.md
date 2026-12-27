# Hexcomb architecture

*December 24, 2026. This describes what is built. Parts that are only planned say so. It serves the [product direction](product-direction.md) and the [interface design](interface.md).*

## The design in short

Hexcomb is one Rust core with a thin interface on top. The core holds all the behaviour: Git, diffs, search, review state, commands and keymaps. The terminal app only draws what the core gives it and passes keys and clicks back. That keeps the behaviour in one place, where it can be tested without a terminal.

```mermaid
flowchart TD
    TUI["hexcomb-tui<br/>terminal interface"] --> APP
    APP["hexcomb-app<br/>state, commands, keymaps, background jobs"]
    APP --> REVIEW["hexcomb-review<br/>reviewed marks, comments"]
    APP --> GIT["hexcomb-git<br/>history, branches, worktrees"]
    APP --> SEARCH["hexcomb-search<br/>file names, file contents"]
    APP --> TEXT["hexcomb-text<br/>editing, syntax colours"]
    APP --> CODE["hexcomb-code<br/>definitions, usages, outlines, syntax errors"]
    APP --> TOOLS["hexcomb-tools<br/>the languages' own tools"]
    APP --> TABLES["hexcomb-tables<br/>questions about databases and spreadsheets"]
    APP -. pipes .-> READER["hexcomb-reader<br/>a program of its own"]
    READER --> TABLES
    TOOLS --> SEARCH
    TOOLS --> TEXT
    CODE --> SEARCH
    CODE --> TEXT
    REVIEW --> DIFF["hexcomb-diff<br/>line and word changes"]
    DIFF --> TEXT
```

**The one rule that protects this:** nothing below the interface may depend on a terminal or graphics library. An automated check enforces it on every change.

## How it runs

1. A key press becomes a named **command**, such as “Next Change to Review”. Keymaps are data that map keys to commands. A click ends in the same commands: while drawing, the interface notes what sits where, and the app looks up what is under the pointer.
2. The app updates its state on a single thread, so there is one source of truth and no locking between features.
3. Slow work, such as reading history or searching, runs as a **background job** on a small, fixed number of threads. Jobs send results back in pieces and can be cancelled.
4. The interface draws only what is visible.

There are ten background threads, one for each kind of work, using plain channels. A newer question replaces an older one of the same kind, so fast scrolling never builds up a queue. The languages' own tools need no async runtime either: each has one thread that writes to it and one that listens.

To notice what agents change, Hexcomb looks at the project every three seconds. If a look takes long, it waits longer before the next one, so this never takes more than about 5% of the time.

## Key decisions

### Git: read with Rust, write with the user's own Git

We read history, branches and stored files with [gitoxide](https://github.com/GitoxideLabs/gitoxide), a pure Rust library. We run the `git` already installed on the machine for every change, and for questions where only Git's own answer will do: the state of the working folder, renames, and searches through history.

**Why:** gitoxide's own status page lists push, merge, rebase, hooks and signed commits as unfinished. Using the installed Git also means that the user's hooks, signing, credentials and settings behave exactly as they do on the command line.

**The cost:** Git must be installed, and starting a process takes slightly longer than a library call.

### History: show the first page at once

We show the newest commits immediately and load the rest in the background, in about 40 bytes per commit. Authors and messages are read only for the rows on screen. The branch graph is worked out for those rows too, starting from checkpoints kept every 256 commits.

A line that passes more than 30 commits isn't drawn all the way. It ends in an arrow after one row, and comes back one row before the commit it leads to. That keeps the graph narrow when many agents work side by side: in a made-up project with nine branches, it needs four lanes. Tests follow every line of random histories and compare it with what Git says.

Git can keep a helper file, called a commit-graph, that makes this far faster. Git's own clean-up writes it by default, but not every repository has one. Hexcomb never creates it silently. Offering to create one is planned.

### Search: no index at first

We search files directly, using the libraries behind ripgrep, and show matches as they arrive. An index would use memory and disk space and could go stale while agents are changing files. We add one only if we miss the search target on the 4 GB machine.

### Code: by name, and still no index

Hexcomb finds definitions and usages by reading the files that contain a name, at the moment someone asks. The grammars that colour code also say which names are definitions, what a variable's scope is, and which lines import what.

**Why not an index?** Our first trial had one. It took up to 22 seconds and 131 MB for a large project, every time it was opened, and it went stale as agents changed files. Reading only what is needed takes 10 to 40 milliseconds in Hexcomb's own code, and costs nothing until someone asks.

**Which of several places is meant** is a matter of points: the import, the type a method belongs to, the same file, and which members are used together. If `snap.phase`, `snap.stats` and `snap.score` stand in one file, only one type has all three.

**Syntax errors** come from the same grammars. No grammar knows its language completely, so each one was tried on files that are known to work, and only the reliable ones may mark something. What the last commit already contained is never reported as new. [The plan](code-intelligence.md) has the numbers.

### Grammars: the common ones inside, the rest on demand

Grammars are most of Hexcomb's size, so only the common ones are part of it. When a project has files in another language Hexcomb knows, it downloads that grammar once and keeps it for all projects.

**Each of them is a small program of its own.** Hexcomb asks it through pipes, with the same questions it would ask its own grammars. Loading them as libraries isn't possible, because our Linux program is a single file that runs on every distribution. The helper program never opens a file and never uses the network. If it crashes, only the answer is lost.

**The download is as safe as Hexcomb itself.** The address and the checksum of every file are part of Hexcomb, so nothing in a project can change them. The system's own curl or wget does the work, as in the installer.

### Databases and spreadsheets: a reader of their own

SQLite and the code for Excel files would add 4 MB to Hexcomb, and most projects need neither. So they live in a separate program, the reader, which arrives like a grammar.

**It is started for one question and ends with the answer.** That gives all its memory back at once, and a damaged or hostile file can only end the reader, not Hexcomb. It may use 1.5 GB at most, and has 90 seconds. It never writes a file, never starts a program and never uses the network. Code inside a database, such as triggers, is switched off.

**Everything becomes lines of text.** The reader sends rows and values, and Hexcomb lays them out. From there on, searching, comparing, review marks and comments work as they do for code. Marks go by the values in a row, not by its line, because a longer value elsewhere makes the whole column wider.

**The reader finds the differences.** Both versions of a table come sorted by their key, so one walk through both is enough, and a table never has to fit into memory. Tables without a key and sheets are compared by fingerprints of their rows. Two databases of 50 MB with 1.3 million rows each took 1 second of a fast processor and 87 MB. A spreadsheet with 100,000 rows took 1.2 seconds and 177 MB.

**SQLite is told that the file never changes.** It then takes no locks and writes nothing beside it, so a program that uses the database never has to wait. The price is that SQLite ignores its write-ahead log, where the newest changes are. The reader puts those in itself, in memory. It checks every page as SQLite does, and leaves out what isn't finished.

### Review marks follow the content

A "reviewed" mark is tied to the content of a change, not to its line number. If an agent edits that change, the mark no longer matches and the change returns to the list. Moving it up or down the file doesn't bring it back.

Marks and comments are stored in the user's own state folder, never inside the repository. All worktrees of a repository share them, and two open windows don't overwrite each other's marks.

### Conflicts: Git merges, Hexcomb helps to decide

Git starts, records and cancels every merge. Hexcomb reads the three versions of each file with conflicts from Git's index and compares them itself, with the same method Git uses. That way it can show who changed what, and not only the parts that clash. Tests compare the outcome with `git merge-file` on files made at random.

A result goes to Git first, as the resolved version. Git then writes the file, so line endings, filters and permissions come out as they always do.

### Agents: worktrees first, connections later

The first version works with every agent, because it only looks at worktrees, branches and files. Live status and sending comments straight to an agent come in stage 3, probably through the open [Agent Client Protocol](https://github.com/agentclientprotocol/agent-client-protocol).

### Keyboard: plan for terminal limits

Older terminals can't tell some key combinations apart, and many shortcuts that use the Command key never reach a terminal app. Newer terminals solve part of this with the [kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/). Hexcomb uses it where available. Every command also has a route that works in any terminal, through navigation mode, the menu or Find Action. The [interface design](interface.md) covers the keys.

### Mouse: always ready, never needed

Hexcomb asks the terminal to report clicks, drags and the wheel, and does nothing if none arrive. It doesn't look for a mouse or ask which system it runs on. That would add work and give the wrong answer over SSH, where the mouse belongs to a different computer than the one Hexcomb runs on. Movement without a button is left out, so an idle Hexcomb stays idle.

### Installing: one command, one file

The Linux program is linked with everything it needs, so one file runs on every distribution. A script finds the right download, checks it, and puts it in the user's own folder without sudo. [Releasing](releasing.md) covers the steps, and why Homebrew and `apt` wait.

### Windows: the same program, with a few parts of its own

- **Paths.** Windows can give a path in a special form that Git doesn't accept. Hexcomb always uses the ordinary one.
- **Safety.** The test with an untrusted project full of traps runs on Windows too, with Git for Windows.
- **Git stays silent.** It runs without a console window, so it can't ask for anything in the middle of the screen.
- **Keys.** The console reports every combination, so there is nothing to work around. Windows Terminal keeps some for itself, and the menus then show another key.
- **Pasting.** Windows types pasted text key by key. Hexcomb recognises such a burst, so a pasted line break doesn't press a button.
- **Symbols.** The classic console window can't borrow symbols from other fonts, so 15 of ours have plain stand-ins there.

The whole path from review to merge was used by hand on Windows 11 on December 25, 2026, in Windows Terminal and in the classic console.

## Memory and speed

### Our limits for the terminal app

Tests build a project of each size, open it in the real app and measure the whole process.

| Situation | Limit | Mac | Linux | Windows |
|---|---|---|---|---|
| A typical project: 1,000 files, 3,000 commits, one file open | 50 MB | 20 MB | 15 MB | 17 MB |
| A huge project: 50,000 files, 300,000 commits, ten files open, one search done | 150 MB | 80 MB | 67 MB | 65 MB |

These were measured on December 24 and 25, 2026. For Windows, the table shows the ARM version, which uses a little more than the one for Intel and AMD. In the huge project on the Mac, the first commits appeared after 5 milliseconds and the whole history 0.6 seconds later. The slowest of 300 pages through the log took between 23 and 85 milliseconds, depending on how busy the Mac was.

**How far to trust this:** the projects are generated. The Mac is a fast Apple M5 Pro that was busy with other work, and the Linux and Windows machines are GitHub's test servers. The memory figures don't include the short-lived `git` processes that Hexcomb starts.

**With 4 GB of memory,** version 0.2.0 was tried on December 25, 2026, in a virtual machine with Debian 13 and two processors. The projects were the same sizes as above, and nothing of them or of Hexcomb was in memory yet, as after a restart:

| | Typical project | Huge project |
|---|---|---|
| First picture | 0.03 seconds | 0.02 seconds |
| First commits | 0.08 seconds | 0.6 seconds |
| Answer to a key, usually and at worst | 1 and 16 milliseconds | 1 and 41 milliseconds |
| Memory at most, with no file open | 8 MB | 60 MB |

It was just as quick with only 600 MB of the 4 GB left. **This says nothing about old processors,** because the virtual machine ran on the fast M5 Pro. That still needs a real old computer.

The memory limits run on Linux and Windows for every change. Our speed targets for a 4 GB machine are to be ready in half a second and to answer a key within 50 milliseconds. They need a real machine to check, because shared test servers are too uneven for timing.

### The languages' own tools

They run as separate programs, and they can use far more memory than Hexcomb itself. One OpenIDEA user [reported a TypeScript server reaching 7.7 GB](https://github.com/l0ng-ai/openidea/issues/8830) in a single project. [Our own measurements](code-intelligence.md) range from 160 MB for TypeScript to 1.9 GB for Rust.

So they are off until the user says yes, start only when a file needs them, show their memory at the top of the screen, and stop when nobody is there. A tool that takes more than half of the computer's memory is stopped for good.

**Hexcomb asks, and they answer.** We use the common protocol for such tools (LSP), but only its questions: errors, definition and usages. Nothing pushes itself in between, so a tool can be slow or crash without holding anything up. Tools may not change files.

**They don't look at the disk by themselves,** so Hexcomb tells them what agents changed, about once a second. Only text that isn't saved yet comes from Hexcomb, and everything else from the disk.

**An older TypeScript project keeps its own rules.** The tool is TypeScript 7, which has stricter defaults and dropped some settings. For projects on an older version, Hexcomb hands it the settings with the old meaning written out, in memory only. Without that, correct code would be full of errors.

## Safety

- **Opening a project runs nothing from it.** Until the user trusts it, two locks hold, and each works without the other. On macOS and Linux, the Git that Hexcomb asks may not start any process, whatever the settings say. The system enforces that, except for root. On every system, Hexcomb reads the names of the project's settings before each question, for the very folder it is about, and switches off whatever could start a program. If that isn't possible, it doesn't ask. Git may not fetch anything either, and Hexcomb refuses to change anything with Git. Tests open projects full of traps and check that none of them springs, and that each would without the locks.
- **File contents can't control the terminal.** Special control codes in files, diffs and commit messages are shown as visible text.
- **Hard-to-undo actions ask first,** and a quick Enter cancels them. Rolled-back files are copied to the state folder before they change.
- **Nobody's work is overwritten.** If a file changed on disk since it was opened, saving asks which version to keep. A merge that would conflict starts only if the user wants to resolve it, and can be cancelled until it is finished. A conflicted file that someone edited by hand is copied to the state folder before a result replaces it.
- **Git can't take over the screen.** It runs without a terminal, so a password question fails with a message instead of breaking the display.
- **No usage tracking,** and no network access unless the user starts it, with one exception: the grammar for a language that Hexcomb doesn't have, or the reader for databases and spreadsheets. It says so when that happens, and the user can turn it off.
- **Tools of a language need two yeses:** the project must be trusted, and the user must want the tool. Hexcomb looks for a tool in the project without running anything, and never uses one from a folder without Git. Downloads come from the tool's own makers. Their addresses and checksums are part of Hexcomb.

## How agents build it

AI agents will write most of the code. The danger we most want to avoid is an agent changing a test to match wrong behaviour.

- **Git is the referee.** Tests compare our history, branches, parents and file states with real `git`, on tangled histories made at random, so they can't be bent to fit a mistake.
- **Whole pieces of work are tested,** from key presses and clicks to the result in the repository. Another test presses tens of thousands of random keys and mouse buttons and checks that nothing breaks.
- **What people download is what we test.** Every change builds all six packages, installs them on seven Linux distributions, macOS and Windows, and runs the workflow tests with the Git that comes with Debian and Ubuntu.
- **Changed expectations stand out.** A change that edits an existing test's expected result must say why, and gets its own review.
- **Every part explains itself.** Each crate starts with a few lines on what it does and what it must never do. Code may favour speed over line-by-line readability, but the design documents may not.
- **Every change passes the same gate:** formatting, lint, tests on macOS, Linux and Windows, the dependency rule, license checks and memory limits.

### Licensing

Hexcomb is Apache-2.0. Some similar projects are not: Fresh is GPL-3.0 and Athas is AGPL-3.0. Agents may learn from their public documentation but **must never copy or adapt their code.** A test allows only compatible licenses among our dependencies. The one exception is the file-name matcher (`nucleo-matcher`), which is MPL-2.0. That is fine as an unmodified dependency.

## What comes next

Stages 1 and 2 are built, but not proven. Before stage 3:

1. **Use it on ourselves.** We review Hexcomb's own changes in Hexcomb.
2. **Prove it on Linux,** including a real old computer.
3. **Let others try it,** and fix what gets in their way.

Conflict resolution and live agent status, the first parts of stage 3, are built. Rebase and the Eclipse keymap come after the three steps above.

## Known gaps

- Only the largest worktree setups will show whether looking every three seconds is the right rhythm.
- Repositories that use SHA-256 ids can't be opened yet.
- File names that aren't valid UTF-8 don't work properly.
- Files over 10 MB can't be edited, and files over 20 MB can't be compared.
- The program is about 23 MB on disk, mostly because of the grammars for colouring code.

## Open questions

- Is it quick enough on a real old computer? Memory is no problem with 4 GB, but the processor was a new one.
- How often is following a name right in languages other than TypeScript? Only TypeScript had a referee so far.
