# Changes

## 0.9.2

- **Licences are complete, and much shorter to read.** `THIRD-PARTY-NOTICES.txt` in each download has every licence only once, which makes it five times shorter. It also has what was missing: the texts for some grammars, Rust's standard library and, on Linux, musl
- **Installing tries again if the download breaks off,** up to two more times, on all systems. Until now, you usually had to start over

## 0.9.1

- **See who uses a changed function.** If your agent changes how a function is called, a line above it says how many places use it, and how many of them your agent didn't change. **Ctrl+U** lists them, and **C** comments on one. It also says if a function is gone and somebody still uses it. It is yellow only if a call certainly doesn't fit any more, and grey otherwise
- **Find Usages on a method in Rust,** right where it is defined, finds it in all files now. It stopped at the end of its type
- **On Windows, saving and replacing no longer cover what an agent writes at the same moment.** While Hexcomb puts the new version in place, nobody else can write into the old one. If another program is writing already, Hexcomb waits a moment, and then asks

## 0.9.0

Hexcomb is a lean IDE in the terminal, and now it has the basics that were still missing.

- **Create, rename, move and delete files** in the Project window: **+** for a new one, **Shift+F6** to rename or move, **Delete** to delete. Open files go along with everything you haven't saved
- **Find and replace,** in the open file and in the whole project, with **Ctrl+Shift+R**, from the Edit menu, or with **Ctrl+R** from Find in Files. You see every line before anything changes, and can leave some out
- **Ctrl+Z in the Project window** takes all of that back. Hexcomb keeps what you delete, and a copy of what you replace, for 30 days
- **Saving no longer covers what an agent writes at the same moment** on macOS and Linux. Until now, a line could get lost if an agent wrote into the same file within a few thousandths of a second. On Windows, this moment is much shorter than before, and the next version is to close it
- **Patterns with `$` and `^`** work in files with Windows line ends too
- **Hexcomb starts with your project's files,** also if your agents have work waiting. The bottom line says so then, and the dot on the Review window appears without opening it
- **Files that your agents make or remove** show up in the Project window and in Go to File by themselves. Before, you had to reload
- **Ctrl+A** selects everything in every field that you can type in, and a bracket that closes a block moves back to where the block began
- **The bottom line** no longer runs into itself while an agent works
- **`hexcomb --disconnect`** also takes Hexcomb's list of plugins out of Claude and Codex, unless another plugin comes from it
- **Removing Hexcomb on Windows** waits a moment if a virus scanner still holds the program, as installing it already did
- **Macros in Swift** are in the outline, and Go to Definition finds them
- **Under the hood,** the large files of code are split up, and what was one tangle is now separate windows with clear borders. That changes nothing you can see, and makes the next steps quicker

## 0.8.7

This version only fixes a security problem. Please update, above all if you open projects that others have sent you or that you have unpacked from an archive.

- **Trust stays with the project that you gave it to.** A folder could claim to belong to a project that you trust, and Hexcomb believed it without asking. Now the project itself has to know the folder. Your agents' folders go on without a question, as before
- **A folder that names another project's files** opens without Git. And if a worktree is gone, a repository of somebody else in its place no longer counts as part of your project
- **You may be asked once more** whether you trust a folder if its Git folder lies somewhere else, or if you have moved a worktree without Git

## 0.8.6

This version comes from an audit of all of Hexcomb. It fixes what was found.

- **Nothing you wrote gets lost:** a file with very deeply nested code, or with unusual spaces where you comment lines out, could end Hexcomb with everything that wasn't saved. Two windows, or a window and a plugin, that saved in the same moment could lose marks and comments. A commit message that can't be kept, or a damaged notes file, is no longer passed over in silence
- **A mistake stays small:** if something breaks off in the background, Hexcomb says so and everything else goes on. Before, all later work of the same kind stopped without a word
- **Databases need less memory:** a small damaged database could use more than 6 GB. A database that another program changes at the same moment is never shown half old and half new. Hexcomb gets the new version of its helper by itself
- **It no longer waits unseen:** with its output in a file or a pipe, for example when an agent starts it, Hexcomb could run without a picture and never end. Now it says that it needs a terminal
- **It keeps out of your agents' way:** looking at a project no longer writes Git's index
- **Comments for Claude** count as sent only if Claude got them, and those that were left out of a prompt are offered again
- **Finding the usages of a local name** in a long file takes a moment instead of up to 30 seconds
- **Fewer wrong errors:** in shell scripts, one missing `fi` no longer marks every `case`. When a helper for a language crashes, Hexcomb no longer says that there are no errors
- **The log** opens its filter with **Ctrl+F** at once, and keeps its place when an agent commits
- **`hexcomb --status`** says so if it can't compare, instead of reporting no changes
- **On Windows,** updating and removing work while Hexcomb runs, and if an update fails, the version from before stays
- **[How Hexcomb works inside](docs/architecture/README.md)** is described on pages of its own, with diagrams

