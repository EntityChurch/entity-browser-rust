// The native binary is a deprecation stub — `EntityApp` is only
// instantiated by the WASM frontend (browser / Tauri WebView). On
// native, every module compiles as dead code, so silence those
// warnings.
#![cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, unused_imports)
)]
// ⛔ The floor (plan P3, 2026-11-22): every browser build — release, `demo-apps`, the e2e `demo-apps,probes` —
// was brought to zero dead-code and unused-import warnings, item by item, so a new one is an ERROR there, not a
// warning nobody reads. Gate an item to the builds that use it (`cfg(not(target_arch = "wasm32"))`, `cfg(test)`,
// `cfg(feature = …)`) or give it an item-level allow with its reason; never a file-wide one.
#![cfg_attr(target_arch = "wasm32", deny(dead_code, unused_imports))]

mod access_log_store;
mod action;
mod app;
#[cfg(target_arch = "wasm32")]
mod app_host;
mod app_paths;
mod base;
// An app's declared network reach and the per-frame content-security policy
// derived from what was granted — the enforcement half of
// `PROPOSAL-APP-CONVENTION-APPLICATION` §7, and a DIFFERENT mechanism from the
// sandbox tokens beside it (`sandbox` does not govern outbound `fetch`).
mod app_reach;
mod app_sandbox;
// The payload's own scripts, by hash — the conformant `script-src` floor of
// `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 amendment 1. Separate from
// `app_reach` because it is a fact about the HTML tokenizer, validated against
// the publisher's own lockdown policies, not a fact about a grant.
mod script_pin;
mod archive;
mod apps;
mod boot;
// Which build is this — read from the shell that loaded it (C5).
mod boot_diagnostics;
mod build_id;
// Is a newer build available to this page (C7)? Keyed to the bundle id, never
// to `sw.js` bytes — see the module doc for the two production deploys that
// measured why.
mod build_update;
mod chain_trace_cache;
mod deployment_config;
#[cfg(target_arch = "wasm32")]
mod capabilities;
mod inspect_router;
mod ansi;
mod connections;
mod connect_attempt;
mod connectors;
mod dial_markers;
// Piece A (DESIGN-CONNECTIVITY-UX): the subscribed connection-liveness facet of
// the unified Peer read-model. `allow(dead_code)` while it's staged — the
// consumers (window renders) wire up across Pieces B/C; today only the WASM
// shadow-parity probe uses it. Tighten when the mirror migration lands.
#[allow(dead_code)]
mod peer_liveness;
mod peer_supersession;
mod content_site;
mod peer_auth;
mod backend_auth;
// ⭐⭐ **A device waiting to be authorized is VISIBLE, wherever you are**
// (`B-107` step 3). The cadence used to live in System Overview's `render_dom`,
// so the one surface that could tell a person about a refused device only asked
// the question while somebody was looking at it — and the cold boot does not
// open that window. App-lifetime now, with its own subscription (`D27`).
mod device_authorizations;
#[cfg(target_arch = "wasm32")]
mod dom;
// Owned, arm-agnostic dispatch handle for spawned multi-step L1 flows (the
// awaited twin of `writer_handle`). Staged with its first consumer.
#[allow(dead_code)]
mod dispatch_handle;
mod event_log_cache;
mod event_log_writer;
// The browser's serving side of a file transfer (`system/content` + an offer
// manifest). Staged: the native proof and the window wiring land together with
// its consumers, so the offer/pull entry points have no caller yet.
#[allow(dead_code)]
mod file_offer;
mod kept_files;
mod user_files;
// ⭐⭐ `APP-CONVENTION-FILES`' records — **the person's files at the address the
// convention gives them** (`B-106` step 1): `files/{id}/` with its label record
// inside the prefix, so a folder has an **identity** two of the person's devices
// can hold between them. Written BESIDE `user_files` and `kept_files`; nothing
// is moved, because a migration moves a person's bytes (`R8`) and is its own
// increment with its own read-back gate.
mod person_files;
// ⭐⭐ Keep a folder another peer shared, on this peer: `pull` + a byte pass,
// and *kept* only when every byte is here (`B-122`).
mod folder_sync;
mod line_diff;
mod file_kinds;
// ⭐ The directory noun over the five places (`B-83`) — pure, derived, and the
// thing `dom::files` renders instead of a flat row list. Folders live INSIDE a
// place, never as one: a place carries the private/listed distinction, so a
// place-as-folder would put privacy back in a prefix (`AP57`, `B-9`).
mod file_tree;
mod file_types;
// ⭐ `DOMAIN-LOCAL-FILES`' file/folder nouns, named once for this host (`B-75`
// increment 1, on `K-12`) — the vocabulary the five models above converge onto
// (`B-83`). Staged: the read half and the formatters have consumers; the tags
// are spelled here before anything writes one, which is the point of the
// increment (the lane was open and unused).
mod local_files;
// ⛔ The three URL-triggered probes are TEST INSTRUMENTS, not product (`B-163`):
// `?commit_probe=` dials an address and authors a grant outside `ShareSync`. A
// shipped build must not carry a query string that does that, so they compile
// only for the native suite and for a `--features probes` dist (`make e2e-worker`).
#[cfg(any(test, feature = "probes"))]
mod revision_probe;
#[cfg(any(test, feature = "probes"))]
mod share_probe;
// K-47's wire falsifier: a remote subscriber, a real deferred store, a failed commit.
#[cfg(any(test, feature = "probes"))]
mod commit_probe;
// B-178 step 5's measurement: is a dispatched write on IndexedDB readable in the same pass?
#[cfg(any(test, feature = "probes"))]
mod same_pass_probe;
mod monitor;
// A file crossing an app sandbox, host side: the `x-file` verb pair, opt-in per
// app via the catalog's `x-files`, landing as a `file_offer`. A local extension
// until entity-apps rules on the contract (ROUTING-2026-09-11-q).
mod app_files;
mod app_fs;
// Reading something out of ANOTHER peer's tree, over whatever transport reaches
// them. Extracted from `file_offer` — where every line of it was about a remote
// read and none about a file — when `feed_peer` became the second consumer.
// Owns the four-outcome split that keeps a 403 from arriving as an absence.
mod remote_read;
// ⭐ What extensions a peer has installed, ASKED of the peer — the one primitive
// the independence constraint needs (install continuation without revision and
// no surface may notice from our build). Staged: the model, the cross-peer
// prefix and the drift derivation have gates; the surfaces that will read it are
// `B-97`. The local instrument cannot answer for a backend-hosted or remote
// peer, which is why the prefix here is the load-bearing half.
#[allow(dead_code)]
mod composition;
mod share;
// The applications domain's foundational atom (`APP-CONVENTION-REFERENCE`) and
// the percent-encoding both it and `session_config` read. `entity_ref` mints no
// entity type and reaches no published surface until a type that carries one
// ships — it is here because every FEED field is a reference.
mod entity_ref;
// `APP-CONVENTION-EMBED` §3's input surface. Distinct from
// `content_site::embed`, which is the SITE convention's inline-directive
// grammar — §3 says that grammar belongs to the consuming convention.
mod embed;
// `APP-CONVENTION-FEED` — the entry, the index and the subscription record.
// Four of its six types; `collection` and `mirror` are not stage 1's.
mod feed;
// Phase 2b — entries, their FEED-R2 detached signatures and the §4 index,
// projected through the same `RootProjector` a site publish uses. Native only,
// because a publisher writes a directory and the browser has none; no CLI verb
// publishes a feed yet.
mod feed_publish;
// The third publish axis's reader — a peer's OWN feed, read off the live tree
// the way `content_site::read` reads their sites. Distinct from `feed_read`
// below, which walks somebody ELSE's signed origin asynchronously.
mod feed_tree;
// …and its inverse: a directory of authored posts written into the tree, the
// feed's `content_site::ingest`. Native-only for the same two reasons.
mod feed_ingest;
// THE list of what enters a publish's projection. Replaces the hardcoded
// two-convention enumeration inside `run_projection`; a fourth convention is a
// row plus an `impl`, and the compiler enforces the obligations.
#[cfg_attr(target_arch = "wasm32", allow(unused))]
mod publish_axes;
// …and the same list read backwards: given an address, which viewer shows it.
// `Action::SpawnWindow` carried a window kind and a peer and no address, so the
// two callers that knew what a reader wanted to look at used a side channel.
mod obtained;
mod open_target;
// `?open=` — a link that opens a window aimed at an address (B-134).
mod open_link;
// …and the question NEITHER of those two answers: given a publisher, what do
// they publish? A registry binding says who and where and nothing about what,
// so the Registry Browser guessed `sites`. Asked of the publisher's own signed
// root, because a verified NO is only available from the party who would have
// had to say yes.
mod publication_probe;
// The consumer half — an author's index walked, their entries fetched, and
// FEED-R4's attribution attached to each one separately. **Not** native-only:
// it split out of `feed_publish` precisely because that gate was hiding a
// synchronous `FeedSource` in a codebase where every real source is async.
mod feed_read;
// The poll-shaped adapter between `feed_read`'s async walk and a synchronous
// `render_dom` — `HttpPollResolver`'s Loading/Ready/Failed shape, reused rather
// than re-designed. Holds nothing durable, so D24 does not engage yet; the
// module doc carries the three-way analysis for when it does.
mod feed_fetch;
// The AUTHORING half — the four verbs that write a feed into your own tree, and
// the whole act on the live road: writing `app/feed/entry` into your tree IS
// publishing, and the static emit is a separate, operational act. Pure planners
// so `make test` gates the decisions on both arms, and so a caller can ask what
// a removal would unbind — which is what `FEED-R21`'s UI obligation needs.
mod feed_body;
mod feed_compose;
// ⭐⭐ **Is my feed public** — the ONE place that answers it (from the share set,
// never a second boolean) and the one place that applies the default, once
// (`B-110`). Since `I-1` a peer following another peer's feed got 403 and no
// product act authored the grant; this is the act.
mod feed_disclosure;
// Who this profile follows — `app/feed/follow` in a flat, APP-scoped registry.
// App-scoped and not window-scoped on purpose: two Feed windows must agree, and
// closing one must not unfollow anybody.
mod feed_follows;
// …and who you read them THROUGH. `feed_route::plan` has taken a gatherer list
// since it shipped and been passed an empty slice, because §6 gives a reader no
// way to LEARN that a gatherer exists. This is the list somebody types — the
// alternative is a viewer that invents its source, which is AP54 with a
// stranger's reading of a third party in the place of their own posts.
mod feed_gatherers;
// The live-transport twin of `feed_fetch`'s origin source: the same `read_feed`
// walk against the peer whose feed it is, over whatever connection reaches them.
// Its module doc carries the measurement that says what "it is just the
// transport" does and does not cover — the short version is that the key space
// really is identical, and the index is a publish artifact the live tree does
// not have, which is why this module implements §4.3 rule 6's fallback.
mod feed_peer;
// Which ways to read one author's feed, and in what order. A PRIORITY LIST, not
// a choice between two transports: a publisher may serve their feed at only one
// of the two, so an empty answer from one leg is not evidence about the other.
// The ordering input a publisher would use to state a preference does not exist
// in the convention — measured, and routed as `A-43`.
mod feed_route;
// §6's gatherer — consume from N sources and PUBLISH the result, which is the
// one act that makes aggregation aggregatable. Carries `D20`'s two closure
// preconditions (byte preservation; author-anchored evidence surviving
// detachment from the author's root) and the two findings building it produced.
mod feed_mirror;
// The SOURCE `feed_mirror` never had: somebody else's published tree, read
// through the real signed consumer, so a gather can be a verb rather than a
// decision. Native-only, and it reads a DIRECTORY — this tree has no native
// HTTP client, which its module doc states first because it bounds the verb.
mod feed_gather;
// `J-4` — the FEED joint fixture's authored input, our computed half, and the
// gates that keep them pinned. Ours to build per `AT-30`; `entity-workbench-go`
// produces against it. Test-only and native-only: it exists to hold our
// `app/feed/*` encoding still for a second implementation, not to ship.
mod feed_joint_fixture;
// Corridor ① — a feed `entity-workbench-go` PUBLISHED, read by our consumer.
// `J-4` above compares two encoders over authored input; this points a real
// publisher at a real reader, which per ADR-0012 is a different class of
// evidence. Cut twice (peer root / `app/feed/`) because that pair is `FEED-14`
// and a single-prefix fixture measures neither rule. Test-only, native-only.
mod crossimpl_feed;
// `B-7` — `app/share/*` bodies from OUR encoder, for entity-workbench-go to
// vendor. The mirror image of `tests/fixtures/crossimpl-go-site/`: every
// fixture in `share.rs`'s 32 gates is authored by the encoder under test, and
// the only cure for that is bytes crossing the boundary.
mod share_crossimpl_fixture;
// Arch's verification ladder, EXECUTED against real published bytes rather
// than restated: what survives detachment from the author's tree. Their §2
// measurement (*"nothing signs individual entities"*) was taken at `d9cc645`
// and our feed publisher landed rung 1 at `faf73cb`, four days later. Test-only
// and native-only — it publishes real projections and deletes them.
mod verification_ladder;
mod percent;
mod format;
#[cfg(feature = "measurement")]
mod frame_counters;
mod i18n;
// The visible outcome of the Offer button — the counterpart of
// `connect_attempt` for the other control that could complete in silence.
mod offer_attempt;
mod pull_attempt;
mod ops;
mod peers;
mod program_host;
#[cfg(target_arch = "wasm32")]
mod peers_worker;
mod late_establish;
mod peer_mode;
mod peer_registry;
mod reach_keeper;
// The one expression of "send the cheapest thing that goes through the full
// dispatch ladder" — shared by `reach_keeper` (be present while disconnected)
// and `wake_probe` (test a belief we hold while connected).
mod peer_probe;
// After a suspend, re-check every connection we believe in instead of waiting
// ~130 s for the keepalive to notice. Feeds the §4.1 machine at step 2.
mod wake_probe;
// Why a peer could not be reached, from our own ICE agent's gathered candidate
// types. `dial_markers`' shape (local, in-flight, in-memory) — NOT a fourth
// liveness store; the kernel owns connection state and this only advises.
mod reachability;
// Which window a `DOM: HIGH REBUILD RATE` warning is about. Native, because
// `src/dom/` is wasm-only and a decision reachable solely through Selenium is
// one `make test` cannot gate.
mod rebuild_attribution;
// Preflight: can this machine reach another machine's peer, and if not which
// half is missing. The pure model + its remedies are native-tested; the
// collector is wasm-only. Read by the Shell's `net` verb.
mod readiness;
mod rendezvous;
mod roster;
mod transport_profiles;
mod window_watch;
mod writer_handle;
mod peer_display;
mod persistence;
mod vault_codec;
mod render_policy;
mod selection;
mod session_config;
mod selection_source;
mod theme_tokens;
mod user_themes;
#[cfg(target_arch = "wasm32")]
mod opfs_cleanup;
#[cfg(target_arch = "wasm32")]
mod idb_cleanup;
mod status_bar;
mod storage_durability;
#[cfg(target_arch = "wasm32")]
mod multitab;
// Bounded network reads — the D23 chokepoint for every boot-path fetch.
mod net;
// THE cache-immutability rule (C15) — one expression, four call sites, pinned
// to tools/cache-policy-vectors.txt. A mis-cached mutable file is a deployment
// nobody can correct for a year. In THIS crate only tests read it; the shipped
// Rust caller is src-tauri's app server, which `#[path]`-includes the rule.
#[cfg(test)]
mod cache_policy;
// C9 — retained shells + /builds.json, the publisher half of rollback (row 10).
// The `builds` verb of the native CLI; nothing in the WASM app reads it.
#[cfg(not(target_arch = "wasm32"))]
mod build_slots;
#[cfg(target_arch = "wasm32")]
mod diagnostics;
#[cfg(target_arch = "wasm32")]
mod watchdog;
mod watchdog_policy;
mod frame_wedge;
mod tree_click;
// `B-93`(2) — the immediate-children listing semantics, and the arm flag that
// says whether this arm could see a directory-shaped child at all.
mod tree_children;
#[cfg(target_arch = "wasm32")]
mod tauri_ipc;
#[cfg(target_arch = "wasm32")]
mod boot_fast_paint;
// The pre-frame-loop boot surface — the observability half of boot audit B-1.
#[cfg(target_arch = "wasm32")]
mod boot_progress;
// Entity Doctor — "do my beliefs still match the world?" (heal-path row 11).
// Both halves are arch-independent and native: `refresh_ledger` is the
// recording seam a failed refresh lands in, and `doctor` is the pure verdict
// logic, so the checks are gated by `make test` and not only through a browser.
mod doctor;
mod refresh_ledger;
mod views;
mod window;
mod window_hydration;
mod window_index;
// Where a new window appears, and the ONE sequence every surface that lists
// windows reads. Pure; it exists because five surfaces disagreed (G2).
mod window_order;
mod window_registry;
mod window_size;
mod windowing_mode;
// The tiled arrangement's pure half — `windowing_mode` decides WHICH
// arrangement, this decides what one looks like. Both native-tested; nothing in
// either touches the DOM.
mod tiling;
// …and the general case underneath it: a desk divided into SLOTS, which exist
// whether or not a window is in one. `tiling` generates parcels; this places
// them. DESIGN-2026-10-26-b.
mod parcel;
// The occupancy half: WHICH window is in which slot, and the verbs that shape
// one desk. `parcel` is geometry and cannot tell an occupied slot from an empty
// one — deliberately. DESIGN-2026-10-26-b §5.3.
mod desk;
// …and the collection: several desks, and THE one decision about where a new
// window goes (fill a slot · divide one · overflow). That rule replaced a
// per-frame generator plus a hidden `authored` bit, which is B-40's fix — the
// deletion of a mode rather than a label for it. DESIGN-2026-10-26-b §5.5.
mod desks;

