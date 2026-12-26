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
has() { command -v "$1" >/dev/null 2>&1; }

# ---- What people see ---------------------------------------------------------------------------------------------
# Someone who watches a terminal gets a display with progress. Scripts and logs get a few plain lines.

rich=false
job=
changed=false
set_up_display() {
    # HEXCOMB_SHOW=always is for testing the display where there is no terminal.
    if [ "${HEXCOMB_SHOW:-}" = always ] || { [ -t 1 ] && [ "${TERM:-dumb}" != dumb ]; }; then rich=true; fi
    "$rich" || return 0
    esc=$(printf '\033')
    clear="$(printf '\r')${esc}[K"
    bold='' dim='' honey='' green='' red='' off=''
    if [ -z "${NO_COLOR:-}" ]; then
        bold="${esc}[1m" off="${esc}[0m"
        case "${COLORTERM:-} ${TERM:-}" in
            truecolor* | 24bit*) honey="${esc}[38;2;245;184;61m" green="${esc}[38;2;108;180;122m" red="${esc}[38;2;224;105;107m" dim="${esc}[38;2;125;130;141m" ;;
            *256color*) honey="${esc}[38;5;214m" green="${esc}[38;5;71m" red="${esc}[38;5;167m" dim="${esc}[38;5;245m" ;;
            *) honey="${esc}[33m" green="${esc}[32m" red="${esc}[31m" dim="${esc}[2m" ;;
        esac
    fi
    # Nearly every terminal can show these. A plain Linux console can't, and some people say so in their settings.
    logo='⬢' tick='✓' cross='✗' full='━' rest='─'
    case "${TERM:-}:${LC_ALL:-${LC_CTYPE:-${LANG:-UTF-8}}}" in
        linux:*) signs=false ;;
        *[Uu][Tt][Ff]*8*) signs=true ;;
        *) signs=false ;;
    esac
    "$signs" || logo='*' tick='+' cross='x' full='#' rest='.'
    size=$({ stty size </dev/tty; } 2>/dev/null || :)
    columns=${size#* }
    case "$columns" in '' | 0 | *[!0-9]*) columns=80 ;; esac
}

# The name at the top.
heading() {
    "$rich" || return 0
    printf '\n  %s%s%s %sHexcomb%s\n  %sReview your coding agents'"'"' work, without leaving the chat%s\n\n' \
        "$honey" "$logo" "$off" "$bold" "$off" "$dim" "$off"
}
# Something is done. $1 is for the display, with $2 in a quieter colour behind it, and $3 is the plain line, if there is one.
did() {
    if "$rich"; then
        printf '%s  %s%s%s %s%s\n' "$clear" "$green" "$tick" "$off" "$1" "${2:+  $dim$2$off}"
    elif [ -n "${3:-}" ]; then
        say "$3"
    fi
}
# Something to know. The display keeps it for the end.
note() {
    if "$rich"; then
        notes="${notes:-}  $honey!$off $1
"
    else
        say "Note: $1"
    fi
}
fail() {
    if "$rich"; then
        # Here it is a sentence of its own.
        first=$(printf '%.1s' "$1" | tr '[:lower:]' '[:upper:]')
        printf '%s  %s%s Hexcomb was not installed%s\n    %s\n' "$clear" "$red" "$cross" "$off" "$first${1#?}" >&2
        "$changed" || printf '    %sNothing on your computer was changed.%s\n' "$dim" "$off" >&2
        printf '\n' >&2
    else
        printf 'Hexcomb was not installed: %s\n' "$1" >&2
    fi
    exit 1
}
# A folder the way people write it.
short() {
    case "$1" in
        "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
        *) printf '%s' "$1" ;;
    esac
}
megabytes() { printf '%s.%s' "$(($1 / 1000000))" "$(($1 / 100000 % 10))"; }

