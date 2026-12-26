# Hexcomb beside your coding agent

Hexcomb is not an agent and has no chat. It is where you check what an agent did, next to the chat you already use.

## Adding the plugin

You need Hexcomb on the same computer ([how to install it](installing.md)). From 0.8.3 on, it adds its plugin itself: if you use Claude or Codex, it asks once, at the end of installing or when you first use it. At any other time, choose **File › Use Beside Claude or Codex**, or run this:

```bash
hexcomb --connect
```

It uses the plugin commands of Claude and Codex, for your user account, and changes nothing before you say yes. Their desktop apps bring these commands with them, so you don't need Claude Code or Codex in the terminal. If you use both, you can choose one: `hexcomb --connect claude` or `hexcomb --connect codex`. Start a new chat afterwards. The next two parts also show how to do it by hand.

## Claude Code

By hand, in the desktop app:

1. Click **+** next to the prompt and choose **Add plugins**. If you see **Plugins** instead, choose that and then **Browse plugins**.
2. Add the marketplace `engrmnaveed/hexcomb`.
3. Install **hexcomb** for your user account, so that it works in all your projects, and start a new chat.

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

### See who works and who waits

With the plugin, the Review window shows what each Claude is doing, in every worktree of the project and in both the desktop app and the terminal:

![The Review window with three agents: one waits for the user, one is working and one has finished](images/agents.png)

| Sign | Meaning |
|---|---|
| **▶** | Claude is working, so more changes may come |
| **!** and **waits for you** | Claude can't go on without you. The line at the bottom says what it needs, wherever you are in Hexcomb |
| **◆** | A worktree where no Claude is working. If one has finished there, the line at the bottom says how long ago |

### What it does on your computer

- It asks Hexcomb what waits for review when a session starts and after each turn of Claude. That only reads.
- It tells Hexcomb when Claude starts, waits or finishes. Hexcomb keeps that in a small file in its own folder, and nowhere else.
- It opens Hexcomb and sends comments only when you say so.
- It sends nothing anywhere else. Claude sees your comments and nothing else from Hexcomb.

To remove it:

```bash
hexcomb --disconnect claude
```

## Codex

By hand:

```bash
codex plugin marketplace add engrmnaveed/hexcomb
```

```bash
codex plugin add hexcomb@hexcomb
```

Codex runs a plugin's hooks only after you have looked at them and trusted them. Quit ChatGPT completely and open it again first, so that it knows the plugin. Then choose **Review hooks** in a new chat, or open **Settings › Hooks**. In a terminal, Codex asks when it starts, or use `/hooks`. After an update that changes them, it asks again. If you aren't sure whether Codex may run them, `hexcomb --connect` tells you.

### In the desktop app

Every chat has a terminal of its own, which opens with **Ctrl+`**. Run this there, and Hexcomb is beside the chat:

```bash
hexcomb --review --from Codex
```

To have that as a button, add an **action** with this command to the project's local environment, in the app's settings. The button is then in the top bar.

1. When Codex has changed something, a note at the end of its answer says how many changes there are to review.
2. Review them in Hexcomb, and press **C** on a line to write a comment.
3. Type `$hexcomb` in the chat. Codex gets all your new comments with it, and you can add more words of your own. In Hexcomb they then say **✓ sent**.

### In a terminal

Keep Hexcomb open in a second tab with `hexcomb --review --from Codex`. The rest is the same.

The Review window shows for Codex, too, whether it is working or waits for you.

### What the plugin does on your computer

- It tells Hexcomb when Codex starts, waits, stops or ends. Hexcomb keeps that in a small file in its own folder, and nowhere else.
- When Codex stops, it asks Hexcomb what waits for review. That only reads.
- It gives your comments to Codex only when you type `$hexcomb`.

To remove it:

```bash
hexcomb --disconnect codex
```

## Any other agent

In Hexcomb, **Copy Comments for an Agent** in the menu puts all comments of a branch on the clipboard, ready to paste.

A plugin or a script can do the same without the clipboard:

| Command | What it does |
|---|---|
| `hexcomb --review [folder]` | Opens Hexcomb on the first change to review in that folder |
| `hexcomb --status [folder]` | Prints what waits there, as JSON. It only reads |
| `hexcomb --sent <numbers> [folder]` | Notes that the agent has these comments now |
| `hexcomb --hook --from <name>` | Does all of this for an agent that has hooks in the style of Codex and Claude Code: it reads the event from the standard input and answers it |
| `hexcomb --agent <state> [folder]` | Shows in the Review window what an agent does there: `working`, `waiting`, `done`, or `gone` when its session is over |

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

`--agent` takes a few more words:

| Option | Meaning |
|---|---|
| `--from <name>` | The agent's name, for the user |
| `--session <id>` | Which session it is, if several can work in one folder |
| `--why <text>` | With `waiting`: what the agent needs, such as `it asks for permission` |
| `--for <minutes>` | How long this is true if nothing else is said. Say it again before that. Without it, `working` is believed for 30 minutes and the others for 12 hours, so an agent that crashed doesn't seem to work for ever |

Both plugins are built on these commands and are good examples: [Claude Code](../plugins/claude-code/hooks/register.tsx) and [Codex](../plugins/codex/hooks/hooks.json).
