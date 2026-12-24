#!/usr/bin/env python3
"""focus-read-lint — nothing reads `activeElement` except through a ROOT-AWARE read.

⛔ **The failure, three times.** The windows render in a shadow root, and `document.activeElement`
is then only the HOST (`#dom-layer`) whenever anything in a window has focus. A check written
against it is dead code that compiles, runs and reports *"nobody has focus"*:

1. 2026-11-16 — the rebuild's focus restore read the document's, and took focus from another window;
2. `B-275` (12-04) — two halves of the keyboard-viewport fix were dead from day one;
3. `B-270` slice 1 (12-05) — the morph's *"a focused field's value is the person's"* never fired.

**The rule:** read focus with `shell::dom::util::active_in(node)` (the node's root — the shadow
root, else the document). `active_element()` may appear only at the sites below, each of which
reads through a shadow root. A new site fails until it is either routed through `active_in` or
added here with its reason — a decision, made where a reviewer sees it.

    python3 tools/focus-read-lint.py      # `make lint`
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# (path, count, why) — every `active_element(` in `src/` must be one of these.
ALLOWED = {
    "src/shell/dom/util.rs": (2, "`active_in` itself: the root's, else the document's"),
    "src/shell/dom/mod.rs": (1, "`DomRenderer::current_window` reads `self.shadow_root`"),
    "src/adapters/browser/keyboard_viewport.rs": (2, "`focused` walks down through every shadow root"),
}

PAT = re.compile(r"\bactive_element\s*\(")


def main():
    found = {}
    for base, _, files in os.walk(os.path.join(ROOT, "src")):
        for f in files:
            if not f.endswith(".rs"):
                continue
            path = os.path.join(base, f)
            rel = os.path.relpath(path, ROOT)
            with open(path, encoding="utf-8") as fh:
                for n, line in enumerate(fh, 1):
                    code = line.split("//", 1)[0]
                    if PAT.search(code):
                        found.setdefault(rel, []).append(n)
    bad = []
    for rel, lines in sorted(found.items()):
        want = ALLOWED.get(rel, (0, None))[0]
        if len(lines) > want:
            bad.append(f"  {rel}: {len(lines)} read(s) of active_element at line(s) {lines}, {want} allowed")
    for rel, (want, _) in sorted(ALLOWED.items()):
        if len(found.get(rel, [])) < want:
            bad.append(f"  {rel}: allowed {want}, found {len(found.get(rel, []))} — lower the allowance (it only shrinks)")
    if bad:
        print("focus-read-lint: FAIL — read focus with `util::active_in(node)`; `document.activeElement` is "
              "the shadow HOST whenever a window has focus:")
        print("\n".join(bad))
        return 1
    print(f"focus-read-lint: ok ({sum(len(v) for v in found.values())} root-aware reads, {len(found)} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
