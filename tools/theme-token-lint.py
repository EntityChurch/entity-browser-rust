#!/usr/bin/env python3
"""theme-token-lint — every colour token the app's chrome reads is one a THEME defines.

⛔ **The failure (operator 12-21: *"the notification styles are not matching the themes"*).** The
notification centre, the top bars and the storage bars read `--warn`, `--ok`, `--error`,
`--text-bright`, `--surface-warn`, `--border-warn`, `--surface-danger`, `--border-danger` and `--fg`.
**No theme defines any of them**, so every one rendered its hard-coded dark fallback in every theme —
a dark-brown bar on Light, a white hover on Sepia. `var(--x, #fallback)` hides it completely: the
page looks right in the one theme the fallback was picked for, and nothing errors.

**The rule:** a `var(--name…)` in `index.html` or `src/**/*.rs` names a token in the built-in theme
set (`src/base/theme_tokens.rs`, the `("--name", …)` rows), or belongs to one of the OPTIONAL families
below — tokens a theme MAY set, whose fallback is the design, each with its reason. A new name fails
until it is a theme token or added here, where a reviewer sees the decision.

    python3 tools/theme-token-lint.py      # `make lint`
"""
import glob
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# (prefix-or-name, why). A name ending in `-` is a family prefix.
OPTIONAL = [
    ("--site-", "a content site's own look (`theme_tokens` site block, `REFERENCE-THEMING`): set per site"),
    ("--term-", "the terminal's palette: a theme MAY override it; the fallback is the xterm default"),
    ("--program-", "the programs surface's kind colours: optional per theme"),
    ("--overlay", "a scrim behind a modal hand-off: translucent black in every theme by design"),
    # The static site renderer's own variables (`base/site_look.rs`), defined in the page it writes.
    ("--background", "site_look's page variable"),
    ("--font-body", "site_look's page variable"),
    ("--font-heading", "site_look's page variable"),
    ("--line-height", "site_look's page variable"),
    ("--link", "site_look's page variable"),
    ("--measure", "site_look's page variable"),
    ("--radius", "site_look's page variable"),
    ("--space", "site_look's page variable"),
    ("--type-scale", "site_look's page variable"),
    # Placeholders in doc comments and messages, not CSS.
    ("--token", "a placeholder in prose"),
    ("--tok", "a placeholder in prose"),
    ("--app-token", "a placeholder in prose"),
    ("--site", "a placeholder in prose"),
]


def optional(name):
    for p, _ in OPTIONAL:
        if (p.endswith("-") and name.startswith(p)) or name == p:
            return True
    return False


def main():
    themes = open(os.path.join(ROOT, "src/base/theme_tokens.rs")).read()
    defined = set(re.findall(r'\("(--[a-z0-9-]+)"\s*,', themes))
    files = [os.path.join(ROOT, "index.html")] + glob.glob(os.path.join(ROOT, "src/**/*.rs"), recursive=True)
    # A token a stylesheet defines for itself (`--name: …` in index.html or a Rust stylesheet) is local.
    local = set()
    for f in files:
        local |= set(re.findall(r"(--[a-z0-9-]+)\s*:", open(f, encoding="utf-8").read()))
    bad = []
    for f in files:
        for n, line in enumerate(open(f, encoding="utf-8"), 1):
            for name in re.findall(r"var\((--[a-z0-9-]+)", line):
                if name in defined or name in local or optional(name):
                    continue
                bad.append(f"{os.path.relpath(f, ROOT)}:{n}: {name} is defined by no theme")
    if bad:
        print("theme-token-lint: colour tokens no theme defines — they render their fallback in EVERY theme:")
        for b in bad:
            print("  " + b)
        print("Use a token from src/base/theme_tokens.rs (e.g. --status-warn, --text), or add an OPTIONAL row with its reason.")
        return 1
    print(f"theme-token-lint: ok ({len(defined)} theme tokens)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
