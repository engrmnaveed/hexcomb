#!/bin/sh
# Installs Hexcomb on macOS or Linux, or updates it.
#
#   curl -fsSL https://16xlabs.com/hexcomb | sh
#   wget -qO- https://16xlabs.com/hexcomb | sh
#
# It downloads the program for this computer from GitHub, checks it, and puts it in ~/.local/bin.
# It never needs sudo. Source: https://github.com/engrmnaveed/hexcomb/blob/main/scripts/install.sh
set -eu

usage() {
    cat <<'END'
Installs Hexcomb, or updates it to the latest version.

  --version 0.1.0   Install this version instead of the latest
  --to FOLDER       Put it here instead of ~/.local/bin
  --uninstall       Remove Hexcomb again
  --help            Show this help

Put options after "sh -s --", for example:
  curl -fsSL https://16xlabs.com/hexcomb | sh -s -- --uninstall
END
}

say() { printf '%s\n' "$*"; }
fail() {
    printf 'Hexcomb was not installed: %s\n' "$*" >&2
    exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

mark='# Added by the Hexcomb installer'

# The files a new terminal reads, for the shell in use.
profiles() {
    case "${SHELL:-}" in
        */zsh) say "${ZDOTDIR:-$HOME}/.zshrc" ;;
        */bash)
            say "$HOME/.bashrc"
            # A login shell reads only the first of these that exists.
            for f in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do
                if [ -f "$f" ]; then
                    say "$f"
                    return
                fi
            done
            say "$HOME/.profile"
            ;;
        */fish) say "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/hexcomb.fish" ;;
        *) say "$HOME/.profile" ;;
    esac
}

