# Releasing Hexcomb

For maintainers: how a version reaches people, and what we have put off.

## How people get it

One short command: with curl or wget on macOS and every Linux, and with PowerShell on Windows. The parts behind it:

| Part | Where it is |
|---|---|
| Short address, `16xlabs.com/hexcomb` | A redirect on the 16xLabs server, to `https://github.com/engrmnaveed/hexcomb/releases/latest/download/install.sh` |
| Short address for Windows, `16xlabs.com/hexcomb.ps1` | The same kind of redirect, to `https://github.com/engrmnaveed/hexcomb/releases/latest/download/install.ps1` |
| Installers | [`scripts/install.sh`](../scripts/install.sh) and [`scripts/install.ps1`](../scripts/install.ps1), published with every release |
| Programs | Six per release: macOS, Linux and Windows, each for Intel or AMD and for ARM |
| Rust packages | All eleven crates on [crates.io](https://crates.io), once a token is set up |

The redirects always lead to the latest release, so they never need changing. **Check them before you share a command.** The site answers unknown addresses with its home page, and a shell can't run that. This must show `#!/bin/sh`:

```bash
curl -fsSL https://16xlabs.com/hexcomb | head -1
```

And this must show `# Installs Hexcomb on Windows`:

```bash
curl -fsSL https://16xlabs.com/hexcomb.ps1 | head -1
```

## Making a release

1. Set the new version in `Cargo.toml`: once at the top, and in every `hexcomb-…` dependency.
2. Describe it in `CHANGELOG.md`, under a heading such as `## 0.2.0`.
3. Open a pull request for that. `main` is protected, so it can be merged only when all checks are green. They already build the packages and install them on seven Linux systems, macOS and Windows.
4. Push a tag with the same version, such as `v0.2.0`.

The tag builds and tests everything again, then publishes on GitHub and on crates.io. A version on crates.io can never be replaced or deleted, only marked as not to be used.

## Publishing grammars

The grammars that Hexcomb downloads by itself have releases of their own, such as `grammars-1`. They need a new one only when a grammar changes, or when the way Hexcomb talks to them does.

1. Raise `VERSION` in `crates/hexcomb-code/src/grammars.rs`, and the number in the address in `crates/hexcomb-app/grammars.json`. The first release is number 1.
2. Push a tag such as `grammars-1`. It builds 36 files, six grammars for six systems, tries them and publishes them. It never becomes the latest release, because the install command takes whatever that is.
3. Put the `grammars.json` from that release into `crates/hexcomb-app/`. It has the size and checksum of every file. Until it is there, Hexcomb downloads nothing.
4. Release Hexcomb.

**The reader** for databases and spreadsheets works the same way, with tags such as `reader-1` and 6 files. Its number is `VERSION` in `crates/hexcomb-tables/src/lib.rs`, and it also stands in `crates/hexcomb-app/reader.json` and in `Pack::file` in `crates/hexcomb-text/src/colours.rs`. A test checks that they agree. `scripts/reader.sh` builds it for one system.

`scripts/grammars.sh` builds the grammars for one system. This tries them the way Hexcomb uses them:

```bash
HEXCOMB_PACKS=../../dist/grammars cargo test -p hexcomb-tui --test grammars -- --ignored
```

## Setting up crates.io, once

1. Sign in to [crates.io](https://crates.io) with GitHub and confirm your email address.
2. Under **Account Settings › API Tokens**, make a token that may publish new crates and updates, limited to `hexcomb*`.
3. In the GitHub repository, under **Settings › Environments**, make an environment called `release` and add the token to it as the secret `CARGO_REGISTRY_TOKEN`.

This was done for 0.3.0. Without the token, a release skips this step and says so.

## Not now, and why

- **Homebrew.** For a command-line program it would add a second way that does the same as the first. Installing from our own tap also takes three commands (tap, trust, install), and every release would have to update the formula. It makes sense later, for people who keep everything up to date with `brew upgrade`.
- **Debian and Ubuntu packages (`apt`).** The install command already works there. A `.deb` file on its own doesn't update itself, and a real `apt` repository means keeping signing keys and a server. The next step would be `.deb` and `.rpm` files in each release, when people ask for them.
