#!/usr/bin/env python3
"""enforcement-lint — every name an *Enforcement* clause cites must still exist (plan P1, §5).

METHODOLOGY §3: *a discipline with no enforcement point does not count.* A clause naming a test, a
file or a tool that has since been deleted or renamed reads exactly like a live one, and the 11-20
re-measure found three such (D9-residency's `assert_no_sync_large_reads`, D16-open's two core
tests). This makes the name the thing checked, not the reader's memory.

What it reads: in every SOURCE — the charter, and every `.md` under `docs/agents/memory/`, recursively —
the text from each `Enforcement` label to the end of its paragraph (or the next `Per-diff question` /
`Converse` label). What it checks, per backticked span:

- a **path** (`tests/x.rs`, `tools/y.py`, `core/store/...`) must exist — here, or in
  `../entity-core-rust` when it is spelled from core's root (`core/`, `extensions/`, `bindings/`);
- a **`a::b::name`**, a bare **snake_case** name or a **CamelCase** one must be DEFINED — `fn`/`struct`/`const`/… in Rust, `def` in Python, `function` in JS — in either tree;
- an **UPPER_CASE** name must be defined as a `const`/`static`, or be a **knob**: a Makefile variable
  (`NAME ?=`, `$(NAME)`) or an environment variable a script reads (`${NAME`, `$NAME`, `environ…"NAME"`);
  a bare **`file.rs`** must exist in a tree;
- a **`make <verb>`** must be a Makefile target.

Anything else (prose in backticks, an id like `B-165`, a call fragment like `.shared(`) is not a
name and is skipped. A span with `…` is an abbreviation and is skipped.

A path is checked only when it starts somewhere real: a directory at this repo's root, core's root, or
`../`. `system/peer` is a TREE path and is not a file.

The baseline (`tools/enforcement-lint-baseline.txt`) lists the names dead today, each `name  # why`; a
NEW dead name fails, and so does a baseline entry that resolves again or is no longer cited. The one
legitimate entry is a clause that names a deleted point ON PURPOSE, to say it is gone — say so in the
reason.

⛔ **The sources are a DERIVED population, and the clause count has a floor** (`# clauses-floor: N` in the
baseline). Until 2026-11-25 this read one hard-coded path, and moving the AP catalog out of the charter
(20 of its 30 clauses) would have dropped them from the check and printed OK. A move between sources keeps
the count; a count below the floor is the instrument going blind, and fails. Raise the floor when clauses
are added (`--write-baseline` records the current count); lower it only with the commit that deletes a
clause on purpose.

    python3 tools/enforcement-lint.py            # check against the baseline
    python3 tools/enforcement-lint.py --report   # every dead name with its charter line, exit 0
    python3 tools/enforcement-lint.py --write-baseline
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORE = os.path.normpath(os.path.join(ROOT, "..", "entity-core-rust"))
CHARTER = "docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md"
# Every durable rule-bearing doc: the charter, and memory (where the AP catalog and GOTCHAS are moving).
SOURCE_DIRS = ("docs/agents/memory",)
FLOOR = re.compile(r"^#\s*clauses-floor:\s*(\d+)")
BASELINE = os.path.join(ROOT, "tools", "enforcement-lint-baseline.txt")

LABEL = re.compile(r"\*{1,2}Enforcement\b")
STOP = re.compile(r"\*{1,2}(Per-diff question|Converse)\b")
SPAN = re.compile(r"`([^`]+)`")
DEF = re.compile(
    r"\b(?:fn|struct|enum|trait|type|const|static|mod|macro_rules!|def|function|class)\s+([A-Za-z_][A-Za-z0-9_]*)"
)
VARIANT = re.compile(r"^\s*([A-Z][A-Za-z0-9]*)\b", re.M)
SKIP_DIRS = {".git", "dist", "node_modules", "vendor"}
SRC_EXT = (".rs", ".py", ".js", ".sh", ".html")
# Where a cited name can be defined. Walking the whole of either tree is 15 s of target dirs and docs.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from members import members  # noqa: E402  (derived from Cargo.toml, AP77)
# ⛔ Every workspace member, DERIVED (B-341 1b): the list named `backend/` and no other member, so a name a
# memory clause cites went "dead" the moment its code moved into a package (`apply_supersession`,
# 12-08 (j)) — the same blindness the five domain lints had on 12-08 (i).
HERE_CODE = ("src", "tests", "tools", "src-tauri/src", "src-tauri/tests", "build.rs", "index.html", "sw.js") + tuple(
    p for m in members() for p in (f"{m}/src", f"{m}/tests"))
CORE_CODE = ("core", "extensions", "bindings", "tools", "tests")
CORE_ROOTS = ("core/", "extensions/", "bindings/")


FILES = set()  # every basename definitions() walked, for a bare `x.rs`


def definitions(root, parts):
    names = set()
    if not os.path.isdir(root):
        return names
    walk = []
    for part in parts:
        full = os.path.join(root, part)
        if os.path.isfile(full):
            walk.append((root, [], [part]))
        elif os.path.isdir(full):
            walk.extend(os.walk(full))
    for dirpath, dirs, files in walk:
        FILES.update(files)
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS and not d.startswith("target")]
        # Relative to the root walked: on the absolute path, a checkout that sits under any
        # `target*` directory skipped every file and resolved nothing (found by lint-canaries).
        if any(c.startswith("target") for c in os.path.relpath(dirpath, root).split(os.sep)):
            continue
        for f in files:
            if not f.endswith(SRC_EXT):
                continue
            try:
                body = open(os.path.join(dirpath, f), encoding="utf-8", errors="replace").read()
            except OSError:
                continue
            names.update(DEF.findall(body))
            if f.endswith(".rs"):
                names.update(VARIANT.findall(body))
    return names


KNOB = re.compile(
    r"^([A-Z][A-Z0-9_]*)\s*[?:+]?=|\$\(([A-Z][A-Z0-9_]*)\)|\$\{([A-Z][A-Z0-9_]*)|\$([A-Z][A-Z0-9_]*)\b"
    r"|environ(?:\.get)?\(?\[?\s*[\"']([A-Z][A-Z0-9_]*)[\"']"
    r"|env::var(?:_os)?\(\s*\"([A-Z][A-Z0-9_]*)\"|\s-e\s+([A-Z][A-Z0-9_]*)=",
    re.M,
)


def knobs():
    """Every make variable and environment variable this repo's Makefile, scripts and Rust read."""
    names = set()
    paths = [os.path.join(ROOT, "Makefile"), os.path.join(ROOT, "build.rs")]
    for top in ("tools", "tests", "src", "src-tauri/src", "backend/src"):
        for dirpath, dirs, files in os.walk(os.path.join(ROOT, top)):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS and not d.startswith("target")]
            paths.extend(os.path.join(dirpath, f) for f in files if f.endswith((".sh", ".py", ".rs")))
    for path in paths:
        try:
            body = open(path, encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        for groups in KNOB.findall(body):
            names.update(g for g in groups if g)
    return names


def make_targets():
    try:
        body = open(os.path.join(ROOT, "Makefile"), encoding="utf-8").read()
    except OSError:
        return set()
    return set(re.findall(r"^([a-z][a-z0-9_-]*):", body, re.M))


def clauses(text):
    """(line, clause) for every Enforcement label: from the label to the paragraph's end or a stop label."""
    lines = text.split("\n")
    out = []
    for i, line in enumerate(lines):
        for m in LABEL.finditer(line):
            buf = [line[m.start():]]
            j = i + 1
            while j < len(lines) and lines[j].strip() and not re.match(r"^\s*[-*] |^\s*\d+\. |^#", lines[j]) \
                    and not LABEL.search(lines[j]):
                buf.append(lines[j])
                j += 1
            clause = "\n".join(buf)
            stop = STOP.search(clause, 1)
            out.append((i + 1, clause[: stop.start()] if stop else clause))
    return out


def names_in(clause):
    for raw in SPAN.findall(clause):
        # A span wrapped across lines is one name: `a_long_test_` + newline + `name`.
        yield re.sub(r"\n\s*", "", raw).strip()


def classify(name):
    if "…" in name or "..." in name or " " in name.replace("make ", "", 1) and not name.startswith("make "):
        return None
    if name.startswith("make "):
        verb = name.split()[1]
        return ("make", verb) if re.fullmatch(r"[a-z][a-z0-9_-]*", verb) else None
    if "/" in name and re.fullmatch(r"[A-Za-z0-9_./-]+", name) and not name.startswith(("/", "http")):
        if "{" in name or "*" in name or name.endswith("/") and name.count("/") == 1:
            return None
        head = name.split("/")[0]
        if head in ("..", ".") or name.startswith(CORE_ROOTS) or os.path.isdir(os.path.join(ROOT, head)):
            return ("path", name)
        return None
    ident = name.rstrip("()")
    if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)+", ident):
        return ("ident", ident.split("::")[-1])
    if re.fullmatch(r"[a-z][a-z0-9]*(_[a-z0-9]+)+", ident):
        return ("ident", ident)
    if re.fullmatch(r"[A-Z][a-z0-9]+([A-Z][a-z0-9]+)+", ident):
        return ("ident", ident)
    if re.fullmatch(r"[a-z0-9_]+\.(rs|py|sh|js|html|toml)", name):
        return ("file", name)
    if re.fullmatch(r"[A-Z][A-Z0-9]*(_[A-Z0-9]+)+", ident):
        return ("ident", ident)
    return None


