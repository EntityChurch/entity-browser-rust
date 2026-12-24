//! ⭐ **The probes part** (`tools/part-map.py`, `probes`): diagnostics and cross-implementation
//! fixtures. No part may use one; each is behind `test` or the `probes` feature.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5). A probe somebody calls is
//! named through the part, `crate::probes::share_probe` (§3b Q4); a test-only fixture nobody calls is
//! declared here and nowhere else.

// ⛔ The three URL-triggered probes are TEST INSTRUMENTS, not product (`B-163`):
// `?commit_probe=` dials an address and authors a grant outside `ShareSync`. A
// shipped build must not carry a query string that does that, so they compile
// only for the native suite and for a `--features probes` dist (`make e2e-worker`).
// Arch's verification ladder, EXECUTED against real published bytes rather
// than restated: what survives detachment from the author's tree. Their §2
// measurement (*"nothing signs individual entities"*) was taken at `d9cc645`
// and our feed publisher landed rung 1 at `faf73cb`, four days later. Test-only
// and native-only — it publishes real projections and deletes them.
pub mod verification_ladder;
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

// The content-site cross-implementation fixtures, moved out of `content_site` (P5).
/// **The cross-implementation consume check** — a site published by
/// `entity-workbench-go`, walked by our reader. Tests only; ADR-0012's
/// cohort-consistent-vs-independent distinction is why it is not enough to
/// publish and consume with the same arm.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod crossimpl_go;
/// **The same check against a LIVE `entity-core-go` origin on another host** —
/// C-7 / `COHORT-OPEN-ITEMS` §1b. Skips loudly without the rig; `make crossimpl-go`.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod crossimpl_go_live;
/// **A fresh visitor's Apps list per live domain, counted** (`B-282`), and `B-280`'s check that
/// every listed publisher's signed root binds its catalog. Needs the network;
/// `make app-listing-check`.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod app_listing_live;
/// **`FILES-READ-THROUGH-THE-FOLDER` between two hosts** (`A-23b-3`): our reader
/// against an `entity-workbench-go` files host, every road to an unshared
/// folder's bytes refused. Needs the host; `make crossimpl-files`.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod crossimpl_files;
/// **`G-PIN-4` — one fixture, two publishers, identical site root.** The other
/// direction from [`crossimpl_go`]: not *can we read their bytes* but *do the
/// two publishers produce the same root from the same content*. Runs against
/// the same vendored `entity-core-go` emission, with no rig and no
/// coordination. Tests only.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod crossimpl_reproducible_publish;
/// **`G-PIN-4`'s vocabulary half — our side of the joint fixture.** The
/// substrate gate above runs against `test/note` leaves; §9's cases are about
/// `app/site-manifest` / `app/site-page`. This pins what we compute from
/// `tests/fixtures/gpin4-joint/site.json` so `entity-workbench-go` can compare
/// their publisher against it with no rig. Tests only.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpin4_joint_fixture;
/// **C-2 — two devices, one key, one signed-root sequence.** A measurement of
/// arch's open multi-device-publishing item, not a fix: the sequence is anchored
/// in the output directory, so two out-dirs under one keypair are two
/// independent sequences. Tests only; the fix is `core/peer`'s.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod multi_device_sequence;
/// ⏱ **What one pass over a published feed costs, in requests**, cold and warm (operator 12-15 (d): a
/// followed feed took 20–30 s to show). A measurement; the fix is core-rust's. Tests only.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod feed_pass_cost;
