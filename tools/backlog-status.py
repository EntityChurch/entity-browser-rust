#!/usr/bin/env python3
"""How many `B-` rows are actually open — the second debt ledger.

`AUDIT-2026-11-27-d` measured the FIRST ledger (the 16 ratcheted baselines in
`tools/`) and found it flat. The charter's step 1 was to tighten the second one,
because `grep -c '^## B-'` against a case-insensitive closure grep produced
**88 closed**, and that count was wrong in the comfortable direction: it matched
the word `opened` in *"opened 2026-11-05"*, and prose words like `decided` and
`done` inside a heading that says the row is open.

**The row's heading IS its status line.** That is the convention this file
reads, and the only one the tree actually keeps:

    ## B-nnn · <what> — **CLOSED <date>**          closed
    ## B-nnn · <what> — **opened <date>, …**        open  (a CREATION marker)
    ## B-nnn · <what> — **sizes DONE …; clearing open**   partial

So: a closure token and no `open` ⇒ CLOSED · both ⇒ PARTIAL · neither ⇒ OPEN.
`opened <date>` is stripped before the test, which is the whole bug in the old
count.

`--check` fails on **one** class, and deliberately only one: a heading that
reads OPEN whose **last** `###` subsection reads closed. That is the shape the
handoff named (*"a row closed in its body still reads as open"*) — the one case
where the instrument and the ledger disagree about the same row. It is not a
severity judgement and it never asserts a row is finished: the fix is either to
put the remainder in the heading (`✅ BUILT …; <what is left> open`) or to close
the row. Starts at **zero** on purpose, so there is no baseline file to ratchet.

⛔ `AP83` — COUNTS and SHOWS must agree. Every bucket prints its ids, so any
number here can be checked against the list under it rather than believed.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

BACKLOG = Path(__file__).resolve().parent.parent / "docs" / "plans" / "BACKLOG.md"

ROW = re.compile(r"^## (B-\d+[a-z]?)\s*·?\s*(.*)$")
# A closure token. Upper-case only is deliberate: the tree writes a closure in
# caps (`CLOSED 2026-09-14`, `BOTH HALVES FIXED`) and writes prose in lower.
CLOSED = re.compile(
    r"\b(CLOSED|FIXED|DONE|BUILT|GATED|DECIDED|CANCELLED|CANCELED"
    r"|SUPERSEDED|RETIRED|LANDED|ANSWERED|SHIPPED|MERGED|DECLINED)\b"
)
CREATED = re.compile(r"opened\s+20\d\d-\d\d-\d\d", re.IGNORECASE)
OPEN_WORD = re.compile(r"\bopen\b", re.IGNORECASE)
# A quoted or code span names a thing (*"Open with"*, `open_request`); it never
# says what state the row is in, so it is dropped before the `open` test.
QUOTED = re.compile(
    r'"[^"\n]*"|“[^”\n]*”|`[^`\n]*`'
    r"|(?<![*\w])\*(?!\*)[^*\n]+?(?<!\*)\*(?![*\w])"  # an *italic* name, not **bold**
)
# What is still owed is written AFTER the status (`✅ BUILT …; <what> open`).
# An `open` before the first closure token is the row's title talking
# (*"every open window"*), never its state.
LEFT = re.compile(r"\b(open|owed)\b", re.IGNORECASE)
# `## B-75 (as filed, 2026-11-04)` is the row's original text, archived inside
# the row it belongs to — part of that row, never a row of its own.
AS_FILED = re.compile(r"^\(as filed\b", re.IGNORECASE)
DATE = re.compile(r"20\d\d-\d\d-\d\d")


class Row:
    def __init__(self, rid: str, head: str) -> None:
        self.id = rid
        self.head = head
        self.subs: list[str] = []
        self.body: list[str] = []

    @property
    def state(self) -> str:
        h = QUOTED.sub("", CREATED.sub("", self.head))
        token = CLOSED.search(h)
        tick = h.find("✅")
        starts = [i for i in (token.start() if token else -1, tick) if i >= 0]
        if not starts:
            return "OPEN"
        # `◐` is this file's mark for a row part-way through.
        if "◐" in h or LEFT.search(h[min(starts):]):
            return "PARTIAL"
        return "CLOSED"

    @property
    def severity(self) -> str:
        """The row's own stop markers, from the heading and the opening body."""
        text = self.head + "\n".join(self.body[:40])
        return "⛔⛔" if "⛔⛔" in text else ("⛔" if "⛔" in text else "—")

    @property
    def first_seen(self) -> str:
        m = re.search(r"opened\s+(20\d\d-\d\d-\d\d)", self.head, re.IGNORECASE)
        if m:
            return m.group(1)
        dates = DATE.findall("\n".join([self.head] + self.subs))
        return min(dates) if dates else "undated"

    @property
    def body_closed(self) -> bool:
        """Does the LAST subsection read closed? (Only meaningful when OPEN.)"""
        if not self.subs:
            return False
        last = self.subs[-1]
        return bool(CLOSED.search(last)) or "✅" in last


