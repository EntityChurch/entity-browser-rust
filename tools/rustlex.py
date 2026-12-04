"""rustlex — the one lexer the Python lints read Rust through (plan §3b Q3).

Every lint in `tools/` that reads Rust used to carry its own: a regex for comments that a `"//"` in a
string cut short, a test cut at the first `#[cfg(test)]` (fidelity-lint read nothing after a test-only
helper), a brace count that a `"{"` in a string threw off. Each spelling lesson was learned once, in
one tool. This is `part-map.py`'s, the most careful of them, so the next lesson is learned here.

    tokens(src)            (kind, start, end): code · comment · string · char, the one lexer
    strip(src)             comments, strings and char literals out; strings left as `""`
    string_literals(src)   the (start, end) of every string literal
    strip_tests(src)       every `#[cfg(test)]`-family `mod … { … }` out (part-map's subject)
    strip_test_items(src)  every item or statement a test cfg gates out, module or not
    strip_probe_gated(raw) every item `feature = "probes"` gates out; on RAW source

`python3 tools/rustlex.py` runs its vectors; a lint that imports this depends on them.
"""
import re
import sys


def tokens(src):
    """`(kind, start, end)` over the whole text, kind ∈ code · comment · string (a char literal is a
    string). The one lexer: `strip` and `string_literals` are views of it."""
    i, n, code = 0, len(src), 0
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            yield "code", code, i
            yield "comment", i, j
            i = code = j
            continue
        if src.startswith("/*", i):
            s, d, i = i, 1, i + 2
            while i < n and d:
                if src.startswith("/*", i):
                    d, i = d + 1, i + 2
                elif src.startswith("*/", i):
                    d, i = d - 1, i + 2
                else:
                    i += 1
            yield "code", code, s
            yield "comment", s, i
            code = i
            continue
        boundary = i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")
        m = re.match(r'b?r(#*)"', src[i:i + 40])
        if m and boundary:
            close = '"' + m.group(1)
            j = src.find(close, i + m.end())
            e = n if j < 0 else j + len(close)
            yield "code", code, i
            yield "string", i, e
            i = code = e
            continue
        if c == '"' or (src.startswith('b"', i) and boundary):
            s = i
            i += 2 if c == "b" else 1
            while i < n and src[i] != '"':
                i += 2 if src[i] == "\\" else 1
            i += 1
            yield "code", code, s
            yield "string", s, i
            code = i
            continue
        if c == "'":
            m = re.match(r"'(\\.[^']*|[^'\\])'", src[i:i + 12])
            if m:
                yield "code", code, i
                yield "char", i, i + m.end()
                i = code = i + m.end()
                continue
        i += 1
    yield "code", code, n


def strip(src):
    """Remove comments, strings and char literals; keep everything else."""
    out = []
    for kind, s, e in tokens(src):
        if kind == "code":
            out.append(src[s:e])
        elif kind == "string":
            out.append('""')
        elif kind == "char":
            out.append("''")
    return "".join(out)


def string_literals(src):
    """`(start, end)` of each string literal (not char literals), quotes included."""
    return [(s, e) for kind, s, e in tokens(src) if kind == "string"]


TEST_MOD = re.compile(r"#\[cfg\((?:test|all\(test[^]]*|any\(test[^]]*)\)\]\s*(?:pub(?:\(crate\))?\s+)?mod\s+\w+\s*\{")


def strip_tests(src):
    out, i = [], 0
    while True:
        m = TEST_MOD.search(src, i)
        if not m:
            out.append(src[i:])
            return "".join(out)
        out.append(src[i:m.start()])
        j, depth = m.end(), 1
        while depth and j < len(src):
            depth += {"{": 1, "}": -1}.get(src[j], 0)
            j += 1
        i = j


PROBES_CFG = re.compile(r'#\[cfg\((?![^\]]*not\()[^\]]*feature\s*=\s*"probes"[^\]]*\)\]')
# `#[cfg(test)]`, `#[cfg(all(test, …))]`, `#[cfg(any(test, …))]` — not `not(test)`.
TEST_CFG = re.compile(r"#\[cfg\((?:test|all\(test\b[^\]]*|any\(test\b[^\]]*)\)\]")


