#!/usr/bin/env python3
"""doc-attr-lint: no doc comment directly under an attribute line, anywhere in `src/`.

An item's head is its doc comment, then its attributes. A `///` line straight after
a `#[...]` line means two heads are stacked: a function was inserted between a doc
and the item it described, so rustdoc gives the lower item both docs and the inserted
one none. P6's cuts of `app.rs` found six such fusions (2026-11-23), two of them with
the inserted item's `#[cfg]` left between the docs, which is the shape this check
can see. The other four were one doc directly on another, which no structure tells
apart from two paragraphs: when you cut or insert, read each moved fn's first doc line.

A doc that belongs to ONE item with a duplicate `#[cfg]` inside it is flagged too:
put the attribute after the doc. There is no baseline; the count is zero.

    python3 tools/doc-attr-lint.py
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
ATTR = re.compile(r"^\s*#\[")
DOC = re.compile(r"^\s*///")


def main():
    src = os.path.join(ROOT, "src")
    if not os.path.isdir(src):
        print("doc-attr-lint: FAIL — no src/ to read")
        return 1
    hits = []
    for dirpath, _, files in os.walk(src):
        for name in files:
            if not name.endswith(".rs"):
                continue
            path = os.path.join(dirpath, name)
            with open(path, encoding="utf-8") as f:
                lines = f.read().split("\n")
            for i in range(1, len(lines)):
                if ATTR.match(lines[i - 1]) and DOC.match(lines[i]):
                    hits.append(f"  {os.path.relpath(path, ROOT)}:{i + 1}: {lines[i].strip()[:80]}")
    if hits:
        print("doc-attr-lint: FAIL — a doc comment directly under an attribute (two item heads stacked):")
        print("\n".join(hits))
        print("  move the doc to the item it describes, or the attribute below its item's doc")
        return 1
    print("doc-attr-lint: OK — no doc comment under an attribute line in src/")
    return 0


if __name__ == "__main__":
    sys.exit(main())
