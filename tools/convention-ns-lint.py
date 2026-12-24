"""convention-ns-lint — the application SDK never names this app (`DESIGN-2026-12-09-f` §3).

The kinds and what they stand on move to core-rust's `bindings/sdk-conventions/` (`B-345` slice 2). AGENTS.md's boundary
holds there: no app's identity in an SDK. Their records live under the convention's address,
`convention::app_paths::CONVENTION_NS`, which is a wire fact (another peer reads a share at it), and never under
the browser's own `APP_ID`, which is the app's name and stays in `src/base/app_paths.rs`.

So in every package that moves, outside its `#[cfg(test)] mod tests` (a test pins a public address literally, on
purpose):
  * `APP_ID` is never named;
  * `entity-browser` appears only at `CONVENTION_NS`'s definition, or in a type tag minted under it
    (`…_TYPE: &str = "app/entity-browser/…"`): a tag is a wire fact and moves verbatim.

The population is DERIVED (AP77): every crate under core-rust's `bindings/sdk-conventions/` (`tools/members.py`
`sdk_dirs`), where the packages went on 12-09 (f). An empty population is a red.
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
TAG = re.compile(r'_TYPE:\s*&str\s*=\s*"app/entity-browser/[a-z0-9-]+";')
DEFN = re.compile(r'pub const CONVENTION_NS:\s*&str\s*=\s*"entity-browser";')


def movers():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from members import sdk_dirs  # noqa: E402  (derived, AP77)
    return sdk_dirs()


def code_of(line):
    """The line with a trailing `//` comment cut, outside a string."""
    in_str = False
    i = 0
    while i < len(line):
        c = line[i]
        if c == '"' and (i == 0 or line[i - 1] != "\\"):
            in_str = not in_str
        elif not in_str and line.startswith("//", i):
            return line[:i]
        i += 1
    return line


def main():
    bad = []
    pkgs = movers()
    seen = 0
    for pkg in pkgs:
        for base, _, files in os.walk(os.path.join(ROOT, pkg, "src")):
            for f in files:
                if not f.endswith(".rs"):
                    continue
                path = os.path.join(base, f)
                rel = os.path.relpath(path, ROOT)
                seen += 1
                lines = open(path, encoding="utf-8").read().split("\n")
                for n, line in enumerate(lines, 1):
                    if line.strip() == "#[cfg(test)]" and n < len(lines) and lines[n].startswith("mod tests"):
                        break
                    code = code_of(line)
                    if re.search(r"\bAPP_ID\b", code):
                        bad.append(f"{rel}:{n}: names APP_ID — pass CONVENTION_NS (the convention's address)")
                    if "entity-browser" in code and not (TAG.search(code) or DEFN.search(code)):
                        bad.append(f"{rel}:{n}: spells `entity-browser` — use CONVENTION_NS, or a `…_TYPE` tag")
    if seen == 0:
        print("convention-ns-lint: read no source — the population moved, re-point it", file=sys.stderr)
        return 1
    if bad:
        print("convention-ns-lint: the application SDK names this app (DESIGN-2026-12-09-f §3):")
        for b in bad:
            print("  " + b)
        return 1
    print(f"convention-ns-lint: {len(pkgs)} package(s), {seen} file(s), no app name outside CONVENTION_NS and its tags")
    return 0


if __name__ == "__main__":
    sys.exit(main())
