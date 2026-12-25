"""Packs a program as one gzip file and writes its sizes and checksum down.

    pack-grammar.py program dist/grammars/kotlin-linux-x86_64.gz
    pack-grammar.py --list folder address > grammars.json    joins what was written down into the list for Hexcomb
"""

import gzip
import hashlib
import json
import pathlib
import sys


def pack(program, to):
    whole = pathlib.Path(program).read_bytes()
    # Without a time and a name inside, the same program always gives the same file.
    packed = gzip.compress(whole, 9, mtime=0)
    to = pathlib.Path(to)
    to.write_bytes(packed)
    entry = {"size": len(packed), "unpacked": len(whole), "sha256": hashlib.sha256(packed).hexdigest()}
    to.with_suffix(".json").write_text(json.dumps({to.name: entry}))


def join(folder, address):
    files = {}
    for part in sorted(pathlib.Path(folder).glob("*-*-*.json")):
        files.update(json.loads(part.read_text()))
    for name, entry in files.items():
        packed = (pathlib.Path(folder) / name).read_bytes()
        assert hashlib.sha256(packed).hexdigest() == entry["sha256"], f"{name} has changed"
    print(json.dumps({"from": address, "files": files}, indent=2))


if sys.argv[1] == "--list":
    join(sys.argv[2], sys.argv[3])
else:
    pack(sys.argv[1], sys.argv[2])