# Shows how far a download is, until the job is over. $1 is the file.
watch() {
    frame=0
    whole=
    printf '%s' "${esc}[?25l"
    while kill -0 "$job" 2>/dev/null; do
        frame=$(((frame + 1) % 10))
        if "$signs"; then
            case "$frame" in 0) turn='⠋' ;; 1) turn='⠙' ;; 2) turn='⠹' ;; 3) turn='⠸' ;; 4) turn='⠼' ;; 5) turn='⠴' ;; 6) turn='⠦' ;; 7) turn='⠧' ;; 8) turn='⠇' ;; *) turn='⠏' ;; esac
        else
            case "$((frame % 4))" in 0) turn='|' ;; 1) turn='/' ;; 2) turn='-' ;; *) turn="\\" ;; esac
        fi
        # The answer says how large the file is, and GitHub's address for it says which version this is.
        if [ -z "$whole" ]; then
            whole=$(answer '[Cc]ontent-[Ll]ength: *\([0-9][0-9]*\)')
            [ "$whole" != 0 ] || whole=
            named=${version:-$(answer '[Ll]ocation: .*\/releases\/download\/v\([0-9A-Za-z.-]*\)\/')}
        fi
        label="Downloading Hexcomb${named:+ $named}"
        now=$(($(wc -c <"$1")))
        bar=
        room=$((columns - ${#label} - 27))
        [ "$room" -le 28 ] || room=28
        if [ -n "$whole" ] && [ "$room" -ge 8 ]; then
            [ "$now" -le "$whole" ] || now=$whole
            filled=$((now * room / whole))
            i=0
            bar="  $honey"
            while [ "$i" -lt "$room" ]; do
                [ "$i" != "$filled" ] || bar=$bar$off$dim
                if [ "$i" -lt "$filled" ]; then bar=$bar$full; else bar=$bar$rest; fi
                i=$((i + 1))
            done
            bar=$bar$off
        fi
        printf '%s  %s%s%s %s%s  %s%s%s MB%s' "$clear" "$honey" "$turn" "$off" "$label" "$bar" "$dim" "$(megabytes "$now")" \
            "${whole:+ of $(megabytes "$whole")}" "$off"
        sleep 0.1 2>/dev/null || sleep 1
    done
}
# Finds something in what the server answered so far.
answer() { sed -n "s/^ *$1.*/\\1/p" "$temp/answer" 2>/dev/null | tail -n 1; }

# ---- What it does ------------------------------------------------------------------------------------------------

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
    profiles | {
        files=
        while IFS= read -r file; do
            case "$file" in
                *.fish) line="fish_add_path --global \"$folder\" $mark" ;;
                *) line="export PATH=\"$folder:\$PATH\" $mark" ;;
            esac
            if [ -f "$file" ] && grep -Fqx "$line" "$file"; then continue; fi
            mkdir -p "$(dirname "$file")"
            # Start on a new line, even if the file doesn't end with one.
            if [ -s "$file" ] && [ -n "$(tail -c 1 "$file")" ]; then printf '\n' >>"$file"; fi
            printf '%s\n' "$line" >>"$file"
            "$rich" || say "Added $1 to your PATH in $file"
            files="$files${files:+ and }$(short "$file")"
        done
        [ -z "$files" ] || did 'New terminals will find it' "one line added to $files"
    }
}

# Takes our lines out of the shell's files again, and leaves everything else as it is.
remove_from_path() {
    files=
    for file in "${ZDOTDIR:-$HOME}/.zshrc" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile" \
        "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/hexcomb.fish"; do
        if [ ! -f "$file" ] || ! grep -Fq "$mark" "$file"; then continue; fi
        rest=$(mktemp)
        grep -Fv "$mark" "$file" >"$rest" || :
        if [ -s "$rest" ]; then cat "$rest" >"$file"; else rm -f "$file"; fi
        rm -f "$rest"
        "$rich" || say "Cleaned $file"
        files="$files${files:+, }$(short "$file")"
    done
    [ -z "$files" ] || did 'Took our line out of your shell settings' "$files"
}

# Whether the short name in our folder is the one this script made.
short_is_ours() { [ "$(readlink "$to/hxc" 2>/dev/null || :)" = hexcomb ]; }

# Adds the short name, unless something else on this computer already uses it.
add_short_name() {
    if short_is_ours; then
        start=hxc
    elif [ -e "$to/hxc" ] || [ -L "$to/hxc" ] || has hxc; then
        note 'hxc, the short name for Hexcomb, already means something else here, so it was left alone.'
    elif ln -s hexcomb "$to/hxc" 2>/dev/null; then
        start=hxc
    fi
}

