#!/usr/bin/env python3
"""substrate-claim-lint — **D28's enforcement point: an absence claim about the substrate is a
MEASUREMENT, and it has to carry the thing it was measured with.**

⛔ **The failure this exists for, twice.** `AUDIT-2026-11-10-e`: two summaries said *"there is no
sync"* while `revision:pull` shipped, was in arch's catalog, and was in our own `B-103`.
`AUDIT-2026-11-27-b`: four documents said no standing-follow exists while
`bindings/sdk/src/follow.rs` — 1,402 lines, `FollowMode::Continuation`, a standing continuation that
survives restart — passed **10/10** on the ref we pin, and while this repo already consumed its
payload mode for chat. The root cause both times is the same and it is not laziness: the inventory
ladder has **four rungs** (an extension op · an SDK wrapper · the SDK needs enhancing · genuinely
missing), and a search that answers rung 1 *no* reads as rung 4 *yes* unless somebody says where
they looked.

**So the rule is about EVIDENCE, not about the words.** A claim that the substrate lacks something
must name, in the same paragraph, either

1. **a path into the substrate** — `core/…`, `extensions/…`, `bindings/…` with a file or `src/`
   component, or any `file:line` — i.e. *the place I looked*; or
2. **a live probe** — `operations()`, `discover_handler_bindings_async`, `composition::supports`; or
3. **a command and its result** — a `grep`/`ls`/`cargo test` with its output quoted.

⛔ **A withdrawn arch proposal is NOT evidence, and that exact substitution is what cost 11-27.**
`DESIGN-2026-11-26-g` F1 Q1 argued *"no standing-follow operation exists — arch withdrew both
candidates."* Both halves true; the conclusion a category error. **A proposal is about what may be
MINTED; a composition needs nothing minted.** This lint cannot read that reasoning, so it asks for
the file instead — the one artefact that would have settled it.

⚠ **What it deliberately does NOT do.** It does not judge whether the claim is right; it is not a
grep for the word *no*; and it does not read `docs/status/` (handoffs are frank notes to the next
session, not load-bearing claims). **It reads the documents that DRIVE WORK** — `DESIGN-*`,
`REVIEW-*`, `AUDIT-*` under `docs/plans/`, and routing packets, because a packet's claim is read by
another seat who cannot re-derive it.

**Baseline-ratcheted** (`substrate-claim-baseline.txt`), which may only SHRINK: a new uncited claim
fails, and a fixed one fails until the baseline is lowered in the same commit.

    python3 tools/substrate-claim-lint.py             # `make lint`
    python3 tools/substrate-claim-lint.py --list      # every claim, cited or not, with its verdict
    python3 tools/substrate-claim-lint.py --update-baseline
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "tools" / "substrate-claim-baseline.txt"

# The documents that drive work, plus packets another seat reads.
SCAN_GLOBS = [
    "docs/plans/DESIGN-*.md",
    "docs/plans/REVIEW-*.md",
    "docs/plans/AUDIT-*.md",
    "docs/outbox/ROUTING-*.md",
]

# A strong absence phrasing. Deliberately narrow: "X is missing" in a table cell or a hedged
# "probably not there" is not what bit us — a flat declarative is.
CLAIM = re.compile(
    r"\bno\s+(?:\w+[\s-]+){0,3}(?:operation|op|verb|road|follow|composition|mechanism|handler|primitive)\b[^.]{0,80}\bexists?\b"
    r"|\bthere\s+is\s+no\b"
    r"|\bwe\s+have\s+no\b"
    r"|\bdoes\s+not\s+exist\b"
    r"|\bis\s+not\s+built\b"
    r"|\bno\s+such\b",
    re.I,
)

# …and it has to be ABOUT the substrate. A claim about our own DOM is not this lint's business.
SUBSTRATE = re.compile(
    r"kernel|extension|\bSDK\b|core-rust|entity_sdk|entity-sdk|system/|revision:|bindings/|local/files|\boperation\b",
    re.I,
)

# The three admissible forms of evidence.
EVIDENCE = re.compile(
    r"(?:core|extensions|bindings)/[\w./-]*(?:\.rs|src/)"     # a path into the substrate
    r"|[\w./-]+\.(?:rs|go|py|toml):\d+"                        # a file:line anywhere
    r"|operations\(\)"                                         # the live roster
    r"|discover_handler_bindings_async"
    r"|composition::supports"
    r"|\bgrep\b[^\n]{0,80}(?:→|->|⇒|\bhits?\b|\b0\b)"           # a command with its result
    r"|cargo test[^\n]{0,60}(?:→|->|⇒|passed|\d+\s*/\s*\d+)"
    r"|\bls\b\s+[\w./-]*(?:core|extensions|bindings)/",
    re.I,
)

# ⛔ Evidence that is NOT evidence, and naming it is half the rule (AUDIT-2026-11-27-b A4 H2).
# ⚠ NARROW ON PURPOSE. The first draft matched any mention of "proposal" and then told my own
# audit that D28's ratification terms were "citing a proposal" — a gate that mis-diagnoses teaches
# the reader to skip its output. This only fires on an explicit WITHDRAWAL being offered as the
# evidence, which is the 11-26 (g) substitution exactly.
NON_EVIDENCE = re.compile(r"\bwithdrew\b|\bwithdrawn\b", re.I)


def key_of(path, line):
    """The ledger key. ⛔ **Strip AFTER truncating, not before.** Truncating at 70 can leave a
    trailing space; the baseline reader `.strip()`s each line, so such a key never equalled itself
    and the same entry was reported BOTH new and stale on the first run. A ledger whose keys are
    not stable is a ledger that always fails."""
    return f"{path}:{line[:70].strip()}"


def paragraphs(text):
    """(start_line, [lines]) per blank-line-separated block, 1-indexed."""
    out, cur, start = [], [], 1
    for i, line in enumerate(text.split("\n"), 1):
        if line.strip():
            if not cur:
                start = i
            cur.append(line)
        elif cur:
            out.append((start, cur))
            cur = []
    if cur:
        out.append((start, cur))
    return out


def main() -> int:
    args = sys.argv[1:]
    findings, cited = [], 0

    for glob in SCAN_GLOBS:
        for f in sorted(ROOT.glob(glob)):
            text = f.read_text(errors="replace")
            for start, block in paragraphs(text):
                joined = "\n".join(block)
                for off, line in enumerate(block):
                    if not (CLAIM.search(line) and SUBSTRATE.search(line)):
                        continue
                    has = bool(EVIDENCE.search(joined))
                    if has:
                        cited += 1
                        if "--list" in args:
                            print(f"  ok  {f.relative_to(ROOT)}:{start + off}  {line.strip()[:90]}")
                        continue
                    why = "no citation in this paragraph"
                    if NON_EVIDENCE.search(joined):
                        why = "cites a PROPOSAL, not the substrate — a proposal is about what may be MINTED"
                    findings.append((str(f.relative_to(ROOT)), start + off, line.strip(), why))

    keys = {key_of(p, ln) for p, _, ln, _ in findings}
    baseline = set()
    if BASELINE.exists():
        baseline = {
            x.strip() for x in BASELINE.read_text().split("\n") if x.strip() and not x.startswith("#")
        }

    if "--update-baseline" in args:
        BASELINE.write_text(
            "# substrate-claim-lint baseline — absence claims about the substrate with no citation.\n"
            "# D28. MAY ONLY SHRINK: cite where you looked, then drop the line in the same commit.\n"
            + "".join(f"{k}\n" for k in sorted(keys))
        )
        print(f"substrate-claim-lint: baseline rewritten, {len(keys)} entries")
        return 0

    if "--list" in args:
        for p, ln, line, why in sorted(findings):
            mark = " " if key_of(p, line) in baseline else "+"
            print(f"{mark} FAIL {p}:{ln}  {line[:90]}\n         ↳ {why}")

    new = sorted(k for k in keys - baseline)
    gone = sorted(baseline - keys)
    if new:
        print(f"substrate-claim-lint: FAIL — {len(new)} uncited substrate absence claim(s) (D28):")
        for p, ln, line, why in sorted(findings):
            if key_of(p, line) in set(new):
                print(f"  + {p}:{ln}\n      {line[:100]}\n      ↳ {why}")
        print("  Cite the path you looked at under core/, extensions/ or bindings/, a file:line,")
        print("  a live `operations()` probe, or the command and its result. An absence claim")
        print("  nobody can re-derive is an opinion (D28).")
    if gone:
        print(f"substrate-claim-lint: FAIL — {len(gone)} baseline entr(ies) are stale: lower the baseline.")
        for k in gone:
            print(f"  - {k}")
    if new or gone:
        return 1
    print(f"substrate-claim-lint: OK — {cited} cited claim(s), {len(keys)} baselined, none new")
    return 0


if __name__ == "__main__":
    sys.exit(main())
