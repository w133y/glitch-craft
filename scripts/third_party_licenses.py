#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: every crate built into the shipped programs, its
license and the license texts that come with it (each distinct text once).

Run from the repository root after the dependencies change:
    python scripts/third_party_licenses.py
It reads `cargo metadata` and the crates' own sources, so it needs no network once
the dependencies are downloaded.
"""
import collections
import json
import os
import subprocess
import sys

OUT = "THIRD-PARTY-LICENSES.txt"
PHOSPHOR = "crates/gc-algos/assets/shapes/phosphor/LICENSE"
MIT = """
MIT License

Copyright (c) the authors of the crate

Permission is hereby granted, free of charge, to any person obtaining a copy of this
software and associated documentation files (the "Software"), to deal in the Software
without restriction, including without limitation the rights to use, copy, modify,
merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice shall be included in all copies
or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT
HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF
CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE
OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""
NAMES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE", "OFL", "UFL")


def metadata():
    raw = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        check=True,
        capture_output=True,
    ).stdout
    return json.loads(raw)


def shipped(meta):
    """Packages the workspace depends on at run time (no dev or build dependencies)."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    ws = set(meta["workspace_members"])
    seen, stack = set(), list(ws)
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):
                stack.append(d["pkg"])
    return seen - ws


def texts(pkg):
    """License files shipped in a crate's source directory."""
    root = os.path.dirname(pkg["manifest_path"])
    found = []
    for name in sorted(os.listdir(root)):
        upper = name.upper()
        if upper.startswith(NAMES) and os.path.isfile(os.path.join(root, name)):
            with open(os.path.join(root, name), encoding="utf-8", errors="replace") as f:
                found.append(f.read().replace("\r\n", "\n").strip())
    lf = pkg.get("license_file")
    if lf and not found:
        with open(os.path.join(root, lf), encoding="utf-8", errors="replace") as f:
            found.append(f.read().replace("\r\n", "\n").strip())
    return found


def main():
    meta = metadata()
    pkgs = {p["id"]: p for p in meta["packages"]}
    crates = sorted((pkgs[i] for i in shipped(meta)), key=lambda p: (p["name"], p["version"]))
    by_text = collections.OrderedDict()
    missing = []
    for p in crates:
        found = texts(p)
        if not found:
            missing.append(p)
        for t in found:
            by_text.setdefault(t, []).append(f'{p["name"]} {p["version"]}')
    lines = [
        "Third-party software in Glitch Craft",
        "=" * 36,
        "",
        "Glitch Craft is free software under the GNU General Public License, version 3 or",
        "later (see LICENSE). It is built with the open-source crates listed below; each",
        "keeps its own license. Where a crate offers a choice of licenses, Glitch Craft",
        "uses it under one that is compatible with the GPL (MIT, Apache-2.0 and the like).",
        "",
        "The egui crates embed fonts under the SIL Open Font License 1.1 and the Ubuntu",
        "Font Licence 1.0; the fonts are bundled as separate works and keep those licenses.",
        "FFmpeg, which Glitch Craft can call for video, is a separate program and is not",
        "included in this list.",
        "",
        "The interface icons (the Phosphor icon font, crates/gc-app/assets/fonts) and most",
        "of the picture shapes (crates/gc-algos/assets/shapes) come from the Phosphor icons",
        "(https://phosphoricons.com), MIT License; its text is at the end.",
        "",
        f"{len(crates)} crates:",
        "",
    ]
    for p in crates:
        lines.append(f'  {p["name"]} {p["version"]} — {p.get("license") or "see its license file"}')
    if missing:
        lines += [
            "",
            "These crates publish no license file of their own; they are used under the",
            "standard text of their declared license, given at the end of this file:",
            "",
        ]
        for p in missing:
            lines.append(f'  {p["name"]} {p["version"]} — {p.get("license")}')
    for t, users in by_text.items():
        lines += ["", "-" * 78, "Used by: " + ", ".join(users), "-" * 78, "", t]
    if missing:
        apache = next((t for t in by_text if t.lstrip().startswith("Apache License")), None)
        lines += ["", "-" * 78, "Standard texts for the crates without a license file", "-" * 78]
        lines += ["", MIT.strip()]
        if apache:
            lines += ["", apache]
    with open(PHOSPHOR, encoding="utf-8") as f:
        lines += ["", "-" * 78, "Phosphor icons (the interface icons and the picture shapes)", "-" * 78, "", f.read().strip()]
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print(f"{OUT}: {len(crates)} crates, {len(by_text)} distinct license texts, "
          f"{len(missing)} without a file")


if __name__ == "__main__":
    sys.exit(main())
