#!/usr/bin/env python3
"""members — the workspace's library members, DERIVED from `Cargo.toml` (AP77).

Every gate that must see each member (`make test`, `make lint`'s clippy, `package-export-lint`,
`fidelity-lint`, `lint-canaries`) reads this instead of keeping its own list. Six hand-kept lists
was the cost of a member until 12-08 (i), and `files-handler` was missing from two of them: its
tests never ran and clippy never read it.

`worker/` is left out: the Worker-arm binary, wasm-only, sharing no code with anything.

    python3 tools/members.py              # every directory of code we OWN, one per line (for a scan)
    python3 tools/members.py --packages   # the workspace members' package names (for cargo -p)

⭐ **Owned is not hosted** (`B-345`, `DESIGN-2026-12-09-f`). Eleven of our packages moved whole to
core-rust's `bindings/sdk-conventions/` — ours, as `bindings/*` is, and no longer members here. A scan keyed to the
members alone went blind to them on the move and printed clean (foreign-cache-lint dropped two direct
fetches, vocab-lint a single-seat tag). So a SCAN reads [`owned`]: the members plus every crate under
`../entity-core-rust/bindings/sdk-conventions/`, derived by listing it. Cargo's package lists stay [`members`].
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
NOT_LIBRARIES = {"worker"}


def members():
    with open(os.path.join(ROOT, "Cargo.toml")) as f:
        text = f.read()
    m = re.search(r"^members\s*=\s*\[([^\]]*)\]", text, re.M)
    if not m:
        raise SystemExit("members: no `members = [...]` in Cargo.toml")
    dirs = re.findall(r'"([^"]+)"', m.group(1))
    return [d for d in dirs if d not in NOT_LIBRARIES]


def package_name(member):
    with open(os.path.join(ROOT, member, "Cargo.toml")) as f:
        m = re.search(r'^name\s*=\s*"([^"]+)"', f.read(), re.M)
    if not m:
        raise SystemExit(f"members: {member}/Cargo.toml names no package")
    return m.group(1)


# Ours, in core-rust's tree: the application SDK (`B-345`). Relative to this repo's root.
SDK_APP = os.path.join("..", "entity-core-rust", "bindings", "sdk-conventions")


def sdk_dirs():
    """Every crate under `../entity-core-rust/bindings/sdk-conventions/`, as a path from this repo's root. ⛔ Empty is a
    red, never a skip: a scan over nothing prints clean."""
    base = os.path.join(ROOT, SDK_APP)
    if not os.path.isdir(base):
        raise SystemExit(f"members: {SDK_APP} is not there — the application SDK moved; re-point SDK_APP")
    dirs = sorted(d for d in os.listdir(base) if os.path.isfile(os.path.join(base, d, "Cargo.toml")))
    if not dirs:
        raise SystemExit(f"members: {SDK_APP} holds no crate")
    return [os.path.join(SDK_APP, d) for d in dirs]


def owned():
    """Every directory of Rust code this repo owns: the library members and the application SDK."""
    return members() + sdk_dirs()


if __name__ == "__main__":
    if "--packages" in sys.argv:
        print(" ".join(package_name(d) for d in members()))
    else:
        print("\n".join(owned()))