def sources():
    """The charter, then every `.md` under SOURCE_DIRS, sorted — relative paths."""
    out = [CHARTER]
    for d in SOURCE_DIRS:
        for dirpath, dirs, files in os.walk(os.path.join(ROOT, d)):
            dirs.sort()
            for f in sorted(files):
                if f.endswith(".md"):
                    out.append(os.path.relpath(os.path.join(dirpath, f), ROOT))
    return out


def read_floor():
    try:
        for line in open(BASELINE, encoding="utf-8"):
            m = FLOOR.match(line)
            if m:
                return int(m.group(1))
    except OSError:
        pass
    return None


def read_baseline():
    """name -> reason."""
    out = {}
    try:
        for line in open(BASELINE, encoding="utf-8"):
            if not line.strip() or line.startswith("#"):
                continue
            name, _, why = line.partition("#")
            out[name.strip()] = why.strip()
    except OSError:
        pass
    return out


def main(argv):
    defs = definitions(ROOT, HERE_CODE) | definitions(CORE, CORE_CODE) | knobs()
    targets = make_targets()
    core_seen = os.path.isdir(CORE)
    dead = {}  # name -> first "path:line" citing it
    unlooked = set()
    n_clauses = 0
    for src in sources():
        text = open(os.path.join(ROOT, src), encoding="utf-8").read()
        found = clauses(text)
        n_clauses += len(found)
        for line, clause in found:
            check_clause(f"{src}:{line}", clause, defs, targets, core_seen, dead, unlooked)
    return report(argv, dead, unlooked, n_clauses)


