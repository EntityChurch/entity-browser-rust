#!/usr/bin/env python3
"""C15 — the share mount is spelled once, across the one boundary no compiler
crosses.

`host/filesystem/shared/` (was `local/files/shared/`, `B-377`) is the subtree the desktop backend mounts for the files a
peer may list and pull. `B-89` found it in **three** places; this gate compares
**two**, and which two is the whole design:

  1. `src/domain/files/local_files.rs`   `pub const SHARE_PREFIX` — the browser's one
     spelling, which the browse surface walks.
  2. `backend/src/lib.rs` `pub const SHARE_PREFIX`   — ⭐ **the authoritative
     one.** It is the path the backend actually mounts; both app-side comments
     said they *"mirror"* it. ⚠ **The reason the two never meet was corrected
     2026-11-26 (`DESIGN-2026-11-26-i`): it is not the workspace `exclude`.**
     B moved out of `src-tauri` into `backend/`, which IS a workspace member —
     and the gate is still needed, because the two are different crates and
     **neither depends on the other**, so nothing ever puts them in one
     compilation. The boundary is the dependency graph, not the member list.

⭐ **The third was not gated — it was MERGED, which outranks checking it.**
`manager_grant.rs`'s grant scope (the capability that *authorizes* the read, so
a mount that moved without it leaves the backend serving a subtree nobody is
granted) restated the literal in a different module of the SAME crate. It now
derives from `crate::SHARE_PREFIX`, where the compiler is the gate. A check
between two expressions that could have been one is a worse answer than one
expression; this file exists only for the pair that genuinely cannot import each
other.

**The failure mode is silent and remote.** Move the backend's mount and the
browser walks a prefix that no longer exists: no compile error, no test, and the
symptom is an empty folder listing on a paired phone with every gate green.

⛔ **ABSENCE IS A FAILURE, NOT A PASS (AP77).** A check keyed on an identifier
goes blind the day the identifier moves, and prints byte-identically to a clean
run. So zero matches in any site is a FAIL naming the file, and so is more than
one — an ambiguous site cannot be compared, and picking the first would be a
guess reported as a measurement. The derived site has the same rule in mirror:
its derivation must be FOUND, and a literal must NOT be.

**This is a spelling check and nothing more.** It cannot prove the backend
mounts what it says, only that the two declarations have not drifted apart.
That is the honest limit of comparing literals across a crate boundary, and it
is strictly more than the comments it replaces.
"""
import re
import sys
from pathlib import Path

# (path, human label, regex with one capture group for the literal)
#
# Each pattern is anchored on the DECLARATION, not on the value: a check that
# grepped for `"local/files/shared/"` would pass on a file that had deleted the
# const and kept a comment mentioning it.
SITES = [
    (
        Path("src/domain/files/local_files.rs"),
        "the browser's one spelling",
        re.compile(r'pub const SHARE_PREFIX:\s*&str\s*=\s*"([^"]*)"\s*;'),
        lambda v: v,
    ),
    (
        Path("backend/src/lib.rs"),
        "the backend's mount (AUTHORITATIVE)",
        re.compile(r'^pub const SHARE_PREFIX:\s*&str\s*=\s*"([^"]*)"\s*;', re.M),
        lambda v: v,
    ),
]

# ⛔ AND THE THIRD SITE, WHICH IS CHECKED BY *NOT* BEING HERE.
#
# `manager_grant.rs`'s grant scope must derive from the mount rather than
# restate it — same crate, so the compiler can enforce it and a text comparison
# would be the weaker instrument. This asserts the derivation is still in place:
# if someone re-spells the literal there, the gate that was replaced by a
# compiler goes back to being needed, and silence is the wrong answer.
DERIVED = (
    Path("backend/src/manager_grant.rs"),
    "the grant that authorizes the read",
    re.compile(r'scoped\(&format!\("\{\}\*",\s*crate::SHARE_PREFIX\)\)'),
    re.compile(r'scoped\("local/files/[^"]*"\)'),
)


def main() -> int:
    found: list[tuple[str, str, str]] = []  # (label, path, normalized literal)
    problems: list[str] = []

    for path, label, pattern, normalize in SITES:
        if not path.exists():
            problems.append(
                f"  MISSING FILE  {path}\n"
                f"    {label}. If this file moved, move this gate in the same commit —"
                f" a check that cannot find its subject reports nothing, not clean."
            )
            continue
        hits = pattern.findall(path.read_text())
        if len(hits) == 0:
            problems.append(
                f"  NO DECLARATION  {path}\n"
                f"    {label}: the pattern {pattern.pattern!r} matched nothing.\n"
                f"    Renaming or moving the declaration makes this gate BLIND, and a"
                f" blind run looks exactly like a passing one (AP77). Re-point it."
            )
            continue
        if len(hits) > 1:
            problems.append(
                f"  AMBIGUOUS  {path}\n"
                f"    {label}: {len(hits)} declarations matched ({hits}).\n"
                f"    Comparing the first would be a guess reported as a measurement."
            )
            continue
        found.append((label, str(path), normalize(hits[0])))

    # The derived site: present as a derivation, absent as a literal.
    d_path, d_label, d_derived, d_literal = DERIVED
    if not d_path.exists():
        problems.append(
            f"  MISSING FILE  {d_path}\n    {d_label}. Move this gate with it."
        )
    else:
        text = d_path.read_text()
        if not d_derived.search(text):
            problems.append(
                f"  NOT DERIVED  {d_path}\n"
                f"    {d_label}: expected the grant's subtree to be built from\n"
                f"    `crate::SHARE_PREFIX`, and it is not. Same crate as the mount, so\n"
                f"    the compiler can hold these together and should — a restated\n"
                f"    literal puts a third spelling back in play."
            )
        if d_literal.search(text):
            problems.append(
                f"  RESTATED LITERAL  {d_path}\n"
                f"    {d_label}: a hardcoded `local/files/...` scope is back. Derive it\n"
                f"    from `crate::SHARE_PREFIX` instead."
            )

    if problems:
        print("share-prefix-check: FAIL — cannot compare the declarations")
        print("\n".join(problems))
        return 1

    values = {v for _, _, v in found}
    if len(values) != 1:
        print("share-prefix-check: FAIL — the share mount is spelled more than one way")
        for label, path, value in found:
            print(f"  {value!r:32}  {path}  ({label})")
        print(
            "\n  The backend's own const is AUTHORITATIVE — it is the path that is\n"
            "  really mounted. If it moved, move the browser's to match. Nothing compiles\n"
            "  these\n"
            "  together (two crates, neither depending on the other), so the symptom is\n"
            "  an empty folder listing on a paired device, with every gate green."
        )
        return 1

    value = values.pop()
    print(
        f"share-prefix-check: OK — {len(found)} cross-crate declarations both say "
        f"{value!r}, and the grant scope derives from the mount"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
