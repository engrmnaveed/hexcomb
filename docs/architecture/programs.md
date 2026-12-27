# The programs, and how they talk

*One of the pages about the [architecture](README.md). It answers one question: which programs run, and what do they say to each other?*

What people install is one file, `hexcomb`. While it runs, it starts other programs for what it can't or shouldn't do itself. All of them are separate processes, so one that crashes or needs too much memory doesn't take Hexcomb with it.

## What Hexcomb starts

```mermaid
%%{init: {"flowchart": {"wrappingWidth": 320}}}%%
flowchart LR
    hexcomb["<b>hexcomb</b><br/>main program"]
    subgraph downloaded["Ours, downloaded"]
        grammar["<b>hexcomb-grammar</b><br/>one program per pack,<br/>up to 3 of each"]
        reader["<b>hexcomb-reader</b><br/>one process per question"]
    end
    subgraph language["The language's own"]
        tool["tsc, ty, gopls, clangd,<br/>phpantom_lsp, sourcekit-lsp,<br/>rust-analyzer"]
    end
    subgraph system["Already on the computer"]
        git["git<br/>one process per question"]
        load["curl or wget, tar, go"]
        hosts["claude, codex"]
        clip["pbcopy, wl-copy,<br/>xclip, xsel, clip"]
    end

    hexcomb <-->|"JSON, many questions"| grammar
    hexcomb <-->|"JSON, one question"| reader
    hexcomb <-->|"Language Server Protocol"| tool
    hexcomb -->|"arguments, output"| git
    hexcomb -->|arguments| load
    hexcomb -->|"plugin install, plugin add"| hosts
    hexcomb <-->|text| clip

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class hexcomb,grammar,reader ours
    class downloaded,language,system group
```

Every arrow in both directions is a pair of pipes: standard input and standard output. Nothing listens on a network port.

| Program | Started by | Lives | Limits | If it fails |
|---|---|---|---|---|
| `git` | `Repo::command` in `hexcomb-git` | For one question or one change | Runs without a terminal, so it can't ask for a password | The message is shown |
| `hexcomb-grammar` | `Grammars::hire` in `hexcomb-code` | Ends after 2 minutes without a question, or with Hexcomb | 20 seconds per question, 3 copies per pack, texts up to 1.5 MB | The answer is lost. After 3 crashes in a row the pack rests until the next start |
| `hexcomb-reader` | `ask` in `hexcomb-app/src/tables.rs` | For one question | 90 seconds, and 1.5 GB of memory. For a database, SQLite has half of that | "This file is too large or too damaged to be read" |
| A language's tool | `Client::start` in `hexcomb-tools` | While a file needs it. Rests after 15 minutes without a key | Half of the computer's memory | Two more tries, then it counts as failed |
| `curl`, `wget`, `tar`, `go` | `Shop` and `Makers` in `hexcomb-app/src/fetch.rs` | For one download | 15 minutes with `curl`, and the known size | It can be tried again in the list of background tasks |
| `claude`, `codex` | `connect::add` in `hexcomb-app` | For one command | 3 minutes | The dialog says so, with the steps to do it by hand |
| The clipboard's program | `clip.rs` in `hexcomb-tui` | For one text | None | The terminal itself is asked to copy |

## The two protocols of our own

**With a grammar.** Both sides send the length as 4 bytes, the smallest first, and then JSON. A question has the language, the whole text and what is asked: `Colours`, `Read`, `Mistakes`, `Under`, `UsesInside` or `LookIn`. The helper keeps nothing between questions. It runs the same code that Hexcomb runs for the grammars inside, so both give the same answers.

**With the reader.** Hexcomb sends the length as 8 bytes, a `Question` as JSON (`Look` or `Compare`), and then the versions of the file that aren't on the disk. The reader answers with one `Answer` as JSON (`Book`, `Difference` or `Trouble`) and ends. The types are in `hexcomb-tables`, which both programs use.

Neither side says a version number. The number is in the place where Hexcomb looks for the program: the folder `grammars/1`, and the file `reader-2` beside it. A change to the questions or answers needs a new number, `VERSION`, in `hexcomb-code/src/grammars.rs` or in `hexcomb-tables/src/lib.rs`.

## Who starts Hexcomb

Plugins, hooks and installers use the same file as people do, with options.

```mermaid
flowchart LR
    person(["You"])
    claude["Plugin for Claude Code<br/>register.tsx"]
    codex["Plugin for Codex<br/>hooks.json"]
    install["install.sh, install.ps1"]
    subgraph hexcomb["hexcomb"]
        ui["The interface<br/><i>hexcomb_tui::run</i>"]
        beside["One answer, then it ends<br/><i>hexcomb_app::beside</i>"]
        ask["Adding the plugin<br/><i>hexcomb_tui::ask</i>"]
    end

    person -->|"folder, file:line, --review"| ui
    person -->|"--connect, --disconnect"| ask
    claude -->|"--review --from Claude"| ui
    claude -->|"--status, --sent, --agent"| beside
    codex -->|"--hook --from Codex"| beside
    install -->|"--offer, --disconnect"| ask

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class ui,beside,ask,claude,codex,install ours
    class hexcomb group
```

[Beside your agent](../beside-your-agent.md) describes these options and the JSON of `--status`. Other programs rely on them, so they may only grow.
