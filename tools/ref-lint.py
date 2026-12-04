#!/usr/bin/env python3
"""ref-lint — every id and anchor this repo cites resolves to what defines it (docs restructure, S0).

`AUDIT-2026-11-25-a` F3: nothing resolved `X.md#anchor`, `memory/<area>`, `AP<n>`, `D<n>` or `B-<n>`, and the
docs restructure moves exactly what defines them — closed BACKLOG rows to `docs/archive/` (S2), the AP catalog
out of the charter (S3), GOTCHAS into memory (S4). A reference whose definition moved out of view reads exactly
like a live one. This is the instrument that has to exist before any of those moves.

**The definitions are DERIVED** (AP77), from wherever they may live, so a move between those homes changes
nothing and a move out of them is a red at every reference:
- an **AP** is `**AP<n> — …` (a bullet's bold title) in the charter or anywhere under `docs/agents/memory/`;
- a **D** is `**D<n> — …` at a line's start in the charter, `METHODOLOGY.md`, or memory;
- a **B** row is `## B-<n> …` in `docs/plans/BACKLOG.md` or anywhere under `docs/archive/`;
- a **`memory/<area>`** is a file or directory under `docs/agents/memory/`;
- a **`X.md#anchor`** names a Markdown file (relative to the citing file, then the repo root, then a basename
  unique in the tree) and one of its headings, slugged as a forge renders it.

What is read: every text file git sees (`.md .rs .py .sh .toml .html .js`, the `Makefile`), never an ignored
one. Ids never renumber, so a reference in a dated handoff must resolve too. `X.md#anchor` is read in `.md`
files only: in code, a `page.md#section` is test data.

`tools/ref-lint-allow.txt` is `ref  # why` for a reference that resolves nowhere ON PURPOSE: another seat's AP,
a candidate discipline, a placeholder. An entry that resolves, or is no longer cited, fails too.

    python3 tools/ref-lint.py            # check
    python3 tools/ref-lint.py --report   # every unresolved reference with its line, exit 0
"""
import collections
import os
import re
import subprocess
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
ALLOW = os.path.join(ROOT, "tools", "ref-lint-allow.txt")
CHARTER = "docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md"
MEMORY = "docs/agents/memory"
BACKLOG = "docs/plans/BACKLOG.md"
ARCHIVE = "docs/archive"
EXT = (".md", ".rs", ".py", ".sh", ".toml", ".html", ".js")
SELF = {"tools/ref-lint.py", "tools/ref-lint-allow.txt", "tools/lint-canaries.py"}

AP_DEF = re.compile(r"\*\*AP(\d+) —")
D_DEF = re.compile(r"^\*\*D(\d+) —", re.M)
B_DEF = re.compile(r"^## B-(\d+)\b", re.M)
AP_REF = re.compile(r"(?<![\w-])AP(\d+)\b")
D_REF = re.compile(r"(?<![\w-])D(\d+)\b")
B_REF = re.compile(r"(?<![\w-])B-(\d+)\b")
ANCHOR_REF = re.compile(r"([A-Za-z0-9_./-]*[A-Za-z0-9_-]+\.md)#([A-Za-z0-9_-]+)")
# `memory/<area>` as a name: in backticks or a link target, never a flag (`--memory-swap`) or a prose fragment.
MEM_REF = re.compile(r"(?<=[`(\[])memory/([a-z0-9][a-z0-9-]*[a-z0-9])(?=[`)\]#])")
HEADING = re.compile(r"^#{1,6}\s+(.*?)\s*#*\s*$")