def parse(path: Path) -> list[Row]:
    rows: list[Row] = []
    cur: Row | None = None
    for line in path.read_text(encoding="utf-8").splitlines():
        m = ROW.match(line)
        if m and cur is not None and m.group(1) == cur.id and AS_FILED.match(m.group(2)):
            m = None
        if m:
            cur = Row(m.group(1), m.group(2))
            rows.append(cur)
        elif cur is not None:
            cur.body.append(line)
            if line.startswith("### "):
                cur.subs.append(line)
    return rows


def disagreements(rows: list[Row]) -> list[Row]:
    return [r for r in rows if r.state == "OPEN" and r.body_closed]


def report(rows: list[Row]) -> None:
    by_state: Counter[str] = Counter(r.state for r in rows)
    live = [r for r in rows if r.state in ("OPEN", "PARTIAL")]

    print(f"{BACKLOG.relative_to(BACKLOG.parent.parent.parent)}: {len(rows)} rows")
    for state in ("CLOSED", "PARTIAL", "OPEN"):
        print(f"  {state:<8} {by_state[state]:>4}")
    print(f"  {'NOT CLOSED':<8} {len(live):>4}   ← the number a scoping decision needs")

    print("\nseverity of the rows that are not closed (the row's own ⛔ markers):")
    by_sev: dict[str, list[str]] = defaultdict(list)
    for r in live:
        by_sev[r.severity].append(r.id)
    for sev in ("⛔⛔", "⛔", "—"):
        ids = by_sev[sev]
        print(f"  {sev:<4} {len(ids):>4}  {' '.join(ids)}")

    print("\nfirst seen (a row's `opened` date, else its earliest subsection date):")
    hist: dict[str, list[int]] = defaultdict(lambda: [0, 0])
    for r in rows:
        key = r.first_seen if r.first_seen == "undated" else r.first_seen[:7]
        hist[key][0] += 1
        if r.state in ("OPEN", "PARTIAL"):
            hist[key][1] += 1
    print(f"  {'month':<10} {'rows':>5} {'not closed':>11}")
    for key in sorted(hist):
        print(f"  {key:<10} {hist[key][0]:>5} {hist[key][1]:>11}")

    bad = disagreements(rows)
    print(f"\nheading reads OPEN, last subsection reads closed: {len(bad)}")
    for r in bad:
        print(f"  {r.id:<7} {r.subs[-1].strip()[:100]}")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--check",
        action="store_true",
        help="fail when a row's heading and its last subsection disagree",
    )
    args = ap.parse_args()

    if not BACKLOG.exists():
        print(f"backlog-status: {BACKLOG} not found", file=sys.stderr)
        return 2
    rows = parse(BACKLOG)
    if not rows:
        print("backlog-status: no `## B-` rows parsed — the heading convention moved", file=sys.stderr)
        return 2

    if not args.check:
        report(rows)
        return 0

    bad = disagreements(rows)
    if bad:
        print(
            "backlog-status: a row's heading reads OPEN while its last subsection reads closed.\n"
            "The heading is the row's status line, so put the remainder IN the heading\n"
            "(`✅ BUILT <date>; <what is left> open`) or close the row:",
            file=sys.stderr,
        )
        for r in bad:
            print(f"  {r.id}\n    heading: {r.head.strip()[:120]}\n    last:    {r.subs[-1].strip()[:120]}", file=sys.stderr)
        return 1
    print(f"backlog-status: ok — {len(rows)} rows, no heading/body disagreement")
    return 0


if __name__ == "__main__":
    sys.exit(main())
