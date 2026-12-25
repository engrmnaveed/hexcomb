#!/bin/sh
# Tries the installer the way people use it, with the packages in dist/ served from this computer.
#
#   scripts/check-install.sh http://127.0.0.1:8000 [curl or wget]
#
# The address must serve scripts/install.sh, latest/download/ and download/vVERSION/.
set -eu
from=${1:?Where are the packages served?}
with=${2:-curl}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Only the chosen downloader can be found, as on a computer that has just that one.
mkdir "$work/bin"
for t in sh env uname sysctl mktemp mkdir rm cp mv chmod cat cut grep sed tail tar gzip dirname sha256sum shasum perl git printf ln readlink wc date sleep tr stty "$with"; do
    p=$(command -v "$t" 2>/dev/null) || continue
    case "$p" in /*) ln -s "$p" "$work/bin/$t" ;; esac
done

ok() { printf '  ok    %s\n' "$1"; }
bad() {
    printf '  FAIL  %s\n' "$1"
    [ -z "${out:-}" ] || printf '%s\n' "$out"
    exit 1
}
fetch() {
    if [ "$with" = curl ]; then curl -fsSL "$1"; else wget -qO- "$1"; fi
}
# Runs the installer from a pipe with a clean home folder. $1 is the shell the user has, and the rest are options.
run() {
    shell=$1
    shift
    fetch "$from/scripts/install.sh" |
        env -i HOME="$home" SHELL="$shell" PATH="${path:-$work/bin}" HEXCOMB_FROM="${source:-$from}" HEXCOMB_SHOW="${show:-}" sh -s -- "$@" 2>&1
}
fresh() {
    home=$work/home-$1
    mkdir "$home"
    path=$work/bin
    source=$from
}

printf 'With %s, on %s\n' "$with" "$(uname -sm)"
for shell in zsh bash fish sh; do
    fresh "$shell"
    printf 'alias keep=me' >"$home/.bashrc"
    cp "$home/.bashrc" "$home/.zshrc"
    out=$(run "/bin/$shell") || bad "$shell: install"
    [ "$("$home/.local/bin/hexcomb" --version | cut -d ' ' -f 1)" = hexcomb ] || bad "$shell: the program runs"
    [ "$("$home/.local/bin/hxc" --version)" = "$("$home/.local/bin/hexcomb" --version)" ] || bad "$shell: the short name runs it too"
    out=$(run "/bin/$shell") || bad "$shell: a second time, as an update"
    count=$(cat "$home"/.zshrc "$home"/.bashrc "$home"/.profile "$home"/.config/fish/conf.d/hexcomb.fish 2>/dev/null | grep -c 'Hexcomb installer')
    [ "$shell" = bash ] && lines=2 || lines=1
    [ "$count" = "$lines" ] || bad "$shell: PATH is set once, not $count times"
    [ "$(find "$home/.local/bin" -type f | wc -l | tr -d ' ')" = 1 ] || bad "$shell: nothing is left behind"
    if command -v "$shell" >/dev/null; then
        case "$shell" in zsh | bash | fish) start=-ic ;; *) start=-lc ;; esac
        found=$(env -i HOME="$home" PATH=/usr/bin:/bin TERM=dumb "$(command -v "$shell")" "$start" 'command -v hexcomb' 2>/dev/null || :)
        [ "$found" = "$home/.local/bin/hexcomb" ] || bad "$shell: a new terminal finds it, but got '$found'"
    fi
    case "$(uname -s)" in Darwin) notes="$home/Library/Application Support/Hexcomb" ;; *) notes=$home/.local/state/hexcomb ;; esac
    mkdir -p "$notes/grammars/1" "$notes/tools/python-1.0.0"
    echo x >"$notes/grammars/1/kotlin"
    echo x >"$notes/marks.json"
    out=$(run "/bin/$shell" --uninstall) || bad "$shell: uninstall"
    [ ! -e "$notes/grammars" ] && [ ! -e "$notes/tools" ] && [ -f "$notes/marks.json" ] || bad "$shell: downloads go, and review marks stay"
    [ ! -e "$home/.local/bin/hexcomb" ] && [ ! -L "$home/.local/bin/hxc" ] || bad "$shell: the program is gone"
    case "$shell" in
        zsh | bash) [ "$(cat "$home/.${shell}rc")" = 'alias keep=me' ] || bad "$shell: the user's own lines stay" ;;
    esac
    ! grep -rq Hexcomb "$home" || bad "$shell: no trace is left"
    ok "$shell: install, update, start, uninstall"
done

fresh known
path=$home/.local/bin:$work/bin
out=$(run /bin/zsh) || bad "folder already on PATH"
[ ! -e "$home/.zshrc" ] || bad "no shell file is touched when the folder is already on PATH"
ok "leaves shell files alone when it can"

fresh shown
show=always
for look in 'install' 'update'; do
    out=$(run /bin/bash) || bad "$look with the display"
    case "$out" in *"Your computer: "*"Downloaded Hexcomb"*"Checked that"*" is ready"*hxc*) ;; *) bad "the display says what happens at the $look" ;; esac
done
case "$out" in *"you had it already"*) ;; *) bad "the display says that nothing new came" ;; esac
source=$from/damaged
if out=$(run /bin/zsh); then bad "a damaged download is refused with the display"; fi
case "$out" in *damaged*) ;; *) bad "the display says that the download is damaged" ;; esac
source=$from/nowhere
if out=$(run /bin/zsh); then bad "a missing version is refused with the display"; fi
case "$out" in *"could not be downloaded"*"Nothing on your computer was changed"*) ;; *) bad "the display says that nothing was changed" ;; esac
source=$from
out=$(run /bin/bash --uninstall) || bad "uninstall with the display"
case "$out" in *"Hexcomb is gone"*) ;; *) bad "the display says that it is gone" ;; esac
[ ! -e "$home/.local/bin/hexcomb" ] || bad "the program is gone with the display too"
! grep -rq Hexcomb "$home" || bad "no trace is left with the display either"
show=
ok "the display, from the first install to the end"

fresh taken
printf '#!/bin/sh\necho mine\n' >"$work/bin/hxc"
chmod +x "$work/bin/hxc"
out=$(run /bin/zsh) || bad "install where hxc means something else"
[ ! -L "$home/.local/bin/hxc" ] || bad "somebody else's hxc keeps its name"
rm "$work/bin/hxc"
mkdir -p "$home/other"
printf 'mine' >"$home/other/hxc"
out=$(run /bin/zsh --to "$home/other") || bad "install beside another hxc"
out=$(run /bin/zsh --to "$home/other" --uninstall) || bad "uninstall beside another hxc"
[ "$(cat "$home/other/hxc")" = mine ] || bad "a file called hxc is never touched"
ok "leaves a hxc that belongs to something else alone"

fresh chosen
version=$("$work/home-known/.local/bin/hexcomb" --version | cut -d ' ' -f 2)
out=$(run /bin/bash --version "v$version" --to "$home/my tools") || bad "a chosen version and folder"
"$home/my tools/hexcomb" --version >/dev/null || bad "it is in the chosen folder"
ok "a chosen version and folder"

fresh damaged
source=$from/damaged
if out=$(run /bin/zsh); then bad "a damaged download is refused"; fi
case "$out" in *damaged*) ;; *) bad "it says that the download is damaged" ;; esac
[ ! -e "$home/.local/bin/hexcomb" ] && [ ! -e "$home/.zshrc" ] || bad "nothing changes after a damaged download"
ok "refuses a damaged download"

source=$from/nowhere
if out=$(run /bin/zsh); then bad "a missing version is refused"; fi
ok "says so when a version doesn't exist"

rm "$work/bin/uname"
# shellcheck disable=SC2016 # The new script expands it, not this one.
printf '#!/bin/sh\ncase "$1" in -s) echo Linux ;; -m) echo riscv64 ;; esac\n' >"$work/bin/uname"
chmod +x "$work/bin/uname"
source=$from
if out=$(run /bin/zsh); then bad "an unknown processor is refused"; fi
case "$out" in *"cargo install"*) ;; *) bad "it says what to do instead" ;; esac
ok "says what to do on other processors"
echo "The installer works with $with"
