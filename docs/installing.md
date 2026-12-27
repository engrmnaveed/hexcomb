# Installing Hexcomb

The short version, for **macOS and Linux**. Both commands do the same, so use the one you have:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh
```

```bash
wget -qO- https://16xlabs.com/hexcomb | sh
```

For **Windows**, in PowerShell:

```powershell
irm https://16xlabs.com/hexcomb.ps1 | iex
```

Or in Command Prompt:

```bat
powershell -c "irm https://16xlabs.com/hexcomb.ps1 | iex"
```

## What the command does

1. It finds out which system and processor you have.
2. It downloads the latest version from [GitHub](https://github.com/engrmnaveed/hexcomb/releases) and checks it against its SHA-256 checksum.
3. It puts one file, `hexcomb`, in `~/.local/bin`. On Windows, that is `hexcomb.exe` in `%LOCALAPPDATA%\Programs\Hexcomb`.
4. It adds `hxc` as a short name for the same program, unless something else on your computer already uses that name.
5. If your terminal doesn't look there for programs yet, it adds one line to your shell's settings and tells you in which file. With bash, that can be two files, because a login shell reads another one. On Windows, it adds the folder to your own PATH.

It never asks for sudo or administrator rights. You can read the scripts first: [macOS and Linux](../scripts/install.sh), [Windows](../scripts/install.ps1).

## What you need

| | |
|---|---|
| **System** | macOS 11 or newer, any 64-bit Linux, or Windows 11. Windows 10 should work too, but we haven't tried it |
| **Processor** | 64-bit Intel or AMD, or ARM |
| **Git** | 2.38 or newer. Debian 12 and Ubuntu 24.04 have it. Ubuntu 22.04 needs [a newer Git](https://git-scm.com/downloads/linux). Windows needs [Git for Windows](https://git-scm.com/download/win) |

The Linux program contains everything else it needs, so the same file runs on Debian, Ubuntu, Fedora, Arch, Alpine and others.

On Windows, Hexcomb works in Windows Terminal and in the classic console window, from PowerShell and from Command Prompt. It looks best in Windows Terminal. The classic font lacks some symbols, so you see plainer ones there.

## Updating

Run the install command again. It replaces the old version, even while Hexcomb is running.

## Removing

On macOS and Linux:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

Or with wget:

```bash
wget -qO- https://16xlabs.com/hexcomb | sh -s -- --uninstall
```

On Windows, in PowerShell:

```powershell
& ([scriptblock]::Create((irm https://16xlabs.com/hexcomb.ps1))) -Uninstall
```

This also removes the grammars and tools that Hexcomb downloaded. Your review marks and comments stay, and the command says where they are.

**Your shell settings:** the installer adds one line to them if new terminals wouldn't find Hexcomb otherwise, and removing Hexcomb takes out exactly this line. If you have changed it, or if a file can't be changed safely, the file stays as it is, and the command says so. If other programs are in the same folder, the line stays too, because terminals would no longer find them.

## Options

On macOS and Linux, options go after `sh -s --`. To install a certain version:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --version 0.1.0
```

To put it in another folder:

```bash
curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --to ~/tools
```

On Windows, the same options are called `-Version` and `-To`:

```powershell
& ([scriptblock]::Create((irm https://16xlabs.com/hexcomb.ps1))) -To C:\Tools
```

If you chose a folder, name it again when you update or remove Hexcomb.

## With Cargo

If you have [Rust](https://rustup.rs) 1.100 or newer and a C compiler, you can build it yourself. This also works on processors without a ready-made version:

```bash
cargo install --locked hexcomb
```

This gives you `hexcomb`, without the short name `hxc`.

## By hand

Download the file for your system from [the latest release](https://github.com/engrmnaveed/hexcomb/releases/latest), unpack it, and put `hexcomb` in any folder on your PATH.

With the [GitHub command line](https://cli.github.com), you can also check that a download was built from this repository:

```bash
gh attestation verify hexcomb-x86_64-unknown-linux-musl.tar.gz --repo engrmnaveed/hexcomb
```
