#!/usr/bin/env python3
"""write-over-read-lint: AP96's enforcement point for a NEW writer.

AP96: a synchronous tree read answers `None` for *not read yet* as well as for
*absent*, and a writer that takes that `None` for absent writes a default, or
the whole value, over a body still being read. `B-161` fixed 20 of 24 such
writers by hand (`Peers::read_for_write` -> `WriteBase::{Here, Absent, NotYet}`),
and the charter's AP96 entry names what was missing: a check that a new one has
not appeared.

What it counts, per function body outside test-gated items (`tools/rustlex.py`): a synchronous
`get_entity(` (or the port's `.read(…).entity()`, `B-345`) whose answer is defaulted or presence-tested in the same statement
(`unwrap_or_default()`, `unwrap_or(`, `unwrap_or_else(`, `.is_some()`,
`.is_none()`, `.is_some_and(`), in a function that also writes
(`dispatch_write(`, `seed_write(`, `.put(`, `.put_detached(`, `put_entity(`). **And through one
helper:** most of `B-161`'s writers defaulted the read in a helper
(`fn read_x(..) { get_entity(..).unwrap_or_default() }`) and wrote in the
caller, so a writing function that CALLS such a helper by name counts too — **one hop, by
measurement**: following helpers of helpers by name grew 15 helpers to 50 at depth 2 and 2429 at
the fixpoint (common names, and writes through `change_state`/`rewrite` it does not see), so a
refactor that adds a layer CAN retire a site. A ratchet-down therefore names its site:
`--list` prints every counted site, and the commit says which left and why (2026-11-23, P6:
`process_actions -> singleton_windows_enabled` left when the helper began calling
`read_state_for`; it decides focus-or-spawn and writes nothing over the setting). A heuristic on purpose: it cannot tell
a read the write depends on from one beside it, so it is baseline-ratcheted like
`tools/ui-lint.sh`. The counts must EQUAL `tools/write-over-read-lint-baseline.txt`.

Went UP: read through `Peers::read_for_write` (write nothing on `NotYet`), ask
presence with `has_entity`, or await the read (`get_entity_async`). If the site
genuinely does not write on that answer, say why in a comment beside it and
ratchet the baseline in the SAME commit:

    python3 tools/write-over-read-lint.py --update-baseline

Went DOWN: ratchet it down in the same commit, which is the point.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rustlex import strip, strip_test_items  # noqa: E402  (the shared lexer, plan §3b Q3)

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), ".."))
BASELINE = os.path.join(ROOT, "tools", "write-over-read-lint-baseline.txt")
KEY = "write_over_read"

# The port's spelling of the same read (`B-345` phase 3): `port.read(p).entity()` folds *loading* into
# `None` exactly as `get_entity` does. Without it, moving a file onto the port retired its sites unseen.
READ = re.compile(r"\bget_entity\(|\.read\((?=[^;]*?\)\s*\.entity\(\))")
DEFAULTED = re.compile(
    r"unwrap_or_default\(\)|unwrap_or\(|unwrap_or_else\(|\.is_some\(\)|\.is_none\(\)|\.is_some_and\(|\.is_none_or\("
)
WRITE = re.compile(r"\bdispatch_write\(|\bseed_write\(|\.put\(|\.put_detached\(|\bput_entity\(")
FN = re.compile(r"\bfn\s+(\w+)\s*(<[^>{]*>)?\s*\(")



def _walk_roots():
    """`src/` and every library member's `src/` (`tools/members.py`, 12-08 (i)): code moved into a
    package must not leave this gate's view."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from members import owned
    for root in ["src"] + [os.path.join(m, "src") for m in owned()]:
        yield from os.walk(os.path.join(ROOT, root))

def fn_bodies(text):
    for m in FN.finditer(text):
        brace = text.find("{", m.end())
        semi = text.find(";", m.end())
        if brace == -1 or (semi != -1 and semi < brace):
            continue
        depth, j = 0, brace
        while j < len(text):
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        yield m.group(1), text[brace:j + 1]


