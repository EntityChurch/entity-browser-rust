#!/usr/bin/env python3
"""peers-port-ratchet — domain code takes the port, not the page's façade (`B-345`, `B-341`).

The placement rule (`REFERENCE-SUBSTRATE-COMPOSITIONS` §9.1 item 13): host-neutral convention code belongs in the
SDK's convention tier (core-rust `bindings/sdk-conventions/`); the app keeps what touches the DOM or the browser,
its own composition, and its product choices. What keeps most of `src/domain` from being host-neutral is not the
browser — it is `adapters::entity::peers::Peers`, the page's composition façade, named where the port
(`entity_sdk_port::port::HostPeer`) would do (`ANALYSIS-2026-12-09-g` §2). The migration is parked as scheduled work;
this ratchet makes the debt one that only shrinks while it waits:

  * a file under `src/domain/` that does not name `Peers` today may not start;
  * a file's count may not rise;
  * a count that falls is ratcheted down in the same commit (`--update-baseline`), or the gate is red — a baseline
    that outlives its debt silently re-admits it.

Counted: the token `Peers` in production code (a `//` comment cut; a file stops at its `#[cfg(test)] mod tests`).
Per FILE, by name: a count would pass a swap. New domain code takes `&dyn HostPeer`.
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
BASELINE = os.path.join(ROOT, "tools", "peers-port-baseline.txt")
TOKEN = re.compile(r"\bPeers\b")


def count(path):
    lines = open(path, encoding="utf-8").read().split("\n")
    n = 0
    for i, line in enumerate(lines):
        if line.strip() == "#[cfg(test)]" and i + 1 < len(lines) and lines[i + 1].startswith("mod tests"):
            break
        n += len(TOKEN.findall(line.split("//")[0]))
    return n


def measure():
    out = {}
    for base, _, files in os.walk(os.path.join(ROOT, "src", "domain")):
        for f in files:
            if f.endswith(".rs"):
                p = os.path.join(base, f)
                n = count(p)
                if n:
                    out[os.path.relpath(p, ROOT)] = n
    if not out:
        sys.exit("peers-port-ratchet: no file names `Peers` — the façade moved or the scan is blind; re-point it")
    return out


def load():
    base = {}
    for line in open(BASELINE, encoding="utf-8"):
        line = line.strip()
        if line and not line.startswith("#"):
            path, n = line.rsplit(" ", 1)
            base[path] = int(n)
    return base


def write(now):
    with open(BASELINE, "w", encoding="utf-8") as f:
        f.write("# peers-port-ratchet baseline — `Peers` uses per src/domain file. Only ever lowered.\n")
        f.write("# Regenerate with `python3 tools/peers-port-ratchet.py --update-baseline` after paying debt down.\n")
        for path in sorted(now):
            f.write(f"{path} {now[path]}\n")


def main(argv):
    now = measure()
    if "--update-baseline" in argv:
        if os.path.exists(BASELINE):
            base = load()
            up = [p for p in now if now[p] > base.get(p, 0)]
            if up:
                print("peers-port-ratchet: refusing to RAISE the baseline: " + ", ".join(up))
                return 1
        write(now)
        print(f"peers-port-ratchet: baseline written — {len(now)} files, {sum(now.values())} uses")
        return 0
    base = load()
    bad = []
    for p in sorted(set(now) | set(base)):
        a, b = base.get(p, 0), now.get(p, 0)
        if b > a:
            bad.append(f"  UP   {p}: {a} → {b} — take `&dyn HostPeer` (entity_sdk_port::port), not the page's `Peers`")
        elif b < a:
            bad.append(f"  DOWN {p}: {a} → {b} — debt paid; ratchet it in this commit (--update-baseline)")
    if bad:
        print("peers-port-ratchet: FAIL — `Peers` uses in src/domain diverged from the baseline")
        print("\n".join(bad))
        return 1
    print(f"peers-port-ratchet: OK — {len(now)} files, {sum(now.values())} uses, none new")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
