#!/usr/bin/env python3
"""window-logic-lint — a window shows and asks; it does not do the work.

A **verb** is something a person does that changes their data or reaches another peer:
rename, delete, share, keep, sync, upload. It is written ONCE, outside the window, in the
package that owns the data, in the shape `files-host` already uses:

    async fn verb(dispatch: &DispatchHandle, …) -> Result<Done, Refused>

with every guard the verb needs INSIDE it (the root folder is never deleted, a name is
normalized), no i18n string, no DOM, no spawn and no `cfg(target_arch)`. Then B, the shell
CLI and a native test run the same body, and a second front end cannot forget the guard.
A window decodes its event, runs the verb through `shell::windowing::act::act`, and turns the
outcome into what it says.

Why a gate and not a rule (2026-12-08): `WindowView::handle_action` hands every window the
whole `&Peers`, so the cheapest place to write a verb was always the window. Measured that
day: ~30k production lines of fetching, deciding and writing in `src/shell/views`, and the
direction check (`part-map.py`) green throughout, because shell → adapters is a legal
direction. The rule we checked was not the rule we needed.

**What it counts**, per file (comments, strings, test items and probe-gated items lexed out
first), in two populations:

*The windows* — `src/shell/views/`, `src/shell/dom/`, `src/shell/app/`:

| kind | the call |
|---|---|
| `spawn` | `spawn_local`, `run_local` |
| `spawn-via` | any other spawner: `spawn_*(` (`spawn_task`, `spawn_tracked`, `spawn_after`), `write_now`, `future_to_promise` — not `spawn_hydration`, a window's own view state |
| `spawner-def` | a window file DEFINING a spawner (`fn spawn*`, `fn run_*`) — how `spawn_task` hid |
| `handle` | `.primary_dispatch_handle(`, `.worker_proxy_handle*(`, `DispatchExt::from_dispatch(` |
| `dispatch` | `.dispatch_handle(` (counted with the old `.writer_handle_for(`, the same call since `B-345` S5) |
| `write` | `.dispatch_write`, `.put`, `.put_detached`, `.put_wait` |
| `remove` | `.dispatch_remove`, `.remove_over/_and_wait/_if/_reporting`, and `.remove(` / `.remove_detached(` on a writer, dispatch or handle receiver, or `DispatchExt::{put,remove}_detached(` named |
| `write-other` | `.put_over`, `.put_and_wait`, `.put_entity`, `.put_if_absent`, `.copy_entity`, `.content_put*`, `.content_remove[_detached]` |
| `seed` | `.seed_*(` — a write that skips dispatch (not `seed_state_if_absent`: a window's own view state) |
| `rewrite` | `rewrite*(` whose arguments do not name a `state_path` (a window's OWN view state is allowed) |
| `execute` | `.execute(` |
| `act-local` | `act(…)` whose verb is not a call into a shared package (below) |

**`act` takes only a verb from a shared package.** Its first argument must be one of: a call
`path::verb(…)`; `async [move] { path::verb(…).await }` and nothing else in the block; or a
name bound by `let`/`Some(name) =` to such a call. `path` must resolve — through the file's
`use` lines — to `crate::domain::` or to a workspace member library (`entity_browser_*`,
DERIVED from `Cargo.toml`'s `members`), or — since 12-14 (g) — to an `entity-sdk-*` crate this
package depends on (DERIVED from `Cargo.toml`'s `[dependencies]`): AGENTS.md's *a feature is a
typed op in an `entity-sdk-*` crate, which the window calls DIRECTLY* (`B-378`), the same op the
shell verb calls. Before that, only a member could be `act`'s verb, and the rule's own road was
red (`B-374`'s Repositories window). An inline block, a closure, a local function or a
`super::`/`self::` path is the window doing the work and wearing `act` as a costume.

*The domain* — `src/domain/`:

| kind | |
|---|---|
| `peers-verb` | a `fn` whose parameters name `Peers` and whose body writes (any write form above). A verb takes `&DispatchHandle`; one over `&Peers` cannot run on B |

⛔ **The baseline only goes DOWN.** A rise in any file, or any count in a file the baseline
does not name, fails. A fall fails too until the baseline is lowered in the same commit, so the
file never lies. `--update-baseline` writes the lower numbers and REFUSES to write a higher one;
there is no flag that raises it. Raising it means editing the baseline by hand, in a diff a
reviewer reads. (The kinds after the first five, `src/shell/app/` and `src/domain/` were added
by hand on 2026-12-08 (l), `B-341` slice 1d: measured, not judged.)

Not in scope: `src/shell/windowing/` (where `act` lives). What it cannot see: a write through
a method name not listed here, a receiver-less `remove(` on a renamed handle, a spawner reached
through a trait object. Each found is a new pattern and a new canary row.

    python3 tools/window-logic-lint.py                    # check (make lint)
    python3 tools/window-logic-lint.py --update-baseline  # lower the baseline after moving a verb out
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rustlex import strip, strip_probe_gated, strip_test_items  # noqa: E402

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
WINDOW_SCOPES = ("src/shell/views", "src/shell/dom", "src/shell/app")
DOMAIN_SCOPES = ("src/domain",)
BASELINE = os.path.join(ROOT, "tools", "window-logic-baseline.txt")

WRITES = {
    "write": re.compile(r"\.(?:dispatch_write|put|put_detached|put_wait)\s*\(|\bDispatchExt::put_detached\s*\("),
    "remove": re.compile(
        r"\.(?:dispatch_remove|remove_over|remove_and_wait|remove_if|remove_reporting)\s*\("
        r"|\b(?:writer|dispatch|handle|wh|dh)\w*(?:\(\))?\s*\.\s*remove(?:_detached)?\s*\("
        r"|\bDispatchExt::remove_detached\s*\("),
    "write-other": re.compile(
        r"\.(?:put_over|put_and_wait|put_entity|put_if_absent|copy_entity|content_put\w*|content_remove(?:_detached)?)\s*\("),
    "seed": re.compile(r"\.seed_(?!state_if_absent\b)\w+\s*\("),
}
KINDS = {
    "spawn": re.compile(r"\b(?:spawn_local|run_local)\s*\("),
    # `spawn_hydration` is not counted: it is the shared AP41 correction of a window's OWN view state, which the
    # hydration census REQUIRES of every window that keeps one (`tests/window_hydration_census.rs`) — the same
    # converse as `seed_state_if_absent` and a `rewrite` on its `state_path` (12-18 (a)).
    "spawn-via": re.compile(r"(?<!fn )\b(?:spawn_(?!local\b|hydration\b)\w+|write_now|future_to_promise)\s*(?:::<[^>]*>)?\s*\("),
    "spawner-def": re.compile(r"\bfn\s+(?:spawn(?:_\w+)?|run_\w+)\b"),
    "handle": re.compile(r"\.(?:primary_dispatch_handle|worker_proxy_handle\w*)\s*\(|\b(?:DispatchHandle|DispatchExt)::from_dispatch\s*\("),
    "dispatch": re.compile(r"\.dispatch_handle\s*\("),
    **WRITES,
    "execute": re.compile(r"\.execute\s*\("),
}
REWRITE = re.compile(r"\brewrite(?:_act|_then|_awaited)?\s*\(")
ACT = re.compile(r"\bact\s*\(")
PATH = r"(?:::)?[A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)*"


def members():
    """The workspace member libraries, as the crate names code spells (AP77: derived)."""
    with open(os.path.join(ROOT, "Cargo.toml")) as f:
        m = re.search(r"^members\s*=\s*\[([^\]]*)\]", f.read(), re.M)
    names = set()
    for d in re.findall(r'"([^"]+)"', m.group(1) if m else ""):
        try:
            with open(os.path.join(ROOT, d, "Cargo.toml")) as f:
                n = re.search(r'^name\s*=\s*"([^"]+)"', f.read(), re.M)
        except OSError:
            continue
        if n:
            names.add(n.group(1).replace("-", "_"))
    return names


def sdk_crates():
    """The `entity-sdk-*` crates this package depends on — the SDK ops a window calls directly
    (AGENTS.md, `B-378`). Derived from `[dependencies]`, never listed (AP77)."""
    with open(os.path.join(ROOT, "Cargo.toml")) as f:
        text = f.read()
    m = re.search(r"^\[dependencies\]\n(.*?)(?=^\[)", text, re.M | re.S)
    body = m.group(1) if m else ""
    return {n.replace("-", "_") for n in re.findall(r"^(entity-sdk-[a-z0-9-]+)\s*=", body, re.M)}


SHARED = members() | sdk_crates()


def close(src, i):
    """Index just past the bracket matching the opener at `src[i]`."""
    pairs = {"(": ")", "{": "}", "[": "]"}
    stack = [pairs[src[i]]]
    j = i + 1
    while j < len(src) and stack:
        c = src[j]
        if c in pairs:
            stack.append(pairs[c])
        elif stack and c == stack[-1]:
            stack.pop()
        j += 1
    return j


def first_arg(src, i):
    """The text of the first argument of the call whose `(` is at `src[i]`."""
    j, depth = i + 1, 0
    while j < len(src):
        c = src[j]
        if c in "({[":
            j = close(src, j)
            continue
        if c in ")," and depth == 0:
            return src[i + 1:j]
        j += 1
    return src[i + 1:]


def uses(src):
    """`{local name: full path}` from the file's `use` lines, braces flattened."""
    out = {}

    def walk(prefix, body):
        parts, depth, cur = [], 0, ""
        for c in body:
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
            if c == "," and depth == 0:
                parts.append(cur)
                cur = ""
            else:
                cur += c
        parts.append(cur)
        for p in (p.strip() for p in parts):
            if not p or p == "*":
                continue
            if "{" in p:
                head, rest = p.split("{", 1)
                walk(prefix + head.strip().rstrip(":").strip() + "::", rest.rsplit("}", 1)[0])
                continue
            full, _, alias = p.partition(" as ")
            full = re.sub(r"\s+", "", full)
            whole = prefix + full
            name = alias.strip() or whole.rsplit("::", 1)[-1]
            # `use a::b::{self, C}` binds `b`. Before 12-16 the brace form bound the name `self`, so
            # `b::verb` read as a local call (`views/builds`' `client::…`, an `entity-sdk-*` op).
            if whole.rsplit("::", 1)[-1] == "self":
                whole = whole.rsplit("::", 1)[0]
                name = alias.strip() or whole.rsplit("::", 1)[-1]
            out[name] = whole

    for m in re.finditer(r"\buse\s+([^;]+);", src):
        walk("", m.group(1))
    return out