def read_text(path):
    """Product code through the shared lexer (`tools/rustlex.py`): comments and strings out, and
    every test-gated item. This file's own regex cut a line at a `//` inside a string."""
    with open(path, encoding="utf-8") as f:
        return strip_test_items(strip(f.read()))


def defaulted_reads(body):
    """Statements in `body` that read synchronously and default the answer."""
    out = []
    for r in READ.finditer(body):
        end = body.find(";", r.end())
        stmt = body[r.start():end if end != -1 else len(body)]
        if DEFAULTED.search(stmt):
            out.append(stmt)
    return out


def defaulting_helpers(texts):
    """Names of functions, anywhere in `src/`, that hand back a defaulted read."""
    names = set()
    for text in texts:
        for name, body in fn_bodies(text):
            if defaulted_reads(body) and not WRITE.search(body):
                names.add(name)
    return names


def sites(path, helpers=frozenset()):
    """What `count` counts in one file: `(fn, "read", statement)` and `(fn, "helper", name)`,
    each kind of site once per file (the fn is the first writer seen with it)."""
    text = read_text(path)
    seen = {}
    for name, body in fn_bodies(text):
        if not WRITE.search(body):
            continue
        for stmt in defaulted_reads(body):
            seen.setdefault(("read", " ".join(stmt.split())), name)
        for h in helpers:
            if re.search(r"\b" + re.escape(h) + r"\(", body):
                seen.setdefault(("helper", h), name)
    return seen


def count(path, helpers=frozenset()):
    return len(sites(path, helpers))


def measure():
    paths = []
    for dirpath, _, files in _walk_roots():
        paths += [os.path.join(dirpath, n) for n in files if n.endswith(".rs")]
    helpers = defaulting_helpers(read_text(p) for p in paths)
    counts = {}
    for p in paths:
        c = count(p, helpers)
        if c:
            counts[os.path.relpath(p, ROOT)] = c
    return counts


def render(counts):
    return "".join(f"{p} {KEY}={c}\n" for p, c in sorted(counts.items()))


def list_sites():
    paths = []
    for dirpath, _, files in _walk_roots():
        paths += [os.path.join(dirpath, n) for n in files if n.endswith(".rs")]
    helpers = defaulting_helpers(read_text(p) for p in paths)
    for p in sorted(paths):
        for (kind, what), fn in sorted(sites(p, helpers).items()):
            print(f"{os.path.relpath(p, ROOT)} {fn} {kind}: {what[:100]}")
    return 0


def main():
    if "--list" in sys.argv:
        return list_sites()
    counts = measure()
    if "--update-baseline" in sys.argv:
        with open(BASELINE, "w", encoding="utf-8") as f:
            f.write(render(counts))
        print(f"write-over-read-lint: baseline written ({sum(counts.values())} sites in {len(counts)} files)")
        return 0
    try:
        with open(BASELINE, encoding="utf-8") as f:
            base = f.read()
    except FileNotFoundError:
        print("write-over-read-lint: FAIL — no baseline; run with --update-baseline")
        return 1
    want = {}
    for line in base.splitlines():
        if line.strip():
            p, kv = line.rsplit(" ", 1)
            want[p] = int(kv.split("=", 1)[1])
    if counts == want:
        print(f"write-over-read-lint: OK — matches baseline ({sum(counts.values())} sites in {len(counts)} files)")
        return 0
    print("write-over-read-lint: FAIL — a synchronous read defaulted beside a write changed (AP96):")
    for p in sorted(set(counts) | set(want)):
        a, b = want.get(p, 0), counts.get(p, 0)
        if a != b:
            print(f"  {p}: baseline {a}, now {b}" + ("  ← NEW: read through Peers::read_for_write" if b > a else "  ← went down: ratchet the baseline"))
    print("  see the header of tools/write-over-read-lint.py")
    return 1


if __name__ == "__main__":
    sys.exit(main())
