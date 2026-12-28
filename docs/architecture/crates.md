# The crates and their dependencies

*One of the pages about the [architecture](README.md). It answers one question: what is each part for, and who may use whom?*

Hexcomb is a workspace of 13 Rust crates. Each one starts with a few lines on what it does and what it must never do.

```mermaid
flowchart TB
    bin["<b>hexcomb</b><br/>the command and its options"]
    tui["<b>hexcomb-tui</b><br/>terminal: keys in, picture out"]
    app["<b>hexcomb-app</b><br/>state, actions, jobs"]
    subgraph parts["used by hexcomb-app"]
        git["<b>hexcomb-git</b><br/>history, changes"]
        review["<b>hexcomb-review</b><br/>marks, comments"]
        tools["<b>hexcomb-tools</b><br/>languages' own tools"]
        code["<b>hexcomb-code</b><br/>definitions, errors"]
        tables["<b>hexcomb-tables</b><br/>talk with the reader"]
        diff["<b>hexcomb-diff</b><br/>differences, merging"]
        text["<b>hexcomb-text</b><br/>text, colours"]
        search["<b>hexcomb-search</b><br/>names, contents"]
    end

    bin --> tui --> app --> parts
    git ~~~ tables
    review --> diff --> text
    review --> text
    tools --> text & search
    code --> text & search

    classDef screen fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class bin,tui screen
    class parts group
```

An arrow means "uses", and `hexcomb-app` uses each of the eight directly. Only the honey ones may know about a terminal.

Two more crates are programs of their own. People don't install them. Hexcomb downloads them when a project needs them, and talks to them through pipes ([the programs](programs.md)). They use the same crates, so both sides always mean the same:

```mermaid
flowchart LR
    grammar["<b>hexcomb-grammar</b><br/>one pack of grammars"]
    reader["<b>hexcomb-reader</b><br/>databases, spreadsheets"]
    code["hexcomb-code"]
    text["hexcomb-text"]
    search["hexcomb-search"]
    tables["hexcomb-tables"]

    grammar --> code --> text & search
    grammar --> text
    reader --> tables

    classDef program fill:#cfe0fb,stroke:#3d6fb8,color:#101114
    class grammar,reader program
```

**The one rule that protects this:** nothing below `hexcomb-tui` may depend on a library for terminals or graphics. The test `nothing_below_the_interface_knows_about_a_screen` in [`rules.rs`](../../crates/hexcomb/tests/rules.rs) checks it on every change, however deep the dependency is. More tests there check that every licence is one we can ship, that crates are published in the right order, and that tests start Hexcomb and Git only through [the desk](../../crates/hexcomb-tui/tests/desk/mod.rs), which keeps the user's own settings and the internet out of reach.

## What each crate does

| Crate | What it is for | What it must never do | Libraries that matter |
|---|---|---|---|
| `hexcomb` | Reads the options, and calls the interface or one of the short answers for other programs | Hold logic of its own | |
| `hexcomb-tui` | Turns the terminal's events into keys and clicks, draws the state, and talks to the clipboard | Decide what a key does | ratatui, crossterm |
| `hexcomb-app` | Everything Hexcomb knows and does: windows, actions, keys, menus, jobs, downloads | Depend on a terminal | chrono, sha2, zlib-rs |
| `hexcomb-git` | Reads history, branches and stored files. Asks Git about the working folder, and lets it make every change | Change anything without being asked, or in a project that isn't trusted | gix |
| `hexcomb-review` | Fingerprints of changes, marks, comments, and what agents say they are doing | Store anything inside the project | sha2 |
| `hexcomb-diff` | Which lines and words differ, lines in two columns, and merging three versions | Read files or run Git | imara-diff |
| `hexcomb-code` | Outlines, definitions, usages and syntax errors from the grammars. Talks to the grammar programs | Run anything from the project, or write | tree-sitter |
| `hexcomb-tools` | Finds the languages' own tools, asks them, and judges what is worth showing | Let a tool change files | |
| `hexcomb-search` | File names and contents, with the rules of `.gitignore` | Write anything | grep, ignore, nucleo |
| `hexcomb-text` | Lines, editing with undo, colours, and the list of languages | Know a screen, a repository or the file system | tree-sitter and 17 grammars |
| `hexcomb-tables` | The questions and answers between Hexcomb and the reader | | serde |
| `hexcomb-grammar` | A program with one pack of grammars. The code is that of `hexcomb-code` | Open a file, start a program, use the network | |
| `hexcomb-reader` | Reads SQLite and Excel files, and compares two versions | Write a file, start a program, use the network | rusqlite, calamine |

Eleven of them are on crates.io. `hexcomb-grammar` and `hexcomb-reader` are not, because they reach people as downloads.

**Features.** `hexcomb-text` has its grammars behind features. `inside` is on by default and holds those that are part of Hexcomb. `csharp`, `dart`, `kotlin`, `queries`, `ruby` and `scala` are the packs. `hexcomb-code` leaves `inside` out, so a grammar program contains only its own pack.

**Inside `hexcomb-code`,** each file answers one question. `items`: what does a file contain? `read`: where does it break the rules? `imports`: what does it bring in? `names`: what does a name here refer to? `search`: where else is it? `items` and `imports` have one function for each language, and `habits` is a table with the plain facts that set the languages apart.
