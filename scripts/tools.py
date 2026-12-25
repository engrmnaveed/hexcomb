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


def ask(address, method="GET", **headers):
    request = urllib.request.Request(address, method=method, headers={"User-Agent": "tools-list", **headers})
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


# Programs that aren't made for every Linux need this file. Alpine, for example, doesn't have it.
LINKER = {"linux-aarch64": "/lib/ld-linux-aarch64.so.1", "linux-x86_64": "/lib64/ld-linux-x86-64.so.2"}


def github(repository, name):
    release = json.load(ask(f"https://api.github.com/repos/{repository}/releases/latest"))
    assets = {a["name"]: a for a in release["assets"]}
    files = {}
    for ours, (_, theirs) in SYSTEMS.items():
        for_all = f"{name}-{theirs}"
        a = assets.get(for_all) or assets[for_all.replace("-musl", "-gnu")]
        files[ours] = {"url": a["browser_download_url"], "size": a["size"], "sum": a["digest"]}
        if "-linux-gnu" in a["name"]:
            files[ours]["needs"] = LINKER[ours]
    return {"version": release["tag_name"], "files": files}


def go():
    """The Go team publishes only source code, so the user's own Go builds it. Sizes are those of the code it is made of."""
    path, proxy = "golang.org/x/tools/gopls", "https://proxy.golang.org/"
    version = json.load(ask(f"{proxy}{path}/@latest"))["Version"]
    mod = ask(f"{proxy}{path}/@v/{version}.mod").read().decode()
    sums = ask(f"https://sum.golang.org/lookup/{path}@{version}").read().decode()
    needs = [line.split()[:2] for line in mod.splitlines() if line.startswith("\t")] + [[path, version]]
    escape = lambda p: "".join("!" + c.lower() if c.isupper() else c for c in p)
    sizes = [int(ask(f"{proxy}{escape(p)}/@v/{v}.zip", method="HEAD").headers["Content-Length"]) for p, v in needs]
    oldest = next(line.split()[1] for line in mod.splitlines() if line.startswith("go "))
    newer = [f["size"] for f in json.load(ask("https://go.dev/dl/?mode=json"))[0]["files"] if f["kind"] == "archive"]
    return {
        "version": version.removeprefix("v"),
        "module": {
            "path": path,
            "sum": next(line.split()[2] for line in sums.splitlines() if line.startswith(f"{path} {version} ")),
            "size": sum(sizes),
            "go": [int(n) for n in oldest.split(".")[:2]],
            "newer": sorted(newer)[len(newer) // 2],
        },
    }


def rust():
    """Single packed files, and the source code of Rust itself, which comes from the address for its version."""
    release = json.load(ask("https://api.github.com/repos/rust-lang/rust-analyzer/releases/latest"))
    assets = {a["name"]: a for a in release["assets"]}
    files = {}
    for ours, (_, theirs) in SYSTEMS.items():
        name = "rust-analyzer-" + theirs.replace(".tar.gz", ".gz")
        # Unlike those of other makers, the one for musl needs Alpine or a system like it.
        for system, a, linker in [
            (ours, assets.get(name.replace("-musl", "-gnu")), LINKER.get(ours)),
            (ours + "-musl", assets.get(name) if "-musl" in name else None, f"/lib/ld-musl-{ours.split('-')[1]}.so.1"),
        ]:
            if a:
                files[system] = {"url": a["browser_download_url"], "size": a["size"], "sum": a["digest"]}
                if linker:
                    files[system]["needs"] = linker
    stable = ask("https://static.rust-lang.org/dist/channel-rust-stable.toml").read().decode()
    version = stable.split("[pkg.rustc]")[1].split('version = "')[1].split()[0]
    url = "https://static.rust-lang.org/dist/rust-src-{}.tar.gz"
    source = {"url": url, "size": int(ask(url.format(version), method="HEAD").headers["Content-Length"])}
    source["folder"] = "rust-src-{}/rust-src/lib/rustlib/src/rust/library"
    return {"version": release["tag_name"], "files": files, "source": source}


def cpp():
    """Macs have it with Apple's developer tools, which they need for C++ anyway. There is no build for ARM."""
    release = json.load(ask("https://api.github.com/repos/clangd/clangd/releases/latest"))
    assets = {a["name"]: a for a in release["assets"]}
    files = {}
    for ours, theirs in {"linux-x86_64": "linux", "windows-x86_64": "windows"}.items():
        a = assets[f"clangd-{theirs}-{release['tag_name']}.zip"]
        files[ours] = {"url": a["browser_download_url"], "size": a["size"], "sum": a["digest"]}
        if theirs == "linux":
            files[ours]["needs"] = LINKER[ours]
    return {"version": release["tag_name"], "files": files}


lists = {
    "typescript": typescript(),
    "python": github("astral-sh/ty", "ty"),
    "php": github("PHPantom-dev/phpantom_lsp", "phpantom_lsp"),
    "go": go(),
    "rust": rust(),
    "cpp": cpp(),
}
print(json.dumps(lists, indent=2))