def check_clause(where, clause, defs, targets, core_seen, dead, unlooked):
    for name in names_in(clause):
        kind = classify(name)
        if kind is None:
            continue
        what, key = kind
        if what == "make":
            ok = key in targets
        elif what == "path":
            here = os.path.exists(os.path.join(ROOT, key))
            if key.startswith(CORE_ROOTS) and not here:
                if not core_seen:
                    unlooked.add(name)
                    continue
                ok = os.path.exists(os.path.join(CORE, key))
            elif key.startswith("../../") and not here and not os.path.isdir(
                    os.path.join(ROOT, "../..", key[6:].split("/")[0])):
                # Above the siblings: outside what `make lint`'s container mounts. Could not look.
                unlooked.add(name)
                continue
            else:
                ok = here
        elif what == "file":
            ok = key in FILES
        else:
            ok = key in defs
        if not ok:
            dead.setdefault(name, where)


def report(argv, dead, unlooked, n_clauses):
    if unlooked:
        print(f"enforcement-lint: ⚠ could not look — {len(unlooked)} path(s) outside what this run can see, unchecked "
              f"(not clean): {', '.join(sorted(unlooked))}")
    if "--report" in argv:
        for name, line in sorted(dead.items(), key=lambda kv: kv[1]):
            print(f"{line}: `{name}` does not resolve")
        print(f"enforcement-lint: {len(dead)} dead name(s) in {n_clauses} clause(s)")
        return 0
    base = read_baseline()
    if "--write-baseline" in argv:
        with open(BASELINE, "w", encoding="utf-8") as f:
            f.write("# enforcement-lint baseline — names an Enforcement clause cites that do not resolve.\n")
            f.write("# `name  # why`. Ratchet DOWN only: fix the clause (or the name), then delete the line.\n")
            f.write(f"# clauses-floor: {n_clauses}\n")
            for name in sorted(dead):
                f.write(f"{name}  # {base.get(name, 'TODO: why is this cited dead?')}\n")
        print(f"enforcement-lint: baseline written, {len(dead)} name(s), floor {n_clauses} clause(s)")
        return 0
    new = sorted(set(dead) - set(base))
    stale = sorted(set(base) - set(dead))
    unexplained = sorted(n for n, why in base.items() if not why or why.startswith("TODO"))
    for name in new:
        print(f"enforcement-lint: NEW dead name {dead[name]}: `{name}` — the clause cites something that does not exist")
    for name in stale:
        print(f"enforcement-lint: baseline entry `{name}` resolves now or is no longer cited — delete it from {os.path.relpath(BASELINE, ROOT)}")
    for name in unexplained:
        print(f"enforcement-lint: baseline entry `{name}` carries no reason — say why the clause cites it dead")
    floor = read_floor()
    blind = floor is None or n_clauses < floor
    if floor is None:
        print("enforcement-lint: the baseline has no `# clauses-floor: N` line — a lint with no floor cannot tell a move from blindness")
    elif n_clauses < floor:
        print(f"enforcement-lint: {n_clauses} Enforcement clause(s) found, floor {floor} — a source moved out of view "
              f"(add its directory to SOURCE_DIRS), or a clause was deleted (lower the floor in that commit)")
    if new or stale or unexplained or blind:
        return 1
    print(f"enforcement-lint: OK — {n_clauses} clause(s) in {len(sources())} source(s), {len(dead)} dead name(s), all in the baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
