#!/usr/bin/env python3
"""part-map — the crate's five PARTS, and the direction check that holds them.

`docs/plans/REVIEW-2026-11-20-e-…` §3–§5. This crate is one L5 host
(`SYSTEM-ARCHITECTURE` §2 is the only thing called a *layer*). Inside it the
code falls into five parts, lowest first, and a module may use its own part or
a lower one:

    base      vocabulary below everything (ids, paths, i18n, format, tokens)
    adapters  the substrate SDK and browser seams (peers, writers, connectivity)
    domain    the conventions as this host keeps them (share, files, feed, apps, sites)
    shell     windows, DOM, the desk, boot, recovery, app.rs
    probes    diagnostics; no part may use one (they belong behind a feature)

Rust modules cannot enforce this (privacy names ancestors, not directions) and
no stable lint does, so this check does, as core-py's layering test and
rust-analyzer's `#[test]` invariants do. **The map below is the decision**; a
module's part is changed here, with the reason in the commit.

**What a site is.** One item a production path names — `crate::`, `super::` or
`self::`, resolved against the file's own module (inline `mod` blocks included),
a brace group counted per item. Comments, strings and `#[cfg(test)]` modules are
lexed out first, and so is any statement or item under a
`#[cfg(...)]` naming `feature = "probes"` (not `not(...)`): a probe used
behind its feature is where the map says one belongs, and it is not in a
shipped build. `content_site` keeps one unit per FILE (`SPLIT`), which is why
`super::` must be resolved: it once crossed parts inside that tree (BR-20d-2),
and since P5 moved its base, adapters and probes files out, the split is kept
for resolution alone. Collapsed to one unit it would fold its 26 files into a
node, and a cycle through two of them would read as a self-edge and vanish.

    python3 tools/part-map.py                    # summary: parts, cycles, wrong-way sites
    python3 tools/part-map.py --edges            # every wrong-way site, by symbol
    python3 tools/part-map.py --check            # `make lint`: must EQUAL the ledger
    python3 tools/part-map.py --update-baseline  # rewrite the ledger (same commit as the fix)

**The ledger** (`tools/part-map-baseline.txt`) is every wrong-way site as of
the day the map was adopted, keyed `from -> crate::path`. It may only shrink: a
NEW wrong-way use fails, and a FIXED one fails until the ledger is lowered in the
same commit (a stale entry is how a ledger starts lying). Most entries are an
item living in the wrong module (`window::WindowId` is base vocabulary in the
shell), not a real dependency; the fix is to move the item.
"""
import collections
import functools
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from rustlex import strip, strip_probe_gated, strip_tests  # noqa: E402  (the lexer is shared, plan §3b Q3)

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
SRC = os.path.join(ROOT, "src")
BASELINE = os.path.join(ROOT, "tools", "part-map-baseline.txt")
SPLIT = {"content_site"}

