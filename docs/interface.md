# Hexcomb interface

*December 25, 2026. Everything on this page works today unless it says otherwise.*

## The idea in short

Someone who knows a JetBrains IDE should feel at home in Hexcomb within a minute, and never need a mouse. If there is one, it works as well and makes some things quicker.

1. **Look and behave like JetBrains.** The same windows in the same places, with the same names and habits.
2. **Everything works with the keyboard alone.** Two modes make that easy to learn: one to move around, one for the menu. A mouse is an extra, never a requirement.
3. **The screen shows the keys.** It only shows keys that your terminal can deliver.
4. **Esc always steps out.** Nobody should ever feel stuck.

![Reviewing a change](images/main.png)

*A made-up project.*

## The layout

| JetBrains | Hexcomb |
|---|---|
| Windows on the left share one place: Project (1) and Commit (0) | The same, plus **Review (2)**, which is Hexcomb's own |
| Editor with tabs in the middle | The same. Comparisons open here too |
| Git window along the bottom (9) | The same four parts: branches, log with graph, changed files, commit details |
| Icon strip on the left edge | The same, with each window's number. A dot means something is waiting there |
| Main menu behind the ☰ button | The same. Opening it replaces the top bar with the menus |
| Path and position along the bottom | The same, plus the keys that are useful right now |

**Hexcomb starts with the project's files.** If your agents have work waiting, the bottom line says so, and the Review window's icon has a dot.

**On a smaller terminal,** Hexcomb shows fewer windows at once instead of squeezing them all in. The one you are using is always visible, and moving towards a hidden one brings it back.

## Navigation mode

Press **Ctrl+N**. The current window gets a bright frame and everything else dims.

![Navigation mode pointing at the log](images/navigation.png)

| Key | What it does |
|---|---|
| Arrows, Tab | Point at another window |
| Enter | Go into it and leave the mode |
| Esc | Leave the mode and stay where you were |
| 1, 2, 0, 9 | Go straight to Project, Review, Commit or Git |
| E | Go to the editor |
| M | Open the menu |
| / and F | Find a file by name, or text in files |
| A | Find any action by name |
| R | Recent files |
| S | Structure of the open file |
| T | What is going on in the background |
| . | Actions for this window |
| Z, X | Fill the screen with this area, or hide the window |
| + and - | Make this window bigger or smaller |
| ? and Q | Show all keys, or quit |

## The menu

Press **Ctrl+N, then M**, which works everywhere. **Ctrl+M**, **F10** and **Alt+\\** open it directly where the terminal allows.

![The Git menu with a submenu open](images/menu.png)

Left and Right move between menus, Up and Down between items. Right opens a submenu and Left closes it. A letter jumps to the next item that starts with it. A newly opened menu has nothing highlighted, so Left and Right move freely without falling into a submenu.

Every action is in the menu with its shortcut beside it, so the menu also teaches the shortcuts. Dimmed items can't be used right now, and choosing one says why.

## Files and folders

In the Project window:

| Key | What it does |
|---|---|
| Enter | Opens a file, or a folder |
| + | Makes a file or a folder, inside the selected folder or beside the selected file. The name can have new folders in it, as in `water/plan.rs` |
| Shift+F6 | Renames it. With another folder in front of the name, it moves there |
| Delete, or Backspace | Deletes it, after a question |
| Ctrl+Z | Takes back the last of these steps, or a replacement in the project |

- **Nothing is simply gone.** What you delete moves to Hexcomb's own folder and stays there for 30 days. Ctrl+Z brings it back until you quit. After that, it is still in the folder `deleted`. [Where that is](architecture/data.md)
- **What others do shows by itself.** Files that your agents make or remove come and go within a few seconds.
- **Open files go along.** If you rename or move a file, its tab stays open, with everything you haven't saved.
- **Nothing is ever covered.** If a name is taken, Hexcomb says so, and you can type another one. If something else is in the place of a file that you bring back, it can go beside it. New files stay inside the project.
- **Code that uses a renamed file** isn't changed. With the language's own tool, it shows the errors at once.

## Finding and replacing

