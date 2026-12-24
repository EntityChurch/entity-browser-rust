#!/usr/bin/env python3
"""members — the workspace's library members, DERIVED from `Cargo.toml` (AP77).

Every gate that must see each member (`make test`, `make lint`'s clippy, `package-export-lint`,
`fidelity-lint`, `lint-canaries`) reads this instead of keeping its own list. Six hand-kept lists
was the cost of a member until 12-08 (i), and `files-handler` was missing from two of them: its
tests never ran and clippy never read it.

`worker/` is left out: the Worker-arm binary, wasm-only, sharing no code with anything.

    python3 tools/members.py              # member directories, one per line
    python3 tools/members.py --packages   # their package names, space-separated (for the Makefile)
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


if __name__ == "__main__":
    if "--packages" in sys.argv:
        print(" ".join(package_name(d) for d in members()))
    else:
        print("\n".join(members()))