// Native binary — prints a deprecation message and exits. There is no
// native UI: the active browser path is `make wasm` / `make serve` and
// the active desktop path is Tauri (`make tauri-run`), both of which
// run the WASM frontend. (The legacy native renderer was removed.)
/// Install the native binary's log subscriber. See the call site in [`main`]
/// for why this did not exist and what it cost.
///
/// **Idempotent and never fatal.** `try_init` fails only if something already
/// installed a global subscriber, which on this path means a test harness; a
/// publish must not abort because logging was already configured.
#[cfg(not(target_arch = "wasm32"))]
fn native_logging_init() {
    use tracing_subscriber::{fmt, EnvFilter};
    // Not `RUST_LOG`: this binary runs inside a container whose environment the
    // Makefile owns, and `RUST_LOG` is routinely set for cargo's own benefit.
    let filter = EnvFilter::try_from_env("ENTITY_LOG")
        .unwrap_or_else(|_| EnvFilter::new("warn"));
    // stderr, so a warning never lands inside output a caller is parsing —
    // `publish`'s stdout report is read by `make` targets and by `--verify`.
    let _ = fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .without_time()
        .try_init();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    // There is no native UI, but the native binary IS the headless home for
    // the publish pipeline ([C] — `entity-browser publish [OUT_DIR]`), which
    // needs no browser. Dispatch the verb; bare invocation keeps the
    // deprecation redirect.
    // ⛔⛔ **BEFORE ANY VERB, because without this every `tracing::warn!` on the
    // publish path goes nowhere — and did, for as long as those warnings have
    // existed** (`B-55`, measured 2026-11-02). The wasm app and the worker
    // install `tracing-wasm`; `src-tauri` carries `tracing-subscriber`. This
    // binary, whose entire audience is a publisher at a desk who can still fix
    // what it reports, installed nothing at all — so `apps::ingest`'s warning
    // that *"this bundle names outside hosts and declares no `reach`, so the
    // host will DENY all of them"* was written, correct, and unreachable while
    // five apps shipped with no network.
    //
    // ⚠ **A warning nobody can see is not a weaker enforcement point, it is
    // zero.** It reads in a diff exactly like one that works, which is why this
    // went unnoticed through the session that wrote the warning AND the session
    // that debugged the thing it warns about.
    //
    // Default `warn`: a publish is a human-facing command whose normal output
    // is its own report, so `info` would bury the thing this exists to surface.
    // `ENTITY_LOG` overrides (`ENTITY_LOG=debug`, `ENTITY_LOG=entity_browser=trace`).
    native_logging_init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("publish") {
        return content_site::publish::run(&args);
    }
    // B16 — the naming half. A registry is a static publisher like any other
    // (EXTENSION-REGISTRY §7.4), so it gets its own verb rather than a flag on
    // `publish`: it emits a different subgraph under a DIFFERENT identity, and
    // conflating the two would let one invocation sign both a content tree and
    // the names that point at it.
    if args.first().map(String::as_str) == Some("registry") {
        return content_site::registry_publish::run(&args);
    }
    // C9 — retain this tree's shell as a rollback target and record it in
    // /builds.json. A separate verb because it acts on an ASSEMBLED tree and is
    // the last step, after both halves of `site-dist` have written it.
    if args.first().map(String::as_str) == Some("builds") {
        return build_slots::run(&args);
    }

    eprintln!("entity-browser: there is no native UI build.");
    eprintln!();
    eprintln!("Native commands:");
    eprintln!("  entity-browser publish [OUT_DIR]  — render the site set to static HTML (make site)");
    eprintln!("      [--ingest=<dir>]              — source sites from a content-team render/ emit (disk→tree)");
    eprintln!("      [--published-at=<unix-ms>]    — pin the signed root's `published_at` so the publish is");
    eprintln!("                                      byte-reproducible (committed corpora). §3.3a reads it as");
    eprintln!("                                      \"no earlier than T\": a PAST instant only. Omit for the clock");
    eprintln!("  entity-browser registry OUT_DIR --bind=NAME=PEER_ID@ORIGIN [--bind=...]");
    eprintln!("                                    — emit a static name registry (signed bindings + signed root)");
    eprintln!("      @ORIGIN is REQUIRED           — arch D10: a binding with no transports resolves to a");
    eprintln!("                                      peer-id the consumer has no way to reach");
    eprintln!("      [--ttl-days=N]                — binding lifetime (default 30; a null ttl is not expressible)");
    eprintln!("      [--identity-seed=HEX]         — 32-byte hex; omit to use the durable registry identity");
    eprintln!("      flags take `=`                — `--bind NAME=…` with a space is NOT this flag");
    eprintln!("  entity-browser builds OUT_DIR [--notes=…] [--released-at=…] [--keep=N] [--prune]");
    eprintln!("                                    — retain this tree's shell at /builds/<id>/ and record");
    eprintln!("                                      it in /builds.json, so a bad build has somewhere to");
    eprintln!("                                      fall back TO (row 10 / C9). Run it LAST.");
    eprintln!("      [--min-rollback-index=N]      — advance the anti-rollback floor. Monotone; only for a");
    eprintln!("                                      build that fixes something not safely rollback-able");
    eprintln!("      --prune                       — remove retained shells beyond --keep. NEVER removes an");
    eprintln!("                                      asset a surviving shell names");
    eprintln!("  entity-browser registry OUT_DIR --verify");
    eprintln!("                                    — prove an emitted registry: pointers, signature, walkable closure");
    eprintln!("                                      (use THIS, not `publish --verify` — different durable identity)");
    eprintln!();
    eprintln!("Active build targets:");
    eprintln!("  make wasm       — browser build (DOM)");
    eprintln!("  make tauri-run  — desktop build (DOM in WebView + System backend peer)");
    std::process::ExitCode::FAILURE
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // wasm_bindgen entry handles everything
}