def shared_path(path, imported):
    path = re.sub(r"\s+", "", path).lstrip(":")
    head, _, rest = path.partition("::")
    if head in imported:
        path = imported[head] + ("::" + rest if rest else "")
    root = path.split("::")[0]
    return path.startswith("crate::domain::") or (root in SHARED)


def call_of(text):
    """`path` if `text` is exactly one call `path(…)`, else None."""
    m = re.match(r"\s*(" + PATH + r")\s*(?:::<[^>]*>)?\s*\(", text)
    if not m:
        return None
    end = close(text, m.end() - 1)
    return m.group(1) if not text[end:].strip() else None


def act_is_shared(src, at, arg, imported):
    """Does this `act(arg, …)` run a verb from a shared package?"""
    a = arg.strip()
    m = re.match(r"async\s+(?:move\s+)?\{", a)
    if m:
        body = a[m.end() - 1:]
        end = close(body, 0)
        if body[end:].strip():
            return False
        inner = re.sub(r"\.await\s*;?\s*$", "", body[1:end - 1].strip())
        if inner == body[1:end - 1].strip():
            return False
        path = call_of(inner)
        return bool(path) and shared_path(path, imported)
    path = call_of(a)
    if path is not None:
        return shared_path(path, imported)
    if re.fullmatch(r"[a-z_]\w*", a):
        bound = None
        rx = re.compile(r"(?:\blet\s+(?:mut\s+)?|\bSome\(\s*)" + re.escape(a) + r"\b\s*\)?\s*(?::[^=]+)?=\s*(" + PATH + r")\s*\(")
        for b in rx.finditer(src, 0, at):
            bound = b.group(1)
        return bool(bound) and shared_path(bound, imported)
    return False


