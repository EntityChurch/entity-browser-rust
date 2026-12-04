//! **The entity SDK's seams** (plan §3b Q4): `Peers` and its two arms (`peers`, `peers_worker`), the
//! writers (`writer_handle`, `dispatch_handle`), subscriptions (`window_watch`), remote and composed
//! reads (`remote_read`, `composition`, `tree_children`, `inspect_router`) and the op primitives
//! (`ops`). Everything here names `entity_*`; the SDK itself is `bindings/*` in entity-core-rust.

pub mod inspect_router;
// Owned, arm-agnostic dispatch handle for spawned multi-step L1 flows (the
// awaited twin of `writer_handle`). Staged with its first consumer.
#[allow(dead_code)]
pub mod dispatch_handle;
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
pub mod ops;
pub mod peers;
#[cfg(target_arch = "wasm32")]
pub mod peers_worker;
pub mod window_watch;
pub mod writer_handle;
// `B-93`(2) — the immediate-children listing semantics, and the arm flag that
// says whether this arm could see a directory-shaped child at all.
pub mod tree_children;
