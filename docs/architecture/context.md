# Hexcomb and its surroundings

*One of the pages about the [architecture](README.md). It answers one question: what does Hexcomb deal with, and why?*

Hexcomb runs in a terminal on your computer. It has no server, no account and no service in the background. It works on a project that others change at the same time: you, and your coding agents.

```mermaid
flowchart TB
    you(["You, in a terminal"])
    subgraph chat["Where you talk to agents"]
        agents["Coding agents<br/>Claude, Codex or any other"]
        plugins["Hexcomb's plugins<br/>for Claude and for Codex"]
    end
    hexcomb["<b>Hexcomb</b><br/>review, merge, commit,<br/>find your way in code"]
    subgraph project["The project"]
        trees["Worktrees<br/>files, one folder per agent"]
        store[".git<br/>history, branches, index"]
    end
    git["Git<br/>your own, 2.38 or newer"]
    notes[("Hexcomb's own folder<br/>marks, comments, settings")]

    you -->|keys and mouse| hexcomb
    agents -->|change files, commit| trees
    agents <-->|events and comments| plugins
    plugins -->|"hexcomb --status, --hook …"| hexcomb
    hexcomb -->|reads, saves files| trees
    hexcomb -->|reads history| store
    hexcomb -->|questions, every change| git
    git --> store
    hexcomb <--> notes

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef store fill:#dde2ea,stroke:#5f6570,color:#101114
    class hexcomb,plugins ours
    classDef group fill:none,stroke:#8a8f98
    class trees,store,notes store
    class chat,project group
```

Honey is what we make. Grey is what is stored.

## Who does what

| Neighbour | What Hexcomb does with it | What it never does |
|---|---|---|
| **You** | Takes keys, clicks and pasted text. Every action has a key or is in the menu | Need a mouse |
| **Coding agents** | Looks at the files, branches and worktrees that they change. That works with every agent | Start an agent, or read a chat |
| **The plugins** | Answers their questions about what waits for review, and hands over your comments | Send anything elsewhere |
| **The project's files** | Reads them. Saves a file when you save it, or when you roll a change back | Write anything of its own into the project |
| **`.git`** | Reads history, branches and stored files directly, with [gitoxide](https://github.com/GitoxideLabs/gitoxide) | Write there itself. Only Git does |
| **Git** | Asks it about the working folder, and lets it make every change, so your hooks, signing and settings count | Change a project that you haven't trusted |

## What comes over the network

Hexcomb has no network code. It starts `curl` or `wget` for downloads, and Git for the project's remotes.

```mermaid
flowchart LR
    hexcomb["<b>Hexcomb</b>"]
    subgraph alone["By itself, and it says so"]
        packs["Grammars, and the reader<br/>for tables"]
    end
    subgraph asked["Only after you said yes"]
        tools["A language's own tool"]
        plugin["The plugin for<br/>Claude or Codex"]
        remote["Fetch, update, push"]
    end
    releases["Hexcomb's releases<br/>on GitHub"]
    makers["The tool's makers:<br/>npm, GitHub, Go, Rust"]
    repo["Hexcomb's repository<br/>on GitHub"]
    origin["The project's<br/>own remote"]

    hexcomb --> packs & tools & plugin & remote
    packs -->|curl or wget| releases
    tools -->|"curl or wget, or your Go"| makers
    plugin -->|Claude's or Codex's<br/>own command| repo
    remote -->|your Git| origin

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class hexcomb,releases,repo ours
    class alone,asked group
```

The addresses and checksums of grammars, of the reader and of the tools are part of Hexcomb ([`grammars.json`](../../crates/hexcomb-app/grammars.json), [`reader.json`](../../crates/hexcomb-app/reader.json), [`tools.json`](../../crates/hexcomb-app/tools.json)). There is one exception: the source code of the Rust language. Its checksum comes from the same place as the file, because there is one for every version of Rust.

**View › Automatic Downloads On or Off** switches off what comes by itself.
