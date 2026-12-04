#!/usr/bin/env python3
"""src-path-lint — every source path a census, a lint or a baseline names must exist (plan P1).

A census that names a file by path is keyed to a PATH, and a path is what a refactor moves. When it
moves, an allow-list entry stops exempting, a skip-list entry stops skipping, and a scan that
tolerates a missing file (`except FileNotFoundError: continue`) stops scanning — and each of those
prints byte-identically to a clean run. Earned 2026-11-22: `387e59e3` turned
`src/storage_durability.rs` into a directory and `i18n_prose_scan.py` silently dropped it for two
days; `ui-lint.sh` still exempted `demo_content.rs` at its pre-move home.

**The table is derived, never hand-kept** (AP77): it is every `src/…`, `src-tauri/src/…` and
`src-tauri/tests/…` literal (or `os.path.join('src', …)`, or `concat!(env!("CARGO_MANIFEST_DIR"), "/src/…")`) in `tools/`, `tests/`, the `Makefile` and the root build files (`Cargo.toml`, `Trunk.toml`,
`build.rs`, `.gitignore`, `CANONICAL-DOCS.toml`) and the shipped shell (`index.html`, `recovery-preview.html`,
`assets/sw.js` — the L1 recovery console mirrors Rust modules by path). `--list` prints it, path →
the files that cite it. A path is checked as written; a regex escape (`\\.`) is read as the
character, and a glob or regex stops the path at its first metacharacter, so `src/shell/dom/**/*.rs`
checks `src/shell/dom/`.

What is NOT read: the `src/` trees themselves (a module's doc naming another module is prose, and
the compiler checks `mod`/`use`), build outputs under `target/`, and a shell variable spelled
`$src/…` (a different `src`).

The baseline (`tools/src-path-lint-baseline.txt`) is `path  # why`, for a path cited as gone ON
PURPOSE. A new dead path fails; so does a baseline entry that resolves again or is no longer cited.

    python3 tools/src-path-lint.py            # check
    python3 tools/src-path-lint.py --list     # the table: every cited path and who cites it
    python3 tools/src-path-lint.py --report   # dead paths with their citing lines, exit 0
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "tools", "src-path-lint-baseline.txt")
SCAN_DIRS = ("tools", "tests", "src-tauri/tests")
SCAN_FILES = ("Makefile", "Cargo.toml", "Trunk.toml", "build.rs", ".gitignore", "CANONICAL-DOCS.toml", "index.html",
              "recovery-preview.html", "assets/sw.js")
SKIP_DIRS = {"target", "__pycache__", ".git", "node_modules"}
SELF = {"tools/src-path-lint.py", "tools/src-path-lint-baseline.txt"}
# Not preceded by a path or word character (so `../foo/src/x` and `my_src/` are not ours) nor by
# `$`/`{` (a shell variable named `src`).
PATH = re.compile(r"(?<![\w/.$\{-])(src(?:-tauri/(?:src|tests))?/[A-Za-z0-9_./-]*)")
# The same path spelled in pieces, `os.path.join('src', 'i18n.rs')`: invisible to PATH, and it hid two
# citations from the first base move (2026-11-22 (h)).
JOIN = re.compile(r"""join\(\s*['"](src(?:-tauri)?)['"]((?:\s*,\s*['"][A-Za-z0-9_.-]+['"])+)\s*\)""")
# …and spelled after the manifest dir, `concat!(env!("CARGO_MANIFEST_DIR"), "/src/app.rs")`: the leading `/`
# hides it from PATH; two census tests read their file that way (2026-11-22 (h), the shell move).
MANIFEST = re.compile(r'CARGO_MANIFEST_DIR"\)\s*,\s*"/(src(?:-tauri/(?:src|tests))?/[A-Za-z0-9_./-]*)"')
PIECE = re.compile(r"""['"]([A-Za-z0-9_.-]+)['"]""")


def sources():
    for d in SCAN_DIRS:
        for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, d)):
            dirnames[:] = [n for n in dirnames if n not in SKIP_DIRS]
            for n in filenames:
                yield os.path.relpath(os.path.join(dirpath, n), ROOT)
    yield from SCAN_FILES


def citations():
    """{path: [(file, line_no, line)]}"""
    out = {}
    for rel in sources():
        if rel in SELF:
            continue
        try:
            with open(os.path.join(ROOT, rel), encoding="utf-8") as fh:
                lines = fh.read().splitlines()
        except (UnicodeDecodeError, FileNotFoundError):
            continue  # binaries; SCAN_FILES are required below
        for i, line in enumerate(lines, 1):
            for m in PATH.finditer(line.replace("\\.", ".")):
                p = m.group(1).rstrip(".")
                out.setdefault(p, []).append((rel, i, line.strip()))
            for m in MANIFEST.finditer(line):
                out.setdefault(m.group(1), []).append((rel, i, line.strip()))
            for m in JOIN.finditer(line):
                p = "/".join([m.group(1)] + PIECE.findall(m.group(2)))
                out.setdefault(p, []).append((rel, i, line.strip()))
    return out


def exists(p):
    return os.path.exists(os.path.join(ROOT, p.rstrip("/")))


def load_baseline():
    entries = {}
    if os.path.exists(BASELINE):
        for raw in open(BASELINE, encoding="utf-8"):
            raw = raw.rstrip("\n")
            if not raw.strip() or raw.lstrip().startswith("#"):
                continue
            path, _, why = raw.partition("#")
            entries[path.strip()] = why.strip()
    return entries


def main(argv):
    for f in SCAN_FILES:
        if not os.path.exists(os.path.join(ROOT, f)):
            print(f"src-path-lint: {f} is missing — the scan would read nothing")
            return 1
    cites = citations()
    if "--list" in argv:
        for p in sorted(cites):
            who = sorted({c[0] for c in cites[p]})
            print(f"{'  ' if exists(p) else '✗ '}{p}  <- {', '.join(who)}")
        print(f"src-path-lint: {len(cites)} distinct paths, {sum(map(len, cites.values()))} citations")
        return 0
    dead = {p: c for p, c in cites.items() if not exists(p)}
    if "--report" in argv:
        for p in sorted(dead):
            for rel, i, line in dead[p]:
                print(f"{rel}:{i}: {p}    {line[:100]}")
        return 0
    base = load_baseline()
    bad = []
    for p in sorted(dead):
        if p not in base:
            for rel, i, _ in dead[p]:
                bad.append(f"{rel}:{i}: `{p}` does not exist — moved? point the citation at the new home")
    for p, why in sorted(base.items()):
        if not why:
            bad.append(f"baseline: `{p}` has no reason")
        if p not in cites:
            bad.append(f"baseline: `{p}` is no longer cited — remove the entry")
        elif exists(p):
            bad.append(f"baseline: `{p}` exists again — remove the entry")
    if bad:
        print("src-path-lint: a cited source path is dead\n  " + "\n  ".join(bad))
        return 1
    print(f"src-path-lint: ok — {len(cites)} cited paths, {len(base)} baselined")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