/// Read the configured tracing level for this WASM session.
///
/// Resolution order, first match wins:
/// 1. URL param `?log=<level>` — ephemeral, scoped to this tab.
/// 2. localStorage `entity_log_level` — sticky across reloads;
///    set via DevTools (`localStorage.setItem('entity_log_level','debug')`).
/// 3. Compile-time default: `INFO` for release, `DEBUG` for `cargo build`
///    without `--release` (so live dev still shows debug! lines).
///
/// `tracing_wasm` defaults to `TRACE`, which floods the console with
/// `peers_worker::dispatch_write` trace lines during normal use; this
/// fn imposes the saner default and provides the override knob.
#[cfg(target_arch = "wasm32")]
fn configured_log_level() -> tracing::Level {
    let default = if cfg!(debug_assertions) {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    if let Some(level) = log_level_from_url() {
        return level;
    }
    if let Some(level) = log_level_from_local_storage() {
        return level;
    }
    default
}

#[cfg(target_arch = "wasm32")]
fn parse_log_level(s: &str) -> Option<tracing::Level> {
    match s.to_ascii_lowercase().as_str() {
        "trace" => Some(tracing::Level::TRACE),
        "debug" => Some(tracing::Level::DEBUG),
        "info" => Some(tracing::Level::INFO),
        "warn" | "warning" => Some(tracing::Level::WARN),
        "error" => Some(tracing::Level::ERROR),
        // `off` isn't a tracing::Level, but treat it as max-suppression.
        // We map it to ERROR which is the loudest gate this app exposes.
        "off" => Some(tracing::Level::ERROR),
        _ => None,
    }
}

#[cfg(target_arch = "wasm32")]
fn log_level_from_url() -> Option<tracing::Level> {
    let window = web_sys::window()?;
    let search = window.location().search().ok()?;
    let q = search.trim_start_matches('?');
    for pair in q.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("log") {
            return parse_log_level(parts.next().unwrap_or(""));
        }
    }
    None
}

