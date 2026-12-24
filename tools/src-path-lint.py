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

**And a module path in a string** (`"domain::content_site::publish::tests::emit_x"`, the spelling an
`--exact` test filter uses): one whose first segment is a module `src/lib.rs` declares, or any shaped like
a test path (`…::tests…`), is resolved through the files — directories, the file, its `mod`s, the item.

Under `src/` and every workspace member's `src/`, **string literals only**: a path in one is a census's key (`file_kinds` names files by
path). What is NOT read: `src/`'s comments and code (a module's doc naming another module is prose,
and the compiler checks `mod`/`use`), build outputs under `target/`, and a shell variable spelled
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

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rustlex import string_literals, strip  # noqa: E402  (the shared lexer, plan §3b Q3)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "tools", "src-path-lint-baseline.txt")
SCAN_DIRS = ("tools", "tests", "src-tauri/tests", "backend/tests")
SCAN_FILES = ("Makefile", "Cargo.toml", "Trunk.toml", "build.rs", ".gitignore", "CANONICAL-DOCS.toml", "index.html",
              "recovery-preview.html", "assets/sw.js")
SKIP_DIRS = {"target", "__pycache__", ".git", "node_modules"}
SELF = {"tools/src-path-lint.py", "tools/src-path-lint-baseline.txt",
        # Its new-file canaries name paths that must NOT exist; it refuses a plant whose home is gone,
        # which is this lint's question asked of every path it names.
        "tools/lint-canaries.py"}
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
# …and a MODULE path in a string, `"domain::content_site::publish::tests::emit_x"`: libtest names a
# test by the module that DEFINES it, so `--exact` with a moved module's path matches nothing. P5's
# `content_site` move left four such fixture paths for 25 commits, 9 e2e tests red, and `make test` never
# compiles that file (2026-11-23, `948c9a90`). A string is read as one when its first segment is a
# module `src/lib.rs` declares (derived below; the crate root since plan P8), and it is resolved through the
# FILES, never a re-export.
# A `format!` tail, `…::tests::{name}`, is resolved as far as its literal prefix.
def top_mods():
    with open(os.path.join(ROOT, "src", "lib.rs"), encoding="utf-8") as fh:
        mods = re.findall(r"^\s*(?:pub(?:\(crate\))?\s+)?mod\s+(\w+)\s*;", fh.read(), re.M)
    if not mods:
        # The crate root moved once (P8) and this read went quiet with it: no module, no MODPATH match, a
        # green run. Red instead.
        sys.exit("src-path-lint: src/lib.rs declares no module, so no module path can be checked")
    return mods


TOP = top_mods()
MODPATH = re.compile(r'"((?:' + "|".join(TOP) + r')(?:::[A-Za-z_][A-Za-z0-9_]*)+)(?=(?:::\{[^"]*)?")')
# …and any string shaped like a TEST path, whatever its first segment: the string a move breaks is spelled
# from the module's OLD home, whose first segment is no longer a top module (`"content_site::publish::tests::…"`).
TESTPATH = re.compile(r'"([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*::tests(?:::[A-Za-z_][A-Za-z0-9_]*)*)(?=(?:::\{[^"]*)?")')
ITEM = r"\b(?:fn|mod|struct|enum|trait|type|const|static|union|macro_rules!)\s+"


def declared_docs():
    """The Markdown documents `CANONICAL-DOCS.toml` declares durable, read from the file, never listed
    here: every `[[doc]]` and `[[living]]` (by `path` or `glob`), and every `.md` under an `[[area]]` of
    kind `memory`, recursively. A P5/Q4 move left 100 `src/` citations in the `[[doc]]`s dead with no gate
    reading them (2026-11-23); and until 2026-11-25 only `path = "*.md"` lines were read, so a `[[living]]`
    glob and memory were never checked, and unpublishing the charter or folding GOTCHAS into memory (the
    docs restructure) would have been read as fine by a scan that had stopped looking. Not read: a
    `[[living]]` file inside an area of kind `status`/`archive`/`outbox` (below)."""
    import glob as globmod
    text = open(os.path.join(ROOT, "CANONICAL-DOCS.toml"), encoding="utf-8").read()
    out, dated = [], []
    for kind, body in re.findall(r"^\[\[(\w+)\]\]\s*\n((?:(?!^\[\[).*\n?)*)", text, re.M):
        field = dict(re.findall(r'^\s*(\w+)\s*=\s*"([^"]*)"', body, re.M))
        if kind in ("doc", "living"):
            if field.get("path", "").endswith(".md"):
                out.append(field["path"])
            elif field.get("glob", "").endswith(".md"):
                out.extend(sorted(os.path.relpath(g, ROOT) for g in globmod.glob(os.path.join(ROOT, field["glob"]))))
        elif kind == "area" and field.get("kind") in ("status", "archive", "outbox"):
            dated.append(field["path"].rstrip("/") + "/")
        elif kind == "area" and field.get("kind") == "memory":
            for dirpath, _dirs, files in os.walk(os.path.join(ROOT, field["path"])):
                out.extend(os.path.relpath(os.path.join(dirpath, f), ROOT) for f in sorted(files) if f.endswith(".md"))
    # ⛔ A `[[living]]` file inside a DATED area (a tracker under `docs/status/`) is a record: its rows cite
    # our paths as of the tip each row names, so a path that has moved since is history, not drift.
    return [p for p in dict.fromkeys(out)
            if os.path.isfile(os.path.join(ROOT, p)) and not any(p.startswith(d) for d in dated)]