**Ctrl+F** finds in the open file, and **Ctrl+Shift+F** in all files. In navigation mode, F does that too.

**To replace something,** use **Ctrl+Shift+R** for the whole project and **Ctrl+Alt+R** for the open file. Both are also in the Edit menu, for terminals that don't pass these keys on. From Find in Files, **Ctrl+R** leads there too.

![Replacing a word in the project, with a preview for each line](images/replace.png)

- **You see every line before anything changes:** what goes, and right behind it what comes instead.
- **Tab goes from place to place:** what to find, what comes instead, the list, and the switches for capital letters, whole words and patterns.
- **In the list, Space leaves a line out,** and A all of them.
- **In a pattern,** `$1` stands for what the first pair of brackets found. Write `${1}` if a letter or a number follows.
- **In the open file,** it is one step that Ctrl+Z takes back, and nothing is saved yet.
- **In the project,** Hexcomb first copies every file that changes. Ctrl+Z in the Project window takes all of it back.
- **Some files are left alone,** and Hexcomb says which: those that have changed since the search, for example because an agent works on them, those that are only for reading, and those that aren't UTF-8 text.
- **If an agent works in a folder inside your project,** its lines are in the list, but not chosen. Space or A chooses them.

## Reviewing

1. **F8** opens the next change that needs a look, wherever it is.
2. **Space** marks it as reviewed and goes on to the next one. Pressing it again on a reviewed change takes the mark away.
3. **C** adds a comment to the line. It stays with that line as the file changes. If the line disappears, the comment moves to the top.
4. **Shift+F10** in the Review window offers the rest: mark a whole file, copy all comments for an agent, or merge the work.

The sign before a name says whose turn it is: **▶** means that an agent is working there, and **!** that it waits for you. This needs [a plugin for your agent](beside-your-agent.md).

Merging first checks for conflicts, and warns about changes that are not reviewed or not committed.

### Who uses a changed function

An agent changes how a function is called, and forgets a place that uses it. You wouldn't see that place in a comparison, because nothing changed there. So Hexcomb says it above the function.

![A changed function, and the list of the places that use it. Two of them were not changed](images/changed-usages.png)

| What you see | What it means |
|---|---|
| **3 usages, 2 of them not changed,** in yellow | At least one of these two certainly doesn't fit any more: it gives fewer or more inputs than the function takes now. The list marks it with **!** |
| **Gone, but still used in 1 place,** in yellow | The function was removed or renamed, and somebody still calls it |
| The same in grey | The inputs or the result changed, for example a type, but Hexcomb can't tell whether that matters to the others |
| **3 usages,** in grey | Only the inside of the function changed |
| **About 3 usages,** in grey | Hexcomb found them by name, and some may mean something else, for example because two types have a method with this name |
| Nothing | Nobody uses it, it is new, or Hexcomb doesn't know this way of making a function, such as constructors |

