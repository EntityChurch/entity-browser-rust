"""memory-index-check — `docs/agents/memory/INDEX.md`'s counts are the files' counts.

INDEX carries one row per area file with the number of entries in it, and a total. Both are hand-kept,
and both drifted: on 2026-11-24 (c) four cells lagged their files (one by the previous session's own
entry) and the total had sat unmoved through eight sessions before (b) re-added it. INDEX's own note
says *"the column is the checkable number"*; this checks it.

An entry is a top-level bullet whose title is bold: INDEX's own command,
`grep -cP '^- (?:[^*[:alnum:][:space:]]|\s)*\*\*'` (an emoji or two may come first). A bare `^- ` is NOT the
rule, though INDEX's 11-21 (e) note says it: it also counts the plain sub-bullets inside an entry, which is
how `peers-arms-and-storage` read 52 for 50. Checked, both ways:
- every `*.md` under the directory, **recursively**, but the root INDEX has a row, named by its path
  relative to the directory (`anti-patterns/x.md`), and every row names a file that exists (AP77: the
  population is the directory, not the table). Until 2026-11-25 this listed the directory flat, so a
  subdirectory — the AP catalog's planned home — would have been invisible and printed OK;
- each row's count equals its file's;
- the total (`**N entries**, the sum of the column`) equals the column.

    python3 tools/memory-index-check.py
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
MEMORY = os.path.join(ROOT, "docs", "agents", "memory")
INDEX = os.path.join(MEMORY, "INDEX.md")
ENTRY = re.compile(r"^- (?:[^*\w\s]|\s)*\*\*")
ROW = re.compile(r"^\| \[`([A-Za-z0-9_./-]+\.md)`\]\([^)]*\) \|[^|]*\| (\d+) \|", re.M)
TOTAL = re.compile(r"\*\*(\d+) entries\*\*, the sum of the column")


def entries(path):
    with open(path, encoding="utf-8") as f:
        return sum(1 for line in f if ENTRY.match(line))


def main():
    with open(INDEX, encoding="utf-8") as f:
        text = f.read()
    rows = {name: int(n) for name, n in ROW.findall(text)}
    files = {
        os.path.relpath(os.path.join(d, n), MEMORY).replace(os.sep, "/")
        for d, _dirs, names in os.walk(MEMORY)
        for n in names
        if n.endswith(".md")
    } - {"INDEX.md"}
    problems = []
    for name in sorted(files - rows.keys()):
        problems.append(f"{name}: no row in INDEX.md")
    for name in sorted(rows.keys() - files):
        problems.append(f"{name}: a row in INDEX.md, and no such file")
    for name in sorted(rows.keys() & files):
        have = entries(os.path.join(MEMORY, name))
        if have != rows[name]:
            problems.append(f"{name}: INDEX.md says {rows[name]}, the file has {have} bold-titled entries")
    column = sum(rows.values())
    totals = TOTAL.findall(text)
    if not totals:
        problems.append("INDEX.md: no '**N entries**, the sum of the column' line")
    elif int(totals[0]) != column:
        problems.append(f"INDEX.md: the total says {totals[0]}, the column sums to {column}")
    if problems:
        print("memory-index-check: FAIL")
        for p in problems:
            print(f"  {p}")
        print("  ⇒ correct the cell to the file, then re-add the total from the column.")
        return 1
    print(f"memory-index-check: OK — {len(rows)} areas, {column} entries, every cell is its file's count")
    return 0


if __name__ == "__main__":
    sys.exit(main())
