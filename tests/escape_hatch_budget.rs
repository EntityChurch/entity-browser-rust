//! Escape-hatch budget — the D15 caller-grep, mechanized.
//!
//! The Direct/Worker arm split is the browser's physics (a peer's SDK
//! runs on the main thread *or* in a Web Worker; Worker mode is the
//! durable-storage default). The `Peers` router (`get_entity`,
//! `tree_listing`, `dispatch_write`, `put_and_wait`, `execute`, `query`,
//! `count`) is the cross-arm surface every feature should use. A handful
//! of **Direct-only L0 escape hatches** (`direct_peer_context`, and the
//! test-only `direct_peer_shared`) still exist for genuinely-Direct paths
//! (bootstrap, shell identity ops) — they are `Result`/`Option`-typed and
//! log a break-glass warning when reached through on a Worker peer, but
//! the durable defense is this: **the set of files allowed to reach for
//! one is pinned here.** A new reach-through turns this test red, forcing
//! the author to either route via the `Peers` API or *consciously* add
//! the call site to the allowlist with a justification.
//!
//! This is the mechanical form of charter discipline D15 / anti-pattern
//! AP4, and mirrors the upstream `L1_WORKER_MIRRORED_SURFACE ≡
//! REQUEST_VARIANT_NAMES` compile-time surface pin.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `peers.rs` is the hatches' definition home (defs + internal self-calls
/// + the `#[cfg(test)] test_seed_ctx` accessor) — not a caller budget.
const HOME_FILE: &str = "src/adapters/entity/peers.rs";

/// Files allowed to call `Peers::direct_peer_context` (Direct-only L0
/// `PeerContext`). The arm-aware *write* seeds (site-mode, origins,
/// content-site demo) used to be here; they now route through the blessed
/// `Peers::seed_write` and no longer touch the hatch. The sole remaining
/// caller is genuinely Direct-only and degrades gracefully on Worker.
const DIRECT_PEER_CONTEXT_ALLOWED: &[&str] = &[
    // Shell identity ops (bootstrap / status / export / restore): the SDK's L0
    // ceremony signs with the peer's keypair, which on Worker lives in the
    // worker, so a Worker road is new worker-protocol requests, not a wrapper.
    // Until then it refuses ("not supported on Worker-arm peer"), never a wrong
    // answer. Reviewed and kept, `B-193` risk 4 step 2 (2026-11-25).
    "src/shell/views/shell/binding.rs",
    // (`views/chat/delivery.rs` left 2026-11-25, `B-193`: its follow goes
    // through `Peers::follow_remote`, deleted 12-10 (f) with the follow, `B-294` S3.)
];

/// Files allowed to call `Peers::direct_peer_shared` (Direct-only
/// `PeerShared`). The hatch is `#[cfg(test)]` since the SDK's kernel road
/// became the `kernel-access` feature; what is left is tests.
const DIRECT_PEER_SHARED_ALLOWED: &[&str] = &[
    "src/shell/views/shell/model.rs",   // shell native ws-listen tests (the hatch is `#[cfg(test)]` now)
    // An `#[ignore]`d native measurement reading the kernel store's entity count per
    // round (no router op counts unbound entities); Direct-only by construction, never a product road.
    "src/domain/files/accumulation_probe_tests.rs",
];

fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// All `.rs` files under `src/`, as paths relative to the crate root
/// (forward-slash), paired with their contents.
fn rust_sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    let mut stack = vec![src_dir()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir src/") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let body = std::fs::read_to_string(&path).expect("read source");
                out.push((rel, body));
            }
        }
    }
    out
}

/// Files (relative, forward-slash) containing a *call* of `needle`
/// (`.<needle>(`), ignoring comment lines and the definition home.
fn callers_of(needle: &str) -> BTreeSet<String> {
    let pat = format!(".{needle}(");
    let mut files = BTreeSet::new();
    for (rel, body) in rust_sources() {
        if rel == HOME_FILE {
            continue;
        }
        for line in body.lines() {
            let t = line.trim_start();
            if t.starts_with("//") || t.starts_with('*') {
                continue;
            }
            if line.contains(&pat) {
                files.insert(rel.clone());
                break;
            }
        }
    }
    files
}

