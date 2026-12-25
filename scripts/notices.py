#!/usr/bin/env python3
"""Write the licences of everything that ships inside Mistle to THIRD-PARTY-NOTICES.txt.

Run it after changing a dependency. `--check` only reports whether the file is current.
"""
import json, re, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "THIRD-PARTY-NOTICES.txt"
EXTRA = ROOT / "packaging/licenses"
TARGETS = [
    "aarch64-apple-darwin", "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu",
]
# Crates published without their licence file.
UPSTREAM = {r"(objc2|block2|dispatch2)": "objc2.txt", r"webview2-com": "webview2-rs.txt"}
ORDER = ["mit", "zlib", ""]


def shipped(target):
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    data = json.loads(subprocess.check_output(command, cwd=ROOT))
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node["deps"] for node in data["resolve"]["nodes"]}
    todo = [i for i, package in packages.items() if package["name"] in ("agent", "home-win", "home-linux")]
    seen = set()
    while todo:
        current = todo.pop()
        package = packages[current]
        if current in seen or any("proc-macro" in part["kind"] for part in package["targets"]):
            continue
        seen.add(current)
        if package["source"]:
            yield package
        todo += [d["pkg"] for d in nodes[current] if any(kind["kind"] is None for kind in d["dep_kinds"])]


def licence(package):
    folder = Path(package["manifest_path"]).parent
    files = [f for f in folder.iterdir() if re.match(r"licen[cs]e", f.name, re.I)]
    for word in ORDER:
        for file in sorted(files):
            if word in file.name.lower():
                return file.read_text(encoding="utf-8")
    for pattern, name in UPSTREAM.items():
        if re.match(pattern, package["name"]):
            return (EXTRA / name).read_text(encoding="utf-8")
    sys.exit(f"{package['name']} has no licence file. Add its text to {EXTRA.relative_to(ROOT)}.")


crates = {(p["name"], p["version"]): p for target in TARGETS for p in shipped(target)}
groups = {}
for (name, version), package in sorted(crates.items()):
    text = "\n".join(line.rstrip() for line in licence(package).strip().splitlines())
    groups.setdefault(text, []).append(f"{name} {version}")
for name, file in [
    ("The Rust standard library", "rust.txt"),
    ("Microsoft WebView2 Loader (Windows)", "webview2-loader.txt"),
    ("The AppImage runtime (Linux)", "appimage-runtime.txt"),
]:
    groups[(EXTRA / file).read_text(encoding="utf-8").strip()] = [name]

rule = "\n\n" + "=" * 80 + "\n\n"
intro = """Mistle is built with the open source software below. Thank you to everyone who wrote it.

The Mac app also contains Sparkle. Its license is inside that app, in Sparkle-LICENSE.txt."""
result = rule.join([intro] + ["\n".join(names) + "\n\n" + text for text, names in groups.items()]) + "\n"

if "--check" not in sys.argv:
    OUTPUT.write_text(result, encoding="utf-8")
elif not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != result:
    sys.exit(f"{OUTPUT.name} is out of date. Run scripts/notices.py.")
