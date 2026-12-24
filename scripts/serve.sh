#!/bin/sh
# Lays out dist/ like GitHub's release addresses and serves it, for scripts/check-install.sh.
#
#   scripts/serve.sh 8000
set -eu
cd "$(dirname "$0")/.."
port=${1:-8000}
site=dist/site
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$site"
mkdir -p "$site/scripts" "$site/latest/download" "$site/download/v$version" "$site/damaged/latest/download"
cp scripts/install.sh scripts/install.ps1 "$site/scripts/"
for f in dist/*.tar.gz dist/*.zip dist/*.sha256; do
    [ -f "$f" ] || continue
    cp "$f" "$site/latest/download/"
    cp "$f" "$site/download/v$version/"
    cp "$f" "$site/damaged/latest/download/"
done
for f in "$site"/damaged/latest/download/*; do
    case "$f" in *.sha256) ;; *) printf 'x' >>"$f" ;; esac
done
exec "$(command -v python3 || command -v python)" -m http.server "$port" --directory "$site"