#[cfg(target_arch = "wasm32")]
fn log_level_from_local_storage() -> Option<tracing::Level> {
    let window = web_sys::window()?;
    let storage = window.local_storage().ok().flatten()?;
    let raw = storage.get_item("entity_log_level").ok().flatten()?;
    parse_log_level(&raw)
}

/// Read the `?worker=` URL param as an override of capability-based
/// mode selection. `Some(true)` forces Worker, `Some(false)` forces
/// Direct, `None` defers to capability detection.
///
/// Accepted forms:
/// - `?worker`, `?worker=`, `?worker=1`, `?worker=true` → `Some(true)`
/// - `?worker=0`, `?worker=false` → `Some(false)`
/// - any other value or param absent → `None`
/// True when the URL requests the L1 System Recovery console
/// (`?systemrecovery=1` or bare `?systemrecovery`). The read-only recovery UI
/// is rendered by a first-script in `index.html`; this lets `start()` yield the
/// page to it instead of booting the peer — the BIOS must work even when the
/// app can't. Mirrors the JS detection (`window.__ENTITY_RECOVERY__`).
#[cfg(target_arch = "wasm32")]
fn system_recovery_requested() -> bool {
    let Some(window) = web_sys::window() else { return false };
    let Ok(search) = window.location().search() else { return false };
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("systemrecovery") {
            return matches!(parts.next(), None | Some("") | Some("1") | Some("true"));
        }
    }
    false
}

/// `?boot=inline` — the PRE-2026-09-02 order: run the deployment-document half
/// of the boot before the frame loop exists.
///
/// **The two-phase order is the default now and there is no product trade left
/// to pick.** The flag it replaced (`?boot=twophase`, default off) existed
/// because deferring phase 2 was believed to cost a visible flicker — the first
/// frames rendering against a not-yet-reconciled config. That cost was an
/// artifact of taking the boot surface down at the rAF arm; it is not inherent
/// to the ordering. The surface now comes down when phase 2 finishes
/// ([`crate::boot_progress`]), so the user sees the same single transition they
/// always did, while the frame loop — and with it the watchdog and the recovery
/// hatch — is live underneath the whole application tier.
///
/// So this flag is not an experiment and nothing is expected to set it. It is
/// kept for two uses: an **escape hatch** if the deferred order is ever
/// implicated in an incident, and the **control** the row-8 gate compares
/// against, which needs the old order reachable on the same build to be able to
/// tell a deferred boot from a fast one.
///
/// Accepts `?boot=inline` only — an unrecognised `?boot=` value is *not* a
/// silent opt-out (a typo must land on the shipped order).
#[cfg(target_arch = "wasm32")]
fn boot_inline_requested() -> bool {
    let Some(window) = web_sys::window() else { return false };
    let Ok(search) = window.location().search() else { return false };
    search
        .trim_start_matches('?')
        .split('&')
        .any(|pair| pair == "boot=inline")
}

/// `?app-host=<program>` — the stripped-startup "L5 app" boot mode: boot minimal
/// inside a sandboxed iframe and run one compute program behind the entity-apps
/// ③α boundary (see [`crate::app_host`]). Returns the requested program id, or
/// `None` for a normal boot. Empty (`?app-host` / `?app-host=`) is treated as
/// absent, not a program named "".
#[cfg(target_arch = "wasm32")]
fn app_host_program() -> Option<String> {
    let window = web_sys::window()?;
    let search = window.location().search().ok()?;
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("app-host") {
            return parts.next().filter(|p| !p.is_empty()).map(str::to_string);
        }
    }
    None
}

#[cfg(target_arch = "wasm32")]
fn worker_url_override() -> Option<bool> {
    let window = web_sys::window()?;
    let search = window.location().search().ok()?;
    let q = search.trim_start_matches('?');
    for pair in q.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("worker") {
            return match parts.next() {
                Some("1") | Some("true") | Some("") | None => Some(true),
                Some("0") | Some("false") => Some(false),
                _ => None,
            };
        }
    }
    None
}

/// Frozen-frame watchdog config from `?watchdog=…`. Returns the stall
/// threshold in ms, or `None` when disabled. Default: on at 5000ms (cheap —
/// one heartbeat/sec). `?watchdog=0` disables; `?watchdog=<n>` sets the
/// threshold (used by the e2e to force a detectable stall quickly).
#[cfg(target_arch = "wasm32")]
fn watchdog_threshold_ms() -> Option<u32> {
    const DEFAULT_MS: u32 = 5000;
    let Some(window) = web_sys::window() else {
        return Some(DEFAULT_MS);
    };
    let Ok(search) = window.location().search() else {
        return Some(DEFAULT_MS);
    };
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("watchdog") {
            return match parts.next() {
                Some("0") | Some("false") => None,
                Some("1") | Some("true") | Some("") | None => Some(DEFAULT_MS),
                Some(n) => n.parse::<u32>().ok().filter(|&n| n >= 500).or(Some(DEFAULT_MS)),
            };
        }
    }
    Some(DEFAULT_MS)
}

/// Whether a detected freeze surfaces the user-facing reload banner. **Off by
/// default** — the freeze is always logged to the diagnostics sink; the banner
/// is an opt-in (`?watchdog-banner=1`) for debugging / the e2e, so normal use
/// never gets an alarming prompt for a recoverable hitch.
#[cfg(target_arch = "wasm32")]
fn watchdog_banner_enabled() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(search) = window.location().search() else {
        return false;
    };
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("watchdog-banner") {
            return matches!(parts.next(), Some("1") | Some("true") | Some("") | None);
        }
    }
    false
}

