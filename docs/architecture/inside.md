# Inside the app and the interface

*One of the pages about the [architecture](README.md). It answers two questions: which module does what, and who may change the state?*

`hexcomb-app` knows and does everything. `hexcomb-tui` draws it. Between them there is one value, `App`, with the state of every window.

## From a key to the state and back

```mermaid
flowchart LR
    run["<b>run</b><br/>hexcomb-tui, lib.rs<br/>the loop on the main thread"]
    state["<b>App</b><br/>hexcomb-app<br/>the state, and all actions on it"]
    runner["<b>Runner</b><br/>hexcomb-app, jobs<br/>11 threads"]
    draw["<b>draw</b><br/>hexcomb-tui, draw<br/>turns the state into cells"]
    clip["<b>clip</b><br/>hexcomb-tui<br/>the clipboard"]

    run -->|"press, mouse, paste<br/>tick, take(Event)"| state
    state -->|"jobs, effects"| run
    run <-->|"submit(Job)<br/>Event comes back"| runner
    run -->|"once per round"| draw
    run <-->|"Effect"| clip
    draw <-->|"reads it, and notes<br/>what sits where"| state

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    class state ours
```

`App` never starts slow work itself. It puts a `Job` into its list `jobs`, and an `Effect` for the clipboard into `effects`. The loop takes both out. Because of that, a test can run the whole app without a terminal, without threads and in a fixed order.

## The modules of `hexcomb-app`

```mermaid
%%{init: {"flowchart": {"rankSpacing": 12, "nodeSpacing": 14, "padding": 8, "subGraphTitleMargin": {"top": 4, "bottom": 14}}}}%%
flowchart LR
    subgraph input["What the user does"]
        direction TB
        keys["<b>keys</b>: Cmd, Keymap"] ~~~ menu["<b>menu</b>: the menus"] ~~~ mouse["<b>mouse</b>: Target, Pointer"]
        mouse ~~~ popups["<b>popups</b>: Mode, Dialog"] ~~~ picking["<b>picking</b>: lists, search"] ~~~ questions["<b>questions</b>: answers"]
    end
    core["<b>app</b><br/>press, run,<br/>take, tick"]
    subgraph windows["The windows"]
        direction TB
        project["<b>project</b>: folder tree"] ~~~ review["<b>review</b>: work, marks"] ~~~ commit["<b>commit</b>: ticks, message"] ~~~ log["<b>log</b>: graph, filters"]
        log ~~~ tabs["<b>tabs</b>: files, comparisons"] ~~~ inplace["<b>inplace</b>: writing there"] ~~~ conflicts["<b>conflicts</b>: merging"] ~~~ tablesw["<b>tables, paper</b>: databases"]
    end
    subgraph around["Around them"]
        direction TB
        layout["<b>layout</b>: places, borders"] ~~~ leads["<b>leads</b>: names in code"] ~~~ tools["<b>tools</b>: languages' tools"]
        tools ~~~ beside["<b>beside, connect</b>: agents"] ~~~ tasks["<b>tasks, fetch</b>: downloads"] ~~~ disk["<b>disk, settings</b>: our files"]
    end
    jobsm["<b>jobs</b><br/>everything<br/>slow"]

    input --> core --> windows --> jobsm
    core --> around --> jobsm

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class core,jobsm ours
    class input,windows,around group
```

The groups are for reading. In the code, there are two kinds of modules:

- **Some keep what they know to themselves.** `LogWindow` (the Git window), `ProjectWindow`, `Merging`, `Windows` (which windows are open, and how large) and `Settings` have their own fields and functions. These don't see `App`, so they can't change anything else. What the Git window wants to know goes into the list of jobs that it is given.
- **The others add methods to `App`** (`impl App` stands in 20 files), so each can call the others. Most of what a key does needs that: it opens a tab, says something and starts a job.

