#!/usr/bin/env python3
"""package-export-lint — **the floor that a move out of the app library loses.**

⛔ **The hole this exists for.** `src/lib.rs` declares the five parts as `mod`, not
`pub mod`, and says why in its own header: *"Dead-code analysis in a lib roots at what
the lib exports, so `pub mod domain;` here would stop rustc reporting any unused `pub`
item under it, and the wasm32 floor below would go quiet."* That floor is
`#![cfg_attr(target_arch = "wasm32", deny(dead_code, unused_imports))]`, and it is real:
`AUDIT-2026-11-25-e` found **245 `dead_code` allows, 85 of which did nothing on any
build**, because an allow over a reachable item is a no-op and nobody could tell.

**An item that moves into a member package stops being covered by it.** `pub` in a lib
crate means *somebody outside might call this*, so rustc never calls it dead — and
`worker/`, `files-handler/` and `backend/` each took that cost silently. 2026-11-27's
`dispatch/` split (`DESIGN-2026-11-27-a` §5) is the first one to say so, and this is what
replaces it: an exported item **no consumer names** is reported here, since rustc will
not.

⭐ **What it measures is NOT what rustc measures, and the difference is the point.**
rustc asks *is this reachable from an export*; this asks *does any consumer name it*.
A `pub` item nothing outside its own file names is either dead or should not be `pub`.
Both are findings.

**Lexed, not grepped** (`tools/rustlex.py`'s rule, applied here): comments and string
literals are blanked before a name is looked for, so a doc comment that mentions an item
does not keep it alive. A gate a doc reference can satisfy is a gate that reports clean
while switched off.

⚠ **One known false-positive class, and it is why this is ratcheted rather than strict:**
a type used only in RETURN position is never named by its consumer (`pub fn load() ->
Vec<LoadedBackendPeer>` + `for p in load() { p.name }`). A `fn` or a `const` has no such
escape — to call it you must name it — so those findings are the actionable ones.

**Baseline-ratcheted**, the `tools/ui-lint-baseline.txt` shape: `package-export-baseline.txt`
is every unnamed export as of the day this landed, and it may only SHRINK. A new one
fails; a fixed one fails until the baseline is lowered in the same commit, because a
stale entry is how a ledger starts lying.

    python3 tools/package-export-lint.py             # `make lint`
    python3 tools/package-export-lint.py --list      # every unnamed export, with its line
    python3 tools/package-export-lint.py --update-baseline
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "tools" / "package-export-baseline.txt"

# ⛔ LIBRARY packages whose API another crate here consumes. `worker/` is deliberately
# absent: it is a binary that shares no code with anything (its manifest says so), so
# every `pub` in it is internal and the question this asks is not about it.
PACKAGES = ["dispatch", "files-handler", "backend", "convention", "files-host", "exchange-host"]

# Every tree that could name an export. ⛔ `src-tauri` is workspace-excluded and is STILL
# a consumer — the exclusion is a cargo fact, not a dependency fact (11-26 (i) corrected
# `share-prefix-check`'s stated reason for exactly this confusion).
CONSUMER_DIRS = ["src", "tests", "tools", "worker", "files-handler", "backend", "dispatch", "convention", "files-host", "exchange-host", "src-tauri"]

# ⛔ **Bare `pub` ONLY.** A `pub(crate)` item is still inside one crate's dead-code
# analysis, so rustc reports it and this must not: a gate that re-reports what the
# compiler already says trains people to read its output as noise.
DECL = re.compile(
    r"^\s*pub\s+"
    r"(?:async\s+|unsafe\s+|extern\s+\"[^\"]*\"\s+|const\s+(?=fn))*"
    r"(fn|struct|enum|trait|type|const|static|mod)\s+"
    r"([A-Za-z_][A-Za-z0-9_]*)"
)


SCAN = re.compile(
    r'//[^\n]*'                     # line comment (/// and //! included)
    r'|/\*(?:[^*]|\*(?!/))*\*/'      # block comment (non-nested is enough here)
    r'|r(#*)"(?:.|\n)*?"\1'          # raw string
    r'|"(?:\\.|[^"\\\n])*"'          # string
    r"|'(?:\\.|[^\\'])'",            # char
    re.S,
)


MOD = re.compile(r"^\s*(pub(?:\s*\(\s*[a-z]+\s*\))?|)\s*mod\s+[A-Za-z_][A-Za-z0-9_]*")


def blank_lexical(text: str) -> str:
    """Comments and string/char literals blanked; line structure kept.

    ⭐ One scanner regex, not a character loop — the loop was 2m30s over this tree,
    which is most of a `make lint`. Line structure is preserved because a finding
    cites a line number.
    """
    return SCAN.sub(lambda m: "".join(c if c == "\n" else " " for c in m.group(0)), text)


def rust_files(d: Path):
    """Every `.rs` under `d`, minus build output.

    ⛔ **The exclusion is RELATIVE to the repo root, and the first draft was not.** Testing
    `"target" not in p.parts` against the ABSOLUTE path excluded every file when the repo was
    itself inside a `target/` directory — which is exactly where `tools/lint-canaries.py` copies
    the tree to falsify a lint. So the lint saw **zero source files** there, reported its whole
    baseline as stale, and the canary harness is what said so: *"unplanted, it is already red in
    the copy, so no canary can be read."* A lint that finds nothing prints like a lint that is
    clean. Caught on the day it was written, by the gate that exists for it.
    """
    return sorted(p for p in d.rglob("*.rs") if "target" not in p.relative_to(ROOT).parts)


def main() -> int:
    args = sys.argv[1:]
    lexed: dict[Path, str] = {}
    for d in CONSUMER_DIRS:
        for f in rust_files(ROOT / d):
            try:
                lexed[f] = blank_lexical(f.read_text())
            except OSError:
                pass

    # ⭐ One pass per file into a set of identifiers, then every lookup is O(1).
    # A regex per name per file was 500 files x 600 names of scanning and did not
    # finish — a gate nobody can afford to run is a gate nobody runs.
    ident = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
    names_in = {f: set(ident.findall(t)) for f, t in lexed.items()}

    findings = []
    for pkg in PACKAGES:
        src = ROOT / pkg / "src"
        if not src.is_dir():
            continue
        for f in rust_files(src):
            body = lexed.get(f, "")
            # ⛔ **Module visibility is tracked, because an item inside a
            # `pub(crate) mod` is NOT exported** and reporting it as one would make
            # this gate lie in the direction that is hardest to notice: a finding
            # that cannot be acted on teaches the reader to skip the output. The
            # stack carries, per enclosing `mod`, whether it was bare `pub`.
            # The stack carries, per enclosing `mod`, the brace depth it opened at and
            # whether every `mod` above it was bare `pub`. ⛔ The depth is what makes it
            # work: popping on any `}` pops out of a STRUCT body and reports the rest of
            # a private module as exported — which is how the first draft of this lint
            # reported 14 items inside two `pub(crate) mod`s.
            stack = []  # (depth_opened_at, exported)
            depth = 0
            for lineno, line in enumerate(body.split("\n"), 1):
                exported = stack[-1][1] if stack else True
                mm = MOD.match(line)
                if mm and "{" in line:
                    stack.append((depth, exported and mm.group(1) == "pub"))
                elif m := DECL.match(line):
                    kind, name = m.group(1), m.group(2)
                    if kind != "mod" and not name.startswith("_") and exported:
                        if not any(other != f and name in seen for other, seen in names_in.items()):
                            findings.append((f"{f.relative_to(ROOT)}", lineno, kind, name))
                depth += line.count("{") - line.count("}")
                while stack and depth <= stack[-1][0]:
                    stack.pop()

    keys = {f"{path}:{kind} {name}" for path, _, kind, name in findings}
    baseline = set()
    if BASELINE.exists():
        baseline = {
            ln.strip() for ln in BASELINE.read_text().split("\n") if ln.strip() and not ln.startswith("#")
        }

    if "--update-baseline" in args:
        BASELINE.write_text(
            "# package-export-lint — exports no consumer names. MAY ONLY SHRINK.\n"
            "# Each line is a `pub` item in a member package that nothing outside its own file\n"
            "# names. rustc cannot report these (see the tool's header); this ledger does.\n"
            + "".join(f"{k}\n" for k in sorted(keys))
        )
        print(f"package-export-lint: baseline rewritten, {len(keys)} entries")
        return 0

    if "--list" in args:
        for path, lineno, kind, name in sorted(findings):
            mark = " " if f"{path}:{kind} {name}" in baseline else "+"
            print(f"{mark} {path}:{lineno}  pub {kind} {name}")

    new = sorted(keys - baseline)
    gone = sorted(baseline - keys)
    if new:
        print(f"package-export-lint: FAIL — {len(new)} export(s) no consumer names:")
        for k in new:
            print(f"  + {k}")
        print("  Either a consumer should name it, or it should not be `pub`.")
        print("  rustc will NOT tell you: `pub` in a lib crate is never dead.")
    if gone:
        print(f"package-export-lint: FAIL — {len(gone)} baseline entr(ies) are stale: lower the baseline.")
        for k in gone:
            print(f"  - {k}")
        print("  `python3 tools/package-export-lint.py --update-baseline`, in the same commit as the fix.")
    if new or gone:
        return 1
    print(f"package-export-lint: OK — {len(keys)} known unnamed export(s), none new")
    return 0


if __name__ == "__main__":
    sys.exit(main())