fn assert_budget(hatch: &str, allowed: &[&str]) {
    let live = callers_of(hatch);
    let allowed: BTreeSet<String> = allowed.iter().map(|s| s.to_string()).collect();

    let unexpected: Vec<_> = live.difference(&allowed).cloned().collect();
    let stale: Vec<_> = allowed.difference(&live).cloned().collect();

    assert!(
        unexpected.is_empty(),
        "NEW reach-through for `{hatch}` in: {unexpected:?}\n\
         The Direct/Worker arm split means this L0 hatch is silently wrong on \
         Worker-arm (the browser default) peers. Route via the `Peers` router \
         (get_entity / tree_listing / dispatch_write / put_and_wait) instead. \
         If the call is genuinely Direct-only and degrades gracefully on Worker, \
         add the file to the allowlist in tests/escape_hatch_budget.rs WITH a \
         one-line justification."
    );
    assert!(
        stale.is_empty(),
        "Allowlist for `{hatch}` lists files that no longer call it: {stale:?}\n\
         Prune them from tests/escape_hatch_budget.rs to keep the budget honest."
    );
}

#[test]
fn peer_context_or_default_is_deleted_forever() {
    // The double footgun (panic-on-Worker + silent default-to-primary,
    // anti-pattern AP2) was deleted in §L1. It must never return.
    let callers = callers_of("peer_context_or_default");
    assert!(
        callers.is_empty(),
        "`peer_context_or_default` is back in: {callers:?}. It is anti-pattern \
         AP2 (silent default-to-primary) and panicked on the Worker arm — there \
         is no legitimate use. Use the `Peers` router, an explicit \
         `primary_as_direct()` guard, or `#[cfg(test)] test_seed_ctx` for tests."
    );
}

#[test]
fn direct_peer_context_callers_are_budgeted() {
    assert_budget("direct_peer_context", DIRECT_PEER_CONTEXT_ALLOWED);
}

#[test]
fn direct_peer_shared_callers_are_budgeted() {
    assert_budget("direct_peer_shared", DIRECT_PEER_SHARED_ALLOWED);
}

/// ⛔ **D2's enforcement point (`B-165`): who reaches the KERNEL under the SDK.** `PeerContext::peer_shared`,
/// a kernel peer's `.shared()`, a raw `content_store.put(` and a raw `location_index.` skip the scoped road
/// every product write and read takes (`ctx.store()`, `ctx.put`, `content_put_kept`). In shipped code (test
/// modules stripped) each file that does is named here with its reason; a new one turns this red.
const KERNEL_REACH: &[&str] = &[".peer_shared(", ".shared()", "content_store.put(", "location_index."];
const KERNEL_REACH_ALLOWED: &[&str] = &[
    "src/domain/content_site/signed_root.rs", // native `publish` only: the publisher signs its own root on its own peer
    // ⭐ **`src-tauri/src/lib.rs` LEFT, 2026-11-26 (`B-124` / E1b)** — and this
    // gate is what noticed. Its entry read *"the desktop node's boot starts its
    // engines"*, which was `peer.start_engines(&shared)` on a `PeerBuilder`
    // peer. B is now a `PeerContext`, so the whole construction — engines, the
    // accept loop, the store counts, the share root, the manager-grant write —
    // goes through named SDK verbs (`start_engines`, `serve`, `entity_count`,
    // `path_count`, `add_local_root`, `store().put_async`), and the crate
    // deliberately does not enable `kernel-access`. The budget went DOWN by
    // one; `stale` is the assertion that spends it.
];

