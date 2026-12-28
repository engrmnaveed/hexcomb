# Threads and background jobs

*One of the pages about the [architecture](README.md). It answers two questions: which work runs where, and how does a newer question replace an older one?*

The main thread never waits for a file, for Git or for another program. All of that is a `Job`, and one of eleven threads runs it. Each thread, called a lane, takes one kind of work, so a slow search can't hold up a commit.

If a job breaks off because of a mistake in Hexcomb, its lane goes on with the next one. The app gets the job's usual answer for a failure (`without_answer` in `jobs/threads.rs`), so no window waits forever, and the message names the place in the code. Only a mistake on the main thread ends Hexcomb.

## The ten lanes

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 14, "rankSpacing": 60}}}%%
flowchart LR
    app["<b>App</b><br/>jobs"]
    submit["<b>Runner::submit</b><br/>lane(job)"]
    l0["<b>0</b> &nbsp; History, Search"]
    l1["<b>1</b> &nbsp; Details, Compare, Merge"]
    l2["<b>2</b> &nbsp; Pulse, Ignored"]
    l3["<b>3</b> &nbsp; Files, Find"]
    l4["<b>4</b> &nbsp; Colour"]
    l5["<b>5</b> &nbsp; Act"]
    l6["<b>6</b> &nbsp; Ask"]
    l7["<b>7</b> &nbsp; Fetch, Tool(Get), Hosts, Connect"]
    l8["<b>8</b> &nbsp; Tool: Seek, Start, Check, Stop"]
    l9["<b>9</b> &nbsp; Tables"]
    take["<b>App::take</b><br/>one Event<br/>after the other"]

    app --> submit
    submit --> l0 & l1 & l2 & l3 & l4 & l5 & l6 & l7 & l8 & l9
    l0 & l1 & l2 & l3 & l4 & l5 & l6 & l7 & l8 & l9 --> take

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    class app,take ours
```

| Lane | Job | What it does | A newer one of its kind |
|---|---|---|---|
| 0 | `History` | Reads all commits. The first 400 are sent at once | Replaces it |
| 0 | `Search` | Filters the log with Git's own search | Replaces it |
| 1 | `Details` | The files that a commit changed | Replaces it |
| 1 | `Compare` | Puts two versions of a file side by side, then colours them | Replaces it |
| 1 | `Merge` | The three versions of a file with conflicts | Replaces it |
| 2 | `Pulse` | Looks at what changed outside: branches, status, everyone's work | Replaces it |
| 2 | `Ignored` | Which files Git leaves alone | Both run |
| 3 | `Files` | The names of all files, and which grammars and tools they need | Replaces it |
| 3 | `Find` | Text in files | Replaces it |
| 4 | `Colour` | Colours, outline and syntax errors of an open file | Both run, but each tab asks only once at a time |
| 5 | `Act` | Every change to the repository | Both run, one after the other |
| 5 | `Change` | Deleting, replacing in many files, and putting back what these did | Only one at a time, and none beside an `Act` that takes a while |
| 6 | `Ask` | Where a name leads | Replaces it |
| 7 | `Fetch`, `Tool(Get)`, `Hosts`, `Connect` | Downloads, and adding the plugin | Both run |
| 8 | `Tool(…)` | Looks for, starts, asks and stops the languages' own tools | Both run |
| 9 | `Tables` | Asks the reader about a database or a spreadsheet | Both run, but each tab asks only once at a time |
| 10 | `Users` | Finds who uses the functions that an open comparison changes | Replaces it |

Two functions in [`jobs/threads.rs`](../../crates/hexcomb-app/src/jobs/threads.rs) hold this: `lane` and `replaces`. What each job does is in [`jobs/run.rs`](../../crates/hexcomb-app/src/jobs/run.rs).

## How a newer question replaces an older one

Someone who moves quickly through a list asks for a comparison with every key. Only the last one matters.

```mermaid
sequenceDiagram
    participant A as App
    participant R as Runner::submit
    participant L as Lane 1
    A->>R: Job::Compare for a.rs
    R->>L: put it in the queue, wake the thread
    activate L
    Note over L: it reads and compares a.rs
    A->>R: Job::Compare for b.rs
    R->>L: set the stop flag of a.rs, queue b.rs
    A->>R: Job::Compare for c.rs
    R->>R: take b.rs out of the queue, it never started
    R->>L: queue c.rs
    Note over L: it sees the flag, sends nothing
    deactivate L
    activate L
    L-->>A: Event::Compared for c.rs
    L-->>A: Event::Painted, the colours for c.rs
    deactivate L
    A->>A: finds the tab with the same source and path
```

An answer can still come too late, when it was sent just before the flag was set. So every answer says what it is about, and `App` ignores it if that isn't on the screen any more:

| Answer | Fits if |
|---|---|
| `Compared`, `Painted` | A tab has the same `Source` and path |
| `Coloured`, `Read` | The tab's text still has the same `version` |
| `Checked` | The same for a file. For a comparison, the tab is still open |
| `Hits`, `Searched`, `Answered`, `Uses`, `Used` | The number `run` is the newest |
| `Found` | The filter is still the same |
| `Merge`, `MergePainted` | A tab has the same path and `Stages` |

## When Hexcomb looks by itself

Without a key or an answer, the main thread sleeps until `App::next_tick`. Then `App::tick` runs.

| What | How often | Why it can't become too much |
|---|---|---|
| Changes made by others: open files, notes, `Pulse` | Every 3 seconds, and at once after an action. What everybody works on is part of that only if someone sees it, and otherwise every 30 seconds, for the dot on the icon | If a look takes `t`, the next one comes after 20 times `t` at the earliest, so it never takes more than about 5% of the time |
| Folders that are open in the Project window | With each look for changes | One question to the system for each folder. The names of all files are read again at most every 10 seconds, and at once when someone looks for a file |
| Who uses what an open comparison changes | At once for a new comparison, and again when the work has changed | If it takes `t`, the next one comes after 20 times `t` at the earliest. At most 25 functions for each file, and about 500 places for each function |
| What agents say they are doing | Every 2 seconds | A few small files |
| The open file, again with the language's tool | With each look for changes | The tool's thread looks at the folder at most once a second, and less often if that takes long |
| Tools without anyone there | After 15 minutes without a key | They stop, and give their memory back |

## Other threads

| Thread | What it does |
|---|---|
| Input | Waits for the terminal's keys and mouse, and sends them to the main thread. On Windows it also recognises pasted text |
| Two for each running tool | One writes to it, one listens. A tool that is slow to read never holds anyone up |
| Two for each question to the reader | One writes, one reads |
| Up to 4 for a search | They walk through the folders, and end with the search |

Threads talk through plain channels. There is no async runtime.

## Leaving

When Hexcomb quits, `Runner` empties the queues and sets every stop flag. It doesn't wait for the threads. If Git is still working on a change, `App` asks before it quits.
