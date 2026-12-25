<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-on-dark.svg">
    <img src="docs/brand/logo-on-light.svg" alt="Hexcomb" width="328" height="58">
  </picture>
</h1>

**Review what your coding agents did, and land it, without leaving the terminal.**

Hexcomb brings side-by-side diffs, a branch graph and history to your terminal, across all of your agents' work at once. Everything works with the keyboard alone. If you have a mouse, it works too, and makes some things quicker.

On **macOS and Linux**:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh
```

On **Windows**, in PowerShell:

```powershell
irm https://16xlabs.com/hexcomb.ps1 | iex
```

Then **start it** in one of your projects:

```bash
hxc
```

That is short for `hexcomb`, which works too. [More about installing](#install)

![Reviewing an agent's change in Hexcomb](docs/images/main.png)

This is an early version. It is the first step towards one lean IDE for all kinds of projects, right in the terminal, on every system. The [product direction](docs/product-direction.md) says where it is heading.

## What it does

- **Shows all work waiting for you.** Every worktree and unmerged branch is in one list, with how many changes you haven't looked at yet.
- **Remembers what you reviewed.** If an agent edits something you already approved, only that change comes back.
- **Carries your comments back.** Write them on a line, then copy them all in a form an agent can act on.
- **Explores history.** A branch graph, side-by-side diffs, and filters by text, person, branch, date and path.
- **Finds anything.** Search file names, file contents and actions.
- **Finishes the job.** Make small edits, commit whole files or single changes, merge and push.

It doesn't understand code yet, as a full IDE does: there is no go to definition, no completion and no debugger. It can't resolve merge conflicts either, but it tells you about them before it changes anything.

## Install

### macOS and Linux

Run this. It needs no sudo:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh
```

No curl? Use wget:

```bash
wget -qO- https://16xlabs.com/hexcomb | sh
```

### Windows

In **PowerShell**. It needs no administrator rights:

```powershell
irm https://16xlabs.com/hexcomb.ps1 | iex
```

In **Command Prompt**:

```bat
powershell -c "irm https://16xlabs.com/hexcomb.ps1 | iex"
```

### Start it with `hxc`

Open a new terminal, go to one of your projects, and type:

```bash
hxc
```

That is short for `hexcomb`. The full name does the same, and always works, even if another program on your computer is already called `hxc`:

```bash
hexcomb
```

The first time, Hexcomb asks whether you trust the project.

### Update or remove it

**To update,** run the install command again.

**To remove it** on macOS or Linux:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

**To remove it** on Windows, in PowerShell:

```powershell
& ([scriptblock]::Create((irm https://16xlabs.com/hexcomb.ps1))) -Uninstall
```

### What you need

Git 2.38 or newer, on a 64-bit Intel, AMD or ARM computer. [More about installing](docs/installing.md) covers building it with Cargo, choosing a version or folder, and checking the download.

## The keys to know

| Key | What it does |
|---|---|
| **Ctrl+N** | Navigation mode: arrows choose a window, Enter goes in |
| **Ctrl+N, then M** | The menu, which has every action |
| **F8** | Next change to review |
| **Space** | Mark it as reviewed and go on |
| **C** | Comment on the line |
| **F1** | All keys that work in your terminal |
| **Ctrl+Q** | Quit |

**You never need a mouse.** If you have one, you can also click, double-click and right-click as in any IDE, scroll with the wheel, and drag the borders to resize windows.

Most actions have more than one key, because terminals and other tools keep some for themselves. [The interface design](docs/interface.md) explains the choices and how to set your own.

## Safe by design

- Opening a project runs nothing from it. Until you trust it, you can look but not change anything with Git.
- Hexcomb uses your own Git for every change, so your hooks, signing and settings apply.
- It asks before anything that is hard to undo, and keeps copies of files it rolls back.
- It never uses the network unless you fetch, update or push. There is no tracking, and no checking for new versions.

## For contributors

[The architecture](docs/architecture.md) explains how it is built and the rules it follows. To run all checks:

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Hexcomb is a 16xBrains project, built mainly by AI agents and licensed under [Apache-2.0](LICENSE).
