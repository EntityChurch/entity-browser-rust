"""handoff-ruled-order-lint — the newest handoff opens with the operator's ruled order (AP101).

On 12-12 (d) an audit found that a ruled item had left every *next* list by omission, and proposed one
rule: every handoff opens with the ruled order, each item marked. The rule was written down and not
enforced, and the twelve handoffs after it carried no ruled order at all. Three sessions then went to a
shell refactor while the release plan's rows sat untouched (12-14 (e)).

So, over the NEWEST `docs/status/HANDOFF-YYYY-MM-DD-<letter>-*.md` only (older ones are snapshots and
never change):

1. its first `## ` section is titled with *ruled order*;
2. that section has a table with at least one row;
3. every row carries a state: `done` · `in progress` · `not started` · `blocked on` · `parked by the
   operator`. A row with none of them is an item nobody has said anything about.

What it cannot see: a ruled item missing from the table. Only the operator's sentence puts one there
or takes one off (AP99), and no lint can read that.

    python3 tools/handoff-ruled-order-lint.py
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
STATUS = os.path.join(ROOT, "docs", "status")
NAME = re.compile(r"^HANDOFF-(\d{4}-\d{2}-\d{2})-([a-z]+)-.*\.md$")
STATES = ("done", "in progress", "not started", "blocked on", "parked by the operator")


def newest():
    found = []
    for f in os.listdir(STATUS):
        m = NAME.match(f)
        if m:
            found.append(((m.group(1), len(m.group(2)), m.group(2)), f))
    return max(found)[1] if found else None


def section(text):
    """The first `## ` section: (title, body lines), or None."""
    lines = text.splitlines()
    starts = [i for i, l in enumerate(lines) if l.startswith("## ")]
    if not starts:
        return None
    first = starts[0]
    end = starts[1] if len(starts) > 1 else len(lines)
    return lines[first][3:], lines[first + 1 : end]


def problems(name, text):
    out = []
    sec = section(text)
    if sec is None or "ruled order" not in sec[0].lower():
        got = sec[0] if sec else "no `## ` section"
        return [f"{name}: the first `## ` section must be the ruled order (AP101); it is: {got}"]
    rows = [l for l in sec[1] if l.lstrip().startswith("|")]
    body = [r for r in rows[2:] if not re.fullmatch(r"\s*\|[\s|:-]*\|?\s*", r)]
    if not body:
        out.append(f"{name}: the ruled-order section has no table rows")
    for r in body:
        if not any(s in r.lower() for s in STATES):
            out.append(f"{name}: a ruled-order row carries no state ({' · '.join(STATES)}): {r.strip()[:120]}")
    return out


def main():
    name = newest()
    if name is None:
        print("handoff-ruled-order-lint: no HANDOFF-* in docs/status", file=sys.stderr)
        return 1
    with open(os.path.join(STATUS, name), encoding="utf-8") as fh:
        found = problems(name, fh.read())
    for p in found:
        print(f"handoff-ruled-order-lint: {p}", file=sys.stderr)
    if not found:
        print(f"handoff-ruled-order-lint: OK ({name})")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
