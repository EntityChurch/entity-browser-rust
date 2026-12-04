#!/usr/bin/env python3
"""rewrite-ledger: B-178's enforcement point. Every read that decides a write is named.

A write derived from a read of the same path goes through `Peers::rewrite`,
which binds it on the hash it read (B-178). A blind write after a read
overwrites whatever landed between them: a second window, a sync. That is
F-5, and it was in 9 places before anything counted them.

What this lists: every production call of `read_for_write(` outside the
adapter that defines it (`src/peers.rs`), keyed `<file> <innermost fn>`. Each
key must be a row in `tools/rewrite-ledger-baseline.txt` with a one-word
reason, and every row must still be live. The set must match EXACTLY, both
ways, as `fidelity-lint` does: a row that outlives its call re-admits one
silently, and a swap is what a count cannot see.

A row is legitimate only when the read decides a write to a DIFFERENT path
(`guard-*`) or decides no write at all. A read of P followed by a write of P
is a `Peers::rewrite`, never a row.

A heuristic: it names a call by the function it sits in, and it cannot tell
which write a read decides. That is why every row carries a reason someone
had to write.
"""
import importlib.util
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), ".."))
BASELINE = os.path.join(ROOT, "tools", "rewrite-ledger-baseline.txt")
ADAPTERS = {"src/peers.rs"}
CALL = re.compile(r"\bread_for_write\(")
FN = re.compile(r"\bfn\s+(\w+)\s*(<[^>{]*>)?\s*\(")

_spec = importlib.util.spec_from_file_location("wor", os.path.join(ROOT, "tools", "write-over-read-lint.py"))
_wor = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_wor)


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


def live():
    found = set()
    for dirpath, _dirs, files in os.walk(os.path.join(ROOT, "src")):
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
    return found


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