def window_counts(src):
    counts = {kind: len(rx.findall(src)) for kind, rx in KINDS.items()}
    counts["rewrite"] = sum(
        1 for m in REWRITE.finditer(src) if "state_path" not in first_two_args(src, m.end() - 1))
    imported = uses(src)
    counts["act-local"] = sum(
        1 for m in ACT.finditer(src)
        if not re.search(r"\bfn\s+act\s*$", src[max(0, m.start() - 8):m.start() + 3])
        and not act_is_shared(src, m.start(), first_arg(src, m.end() - 1), imported))
    return counts


def first_two_args(src, i):
    """The call's text up to its first closure (`|`) or its end — the receiver's address."""
    end = close(src, i)
    text = src[i + 1:end - 1]
    return text.split("|", 1)[0]


FN = re.compile(r"\bfn\s+\w+\s*(?:<[^{;]*?>)?\s*\(")


def domain_counts(src):
    n = 0
    for m in FN.finditer(src):
        params_end = close(src, m.end() - 1)
        params = src[m.end():params_end - 1]
        if not re.search(r"\bPeers\b", params):
            continue
        brace = src.find("{", params_end)
        semi = src.find(";", params_end)
        if brace < 0 or (0 <= semi < brace):
            continue
        body = src[brace:close(src, brace)]
        if any(rx.search(body) for rx in WRITES.values()) or REWRITE.search(body):
            n += 1
    return {"peers-verb": n}


