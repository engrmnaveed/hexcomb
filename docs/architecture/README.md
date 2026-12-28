# Hexcomb architecture

*December 27, 2026. These pages describe what is built, as of version 0.10.0. Names in them are the names in the code.*

## The design in short

Hexcomb is one Rust core with a thin interface on top. The core, `hexcomb-app`, holds all the behaviour: windows, actions, keys, menus, Git, comparisons, search and review marks. The terminal interface, `hexcomb-tui`, draws what the core gives it, and passes keys and clicks back. So the behaviour is in one place, and tests can run it without a terminal.

```mermaid
%%{init: {"flowchart": {"rankSpacing": 34}}}%%
flowchart LR
    tui["<b>hexcomb-tui</b><br/>keys in,<br/>picture out"]
    app["<b>hexcomb-app</b><br/>all state and actions,<br/>on one thread"]
    jobs["<b>jobs</b><br/>11 threads for<br/>what is slow"]
    world["Git, files,<br/>grammars, tools,<br/>reader"]

    tui <-->|"press<br/>draw"| app
    app <-->|"Job<br/>Event"| jobs
    jobs <--> world

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    class app ours
```

Five ideas hold it together:

1. **A key becomes a named action** (`Cmd`), such as "Next Change to Review". Keymaps are data. A click ends in the same actions.
2. **One thread owns all state.** There is one source of truth, and no lock around it.
3. **Whatever can be slow is a job in the background.** It sends its result back in pieces, and a newer question replaces an older one.
4. **Only what is visible is read and drawn.** The log reads authors and messages for the rows on the screen, and nothing keeps an index.
5. **What could crash or grow is a program of its own:** Git, the languages' tools, the grammars that aren't inside, and the reader for databases.

It serves the [product direction](../product-direction.md) and the [interface design](../interface.md).

## The pages

| Page | It answers |
|---|---|
| [Surroundings](context.md) | What does Hexcomb deal with, and what comes over the network? |
| [Programs](programs.md) | Which programs run, how do they talk, and who starts Hexcomb? |
| [Crates](crates.md) | What is each crate for, and who may use whom? |
| [Inside](inside.md) | Which module does what, and who may change the state? |
| [Threads and jobs](threads.md) | Which work runs where, and how does a newer question replace an older one? |
| [Step by step](sequences.md) | What happens when it starts, on a key, in a review, after an agent's edit, with a language's tool, when installing and removing? |
| [States](states.md) | Which states can a change, a tool and the interface be in? |
| [Data on disk](data.md) | Which files does Hexcomb write, where, and what removes them? |
| [Build and release](build-and-release.md) | What happens between a commit and the program that people install? |
| [Decisions, limits and safety](decisions.md) | Why is it like that, what may it cost, and what is open? |

**To change something, start here:**

| You want to | Look at |
|---|---|
| Add an action | `commands!` in `hexcomb-app/src/keys.rs`, `menu.rs`, and `App::run` and `App::why_not` in `app/actions.rs` |
| Add slow work | `Job` and `Event` in `hexcomb-app/src/jobs.rs`, `jobs/run.rs`, `lane`, `replaces` and `without_answer` in `jobs/threads.rs`, and `App::take` in `app/answers.rs` |
| Change how something looks | `hexcomb-tui/src/draw`, with one file for each part of the screen. Colours are in `look.rs` |
| Teach Hexcomb a language | `languages!` in `hexcomb-text/src/colours.rs`. In `hexcomb-code`, the compiler then asks for an entry in `habits.rs`, `items.rs` and `imports.rs`. Nothing asks for `is_name` and `declares` in `names.rs`, and `may_define` in `search.rs`, so think of them |
| Add a language's own tool | `Tool` in `hexcomb-tools/src/lib.rs`, `find.rs`, `judge.rs`, and `scripts/tools.py` |
| Change a download | `hexcomb-app/src/fetch.rs` and [Build and release](build-and-release.md) |

## Keeping them right

The diagrams are Mermaid, which GitHub draws in light and dark. Each answers one question. When a change adds a thread, a program, a file on the disk or a crate, its page changes with it.
