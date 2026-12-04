#!/usr/bin/env python3
"""`B-94` — the two async prefix reads stay told apart.

`B-93`(2) split `Peers::tree_listing_async` because it was **one name over two
different questions**: recursive-full-paths-with-a-required-hash on the Direct
arm, immediate-children-minus-the-hashless-ones on the Worker arm. The split is
only worth anything while it holds, and nothing in the compiler holds it —
both methods type-check at every call site.

**`tree_scan_async` has exactly ONE licensed caller.** It is the raw asymmetric
read; its one legitimate use is `revision_probe::heads_by_list`, whose whole
value is that the two arms *disagree* there. Every other caller is a product
path reading one question on one arm and another on the other. This is a
whitelist, and the point is that it stays true as the surface grows rather than
being re-surveyed.

A second check, retired at PROTOCOL_VERSION=19 (`B-93`(1)), made every
`tree_children_async` caller either branch on `directories_visible` or be
declared flat: until then the Worker arm could not see a directory-shaped
child. It can now, and the flag is gone, so there is nothing left to branch on.

⛔ **ABSENCE IS A FAILURE, NOT A PASS (AP77).** No definition means the method
was renamed and this gate went blind — which prints byte-identically to a clean
run. So a method with no definition, or a licensed caller that no longer calls
it, is a FAIL naming the file.

**Honest limit:** this is a grep over source text. It cannot see a call made
through a trait object, a re-export, or a helper that wraps the method.
"""
import re
import sys
from pathlib import Path

SRC = Path("src")

# The method, with the file that DEFINES it (excluded from the caller scan, and
# asserted to exist — a definition that moved makes this gate blind).
DEFINER = Path("src/adapters/entity/peers.rs")

SCAN = "tree_scan_async"

# ⛔ The one licensed caller of the raw asymmetric read, with its reason.
SCAN_LICENSED = {
    "src/probes/revision_probe.rs": (
        "heads_by_list — the reading whose whole value is that the two arms "
        "DISAGREE, which is the K-20/B-93 evidence. Switching it to the "
        "children read would make both arms answer 0 and delete the evidence."
    ),
}

def callers(method: str) -> dict[str, int]:
    """file -> number of call sites, excluding the definer."""
    out: dict[str, int] = {}
    pattern = re.compile(rf"\.{re.escape(method)}\s*\(")
    for path in sorted(SRC.rglob("*.rs")):
        if path == DEFINER:
            continue
        n = len(pattern.findall(path.read_text()))
        if n:
            out[str(path)] = n
    return out


def main() -> int:
    problems: list[str] = []

    if not DEFINER.exists():
        print(f"listing-arm-check: FAIL — {DEFINER} is gone; move this gate with it")
        return 1
    definer_text = DEFINER.read_text()
    for method in (SCAN,):
        if f"pub fn {method}" not in definer_text:
            problems.append(
                f"  NO DEFINITION  {DEFINER}\n"
                f"    `pub fn {method}` is not there. If it was renamed, rename it here in\n"
                f"    the SAME commit: a gate that cannot find its subject reports nothing,\n"
                f"    not clean (AP77), and the arm asymmetry goes back to being invisible."
            )

    # ---- the raw asymmetric read --------------------------------------------
    scan = callers(SCAN)
    for path, n in sorted(scan.items()):
        if path not in SCAN_LICENSED:
            problems.append(
                f"  UNLICENSED  {path}  ({n} call site(s) of `{SCAN}`)\n"
                f"    ⛔ This read answers a DIFFERENT QUESTION on each arm: a recursive\n"
                f"    full-path scan on Direct, immediate-children-minus-hashless on Worker.\n"
                f"    Use `tree_children_async` instead. If this call site genuinely needs to see the\n"
                f"    two arms disagree, add it to SCAN_LICENSED with the reason."
            )
    for path in sorted(SCAN_LICENSED):
        if path not in scan:
            problems.append(
                f"  STALE LICENCE  {path}\n"
                f"    Declared as the one licensed `{SCAN}` caller and no longer calls it.\n"
                f"    If the probe's comparison was dropped, drop the licence — and note\n"
                f"    that `{SCAN}` may now have no caller at all and should be deleted."
            )

    if problems:
        print("listing-arm-check: FAIL")
        print("\n".join(problems))
        return 1

    print(f"listing-arm-check: OK — `{SCAN}` has {len(scan)} licensed caller(s).")
    print(
        "  NOTE: a grep over source text. It cannot see a call through a trait "
        "object or a wrapper."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
