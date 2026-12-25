#!/bin/sh
# Publishes every part of Hexcomb on crates.io, in the order they need each other. It can be run again after a failure.
#
# crates.io accepts only a few new packages in a row, then one every ten minutes. So the very first release takes about
# half an hour here, and later ones a few minutes.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
for name in text tables diff git search code tools review app tui ''; do
    name=hexcomb${name:+-$name}
    tries=0
    until
        if cargo info --registry crates-io "$name@$version" >/dev/null 2>&1; then
            echo "$name $version is there"
        else
            cargo publish --locked -p "$name"
        fi
    do
        tries=$((tries + 1))
        if [ "$tries" -ge 4 ]; then
            echo "$name could not be published" >&2
            exit 1
        fi
        echo "Trying $name again in ten minutes"
        sleep 610
    done
done