## 0.8.5

**Please update.** This version closes a security gap that all versions before it have.

- **What was wrong:** Hexcomb promises that nothing from a project runs until you trust it. A project whose Git settings were prepared for it could still start a program, before you had answered the question. The plugins for Claude and Codex ask about the current folder by themselves, so they could set it off too
- **Who could be affected:** whoever opened a project folder that someone else had prepared, such as an unpacked archive or a shared folder. A normal clone is safe, unless Hexcomb is started in a subfolder of it that was prepared as a repository of its own. We know of no case where this was used
- **What is different now:** on macOS and Linux, the system itself keeps Git from starting any program until you trust the project. On every system, Hexcomb also switches off whatever the project's settings could start, each time and for the very folder it asks about. If it can't, it doesn't ask Git at all
- **What you may notice:** before you trust a project, changes in submodules aren't listed, and in a partial clone a renamed file can show as one deleted and one new

## 0.8.4

- **Removing Hexcomb can no longer damage your shell settings:** with a nearly full disk, or an unusual character in a file such as `.zshrc` or `.bashrc`, the uninstaller could cut the file short. Now it takes out exactly its own line, checks the result before it writes anything, and otherwise leaves the file alone and says so
- **Other programs stay reachable:** if other programs are in the same folder as Hexcomb, the folder stays on your PATH when you remove Hexcomb
- **Installing goes on when a shell file can't be changed,** and says which line to add
- **On Windows,** the installer no longer undoes a change that another installer made to your PATH during the download
- **Command on a Mac:** in Ghostty and kitty, Hexcomb now shows and uses Cmd for every key that the terminal passes on, such as **Cmd+S** and **Cmd+X**. Most other terminals keep Cmd for themselves, so Hexcomb shows Ctrl there, and **F1** says why

## 0.8.3

- **Hexcomb offers itself to Claude and Codex:** if you use one of them, the installer and Hexcomb ask once whether to add the plugin, and set it up when you say yes. It is enough to have their desktop app, and if you use both, you can choose one. If you say no, you find it under **File › Use Beside Claude or Codex**, or as `hexcomb --connect`. `hexcomb --disconnect` takes the plugin out again, and so does uninstalling Hexcomb

## 0.8.2

- **Edit while you compare:** your own side of a comparison is a text you can change. Click into it, or press **E** or **Enter**, and type. The comparison follows along, **Ctrl+S** saves and **Esc** ends editing. It works for your own changes and in an agent's folder
- **Roll back a single change:** each change has an arrow, **»**, that puts the committed lines back and leaves the other changes alone. **R** or **Ctrl+Alt+Z** does the same for the change you are on, and **Ctrl+Z** brings it back. If the change was ticked for the next commit, it is unticked as well
- **Beside Claude Code:** a plugin offers a review after Claude has changed something. In the desktop app, one click opens Hexcomb in the Terminal panel next to the chat. In a terminal, `/hexcomb` opens it and brings you back when you quit. Comments you write go to Claude together, once, and then say **✓ sent**. [How to get it](docs/beside-your-agent.md)
- **Beside Codex:** a plugin says when there are changes to review, and `$hexcomb` in the chat gives Codex all your new comments
- **See who works and who waits:** with these plugins, the Review window shows which agent is working, which one waits for you and what for, and how long ago one finished
- **For other agents and scripts:** `hexcomb --review` starts with what changed in a folder, `hexcomb --status` prints what waits there, with your new comments, as JSON, and `hexcomb --agent` shows what an agent is doing
- **Only what is really new:** the Review window now also looks at `origin/main` to find out where an agent's work begins. Before, everything that was merged since you last updated your own `main` counted as the agent's

