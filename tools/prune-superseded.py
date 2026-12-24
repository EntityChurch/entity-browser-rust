#!/usr/bin/env python3
"""Superseded cargo artifact generations in every `deps/` dir of this tree: list them, or remove them.

Cargo names an artifact `<stem>-<16 hex>`, and the hash changes whenever the crate's dependency
graph does (a new package, a moved module, another core-rust graph). The new generation is written
beside the old one, and the old one is never read again. Measured 2026-12-09 (c): 187 of 213 GB in
`target/debug/deps` and 75 of 78 GB in `src-tauri/target/debug/deps` were superseded copies, 199-258
of the app crate alone; the disk filled mid-gate.

A copy is SUPERSEDED when the same stem has a copy written more than WINDOW hours later: one gate
run writes every unit it rebuilds within a window, so what survives is each stem's newest
generation (what the next build reuses) plus any sibling variant built in the same run (a
`cargo test -p <member>` feature set). Getting one wrong costs a rebuild of that one crate.

    tools/prune-superseded.py [--window HOURS] [--yes] [ROOT]
"""
import argparse
import collections
import os
import re

PAT = re.compile(r"^(.*?)-([0-9a-f]{16})((?:\..*)?)$")


def deps_dirs(root):
    for top in sorted(os.listdir(root)):
        base = os.path.join(root, top)
        if top.startswith("target") and os.path.isdir(base):
            yield from walk(base)
    tauri = os.path.join(root, "src-tauri")
    if os.path.isdir(tauri):
        for top in sorted(os.listdir(tauri)):
            if top.startswith("target"):
                yield from walk(os.path.join(tauri, top))


def walk(base):
    # `<target>/<profile>/deps` or `<target>/<triple>/<profile>/deps`; the e2e/probe dirs nest one deeper.
    for dirpath, dirnames, _ in os.walk(base):
        if os.path.basename(dirpath) == "deps":
            dirnames[:] = []
            yield dirpath
        elif dirpath.count(os.sep) - base.count(os.sep) >= 4:
            dirnames[:] = []


def superseded(deps, window_s):
    files = collections.defaultdict(list)  # (stem, hash) -> [(path, bytes, mtime)]
    for name in os.listdir(deps):
        m = PAT.match(name)
        path = os.path.join(deps, name)
        if not m or not os.path.isfile(path):
            continue
        st = os.stat(path)
        files[(m.group(1), m.group(2))].append((path, st.st_blocks * 512, st.st_mtime))
    newest = collections.defaultdict(float)
    for (stem, _), fs in files.items():
        newest[stem] = max(newest[stem], max(t for _, _, t in fs))
    keep, drop = 0, []
    for (stem, _), fs in files.items():
        if newest[stem] - max(t for _, _, t in fs) > window_s:
            drop += fs
        else:
            keep += sum(b for _, b, _ in fs)
    return keep, drop


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("root", nargs="?", default=".")
    ap.add_argument("--window", type=float, default=6.0, help="hours (default 6)")
    ap.add_argument("--yes", action="store_true", help="remove; without it, a dry run")
    a = ap.parse_args()
    total = 0
    for deps in deps_dirs(a.root):
        keep, drop = superseded(deps, a.window * 3600)
        if not drop:
            continue
        size = sum(b for _, b, _ in drop)
        total += size
        print(f"{deps}: keep {keep / 1e9:.1f} GB, superseded {size / 1e9:.1f} GB ({len(drop)} files)")
        if a.yes:
            for path, _, _ in drop:
                os.remove(path)
    verb = "removed" if a.yes else "DRY RUN, re-run with YES=1:"
    print(f"prune-superseded: {verb} {total / 1e9:.1f} GB (allocated; btrfs compression makes `du` read higher)")


if __name__ == "__main__":
    main()