uninstall() {
    if short_is_ours; then rm -f "$to/hxc"; fi
    if [ -f "$to/hexcomb" ]; then
        # Its plugin for Claude and Codex is of no use without it. If they don't answer, that is no reason to stop.
        if "$to/hexcomb" --help 2>/dev/null | grep -q -- --disconnect; then "$to/hexcomb" --disconnect </dev/null || :; fi
        rm -f "$to/hexcomb"
        did "Removed Hexcomb from $(short "$to")" '' "Removed $to/hexcomb"
    else
        did "Hexcomb is not in $(short "$to")" '' "Hexcomb is not in $to"
    fi
    remove_from_path
    case "$(uname -s)" in
        Darwin) kept="$HOME/Library/Application Support/Hexcomb" ;;
        *) kept="${XDG_STATE_HOME:-$HOME/.local/state}/hexcomb" ;;
    esac
    # Hexcomb had downloaded these by itself, so it also takes them away again.
    for part in grammars tools; do
        if [ -d "$kept/$part" ]; then
            rm -rf "${kept:?}/$part"
            did "Removed the $part it had downloaded" '' "Removed the $part in $kept"
        fi
    done
    if "$rich"; then
        printf '\n  %sHexcomb is gone.%s Thank you for trying it.\n' "$bold" "$off"
        [ ! -d "$kept" ] || printf '  Your review marks and comments are still in %s\n' "$(short "$kept")"
        printf '\n'
    elif [ -d "$kept" ]; then
        say "Your review marks and comments are still in $kept"
    fi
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
        *) fail "this command is for macOS and Linux, not for $os. For Windows, see https://github.com/engrmnaveed/hexcomb" ;;
    esac
}

