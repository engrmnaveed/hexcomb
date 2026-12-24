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
cp scripts/install.sh "$site/scripts/"
for f in dist/*.tar.gz dist/*.tar.gz.sha256; do
    cp "$f" "$site/latest/download/"
    cp "$f" "$site/download/v$version/"
    cp "$f" "$site/damaged/latest/download/"
done
for f in "$site"/damaged/latest/download/*.tar.gz; do printf 'x' >>"$f"; done
exec python3 -m http.server "$port" --directory "$site"