# Lowest first. Placements that differ from the review's first cut are marked,
# each measured to remove wrong-way sites and add none (2026-11-20 (f)).
PARTS = [
    ("base",
     "i18n theme_tokens format percent line_diff ansi archive vault_codec cache_policy "
     "cache_policy_rule file_types frame_counters watchdog_policy render_policy rebuild_attribution "
     "app_paths entity_ref embed obtained base "
     "peer_mode "  # a two-arm enum, used by base codecs; no dependencies
     "site_format"),  # the site wire vocabulary; uses only `embed` (BR-20d-2)
    ("adapters",
     "adapters "  # the part's own directory (P5): its mod.rs declares the members, nothing else
     "peers peers_worker writer_handle dispatch_handle window_watch remote_read composition "
     "inspect_router persistence event_log_writer access_log_store late_establish tree_children "
     "boot net capabilities multitab diagnostics watchdog frame_wedge boot_diagnostics build_id "
     "idb_cleanup opfs_cleanup storage_durability tauri_ipc ops asset_store "
     "connectors rendezvous transport_profiles reach_keeper peer_liveness reachability readiness "
     "connections connect_attempt dial_markers offer_attempt pull_attempt wake_probe peer_probe "
     "backend_auth peer_auth device_authorizations peer_supersession peer_registry "
     "peer_display "
     "boot_progress "  # the boot screen's step line: uses dispatch_handle + web_sys, drawn
                       # beside storage_durability's banners; persistence reports through it
     "refresh_ledger"),  # D25's who-set-it record; no DOM, read by the site cache
    ("domain",
     "domain "  # the part's own directory (P5)
     "content_site "  # and every file under it, born in `domain/` (the publisher and the readers)
     "open_link open_target script_pin "
     "share feed_disclosure peer_duties "
     "publication_probe "  # *what does this peer publish*, read off its signed root: a product
                           # read the Registry Browser ships, ungated; "probe" is the network sense
     "person_files folder_sync file_kinds file_tree user_files kept_files local_files file_offer app_files "
     "feed feed_body feed_compose feed_fetch feed_follows feed_gather feed_gatherers feed_ingest "
     "feed_mirror feed_peer feed_publish feed_read feed_route feed_tree "
     "apps program_host app_fs app_reach app_sandbox "
     "publish_axes"),
    ("shell",
     "shell "  # the part's own directory (P5)
     "doctor monitor build_slots build_update chain_trace_cache event_log_cache "
     "window window_hydration window_order windowing_mode desk desks parcel tiling status_bar action "
     "selection_source session_config deployment_config user_themes "
     "selection roster window_index window_size tree_click "  # windowing code: uses Peers and WindowId
     "views dom window_registry boot_fast_paint app main lib app_host"),
    ("probes",
     "probes "  # the part's own directory (P5)
     "commit_probe same_pass_probe share_probe revision_probe crossimpl_feed share_crossimpl_fixture "
     "feed_joint_fixture multi_device_sequence verification_ladder crossimpl_go crossimpl_go_live "
     "crossimpl_reproducible_publish gpin4_joint_fixture"),
]
RANK = {name: r for r, (name, _) in enumerate(PARTS) if name != "probes"}
PART = {m: name for name, mods in PARTS for m in mods.split()}


# A part's own directory (P5). A module moved into one keeps its own name as its unit —
# `adapters/peers.rs` is `peers`, as it was at the root — so the map, the ledger keys and the
# cycle report keep their resolution; without this the whole directory read as ONE unit and the
# adapters' 7-cycle vanished from the report unfixed (2026-11-22 (h)). A module that was born
# inside one (`base/ids.rs`) takes the directory's part unless the map names it.
PART_DIRS = {"base", "adapters", "domain", "shell", "probes"}

# A part's second level (plan §3b Q4): a directory that GROUPS modules and is transparent to a unit's
# name, as a part's own directory is: `domain/feed/feed_body.rs` is `feed_body`, `domain/feed/mod.rs` is
# `feed`, and `crate::domain::feed::feed_body::X` names `feed_body`. Without this, moving 15 `feed_*`
# files into `feed/` makes them ONE unit and their cycles leave the report unfixed (the P5 lesson,
# 2026-11-22 (h)). Declared here, one line per group, in the commit that makes the directory.
# A group is every module in its directory (`None`, read from disk), or, for a module that was
# already a directory and ABSORBED siblings, only the absorbed: `apps`' own submodules stay in the
# `apps` unit as before, and `app_reach` keeps its name.
GROUPS = {
    "domain": {"feed": None, "files": None,
               "apps": {"app_reach", "app_sandbox", "app_fs", "app_files", "script_pin", "program_host"}},
    "shell": {"windowing": None, "cli": {"build_slots"}},
    "adapters": {"entity": None, "browser": None, "desktop": None, "connectivity": None, "storage": None, "boot": None, "runtime": None},
}


@functools.lru_cache(maxsize=None)
def group_members(part, group):
    """The modules a group makes transparent: the declared set, or its files' stems and subdirectories."""
    declared = GROUPS.get(part, {}).get(group)
    if declared is not None:
        return frozenset(declared)
    d = os.path.join(SRC, part, group)
    if not os.path.isdir(d):
        return frozenset()
    return frozenset(f[:-3] if f.endswith(".rs") else f for f in os.listdir(d)
                     if f != "mod.rs" and (f.endswith(".rs") or os.path.isdir(os.path.join(d, f))))
# The crates under us: the SDK and kernel (`entity_*`), the browser (`web_sys`, `js_sys`, `wasm_bindgen*`, `gloo*`)
# and the desktop (`tauri*`). Read by `--sinkable` only.
SUBSTRATE = re.compile(r"\b(?:entity_\w+|web_sys|js_sys|wasm_bindgen\w*|gloo\w*|tauri\w*)::")


