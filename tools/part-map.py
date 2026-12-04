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
shipped build. `content_site` is mapped per file, which is why `super::` must
be resolved: inside a split tree it crosses parts (BR-20d-2).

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
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
SRC = os.path.join(ROOT, "src")
BASELINE = os.path.join(ROOT, "tools", "part-map-baseline.txt")
SPLIT = {"content_site"}

def _cs(names):
    return " ".join("content_site::" + n for n in names.split())

# Lowest first. Placements that differ from the review's first cut are marked,
# each measured to remove wrong-way sites and add none (2026-11-20 (f)).
PARTS = [
    ("base",
     "i18n theme_tokens format percent line_diff ansi archive vault_codec cache_policy "
     "cache_policy_rule file_types frame_counters watchdog_policy render_policy rebuild_attribution "
     "app_paths entity_ref embed obtained base "
     "peer_mode "  # a two-arm enum, used by base codecs; no dependencies
     + _cs("format")),  # the site wire vocabulary; uses only `embed` (BR-20d-2)
    ("adapters",
     "adapters "  # the part's own directory (P5): its mod.rs declares the members, nothing else
     "peers peers_worker writer_handle dispatch_handle window_watch remote_read composition "
     "inspect_router persistence event_log_writer access_log_store late_establish tree_children "
     "boot net capabilities multitab diagnostics watchdog frame_wedge boot_diagnostics build_id "
     "idb_cleanup opfs_cleanup storage_durability tauri_ipc ops " + _cs("asset_store") + " "
     "connectors rendezvous transport_profiles reach_keeper peer_liveness reachability readiness "
     "connections connect_attempt dial_markers offer_attempt pull_attempt wake_probe peer_probe "
     "backend_auth peer_auth device_authorizations peer_supersession peer_registry "
     "peer_display "
     "boot_progress "  # the boot screen's step line: uses dispatch_handle + web_sys, drawn
                       # beside storage_durability's banners; persistence reports through it
     "refresh_ledger"),  # D25's who-set-it record; no DOM, read by the site cache
    ("domain",
     "domain "  # the part's own directory (P5)
     "content_site open_link open_target script_pin " + _cs(
         "demo_content resolver signed_fetch origins named_site discovery foreign_cache http_poll cache "
         "session_cache read render doc_css location embed prefs paths signed_root") + " "
     "share feed_disclosure "
     "publication_probe "  # *what does this peer publish*, read off its signed root: a product
                           # read the Registry Browser ships, ungated; "probe" is the network sense
     "person_files folder_sync file_kinds file_tree user_files kept_files local_files file_offer app_files "
     "feed feed_body feed_compose feed_fetch feed_follows feed_gather feed_gatherers feed_ingest "
     "feed_mirror feed_peer feed_publish feed_read feed_route feed_tree "
     "apps program_host app_fs app_reach app_sandbox "
     "publish_axes " + _cs("publish static_export registry_publish publish_layout ingest name_dispatch "
                          "publish_writer")),  # the published tree's writer, not a probe (BR-20d-2)
    ("shell",
     "shell "  # the part's own directory (P5)
     "doctor monitor verification_ladder build_slots build_update chain_trace_cache event_log_cache "
     "window window_hydration window_order windowing_mode desk desks parcel tiling status_bar action "
     "selection_source session_config deployment_config user_themes "
     "selection roster window_index window_size tree_click "  # windowing code: uses Peers and WindowId
     "views dom window_registry boot_fast_paint app main bin app_host"),
    ("probes",
     "probes "  # the part's own directory (P5)
     "commit_probe same_pass_probe share_probe revision_probe crossimpl_feed share_crossimpl_fixture "
     "feed_joint_fixture " + _cs(
         "multi_device_sequence crossimpl_go crossimpl_go_live "
         "crossimpl_reproducible_publish gpin4_joint_fixture")),
]
RANK = {name: r for r, (name, _) in enumerate(PARTS) if name != "probes"}
PART = {m: name for name, mods in PARTS for m in mods.split()}


def strip(src):
    """Remove comments, strings and char literals; keep everything else."""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
            continue
        if src.startswith("/*", i):
            d, i = 1, i + 2
            while i < n and d:
                if src.startswith("/*", i):
                    d, i = d + 1, i + 2
                elif src.startswith("*/", i):
                    d, i = d - 1, i + 2
                else:
                    i += 1
            continue
        boundary = i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")
        m = re.match(r'b?r(#*)"', src[i:i + 40])
        if m and boundary:
            close = '"' + m.group(1)
            j = src.find(close, i + m.end())
            i = n if j < 0 else j + len(close)
            out.append('""')
            continue
        if c == '"' or (src.startswith('b"', i) and boundary):
            i += 2 if c == "b" else 1
            while i < n and src[i] != '"':
                i += 2 if src[i] == "\\" else 1
            i += 1
            out.append('""')
            continue
        if c == "'":
            m = re.match(r"'(\\.[^']*|[^'\\])'", src[i:i + 12])
            if m:
                out.append("''")
                i += m.end()
                continue
        out.append(c)
        i += 1
    return "".join(out)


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


def strip_probe_gated(raw):
    """Drop each statement or item a `feature = "probes"` cfg gates.

    Runs on the RAW source (the feature's name is a string `strip` erases),
    marking each gated span; the span runs to the first `;` at depth 0, or
    through the first balanced `{...}` (and an `else` block after it)."""
    out, i = [], 0
    while True:
        m = PROBES_CFG.search(raw, i)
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


# A part's own directory (P5). A module moved into one keeps its own name as its unit —
# `adapters/peers.rs` is `peers`, as it was at the root — so the map, the ledger keys and the
# cycle report keep their resolution; without this the whole directory read as ONE unit and the
# adapters' 7-cycle vanished from the report unfixed (2026-11-22 (h)). A module that was born
# inside one (`base/ids.rs`) takes the directory's part unless the map names it.
PART_DIRS = {"base", "adapters", "domain", "shell", "probes"}


def unit_of(rel):
    """`content_site/publish.rs` → `content_site::publish`; `views/chat/mod.rs` → `views`;
    `adapters/peers.rs` → `peers`; `adapters/mod.rs` → `adapters`."""
    parts = rel[:-3].split("/")
    if parts[-1] == "mod":
        parts = parts[:-1]
    if parts[0] in PART_DIRS and len(parts) > 1:
        parts = parts[1:]
    if parts[0] in SPLIT and len(parts) > 1:
        return "::".join(parts[:2])
    return parts[0]


def target_of(path):
    parts = path.split("::")
    if parts[0] in PART_DIRS and len(parts) > 1:
        parts = parts[1:]
    return "::".join(parts[:2]) if parts[0] in SPLIT and len(parts) > 1 else parts[0]


def module_of(rel):
    """`content_site/publish.rs` → `["content_site", "publish"]`; `lib.rs` → `[]`."""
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

    print(f"units {len(units)}, edges {len(edges)} pairs / {sum(edges.values())} sites")
    print("units per part:", dict(collections.Counter(PART[u] for u in units)))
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
