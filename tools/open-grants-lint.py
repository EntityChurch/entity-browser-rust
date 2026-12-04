#!/usr/bin/env python3
"""No `debug_open_grants: true` outside test code (`B-163`).

WHY THIS EXISTS. `debug_open_grants` hands EVERY connecting peer
`handlers:* resources:/*/* ops:*`, write included, and skips policy lookup.
Core `I-1` (`a46471c`) removed it from `PeerManager`, and our docs then said the
browser arms enforce. Two places we build a peer ourselves kept it anyway and
nobody noticed for months (REVIEW-2026-11-18-c R1, R2):

  * `Peers::build_idb_ctx` — every created this-tab saved peer;
  * `bindings/wasm-worker-host` — every `?worker=1` peer, three configs.

A rule kept by memory failed twice, so it is kept by this instead. A literal
`debug_open_grants: true` is refused anywhere outside a `#[cfg(test)]` item or a
`tests/` directory. The desktop backend's env-driven opt-in (`open_grants`, not a
literal) is the one deliberate operator road and is not matched.

The worker host lives in core-rust's tree (`bindings/*` is ours). If that tree
cannot be read, this FAILS: could-not-look is not nothing-to-see.
"""
import os
import re
import sys

ROOTS = [
    ("src", True),
    ("src-tauri/src", True),
    ("backend/src", True),
    ("../entity-core-rust/bindings/wasm-worker-host/src", True),
]
LITERAL = re.compile(r"debug_open_grants\s*:\s*true\b")
CFG_TEST = re.compile(r"#\[cfg\((test|all\(test\b|any\(test\b)")


def strip(line):
    """Drop string literals and `//` comments so their braces are not counted."""
    line = re.sub(r'"(\\.|[^"\\])*"', '""', line)
    line = re.sub(r"'(\\.|[^'\\])'", "''", line)
    return line.split("//", 1)[0]


def offences(path):
    out = []
    depth = 0
    pending = False  # saw #[cfg(test)], waiting for its item's `{`
    test_floor = None  # depth at which the current test item opened
    with open(path, encoding="utf-8") as f:
        for n, raw in enumerate(f, 1):
            code = strip(raw)
            if CFG_TEST.search(raw):
                pending = True
            if LITERAL.search(code) and test_floor is None and not pending:
                out.append((n, raw.rstrip()))
            for ch in code:
                if ch == "{":
                    if pending and test_floor is None:
                        test_floor = depth
                        pending = False
                    depth += 1
                elif ch == "}":
                    depth -= 1
                    if test_floor is not None and depth == test_floor:
                        test_floor = None
            # `#[cfg(test)] use …;` / `mod x;` — an item with no body.
            if pending and test_floor is None and code.rstrip().endswith(";"):
                pending = False
    return out


def self_check():
    """The gate must fire on the shape it exists for, and not on a test body."""
    import tempfile

    bad = "fn f() {\n    let c = PeerConfig {\n        debug_open_grants: true,\n    };\n}\n"
    good = (
        "#[cfg(test)]\nmod tests {\n    fn f() {\n"
        "        let c = PeerConfig { debug_open_grants: true, ..Default::default() };\n"
        "    }\n}\n"
    )
    after = good + "fn g() { let c = PeerConfig { debug_open_grants: true }; }\n"
    rows = [(bad, 1), (good, 0), (after, 1)]
    for body, want in rows:
        with tempfile.NamedTemporaryFile("w", suffix=".rs", delete=False) as t:
            t.write(body)
        got = len(offences(t.name))
        os.unlink(t.name)
        if got != want:
            print(f"!! open-grants-lint: self-check expected {want} offence(s), got {got}")
            return False
    return True


def main():
    print(">> open-grants-lint: no `debug_open_grants: true` outside test code (B-163)")
    if not self_check():
        return 1
    fail = 0
    for root, required in ROOTS:
        if not os.path.isdir(root):
            if required:
                print(f"   ❌ cannot read {root} — could not look is not clean")
                fail = 1
            continue
        for dirpath, dirnames, files in os.walk(root):
            dirnames[:] = [d for d in dirnames if d not in ("target", "tests")]
            for name in files:
                if not name.endswith(".rs"):
                    continue
                p = os.path.join(dirpath, name)
                for n, line in offences(p):
                    print(f"   ❌ {p}:{n}: {line.strip()}")
                    fail = 1
    if fail:
        print("   A peer that must be reached is given a GRANT, never an open door.")
        return 1
    print("   ✅ every production peer enforces")
    return 0


if __name__ == "__main__":
    sys.exit(main())