def unit_of(rel):
    """`domain/content_site/publish.rs` → `content_site::publish`; `views/chat/mod.rs` → `views`;
    `adapters/peers.rs` → `peers`; `adapters/mod.rs` → `adapters`."""
    parts = rel[:-3].split("/")
    if parts[-1] == "mod":
        parts = parts[:-1]
    if parts[0] in PART_DIRS and len(parts) > 1:
        part, parts = parts[0], parts[1:]
        if len(parts) > 1 and parts[0] in GROUPS.get(part, {}) and parts[1] in group_members(part, parts[0]):
            parts = parts[1:]
    if parts[0] in SPLIT and len(parts) > 1:
        return "::".join(parts[:2])
    return parts[0]


def target_of(path):
    parts = path.split("::")
    if parts[0] in PART_DIRS and len(parts) > 1:
        part, parts = parts[0], parts[1:]
        if len(parts) > 1 and parts[0] in GROUPS.get(part, {}) and parts[1] in group_members(part, parts[0]):
            parts = parts[1:]
    return "::".join(parts[:2]) if parts[0] in SPLIT and len(parts) > 1 else parts[0]


def module_of(rel):
    """`domain/content_site/publish.rs` → `["content_site", "publish"]`; `lib.rs` → `[]`."""
    parts = rel[:-3].split("/")
    if parts[-1] in ("mod", "lib", "main"):
        parts = parts[:-1]
    return parts


INLINE_MOD = re.compile(r"\b(?:pub(?:\([a-z:_ ]+\))?\s+)?mod\s+([a-z_][a-z0-9_]*)\s*\{")
HEAD = re.compile(r"(?<![A-Za-z0-9_:])(crate|self|super)((?:::super)*)::")
IDENT = re.compile(r"\s*([A-Za-z_][A-Za-z0-9_]*|\*|\{)")


def inline_mods(body):
    """`(start, end, name)` for every inline `mod name { … }` left after the tests are stripped."""
    out = []
    for m in INLINE_MOD.finditer(body):
        j, depth = m.end(), 1
        while depth and j < len(body):
            depth += {"{": 1, "}": -1}.get(body[j], 0)
            j += 1
        out.append((m.end(), j, m.group(1)))
    return out


def expand(body, i):
    """The paths spelled from `i`, a brace group expanded: `a::{b, c::d}` → `a::b`, `a::c::d`."""
    path, out = [], []
    while True:
        m = IDENT.match(body, i)
        if not m:
            break
        tok = m.group(1)
        if tok == "{":
            i = m.end()
            while True:
                subs, i = expand(body, i)
                out += [path + s for s in subs]
                k = re.compile(r"\s*([,}])").match(body, i)
                if not k:
                    return out, i
                i = k.end()
                if k.group(1) == "}" or re.compile(r"\s*}").match(body, i):
                    i = re.compile(r"\s*}?").match(body, i).end() if k.group(1) == "," else i
                    return out, i
        if tok == "*":
            return out + [path], m.end()
        path.append(tok)
        i = m.end()
        if not body.startswith("::", i):
            break
        i += 2
    return out + ([path] if path else []), i


def paths_in(rel, body):
    """Every crate path a file spells, `super::` / `self::` resolved against its own module
    (inline `mod` blocks included) — so a split tree's `use super::x` is seen (BR-20d-2)."""
    here, mods = module_of(rel), inline_mods(body)
    for m in HEAD.finditer(body):
        base = [] if m.group(1) == "crate" else here + [n for s, e, n in mods if s <= m.start() < e]
        ups = (m.group(1) == "super") + m.group(2).count("super")
        if ups > len(base):
            continue
        base = base[:len(base) - ups]
        subs, _ = expand(body, m.end())
        for sub in subs:
            full = [p for p in base + sub if p not in ("self",)]
            # Keyed as the ledger always was: the module path and the first item in it
            # (`monitor::CountingSource`, never `…::CountingSource::new`).
            cut = next((k for k, p in enumerate(full) if not p.islower() and p != "*"), None)
            full = full if cut is None else full[:cut + 1]
            if full and full[-1] != "*" and not full[0][0].isupper():
                yield "::".join(full)


