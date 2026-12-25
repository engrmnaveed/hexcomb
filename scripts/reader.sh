#!/bin/sh
# Builds the program that reads databases and spreadsheets for Hexcomb, for one system, into dist/reader/.
#
#   scripts/reader.sh aarch64-apple-darwin
#
# It is packed as a single file, like a grammar. reader.json there says how large it is and what its checksum is.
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
program=${CARGO_TARGET_DIR:-target}/$target/release/hexcomb-reader$end
mkdir -p dist/reader

# The licences of everything inside go into the program, because it travels alone.
"$python" scripts/notices.py "$target" reader >dist/notices.txt
HEXCOMB_NOTICES=../../dist/notices.txt cargo build --release --locked -p hexcomb-reader --target "$target"
rm -f dist/notices.txt
"$python" scripts/pack-grammar.py "$program" "dist/reader/reader-$os-$cpu.gz"
version=$(sed -n 's/^pub const VERSION: u32 = \([0-9]*\);$/\1/p' crates/hexcomb-tables/src/lib.rs)
# A program for another processor may not run here. If it does, it must be the right one.
if says=$("$program" --version 2>/dev/null) && [ "$says" != "reader $version" ]; then
    echo "This isn't version $version of the reader: $says" >&2
    exit 1
fi
from=https://github.com/engrmnaveed/hexcomb/releases/download/reader-$version/
"$python" scripts/pack-grammar.py --list dist/reader "$from" >dist/reader.json
mv dist/reader.json dist/reader/
ls -l dist/reader
