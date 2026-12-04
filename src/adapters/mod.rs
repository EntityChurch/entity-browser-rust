//! ⭐ **The adapters part** (`tools/part-map.py`, `adapters`): the substrate SDK and the browser
//! seams — peers and their two arms, the writers, persistence, connectivity, boot and the
//! failure detectors. It may use `base` and nothing above it.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5), and named through the part
//! since §3b Q4: `crate::adapters::entity::peers`, never `crate::peers` (no shim; `main.rs` keeps two, for
//! `i18n` and `app_paths`).

// Its second level (plan §3b Q4): which substrate a module is a seam for, and the one group that is
// none (`runtime`). Each group's mod.rs says what is in it.
pub mod entity;
pub mod browser;
pub mod desktop;
pub mod connectivity;
pub mod storage;
pub mod boot;
pub mod runtime;