def measure():
    """`units`, `edges[(from, to)]` sites, and `symbols[(from, path)]` sites,
    where `path` is the full `crate::` path as written (`window::WindowId`)."""
    files = []
    for d, _, fs in os.walk(SRC):
        files += [os.path.join(d, f) for f in fs if f.endswith(".rs")]
    units, home = set(), {}
    for f in files:
        rel = os.path.relpath(f, SRC)
        u = unit_of(rel)
        top = rel.split("/")[0]
        d = top if top in PART_DIRS and "/" in rel else None
        if u in home and home[u] != d:
            sys.exit(f"part-map: FAIL — `{u}` is a unit in two places ({home[u] or 'src'}/ and {d or 'src'}/)")
        home[u] = d
        units.add(u)
    for u, d in home.items():
        if d is None or u == d:
            continue
        if u not in PART:
            PART[u] = d  # born in its part's directory
        elif PART[u] != d:
            sys.exit(f"part-map: FAIL — `{u}` lives in src/{d}/ but the map puts it in `{PART[u]}`")
    edges, symbols = collections.Counter(), collections.Counter()
    for f in files:
        a = unit_of(os.path.relpath(f, SRC))
        body = strip_tests(strip(strip_probe_gated(open(f, encoding="utf-8").read())))
        for path in paths_in(os.path.relpath(f, SRC), body):
            b = target_of(path)
            if b not in units:
                b = b.split("::")[0]
            if b != a and b in units:
                edges[(a, b)] += 1
                symbols[(a, b, path)] += 1
    return units, edges, symbols


def sccs(nodes, edges):
    g = collections.defaultdict(set)
    for a, b in edges:
        g[a].add(b)
    idx, low, st, on, out, c = {}, {}, [], set(), [], [0]
    sys.setrecursionlimit(10000)

    def visit(v):
        idx[v] = low[v] = c[0]
        c[0] += 1
        st.append(v)
        on.add(v)
        for w in g[v]:
            if w not in idx:
                visit(w)
                low[v] = min(low[v], low[w])
            elif w in on:
                low[v] = min(low[v], idx[w])
        if low[v] == idx[v]:
            comp = []
            while True:
                w = st.pop()
                on.discard(w)
                comp.append(w)
                if w == v:
                    break
            out.append(sorted(comp))

    for v in sorted(nodes):
        if v not in idx:
            visit(v)
    return [s for s in out if len(s) > 1]


def wrong_way(edges_or_symbols):
    """The entries of a measure() counter that point the wrong way."""
    out = collections.Counter()
    for key, n in edges_or_symbols.items():
        pa, pb = PART.get(key[0]), PART.get(key[1])
        if pa is None or pb is None or pa == "probes":
            continue
        if pb == "probes" or RANK[pb] > RANK[pa]:
            out[key] += n
    return out


def ledger_of(symbols):
    return collections.Counter({f"{a} -> crate::{path}": n for (a, _b, path), n in wrong_way(symbols).items()})


def sinkable(units, edges):
    """Report only (`REVIEW-2026-11-23-b` §2.4): `--check` fails a module filed too LOW, and nothing sees
    one filed too HIGH — every edge it has points at least one part below its own, so the part it is in
    is not one it needs. The highest part is where an unsure author files things. Which of these should
    move is judgement (a module may be where it is for what it MEANS); look at this once per part move."""
    uses, users = collections.defaultdict(set), collections.defaultdict(set)
    for a, b in edges:
        uses[a].add(PART[b])
        users[b].add(PART[a])
    # An edge is OURS; what makes an adapter an adapter is the SUBSTRATE it wraps, which is not an edge.
    # So each row says whether the module names it, and one that names none of it is a pure model.
    substrate = set()
    for d, _, fs in os.walk(SRC):
        for f in fs:
            if f.endswith(".rs"):
                body = strip_tests(strip(open(os.path.join(d, f), encoding="utf-8").read()))
                if SUBSTRATE.search(body):
                    substrate.add(unit_of(os.path.relpath(os.path.join(d, f), SRC)))
    # `lib.rs` is the crate root (plan P8; `main.rs` is its user, through `entity_browser_rust::`), where
    # `shell::cli::main` is a crate path with no `crate::`: not an edge (the site count stays what Q4 holds),
    # so named here as a user and nowhere else.
    root = strip_tests(strip(open(os.path.join(SRC, "lib.rs"), encoding="utf-8").read()))
    for u in units:
        if "::" not in u and re.search(r"(?<![\w:])" + u + r"::", root):
            users[u].add("lib.rs")
    rows = []
    for u in sorted(units):
        if RANK.get(PART[u], 0) == 0 or u in PART_DIRS or u in ("lib", "main"):
            continue  # base cannot sink; probes sit beside the order; a part's own root is not filed, nor the
            # crate root and its binary, whose paths are crate paths with no `crate::` and so read as a leaf
        top = max((RANK[p] for p in uses[u] if p in RANK), default=-1)
        if top < RANK[PART[u]]:
            need = next((p for p, r in RANK.items() if r == top), "nothing of ours")
            frm = sorted(users[u], key=lambda p: RANK.get(p, len(RANK)))
            rows.append((u, PART[u], need, "yes" if u in substrate else "-", frm))
    print(f"part-map --sinkable: {len(rows)} module(s) whose every edge of ours points below their own part")
    print(f"  {'module':<26} {'filed in':<9} {'highest it uses':<16} {'substrate':<10} used from")
    for u, part, need, sub, frm in sorted(rows, key=lambda r: (-RANK[r[1]], r[3], r[0])):
        print(f"  {u:<26} {part:<9} {need:<16} {sub:<10} {', '.join(frm) or 'nothing (a leaf, or test-only)'}")
    return 0


