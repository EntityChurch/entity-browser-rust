#!/usr/bin/env python3
"""Derive the substrate's parts list from core-rust's source — never from a catalog.

    tools/derive-substrate-ops.py [--core ../entity-core-rust] [--check]

Prints (or checks) `docs/architecture/specs/attachments/substrate-census.md`:
the core crates, every extension's handler operations, and every SDK module with
its line count and its per-arm availability.

⛔ WHY THIS EXISTS, and why a hand-written table is not an option (`AP77`).
`AUDIT-2026-11-10-f` §2 found that the corpus's own hand-maintained operation
inventory (`SDK-EXTENSION-OPERATIONS` §14) drifted in BOTH directions — it listed
operations that did not exist and marked shipping ones as unbuilt. We routed that
as `A-136` with a ten-line loop attached. ⛔ **And the loop we attached was itself
wrong twice**, which is the reason this is a parser and not a grep:

  1. `grep -A 14` from the `impl` header missed `fn operations` bodies that sit
     past a long doc comment — `network`'s and `role`'s both do. Two rows read
     "no operations" and were sent to arch as their defect before being retracted
     the same day. ⇒ **brace-match the body; never use a fixed window.**
  2. The loop collected quoted string literals only, so `role`'s ops — which are
     `OP_*` constants — were invisible. ⇒ **resolve `OP_*` to its value.**
  4. (2026-12-15) `host/filesystem`'s body is `OPERATIONS`, a `const …: &[&str]`
     slice, and the row read *"0, no `fn operations`"* for a handler serving six.
     ⇒ **resolve a slice constant to its elements, and report any other bare
     constant UNRESOLVED** — a body that names something unread is never empty.

⛔⛔ THE THIRD DEFECT, found by `AUDIT-2026-11-27-d` and the reason to read this
comment before "simplifying" this script: a handler's file contains TWO string
lists and a grep cannot tell them apart.

  - `fn operations()` — the operations this handler OFFERS. The dispatch surface.
  - `internal_scope()` — the operations this handler is AUTHORIZED TO CALL. A grant.

`extensions/content` offers `get` and `ingest`; its `"try"` is an `internal_scope`
entry (the capability content needs to call substitute's miss hook). The 11-10
sweep reported `content: get · ingest · try` and `local-files` with seven ops
instead of five for exactly this reason. **This script reads `fn operations` and
nothing else. Do not widen it.**

Exit codes: 0 ok (or `--check` agreed) · 1 the committed census disagrees · 2 bad usage.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent
OUT = REPO / "docs/architecture/specs/attachments/substrate-census.md"

# A `fn operations` body, brace-matched. Lesson 1 above.
FN_OPERATIONS = re.compile(r"fn\s+operations\s*\(")
# `const OP_FOO: &str = "foo";` — including `&'static str`. Lesson 2 above.
OP_CONST = re.compile(
    r"(?:const|static)\s+(OP_[A-Z0-9_]+)\s*:\s*&(?:'static\s+)?str\s*=\s*\"([^\"]+)\""
)
OP_REF = re.compile(r"\bOP_[A-Z0-9_]+")
# `const OPERATIONS: &[&str] = &["read", …];` — a slice the body returns whole. Lesson 4 above.
SLICE_CONST = re.compile(
    r"(?:const|static)\s+([A-Z][A-Z0-9_]*)\s*:\s*&(?:'static\s+)?\[\s*&(?:'static\s+)?str\s*\]\s*=\s*&\[([^\]]*)\]"
)
# Any other SCREAMING_CASE name in a body: something the body reads that this script did not.
BARE_CONST = re.compile(r"\b[A-Z][A-Z0-9_]{2,}\b")
# Operation names: lowercase, with `-`/`_`/`.`. A `/` would be a path, not an op.
OP_LITERAL = re.compile(r"\"([a-z][a-z0-9._-]*)\"")

WASM_ONLY = 'cfg(target_arch = "wasm32")'
NATIVE_ONLY = 'cfg(not(target_arch = "wasm32"))'


def brace_body(src: str, start: int) -> str:
    """Return the `{...}` block that starts at or after `start`, brace-matched."""
    open_at = src.find("{", start)
    if open_at < 0:
        return ""
    depth = 0
    for i in range(open_at, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return src[open_at : i + 1]
    return src[open_at:]


def extension_ops(ext_dir: pathlib.Path) -> list[str]:
    files = sorted(ext_dir.rglob("*.rs"))
    sources = {}
    for f in files:
        try:
            sources[f] = f.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue

    # `OP_*` constants are often declared in lib.rs and used in handler.rs, so
    # collect them across the whole crate before resolving.
    consts: dict[str, str] = {}
    for src in sources.values():
        for m in OP_CONST.finditer(src):
            consts[m.group(1)] = m.group(2)

    slices: dict[str, str] = {}
    for src in sources.values():
        for m in SLICE_CONST.finditer(src):
            slices[m.group(1)] = m.group(2)

    ops: set[str] = set()
    for src in sources.values():
        for m in FN_OPERATIONS.finditer(src):
            body = re.sub(r"//[^\n]*", "", brace_body(src, m.end()))
            # A slice constant the body returns is read as its elements, then as a body.
            for name in BARE_CONST.findall(body):
                if name in slices:
                    body += slices[name]
            ops.update(OP_LITERAL.findall(body))
            for ref in OP_REF.findall(body):
                # An unresolved constant is reported as such rather than dropped:
                # a silent omission is what defect 2 was.
                ops.add(consts.get(ref, f"{ref}(UNRESOLVED)"))
            for name in BARE_CONST.findall(body):
                if name not in slices and not name.startswith("OP_"):
                    ops.add(f"{name}(UNRESOLVED)")
    return sorted(ops)


def sdk_modules(core: pathlib.Path) -> list[tuple[str, int, str]]:
    out = []
    for f in sorted((core / "bindings/sdk/src").glob("*.rs")):
        if f.name == "lib.rs":
            continue
        src = f.read_text(encoding="utf-8", errors="replace")
        # `splitlines()`, not `count("\n") + 1`: the second counts a phantom final
        # line for any file ending in a newline and so disagrees with `wc -l` by
        # one per file — 20 off across the SDK, in a number this repo quotes.
        lines = len(src.splitlines())
        # Availability: a module with a native-only gate and no wasm-only gate is
        # a native-only surface; paired gates mean both arms with different
        # `Send` bounds. ⚠ This is a HINT, not a contract — `follow.rs` has a 9:3
        # ratio from its native-only TESTS while `pub fn follow` is paired. Read
        # the signature, never the ratio (`AUDIT-2026-11-27-d` §FA0.4).
        n_native = src.count(NATIVE_ONLY)
        n_wasm = src.count(WASM_ONLY)
        if n_native and not n_wasm:
            arm = "native-gated (check the signature)"
        elif n_wasm and not n_native:
            arm = "wasm-gated (check the signature)"
        elif n_native and n_wasm:
            arm = "both (paired gates)"
        else:
            arm = "both (ungated)"
        out.append((f.stem, lines, arm))
    return out


def render(core: pathlib.Path, core_ref: str) -> str:
    L: list[str] = []
    L.append("# Substrate census — DERIVED, do not edit by hand")
    L.append("")
    L.append(
        "Generated by `tools/derive-substrate-ops.py` from "
        f"`{core.name}` @ `{core_ref}`. The attachment "
        "`REFERENCE-SUBSTRATE-COMPOSITIONS.md` §4 cites."
    )
    L.append("")
    L.append(
        "⛔ **`fn operations()` only** — an operation a handler OFFERS. A handler's "
        "`internal_scope()` lists operations it is AUTHORIZED TO CALL, which is a "
        "grant and not a surface; conflating them is what made three rows of the "
        "2026-11-10 census wrong. See the script's header."
    )
    L.append("")

    crates = sorted(p.name for p in (core / "core").iterdir() if p.is_dir())
    L.append(f"## Core crates — {len(crates)}")
    L.append("")
    L.append("`" + " · ".join(crates) + "`")
    L.append("")

    exts = sorted(p for p in (core / "extensions").iterdir() if p.is_dir())
    rows = [(e.name, extension_ops(e)) for e in exts]
    total_ops = sum(len(ops) for _, ops in rows)
    no_handler = [n for n, ops in rows if not ops]
    L.append(f"## Extensions — {len(rows)}, offering {total_ops} operations")
    L.append("")
    L.append("| extension | n | operations |")
    L.append("|---|---|---|")
    for name, ops in sorted(rows, key=lambda r: (-len(r[1]), r[0])):
        shown = " · ".join(ops) if ops else "— no `fn operations` (library or spec-only)"
        L.append(f"| `{name}` | {len(ops)} | {shown} |")
    L.append("")
    L.append(
        f"**{len(no_handler)} ship no handler:** "
        + ", ".join(f"`{n}`" for n in no_handler)
        + "."
    )
    L.append("")

    mods = sdk_modules(core)
    L.append(
        f"## SDK modules — {len(mods)}, {sum(m[1] for m in mods)} lines "
        "(excluding `lib.rs`)"
    )
    L.append("")
    L.append("| module | lines | arms |")
    L.append("|---|---|---|")
    for name, lines, arm in sorted(mods, key=lambda m: -m[1]):
        L.append(f"| `{name}` | {lines} | {arm} |")
    L.append("")
    L.append(
        "⛔ **`arms` is a hint from `cfg` counts, not a contract.** Read the "
        "function signature. `follow.rs`'s native:wasm gate ratio comes from its "
        "tests while `pub fn follow` is paired on both arms — a session already "
        "misread that once."
    )
    L.append("")
    L.append(
        "⚠ **What this census cannot tell you: what is INSTALLED on a deployment.** "
        "That is the live peer's `operations()` alone — "
        "`composition::supports` over `Peers::discover_handler_bindings_async`. "
        "A census over the source is silent, not wrong, about a running peer."
    )
    return "\n".join(L) + "\n"


def core_ref(core: pathlib.Path) -> str:
    head = core / ".git/HEAD"
    try:
        ref = head.read_text().strip()
    except OSError:
        # A `CORE_RUST_REF` build mounts a `git archive` export with no `.git`;
        # the Makefile carries its commit in `ENTITY_CORE_PIN`, as `build-stamp.sh`
        # reads it. Without this, `make lint CORE_RUST_REF=…` stamped `unknown`
        # and this check was red on every pinned run, whatever the source said.
        pin = os.environ.get("ENTITY_CORE_PIN", "").strip()
        return pin[:7] if pin else "unknown"
    if ref.startswith("ref: "):
        name = ref[5:]
        try:
            return (core / ".git" / name).read_text().strip()[:7]
        except OSError:
            packed = core / ".git/packed-refs"
            try:
                for line in packed.read_text().splitlines():
                    if line.endswith(" " + name):
                        return line.split()[0][:7]
            except OSError:
                pass
            return "unknown"
    return ref[:7]


def _unstamped(text: str) -> str:
    return re.sub(r"Generated by `tools/derive-substrate-ops\.py` from `[^`]*` @ `[^`]*`", "Generated by …", text)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--core", default="../entity-core-rust")
    ap.add_argument(
        "--check",
        action="store_true",
        help="exit 1 if the committed census disagrees with the source",
    )
    args = ap.parse_args()

    core = pathlib.Path(args.core)
    if not core.is_absolute():
        core = (REPO / core).resolve()
    if not (core / "extensions").is_dir():
        print(f"derive-substrate-ops: no extensions/ under {core}", file=sys.stderr)
        return 2

    text = render(core, core_ref(core))

    if not args.check:
        OUT.parent.mkdir(parents=True, exist_ok=True)
        OUT.write_text(text)
        print(f"derive-substrate-ops: wrote {OUT.relative_to(REPO)}")
        return 0

    if not OUT.exists():
        print(
            f"derive-substrate-ops: {OUT.relative_to(REPO)} is missing — run "
            "`tools/derive-substrate-ops.py` and commit it",
            file=sys.stderr,
        )
        return 1
    # ⛔ The STAMP is not the census (2026-12-14 (c)): comparing it made every core-rust commit red here
    # — twice in one session, with no operation changed — and a red that fires on every pair move is
    # one a session learns to rerun without reading. The trigger is an OPERATION moving; a write
    # still records the commit it read.
    if _unstamped(OUT.read_text()) != _unstamped(text):
        print(
            f"derive-substrate-ops: {OUT.relative_to(REPO)} disagrees with "
            f"{core.name} @ {core_ref(core)}.\n"
            "The kernel moved under the census. Re-run "
            "`tools/derive-substrate-ops.py`, read the diff — a new operation is "
            "the trigger to ask whether we hand-rolled it last month — and commit.",
            file=sys.stderr,
        )
        return 1
    print("derive-substrate-ops: census agrees with the source")
    return 0


if __name__ == "__main__":
    sys.exit(main())
