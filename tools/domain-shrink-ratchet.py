#!/usr/bin/env python3
"""domain-shrink-ratchet — `src/domain` only shrinks (`B-345`; operator 12-14).

What a person can do must be reachable from every client — a command line, a peer with no window, this page — so
the logic of a convention lives in the SDK (core-rust `bindings/sdk-conventions/*`, `entity-sdk-*`), and this repo
keeps the window, the DOM and its own product choices. `src/domain` is where that rule was broken: logic that every
client needs was written where only this app can run it. `peers-port-ratchet` guarded one symptom (the page's
`Peers` façade) and new host-neutral code walked past it (`domain/terminal.rs`, 899 lines, 12-13). This guards the
directory itself:

  * no new `.rs` file under `src/domain/` — new logic goes to an `entity-sdk-*` crate;
  * no file's line count may rise above its baseline;
  * a count that falls is ratcheted down in the same commit (`--update-baseline`), or the gate is red.

A file that must grow (a fix that needs lines) is the cue to MOVE it first. If it truly cannot move yet, raising the
baseline takes `--raise "<reason>"`, which writes the reason into the baseline beside the file, where the diff and
every later reader see it. Counted: every line of the file, tests included — the tests move with the code.
"""
import datetime
import os
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
DOMAIN = os.path.join(ROOT, "src", "domain")
BASELINE = os.path.join(ROOT, "tools", "domain-shrink-baseline.txt")


def measure():
    out = {}
    for base, _, files in os.walk(DOMAIN):
        for f in files:
            if f.endswith(".rs"):
                p = os.path.join(base, f)
                with open(p, encoding="utf-8") as fh:
                    out[os.path.relpath(p, ROOT)] = sum(1 for _ in fh)
    if not out:
        sys.exit("domain-shrink-ratchet: no .rs under src/domain — the directory moved or the scan is blind; re-point it")
    return out


def load():
    """`{path: (count, [reason lines above it])}`."""
    base, notes = {}, []
    for line in open(BASELINE, encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("#   raised"):
            notes.append(line)
        elif line.strip() and not line.startswith("#"):
            path, n = line.rsplit(" ", 1)
            base[path] = (int(n), notes)
            notes = []
    return base


def write(now, base, reason=None, raised=()):
    today = datetime.date.today().isoformat()
    with open(BASELINE, "w", encoding="utf-8") as f:
        f.write("# domain-shrink-ratchet baseline — lines per src/domain file. Only ever lowered; a file gone is debt paid.\n")
        f.write("# Lower with `python3 tools/domain-shrink-ratchet.py --update-baseline` after moving code to the SDK.\n")
        f.write("# A raise needs `--raise \"<reason>\"`, recorded under the file. New logic goes to an `entity-sdk-*` crate.\n")
        for path in sorted(now):
            notes = list(base.get(path, (0, []))[1])
            if path in raised:
                notes.append(f"#   raised {today}: {reason}")
            for n in notes:
                f.write(n + "\n")
            f.write(f"{path} {now[path]}\n")


def main(argv):
    now = measure()
    reason = None
    if "--raise" in argv:
        i = argv.index("--raise")
        reason = argv[i + 1].strip() if i + 1 < len(argv) else ""
        if not reason:
            print('domain-shrink-ratchet: --raise needs a reason: --raise "why this file cannot move yet"')
            return 1
    base = load() if os.path.exists(BASELINE) else {}
    if "--update-baseline" in argv or reason is not None:
        new = [p for p in now if p not in base]
        up = [p for p in now if p in base and now[p] > base[p][0]]
        if new and base:
            print("domain-shrink-ratchet: refusing a NEW file under src/domain (put it in an entity-sdk-* crate): " + ", ".join(new))
            return 1
        if up and reason is None:
            print("domain-shrink-ratchet: refusing to RAISE without a reason (--raise \"...\"): " + ", ".join(up))
            return 1
        write(now, base, reason, up)
        print(f"domain-shrink-ratchet: baseline written — {len(now)} files, {sum(now.values())} lines")
        return 0
    bad = []
    for p in sorted(set(now) | set(base)):
        a, b = base.get(p, (0, []))[0], now.get(p, 0)
        if p not in base:
            bad.append(f"  NEW  {p}: {b} lines — new logic goes to an entity-sdk-* crate, not src/domain")
        elif b > a:
            bad.append(f"  UP   {p}: {a} → {b} — move the file to the SDK first; if it cannot move yet, --raise \"<reason>\"")
        elif b < a:
            bad.append(f"  DOWN {p}: {a} → {b} — paid down; ratchet it in this commit (--update-baseline)")
    if bad:
        print("domain-shrink-ratchet: FAIL — src/domain diverged from the baseline")
        print("\n".join(bad))
        return 1
    print(f"domain-shrink-ratchet: OK — {len(now)} files, {sum(now.values())} lines, none new, none grown")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
