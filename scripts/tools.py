"""Writes the list of language tools that Hexcomb offers, with the newest version of each.

    python3 scripts/tools.py > crates/hexcomb-app/tools.json

Sizes and checksums come from the places where the makers publish their tools. No tool is downloaded here.
"""

import base64
import json
import urllib.request

# Our names for systems, and those of the makers.
SYSTEMS = {
    "linux-aarch64": ("linux-arm64", "aarch64-unknown-linux-musl.tar.gz"),
    "linux-x86_64": ("linux-x64", "x86_64-unknown-linux-musl.tar.gz"),
    "macos-aarch64": ("darwin-arm64", "aarch64-apple-darwin.tar.gz"),
    "macos-x86_64": ("darwin-x64", "x86_64-apple-darwin.tar.gz"),
    "windows-aarch64": ("win32-arm64", "aarch64-pc-windows-msvc.zip"),
    "windows-x86_64": ("win32-x64", "x86_64-pc-windows-msvc.zip"),
}


def ask(address, **headers):
    request = urllib.request.Request(address, headers={"User-Agent": "tools-list", **headers})
    return urllib.request.urlopen(request, timeout=30)


def size(address):
    """npm says how large a file is only to those who ask for a part of it."""
    return int(ask(address, Range="bytes=0-0").headers["Content-Range"].split("/")[1])


def typescript():
    npm = "https://registry.npmjs.org/"
    version = json.load(ask(npm + "typescript/latest"))["version"]
    files = {}
    for ours, (theirs, _) in SYSTEMS.items():
        dist = json.load(ask(f"{npm}@typescript/typescript-{theirs}/{version}"))["dist"]
        kind, _, sum_ = dist["integrity"].partition("-")
        files[ours] = {"url": dist["tarball"], "size": size(dist["tarball"]), "sum": f"{kind}:{base64.b64decode(sum_).hex()}"}
    return {"version": version, "files": files}


def ty():
    release = json.load(ask("https://api.github.com/repos/astral-sh/ty/releases/latest"))
    assets = {a["name"]: a for a in release["assets"]}
    files = {}
    for ours, (_, theirs) in SYSTEMS.items():
        a = assets["ty-" + theirs]
        files[ours] = {"url": a["browser_download_url"], "size": a["size"], "sum": a["digest"]}
    return {"version": release["tag_name"], "files": files}


print(json.dumps({"typescript": typescript(), "python": ty()}, indent=2))