/// `body` with each top-level `#[cfg(test)]` / `#[cfg(all(test, …))]` `mod … { … }` block removed, so code after a test module is
/// still read. rustfmt puts a top-level module's closing brace alone at column 0, which is the whole
/// parser: no literal can fool it.
fn shipped(rel: &str, body: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty()).copied().unwrap_or("");
        // `#[cfg(test)]` or `#[cfg(all(test, …))]`: a test-only module either way (never `not(test)`).
        let is_test_attr = lines[i] == "#[cfg(test)]" || lines[i].starts_with("#[cfg(all(test, ");
        let is_test_mod = is_test_attr
            && ["mod ", "pub mod ", "pub(crate) mod "].iter().any(|p| next.starts_with(p))
            && next.trim_end().ends_with('{');
        if !is_test_mod {
            out.push(lines[i]);
            i += 1;
            continue;
        }
        let close = lines[i + 1..].iter().position(|l| *l == "}");
        // ⛔ No closing brace means the file is not rustfmt-shaped; everything after would be dropped
        // unseen, so say so rather than under-report.
        let close = close.unwrap_or_else(|| panic!("{rel}: a top-level test module has no `}}` at column 0"));
        i += close + 2;
    }
    out.join("\n")
}

fn kernel_reachers() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = rust_sources();
    let mut stack = vec![root.join("src-tauri/src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir src-tauri/src") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                sources.push((rel, std::fs::read_to_string(&path).expect("read source")));
            }
        }
    }
    let mut files = BTreeSet::new();
    for (rel, body) in sources {
        let code = shipped(&rel, &body);
        let hit = code.lines().any(|line| {
            let t = line.trim_start();
            !(t.starts_with("//") || t.starts_with('*')) && KERNEL_REACH.iter().any(|p| line.contains(p))
        });
        if hit {
            files.insert(rel);
        }
    }
    files
}

#[test]
fn the_kernel_is_reached_only_where_budgeted() {
    let live = kernel_reachers();
    let allowed: BTreeSet<String> = KERNEL_REACH_ALLOWED.iter().map(|s| s.to_string()).collect();
    let unexpected: Vec<_> = live.difference(&allowed).cloned().collect();
    let stale: Vec<_> = allowed.difference(&live).cloned().collect();
    assert!(
        unexpected.is_empty(),
        "NEW kernel reach-through ({KERNEL_REACH:?}) in shipped code: {unexpected:?}\n\
         Use the SDK's scoped road: `ctx.store()` to read, `ctx.put` / `DispatchHandle::put` to write, \
         `content_put_kept` for content, `PeerContext::content_remove` to reclaim. If the file is \
         genuinely the owner's road, add it to KERNEL_REACH_ALLOWED in tests/escape_hatch_budget.rs WITH \
         a one-line reason."
    );
    assert!(stale.is_empty(), "KERNEL_REACH_ALLOWED lists files that no longer reach the kernel: {stale:?} — prune them.");
}

/// ⛔ **P7 S4's enforcement point: the owner face is held only at the composition root.** The verbs that
/// create, delete, attach or rewire a peer (and the Direct SDK itself) are on `PeerHost` only; a `&Peers`
/// has no road back to it, so the compiler refuses an owner verb on what a window, view or domain
/// function is handed. What the compiler cannot see is a surface that NAMES `PeerHost` and takes one as a
/// parameter. Every shipped file that names it is listed here (test modules stripped); a new one is red.
const OWNER_FACE: &str = "PeerHost";
const OWNER_FACE_ALLOWED: &[&str] = &[
    "src/adapters/entity/peers.rs", // its definition
    "src/shell/app/mod.rs",         // `EntityApp` holds the one host; its constructors build it
];

#[test]
fn the_owner_face_is_held_only_at_the_composition_root() {
    let mut live = BTreeSet::new();
    for (rel, body) in rust_sources() {
        let code = shipped(&rel, &body);
        let hit = code.lines().any(|line| {
            let t = line.trim_start();
            !(t.starts_with("//") || t.starts_with('*'))
                && line.match_indices(OWNER_FACE).any(|(i, _)| {
                    let before = line[..i].chars().next_back();
                    let after = line[i + OWNER_FACE.len()..].chars().next();
                    !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                        && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
                })
        });
        if hit {
            live.insert(rel);
        }
    }
    let allowed: BTreeSet<String> = OWNER_FACE_ALLOWED.iter().map(|s| s.to_string()).collect();
    let unexpected: Vec<_> = live.difference(&allowed).cloned().collect();
    let stale: Vec<_> = allowed.difference(&live).cloned().collect();
    assert!(
        unexpected.is_empty(),
        "`{OWNER_FACE}` (the owner face of `Peers`) named in shipped code outside the composition root: \
         {unexpected:?}\nA surface takes `&Peers`; an owner verb is an `Action` that `shell/app/` performs. \
         If the file IS the composition root, add it to OWNER_FACE_ALLOWED WITH a one-line reason."
    );
    assert!(stale.is_empty(), "OWNER_FACE_ALLOWED lists files that no longer name `{OWNER_FACE}`: {stale:?} — prune them.");
}

