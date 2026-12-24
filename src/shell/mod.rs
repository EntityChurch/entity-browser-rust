//! ⭐ **The shell part** (`tools/part-map.py`, `shell`): windows, the DOM, the desk, the status
//! bar, session config, recovery and `app.rs`. It may use every part below it; nothing uses it.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5), and named through the part
//! since §3b Q4 (`crate::shell::views`). `main.rs` and `bin/` stay at the root: they are the crate's
//! entry points, not a part.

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
// What is bound to a key — one table the listener and the Keyboard panel share.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // its listener and panel are wasm-only (`dom`); native builds it for `step` and the tests
pub mod command_palette;
pub mod keyboard;
// The User Guide's pages as data (toolset model §5). Its icons and DOM are wasm-only (`dom`); native builds it for the tests.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub mod guide;
pub mod monitor;
pub mod windowing;
pub mod session_config;
// Find a name registry by its address (`B-412`): one op, the Registry Browser and `name` are its faces.
pub mod registry_lookup;
pub mod registry_names;
pub mod user_themes;
pub mod user_site_themes;
pub mod status_bar;
// The native CLI (plan §3b Q4): verb dispatch, usage, and `build_slots`.
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
#[cfg(target_arch = "wasm32")]
pub mod boot_fast_paint;
// Entity Doctor — "do my beliefs still match the world?" (heal-path row 11).
// Both halves are arch-independent and native: `refresh_ledger` is the
// recording seam a failed refresh lands in, and `doctor` is the pure verdict
// logic, so the checks are gated by `make test` and not only through a browser.
pub mod doctor;
pub mod views;
