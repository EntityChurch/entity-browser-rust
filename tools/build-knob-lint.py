#!/usr/bin/env python3
"""Every COMPILE-TIME knob is named in the guide that claims to list them.

A build-time knob decides what a deployment IS — which signaling node this wasm
rendezvouses through, whose site is the cold-boot home, which startup surface
opens — and it is baked into the binary, so a consumer cannot see it and a
running peer cannot be asked. The document is the only road.

⛔ **Earned 2026-11-27 (g).** `AGENTS.md` said *"Two, and they are the only ones:
`KB_DOCS_ROOT` … and `ENTITY_STARTUP_SURFACE`"* and `DEVELOPER-GUIDE.md`'s own
*Build-time knobs* section — the authority that sentence points at — listed the
same two plus two `KB_DOCS_*`. Derived from the source: **13**. The eight
missing ones included **all three** that configure the only infra the
browser-only deployment requires (`ENTITY_WEBRTC_NODE_PEER`,
`ENTITY_WEBRTC_NODE_ADDR`, `ENTITY_WEBRTC_ICE`) and the four that name a
deployment's home site (`ENTITY_HOME_*`). Found while grounding the deployment
ladder, not by reading the guide.

**The population is DERIVED, never kept here** (`AP77`), two ways, unioned:

- `build.rs`'s `cargo:rerun-if-env-changed=NAME` lines — the set the build
  itself declares it depends on;
- `option_env!("NAME")` anywhere under `src/` — the set the code reads back.

A name in either is a knob. ⛔ A name read by `option_env!` and **absent** from
`build.rs`'s rerun set is reported too, and it is worse than undocumented: it is
the *"a green build can be a cached build"* trap this repo already paid for on
`ENTITY_WEBRTC_NODE_*`, where changing the node silently reused the cached wasm
and failed later as *"nobody is at the rendezvous."*

    python3 tools/build-knob-lint.py            # report
    python3 tools/build-knob-lint.py --check     # in `make lint`
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD_RS = ROOT / "build.rs"
SRC = ROOT / "src"
GUIDE = ROOT / "docs" / "architecture" / "guides" / "DEVELOPER-GUIDE.md"
SECTION = "## Build-time knobs"

RERUN = re.compile(r"cargo:rerun-if-env-changed=([A-Z][A-Z0-9_]*)")
# ⛔ build.rs declares most of them through a loop, not a literal:
#     for var in ["A", "B"] { println!("cargo:rerun-if-env-changed={var}"); }
# The literal-only regex above reported seven knobs as untracked that are tracked —
# a false positive in the alarming direction, caught by reading build.rs rather than
# believing this tool's first run. Both forms count.
#
# ⚠ And the body is NOT `[^}]*`: it contains `{var}`, so a brace-excluding class stops
# at the interpolation's own `}` and the loop reads as empty. The body is the window
# after the opening brace.
RERUN_LOOP = re.compile(r"for\s+(\w+)\s+in\s+\[(?P<list>[^\]]*)\]\s*\{", re.S)
BODY_WINDOW = 400
LITERAL = re.compile(r'"([A-Z][A-Z0-9_]*)"')
OPTION_ENV = re.compile(r'option_env!\("([A-Z][A-Z0-9_]*)"\)')
# Cargo sets these itself; they are not a deployment's choice.
CARGO_OWNED = {"CARGO_MANIFEST_DIR", "OUT_DIR", "TARGET", "PROFILE", "CARGO_PKG_VERSION"}


def declared_in_build_rs() -> set[str]:
    text = BUILD_RS.read_text(encoding="utf-8")
    names = set(RERUN.findall(text))
    for m in RERUN_LOOP.finditer(text):
        loop_var = m.group(1)
        body = text[m.end(): m.end() + BODY_WINDOW]
        if f"rerun-if-env-changed={{{loop_var}}}" in body:
            names |= set(LITERAL.findall(m.group("list")))
    return names - CARGO_OWNED


def read_in_src() -> dict[str, str]:
    """knob -> first path that reads it."""
    found: dict[str, str] = {}
    for path in sorted(SRC.rglob("*.rs")):
        for name in OPTION_ENV.findall(path.read_text(encoding="utf-8")):
            found.setdefault(name, str(path.relative_to(ROOT)))
    return {k: v for k, v in found.items() if k not in CARGO_OWNED}


def guide_section() -> str | None:
    text = GUIDE.read_text(encoding="utf-8")
    start = text.find(SECTION)
    if start < 0:
        return None
    rest = text[start + len(SECTION):]
    end = rest.find("\n## ")
    return rest if end < 0 else rest[:end]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="exit non-zero on any finding")
    args = ap.parse_args()

    if not BUILD_RS.exists() or not SRC.is_dir():
        print("build-knob-lint: build.rs or src/ not found", file=sys.stderr)
        return 2

    declared = declared_in_build_rs()
    read_back = read_in_src()
    population = sorted(declared | set(read_back))
    if not population:
        print(
            "build-knob-lint: zero knobs derived — the spelling moved "
            "(`rerun-if-env-changed` / `option_env!`), and this gate has gone blind",
            file=sys.stderr,
        )
        return 2

    section = guide_section()
    if section is None:
        print(
            f"build-knob-lint: {GUIDE.relative_to(ROOT)} has no `{SECTION}` section — "
            "that section IS the enforcement point for every knob below",
            file=sys.stderr,
        )
        return 1

    undocumented = [k for k in population if k not in section]
    # Read by the code but not declared as a rebuild trigger: a stale value survives a rebuild.
    no_rerun = [k for k in sorted(read_back) if k not in declared]

    if not args.check:
        print(f"build-knob-lint: {len(population)} compile-time knob(s), derived")
        for k in population:
            where = read_back.get(k, "build.rs only")
            marks = []
            if k not in section:
                marks.append("UNDOCUMENTED")
            if k in read_back and k not in declared:
                marks.append("NO-RERUN")
            print(f"  {k:<28} {where:<34} {' '.join(marks)}")
        print(f"\ndocumented in {GUIDE.relative_to(ROOT)} `{SECTION}`: "
              f"{len(population) - len(undocumented)}/{len(population)}")

    rc = 0
    if undocumented:
        print(
            f"build-knob-lint: {len(undocumented)} compile-time knob(s) are not named in "
            f"{GUIDE.relative_to(ROOT)} `{SECTION}`.\n"
            "A baked knob is invisible to a consumer and cannot be asked of a running peer, "
            "so the document is the only road:",
            file=sys.stderr,
        )
        for k in undocumented:
            print(f"  {k}   (read by {read_back.get(k, 'build.rs only')})", file=sys.stderr)
        rc = 1
    if no_rerun:
        print(
            "build-knob-lint: read by `option_env!` with no `cargo:rerun-if-env-changed` in "
            "build.rs — changing the value silently reuses the cached build:",
            file=sys.stderr,
        )
        for k in no_rerun:
            print(f"  {k}   ({read_back[k]})", file=sys.stderr)
        rc = 1
    if rc == 0 and args.check:
        print(f"build-knob-lint: OK — {len(population)} knobs, every one documented and rerun-tracked")
    return rc


if __name__ == "__main__":
    sys.exit(main())
