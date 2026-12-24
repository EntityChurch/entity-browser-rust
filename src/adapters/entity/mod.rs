//! **The entity SDK's seams** (plan §3b Q4): `Peers` and its two arms (`peers`, `peers_worker`), the
//! the dispatch handle and its host forms (`dispatch_ext`), subscriptions (`window_watch`), remote and composed
//! reads (`remote_read`, `composition`, `tree_children`, `inspect_router`) and the op primitives
//! (`ops`). Everything here names `entity_*`; the SDK itself is `bindings/*` in entity-core-rust.

pub mod inspect_router;
// ⭐ Owned, arm-agnostic dispatch handle for spawned multi-step L1 flows (the
// awaited twin of the old `writer_handle`) — and since 2026-11-27 it lives in the
// `entity-browser-dispatch` package, re-exported HERE at its old path so every
// call site reads as it did. It moved because a non-window host (`backend/`, B)
// must be able to run the duty that is written against it, and B does not link
// the app (`DESIGN-2026-11-27-a` §1: 78 functions take this handle, 33 take the
// `Peers` façade, and none take both).
pub use entity_sdk_dispatch::dispatch_handle;
// Reading something out of ANOTHER peer's tree, over whatever transport reaches
// them. Extracted from `file_offer` — where every line of it was about a remote
// read and none about a file — when `feed_peer` became the second consumer.
// Owns the four-outcome split that keeps a 403 from arriving as an absence.
// In the `entity-browser-dispatch` package with the handle it is written
// against (it takes no `Peers` at all), re-exported at its old path.
pub use entity_sdk_dispatch::remote_read;
// ⭐ What extensions a peer has installed, ASKED of the peer — the one primitive
// the independence constraint needs (install continuation without revision and
// no surface may notice from our build). Staged: the model, the cross-peer
// prefix and the drift derivation have gates; the surfaces that will read it are
// `B-97`. The local instrument cannot answer for a backend-hosted or remote
// peer, which is why the prefix here is the load-bearing half.
#[allow(dead_code)]
pub mod composition;
/// `files-host`'s port over the `Peers` façade — the page's side; B's is `DirectPeer`.
pub mod folder_peer;
pub mod ops;
pub mod peers;
/// One dial per peer and address at a time (`K-88`): `Peers::connect_peer` joins one in flight.
/// ⭐ The port's write side (`B-345` phase 2): `rewrite`, `seed_write`, … over any `HostPeer`.
pub mod port_write;
#[cfg(target_arch = "wasm32")]
pub mod peers_worker;
pub mod window_watch;
pub mod dispatch_ext;
// `B-93`(2) — the immediate-children listing semantics, and the arm flag that
// says whether this arm could see a directory-shaped child at all.
pub mod tree_children;