def tracked(d):
    """The files under `d` git does not ignore (tracked, or new and not yet added), or None when git cannot say (no repo, no binary).

    ⛔ **What the tree holds, never what an ignored run left on this disk**: a git-ignored `tools/run-env/`
    left by a September run cited a path the five-parts move retired, and the lint went red on
    one host for every branch — a finding about nobody's tree."""
    import subprocess
    try:
        out = subprocess.run(["git", "-C", ROOT, "ls-files", "-z", "-co", "--exclude-standard", "--", d],
                             capture_output=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return None
    return [p for p in out.decode("utf-8", "replace").split("\0") if p]


def sources():
    yield from declared_docs()
    for d in SCAN_DIRS:
        files = tracked(d)
        if files is not None:
            yield from (p for p in files if not set(p.split("/")[:-1]) & set(SKIP_DIRS))
            continue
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
            for m in {m.group(1): m for r in (MODPATH, TESTPATH) for m in r.finditer(line)}.values():
                out.setdefault(m.group(1), []).append((rel, i, line.strip()))
    # …and a path in a STRING LITERAL under src/, which is a census's key, not prose: file_kinds'
    # blob-pointer census named two files by path and went red when they moved (2026-11-23, Q4).
    # Only one that starts in a directory src/ HAS (read from disk): a fixture's sample tree
    # (`src/lib/util.rs`, `src/a.js`) is test data that only looks like a citation.
    ours = set(os.listdir(os.path.join(ROOT, "src")))
    for dirpath, dirnames, filenames in (w for top in code_roots() for w in os.walk(os.path.join(ROOT, top))):
        for n in filenames:
            if not n.endswith(".rs"):
                continue
            rel = os.path.relpath(os.path.join(dirpath, n), ROOT)
            with open(os.path.join(ROOT, rel), encoding="utf-8") as fh:
                text = fh.read()
            for start, end in string_literals(text):
                for m in PATH.finditer(text[start:end]):
                    p = m.group(1).rstrip(".")
                    if not p.startswith("src/") or p.split("/")[1] not in ours:
                        continue
                    line_no = text.count("\n", 0, start + m.start()) + 1
                    out.setdefault(p, []).append((rel, line_no, text[start:end][:100]))
    return out


def code_roots():
    """`src/`, and every workspace member's `src/` (read from `Cargo.toml`'s `members`, never listed here):
    `files-handler/` took F-2's record encoder out of `src/` on 2026-11-25, and a scan of `src/` alone
    would not have seen a census key there."""
    text = open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8").read()
    m = re.search(r"^members\s*=\s*\[([^\]]*)\]", text, re.M)
    members = re.findall(r'"([^"]+)"', m.group(1)) if m else []
    return ["src"] + [f"{d}/src" for d in members if os.path.isdir(os.path.join(ROOT, d, "src"))]


def exists(p):
    if "::" in p:
        return module_exists(p)
    return os.path.exists(os.path.join(ROOT, p.rstrip("/")))


def module_exists(p):
    """`a::b::c::item`: directories, then a file, then `mod`s and the item inside it."""
    segs, d, f, i = p.split("::"), os.path.join(ROOT, "src"), None, 0
    while i < len(segs):
        if os.path.isdir(os.path.join(d, segs[i])):
            d, i = os.path.join(d, segs[i]), i + 1
            continue
        if os.path.isfile(os.path.join(d, segs[i] + ".rs")):
            f, i = os.path.join(d, segs[i] + ".rs"), i + 1
        break
    if f is None:
        f = os.path.join(d, "mod.rs")  # the rest is inside the directory's own module
        if not os.path.isfile(f):
            return False
    if i == len(segs):
        return True
    with open(f, encoding="utf-8") as fh:
        text = strip(fh.read())
    return all(re.search(r"\bmod\s+" + s + r"\b", text) for s in segs[i:-1]) and bool(
        re.search(ITEM + re.escape(segs[-1]) + r"\b", text))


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
    mods = sum(1 for p in cites if "::" in p)
    print(f"src-path-lint: ok — {len(cites) - mods} cited paths, {mods} module paths, {len(base)} baselined")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
