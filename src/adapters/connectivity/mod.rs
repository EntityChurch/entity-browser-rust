//! **Reaching other peers** (plan §3b Q4): the connector registry and rendezvous, transport
//! profiles, the §6.5 establisher slot (`late_establish`), liveness and reachability, presence
//! (`reach_keeper`), preflight (`readiness`), the petname registry (`connections`), dial markers,
//! and the probes that ask a connection a question (`peer_probe`, `wake_probe`).

pub mod connections;
pub mod connectors;
pub mod dial_markers;
// A grant is followed, never sampled: each connected peer's grants doorbell, renew on a ring (AUDIT-2026-12-17-a).
pub mod grant_follower;
// Piece A (DESIGN-CONNECTIVITY-UX): the subscribed connection-liveness facet of
// the unified Peer read-model, which every surface showing connection state reads.
pub mod peer_liveness;
pub mod late_establish;
pub mod link_guard;
pub mod peer_rosters;
pub mod reach_keeper;
pub mod reach_window;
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
/// ⭐ What each peer calls itself, kept on this page (`B-441`).
pub mod self_names;
pub mod transport_profiles;
