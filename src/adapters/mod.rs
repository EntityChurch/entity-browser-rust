//! ⭐ **The adapters part** (`tools/part-map.py`, `adapters`): the substrate SDK and the browser
//! seams — peers and their two arms, the writers, persistence, connectivity, boot and the
//! failure detectors. It may use `base` and nothing above it.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5). `main.rs` re-exports
//! each (`pub(crate) use adapters::x`), so every `crate::x` path still names it; `crate::peers`
//! stays a shim for good.

pub mod access_log_store;
/// Bytes ⇄ [`site_format::SiteAsset`](crate::site_format::SiteAsset) across EMBED §3's payload
/// union — the inline ceiling, the canonical chunker, and the resolution every consumer arm
/// shares. Moved out of `content_site` (P5): it sits in the adapters' writer cycle.
pub mod asset_store;
pub mod boot;
pub mod boot_diagnostics;
// Which build is this — read from the shell that loaded it (C5).
pub mod build_id;
#[cfg(target_arch = "wasm32")]
pub mod capabilities;
pub mod inspect_router;
pub mod connections;
pub mod connect_attempt;
pub mod connectors;
pub mod dial_markers;
// Piece A (DESIGN-CONNECTIVITY-UX): the subscribed connection-liveness facet of
// the unified Peer read-model. `allow(dead_code)` while it's staged — the
// consumers (window renders) wire up across Pieces B/C; today only the WASM
// shadow-parity probe uses it. Tighten when the mirror migration lands.
#[allow(dead_code)]
pub mod peer_liveness;
pub mod peer_supersession;
pub mod peer_auth;
pub mod backend_auth;
// ⭐⭐ **A device waiting to be authorized is VISIBLE, wherever you are**
// (`B-107` step 3). The cadence used to live in System Overview's `render_dom`,
// so the one surface that could tell a person about a refused device only asked
// the question while somebody was looking at it — and the cold boot does not
// open that window. App-lifetime now, with its own subscription (`D27`).
pub mod device_authorizations;
// Owned, arm-agnostic dispatch handle for spawned multi-step L1 flows (the
// awaited twin of `writer_handle`). Staged with its first consumer.
#[allow(dead_code)]
pub mod dispatch_handle;
pub mod event_log_writer;
// Reading something out of ANOTHER peer's tree, over whatever transport reaches
// them. Extracted from `file_offer` — where every line of it was about a remote
// read and none about a file — when `feed_peer` became the second consumer.
// Owns the four-outcome split that keeps a 403 from arriving as an absence.
pub mod remote_read;
// ⭐ What extensions a peer has installed, ASKED of the peer — the one primitive
// the independence constraint needs (install continuation without revision and
// no surface may notice from our build). Staged: the model, the cross-peer
// prefix and the drift derivation have gates; the surfaces that will read it are
// `B-97`. The local instrument cannot answer for a backend-hosted or remote
// peer, which is why the prefix here is the load-bearing half.
#[allow(dead_code)]
pub mod composition;
// The visible outcome of the Offer button — the counterpart of
// `connect_attempt` for the other control that could complete in silence.
pub mod offer_attempt;
pub mod pull_attempt;
pub mod ops;
pub mod peers;
#[cfg(target_arch = "wasm32")]
pub mod peers_worker;
pub mod late_establish;
pub mod peer_registry;
pub mod reach_keeper;
// The one expression of "send the cheapest thing that goes through the full
// dispatch ladder" — shared by `reach_keeper` (be present while disconnected)
// and `wake_probe` (test a belief we hold while connected).
pub mod peer_probe;
// After a suspend, re-check every connection we believe in instead of waiting
// ~130 s for the keepalive to notice. Feeds the §4.1 machine at step 2.
pub mod wake_probe;
// Why a peer could not be reached, from our own ICE agent's gathered candidate
// types. `dial_markers`' shape (local, in-flight, in-memory) — NOT a fourth
// liveness store; the kernel owns connection state and this only advises.
pub mod reachability;
// Preflight: can this machine reach another machine's peer, and if not which
// half is missing. The pure model + its remedies are native-tested; the
// collector is wasm-only. Read by the Shell's `net` verb.
pub mod readiness;
pub mod rendezvous;
pub mod transport_profiles;
pub mod window_watch;
pub mod writer_handle;
pub mod peer_display;
pub mod persistence;
#[cfg(target_arch = "wasm32")]
pub mod opfs_cleanup;
#[cfg(target_arch = "wasm32")]
pub mod idb_cleanup;
pub mod storage_durability;
#[cfg(target_arch = "wasm32")]
pub mod multitab;
// Bounded network reads — the D23 chokepoint for every boot-path fetch.
pub mod net;
#[cfg(target_arch = "wasm32")]
pub mod diagnostics;
#[cfg(target_arch = "wasm32")]
pub mod watchdog;
pub mod frame_wedge;
// `B-93`(2) — the immediate-children listing semantics, and the arm flag that
// says whether this arm could see a directory-shaped child at all.
pub mod tree_children;
#[cfg(target_arch = "wasm32")]
pub mod tauri_ipc;
// The pre-frame-loop boot surface — the observability half of boot audit B-1.
#[cfg(target_arch = "wasm32")]
pub mod boot_progress;
pub mod refresh_ledger;
