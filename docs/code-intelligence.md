# Code intelligence: the plan

*December 25, 2026. The built-in level and the grammars that download by themselves are part of 0.4.0. The tools for TypeScript, Python, PHP, Go and Swift are part of 0.5.0. Rust, in its lightest form, is part of 0.6.0. C and C++ are part of 0.7.0. With that, every language in the plan has its tool.*

## What it is for

In Hexcomb, people mostly read code that an agent wrote, and change a little of it themselves. So code intelligence has two jobs:

- **Finding your way.** Where is this defined? Who else uses it? That is the main question when an agent changed a function.
- **Seeing mistakes early,** above all in the small changes you make yourself, because no agent checks those.

Building, running and debugging stay out for good. Agents do that work, and those tools are most of what makes an IDE heavy. Completion while typing stays out for now.

## Two levels

| | Built in, always on | The language's own tool, by choice |
|---|---|---|
| **Gives you** | Syntax errors, an outline of each file, going to a definition and finding usages by name | Exact answers, wrong types, unknown names, missing imports, unused code |
| **Needs** | A grammar for each language. The common ones are inside Hexcomb, and it gets the others by itself | A tool for each language. Hexcomb offers it by itself, and downloads it only after you say yes |
| **Works on** | Any branch, even one that isn't checked out | The files in one folder |
| **In a project you don't trust** | Works, because it only reads | Never starts |

You never wait for the second level. The first one answers at once, and the answers become exact when the tool is ready.

## The built-in level

**It has no index.** Hexcomb reads only the files that contain a name, at the moment you ask. Our first trial read every file when a project was opened. That took up to 22 seconds and 131 MB, each time, and it was out of date as soon as an agent changed a file.

| | What it costs |
|---|---|
| **Disk** | The program grew by 0.35 MB |
| **When a project is opened** | Nothing |
| **Memory** | Nothing until you ask. In a test project, a list of 5,000 usages took 4 MB |
| **An answer in a small project** | 10 to 40 milliseconds in Hexcomb's own code |
| **An answer in a very large one** | About 2 seconds among 44,000 Rust files with 16 million lines. Very common names take longer there |

### How often it is right

TypeScript itself was the referee. We took 6,000 names at random from a private web app and compared our answers with TypeScript's:

| The name leads to | Right at once | First in a list | Further down in the list | Wrong place |
|---|---|---|---|---|
| **Another file** (1,188 names) | 76% | 5% | 17% | 2% |
| **The same file** (3,124 names) | 94% | 2% | under 1% | 0.1% |

- Variables inside functions were right in all 2,131 cases.
- **For 95% of the names that belong to a library** or to the browser, Hexcomb says so. For 5% it offers something of the project instead.
- About 3% of the names in the same file are missing in the table. They are mostly keys and attributes that lead nowhere else.
- This was one project in one language. The other languages have tests of their own, but no referee yet.

**What it can't do:** see wrong types, or follow a name through a type it doesn't know. Only the second level can.

### Syntax errors

A mark on correct code would be worse than no mark. So each grammar was tried on files that are known to work, 42,000 in all:

| | Files with a false error | Our choice |
|---|---|---|
| **TOML, YAML, JavaScript, JSON** | under 0.1% | Every error is marked |
| **TypeScript, Rust, Shell, Python** | 0.6% to 2.3%, mostly very new syntax | Every error is marked |
| **Java, Go, PHP** | None, but we had only 23 files | Every error is marked |
| **CSS, Swift** | 24% and 11% | Only forgotten brackets, which gave no false error |
| **C, C++** | 67%, because of macros | No marks |
| **HTML** | 8%, because of templates | No marks |

The number for Rust leaves out one generated library, whose style the grammar doesn't know.

**What the last commit already contained is marked in grey,** and never counted as new. That removes most of what is left.

We also took one bracket out of correct files, 15,000 times. Hexcomb noticed it in more than 90% of the cases in every language with enough samples, usually near the right line, because it looks at the indentation as people do.

## Which languages

**Inside Hexcomb, as today:** Rust, TypeScript, JavaScript, Python, Go, Java, C, C++, Swift, PHP, Bash and the usual web, data and text files. The program doesn't grow.

**Downloaded when a project needs them:** Hexcomb knows these languages, but not their grammars. When a project has such files, it gets the grammar in the background.

| Grammar | For | Download |
|---|---|---|
| **Kotlin** | `.kt`, `.kts` | 1.5 MB |
| **Scala** | `.scala`, `.sc`, `.sbt` | 1.6 MB |
| **C#** | `.cs`, `.csx` | 1.4 MB |
| **Ruby** | `.rb` and files such as `Gemfile` | 1.2 MB |
| **Dart** | `.dart` | 1.2 MB |
| **Database queries** | SQL, Cypher, GraphQL and Prisma files | 2.1 MB |

These are the sizes for a Mac. They have colours, outlines, definitions and usages, like the languages inside Hexcomb. Cypher has only colours.

**What we know about their quality:**