/// How long the frame loop may run without rendering before the shell is told
/// (`frame_wedge`). Default [`frame_wedge::WEDGE_MS`].
///
/// `?framewedge=<ms>` lowers it — **a test affordance, not a knob**, the same
/// shape and the same reason as `?deadinstance=<n>` and `?bootstall=`: without
/// it the branch that matters needs a real ten-second wedge to reach and would
/// ship untested. Nothing in the product sets it. The frame floor stays
/// load-bearing at any threshold ([`frame_wedge::min_frames_for`]), so a lowered
/// bar cannot pass a gate the mechanism would fail.
///
/// Floored at 100 ms: below that the derived frame floor is its own minimum and
/// the threshold stops being the thing under test.
#[cfg(target_arch = "wasm32")]
fn frame_wedge_threshold_ms() -> f64 {
    let Some(window) = web_sys::window() else {
        return frame_wedge::WEDGE_MS;
    };
    let Ok(search) = window.location().search() else {
        return frame_wedge::WEDGE_MS;
    };
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("framewedge") {
            return parts
                .next()
                .and_then(|n| n.parse::<f64>().ok())
                .filter(|&n| n >= 100.0)
                .unwrap_or(frame_wedge::WEDGE_MS);
        }
    }
    frame_wedge::WEDGE_MS
}

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let level = configured_log_level();
    let mut builder = tracing_wasm::WASMLayerConfigBuilder::new();
    builder.set_max_level(level);
    tracing_wasm::set_as_global_default_with_config(builder.build());
    let wasm_start_ms = perf_now();
    let html_parsed_to_wasm_start_ms = perf_mark_age("html-parsed").unwrap_or(-1.0);
    tracing::info!(
        boot_phase = "wasm_start",
        wasm_start_ms,
        html_parsed_to_wasm_start_ms,
        "WASM init: panic hook + tracing ready (cold-start timing)"
    );
    tracing::info!(level = %level, "WASM init: tracing level set");
    crate::monitor::alloc::arm_from_url();
    crate::persistence::configure_idb_store();

    // C5 — say which build this is, as early as anything can be said.
    //
    // Placement is the point: this sits immediately after the logger and BEFORE
    // the recovery yield, the peer-host selection and `boot_load`, so a session
    // that dies anywhere later still has a line naming the build it died on.
    // Until this existed the application could not report its own version at all
    // (`grep -rn "entity-build" src/` → 0), which meant a bug report could not
    // identify one and "are these two domains running the same code" was only
    // answerable by curling them from outside.
    //
    // Both identities, because they answer different questions: the commit
    // resolves against `git log`, the bundle hash compares across deployments —
    // and two docs-only commits produce byte-identical output, so the commit
    // alone cannot tell you two domains match. Measured: they did.
    {
        let id = crate::build_id::current();
        tracing::info!(
            commit = ?id.commit,
            bundle = ?id.bundle,
            "WASM init: build {}",
            id.describe()
        );
    }

    // L1 System Recovery (?systemrecovery=1): the recovery first-script in
    // index.html has taken over the page with a read-only storage inventory.
    // Yield to it — do NOT boot the peer / rAF loop. Recovery is a JS-only BIOS
    // that must remain usable even when the app can't boot, so this returns
    // before any storage open or peer spawn. (The script renders independently;
    // this just stops the app from fighting it for the DOM.)
    if system_recovery_requested() {
        tracing::warn!(
            "?systemrecovery=1 — skipping WASM boot; System Recovery (L1) owns the page"
        );
        return Ok(());
    }

    // Stripped-startup "L5 app" boot (?app-host=<program>): boot minimal as a
    // compute-program payload behind the entity-apps ③α boundary — NO
    // window-manager, NO peer roster, NO durable storage. Branch before any of
    // that machinery (theme install, fast-paint, peer host-mode selection). The
    // embedding host owns the page chrome; we own only this iframe's document.
    if let Some(program) = app_host_program() {
        tracing::info!(program = %program, "?app-host — stripped app-host boot");
        return app_host::run(&program).await;
    }

    // The loading indicator STAYS UP until boot phase 2 hands the page over
    // (`boot_progress::surface_down()`, below — NOT the rAF arm, which is a
    // separate signal since the two-phase split). It used to be hidden right here —
    // before peer construction and before `boot_load`'s ~14 awaits — which,
    // with `boot_fast_paint` disabled for the site-surface consolidation, left
    // the page **blank** for the whole application-tier boot and took the
    // always-visible "Open System Recovery" hatch down with it. Boot audit §2:
    // *bounded is not the same as observable*. See `boot_progress`.
    boot_progress::step("starting");

    // DOM-only mode — set CSS class.
    dom::util::set_mode_class("mode-dom", "DOM");
    tracing::info!("WASM init: DOM mode set, creating app");

    // Theming: install the `:root` custom-property block BEFORE first paint
    // (fast-paint / DOM render below) so every `var(--token)` resolves from
    // frame one — no flash. `boot_choice()` reads the localStorage mirror
    // (written on every theme change) so a non-default theme survives reload
    // without a dark flash; the durable tree record reconciles once peers boot.
    theme_tokens::install_root(&theme_tokens::boot_choice());
    // Site-overlay appearance (`--site-*`): a SECOND, independent layer. `"site"`
    // (the default) injects nothing — the overlay's own palette renders via the
    // CSS fallbacks; `"system"` / a strict theme override its colors. Installed
    // before fast-paint so a configured override doesn't flash.
    theme_tokens::install_site_root(&theme_tokens::site_appearance_boot_choice());

    // i18n P0: drive `lang`/`dir` from the persisted/detected locale BEFORE
    // fast-paint, the twin of `install_root` above. `boot_choice()` reads the
    // localStorage mirror (written on every language change), else detects from
    // `navigator.language` — so an RTL locale lays out correctly from frame one
    // (no LTR flash) even before any string is translated. Sets `dir` on BOTH
    // the shadow host (`#dom-layer`) and `<html>` (i18n::install_lang_dir).
    i18n::apply(&i18n::boot_choice());

    // Boot-closure cut 2c: Phase-1 fast paint. For a content-site deployment
    // (remote home + boots-into-site), paint the home over HTTP into
    // `#site-layer` NOW, racing the heavy peer boot below — so the startup
    // page shows immediately instead of empty chrome while the boot worker
    // spawns + replays OPFS. Fire-and-forget, read-only, safe-fallback; the
    // live overlay re-renders the same page from the same code once up (cut
    // 2a points it at the same home). No-op unless configured + enabled.
    boot_fast_paint::maybe_paint_home();

    // Peer host-mode selection. The **default is the main-thread IndexedDB
    // system peer** (Direct arm) — it is always available, holds the durable
    // roster + config, and is what makes the roster readable BEFORE any data
    // peer spawns (the Brick-4 boot-flip). Worker+OPFS is now **opt-in** for
    // heavy data peers / explicit testing:
    //   - `?worker=1` (or `=true`, `=`, bare `?worker`) → force Worker.
    //   - `?worker=0` (or `=false`) → force Direct/IDB.
    //   - absent → Direct/IDB (the system-peer default).
    // If Worker is selected but spawn/init fails, log and fall back to Direct
    // so the page doesn't blank-window on unsupported runtimes (e.g. WebKitGTK
    // ≤ 2.52 worker-OPFS gap).
    let caps = capabilities::Capabilities::detect();
    let override_worker = worker_url_override();
    // Tauri's WebView (WebKitGTK ≤ 2.52) lacks WorkerNavigator.storage, so
    // worker-mode OPFS init HARD-FAILS there — it does NOT silently
    // in-memory. `OpfsStore::open` returns `OpfsError::Unavailable`,
    // `build_async()` propagates `Err`, the worker host posts
    // `Response::Init { Some(err) }` (never Ready), `new_wasm_worker()`
    // errors, and the `Err` branch below falls to Direct + an honest banner.
    // We force Direct in Tauri *preemptively* only to skip that wasted
    // failed-worker round-trip and give a consistent in-memory tree. (The
    // Ready handshake's `opfs_active` reports the real backend, but isn't
    // needed for this decision — the failure is already observable as the
    // Init error. Routing Tauri persistence to the native peer over IPC is
    // the real durability answer, deferred.) Browser deployments are
    // unaffected: worker OPFS either comes up durable or errors → banner.
    // See WORKER-MODE-LIVING-DOC §3.6.
    let in_tauri = tauri_ipc::is_tauri();
    // Default = Direct/IDB (the main-thread system peer). Worker only when
    // explicitly requested via `?worker=1`. `caps`/`in_tauri` are retained for
    // the diagnostic log + the worker-capability note, but no longer pick the
    // default — the system-peer-on-IDB posture is uniform across runtimes.
    let try_worker = override_worker.unwrap_or(false);
    let _ = (in_tauri, caps.prefers_worker());
    tracing::info!(
        ?caps,
        ?override_worker,
        in_tauri,
        try_worker,
        "WASM init: peer host mode selection"
    );

    // Multi-tab single-writer guard (sprint #1, TRIAGE §4.1; UNIFIED on the
    // system-seed id, design §9 step 2). Both durable arms contend for a
    // shared per-origin resource — Worker mode for the exclusive OPFS sync
    // handle on `workers/{primary}`, the Direct arm for the IDB database
    // `entity-peer-{system_id}` (which, UNLIKE OPFS, has no exclusivity
    // backstop → silent last-writer-wins corruption). We elect a single
    // leader with ONE Web Lock keyed on the system-seed id, computed (and
    // generated-if-absent) cheaply from localStorage BEFORE any store opens
    // ("elect-then-open"). Using the same key on both arms means a tab elects
    // exactly one leader regardless of which arm it lands on, and even tab 1's
    // FIRST boot holds the lock (system_seed_id generates the seed) — closing
    // the fresh-profile window where two tabs both went durable. A secondary
    // stays ephemeral *intentionally* and says so, instead of letting the
    // second store open fail and silently downgrade (the data-loss papercut).
    // ⛔ B-160: the seed's durable keep is reconciled FIRST, so the lock key,
    // the database name and the primary all derive from the settled seed.
    boot_progress::step("checking identity");
    persistence::settle_system_seed().await;
    // ⛔ B-162: likewise the created peers' key vault, before boot reads it.
    persistence::settle_peer_vault().await;
    let multitab_key = persistence::system_seed_id();
    let multitab_secondary = if try_worker {
        multitab::detect_secondary(&multitab_key).await
    } else {
        false
    };
    let try_worker = try_worker && !multitab_secondary;

    // ⛔ Gate 12: a profile a newer build saved is REFUSED here, on both arms
    // and under Tauri, before anything opens it (`DESIGN-2026-11-16-b` §4).
    boot_progress::step("checking storage");
    if let Some(found) = storage_durability::newer_profile(&multitab_key).await {
        storage_durability::refuse_newer_profile(found);
        return Ok(());
    }

    use storage_durability::BootStorageStatus;
    boot_progress::step("opening storage");
    let (app, boot_plan, storage_status) = if try_worker {
        match app::EntityApp::new_wasm_worker().await {
            Ok((app, plan)) => (app, plan, BootStorageStatus::DurableWorker),
            Err(err) => {
                // C5b: the silent Worker→Direct downgrade orphans the durable
                // OPFS tree and looks wiped. Warn loudly and flag the banner.
                tracing::warn!(
                    error = ?err,
                    "worker bootstrap failed; falling back to Direct mode — the \
                     durable OPFS tree (if any) is inaccessible this session"
                );
                // Worker failed: do NOT also open the IDB primary — the
                // orphaned-OPFS interaction + shared-db concerns make the
                // durable IDB path its own follow-up. Keep ephemeral here.
                let (app, _, plan) = app::EntityApp::new_wasm(false).await;
                (app, plan, BootStorageStatus::DowngradedToDirect)
            }
        }
    } else if multitab_secondary {
        // Owned by another tab — Direct (in-memory) on purpose, with a
        // specific banner so it isn't mistaken for storage eviction.
        // Secondary tab must NOT open the shared IDB primary (last-writer-
        // wins race, design §9 multi-tab) — stay ephemeral on purpose.
        let (app, _, plan) = app::EntityApp::new_wasm(false).await;
        (app, plan, BootStorageStatus::SecondaryTabEphemeral)
    } else {
        // The clean Direct boot (`?worker=0`, no worker support, Tauri
        // WebView): the primary is IDB-durable, and IDB has no exclusivity
        // backstop (see the unified-key comment above), so we run the same
        // Web-Lock election here keyed on the same `multitab_key`. Only the
        // try_worker arm ran the election above; this arm runs it now.
        let direct_secondary = multitab::detect_secondary(&multitab_key).await;
        if direct_secondary {
            // Another tab owns the durable IDB peer — stay ephemeral on
            // purpose (do NOT open the shared db) with the specific banner.
            let (app, _, plan) = app::EntityApp::new_wasm(false).await;
            (app, plan, BootStorageStatus::SecondaryTabEphemeral)
        } else {
            // Leader (or single tab): make the primary IDB-durable.
            // `idb_active` picks the honest banner — durable when IDB came up,
            // ephemeral if it didn't.
            let (app, idb_active, plan) = app::EntityApp::new_wasm(true).await;
            let status = if idb_active {
                BootStorageStatus::DurableDirectIdb
            } else {
                BootStorageStatus::EphemeralDirect
            };
            (app, plan, status)
        }
    };
    // D13 honesty: which peer-host arm actually booted (the default is now the
    // main-thread IDB system peer). A grep target for the e2e + ops triage.
    tracing::info!(?storage_status, "boot: peer host arm selected");
    // C5c: honest "not saved" banner for the in-memory modes (no-op for
    // durable Worker mode; suppressed under Tauri — separate persistence story).
    storage_durability::show_storage_banner(storage_status, in_tauri);
    // And the *other* honesty banner, one layer under storage: an origin the
    // browser will not let us do WebRTC or OPFS on. Deliberately after the
    // storage one — when both apply, the origin is the cause and reads better
    // second, next to the symptom it explains. Both are `Some`-id'd and
    // idempotent, so they stack rather than replace.
    readiness::warn_if_insecure_origin();
    // And the one that is total rather than partial: with no `RTCPeerConnection`
    // this session cannot connect to another peer at all, in either direction,
    // while everything up to and including `meet` keeps working. Same banner
    // mechanism, same reason — a precondition that fails on a user's machine
    // owes a surface, not a row in a preflight nobody opens.
    readiness::warn_if_no_webrtc_api();

    // C5a + C5d: ask for persistent (non-evictable) storage for this origin,
    // then make Worker mode honest about the result. persist() is
    // origin-scoped (covers the workers' OPFS + the localStorage keypair) and
    // worth requesting in every mode. But the grant can be DENIED (Firefox
    // prompt → "no"; Chrome/Safari engagement heuristic on a first visit), and
    // without it even the durable Worker+OPFS default is evictable (Safari ITP
    // ~7d / cross-engine LRU). So in DurableWorker mode, if the grant didn't
    // land, surface the soft "saved but evictable" banner (D16 honesty). Other
    // modes already carry their own banner above. Spawned (not blocking boot);
    // FF's prompt appears a beat after first paint, which is fine.
    {
        // Both durable arms — Worker+OPFS and Direct+IDB — are evictable until
        // the origin is granted persistent storage; if the grant didn't land,
        // the soft "saved but evictable" note applies to both (D16 honesty).
        // Suppressed under Tauri (separate persistence story; WebKitGTK IDB
        // durability not yet verified). Other modes carry their own banner above.
        let durable_evictable = matches!(
            storage_status,
            BootStorageStatus::DurableWorker | BootStorageStatus::DurableDirectIdb
        );
        wasm_bindgen_futures::spawn_local(async move {
            let granted = storage_durability::request_persistent_storage().await;
            if durable_evictable && !in_tauri && granted != Some(true) {
                storage_durability::show_evictable_banner();
            }
        });
    }
    tracing::info!("WASM init: app created, starting rAF loop");

    // Sprint #3: frozen-frame watchdog. A tiny off-main-thread worker watches
    // the rAF heartbeat and, if the UI stops rendering past the threshold,
    // records the freeze in the in-app diagnostics sink (#4). Cheap (one
    // beat/sec); `?watchdog=0` disables. The user-facing reload BANNER is
    // opt-in (`?watchdog-banner=1`) — off by default so a recoverable stall
    // doesn't pop an alarming prompt during normal use; the log is the value.
    if let Some(threshold) = watchdog_threshold_ms() {
        watchdog::install(threshold, watchdog_banner_enabled());
    }

    let app = std::rc::Rc::new(std::cell::RefCell::new(app));

    // ---- Boot phase 2: the deployment-document half. -----------------------
    //
    // Heal-path row 8 / `AUDIT-BOOT-PATH-2026-08-27` §4. Phase 1 ran inside the
    // constructor and resolved everything already durable — the session config,
    // the window index, the persisted location. Phase 2 is the part that depends
    // on `/entity-deployment.json`, and it is **deferred by default since
    // 2026-09-02**: it runs behind a live frame loop, so an application-tier step
    // that stalls or panics costs a late config instead of a page that never
    // paints.
    //
    // `?boot=inline` restores the old order as an escape hatch and as the gate's
    // control; see `boot_inline_requested`. Nothing in the product sets it.
    //
    // **The boot surface does not come down here.** It comes down when phase 2
    // finishes, so the user still sees exactly one transition and the deferral
    // costs no flicker — see `boot_progress`, which owns that hand-over and
    // bounds it.
    let inline = boot_inline_requested();
    let mut deferred_plan = None;
    if inline {
        // The network read is awaited holding NO borrow even on the inline path.
        // It costs nothing here (no loop is running yet) and it keeps ONE call
        // shape: the borrow discipline the deferred path depends on is exercised
        // by this branch too, rather than living only down the path the control
        // never runs.
        let read = app::EntityApp::boot_document_read().await;
        app.borrow_mut().boot_phase2(boot_plan, read).await;
    } else {
        deferred_plan = Some(boot_plan);
    }

    // requestAnimationFrame loop.
    let callback: std::rc::Rc<std::cell::RefCell<Option<Closure<dyn FnMut()>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let callback_clone = callback.clone();
    let app_clone = app.clone();

    // Owned by the closure, so the run of skipped frames is per-loop state and
    // not a global — there is exactly one rAF loop, and a thread-local would
    // invite a second caller the invariant does not hold for.
    let mut wedge = frame_wedge::WedgeTracker::new(frame_wedge_threshold_ms());

    *callback_clone.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        // C1 (rAF panic-resilience, D13/AP3): schedule the NEXT frame
        // FIRST, before running frame(). A panic in frame() that started
        // this whole arc (Content Site arm-split, 00016bb) froze the app
        // precisely because the reschedule used to come *after* frame() —
        // a panic skipped it and the loop died. Rescheduling first means
        // the loop survives a frame panic regardless of panic strategy.
        if let Some(w) = web_sys::window() {
            if let Some(ref cb) = *callback.borrow() {
                w.request_animation_frame(cb.as_ref().unchecked_ref()).ok();
            }
        }

        let frame_start = js_sys::Date::now();
        #[cfg(feature = "measurement")]
        frame_counters::frame_start();
        // Contain a frame() panic so the unwind doesn't escape the rAF
        // callback. Under the release `panic = "unwind"` profile this
        // catches cleanly — the RefCell borrow guard drops (destructors
        // run), so the next frame can borrow again and the app recovers.
        // Under panic=abort (dev) it's a passthrough; the reschedule above
        // is the backstop. Also guards RefCell double-borrow.
        //
        // Returns whether a frame actually RENDERED, which is the variable both
        // detectors below turn on — see the heartbeat's comment in the `Ok` arm.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match app_clone.try_borrow_mut() {
                Ok(mut app) => {
                    app.frame();
                    // Frozen-frame watchdog heartbeat (#3). **Posted from INSIDE
                    // the successful-borrow arm, after the frame rendered, and
                    // that position is the whole correctness of the detector.**
                    //
                    // It used to be posted above this `match`, under a comment
                    // claiming "a frame that then stalls stops the beats and is
                    // detected." That is true of a frame blocking *inside*
                    // `frame()` and **false for a FRAME SKIP**, where the borrow
                    // fails, this callback returns immediately and the next beat
                    // fires right on schedule — so the watchdog measured *rAF is
                    // firing* rather than *the app is rendering*, and a
                    // permanently wedged app beat healthily for ever (B-16,
                    // 2026-09-22: a field-reported dead tab that no detector
                    // named). From here the heartbeat means **a frame rendered**,
                    // so both freezes stop it: a stall inside `frame()` (the
                    // beat never arrives) and a wedge (this arm never runs).
                    //
                    // Throttled to ~1 Hz internally — cheap. No-op when disabled.
                    watchdog::beat();
                    true
                }
                Err(_) => {
                    tracing::error!("FRAME SKIP — app RefCell already borrowed");
                    false
                }
            }
        }));
        if outcome.is_err() {
            // The panic hook already logged the message + backtrace.
            tracing::error!(
                "FRAME PANIC — frame() panicked; rAF loop continues (next frame \
                 already scheduled). See the panic above."
            );
        }

        // Consume the `FRAME SKIP` signal instead of only printing it (B-16).
        // A wedge — a borrow held across an await that never resolves — makes
        // every frame take the `Err` arm for ever: nothing repaints, no event is
        // handled, scrolling still works, and before this the only trace was
        // thousands of log lines nobody was reading. `frame_wedge` decides when
        // that run has gone on long enough to tell somebody, and the shell draws
        // it (a banner rendered by `frame()` would be rendered by the thing that
        // is wedged).
        //
        // **A FRAME PANIC is deliberately neither.** It is a different fault with
        // its own line above, and the borrow succeeded — so counting it here
        // would put "the app stopped rendering" over a frame that rendered and
        // then panicked. A *repeating* frame panic is a real gap and is NOT this
        // one: with `panic = "unwind"` it is caught here and never reaches the
        // dead-instance detector either (BACKLOG B-16, named there as uncovered).
        match outcome {
            Ok(true) => {
                if let Some(r) = wedge.on_frame_rendered(frame_start) {
                    // Only a run we ANNOUNCED gets a correction. Every cold boot
                    // produces short runs; telling the shell about those would
                    // turn the deferred apply into a notification.
                    if r.was_reported {
                        tracing::warn!(
                            wedge_ms = r.ms,
                            frames = r.frames,
                            "the app is rendering again after a reported wedge — \
                             whatever held the app borrow has resolved"
                        );
                        frame_wedge::report_recovered(r.ms, r.frames);
                    }
                }
            }
            Ok(false) => {
                if let frame_wedge::WedgeVerdict::Wedged { ms, frames } =
                    wedge.on_frame_skipped(frame_start)
                {
                    frame_wedge::report(ms, frames);
                }
            }
            Err(_) => {}
        }

        let frame_elapsed = js_sys::Date::now() - frame_start;
        // System Monitor: one frame's start and cost. A `Cell` read when no
        // monitor is open.
        monitor::sampler::note_frame(frame_start, frame_elapsed);
        #[cfg(feature = "measurement")]
        frame_counters::frame_end_and_log(frame_elapsed);
        if frame_elapsed > 50.0 {
            tracing::error!(
                elapsed_ms = frame_elapsed,
                "FRAME STALL — frame() took >50ms"
            );
        }
    }) as Box<dyn FnMut()>));

    // Kick off the first frame.
    if let Some(ref cb) = *callback_clone.borrow() {
        web_sys::window()
            .unwrap()
            .request_animation_frame(cb.as_ref().unchecked_ref())
            .ok();
    }

    // The frame loop is live from here — the app is rendering BEHIND the boot
    // surface. This is `boot_progress`'s ONE structural signal and it is what
    // makes the application tier non-fatal: past this line a phase-2 step that
    // stalls, panics or hangs has a live frame loop, an installed watchdog and a
    // reachable recovery hatch under it. It also arms the hold failsafe, so the
    // surface comes down in bounded time even if phase 2 never reports back.
    //
    // It does NOT take the surface down. The startup surface is decided in phase
    // 2 — behind the deployment document and the supersession adoption, which is
    // a data dependency, not a preference — so painting a guessed surface here
    // and correcting it a moment later is precisely the flicker. See
    // `boot_progress`'s module note.
    boot_progress::frame_loop_live();

    let boot_ms = perf_now() - wasm_start_ms;
    tracing::info!(
        boot_phase = "rafloop_armed",
        boot_ms,
        "Frame loop started (cold-start timing)"
    );

    // The deferred half — the shipped order. Spawned AFTER `frame_loop_live()`,
    // which is the property itself and not a formality: phase 2 runs with a live
    // frame loop behind it, so its worst outcome is a config that never arrives
    // rather than an app that never starts.
    //
    // The document read holds no borrow. The apply that follows takes
    // `borrow_mut()` and holds it across its LOCAL tree awaits — a stated bound,
    // not an oversight: `FRAME SKIP` names it in the log if it ever gets long,
    // and removing it means giving the phase-2 helpers an owned handle instead of
    // `&Peers` (`boot_phase2`'s doc comment says what that costs).
    //
    // **The hand-over is an RAII guard, not a line at the end (AP44).** A
    // `surface_down()` call in the tail is only reached when phase 2 returns
    // normally, and the two cases that most need the page handed over are the
    // ones that do not return normally: an application-tier panic unwinding out
    // of an await, and an early return added later by someone who did not have
    // this rule in their head. `HandOver` drops on every one of those paths and
    // reports which it was. The failsafe in `boot_progress` is still the outer
    // bound; this is what keeps the ordinary and the panicking boot from both
    // waiting it out.
    if let Some(plan) = deferred_plan {
        let app_phase2 = app.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut handover = boot_progress::HandOver::pending();
            tracing::info!(
                "boot phase 2: DEFERRED — the frame loop is live; the deployment \
                 document is being read behind the boot surface"
            );
            let read = app::EntityApp::boot_document_read().await;
            app_phase2.borrow_mut().boot_phase2(plan, read).await;
            handover.completed();
        });
    } else {
        // The `?boot=inline` control: phase 2 already ran, above, before the loop
        // existed. Nothing is pending, so hand the page over now.
        boot_progress::surface_down("phase 2 inline");
    }

    // C7 — watch for a newer build. **One call site, outside the boot-order
    // branch above**, because nothing here depends on phase 2's result: it
    // compares this page's bundle id against the shell a reload would deliver,
    // and both are available the moment the document is. Arming it inside each
    // arm would be two places to remember, which is AP44 for the sake of
    // symmetry it does not need. The first check is one interval away, so it
    // never competes with phase 2's own bounded read on a slow origin.
    build_update::arm();

    // ── `?framestall=<ms>` — a REAL wedge, on purpose ───────────────────────
    //
    // **A test affordance, not a knob. Nothing in the product sets it, and it
    // is the only way any gate can reach the mechanism below it.** Same shape
    // and same justification as `?bootstall=`, `?boothold=`, `?deadinstance=`
    // and `?rebuildrate=0`.
    //
    // It reproduces B-16's defect exactly rather than imitating it: a
    // `spawn_local`'d task that takes the app borrow and then **awaits while
    // holding it**, which is the one shape `app.rs` names as *"the `FRAME SKIP`
    // blank page"*. Every frame for its duration takes the rAF loop's `Err` arm.
    //
    // **Why it has to exist.** The shell reporter can be gated by calling
    // `__ENTITY_REPORT_WEDGE__` synthetically, and the decision logic is gated
    // natively — but neither of those can see the two things that only a real
    // wedge produces: that `frame_wedge` is actually *wired into* the loop's
    // `Err` arm, and that the watchdog's heartbeat now stops when the app stops
    // rendering. The pre-existing `watchdog_detects_a_stalled_frame` gate blocks
    // the main thread synchronously, so its beats stop whichever side of the
    // borrow the beat sits on — **it passes identically before and after the fix
    // and therefore measures nothing about it.** Without this affordance the
    // heartbeat's position is unfalsifiable, and an unfalsifiable fix to a
    // detector is how the watchdog got into this state in the first place.
    //
    // **Bounded, by construction.** The borrow is released when the await
    // returns, so the app recovers and the recovery path is exercised too. A
    // never-ending version would be a brick with a query string.
    #[cfg(target_arch = "wasm32")]
    if let Some(ms) = frame_stall_requested() {
        let app_for_stall = app.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // Let boot settle: phase 2 holds the borrow itself, so a wedge
            // overlapping it would measure that stated bound rather than this —
            // and `borrow_mut()` panics rather than waits, so overlapping it is
            // a crash, not a slow test.
            //
            // ⭐ **This was briefly raised to 5000 ms, and the reason it is back
            // to 1500 is the useful part.** At 1500 ms the affordance produced a
            // real wedge that the watchdog detected and reported — and
            // `classify_freeze_report` then discarded as `ResumeRace`, because
            // `last_resume_ms` was seeded to `Date.now()` at install, so
            // `RESUME_GRACE_MS` covered the first 4 s of every session: a window
            // in which nothing had resumed. **Raising the settle made the gate
            // pass and would have buried the finding.** The seeding was fixed
            // instead (`watchdog_policy::ms_since_resume`), so this number means
            // only what it says again.
            dispatch_handle::delay_ms(1_500).await;
            tracing::error!(
                stall_ms = ms,
                "?framestall= — DELIBERATELY holding the app borrow across an await. \
                 This is a test affordance reproducing B-16; the app will stop \
                 rendering until it releases."
            );
            let _held = app_for_stall.borrow_mut();
            dispatch_handle::delay_ms(ms).await;
        });
    }

    Ok(())
}

