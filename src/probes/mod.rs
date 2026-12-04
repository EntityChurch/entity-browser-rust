//! ⭐ **The probes part** (`tools/part-map.py`, `probes`): diagnostics and cross-implementation
//! fixtures. No part may use one; each is behind `test` or the `probes` feature.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5). A probe somebody calls is
//! re-exported from `main.rs` (`pub(crate) use probes::x`); a test-only fixture nobody calls is
//! declared here and nowhere else. `content_site`'s probe files stay with `content_site`.

// ⛔ The three URL-triggered probes are TEST INSTRUMENTS, not product (`B-163`):
// `?commit_probe=` dials an address and authors a grant outside `ShareSync`. A
// shipped build must not carry a query string that does that, so they compile
// only for the native suite and for a `--features probes` dist (`make e2e-worker`).
#[cfg(any(test, feature = "probes"))]
pub mod revision_probe;
#[cfg(any(test, feature = "probes"))]
pub mod share_probe;
// K-47's wire falsifier: a remote subscriber, a real deferred store, a failed commit.
#[cfg(any(test, feature = "probes"))]
pub mod commit_probe;
// B-178 step 5's measurement: is a dispatched write on IndexedDB readable in the same pass?
#[cfg(any(test, feature = "probes"))]
pub mod same_pass_probe;
// `J-4` — the FEED joint fixture's authored input, our computed half, and the
// gates that keep them pinned. Ours to build per `AT-30`; `entity-workbench-go`
// produces against it. Test-only and native-only: it exists to hold our
// `app/feed/*` encoding still for a second implementation, not to ship.
pub mod feed_joint_fixture;
// Corridor ① — a feed `entity-workbench-go` PUBLISHED, read by our consumer.
// `J-4` above compares two encoders over authored input; this points a real
// publisher at a real reader, which per ADR-0012 is a different class of
// evidence. Cut twice (peer root / `app/feed/`) because that pair is `FEED-14`
// and a single-prefix fixture measures neither rule. Test-only, native-only.
pub mod crossimpl_feed;
// `B-7` — `app/share/*` bodies from OUR encoder, for entity-workbench-go to
// vendor. The mirror image of `tests/fixtures/crossimpl-go-site/`: every
// fixture in `share.rs`'s 32 gates is authored by the encoder under test, and
// the only cure for that is bytes crossing the boundary.
pub mod share_crossimpl_fixture;
