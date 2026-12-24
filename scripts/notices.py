"""Collects the licences of everything built into the program for one system, as they ask us to.

    python3 scripts/notices.py aarch64-apple-darwin > THIRD-PARTY-NOTICES.txt
"""
import json
import pathlib
import subprocess
import sys


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked"], check=True, capture_output=True, text=True).stdout


target = sys.argv[1]
tree = cargo("tree", "-p", "hexcomb", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))["packages"]
packages = [p for p in packages if (p["name"], "v" + p["version"]) in used and p["source"]]

texts = {}
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "UNLICEN")))
    text = "\n\n".join(f.read_text("utf-8", "replace").strip() for f in files)
    if not text:
        text = f"This package comes without a licence text. It is by {', '.join(p['authors']) or 'its contributors'}."
    texts.setdefault(text, []).append(f"{p['name']} {p['version']}, {p['license']}, {p['repository'] or 'https://crates.io/crates/' + p['name']}")

if len(packages) < 50:
    sys.exit("Too few packages were found, so something is wrong.")
sys.stdout.reconfigure(encoding="utf-8")  # Windows would use an older one.
print(f"Hexcomb includes {len(packages)} packages by other people. Their source code is at the addresses below and on https://crates.io.")
for text, names in texts.items():
    print("\n" + "=" * 100 + "\n" + "\n".join(names) + "\n" + "-" * 100 + "\n" + text)
