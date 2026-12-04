#!/usr/bin/env python3
"""state-ledger-lint — every field that can hold state outside the tree is CLASSIFIED (D29).

The rule (charter D29, `AUDIT-2026-12-03-d`): state a person would expect back
lives in the entity tree. Holding it anywhere else is an exception somebody
DECIDED, with a reason about the data and a place it is written down.

The place is `docs/architecture/specs/REFERENCE-WHERE-STATE-LIVES.md`, whose
ledger has one row per field of the structs this lint walks:

    | `Struct.field` | class | where it lives, or why it does not |

class is one of (closed vocabulary — an unknown one is an error, never a default):
    render   DOM, closures, signatures, caches, subscription handles — no fact about the person
    runtime  in-flight work, results, liveness, probes; re-derived each session
    tree     a working copy whose RECORD is in the tree — the third column names the path
    exempt   touched by the person and deliberately not kept — the third column is the reason
    gap      should be in the tree and is not yet — the third column names its `B-<n>` row

A row `Struct.*` covers every field of a struct that is a pure per-frame
projection (an `*Output`), and must say so.

Fails on: a field with no row · a row naming a field that no longer exists ·
an unknown class · a `tree` row naming no path · a `gap` row naming no B-row
that exists in docs/plans/BACKLOG.md · an `exempt` row with no reason.

Why a ledger and not a grep for `RefCell`: the failure this exists for was a
field whose doc comment gave a reason, and the reason was wrong (*"the feature
can be reworked without touching a persisted entity"*). Nothing mechanical can
judge a reason. What a gate CAN do is make the decision unavoidable and put it
where the next reviewer reads it: a new field fails until somebody writes down
which of the five it is.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs/architecture/specs/REFERENCE-WHERE-STATE-LIVES.md"
BACKLOG = ROOT / "docs/plans/BACKLOG.md"
CLASSES = {"render", "runtime", "tree", "exempt", "gap"}

# The shell's two long-lived structs, by name.
SHELL = [
    ("src/shell/dom/mod.rs", "DomRenderer"),
    ("src/shell/app/mod.rs", "EntityApp"),
]
# Every window: a struct under views/ that carries a `window_id` (the window,
# its model, its output). Derived, so a new window is covered the day it lands.
VIEWS_GLOB = "src/shell/views/**/*.rs"
SKIP_FIELDS = {"window_id", "peer_id"}  # identity, recorded by the window index

FIELD = re.compile(r"^\s{4}(?:pub(?:\([^)]*\))?\s+)?([a-z_][a-z0-9_]*)\s*:")


def struct_body(src: str, name: str):
    m = re.search(r"pub(?:\([^)]*\))?\s+struct\s+" + re.escape(name) + r"\b[^{;]*\{", src)
    if not m:
        return None
    i = m.end() - 1
    depth = 0
    for k in range(i, len(src)):
        if src[k] == "{":
            depth += 1
        elif src[k] == "}":
            depth -= 1
            if depth == 0:
                return src[i + 1 : k]
    return None


def fields(body: str):
    out = []
    for line in body.split("\n"):
        m = FIELD.match(line)
        if m:
            out.append(m.group(1))
    return out


def walked():
    """{ 'Struct.field': 'path' } for every field the rule covers."""
    got = {}
    for path, name in SHELL:
        src = (ROOT / path).read_text()
        body = struct_body(src, name)
        if body is None:
            sys.exit(f"state-ledger-lint: struct {name} not found in {path} — the walk is blind, refusing")
        for f in fields(body):
            got[f"{name}.{f}"] = path
    for p in sorted(ROOT.glob(VIEWS_GLOB)):
        src = p.read_text()
        for m in re.finditer(r"pub(?:\([^)]*\))?\s+struct\s+(\w+)\b[^{;]*\{", src):
            name = m.group(1)
            body = struct_body(src, name)
            fs = fields(body or "")
            if "window_id" not in fs:
                continue
            for f in fs:
                if f not in SKIP_FIELDS:
                    got[f"{name}.{f}"] = str(p.relative_to(ROOT))
    return got


ROW = re.compile(r"^\|\s*`([A-Za-z_][A-Za-z0-9_]*)\.([a-z_][a-z0-9_]*|\*)`\s*\|\s*([a-z]+)\s*\|(.*)\|\s*$")


def ledger_rows():
    rows = {}
    errors = []
    for n, line in enumerate(LEDGER.read_text().split("\n"), 1):
        m = ROW.match(line)
        if not m:
            continue
        key = f"{m.group(1)}.{m.group(2)}"
        cls, note = m.group(3), m.group(4).strip()
        if key in rows:
            errors.append(f"{LEDGER.name}:{n}: `{key}` has two rows")
        rows[key] = (cls, note, n)
    return rows, errors


def main():
    if not LEDGER.exists():
        sys.exit(f"state-ledger-lint: {LEDGER} is missing")
    backlog = BACKLOG.read_text()
    have = set(re.findall(r"^## (B-\d+)\b", backlog, re.M))
    got = walked()
    rows, errors = ledger_rows()
    wild = {k.split(".")[0] for k in rows if k.endswith(".*")}

    for key, path in sorted(got.items()):
        struct = key.split(".")[0]
        if key not in rows and struct not in wild:
            errors.append(
                f"{path}: `{key}` holds state and has no ledger row — classify it in "
                f"{LEDGER.relative_to(ROOT)} (render · runtime · tree · exempt · gap)"
            )
    structs_seen = {k.split(".")[0] for k in got}
    for key, (cls, note, n) in sorted(rows.items(), key=lambda r: r[1][2]):
        struct, field = key.split(".")
        where = f"{LEDGER.name}:{n}"
        if field == "*":
            if struct not in structs_seen:
                errors.append(f"{where}: `{key}` — no such struct is walked any more; delete the row")
        elif key not in got:
            errors.append(f"{where}: `{key}` — no such field any more; delete the row")
        if cls not in CLASSES:
            errors.append(f"{where}: `{key}` has class `{cls}`, not one of {sorted(CLASSES)}")
        if cls == "tree" and "`" not in note:
            errors.append(f"{where}: `{key}` is `tree` but names no path or record in backticks")
        if cls == "gap":
            ids = re.findall(r"\bB-\d+\b", note)
            if not ids:
                errors.append(f"{where}: `{key}` is a `gap` with no B-row — a gap nobody scheduled is a decision nobody made")
            for b in ids:
                if b not in have:
                    errors.append(f"{where}: `{key}` cites {b}, which is not a row in BACKLOG.md")
        if cls == "exempt" and len(note) < 20:
            errors.append(f"{where}: `{key}` is `exempt` with no reason worth the name")

    counts = {}
    for key in got:
        cls = rows.get(key, rows.get(key.split(".")[0] + ".*", ("?",)))[0]
        counts[cls] = counts.get(cls, 0) + 1
    if errors:
        print("state-ledger-lint: FAIL")
        for e in errors:
            print("  " + e)
        return 1
    summary = " · ".join(f"{c} {counts.get(c, 0)}" for c in ["tree", "gap", "exempt", "runtime", "render"])
    print(f"state-ledger-lint: OK — {len(got)} fields classified ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
