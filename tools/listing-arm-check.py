#!/usr/bin/env python3
"""`B-94` — the two async prefix reads stay told apart.

`B-93`(2) split `Peers::tree_listing_async` because it was **one name over two
different questions**: recursive-full-paths-with-a-required-hash on the Direct
arm, immediate-children-minus-the-hashless-ones on the Worker arm. The split is
only worth anything while it holds, and nothing in the compiler holds it —
both methods type-check at every call site.

Two checks, and they are deliberately different kinds:

  1. **`tree_scan_async` has exactly ONE licensed caller.** It is the raw
     asymmetric read; its one legitimate use is `revision_probe::heads_by_list`,
     whose whole value is that the two arms *disagree* there. Every other
     caller is a product path reading one question on one arm and another on the
     other. This is a whitelist, and the point is that it stays true as the
     surface grows rather than being re-surveyed.

  2. **Every `tree_children_async` caller is accounted for** — either it
     branches on `ChildListing::directories_visible` (via `.all()`, which
     returns `None` on a blind arm) or it is declared flat here. ⚠ The converse
     is half the rule, as with `D27`: a flat prefix read without the branch is
     **correct** and must not be flagged. So this gate does not decide
     flatness — it only insists the claim is written down.

⭐ **Flatness itself is checked WHERE THE ANSWER LIVES, and not here.**
`app_paths::tests::the_flat_prefixes_are_flat_and_the_windows_prefix_is_not`
builds each real child path with its real helper, strips the real prefix and
asks whether a `/` survives — a derivation from the functions, with `windows/`
as an expected-deeper control. A prefix's shape is a property of `app_paths`,
never of the call site that reads it, and this file would have been the wrong
instrument for it. **What is left here is only the call-site bookkeeping no
compiler can do.**

⛔ **ABSENCE IS A FAILURE, NOT A PASS (AP77).** Zero matches for either method
means the methods were renamed and this gate went blind — which prints
byte-identically to a clean run. So a method with no definition, or a declared
caller that no longer calls it, is a FAIL naming the file.

**Honest limit:** this is a grep over source text. It cannot see a call made
through a trait object, a re-export, or a helper that wraps either method, and
it does not prove a withholding branch is *correct* — only that one is present.
"""
import re
import sys
from pathlib import Path

SRC = Path("src")

# The two methods, each with the file that DEFINES it (excluded from the caller
# scan, and asserted to exist — a definition that moved makes this gate blind).
DEFINER = Path("src/adapters/entity/peers.rs")

SCAN = "tree_scan_async"
CHILDREN = "tree_children_async"

# ⛔ The one licensed caller of the raw asymmetric read, with its reason.
SCAN_LICENSED = {
    "src/probes/revision_probe.rs": (
        "heads_by_list — the reading whose whole value is that the two arms "
        "DISAGREE, which is the K-20/B-93 evidence. Switching it to the "
        "children read would make both arms answer 0 and delete the evidence."
    ),
}

# Callers of the children read that deliberately do NOT branch, because their
# prefix is flat. The prefix helper is named so the claim is auditable, and
# flatness is checked in `app_paths`' own test, not here.
CHILDREN_FLAT = {
    "src/shell/windowing/roster.rs": "app_paths::roster_prefix",
    "src/adapters/storage/peer_supersession.rs": "app_paths::peer_supersessions_prefix",
    "src/domain/content_site/origins.rs": "app_paths::site_origins_prefix",
    # The probe reads several prefixes on purpose and RECORDS `directories_visible`
    # rather than branching on it — that recording IS the B-93 gate.
    "src/probes/revision_probe.rs": "(the B-93 gate reading — records the flag, by design)",
}

# What counts as "this file withholds on a blind arm".
WITHHOLDS = re.compile(r"directories_visible|\.all\(\)")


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
    for method in (SCAN, CHILDREN):
        if f"pub fn {method}" not in definer_text:
            problems.append(
                f"  NO DEFINITION  {DEFINER}\n"
                f"    `pub fn {method}` is not there. If it was renamed, rename it here in\n"
                f"    the SAME commit: a gate that cannot find its subject reports nothing,\n"
                f"    not clean (AP77), and the arm asymmetry goes back to being invisible."
            )

    # ---- 1. the raw asymmetric read ---------------------------------------
    scan = callers(SCAN)
    for path, n in sorted(scan.items()):
        if path not in SCAN_LICENSED:
            problems.append(
                f"  UNLICENSED  {path}  ({n} call site(s) of `{SCAN}`)\n"
                f"    ⛔ This read answers a DIFFERENT QUESTION on each arm: a recursive\n"
                f"    full-path scan on Direct, immediate-children-minus-hashless on Worker.\n"
                f"    Use `{CHILDREN}` instead. If this call site genuinely needs to see the\n"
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

    # ---- 2. the specified read, accounted for per caller -------------------
    kids = callers(CHILDREN)
    if not kids:
        problems.append(
            f"  NO CALLERS  `{CHILDREN}` is called nowhere under {SRC}/.\n"
            f"    Either every listing moved off it, or the method was renamed and this\n"
            f"    gate is blind. Both need a decision; neither is a pass."
        )
    for path, n in sorted(kids.items()):
        branches = bool(WITHHOLDS.search(Path(path).read_text()))
        declared = path in CHILDREN_FLAT
        if not branches and not declared:
            problems.append(
                f"  UNACCOUNTED  {path}  ({n} call site(s) of `{CHILDREN}`)\n"
                f"    It neither branches on `directories_visible` nor is declared flat.\n"
                f"    ⚠ Both are legitimate answers — the converse is half the rule, and a\n"
                f"    flat prefix read without the branch is CORRECT. But one of them has to\n"
                f"    be written down: ask whether this prefix's immediate children are\n"
                f"    PREFIXES. If they are, the Worker arm returns 0 silently (B-93). If\n"
                f"    they are not, add the file here with its `app_paths` prefix helper and\n"
                f"    assert the shape in that module's own test."
            )

    for path in sorted(CHILDREN_FLAT):
        if path not in kids:
            problems.append(
                f"  STALE FLAT CLAIM  {path}\n"
                f"    Declared as a flat-prefix `{CHILDREN}` caller and no longer calls it.\n"
                f"    Drop the row, so the next unaccounted caller is not hidden by it."
            )

    if problems:
        print("listing-arm-check: FAIL")
        print("\n".join(problems))
        return 1

    branching = sorted(p for p in kids if p not in CHILDREN_FLAT)
    print(
        f"listing-arm-check: OK — `{SCAN}` has {len(scan)} licensed caller(s); "
        f"`{CHILDREN}` has {sum(kids.values())} call site(s) in {len(kids)} file(s), "
        f"{len(branching)} branching on directories_visible, "
        f"{len(CHILDREN_FLAT)} declared flat."
    )
    print(
        "  NOTE: a grep over source text. It cannot see a call through a trait "
        "object or a wrapper, and a present withholding branch is not a correct "
        "one. Flatness itself is asserted in app_paths' own test."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
