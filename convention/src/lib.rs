//! **The app's tree addresses** — `app/entity-browser/…` and the few app-tier
//! prefixes beside it, as pure path builders.
//!
//! A package because a host with no window writes these too: B keeps the
//! folder record at the same address the window does (`DESIGN-2026-11-27-j`
//! S3). Pure, with no dependencies, so it builds for wasm and native alike.
//! The app re-exports [`app_paths`] at `base::app_paths`.

/// Unique identifier for a window instance. Here because window-state paths
/// are keyed by it; the app re-exports it at `base::ids::WindowId`.
pub type WindowId = u64;

pub mod app_paths;
/// The records this app writes about the conversations it keeps.
pub mod chat;
/// The feed subtree a share over *my feed* names.
pub mod feed;
