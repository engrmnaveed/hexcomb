"""Collects the licences of everything built into the program for one system, as they ask us to.

    python3 scripts/notices.py aarch64-apple-darwin > THIRD-PARTY-NOTICES.txt
    python3 scripts/notices.py aarch64-apple-darwin kotlin > kotlin.txt    for a grammar that is downloaded
    python3 scripts/notices.py aarch64-apple-darwin reader > reader.txt    for what reads databases and spreadsheets

It stays short: each licence is there once, with everyone it belongs to above it. Who offers a choice is used under MIT.
A package without a licence text stops the build, so none can be forgotten.
"""
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).parent
# These name the MIT licence, but leave its text out of their package. The lines are from the licence in their repository.
LEFT_OUT = {
    "tree-sitter-cpp": "Copyright (c) 2014 Max Brunsfeld",
    "tree-sitter-cypher": "",
    "tree-sitter-html": "Copyright (c) 2014 Max Brunsfeld",
    "tree-sitter-java": "Copyright (c) 2017 Ayman Nadeem",
    "tree-sitter-json": "Copyright (c) 2014 Max Brunsfeld",
    "tree-sitter-md": "Copyright (c) 2021 Matthias Deiml",
    "tree-sitter-ruby": "Copyright (c) 2016 Rob Rix",
    "tree-sitter-toml-ng": "Copyright (c) Ika <ikatyang@gmail.com> (https://github.com/ikatyang)",
    "tree-sitter-typescript": "Copyright (c) 2017 Max Brunsfeld",
}
# Rust's standard library and what is in it. It goes into every program, but Cargo doesn't list it.
IN_RUST = {
    "std": "Copyright (c) The Rust Project Contributors",
    "addr2line": "Copyright (c) 2016-2018 The gimli Developers",
    "adler2": "",
    "cfg_if": "Copyright (c) 2014 Alex Crichton",
    "gimli": "Copyright (c) 2015 The Rust Project Developers",
    "hashbrown": "Copyright (c) 2016 Amanieu d'Antras",
    "libc": "Copyright (c) The Rust Project Developers",
    "memchr": "Copyright (c) 2015 Andrew Gallant",
    "miniz_oxide": """Copyright 2013-2014 RAD Game Tools and Valve Software
Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC
Copyright (c) 2017 Frommi
Copyright (c) 2017-2026 oyvindln and miniz_oxide github contributors""",
    "object": "Copyright (c) 2015 The Gimli Developers",
    "rustc_demangle": "Copyright (c) 2014 Alex Crichton",
    "windows_link": "Copyright (c) Microsoft Corporation.",
}
# These belong to Rust itself, or are only for tests.
ITSELF = "alloc compiler_builtins core getopts panic_abort panic_unwind proc_macro profiler_builtins rustc_literal_escaper \
rustc_std_workspace_alloc rustc_std_workspace_core rustc_std_workspace_std std_detect sysroot test unwind".split()


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def needed(files):
    """The texts to pass on, out of {name: text}. MIT is enough where it is one of several to choose from."""
    if any("MIT" in name.upper() for name in files):
        others = ("APACHE", "UNLICEN", "ZLIB", "BOOST", "BSL", "COPYING", "COPYRIGHT")
        files = {n: t for n, t in files.items() if "MIT" in n.upper() or not any(o in n.upper() for o in others)}
    return [t for _, t in sorted(files.items())]


def of_package(folder):
    found = [f for f in folder.iterdir() if re.match("LICEN|COPYING|NOTICE|UNLICEN", f.name.upper())]
    # Tables from Unicode have a licence of their own, next to them.
    found += [f for f in folder.glob("src/**/LICENSE*") if "unicode" in str(f.relative_to(folder)).lower()]
    return needed({str(f.relative_to(folder)): f.read_text("utf-8", "replace") for f in found if f.is_file()})


def of_rust(target):
    rust = pathlib.Path(run("rustc", "--print", "sysroot").strip())
    there = {f.name[3:].rsplit("-", 1)[0] for f in rust.glob(f"lib/rustlib/{target}/lib/lib*.rlib")}
    if new := there - {*IN_RUST, *ITSELF}:
        sys.exit(f"Rust's standard library has something new in it. Find the licences of these first: {new}")
    for name, owner in IN_RUST.items():
        if name == "windows_link" and "windows" not in target:
            continue
        yield f"{name}, in Rust's standard library, https://github.com/rust-lang/rust", [owner + "\n\n" + MIT]
    yield "Rust's tables from Unicode", [(rust / "share/doc/rust/licenses/Unicode-3.0.txt").read_text("utf-8")]


MIT = (HERE / "licences/MIT.txt").read_text("utf-8")
target = sys.argv[1]
pack = sys.argv[2] if len(sys.argv) > 2 else None
what = {None: ["-p", "hexcomb"], "reader": ["-p", "hexcomb-reader"]}.get(pack, ["-p", "hexcomb-grammar", "--features", pack or ""])
tree = run("cargo", "tree", *what, "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}", "--locked")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = json.loads(run("cargo", "metadata", "--format-version", "1", "--all-features", "--filter-platform", target, "--locked"))["packages"]
packages = [p for p in packages if (p["name"], "v" + p["version"]) in used and p["source"]]
if len(packages) < (15 if pack else 50):
    sys.exit("Too few packages were found, so something is wrong.")

parts = []
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    texts = of_package(pathlib.Path(p["manifest_path"]).parent)
    if not texts and p["name"] in LEFT_OUT and p["license"] == "MIT":
        texts = [LEFT_OUT[p["name"]] + "\n\n" + MIT]
    parts.append((f"{p['name']} {p['version']}, {p['repository'] or 'https://crates.io/crates/' + p['name']}", texts))
parts += of_rust(target)
if target.endswith("-musl"):
    parts.append(("musl, https://musl.libc.org", [(HERE / "licences/musl.txt").read_text("utf-8")]))
if bare := [name for name, texts in parts if not texts]:
    sys.exit(f"Find the licence texts of these first: {bare}")

# Many differ only in the lines at the top, which say whose it is, in line breaks or in the kind of quotes.
TOP = re.compile(r"\s*|\W*(the )?mit license\W*(\(?mit\)?)?\W*|\s*(copyright|\(c\)|©).*", re.I)
licences = {}
for name, texts in parts:
    for text in texts:
        lines = text.strip().splitlines()
        start = next((i for i, line in enumerate(lines) if not TOP.fullmatch(line)), 0)
        owners = [line.strip() for line in lines[:start] if re.match(r"\s*(copyright|\(c\)|©)", line, re.I)]
        rest = "\n".join(lines[start:])
        same = re.sub(r"[\W_]+", " ", rest).strip().lower()
        licences.setdefault(same, (rest, []))[1].append("\n".join([name, *("    " + o for o in owners)]))

sys.stdout.reconfigure(encoding="utf-8")  # Windows would use an older one.
names = {None: "Hexcomb", "reader": "Hexcomb's reader for databases and spreadsheets"}
print(f"{names.get(pack, f'This grammar for Hexcomb ({pack})')} includes these {len(parts)} parts by other people.")
print("Each licence is below everything that it belongs to. The source code is at the addresses, and on https://crates.io.")
for text, who in sorted(licences.values(), key=lambda v: -len(v[1])):
    print("\n" + "=" * 100 + "\n" + "\n".join(who) + "\n" + "-" * 100 + "\n" + text)
