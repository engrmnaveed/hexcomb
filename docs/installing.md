# Installing Hexcomb

The short version, for macOS and Linux:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh
```

```bash
wget -qO- https://16xlabs.com/hexcomb | sh
```

Both do the same. Use the one you have.

## What the command does

1. It finds out which system and processor you have.
2. It downloads the latest version from [GitHub](https://github.com/engrmnaveed/hexcomb/releases) and checks it against its SHA-256 checksum.
3. It puts one file, `hexcomb`, in `~/.local/bin`.
4. It adds `hxc` as a short name for the same program, unless something else on your computer already uses that name.
5. If your terminal doesn't look there for programs yet, it adds one line to your shell's settings file and tells you which file.

It never asks for sudo. The short address leads to [this script](../scripts/install.sh), so you can read it first.

## What you need

| | |
|---|---|
| **System** | macOS 11 or newer, or any 64-bit Linux. On Windows, use WSL |
| **Processor** | 64-bit Intel or AMD, or ARM |
| **Git** | 2.38 or newer. Debian 12 and Ubuntu 24.04 have it. Ubuntu 22.04 needs [a newer Git](https://git-scm.com/downloads/linux) |

The Linux program contains everything else it needs, so the same file runs on Debian, Ubuntu, Fedora, Arch, Alpine and others.

## Updating

Run the install command again. It replaces the old version, even while Hexcomb is running.

## Removing

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

Or with wget:

```bash
wget -qO- https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

Your review marks and comments stay, and the command says where they are.

## Options

Options go after `sh -s --`. To install a certain version:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --version 0.1.0
```

To put it in another folder:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --to ~/tools
```

If you chose a folder, name it again when you update or remove Hexcomb.

## With Cargo

If you have [Rust](https://rustup.rs) 1.100 or newer and a C compiler, you can build it yourself. This also works on processors without a ready-made version:

```bash
cargo install --locked --git https://github.com/engrmnaveed/hexcomb hexcomb
```

## By hand

Download the file for your system from [the latest release](https://github.com/engrmnaveed/hexcomb/releases/latest), unpack it, and put `hexcomb` in any folder on your PATH.

With the [GitHub command line](https://cli.github.com), you can also check that a download was built from this repository:

```bash
gh attestation verify hexcomb-x86_64-unknown-linux-musl.tar.gz --repo engrmnaveed/hexcomb
```
