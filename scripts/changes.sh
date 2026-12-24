#!/bin/sh
# Prints what CHANGELOG.md says about one version.
set -eu
cd "$(dirname "$0")/.."
awk -v want="## ${1:?Which version?}" '/^## / { on = ($0 == want || index($0, want " ") == 1); next } on' CHANGELOG.md | sed -e '/./,$!d'
