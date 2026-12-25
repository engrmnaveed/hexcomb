# Hexcomb beside your coding agent

Hexcomb is not an agent and has no chat. It is where you check what an agent did, next to the chat you already use.

## Claude Code

You need Hexcomb 0.8.1 or newer on the same computer ([how to install it](installing.md)), and this plugin.

In the desktop app, click **+** next to the prompt, then **Plugins** and **Add marketplace**. Enter `engrmnaveed/hexcomb` and add the plugin **hexcomb**.

In a terminal:

```bash
claude plugin install hexcomb --marketplace engrmnaveed/hexcomb
```

### In the desktop app

1. After Claude has changed something, a line above the prompt says how many changes there are to review. If Claude only talked, nothing appears.
2. **Review in Hexcomb** opens Hexcomb in the app's Terminal panel beside the chat, on the first change that nobody has looked at. You can keep it open: it follows what Claude does.
3. Press **C** on a line to write a comment. While you write, the line above the prompt counts your comments.
4. **Send to Claude** sends them all, each with its file, its line and the code it is about. In Hexcomb they then say **✓ sent**, and nobody sends them twice.

**Later** hides the offer until Claude changes something else. `/hexcomb` opens Hexcomb at any time.

### In a terminal

`/hexcomb` gives Hexcomb the whole terminal, on the first change to review. **Ctrl+Q** brings you back to Claude Code. If you wrote comments, they are in the prompt already: read them, add to them, and press **Enter**.

Claude Code can't hand its terminal over on Windows. There, run `hexcomb --review` in another tab. Your comments still show up above the prompt.

### What it does on your computer

- It asks Hexcomb what waits for review when a session starts and after each turn of Claude. That only reads.
- It opens Hexcomb and sends comments only when you say so.
- It sends nothing anywhere else. Claude sees your comments and nothing else from Hexcomb.

To remove it:

```bash
claude plugin uninstall hexcomb
```

## Any other agent

In Hexcomb, **Copy Comments for an Agent** in the menu puts all comments of a branch on the clipboard, ready to paste.

A plugin or a script can do the same without the clipboard:

| Command | What it does |
|---|---|
| `hexcomb --review [folder]` | Opens Hexcomb on the first change to review in that folder |
| `hexcomb --status [folder]` | Prints what waits there, as JSON. It only reads |
| `hexcomb --sent <numbers> [folder]` | Notes that the agent has these comments now |

`--status` prints one line with these fields:

| Field | Meaning |
|---|---|
| `version` | `1`. It goes up if a field changes its meaning |
| `folder`, `branch` | The worktree, and its branch |
| `files`, `changes` | How many files differ, and in how many places |
| `to_review` | Changes that nobody has marked as reviewed |
| `print` | Different whenever a change comes, goes or becomes another one |
| `notes` | The file that is written with every mark and comment. Watch its time to know when to ask again |
| `comments` | The numbers of the comments that the agent hasn't seen |
| `text` | Those comments as one text for the agent, or nothing |

The plugin for Claude Code is built on these three commands and is a good example: [plugins/claude-code](../plugins/claude-code/hooks/register.tsx).