- **Ctrl+U** or a click on the line lists the places, with those that weren't changed on top. **Enter** opens one, and **Ctrl+O** leads back to the change.
- **C** in the list writes a comment on a place, also in a file that your agent hasn't touched. The agent gets it like any other.
- **Yellow is only for what is certain,** so it is worth a look every time. Grey can still be a forgotten place, because Hexcomb compares numbers and names, and no types. A [language's own tool](#exact-answers-from-the-languages-own-tools) knows the types too.
- **Yellow works in** Rust, TypeScript, JavaScript, Python, Go, Java, C, C++, Swift and PHP. In other languages, the line is always grey.
- **It keeps up.** If your agent sees to a forgotten place, the line follows a moment later.
- **The Commit window has it too,** for your own changes.

## Resolving conflicts

If both sides changed the same lines, choose **Merge and Resolve**. Hexcomb starts the merge and opens the first file that needs you.

![The merge window with one conflict answered and one left](images/merge.png)

Your version is on the left and theirs on the right. The result grows in the middle. What only one side changed is already in it, so only the real conflicts are left for you.

| Key | What it does |
|---|---|
| **Y** | Take yours |
| **T** | Take theirs |
| **B** | Take both. Press it again to turn the order round |
| **E** or **F4** | Write this part yourself, starting from both versions |
| The same key again, or **Ctrl+Z** | Take the answer back |
| **F8** | Next conflict without an answer |
| **F7** and **Shift+F7** | Next and previous difference, also those that were taken over by themselves |
| **Ctrl+S** | Save the result and go on to the next file |
| **U** | One column instead of three. A narrow window does this by itself |

- **One answer leads to the next.** After the last one, Hexcomb offers to save the file, then opens the next, and in the end offers to finish the merge.
- **With a mouse,** click the arrows between the columns. A right click shows everything else.
- **Files without lines to choose from,** such as pictures or a file that one side deleted, are kept or taken as a whole. **Shift+F10** in the Commit window does the same for any file.
- **You can stop at any time.** The top bar shows a merge that is waiting, also when it was started outside Hexcomb. **Git › Cancel the Merge** puts everything back as it was before.
- **Nothing gets lost.** If someone already edited the file by hand, Hexcomb keeps a copy before it saves your result.

## Finding your way in code

| Key | What it does |
|---|---|
| **Ctrl+B** or **F12** | Go to the definition of the name under the cursor. On a definition, it lists who uses it |
| **Alt+F7** or **Ctrl+U** | Find all usages |
| **Ctrl+Alt+Left** or **Ctrl+O** | Go back to where you were, as often as you like |
| **Ctrl+Alt+Right** or **Ctrl+]** | And forward again |
| **Ctrl+F12** or **Ctrl+L** | Show what the file contains, and go to a part of it |
| **F2** and **Shift+F2** | Next and previous error |

![Usages of a name](images/usages.png)

- **It also works while reviewing.** On a line of a comparison, Hexcomb asks which name you mean. It then looks in that agent's folder, or in the branch itself if it isn't checked out anywhere.
- **If several places could be meant,** a list opens with the most likely one first. Type part of a file name or of the code to narrow it down.
- **It goes by names, not by types.** That works in every project at once, but it can be wrong. Hexcomb says so when only the name speaks for a place, and one key takes you back.
- **It knows what comes from outside.** For a name from a library, it says which one, instead of showing something else with the same name.
- **With a mouse,** hold Ctrl and click a name, or Option on a Mac. A right click offers the same.

It works in Rust, TypeScript, JavaScript, Python, Go, Java, C, C++, Swift, PHP and shell scripts. Markdown files have an outline too.

**Kotlin, Scala, C#, Ruby, Dart and SQL** work the same way, but their grammars aren't part of Hexcomb. When a project has such files, Hexcomb gets the grammar in the background, 1 to 2 MB each, and only once for all projects. The files open at once and stay plain until then. **View › Automatic Downloads On or Off** stops that.

### Syntax errors