- **Kotlin:** there are two good grammars. We take `tree-sitter-kotlin-sg`: it read all 57 real files we had without a false error, and the other one failed on 4. It still trips over some common code, such as parts of Jetpack Compose.
- **Scala:** it read our samples of Scala 2 and Scala 3. It hasn't been tried on a real project.
- **SQL:** one grammar serves all dialects. In our samples it coloured 95% of the keywords for SQLite, PostgreSQL and MySQL, and 71% for SQL Server. It also reports errors in correct code, because it can't know the dialect. So SQL files get colours, but no error marks.
- **Error marks:** in all of these, only forgotten brackets are marked, because we had too few real files to trust the grammars with more. SQL and Cypher get no marks.
- **MongoDB** scripts are JavaScript, so they have colours already. We found no usable grammar for Redis or Cassandra files.

## How a grammar arrives

- **You never wait for it.** The file opens at once as plain text, and the colours appear when the grammar is ready.
- **Hexcomb doesn't ask, but it always tells you.** The bottom line shows `Getting Kotlin, 1.2 MB`, and says when it is done.
- **Once is enough.** A grammar is kept in Hexcomb's own folder, for all projects. Uninstalling Hexcomb removes it.
- **Without internet,** such files stay plain. Hexcomb says so once and tries again the next time you start it. The list of background tasks can try it sooner.
- **You can turn it off** with **View › Automatic Downloads On or Off**, for computers that must not download anything.
- **It is as safe as Hexcomb itself.** We build each grammar from its makers' code and publish it with our releases. Hexcomb contains the address and checksum of each one. Nothing in a project can change them.

**This changed a promise.** Until 0.3.0, our README said that Hexcomb never uses the network unless you fetch, update or push. Since 0.4.0 it names this one exception.

**How it works inside.** A grammar is compiled code, and there are three ways to add it later:

| Way | Result |
|---|---|
| Load it as a library | Not possible on Linux: our program is one file for every distribution, and such files can't load libraries |
| Run it as WebAssembly | Works everywhere, but its engine adds about 7.5 MB to everyone's program, needed or not |
| **A small helper program for each grammar** | Should work everywhere, and adds almost nothing to Hexcomb. **We take this one** |

The helper uses the same code as Hexcomb, and tests compare their answers. In a trial, the first colours came after 45 milliseconds, and a file of 554 lines took 2 milliseconds, as fast as inside the program. A helper uses about 15 MB of memory. It ends when Hexcomb ends, or after two minutes without a question. If a grammar crashes, Hexcomb keeps running.

## What the languages' own tools cost

| Language | Tool | On disk | Memory, small to large project | Ready the first time | Ready later | Error shown after an edit |
|---|---|---|---|---|---|---|
| **TypeScript, JavaScript** | TypeScript 7 | 29 MB | 160 to 390 MB | 0.6 to 4 s | 0.1 to 0.7 s | 0.02 s |
| **Python** | ty and ruff | 52 MB | 200 to 280 MB | 0.3 to 1.5 s | 0.1 s | under 0.01 s |
| **Go** | gopls | 43 MB, and Go itself | 0.2 to 1.2 GB, the first time up to 3.3 GB | 5 to 36 s | 0.2 to 4 s | 0.01 s |
| **C, C++** | clangd | about 213 MB | 400 MB | 8 s | 0.3 s | 0.06 s |
| **Rust** | rust-analyzer | 130 MB, Rust itself, and 120 to 390 MB of notes | 0.9 to 1.9 GB in its lightest form | 20 to 56 s in its normal form | about 10 s | 0.03 to 0.08 s |
| **Java** | jdtls | 290 MB, and 160 MB of notes | 1.1 GB for only 50 files | 56 s | 17 to 73 s | 1 to 2 s |

The large projects are TypeORM, Django, Hugo and rust-analyzer's own code. For C and Java we tried one project each. **VS Code's own code was too much:** with 4 GB of memory, both TypeScript tools we tried crashed in every run with normal settings.

**Swift, PHP, Kotlin and Scala** were looked at later, and not in the same way. Swift's tool was run on a Mac with a made-up package of 60 files, and PHP's on a Mac with two public projects. The other numbers come from the makers.

| Language | Tool | What it needs | What we know |
|---|---|---|---|
| **PHP** | PHPantom 1.1 | About 20 MB to download, 61 MB on disk, one file, no PHP needed | Free (MIT). On the Mac it took 38 MB for a small project, 91 MB for Monolog and 498 MB for Laravel's own code. An answer takes 0.5 to 1 s |
| **Swift** | sourcekit-lsp | Nothing on a Mac with Apple's developer tools. Elsewhere all of Swift, a download of about 1.1 GB | Up to 336 MB of memory, then 67 MB. Ready in 51 s the first time, because it builds the package, and in 0.8 s later. Its build files would land in the project, so Hexcomb gives it a folder elsewhere. In Apple's own argument parser, 34,700 lines, it had no false error and took 95 MB. App projects made with Xcode don't work this way |
| **Kotlin** | JetBrains' own Kotlin server | About 380 MB to download | Free (Apache-2.0), but its makers still call it alpha. Memory unknown |
| **Scala** | Metals | Java and a build tool | Free (Apache-2.0). Memory unknown |

