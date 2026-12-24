#!/usr/bin/env python3
"""rewrite-ledger: B-178's enforcement point. Every read that decides a write is named.

A write derived from a read of the same path goes through `Peers::rewrite`,
which binds it on the hash it read (B-178). A blind write after a read
overwrites whatever landed between them: a second window, a sync. That is
F-5, and it was in 9 places before anything counted them.

What this lists: every production call of `read_for_write(` outside the
adapters that define it (`src/adapters/entity/peers.rs`, and since `B-345` phase 2 the port's write
side, `entity_sdk_port::write` (the app's `port_write.rs` until step 1 S4), which `Peers::rewrite*` delegates to, and the page's port impl
`src/adapters/entity/folder_peer.rs`, which answers it, and the port that declares it), keyed `<file> <innermost fn>`. Each
key must be a row in `tools/rewrite-ledger-baseline.txt` with a one-word
reason, and every row must still be live. The set must match EXACTLY, both
ways, as `fidelity-lint` does: a row that outlives its call re-admits one
silently, and a swap is what a count cannot see.

A row is legitimate only when the read decides a write to a DIFFERENT path
(`guard-*`) or decides no write at all. A read of P followed by a write of P
is a `Peers::rewrite`, never a row.

**And the synchronous road** (`B-183` item 3). Since `B-178` step 5 every
Direct write is kept before it is seen, so a synchronous read folds *written,
not visible yet* into *absent* — and nothing says `NotYet`. `B-182` was that
read deciding an answer, through two same-file helpers, in a file no step-5
inventory reached. So this also lists every production function that WRITES
and reads synchronously (`get_entity` / `has_entity` / `entity_read` /
`entity_hash` / `entity_header`, the port's `.read(…).entity()` / `.hash_at(`, `.store().get|has|list`, `location_index`,
`WorkStore::get|has|list`, `store.get|has|list`), directly or through a
helper defined in the SAME file (transitively), or in the same UNIT where one type's impl is split
across child modules (`UNIT_DIRS`: `src/shell/app/`). Same key, same baseline.

A heuristic: it names a call by the function it sits in, and it cannot tell
which write a read decides. That is why every row carries a reason someone
had to write. ⛔ Helpers are matched by name within one file only: by bare
name across the crate, `remove` and `collect` collide and it lists 178.
"""
import collections
import importlib.util
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), ".."))
BASELINE = os.path.join(ROOT, "tools", "rewrite-ledger-baseline.txt")
ADAPTERS = {
    "src/adapters/entity/peers.rs",
    # The one write engine, `PortWrite` with it (core-rust `-09-h` step 1; the app's `port_write.rs`
    # until `B-345` step 1 S4).
    "../entity-core-rust/bindings/sdk-conventions/port/src/write.rs",
    "src/adapters/entity/folder_peer.rs",
    # The port itself: `HostPeer::read_for_write`'s declaration and B's answer (`DirectPeer`).
    "../entity-core-rust/bindings/sdk-conventions/port/src/port.rs",
}
CALL = re.compile(r"\bread_for_write\(")
FN = re.compile(r"\bfn\s+(\w+)\s*(<[^>{]*>)?\s*\(")
SYNC_READ = re.compile(
    r"\b(get_entity|entity_read|has_entity|entity_hash|entity_header)\("
    r"|\.store\(\)\.(get|has|list)\w*\(|location_index\s*\.\s*(get|has|list)\w*\("
    r"|\bWorkStore::(get|has|list)\(|\bstore\.(get|has|list)\("
    # The port's spellings (`B-345` phase 3): a file moved onto `HostPeer` reads this way.
    r"|\.read\([^;{}]*?\)\s*\.entity\(\)|\.hash_at\("
)
WRITE = re.compile(
    r"\b(dispatch_write|seed_write|put_entity|put_over|put_if_absent|seed_remove|dispatch_remove|content_put)\("
    r"|\.put\(|\.remove\(|\.put_detached\(|\.remove_detached\(|\.rewrite\w*\("
)
CALLS = re.compile(r"\b([a-z_][a-z0-9_]*)\s*\(")
# Names too common to be a helper: a same-file fn by one of these is not followed.
GENERIC = {"get", "has", "list", "new", "from", "default", "fmt", "clone", "drop", "render_dom", "read", "entity",
           "load", "parse", "path", "build", "run", "into", "map", "from_entity", "to_entity", "decode", "encode",
           "spawn", "main"}