# Gets a file. What the server answers goes into a file too, because that says how large the download is.
download() {
    if has curl; then
        curl -fsSL --retry 2 --connect-timeout 20 -D "$temp/answer" -o "$2" "$1"
    elif has wget; then
        if "$rich" && wget --help 2>&1 | grep -q -e --server-response; then
            wget -S -o "$temp/answer" -O "$2" "$1"
        else
            wget -q -O "$2" "$1"
        fi
    else
        fail "it needs curl or wget to download."
    fi
}
# The same with a display, if someone is watching.
download_and_show() {
    if ! "$rich"; then
        download "$1" "$2"
        return
    fi
    has curl || has wget || fail "it needs curl or wget to download."
    # So that there is something to weigh from the start.
    : >"$2"
    download "$1" "$2" 2>"$temp/trouble" &
    job=$!
    watch "$2"
    ended=0
    wait "$job" || ended=$?
    job=
    printf '%s' "$clear"
    return "$ended"
}
# Says in plain words why a download didn't work. $1 is what curl or wget said, as a number.
why_not() {
    if has curl; then unreachable=' 5 6 7 28 35 52 56 '; else unreachable=' 4 5 '; fi
    case "$unreachable" in
        *" $1 "*) say "it can't reach github.com. Are you connected to the internet?" ;;
        *)
            if [ -n "$version" ]; then
                say "version $version could not be downloaded. All versions are at https://github.com/engrmnaveed/hexcomb/releases"
            else
                say "the program could not be downloaded. Please try again in a few minutes."
            fi
            ;;
    esac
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
    trap 'if "$rich"; then printf "%s" "${esc}[?25h"; fi; rm -rf "$temp" ${new:+"$new"}' EXIT
    trap stopped HUP INT TERM

    case "$target" in
        aarch64-apple-*) computer='Mac with Apple silicon' ;;
        *-apple-*) computer='Mac with an Intel processor' ;;
        aarch64-*) computer='Linux on an ARM processor' ;;
        *) computer='Linux on an Intel or AMD processor' ;;
    esac
    did "Your computer: $computer"
    was=$("$to/hexcomb" --version 2>/dev/null || :)
    was=${was#* }

    "$rich" || say "Downloading Hexcomb ${version:-(latest version)} for $target"
    began=$(date +%s)
    ended=0
    download_and_show "$from/$file" "$temp/$file" || ended=$?
    [ "$ended" = 0 ] || fail "$(why_not "$ended")"
    if "$rich"; then
        took=$(($(date +%s) - began))
        got=$(wc -c <"$temp/$file")
        did "Downloaded Hexcomb${named:+ $named}" "$(megabytes "$got") MB in $((took > 0 ? took : 1)) s"
    fi
    download "$from/$file.sha256" "$temp/$file.sha256" || fail "$from/$file.sha256 could not be downloaded."
    want=$(cut -d ' ' -f 1 <"$temp/$file.sha256")
    got=$(checksum "$temp/$file")
    if [ -z "$got" ] || [ "$want" != "$got" ]; then fail "the download is damaged. Please try again."; fi
    tar -xzf "$temp/$file" -C "$temp" hexcomb || fail "the download could not be unpacked."
    did 'Checked that nothing is missing or damaged'

    # Try the new program where it will live, then swap it in at once. A copy that is running keeps working.
    mkdir -p "$to" || fail "$to could not be created."
    new=$to/.hexcomb-new-$$
    cp "$temp/hexcomb" "$new" || fail "$to can't be written to."
    chmod 755 "$new"
    is=$("$new" --version) || fail "the program doesn't run on this computer."
    mv -f "$new" "$to/hexcomb"
    new=
    changed=true

    number=${is#* }
    case "$was" in
        '') did "Installed in $(short "$to")" '' "Installed $is in $to" ;;
        "$number") did "Put version $number in place again" 'you had it already' "Installed $is in $to" ;;
        *) did "Updated from $was to $number" "in $(short "$to")" "Installed $is in $to" ;;
    esac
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
        note "another copy at $old may start instead of this one."
    fi
    if ! has git; then
        note "Hexcomb needs Git 2.38 or newer, and Git is not installed yet."
    else
        git=$(git --version | sed 's/[^0-9]*//')
        major=${git%%.*}
        minor=${git#*.}
        minor=${minor%%[!0-9]*}
        if [ "${major:-0}" -lt 2 ] || { [ "$major" -eq 2 ] && [ "${minor:-0}" -lt 38 ]; }; then
            note "Hexcomb needs Git 2.38 or newer. This computer has $git."
        fi
    fi
    if "$rich"; then farewell; else plain_farewell; fi
}
plain_farewell() {
    if [ "$start" = hxc ]; then start='hexcomb, or hxc for short'; fi
    say ""
    if "$found"; then
        say "To start, go to a project and run: $start"
    else
        say "To start, open a new terminal, go to a project and run: $start"
    fi
}
# What to do next. Many people run this right in one of their projects.
farewell() {
    here=$(git rev-parse --show-toplevel 2>/dev/null || :)
    if [ "$here" = "$HOME" ]; then here=; fi
    printf '\n  %s%s%s %sHexcomb %s is ready%s\n' "$honey" "$logo" "$off" "$bold" "$number" "$off"
    if ! "$found"; then
        printf '  Open a new terminal, go to one of your projects and type:'
    elif [ -n "$here" ]; then
        printf '  To open the project you are in, type:'
    else
        printf '  Go to one of your projects and type:'
    fi
    printf '\n\n      %s%s%s%s\n\n' "$bold" "$honey" "$start" "$off"
    if ! "$found"; then
        case "$to" in
            *[!0-9A-Za-z/._-]*) printf '  %sIn this terminal, it already works as%s "%s/%s"\n' "$dim" "$off" "$to" "$start" ;;
            *) printf '  %sIn this terminal, it already works as%s %s/%s\n' "$dim" "$off" "$(short "$to")" "$start" ;;
        esac
    fi
    if [ -n "$was" ] && [ "$was" != "$number" ]; then
        printf '  %sWhat is new:%s https://github.com/engrmnaveed/hexcomb/releases/tag/v%s\n' "$dim" "$off" "$number"
    elif [ -z "$was" ]; then
        printf '  %sKeys and guide:%s https://github.com/engrmnaveed/hexcomb\n' "$dim" "$off"
    fi
    if [ -n "${notes:-}" ]; then printf '\n%s' "$notes"; fi
    printf '\n'
    # Hexcomb itself knows how to find Claude and Codex, and asks whether to add its plugin. Versions before 0.8.3 don't.
    if [ -t 1 ] && "$to/hexcomb" --help 2>/dev/null | grep -q -- --offer; then "$to/hexcomb" --offer || :; fi
}
# Ctrl+C, or a terminal that was closed.
stopped() {
    if [ -n "$job" ]; then kill "$job" 2>/dev/null || :; fi
    if "$rich"; then
        printf '%s  %sStopped.%s' "$clear" "$bold" "$off"
        "$changed" || printf ' Nothing on your computer was changed.'
        printf '\n\n'
    fi
    exit 130
}

# Everything runs from here, so a download that stops halfway does nothing.
main() {
    version=
    to=
    remove=false
    named=
    set_up_display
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
    heading
    if "$remove"; then uninstall; else install; fi
}
main "$@"