![An agent's work with a syntax error](images/errors.png)

Hexcomb marks what breaks the rules of a language while you type, and in everything you review. A red ✗ in the Review window says that an agent left a file broken.

- **What was in the last commit already is only marked in grey.** Committed code works, so Hexcomb is most likely the one who doesn't know something.
- **C, C++, HTML and Markdown get no marks** from Hexcomb itself. Macros and templates make correct files look wrong there. In CSS and Swift, only forgotten brackets are marked.

### Exact answers from the languages' own tools

For TypeScript, JavaScript, Python, PHP, Go, Swift, Rust, C and C++.

![Wrong types, marked in the code](images/types.png)

What Hexcomb does by itself goes by names. The languages' own tools also know types: they see that a number is used as a text, that a name doesn't exist, or that an import is never used, and they always find the right definition.

- **Hexcomb notices when they would help,** and offers them once in the corner of the screen. The offer says who makes the tool and how large it is. It doesn't block anything, and nothing is downloaded or started before you say yes.
- **Your answer is one key away.** A word at the top of the screen shows how things stand, such as `Python tool: off` or `TypeScript ✓ 145 MB`. Click it, or press **Ctrl+N, then L**, to turn a tool on or off in this project.
- **If the project or your computer has the tool already,** Hexcomb uses that one.
- **Errors are red, warnings yellow,** and code that nothing uses fades. All of this follows your typing, and also what agents change in other files.
- **It works in an agent's folder too,** and in comparisons with one. If the packages of the project aren't installed there, only certain errors are shown.
- **It takes memory only while you work.** A tool starts with the first file that needs it. It stops after 15 minutes without a key, and comes back with the next one.

In Python and PHP, only what is almost certainly wrong counts as an error, such as an unknown name. Types that don't fit are warnings. If the project has settings for `ty` or PHPantom, those count instead.

**Go and Swift** are a little different, because their tools need the language itself:

- **Go** must be installed. Your own Go downloads the tool and builds it, about 37 MB. If your Go is older than 1.27, it first gets a newer one for this, another 69 MB. The project needs a `go.mod`.
- **Swift's** tool comes with Swift, so on a Mac with Apple's developer tools there is nothing to download. It works for packages, which have a `Package.swift`, and not for apps made with Xcode. Building runs code of the project, so Hexcomb offers this only in Git projects that you trust. The first time, it builds the package, which can take minutes. It does that in a folder of Hexcomb's own, so nothing appears in your project. Older versions, such as 6.1, find errors and definitions but don't list usages, so those are found by name. We tried it on Macs only, not yet on Linux and Windows.
- **While they read the project,** the word at the top says so. Until they are done, usages are found by name.
- **Both download what the project depends on,** as Go and Swift always do.

**Rust** needs Cargo and a `Cargo.toml`, and a Git project that you trust. Hexcomb uses rust-analyzer in its lightest form:

- **It only reads.** Nothing is built and no program of the project runs, so your computer stays free for the real build.
- **It doesn't know code that macros write,** such as what `#[derive(Serialize)]` adds. Hexcomb leaves out the errors that come from that. The compiler still has the last word.
- **It needs Rust's own source code,** about 10 MB. If that isn't installed, Hexcomb keeps a copy in its own folder. Your Rust stays as it is.
- **It takes a lot of memory:** about 620 MB even for a small project, because the standard library alone needs that much.
- **Your `Cargo.lock` stays as it is.** Rust older than 1.97 can't look packages up without writing one. If your project has none, there are definitions and usages then, but no errors.

**C and C++** need to know how each file is compiled, and a Git project that you trust:

- **This stands in a file called `compile_commands.json`.** CMake writes it with `-DCMAKE_EXPORT_COMPILE_COMMANDS=ON`, and Meson always does. Hexcomb looks for it at the top and in folders for the build, and offers the tool as soon as it is there.
- **The tool is clangd.** Macs have it with Apple's developer tools. For Linux it is a download of 118 MB and for Windows of 30 MB, both for Intel and AMD only. On ARM, Hexcomb uses the one of your system, if there is one.
- **An agent's folder needs no build of its own.** Hexcomb takes the project's and changes the paths.
- **In headers it is careful.** Many work only after another header. If something looks unknown there, Hexcomb shows no errors in that file at all.
- **clangd's notes** go into a folder of Hexcomb's own, not into your project.

## Databases and spreadsheets

![What an agent changed in a database](images/tables.png)

SQLite databases and Excel files (`.xlsx`, `.xlsm`, `.xlsb` and `.xls`) open like any other file. A comparison shows only the tables that differ, and in them the rows that changed, with a few around them. That works in the Review window, in the Commit window and for every commit in the log.

| Key | What it does |
|---|---|
| **Enter** on a row | Show all of it, with long values in full. In a comparison, values that changed stand below what they were |
| **Left** and **Right**, in that window | The row before or after |
| **Enter** on “more rows” | Show more of a large table |
| **Ctrl+F12** or **Ctrl+L** | List the tables or sheets, and go to one |
| **Ctrl+G** | Go to a row by its number |
| **F4**, in a comparison | Go to the same row in the file |

- **Hexcomb only looks.** It never changes these files, and nothing in them can start a program.
- **A database in use isn't disturbed.** What another program has saved is shown, even if it isn't in the main file yet. A comparison shows the file as Git sees it, and says if there is something newer.
- **Rows are matched by their key,** so a new row at the top doesn't make all others look changed. Tables without a key and sheets are compared like the lines of a text.
- **A new column is told once.** Rows count as changed only if they have something in it other than the default.
- **Reviewing works as it does for code:** mark changes, and only what changes afterwards comes back. A comment for an agent names the table and the row.
- **They are committed as a whole,** because Git can't store half of a database.
- **How a database is made** counts too: changed tables, indexes, views and triggers come first. In a spreadsheet, the formulas and macros are compared as well.

**Large files:** a table shows its first 400 and last 100 rows until you ask for more, or fewer if there are many tables. A comparison lists up to 500 changed rows per table and counts the rest. Files over 100 MB open, but can't be compared.

**What reads them is a program of its own,** 2 MB to download. Hexcomb gets it in the background when a project has such files, and only once for all projects. **View › Automatic Downloads On or Off** stops that. Then Hexcomb asks when you open such a file.

## What is loading

Anything slow happens in the background, and you can go on working. If it takes longer than a moment, the bottom line says what it is, also when it is several things. Click it, or press **Ctrl+N, then T**, for a list. There you can stop what can be stopped, and try a download again that didn't work.

## Committing

![The Commit window](images/commit.png)

**Space** ticks a file. To commit only part of one, press **Enter** to compare it, then **Space** on each change. **Tab** goes on to the message and the buttons.

### Changing something while you compare

![A comparison with an arrow beside each change](images/rollback.png)

The committed version is on the left, and your own file on the right. The right side can be changed without leaving the comparison.

| Key | What it does |
|---|---|
| **R**, **Ctrl+Alt+Z**, or a click on **»** | Roll back this change only. The committed lines take its place, and that is saved at once |
| **Ctrl+Z** and **Ctrl+Shift+Z** | Bring it back, or roll it back again |
| **E**, **Enter**, or a click in the text | Edit your side. What differs is marked as you type |
| **Ctrl+S** | Save what you typed |
| **Esc** | Stop editing, so that single keys such as **Space** and **U** mean what they usually do |
| **F4** | Open the file in a tab of its own |

- **A ticked change that you roll back is unticked too,** so it can't end up in the next commit.
- **If someone else has changed the file,** Hexcomb shows that first and rolls back nothing. If you have unsaved changes, it asks which version to keep.
- **In the Review window** the same works for work that has a folder. A click only chooses a line there, because you are more likely to comment on it than to change it.
- **A new file has no arrows,** because all of it is one change. Roll it back in the Commit window. History can't be changed.

## Inside any window

- **Typing letters** in a list jumps to a match, as in JetBrains. Up and Down then go to the next one.
- **In the log**, Right goes to the commit that this one was made from, and Left to the one made from it. Shift+Right goes to the branch that a merge brought in, and Backspace returns to where you were.
- **An arrow in the graph**, ↓ or ↑, stands for a line that leads far away. The bottom line says to which commit.
- **Enter** goes one step deeper: from a commit, to its files, to the differences in a file.
- **Esc** steps out one level at a time: it clears the search, then leaves full screen, then returns to the editor, then opens navigation mode.

## With a mouse

Nothing in Hexcomb needs a mouse. If you have one, it works the way you'd expect from an IDE, and some things are quicker with it, such as resizing windows or jumping to a line you can see:

| Do this | To |
|---|---|
| Click | Use a window, choose something in it, or put the cursor in text |
| Double-click | Open what you clicked. In text, select a word, and with a third click the line |
| Right-click | See what can be done with it |
| Turn the wheel | Scroll what is under the pointer. Your place in the list doesn't change. With Shift, scroll sideways |
| Drag a border | Make a window larger or smaller. Hexcomb remembers the sizes |
| Click an icon on the left edge | Open or hide that window |
| Double-click a window's title or a tab | Fill the screen with it, and back |
| Click an arrow in the graph | Go to the commit at the other end of the line |
| Click a name with Ctrl held, or Option on a Mac | Go to its definition |
| Click the mark beside a change | Mark it as reviewed, or tick it for the commit |
| Click the arrow **»** beside a change | Roll it back |
| Drag over text | Select it |

**You don't have to turn anything on.** A terminal reports the mouse only when someone uses one, so on a machine without a mouse nothing changes. It also works over SSH, where the mouse is on your side and not on the server. The small × buttons for closing tabs and windows appear after you first use the mouse, so keyboard users never see them.

**Selecting text with the terminal itself** needs a key while the mouse works in Hexcomb: Shift in most terminals, Option in iTerm2, and Fn in Apple's Terminal. To give the mouse back to the terminal completely, choose **View › Mouse On or Off**.

## Why most actions have several keys

No simple key is free everywhere. We checked the default shortcuts of JetBrains IDEs, Apple Terminal, kitty, Ghostty, WezTerm, Alacritty, Windows Terminal, GNOME Terminal and zellij, and tested what each key really sends.

| Key | What we found | Our choice |
|---|---|---|
| **Ctrl+N** | Arrives in every terminal, and is not among the default shortcuts of any of those terminal apps. JetBrains uses it for Go to Class on Windows and Linux. zellij keeps it for itself | First choice for navigation |
| **F6** | Arrives in every terminal and is not among their default shortcuts either. JetBrains uses it for moving code, which Hexcomb doesn't do | Second key for navigation |
| **Cmd+N** | Opens a new window in Mac terminals | Can't be used |
| **Ctrl+M** | Older terminals send the same signal as for Enter, so no app can tell them apart | Menu, in newer terminals |
| **Cmd+M** | Minimises the window on a Mac | Can't be used |
| **F10** | The usual menu key, but GNOME Terminal keeps it for its own menu, and many Macs need the Fn key | Menu |
| **Alt+\\** | JetBrains' own key for this menu. On a Mac, Option types a character instead | Menu |
| **Ctrl+B** | JetBrains' key for going to a definition. tmux and zellij keep it for themselves, so F12 does the same | Definition |
| **Ctrl+Alt+Left** | JetBrains' key for going back. Some Linux desktops use it to change workspaces, and Mac terminals type something else | Back, and Ctrl+O works everywhere |
| **Alt+1 to Alt+9** | JetBrains' keys for its windows. GNOME Terminal uses them for its tabs, and Mac terminals type characters | Kept, and the plain numbers work in navigation mode |

### Command on a Mac

A program in a terminal only gets the keys that the terminal hands on. Most Mac terminals use Command for themselves, and Apple's Terminal has no way to pass it on at all. So Hexcomb shows Ctrl there, because that is what works.

- **Ghostty and kitty pass Command on,** except for the keys they use themselves. There, Hexcomb shows Cmd+S, Cmd+X, Cmd+B and so on. A key that they keep, such as Cmd+W for closing a window, stays Ctrl in Hexcomb.
- **Cmd+V pastes in every Mac terminal.** The terminal does that by itself.
- **Wherever Command arrives, it does the same as Ctrl,** also in a terminal where Hexcomb shows Ctrl, for example because you have set the terminal up for it.

Two rules follow from this, and tests check both:

- No key has two meanings in the same place.
- The whole path from review to merge works with only the keys that an old Mac terminal can send.

Hexcomb checks the terminal when it starts. **F1** lists the keys that will arrive.

### Choosing your own keys

Create `~/.config/hexcomb/keys.json`, or on Windows `%APPDATA%\hexcomb\keys.json`, and give any action a list of keys. Actions have the same names as in the menu:

```json
{
  "Navigation Mode": ["Ctrl+G", "F6"],
  "Next Change to Review": ["F8", "F9"]
}
```

## What differs from JetBrains

- **F8** goes to the next change to review. JetBrains uses it for debugging, which Hexcomb doesn't have.
- **Ctrl+P** finds a file, because Ctrl+Shift+N doesn't reach apps in older terminals.
- The complete JetBrains keymap and the Eclipse keymap are not here yet.
- We follow the layout and the habits, not the brand. Hexcomb has its own name, colours, icons and code. The honey colour marks whatever needs your attention.

## Still to settle

- How it feels to people who use JetBrains every day. This matters most.
- A light theme, and Markdown preview next to the text.