/// `?framestall=<ms>` — hold the app borrow across an await for `<ms>`, which
/// wedges the frame loop for exactly that long. **A test affordance; nothing in
/// the product sets it.** See the call site for why a gate cannot reach this
/// mechanism any other way.
///
/// Capped at 60 s. The cap is not politeness: it keeps the affordance a
/// *bounded* self-wedge, so the worst a stray query string can do is a tab that
/// comes back, and it stays below the watchdog's `MAX_PLAUSIBLE_FREEZE_MS`
/// (60 s) — past that the watcher's own report would classify as an
/// `EnvironmentGap` (a suspend) rather than a freeze, and the affordance would
/// be testing the suppression path instead of the detection one.
#[cfg(target_arch = "wasm32")]
fn frame_stall_requested() -> Option<u32> {
    let search = web_sys::window()?.location().search().ok()?;
    for pair in search.trim_start_matches('?').split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("framestall") {
            return parts
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|&n| n > 0)
                .map(|n| n.min(60_000));
        }
    }
    None
}

#[cfg(target_arch = "wasm32")]
fn perf_now() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or(0.0)
}

#[cfg(target_arch = "wasm32")]
fn perf_mark_age(name: &str) -> Option<f64> {
    let perf = web_sys::window()?.performance()?;
    let entries = perf.get_entries_by_name_with_entry_type(name, "mark");
    let entry = entries.iter().next()?;
    let start = js_sys::Reflect::get(&entry, &JsValue::from_str("startTime"))
        .ok()?
        .as_f64()?;
    Some(perf.now() - start)
}
