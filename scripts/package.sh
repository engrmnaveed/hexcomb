#!/bin/sh
# Builds the program for one system and packs it for a release, into dist/.
#
#   scripts/package.sh x86_64-unknown-linux-musl
set -eu
cd "$(dirname "$0")/.."
target=${1:?Which system? For example aarch64-apple-darwin}

case "$target" in
    # Linked with everything it needs, so one file runs on every Linux.
    *-linux-musl) export "CC_$(printf %s "$target" | tr - _)=${CC:-musl-gcc}" ;;
    # The oldest macOS that Rust supports on Apple silicon.
    *-apple-darwin) export MACOSX_DEPLOYMENT_TARGET=11.0 ;;
    # With Microsoft's C library inside, so nothing has to be installed first.
    *-windows-msvc) export RUSTFLAGS="-C target-feature=+crt-static" ;;
esac
cargo build --release --locked -p hexcomb --target "$target"

name=hexcomb
case "$target" in *-windows-*) name=hexcomb.exe ;; esac
program=target/$target/release/$name
python=$(command -v python3 || command -v python)
case "$target" in
    *-linux-musl)
        if readelf -d "$program" | grep -q NEEDED; then
            echo "The program needs libraries that may be missing on some systems." >&2
            exit 1
        fi
        ;;
    *-apple-darwin)
        case "$target" in aarch64-*) cpu=arm64 ;; *) cpu=x86_64 ;; esac
        if [ "$(lipo -archs "$program")" != "$cpu" ]; then
            echo "The program is not for $cpu." >&2
            exit 1
        fi
        ;;
    *-windows-*)
        if grep -aqi 'vcruntime[0-9_]*\.dll' "$program"; then
            echo "The program needs a library that may be missing on some computers." >&2
            exit 1
        fi
        ;;
esac

stage=dist/$target
rm -rf "$stage"
mkdir -p "$stage"
cp "$program" LICENSE README.md "$stage/"
"$python" scripts/notices.py "$target" >"$stage/THIRD-PARTY-NOTICES.txt"

case "$target" in
    *-windows-*)
        file=hexcomb-$target.zip
        (cd "$stage" && "$python" -m zipfile -c "../$file" "$name" LICENSE README.md THIRD-PARTY-NOTICES.txt)
        ;;
    *)
        file=hexcomb-$target.tar.gz
        tar -czf "dist/$file" -C "$stage" "$name" LICENSE README.md THIRD-PARTY-NOTICES.txt
        ;;
esac
cd dist
if command -v sha256sum >/dev/null; then sha256sum "$file"; else shasum -a 256 "$file"; fi >"$file.sha256"
rm -rf "$target"
ls -l "$file" "$file.sha256"