| Module | What is in it |
|---|---|
| `app` | `App` itself, and the rhythm of looking for changes (`tick`). In its folder: `input`, what each key does in each window (`work_key`); `actions`, every action (`run`), and why one can't be used (`why_not`); `lists`, choosing and opening rows; `answers`, what each answer from the background changes (`take`) |
| `keys`, `menu` | All actions with their names, keys and scopes in one table, the keymap with the user's own keys, and the menus. A test checks that every action is in a menu |
| `mouse` | What sits where on the screen, and what a click, a drag or the wheel does. Every click ends in the same actions as a key |
| `popups`, `picking`, `questions` | What can lie over the windows, lists to pick from, search in files, and what each button of a dialog does (`Then`) |
| `project`, `review`, `commit`, `log` | One window each. `log` is the whole Git window, with the branches, the files and the message of a commit |
| `disk`, `atomic`, `moving` | Writing and moving files so that nothing gets lost, also if somebody else writes at the same moment, if it goes to another disk, or if Hexcomb ends in the middle |
| `files`, `replace` | Creating, renaming and deleting files, taking the last steps back (`FileStep`), and find and replace. Whatever can take a moment is a `FileAct` and runs in the background |
| `tabs`, `inplace` | The editor's tabs: files and comparisons, saving, writing in the middle of a comparison, and taking back a change |
| `conflicts` | The merge window, finishing or cancelling a merge, and what Hexcomb remembers while one is waiting (`Merging`) |
| `tables`, `paper` | Talking to the reader, and laying databases and spreadsheets out as lines of text |
| `leads` | Where a name leads, the way back, and what is wrong on a line |
| `callers` | Who uses a function that a comparison changes (`WhoUses`, `Users`), and which of these places certainly don't fit any more (`Since`) |
| `tools` | The languages' own tools: offering, starting, asking, resting |
| `beside`, `connect` | The answers for other programs (`--status`, `--hook`), what agents are doing, and adding the plugins |
| `tasks`, `fetch`, `packs` | What goes on in the background, downloads, and what Hexcomb gets by itself: grammars and the reader (`Part`) |
| `layout`, `disk` | Where each window sits, worked out from the screen's size and what the user chose, and reading and saving files with care |
| `settings` | The only place that reads or writes `settings.json` |
| `jobs` | All slow work: the kinds of jobs and answers. In its folder: `threads`, `run` (what each job does), `work` (what everybody changed), `compare`, and `act` (what changes the project). [Threads and jobs](threads.md) has the details |

## Who may change what

**Only the main thread changes `App`.** There is no lock around it, because no other thread ever sees it. The table shows what else exists, and how it is protected.

```mermaid
flowchart LR
    app["<b>App</b><br/>on the main thread<br/>windows, tabs, mode,<br/>dialog, Notes"]
    subgraph shared["Shared by all threads"]
        direction TB
        repo["<b>Repo</b><br/>trusted: AtomicBool"] ~~~ grammars["<b>Grammars</b><br/>crews: Mutex"] ~~~ toolbox["<b>Toolbox</b><br/>running, watches: Mutex"]
        toolbox ~~~ fixed["<b>History, Names, Shop</b><br/>Arc, they never change"] ~~~ stop["<b>stop flags</b><br/>AtomicBool"]
    end
    bench["<b>Bench</b><br/>one on each of 11 threads<br/>known: fingerprints"]

    app -->|"trust, stop"| shared
    bench --> shared
    bench -->|"Event, through a channel"| app

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class app,bench ours
    class shared group
```

| State | Belongs to | Changed by |
|---|---|---|
| The windows, tabs, mode and dialog in `App` | The main thread | `press`, `mouse`, `paste`, `take`, `tick` and `run` |
| Where lists are scrolled to, how large the screen is, what sits where | The main thread | `draw`, because only drawing knows how much fits |
| Marks, comments, trust, drafts: `Notes` | The main thread, and its file | `App`. Each change reads the file again first, because another window may have written it |
| Text that isn't saved: `Buffer` | The tab | `App`. Nothing from the background ever replaces it |
| `Repo::trusted` | Every thread sees the same one | The answer to "Trust this project?", and at the start what was answered before |
| Which tool runs | `Toolbox` | Only the thread for tools |
| Files of the project | The disk | The user saves, or an action the user started runs Git |

**Drawing also writes.** `draw` gets `&mut App`. It moves the view so that the selected row is in it, notes the size of the screen, and tells `Pointer` what sits where. It never changes a selection beyond keeping it within its list, and never starts a job.

## The interface

| Module of `hexcomb-tui` | What is in it |
|---|---|
| `lib.rs` | `run`: setting up the terminal and putting it back, the thread that waits for keys, the main loop, and the user's own keys file |
| `draw.rs` | `draw`: which parts are drawn, in which order, and where the caret is. The parts are in the folder `draw`: `bars` (the lines at the edges), `panes` (windows with lists), `editor`, `compare`, `merge` and `popups` (what opens over the windows). `look` has the colours, small helpers, and stand-ins for terminals with fewer colours or symbols |
| `clip.rs` | Copying and pasting with the system's own program, or through the terminal |
| `ask.rs` | `--connect`, `--disconnect` and `--offer` on the command line |