def read_baseline():
    out = collections.Counter()
    for line in open(BASELINE, encoding="utf-8"):
        line = line.strip()
        if line and not line.startswith("#"):
            key, n = line.rsplit(" = ", 1)
            out[key] = int(n)
    return out


def main():
    units, edges, symbols = measure()
    unmapped = sorted(u for u in units if u not in PART)
    if unmapped:
        print("part-map: FAIL — modules with no part (add each to PARTS):", " ".join(unmapped))
        return 1
    now = ledger_of(symbols)

    if "--update-baseline" in sys.argv:
        with open(BASELINE, "w", encoding="utf-8") as f:
            f.write("# tools/part-map.py --update-baseline. Wrong-way sites; may only shrink.\n")
            for key in sorted(now):
                f.write(f"{key} = {now[key]}\n")
        print(f"part-map: ledger written ({sum(now.values())} sites, {len(now)} entries)")
        return 0

    if "--check" in sys.argv:
        if not os.path.exists(BASELINE):
            print("part-map: FAIL — no ledger; run with --update-baseline")
            return 1
        was = read_baseline()
        if now == was:
            print(f"part-map: OK — {sum(now.values())} wrong-way sites, all in the ledger")
            return 0
        print("part-map: FAIL — wrong-way sites differ from tools/part-map-baseline.txt")
        for key in sorted(set(now) | set(was)):
            a, b = was.get(key, 0), now.get(key, 0)
            if a == b:
                continue
            why = ("NEW: a part may use only its own part or a lower one (base < adapters < domain < shell; "
                   "never probes). Move the item down, or pass the value in" if b > a
                   else "fixed: lower the ledger in this commit (--update-baseline)")
            print(f"  {key}: ledger {a}, now {b}  <- {why}")
        return 1

    if "--sinkable" in sys.argv:
        return sinkable(units, edges)

    print(f"units {len(units)}, edges {len(edges)} pairs / {sum(edges.values())} sites")
    per = collections.Counter(PART[u] for u in units)  # in part order: a set-ordered dict does not diff
    print("units per part:", {p: per[p] for p, _ in PARTS if p in per})
    print("cycles today:", ", ".join(f"{len(s)} units" for s in sorted(sccs(units, edges), key=len, reverse=True)))
    wrong = wrong_way(edges)
    by = collections.Counter()
    for (a, b), n in wrong.items():
        by[(PART[a], PART[b])] += n
    print(f"wrong-way: {len(wrong)} pairs / {sum(wrong.values())} sites")
    for (pa, pb), n in by.most_common():
        print(f"  {pa:>8} -> {pb:<8} {n}")
    kept = {k for k in edges if k not in wrong and PART[k[0]] != "probes" and PART[k[1]] != "probes"}
    print("cycles inside a part once the wrong-way sites are cut:")
    for s in sccs(units, kept):
        print(f"  [{PART[s[0]]}] {' '.join(s)}")
    if "--edges" in sys.argv:
        for key, n in sorted(now.items(), key=lambda kv: (-kv[1], kv[0])):
            print(f"  {n:>3}  {key}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
