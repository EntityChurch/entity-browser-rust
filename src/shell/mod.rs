//! ⭐ **The shell part** (`tools/part-map.py`, `shell`): windows, the DOM, the desk, the status
//! bar, session config, recovery and `app.rs`. It may use every part below it; nothing uses it.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5). `main.rs` re-exports
//! each (`pub(crate) use shell::x`), so every `crate::x` path still names it. `main.rs` and
//! `bin/` stay at the root: they are the crate's entry points, not a part.

pub mod action;
pub mod app;
#[cfg(target_arch = "wasm32")]
pub mod app_host;
// Is a newer build available to this page (C7)? Keyed to the bundle id, never
// to `sw.js` bytes — see the module doc for the two production deploys that
// measured why.
pub mod build_update;
pub mod chain_trace_cache;
pub mod deployment_config;
#[cfg(target_arch = "wasm32")]
pub mod dom;
pub mod event_log_cache;
pub mod monitor;
// Arch's verification ladder, EXECUTED against real published bytes rather
// than restated: what survives detachment from the author's tree. Their §2
// measurement (*"nothing signs individual entities"*) was taken at `d9cc645`
// and our feed publisher landed rung 1 at `faf73cb`, four days later. Test-only
// and native-only — it publishes real projections and deletes them.
pub mod verification_ladder;
pub mod roster;
pub mod selection;
pub mod session_config;
pub mod selection_source;
pub mod user_themes;
pub mod status_bar;
// C9 — retained shells + /builds.json, the publisher half of rollback (row 10).
// The `builds` verb of the native CLI; nothing in the WASM app reads it.
#[cfg(not(target_arch = "wasm32"))]
pub mod build_slots;
pub mod tree_click;
#[cfg(target_arch = "wasm32")]
pub mod boot_fast_paint;
// Entity Doctor — "do my beliefs still match the world?" (heal-path row 11).
// Both halves are arch-independent and native: `refresh_ledger` is the
// recording seam a failed refresh lands in, and `doctor` is the pure verdict
// logic, so the checks are gated by `make test` and not only through a browser.
pub mod doctor;
pub mod views;
pub mod window;
pub mod window_hydration;
pub mod window_index;
// Where a new window appears, and the ONE sequence every surface that lists
// windows reads. Pure; it exists because five surfaces disagreed (G2).
pub mod window_order;
pub mod window_registry;
pub mod window_size;
pub mod windowing_mode;
// The tiled arrangement's pure half — `windowing_mode` decides WHICH
// arrangement, this decides what one looks like. Both native-tested; nothing in
// either touches the DOM.
pub mod tiling;
// …and the general case underneath it: a desk divided into SLOTS, which exist
// whether or not a window is in one. `tiling` generates parcels; this places
// them. DESIGN-2026-10-26-b.
pub mod parcel;
// The occupancy half: WHICH window is in which slot, and the verbs that shape
// one desk. `parcel` is geometry and cannot tell an occupied slot from an empty
// one — deliberately. DESIGN-2026-10-26-b §5.3.
pub mod desk;
// …and the collection: several desks, and THE one decision about where a new
// window goes (fill a slot · divide one · overflow). That rule replaced a
// per-frame generator plus a hidden `authored` bit, which is B-40's fix — the
// deletion of a mode rather than a label for it. DESIGN-2026-10-26-b §5.5.
pub mod desks;
