# States

*One of the pages about the [architecture](README.md). It answers one question: which states can a change, a tool and the interface be in, and what moves them on?*

## The review of a change

A mark belongs to a fingerprint, `Print`: the path, the old lines and the new lines of one change. It has nothing to do with line numbers. `Notes` in `hexcomb-review` keeps the marks.

```mermaid
stateDiagram-v2
    direction LR
    toreview: To review
    reviewed: Reviewed
    gone: Not there any more

    [*] --> toreview: an agent changes something
    toreview --> reviewed: Space, or the whole<br/>file, or all of it
    reviewed --> toreview: Space again
    reviewed --> toreview: the agent edits these<br/>lines, so the Print is new
    toreview --> gone: merged, or<br/>taken back
    reviewed --> gone: merged, or<br/>taken back
    gone --> [*]
```

Moving a change up or down the file changes nothing. If exactly the same change comes back later, its mark is still there. Marks older than 400 days are dropped.

**A comment** has fewer states. It is new until an agent has it (`sent`). Changing its text makes it new again, and an empty text removes it. If its line is gone, it moves to the top of the comparison and says so.

## A language's own tool

`ToolView::now` in `hexcomb-app/src/tools.rs` holds one of the values of `Doings`. A tool gets beyond `Off` only if the project is trusted and the user said yes to it.

**Until it answers:**

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Off
    Off --> Getting: not on this computer
    Getting --> Off: here now
    Off --> Starting: a file for it is open
    Starting --> Ready: it answered
    Getting --> Failed: no connection,<br/>wrong checksum
    Starting --> Failed: it can't start
    Failed --> Off: the user<br/>tries again
```

**Once it runs:**

```mermaid
stateDiagram-v2
    direction LR
    Ready --> Starting: another folder,<br/>new packages
    Ready --> Resting: 15 minutes without a key
    Resting --> Starting: the next key
    Ready --> Off: it ended by itself,<br/>1st and 2nd time
    Ready --> Failed: 3rd time, or it takes more<br/>than half of the memory
```

From every state, saying no leads back to `Off`. While it is `Ready`, `Checked` arrives after every question, and the count of ends by itself starts again.

## The modes of the interface

`App::mode` says what the keys mean right now. A `Dialog` can lie over any of them, and then it gets the keys first.

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 22, "rankSpacing": 190}}}%%
flowchart LR
    work(["<b>Work</b><br/>keys go to the window<br/>that has the focus"])
    nav(["<b>Nav</b><br/>arrows choose a window"])
    menu(["<b>Menu</b><br/>top bar, or actions here"])
    pick(["<b>Pick</b><br/>files, actions, branches"])
    find(["<b>Find</b><br/>text in files"])
    leads(["<b>Leads</b><br/>definitions, usages"])
    record(["<b>Record</b><br/>one row of a table"])
    help(["<b>Help</b><br/>all keys"])
    tasks(["<b>Tasks</b><br/>background tasks"])
    tools(["<b>Tools</b><br/>language tools"])

    work <-->|"in: Ctrl+N, out: Enter, Esc"| nav
    work <-->|"in: Ctrl+M, out: Esc"| menu
    work <-->|"in: Ctrl+P …, out: Enter, Esc"| pick
    work <-->|"in: Ctrl+Shift+F, out: Enter, Esc"| find
    work <-->|"in: usages arrive, out: Enter, Esc"| leads
    work <-->|"in: Enter on a row, out: Esc"| record
    work <-->|"in: F1, out: Esc"| help
    work <-->|"in: the menu, out: Esc"| tasks
    work <-->|"in: the menu, out: Esc"| tools

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    class work ours
```

From `Nav`, letters lead straight to the others: M to the menu, / to files, F to text in files, T to tasks and L to language tools.

**Which key wins,** in this order: the offer in the corner takes the first Esc, then an open dialog, then keys that work everywhere (`Scope::Always`), then the mode. In `Work`, the window with the focus decides, with the scopes `Text`, `Diff`, `Merge`, `Log` and `Tree` (the Project window), and after them `Work`.

**Esc steps out one level at a time:** search letters, a selection, writing in a comparison, the full screen, back to the editor, and then into navigation mode.
