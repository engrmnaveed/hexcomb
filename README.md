<p>
<img src="docs/images/readme/hero.png" alt="Hexcomb. Review what your coding agents did, and land it, without leaving the chat. Beside Claude and Codex, in their desktop apps or in any terminal." width="100%">
</p>

[![Version](https://img.shields.io/github/v/release/engrmnaveed/hexcomb?label=version&style=flat-square&labelColor=101114&color=f5b83d)](https://github.com/engrmnaveed/hexcomb/releases/latest) [![Runs on macOS, Linux and Windows](https://img.shields.io/badge/runs%20on-macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-f5b83d?style=flat-square&labelColor=101114&color=f5b83d)](#what-you-need) [![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-f5b83d?style=flat-square&labelColor=101114&color=f5b83d)](LICENSE)

Hexcomb brings side-by-side diffs, a branch graph and history to wherever you talk to your agents: beside the chat in the desktop apps of Claude and Codex, or in any terminal. It covers all of your agents' work at once. **Everything works with the keyboard alone.** If you have a mouse, it works too, and makes some things quicker.

## Install

On **macOS and Linux**:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh
```

On **Windows**, in PowerShell:

```powershell
irm https://16xlabs.com/hexcomb.ps1 | iex
```

Then open a new terminal and **start it** in one of your projects:

```bash
hxc
```

That is short for `hexcomb`, which works too. The first time, it asks whether you trust the project.

**Do you use Claude or Codex?** The installer asks whether to add Hexcomb to it, so that it opens beside the chat. [More about that](#use-it-beside-claude-or-codex)

It needs no sudo and no administrator rights. [Other ways to install, updating and removing](#more-about-installing)

## Use it beside Claude or Codex

With its plugin, Hexcomb tells you when your agent has changed something, opens next to the chat, and hands your comments back.

If you use one of them, Hexcomb asks once whether to add the plugin: at the end of installing, or when you first use it. You can also do it yourself at any time, under **File › Use Beside Claude or Codex** or with this command:

```bash
hexcomb --connect
```

Then start a new chat in Claude. **Codex needs two more steps,** because it runs nothing from a plugin before you allow it:

1. Quit ChatGPT completely and open it again.
2. In a new chat, choose **Review hooks**, or open **Settings › Hooks**, and trust Hexcomb. In a terminal, Codex asks when it starts.

<details>
<summary><b>Adding the plugin by hand</b></summary>

**In the Claude desktop app:**

1. Click **+** next to the prompt and choose **Add plugins**. If you see **Plugins** instead, choose that and then **Browse plugins**.
2. Add the marketplace `engrmnaveed/hexcomb`.
3. Install **hexcomb** for your user account, and start a new chat.

**With Claude Code in a terminal:**

```bash
claude plugin install hexcomb --marketplace engrmnaveed/hexcomb
```

**With Codex:**

```bash
codex plugin marketplace add engrmnaveed/hexcomb
```

```bash
codex plugin add hexcomb@hexcomb
```

</details>

**From then on,** a line in the chat says when there are changes to review.

| | Claude | Codex |
|---|---|---|
| **Open Hexcomb** | **Review in Hexcomb** above the prompt, or `/hexcomb` | `hexcomb --review --from Codex` in the chat's terminal |
| **Comment on a line** | **C** in Hexcomb | **C** in Hexcomb |
| **Hand your comments over** | **Send to Claude** above the prompt | Type `$hexcomb` |

[The guide](docs/beside-your-agent.md) has the details, and says what the plugins do on your computer.

## See it work

<p>
<img src="docs/images/readme/demo.gif" alt="Hexcomb from start to finish: the list of all agents' work, marking changes as reviewed, commenting on a line, and merging a branch" width="100%">
</p>

> [!NOTE]
> **This is an early version,** and the first step towards one lean IDE for all kinds of projects, right in the terminal. It finds its way in code by names at once. It can tell you about wrong types if you let it use the language's own tool, so far for nine languages. [Where it is heading](docs/product-direction.md)

## What it does

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/readme/work.png" alt="The Review window: main and three agents, each with the number of changes still to review" width="100%">
<br><br><b>See all work waiting for you</b><br>
Every worktree and unmerged branch is in one list, with how many changes you haven't looked at yet.
<br><br>
</td>
<td width="50%" valign="top">
<img src="docs/images/readme/remembers.png" alt="A change marked as reviewed, and a newer one below it that waits for a look" width="100%">
<br><br><b>It remembers what you reviewed</b><br>
If an agent edits something you already approved, only that change comes back.
<br><br>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/readme/comments.png" alt="A comment under a line of code: Good. Can the message name the row too?" width="100%">
<br><br><b>Send comments back</b><br>
Write them on a line, then hand them all to your agent. <a href="#use-it-beside-claude-or-codex">With Claude and Codex</a>, they get there without copying.
<br><br>
</td>
<td width="50%" valign="top">
<img src="docs/images/readme/history.png" alt="The log, with a coloured graph of branches and merges" width="100%">
<br><br><b>Explore history</b><br>
A branch graph, side-by-side diffs, and filters by text, person, branch, date and path.
<br><br>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/readme/find.png" alt="Find in Files with 24 matches for the word limit" width="100%">
<br><br><b>Find anything</b><br>
Search file names, file contents and actions.
<br><br>
</td>
<td width="50%" valign="top">
<img src="docs/images/readme/finish.png" alt="The Commit window with one of two files ticked, and a message" width="100%">
<br><br><b>Finish the job</b><br>
Make small edits, commit whole files or single changes, merge, resolve conflicts, and push.
<br><br>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/readme/follow.png" alt="Usages of Tree: five places in two files" width="100%">
<br><br><b>Follow the code</b><br>
Go to a definition, find who uses it, and go back. It works at once, also in an agent's branch, with nothing to install.
<br><br>
</td>
<td width="50%" valign="top">
<img src="docs/images/readme/broken.png" alt="The Review window, with a red cross next to the agent and the file that has a syntax error" width="100%">
<br><br><b>See what is broken</b><br>
Syntax errors are marked while you type, and next to the agent that left them.
<br><br>
</td>
</tr>
</table>

**Languages:** Rust, TypeScript, JavaScript, Python, Go, Java, C, C++, Swift, PHP and shell scripts are part of Hexcomb. For Kotlin, Scala, C#, Ruby, Dart and SQL, it gets a small grammar by itself when a project needs it. [What works in which language](docs/interface.md#finding-your-way-in-code)

**Databases and spreadsheets:** SQLite databases and Excel files open like any other file, and a review shows which rows an agent changed in them. Hexcomb gets the small program that reads them when a project has such files. [How it works](docs/interface.md#databases-and-spreadsheets)

**Exact answers, if you want them:** in TypeScript, JavaScript, Python, PHP, Go, Swift, Rust, C and C++ projects, Hexcomb offers the language's own tool. It finds wrong types and unknown names while you type and while you review, and always the right definition. Nothing is downloaded or started before you say yes. [How it works](docs/interface.md#exact-answers-from-the-languages-own-tools)

## The keys to know

| Key | What it does |
|---|---|
| <kbd>Ctrl</kbd> <kbd>N</kbd> | Navigation mode: arrows choose a window, Enter goes in |
| <kbd>Ctrl</kbd> <kbd>N</kbd>, then <kbd>M</kbd> | The menu, which has every action |
| <kbd>F8</kbd> | Next change to review |
| <kbd>Space</kbd> | Mark it as reviewed and go on |
| <kbd>C</kbd> | Comment on the line |
| <kbd>Ctrl</kbd> <kbd>B</kbd> | Go to the definition, or from there to its usages |
| <kbd>Ctrl</kbd> <kbd>O</kbd> | Go back |
| <kbd>F1</kbd> | All keys that work in your terminal |
| <kbd>Ctrl</kbd> <kbd>Q</kbd> | Quit |

**You never need a mouse.** If you have one, you can also click, double-click and right-click as in any IDE, scroll with the wheel, and drag the borders to resize windows.

Most actions have more than one key, because terminals and other tools keep some for themselves. [The interface design](docs/interface.md) explains the choices and how to set your own.

**On a Mac,** Ghostty and kitty pass <kbd>Cmd</kbd> on, and Hexcomb then shows it: <kbd>Cmd</kbd> <kbd>S</kbd> saves, for example. Apple's Terminal keeps <kbd>Cmd</kbd> for itself, so it is <kbd>Ctrl</kbd> there. Pasting with <kbd>Cmd</kbd> <kbd>V</kbd> works everywhere.

## Safe by design

- **Opening a project runs nothing from it.** Until you trust it, you can look but not change anything with Git.
- **It uses your own Git for every change,** so your hooks, signing and settings apply.
- **It asks before anything that is hard to undo,** and keeps copies of files it rolls back.
- **It uses the network only** when you fetch, update or push, and to get the grammar for a language it doesn't have yet, or what reads databases and spreadsheets. It tells you when it does, and you can turn that off. The plugin for Claude or Codex comes only after you said yes, through their own command. A language's own tool comes only after you said yes, and some of them get the packages that your project needs. There is no tracking, and no checking for new versions.

## More about installing

### What you need

Git 2.38 or newer, on a 64-bit Intel, AMD or ARM computer. The [install guide](docs/installing.md) covers building it with Cargo, choosing a version or folder, and checking the download.

### Other ways

On macOS or Linux without curl, use wget:

```bash
wget -qO- https://16xlabs.com/hexcomb | sh
```

On Windows, in Command Prompt:

```bat
powershell -c "irm https://16xlabs.com/hexcomb.ps1 | iex"
```

If another program on your computer is already called `hxc`, the installer leaves it alone. Then use the full name:

```bash
hexcomb
```

### Update

Run the install command again.

### Remove

On macOS or Linux:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

On Windows, in PowerShell:

```powershell
& ([scriptblock]::Create((irm https://16xlabs.com/hexcomb.ps1))) -Uninstall
```

## For contributors

[The architecture](docs/architecture/README.md) explains how it is built and the rules it follows. To run all checks:

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Hexcomb is a 16xBrains project, built mainly by AI agents and licensed under [Apache-2.0](LICENSE).