# Makes new terminals find programs in a folder. $1 is the folder.
add_to_path() {
    case "$1" in
        "$HOME"/*) folder="\$HOME${1#"$HOME"}" ;;
        *) folder=$1 ;;
    esac
    profiles | while IFS= read -r file; do
        case "$file" in
            *.fish) line="fish_add_path --global \"$folder\" $mark" ;;
            *) line="export PATH=\"$folder:\$PATH\" $mark" ;;
        esac
        if [ -f "$file" ] && grep -Fqx "$line" "$file"; then continue; fi
        mkdir -p "$(dirname "$file")"
        # Start on a new line, even if the file doesn't end with one.
        if [ -s "$file" ] && [ -n "$(tail -c 1 "$file")" ]; then printf '\n' >>"$file"; fi
        printf '%s\n' "$line" >>"$file"
        say "Added $1 to your PATH in $file"
    done
}

# Takes our lines out of the shell's files again, and leaves everything else as it is.
remove_from_path() {
    for file in "${ZDOTDIR:-$HOME}/.zshrc" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile" \
        "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/hexcomb.fish"; do
        if [ ! -f "$file" ] || ! grep -Fq "$mark" "$file"; then continue; fi
        rest=$(mktemp)
        grep -Fv "$mark" "$file" >"$rest" || :
        if [ -s "$rest" ]; then cat "$rest" >"$file"; else rm -f "$file"; fi
        rm -f "$rest"
        say "Cleaned $file"
    done
}

# Whether the short name in our folder is the one this script made.
short_is_ours() { [ "$(readlink "$to/hxc" 2>/dev/null || :)" = hexcomb ]; }

# Adds the short name, unless something else on this computer already uses it.
add_short_name() {
    if short_is_ours; then
        start='hexcomb, or hxc for short'
    elif [ -e "$to/hxc" ] || [ -L "$to/hxc" ] || has hxc; then
        say "Note: hxc, the short name for Hexcomb, already means something else here, so it was left alone."
    elif ln -s hexcomb "$to/hxc" 2>/dev/null; then
        start='hexcomb, or hxc for short'
    fi
}

uninstall() {
    if short_is_ours; then rm -f "$to/hxc"; fi
    if [ -f "$to/hexcomb" ]; then
        rm -f "$to/hexcomb"
        say "Removed $to/hexcomb"
    else
        say "Hexcomb is not in $to"
    fi
    remove_from_path
    case "$(uname -s)" in
        Darwin) notes="$HOME/Library/Application Support/Hexcomb" ;;
        *) notes="${XDG_STATE_HOME:-$HOME/.local/state}/hexcomb" ;;
    esac
    # Hexcomb had downloaded these by itself, so it also takes them away again.
    for part in grammars tools; do
        if [ -d "$notes/$part" ]; then
            rm -rf "${notes:?}/$part"
            say "Removed the $part in $notes"
        fi
    done
    if [ -d "$notes" ]; then say "Your review marks and comments are still in $notes"; fi
}

# Names the download for this computer.
target() {
    os=$(uname -s)
    cpu=$(uname -m)
    # A terminal that runs under Rosetta reports an Intel processor on an Apple silicon Mac.
    if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ]; then cpu=arm64; fi
    case "$cpu" in
        arm64 | aarch64) cpu=aarch64 ;;
        x86_64 | amd64) cpu=x86_64 ;;
        *) fail "there is no ready-made version for a $cpu processor. With Rust, you can build it: cargo install --locked hexcomb" ;;
    esac
    case "$os" in
        Darwin) say "$cpu-apple-darwin" ;;
        Linux) say "$cpu-unknown-linux-musl" ;;
        *) fail "it runs on macOS and Linux, not on $os. On Windows, use it inside WSL." ;;
    esac
}

download() {
    if has curl; then
        curl -fsSL --retry 2 --connect-timeout 20 -o "$2" "$1"
    elif has wget; then
        wget -q -O "$2" "$1"
    else
        fail "it needs curl or wget to download."
    fi
}

checksum() {
    if has sha256sum; then
        sha256sum "$1"
    elif has shasum; then
        shasum -a 256 "$1"
    else
        fail "it needs sha256sum or shasum to check the download."
    fi | cut -d ' ' -f 1
}

install() {
    target=$(target)
    file=hexcomb-$target.tar.gz
    # HEXCOMB_FROM is for testing the installer before a release.
    from=${HEXCOMB_FROM:-https://github.com/engrmnaveed/hexcomb/releases}
    if [ -n "$version" ]; then from=$from/download/v$version; else from=$from/latest/download; fi

    temp=$(mktemp -d)
    new=
    trap 'rm -rf "$temp" ${new:+"$new"}' EXIT
    trap 'exit 1' HUP INT TERM

    say "Downloading Hexcomb ${version:-(latest version)} for $target"
    download "$from/$file" "$temp/$file" || fail "$from/$file could not be downloaded."
    download "$from/$file.sha256" "$temp/$file.sha256" || fail "$from/$file.sha256 could not be downloaded."
    want=$(cut -d ' ' -f 1 <"$temp/$file.sha256")
    got=$(checksum "$temp/$file")
    if [ -z "$got" ] || [ "$want" != "$got" ]; then fail "the download is damaged. Please try again."; fi
    tar -xzf "$temp/$file" -C "$temp" hexcomb || fail "the download could not be unpacked."

    # Try the new program where it will live, then swap it in at once. A copy that is running keeps working.
    mkdir -p "$to" || fail "$to could not be created."
    new=$to/.hexcomb-new-$$
    cp "$temp/hexcomb" "$new" || fail "$to can't be written to."
    chmod 755 "$new"
    is=$("$new" --version) || fail "the program doesn't run on this computer."
    mv -f "$new" "$to/hexcomb"
    new=

    say "Installed $is in $to"
    start=hexcomb
    add_short_name
    case ":$PATH:" in
        *":$to:"*) found=true ;;
        *)
            found=false
            add_to_path "$to"
            ;;
    esac

    old=$(command -v hexcomb || :)
    if [ -n "$old" ] && [ "$old" != "$to/hexcomb" ]; then
        say "Note: another copy at $old may start instead of this one."
    fi
    if ! has git; then
        say "Note: Hexcomb needs Git 2.38 or newer, and Git is not installed yet."
    else
        git=$(git --version | sed 's/[^0-9]*//')
        major=${git%%.*}
        minor=${git#*.}
        minor=${minor%%[!0-9]*}
        if [ "${major:-0}" -lt 2 ] || { [ "$major" -eq 2 ] && [ "${minor:-0}" -lt 38 ]; }; then
            say "Note: Hexcomb needs Git 2.38 or newer. This computer has $git."
        fi
    fi
    say ""
    if "$found"; then
        say "To start, go to a project and run: $start"
    else
        say "To start, open a new terminal, go to a project and run: $start"
    fi
}

# Everything runs from here, so a download that stops halfway does nothing.
main() {
    version=
    to=
    remove=false
    [ -n "${HOME:-}" ] || fail "HOME is not set."
    while [ "$#" -gt 0 ]; do
        case "$1" in
            -h | --help)
                usage
                exit 0
                ;;
            --uninstall) remove=true ;;
            --version | --to)
                [ -n "${2:-}" ] || fail "$1 needs a value. See --help."
                if [ "$1" = --to ]; then to=$2; else version=${2#v}; fi
                shift
                ;;
            *) fail "there is no option $1. See --help." ;;
        esac
        shift
    done
    case "$version" in *[!0-9A-Za-z.-]*) fail "$version is not a version." ;; esac
    to=${to:-$HOME/.local/bin}
    case "$to" in
        /*) ;;
        *) to=$PWD/$to ;;
    esac
    case "$to" in *[:\"\$\`\\]*) fail "$to can't be used, because of a special character in its name." ;; esac
    if "$remove"; then uninstall; else install; fi
}
main "$@"