_spec = importlib.util.spec_from_file_location("wor", os.path.join(ROOT, "tools", "write-over-read-lint.py"))
_wor = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_wor)



def _walk_roots():
    """`src/` and every library member's `src/` (`tools/members.py`, 12-08 (i)): code moved into a
    package must not leave this gate's view."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from members import owned
    for root in ["src"] + [os.path.join(m, "src") for m in owned()]:
        yield from os.walk(os.path.join(ROOT, root))

def fn_spans(text):
    """(name, start, end) of every fn body, nested ones included."""
    out = []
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
        out.append((m.group(1), brace, j))
    return out


# One type's methods split across child modules are one unit for helper lookup:
# `app/` is `EntityApp`'s impl in several files, and inherent methods of one type
# cannot share a name, so matching by name across its files brings back none of
# the crate-wide collisions above. Without this, P6's cut of `app.rs` hid
# `process_actions`' sync read behind a helper in a sibling file (2026-11-23).
UNIT_DIRS = ("src/shell/app/",)


def unit_of(rel):
    return next((d for d in UNIT_DIRS if rel.startswith(d)), rel)


def live():
    found = set()
    units = collections.defaultdict(list)
    for dirpath, _dirs, files in _walk_roots():
        for name in files:
            if not name.endswith(".rs"):
                continue
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            if rel in ADAPTERS:
                continue
            text = _wor.read_text(path)
            spans = fn_spans(text)
            for call in CALL.finditer(text):
                inside = [s for s in spans if s[1] <= call.start() <= s[2]]
                fn = min(inside, key=lambda s: s[2] - s[1])[0] if inside else "<top>"
                found.add(f"{rel} {fn}")
            units[unit_of(rel)].append((rel, text, spans))
    for members in units.values():
        found |= sync_deciders(members)
    return found


def sync_deciders(members):
    """`<rel> <fn>` for every writing fn that reads synchronously, directly or
    through a helper in the same unit (a non-writing fn that does, transitively)."""
    fns = []
    for rel, text, spans in members:
        for name, start, end in spans:
            body = text[start:end]
            fns.append((rel, name, bool(SYNC_READ.search(body)), bool(WRITE.search(body)), set(CALLS.findall(body))))
    helpers = {n for _, n, rd, wr, _ in fns if rd and not wr} - GENERIC
    while True:
        more = {n for _, n, _, wr, c in fns if not wr and n not in GENERIC and n not in helpers and c & helpers}
        if not more:
            break
        helpers |= more
    return {f"{rel} {n}" for rel, n, rd, wr, c in fns if wr and (rd or (c & helpers) - {n})}


def baseline():
    rows = {}
    if not os.path.exists(BASELINE):
        return rows
    with open(BASELINE, encoding="utf-8") as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if not line:
                continue
            parts = line.split()
            if len(parts) < 3:
                print(f"rewrite-ledger: FAIL — malformed row {line!r}; expected <path> <fn> <reason>")
                sys.exit(1)
            rows[f"{parts[0]} {parts[1]}"] = parts[2]
    return rows


def main():
    found, rows = live(), baseline()
    new, gone = sorted(found - rows.keys()), sorted(rows.keys() - found)
    if new:
        print("rewrite-ledger: FAIL — a read decides a write, and nothing names it:")
        for k in new:
            print(f"      {k}")
        print("\n  A read of P then a write of P is `Peers::rewrite` (B-178), never a row.")
        print("  A read of P that decides a write of Q: add `<path> <fn> guard-<why>`.")
    if gone:
        print("rewrite-ledger: FAIL — rows with no live call (remove them in this commit):")
        for k in gone:
            print(f"      {k}")
    if new or gone:
        return 1
    print(f"rewrite-ledger: OK — {len(found)} read(s) deciding a write, every one named")
    return 0


if __name__ == "__main__":
    sys.exit(main())