/// ⛔ **`B-193` risk 4: `DispatchHandle::Direct(ctx)` is the same L0 `PeerContext` as
/// [`direct_peer_context`](DIRECT_PEER_CONTEXT_ALLOWED), by a road that budget never saw.** The variant is
/// public, so any holder of a writer was one `match` from the raw store. (Until `B-345` S5 this matched
/// `WriterHandle::Direct(` only; the two probes below bound the same context through the dispatch
/// handle's spelling, unseen, and were named when the two became one type.) Every shipped file outside
/// `adapters/entity/` (which builds the handle) that BINDS the context is named here; a new one is red.
/// An arm query, `DispatchHandle::Direct(_)`, binds nothing and is not counted.
///
/// ⛔⛔ **And no file under `src/shell/views/` may ever be on this list** — the operator's 11-18 rule, *the
/// STRUCTURE enforces this, not memory*. A view takes its tree through `ctx.store()` or the router, where
/// the opt-out is visible at the call site.
const WRITER_DIRECT: &str = "DispatchHandle::Direct(";
const WRITER_DIRECT_HOME: &str = "src/adapters/entity/";
const WRITER_DIRECT_ALLOWED: &[&str] = &[
    "src/domain/apps/workspace.rs",             // an app workspace's sync reads (`get`/`has`/`list`) on Direct
    "src/probes/commit_probe.rs",               // `?commit_probe`: presents the owner capability, Direct only, and says so
    "src/probes/same_pass_probe.rs",            // `?same_pass_probe`: measures the Direct arm's same-pass write, by design
    "src/shell/app/mod.rs",                     // the composition root installs the files handler on the Direct peer
];

#[test]
fn the_dispatch_handles_peer_context_is_bound_only_where_budgeted() {
    assert!(
        !WRITER_DIRECT_ALLOWED.iter().any(|f| f.starts_with("src/shell/views/")),
        "a view is on WRITER_DIRECT_ALLOWED; views may not hold the raw PeerContext (`B-193` risk 4)"
    );
    let mut live = BTreeSet::new();
    for (rel, body) in rust_sources() {
        if rel.starts_with(WRITER_DIRECT_HOME) {
            continue;
        }
        let code = shipped(&rel, &body);
        let hit = code.lines().any(|line| {
            let t = line.trim_start();
            !(t.starts_with("//") || t.starts_with('*'))
                && line.match_indices(WRITER_DIRECT).any(|(i, _)| {
                    let rest = line[i + WRITER_DIRECT.len()..].trim_start();
                    !rest.starts_with('_')
                })
        });
        if hit {
            live.insert(rel);
        }
    }
    let allowed: BTreeSet<String> = WRITER_DIRECT_ALLOWED.iter().map(|s| s.to_string()).collect();
    let unexpected: Vec<_> = live.difference(&allowed).cloned().collect();
    let stale: Vec<_> = allowed.difference(&live).cloned().collect();
    assert!(
        unexpected.is_empty(),
        "NEW `{WRITER_DIRECT}ctx)` in shipped code: {unexpected:?}\nThat is the raw L0 `PeerContext`, and on \
         the Worker arm there is none. Use `DispatchHandle::put` / `put_wait`, `ctx.store()` or the `Peers` \
         router. If the file is genuinely Direct-only, add it to WRITER_DIRECT_ALLOWED WITH a one-line reason \
         (never a file under src/shell/views/)."
    );
    assert!(stale.is_empty(), "WRITER_DIRECT_ALLOWED lists files that no longer bind it: {stale:?} — prune them.");
}