## 0.8.0

- **SQLite databases and Excel files:** open them like any other file, and see which rows, columns and sheets changed, in your own work, in an agent's and in every commit. Enter shows a whole row, also with what its values were before. You can mark changes as reviewed and write comments on rows. Hexcomb only looks: it never changes these files, and a database that is in use isn't disturbed. What reads them is a small program of 2 MB, which Hexcomb gets by itself when a project has such files
- **Renamed:** **View › Download Grammars On or Off** is now **View › Automatic Downloads On or Off**, because it covers this program as well
- **Fixed:** Hexcomb could crash when you clicked a word in a comparison and then switched between one and two columns

## 0.7.0

- **Exact answers for C and C++:** Hexcomb offers clangd in projects that have a `compile_commands.json`, which CMake, Meson and others write. It finds wrong types and unknown names, also in an agent's folder that has never been built, and leaves no files in your project. See **View › Language Tools**

## 0.6.1

- **Installing shows what happens:** each step with a tick, a progress bar while it downloads, and what to do next in plain words. If something goes wrong, it says what to try. An update says from which version to which, and where to read what is new. In scripts and logs, it stays with a few plain lines

## 0.6.0

- **Exact answers for Rust:** Hexcomb offers rust-analyzer in its lightest form. It finds wrong types and unknown names without building your project, and it changes neither your project nor your Rust. See **View › Language Tools**

## 0.5.0

- **Exact answers for TypeScript, JavaScript, Python, PHP, Go and Swift:** Hexcomb offers the languages' own tools when a project could use them. They show wrong types and unknown names while you type and while you review, and always find the right definition and all usages. Nothing is downloaded or started before you say yes. Go's tool is built by your own Go, and Swift's comes with Swift. See **View › Language Tools**

## 0.4.0

- **Code:** go to the definition of a name, find its usages, and go back again, also while reviewing an agent's work. It goes by names, so it works at once in every project and needs nothing installed
- **More languages:** Kotlin, Scala, C#, Ruby, Dart, SQL, GraphQL, Prisma and Cypher. Hexcomb downloads their grammars by itself when a project needs them, tells you when it does, and keeps them for all projects. You can turn that off with **View › Download Grammars On or Off**
- **File structure:** a list of what a file contains, for all programming languages Hexcomb knows and Markdown
- **Syntax errors** are marked while you type and in everything you review. The Review window shows which agent left a file broken
- **Background tasks:** the bottom line says what is loading, also when it is several things, and a list lets you stop some of them
- **History:** long lines in the graph are cut, with an arrow at each end, so many branches side by side stay narrow. Click an arrow to jump to its other end. With the keyboard, Right and Left follow the lines, Shift+Right goes to a merged branch, and Backspace takes you back
- **Search results:** in a narrow window, long lines now start later, so that you can always see what was found

## 0.3.0

- **Conflicts:** when both sides changed the same lines, Hexcomb now helps you resolve them. A merge window shows both versions and the result, and single keys take yours, theirs or both. You can also write a part yourself, and cancel the merge at any time

## 0.2.0

- **Windows:** Hexcomb runs in Windows Terminal, PowerShell and Command Prompt, with an installer of its own
- **Short name:** `hxc` starts Hexcomb too, unless something else on your computer uses that name
- **Fixed:** a double click could open the row next to the one you clicked, when the windows changed their sizes

## 0.1.0

The first version.

- **Review:** all worktrees and unmerged branches in one list, with marks that follow each change and comments you can copy for an agent
- **History:** a branch graph, side-by-side comparisons, and filters by text, person, branch, date and path
- **Search:** files, text in files, and every action
- **Finishing the job:** small edits, committing whole files or single changes, merging and pushing
- **Keyboard:** everything works with it alone, through navigation and menu modes and more than one key for most actions
- **Mouse:** works too, if you have one: clicking, scrolling, selecting text, and resizing windows by their borders
- **Installing:** one command for macOS and Linux