def strip_probe_gated(raw):
    """Drop each statement or item a `feature = "probes"` cfg gates.

    Runs on the RAW source (the feature's name is a string `strip` erases)."""
    return strip_gated(raw, PROBES_CFG)


def strip_test_items(src):
    """Drop each statement or item a test cfg gates — a `mod tests`, and also the test-only
    `fn`, `use`, `const` or `impl` a file declares long before it (59 files have one: a cut at
    the first `#[cfg(test)]` hid 25,614 lines of product code from fidelity-lint, 2026-11-23)."""
    return strip_gated(src, TEST_CFG)


def strip_gated(raw, cfg):
    """Drop each statement or item the attribute `cfg` matches.

    Marks each gated span; the span runs to the first `;` at depth 0, or
    through the first balanced `{...}` (and an `else` block after it)."""
    out, i = [], 0
    while True:
        m = cfg.search(raw, i)
        if not m:
            out.append(raw[i:])
            return "".join(out)
        out.append(raw[i:m.start()])
        j, depth, n = m.end(), 0, len(raw)
        while j < n:
            c = raw[j]
            if c in "([":
                depth += 1
            elif c in ")]":
                depth -= 1
            elif c == ";" and depth == 0:
                j += 1
                break
            elif c == "{" and depth == 0:
                d = 0
                while j < n:
                    d += {"{": 1, "}": -1}.get(raw[j], 0)
                    j += 1
                    if d == 0:
                        break
                rest = raw[j:].lstrip()
                if rest.startswith("else"):
                    j = raw.index("else", j)
                    continue
                break
            j += 1
        i = j


VECTORS = [
    # (function, input, expected)
    ("strip", 'let u = "http://x"; // gone\nlet v = 1;', 'let u = ""; \nlet v = 1;'),
    ("strip", "a /* x /* nested */ y */ b", "a  b"),
    ("strip", "let c = '{'; let s = r#\"}\"#;", "let c = ''; let s = \"\";"),
    ("strip", "fn f<'a>(x: &'a str) {}", "fn f<'a>(x: &'a str) {}"),
    ("strip", 'let p = b"x\\"y"; q', 'let p = ""; q'),
    ("strip_tests", "fn a() {}\n#[cfg(test)]\nmod tests { fn t() { {} } }\nfn b() {}", "fn a() {}\n\nfn b() {}"),
    ("strip_tests", "#[cfg(test)]\nfn helper() {}\nfn b() {}", "#[cfg(test)]\nfn helper() {}\nfn b() {}"),
    ("strip_test_items", "#[cfg(test)]\nfn helper() { x }\nfn b() {}", "\nfn b() {}"),
    ("strip_test_items", "#[cfg(test)]\nuse a::b;\nfn b() {}", "\nfn b() {}"),
    ("strip_test_items", "#[cfg(all(test, feature = \"x\"))]\nmod t { }\nfn b() {}", "\nfn b() {}"),
    ("strip_test_items", "#[cfg(not(test))]\nfn real() {}", "#[cfg(not(test))]\nfn real() {}"),
    ("strip_probe_gated", '#[cfg(feature = "probes")]\nfn p() {}\nfn b() {}', "\nfn b() {}"),
    ("strip_probe_gated", '#[cfg(not(feature = "probes"))]\nfn b() {}', '#[cfg(not(feature = "probes"))]\nfn b() {}'),
    ("strip_probe_gated", '#[cfg(feature = "probes")]\nif x { a } else { b }\nc;', "\nc;"),
]


def self_check():
    bad = []
    for name, src, want in VECTORS:
        got = globals()[name](src)
        if got != want:
            bad.append(f"{name}({src!r}) = {got!r}, want {want!r}")
    return bad


if __name__ == "__main__":
    bad = self_check()
    for b in bad:
        print(f"rustlex: ❌ {b}")
    if bad:
        sys.exit(1)
    print(f"rustlex: OK — {len(VECTORS)} vectors")
