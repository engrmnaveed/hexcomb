# Hexcomb product direction

*December 28, 2026. The first version described here now exists and passes its tests, and so does much of what was planned for later. People outside the project haven't used it yet, so stage 1 is not finished.*

## The direction in short

Hexcomb is one lean IDE for all kinds of projects. It lives in the terminal, and works the same on macOS, Linux and Windows. It started with the part of the job that has grown most since AI agents began writing code: **understanding, checking and landing changes you didn't type yourself.**

The first version brought JetBrains-quality history, branches and diffs to that job, across every agent's work at once. Language intelligence followed: definitions, usages and errors, and exact answers from the languages' own tools.

## Who it is for first

Developers who run one or more coding agents every day, are comfortable in a terminal, and miss the Git tools of a JetBrains IDE when they are there.

Their day looks like this. Three agents have finished work in three separate worktrees. The developer has to find out what each one changed, decide whether it is right, send some of it back, and merge the rest. Today that usually means switching between a Git tool, an editor, a review tool and several terminal tabs.

## Where Hexcomb can win

Strong tools already cover parts of this. The table reflects each project's own documentation on December 23, 2026. We have not yet used them side by side.

| Tool | What it already does well | What it leaves open |
|---|---|---|
| **Fresh** | Terminal editor with a desktop version, one workspace per worktree, agent sessions, side-by-side review with comments | No branch graph in its Git documentation, and no JetBrains keymap |
| **tuicr** | Focused terminal review with comments, saved "reviewed" marks and posting to GitHub, GitLab and others | Review only: editing happens in a separate editor, and its README shows no history browser |
| **Lenz** | Branch graph, commit log and three-way merge, in both terminal and desktop | Early beta, split into separate code, diff and SQL apps. Its AI panel explains code and plans changes. Its README shows no review flow across several agents |
| **TermIDE** | Terminal editor with a commit graph, worktrees and an agent panel | Very broad, and review is one panel among many |
| **Kyde** | Agents in worktrees, side-by-side diff, three-way merge and a history graph | Desktop only |

No single feature on our list is missing from the market. **Our bet is on the combination and its quality:** history, review and landing as one keyboard-driven flow, in a terminal, across several agents, on modest hardware.

That is a harder bet than filling an empty gap. It only works if Hexcomb is clearly better at this one flow, so the first version stays narrow.

## The first version

**What you can do with it**

1. **See everything waiting for you.** One window lists every worktree in the repository, and recent branches without one, with their changed files and how much is still unreviewed.
2. **Review quickly.** Side-by-side or unified diffs with syntax colours and word-level changes. Mark a file or a single change as reviewed. If an agent later alters something you had reviewed, only that part comes back to you.
3. **Send feedback.** Comment on lines and hand the comments to any agent as text.
4. **Explore history.** A branch graph, a branch list, and a log you can filter by author, path, text and branch.
5. **Find anything.** Fast search across file names and file contents.
6. **Fix and land.** Open a file, make a small edit, commit whole files or single changes, merge, resolve conflicts, and push.

**Look and feel:** as close to a JetBrains IDE as a terminal allows, with the same windows in the same places. [The interface design](interface.md) shows it.

**Keyboard and mouse:** everything works with the keyboard alone. If there is a mouse, it works as well, and adds convenience: clicking, scrolling, selecting and resizing. A navigation mode and a menu mode make it simple to learn, and JetBrains shortcuts work alongside them. Some of those can't work in every terminal, so each gets a documented alternative.

**Platforms:** macOS, Linux and Windows, on Intel, AMD and ARM.

**What it leaves out:** a plugin system and a built-in AI agent. Hexcomb works beside any agent and doesn't replace it. Building, running and debugging stay out for good, because agents do that work, and those tools are most of what makes an IDE heavy.

**We call it an IDE since December 28, 2026.** Until language intelligence arrived, we didn't. It is here now, and calling Hexcomb a review tool described only a part of it. Two basics are still missing, and we say so: creating, renaming and deleting files, and find and replace.

## The roadmap

| Stage | What it adds | Move on when |
|---|---|---|
| **1. Review and history** | The first version above, on macOS and Linux | We review all of Hexcomb's own changes in Hexcomb, and ten developers outside 16xBrains have used it for a week and want to keep it |
| **2. Windows** | Hexcomb in PowerShell, Command Prompt and Windows Terminal, with an installer of its own | All tests pass on Windows, and the whole path from review to merge has been used there by hand |
| **3. Landing** | Three-way conflict resolution, rebase, live agent status, Eclipse keymap | Multi-agent work can be finished without leaving Hexcomb. Conflict resolution and live agent status are built, because people who run several agents need them first |
| **4. Code intelligence** | Two levels: definitions, usages, outlines and syntax errors for every project at once, and a language's own tool for those who want exact answers. [The plan](code-intelligence.md) | Memory limits still hold with language support on. The first level is built, because it helps with reviewing |
| **5. More kinds of files** | Looking into SQLite databases and Excel files, above all to see what an agent changed in them | It is built. We don't plan to show other kinds of files, such as PDFs or Word documents |

Getting people to try stage 1 doesn't have to wait for Windows, or the other way round. Both can go on at once.

These are stages, not dates.

### Why there is no desktop app

We dropped the plan for one on December 24, 2026. The terminal app works with a mouse, runs on a server as well as on a laptop, and needs far less memory and maintenance than a second app would. Once it runs on Windows too, it covers every system we care about.

The price is that Hexcomb is limited to what terminals can show. Text has one size, and Markdown preview will be formatted text rather than a real page.

### Databases

Hexcomb only looks into SQLite databases, because those are files in the project like any other. Connecting to database servers is a different job with its own needs, so it would be a separate product.

## What we promise

- **Light, and provably so.** Memory limits are automated tests. A change that breaks one doesn't ship.
- **Complete from the first launch.** The core job needs no plugins.
- **Safe with your repository.** Hexcomb asks before anything that is hard to undo, and never runs code from a project just because you opened it.
- **Private.** No usage tracking. We learn from conversations, issues and our own daily use.

## How we'll tell the story

Each stage should give us one moment worth filming. For stage 1 it is this: *three agents have just finished, and one person reviews and lands all of it from the keyboard, on an old 4 GB laptop.* If that isn't impressive on screen, the version isn't ready.

## What would change this plan

- **Fresh or Lenz gets there first.** If either one matches this flow at the quality we are aiming for, we reconsider what Hexcomb adds.
- **People review elsewhere.** If early users go back to their old tools for review, the core idea is wrong, and we fix that before adding anything.
- **The need shifts.** If agents become reliable enough that developers stop reading most changes, history and search matter more than review.

## Sources

[Fresh](https://github.com/sinelaw/fresh) and its [Git guide](https://github.com/sinelaw/fresh/blob/master/docs/features/git.md) · [tuicr](https://github.com/agavra/tuicr) · [Lenz](https://github.com/aantoniadis/lenz) · [TermIDE](https://github.com/termide/termide) · [Kyde](https://github.com/kyle-ssg/kyde)