def tree():
    """The working tree as git sees it — tracked and untracked, never ignored — so a build output under an
    ignored directory (`.preview/`, `.apps-slim-rc/`) is not read as this repo's prose."""
    out = subprocess.run(["git", "ls-files", "-co", "--exclude-standard"], cwd=ROOT, capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(f"ref-lint: `git ls-files` failed — could not look, not clean: {out.stderr.strip()}")
    for rel in sorted(set(out.stdout.splitlines())):
        if (rel.endswith(EXT) or os.path.basename(rel) == "Makefile") and os.path.isfile(os.path.join(ROOT, rel)):
            yield os.path.normpath(rel)


def read(rel):
    try:
        with open(os.path.join(ROOT, rel), encoding="utf-8") as fh:
            return fh.read()
    except (OSError, UnicodeDecodeError):
        return ""


_TREE = None


def files_list():
    global _TREE
    if _TREE is None:
        _TREE = list(tree())
    return _TREE


def under(top):
    return [p for p in files_list() if p.startswith(top.rstrip("/") + "/") and p.endswith(".md")]


def definitions():
    ap, d, b = set(), set(), set()
    for rel in [CHARTER] + under(MEMORY):
        ap.update(map(int, AP_DEF.findall(read(rel))))
    for rel in [CHARTER, "METHODOLOGY.md"] + under(MEMORY):
        d.update(map(int, D_DEF.findall(read(rel))))
    for rel in [BACKLOG] + under(ARCHIVE):
        b.update(map(int, B_DEF.findall(read(rel))))
    return ap, d, b


def slug(heading):
    """A forge's anchor for a heading: lower-cased, punctuation but `-`/`_` dropped, spaces to `-`."""
    h = re.sub(r"[`*_~]", lambda m: "_" if m.group(0) == "_" else "", heading.strip().lower())
    h = re.sub(r"[^\w\- ]", "", h)
    return h.replace(" ", "-")


ANCHORS = {}


def anchors_of(rel):
    if rel not in ANCHORS:
        seen, out = collections.Counter(), set()
        for line in read(rel).splitlines():
            m = HEADING.match(line)
            if m:
                s = slug(m.group(1))
                out.add(s if not seen[s] else f"{s}-{seen[s]}")
                seen[s] += 1
        ANCHORS[rel] = out
    return ANCHORS[rel]


def resolve_md(citing, path, by_name):
    for cand in (os.path.normpath(os.path.join(os.path.dirname(citing), path)), os.path.normpath(path)):
        if os.path.isfile(os.path.join(ROOT, cand)):
            return cand
    hits = by_name.get(os.path.basename(path), [])
    return hits[0] if len(hits) == 1 else None


def load_allow():
    out = {}
    try:
        for raw in open(ALLOW, encoding="utf-8"):
            if raw.strip() and not raw.lstrip().startswith("#"):
                # `ref  # why` — split at whitespace-then-`#`, since an anchor ref carries a `#` of its own.
                m = re.match(r"^(\S+)(?:\s+#\s*(.*))?$", raw.strip())
                if m:
                    out[m.group(1)] = (m.group(2) or "").strip()
    except OSError:
        pass
    return out


def main(argv):
    ap, d, b = definitions()
    if not (ap and d and b):
        print(f"ref-lint: a definition home is empty (AP {len(ap)}, D {len(d)}, B {len(b)}) — it moved, and every "
              f"reference would read as dead")
        return 1
    files = files_list()
    by_name = collections.defaultdict(list)
    for rel in files:
        if rel.endswith(".md"):
            by_name[os.path.basename(rel)].append(rel)
    memory = {os.path.splitext(p)[0] for p in os.listdir(os.path.join(ROOT, MEMORY))}
    dead = collections.defaultdict(list)  # ref -> ["path:line"]
    cited = set()
    n = 0
    for rel in files:
        if rel in SELF:
            continue
        text = read(rel)
        for line_no, line in enumerate(text.splitlines(), 1):
            hits = [(f"AP{m.group(1)}", int(m.group(1)) in ap) for m in AP_REF.finditer(line)]
            hits += [(f"D{m.group(1)}", int(m.group(1)) in d) for m in D_REF.finditer(line)]
            hits += [(f"B-{m.group(1)}", int(m.group(1)) in b) for m in B_REF.finditer(line)]
            hits += [(f"memory/{m.group(1)}", m.group(1) in memory) for m in MEM_REF.finditer(line)]
            if rel.endswith(".md"):
                for m in ANCHOR_REF.finditer(line):
                    target = resolve_md(rel, m.group(1), by_name)
                    ref = f"{os.path.basename(m.group(1))}#{m.group(2)}"
                    hits.append((ref, target is not None and m.group(2) in anchors_of(target)))
            for ref, ok in hits:
                n += 1
                cited.add(ref)
                if not ok:
                    dead[ref].append(f"{rel}:{line_no}")
    if "--report" in argv:
        for ref in sorted(dead):
            print(f"{ref}  ({len(dead[ref])})  {', '.join(dead[ref][:3])}")
        print(f"ref-lint: {n} references, {len(dead)} distinct unresolved")
        return 0
    allow = load_allow()
    bad = []
    for ref in sorted(set(dead) - set(allow)):
        bad.append(f"{dead[ref][0]}: `{ref}` resolves to nothing" + (f" (+{len(dead[ref]) - 1} more)" if len(dead[ref]) > 1 else ""))
    for ref, why in sorted(allow.items()):
        if not why:
            bad.append(f"allow-list: `{ref}` carries no reason")
        elif ref not in cited:
            bad.append(f"allow-list: `{ref}` is no longer cited — delete the entry")
        elif ref not in dead:
            bad.append(f"allow-list: `{ref}` resolves now — delete the entry")
    if bad:
        print("ref-lint: a reference resolves to nothing\n  " + "\n  ".join(bad))
        return 1
    print(f"ref-lint: ok — {n} references (AP {len(ap)} · D {len(d)} · B {len(b)} defined), {len(allow)} allowed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