def measure():
    counts = {}
    for scopes, count in ((WINDOW_SCOPES, window_counts), (DOMAIN_SCOPES, domain_counts)):
        for scope in scopes:
            for dirpath, _, files in os.walk(os.path.join(ROOT, scope)):
                for name in files:
                    if not name.endswith(".rs"):
                        continue
                    path = os.path.join(dirpath, name)
                    with open(path) as f:
                        src = strip_test_items(strip(strip_probe_gated(f.read())))
                    rel = os.path.relpath(path, ROOT)
                    for kind, n in count(src).items():
                        if n:
                            counts[(rel, kind)] = n
    return counts


def load():
    base = {}
    if not os.path.exists(BASELINE):
        return None
    with open(BASELINE) as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            path, kind, n = line.split()
            base[(path, kind)] = int(n)
    return base


def write(counts):
    with open(BASELINE, "w") as f:
        f.write("# tools/window-logic-lint.py — calls by which a window does a verb's work itself,\n")
        f.write("# and domain functions that write over &Peers. Per file and kind (the tool's header).\n")
        f.write("# May only go DOWN; --update-baseline refuses to raise a number.\n")
        for (path, kind), n in sorted(counts.items()):
            f.write(f"{path} {kind} {n}\n")


def main():
    counts = measure()
    base = load()
    if "--update-baseline" in sys.argv:
        if base is not None:
            rises = [(k, base.get(k, 0), n) for k, n in counts.items() if n > base.get(k, 0)]
            if rises:
                for (path, kind), was, now in sorted(rises):
                    print(f"window-logic-lint: REFUSED — {path} {kind} {was} → {now}")
                print("window-logic-lint: the baseline only goes down. Move the verb out of the window "
                      "(see this tool's header); do not raise the number.")
                return 1
        write(counts)
        print(f"window-logic-lint: baseline written, {sum(counts.values())} sites in {len({p for p, _ in counts})} files")
        return 0
    if base is None:
        print("window-logic-lint: FAIL — no baseline (tools/window-logic-baseline.txt)")
        return 1
    bad = 0
    for key in sorted(set(counts) | set(base)):
        now, was = counts.get(key, 0), base.get(key, 0)
        path, kind = key
        if now > was:
            bad += 1
            if kind == "act-local":
                why = ("`act` runs a verb from a shared package: `act(pkg::verb(&dispatch, …), done)` or "
                       "`act(async move { pkg::verb(&dispatch, …).await }, done)`, where pkg is `crate::domain` "
                       "or a workspace member. Move the block's work into that verb.")
            elif kind == "peers-verb":
                why = ("a domain verb takes `&DispatchHandle`, not `&Peers`, so B and a native test run the same body.")
            else:
                why = ("A window does not do a verb's work. Write the verb as `async fn(&DispatchHandle, …) -> "
                       "Result<…>` in the package that owns the data (files-host, exchange-host, src/domain) and "
                       "call it with `shell::windowing::act::act`.")
            print(f"window-logic-lint: FAIL — {path}: {kind} {was} → {now}. {why}")
        elif now < was:
            bad += 1
            print(f"window-logic-lint: FAIL — {path}: {kind} {was} → {now}, fixed. "
                  f"Lower the baseline in this commit: python3 tools/window-logic-lint.py --update-baseline")
    if bad:
        return 1
    print(f"window-logic-lint: OK — {sum(counts.values())} sites in {len({p for p, _ in counts})} files, none new")
    return 0


if __name__ == "__main__":
    sys.exit(main())