**Rust** was measured again in the form that Hexcomb uses, on a very busy Mac: 620 MB for a tiny project, 1.1 GB for ripgrep and 1.5 GB for Hexcomb's own code. In both together, 84,000 lines, no false error is left. Three kinds of messages were wrong 30 times, all about code that macros or build scripts write, so Hexcomb leaves those kinds out.

**C and C++** were measured again with fmt, LevelDB and libuv, 172,000 lines. In files that are compiled, one message was wrong, and in headers 45, because these mean something only after other headers. With the rules that Hexcomb has now, none is left, and 24 of 447 files get no answer. clangd took 350 MB to 1.1 GB.

**With 4 GB and a browser open,** TypeScript, Python and C fit well, Go fits after its first run, Rust fits only with small projects, and Java hardly at all.

## The order we suggest

1. **The built-in level, for all programming languages inside Hexcomb.** Built.
2. **Grammars that arrive when needed,** with the line that shows what is loading. Built.
3. **The tools for TypeScript and Python.** The best value by far: one small file each, no other program needed, ready in seconds. Built.
4. **PHP**, for the same reason. Measured and built.
5. **Go**, with a memory limit for its first run, and **Swift** where it is already installed. Measured and built.
6. **Rust**, in its lightest form. The full check by its compiler stays a separate choice, because the first one took 210 seconds and 1.2 GB in a large project. Built.
7. **C and C++.** Built.
8. **Kotlin**'s own tool, when JetBrains calls its tool stable. Java and Scala only if people ask for them.

## How Hexcomb offers a tool

You never have to know that a tool exists, or look for it.

- **Hexcomb notices the languages by itself,** from the names of the files, and only after the project is on the screen.
- **It makes one offer for the whole project,** not one for each language. The offer says what you get, how large the download is, who makes it and how much memory to expect. If the tool is already on the computer, it says that no download is needed. If the computer is probably too small for it, it says that too.
- **The offer never blocks you.** You can go on reading and answer later.
- **If you say no, it doesn't ask again in that project.** A short entry stays at the top of the screen, always in view, such as `Python tool: off`. One click, or **Ctrl+N, then L**, brings the offer back.
- **The same entry then shows what the tool is doing:** off, loading, ready, or stopped to save memory.
- **In a project you don't trust, there is no offer.** The entry says that the project must be trusted first.

## What the tools for TypeScript, Python and PHP say

**A mark on correct code is worse than no mark,** so we checked what they say about code that is known to work.

| | What we checked | False errors |
|---|---|---|
| **TypeScript 7** | A private web app that uses version 5.9, 49 files with 28,000 lines | None, the same as the project's own compiler |
| **ty** | Four packages by other people and a part of Python's own library, 93,000 lines | 10, and one warning in about 360 lines |
| **PHPantom** | Monolog and a part of Laravel, 26,000 lines, without what depends on packages that weren't installed | 1, and one warning in about 660 lines |

- **TypeScript 7 is stricter by default than older versions,** and it dropped `baseUrl`. At first that gave false errors. Now Hexcomb tells it what the project's settings meant in the version it was written for.
- **ty guesses a lot in code without types.** At first there were 642 false errors, most of them of the kind "this could be None". Guesses are now left out, and types that don't fit are only warnings. A project with settings of its own for ty gets everything.
- **We take ty without ruff.** Ruff finds mostly matters of style, which agents and test servers already check, and it would double the download.
- **PHPantom is often in doubt about types too,** so they are only warnings. Templates such as `.blade.php` are left alone, because what they use comes from elsewhere. Its version for Linux needs a common part of the system that Alpine doesn't have, so there Hexcomb doesn't offer it.
- **What you download** is 11 MB for TypeScript, 15 MB for Python and 19 MB for PHP.

## Rules for the second level

- **Hexcomb suggests, you decide.** Nothing is downloaded or started before you say yes. Hexcomb remembers your answer for each project in its own notes, never in the project.
- **It uses what is there.** First the project's own version, then the one installed on the computer. Only then does it offer a download.
- **Downloads come from the tool's own makers.** Hexcomb has a list with the exact version and checksum of each. Only for the source code of Rust, which rust-analyzer needs, the checksum comes from the same place as the file, because every version of Rust has its own. Uninstalling Hexcomb removes them too.
- **One tool per language,** for the folder you are looking at, not for every agent's folder.
- **Its memory is always visible.** It stops when idle, and before the computer runs out.
- **Everything slow happens in the background.** One line shows what is loading, also when it is several things. A list shows each of them, with its progress and a way to stop it.

## How the languages' own tools were measured

On December 25, 2026, in a virtual machine with Debian 13, 4 GB of memory and two processors, on a Mac with an M5 Pro. **The times are too good for an old computer,** because the processor and the disk were fast. Memory and disk space should be about the same everywhere. Most rows are the middle of four runs. The Mac was also doing other work, so times varied.

Versions: TypeScript 7.1.2, ty 1.5.0, ruff 0.17.8, gopls 0.25.0, clangd 19.1.7, rust-analyzer 1.101.0, jdtls 1.65.0.

The grammars were measured on the Mac, with the same settings as a release. The numbers for Swift are from single runs of version 6.4.4.
