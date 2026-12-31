# From a commit to the public install command

*One of the pages about the [architecture](README.md). It answers one question: what happens between a change and the program that people install?* [Releasing Hexcomb](../releasing.md) has the steps for maintainers.

## On every change

`main` is protected. A pull request can be merged only when [`checks.yml`](../../.github/workflows/checks.yml) is green. It builds the same files that a release does, and tries them where people use them.

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 16, "rankSpacing": 50, "wrappingWidth": 320, "subGraphTitleMargin": {"top": 4, "bottom": 12}}}}%%
flowchart LR
    pr["A pull request"]
    subgraph checks["checks.yml"]
        test["<b>test</b> on Linux, macOS, Windows:<br/>format, lint, all tests,<br/>the languages' newest tools"]
        plugins["<b>plugin, codex</b>:<br/>with the newest Claude Code<br/>and the newest Codex"]
        limits["<b>limits</b>:<br/>memory with small and<br/>huge projects"]
        scripts["<b>scripts</b>:<br/>shellcheck, a trial<br/>of publishing the crates"]
        grammars["<b>grammars.yml</b>:<br/>helper programs for 4 systems,<br/>downloaded and used"]
        package["<b>package.yml</b>:<br/>6 packages, installed on<br/>7 Linux systems, macOS, Windows"]
    end
    merge["main"]

    pr --> test & plugins & limits & scripts & grammars & package --> merge

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef group fill:none,stroke:#8a8f98
    class pr,merge ours
    class checks group
```

Free Macs are rare on GitHub, so the Mac of `test` also builds and tries the helper programs for macOS. For the same reason, `main` itself gets only `test` on Linux after a merge. Everything else has just passed in the pull request.

## A release

Pushing a tag such as `v0.9.1` starts [`release.yml`](../../.github/workflows/release.yml).

```mermaid
%%{init: {"flowchart": {"rankSpacing": 28, "wrappingWidth": 320}}}%%
flowchart TB
    tag["Tag v0.9.1"]
    ready["<b>ready</b><br/>tag, Cargo.toml and CHANGELOG.md agree"]
    package["<b>package.yml</b><br/>package.sh for each of 6 systems,<br/>then install, update and remove them"]
    publish["<b>publish</b><br/>checksums, proof of origin,<br/>gh release create"]
    release[("GitHub release<br/>6 packages with checksums,<br/>install.sh, install.ps1")]
    crates["<b>crates</b><br/>publish-crates.sh"]
    io[("crates.io<br/>11 crates")]
    short["16xlabs.com/hexcomb<br/>always leads to the<br/>latest release"]
    user(["curl … | sh"])

    tag --> ready --> package --> publish --> release
    publish --> crates --> io
    release --> short --> user

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef store fill:#dde2ea,stroke:#5f6570,color:#101114
    class tag,user ours
    class release,io store
```

| Package | Linked how | Why |
|---|---|---|
| Linux, Intel or AMD and ARM | With everything inside (musl) | One file runs on every distribution |
| macOS, Apple silicon and Intel | For macOS 11 and newer | The oldest that Rust supports on Apple silicon |
| Windows, Intel or AMD and ARM | With Microsoft's C library inside | Nothing has to be installed first |

`package.sh` checks each of these, and puts the licences of everything built in into the package (`notices.py`). Each licence is there once, with everyone it belongs to above it. A part without a licence text stops the build.

## Grammars, and the reader

They have releases of their own, because they change rarely and most people never need them. [`release-grammars.yml`](../../.github/workflows/release-grammars.yml) builds them.

```mermaid
%%{init: {"flowchart": {"rankSpacing": 28, "wrappingWidth": 320}}}%%
flowchart TB
    version["VERSION goes up<br/>in hexcomb-code or hexcomb-tables"]
    tag["Tag grammars-2 or reader-2"]
    build["<b>grammars.yml</b><br/>grammars.sh, reader.sh:<br/>6 packs or the reader, for 6 systems"]
    publish["<b>publish</b><br/>never marked as the latest release"]
    release[("GitHub release<br/>.gz files, and a list with<br/>sizes and checksums")]
    json["A person puts the list into<br/>crates/hexcomb-app/<br/>grammars.json or reader.json"]
    next["The next release of Hexcomb<br/>knows them"]

    version --> tag --> build --> publish --> release --> json --> next

    classDef ours fill:#f5b83d,stroke:#9a6b0a,color:#101114
    classDef store fill:#dde2ea,stroke:#5f6570,color:#101114
    class version,json,next ours
    class release store
```

The list of the languages' own tools, `tools.json`, comes from `scripts/tools.py`. It asks each maker for the newest version, its address and its checksum. A person looks at the result before it goes in.

## Numbers that must agree

| Number | Where it stands | What checks it |
|---|---|---|
| Hexcomb's version | `Cargo.toml` at the top, in the dependencies between our crates, the tag, `CHANGELOG.md` | `ready` in `release.yml`, and Cargo |
| Grammars | `VERSION` in `hexcomb-code/src/grammars.rs`, the address in `grammars.json`, the tag | A test, and `release-grammars.yml` |
| Reader | `VERSION` in `hexcomb-tables/src/lib.rs`, the address in `reader.json`, the tag | A test, and `release-grammars.yml` |
| The order of the crates | `scripts/publish-crates.sh` | A test in `rules.rs` |

**Which number comes next:** after 0.9.x comes 1.0, and there is no 0.10. Until then, every release only raises the last number, such as 0.9.1, 0.9.2 or 0.9.12, whether it is large or small. Cargo takes such versions for compatible, but our crates change with each one. So they ask for exactly each other's version, such as `=0.9.1`, and are never mixed.

## Trying it on one computer

| Command | What it does |
|---|---|
| `scripts/package.sh <target>` | Builds one package into `dist/` |
| `scripts/serve.sh 8000` | Serves `dist/` as if it were GitHub |
| `scripts/check-install.sh http://127.0.0.1:8000 curl` | Installs, updates and removes it in a home folder of its own |
| `scripts/grammars.sh <target>`, `scripts/reader.sh <target>` | Build the helper programs |

`check-install.ps1` does the same on Windows, with folders of its own. Only the PATH is the real one, so it puts that back, and it stops if somebody uses Hexcomb on that computer.
