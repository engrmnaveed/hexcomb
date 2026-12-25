#!/bin/sh
# Builds the grammars that Hexcomb downloads when a project needs them, for one system, into dist/grammars/.
#
#   scripts/grammars.sh aarch64-apple-darwin
#
# Each one is a program of its own, packed as a single file. grammars.json there lists them with their sizes and checksums.
set -eu
cd "$(dirname "$0")/.."
target=${1:?Which system? For example aarch64-apple-darwin}

case "$target" in
    *-linux-musl) export "CC_$(printf %s "$target" | tr - _)=${CC:-musl-gcc}" ;;
    *-apple-darwin) export MACOSX_DEPLOYMENT_TARGET=11.0 ;;
    *-windows-msvc) export RUSTFLAGS="-C target-feature=+crt-static" ;;
esac
end=
case "$target" in
    *-linux-*) os=linux ;;
    *-apple-*) os=macos ;;
    *) os=windows end=.exe ;;
esac
cpu=${target%%-*}
python=$(command -v python3 || command -v python)
build=${CARGO_TARGET_DIR:-target}/$target/release
mkdir -p dist/grammars

# The slow part is the same for all of them, and quicker when it is done at once.
cargo build --release --locked -p hexcomb-grammar --all-features --target "$target"
for pack in kotlin scala csharp ruby dart queries; do
    # The licences of everything inside go into the program, because it travels alone.
    "$python" scripts/notices.py "$target" "$pack" >dist/notices.txt
    HEXCOMB_NOTICES=../../dist/notices.txt cargo build --release --locked -p hexcomb-grammar --features "$pack" --target "$target"
    "$python" scripts/pack-grammar.py "$build/hexcomb-grammar$end" "dist/grammars/$pack-$os-$cpu.gz"
    # A program for another processor may not run here. If it does, it must know this grammar and no other.
    if knows=$("$build/hexcomb-grammar$end" --pack 2>/dev/null) && [ "$knows" != "$pack" ]; then
        echo "The program for $pack knows this instead: $knows" >&2
        exit 1
    fi
done
rm -f dist/notices.txt
version=$(sed -n 's/^pub const VERSION: u32 = \([0-9]*\);$/\1/p' crates/hexcomb-code/src/grammars.rs)
from=https://github.com/engrmnaveed/hexcomb/releases/download/grammars-$version/
"$python" scripts/pack-grammar.py --list dist/grammars "$from" >dist/grammars.json
mv dist/grammars.json dist/grammars/
ls -l dist/grammars
