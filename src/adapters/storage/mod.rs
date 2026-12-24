//! **What is kept, and where** (plan §3b Q4): peer persistence and its durability banner
//! (`persistence`, `storage_durability`), the access and event logs, a site asset's bytes
//! (`asset_store`), the hosted-peer registry and supersession records, and the boot-time IDB/OPFS
//! cleanups.

pub mod access_log_store;
/// Bytes ⇄ [`site_format::SiteAsset`](crate::base::site_format::SiteAsset) across EMBED §3's payload
/// union — the inline ceiling, the canonical chunker, and the resolution every consumer arm
/// shares. Moved out of `content_site` (P5): it sits in the adapters' writer cycle.
pub mod asset_store;
pub use entity_sdk_files::blob; // moved: files-host/ (DESIGN-2026-11-27-j S3)
pub mod peer_supersession;
pub mod event_log_writer;
pub mod peer_registry;
pub mod persistence;
#[cfg(not(target_arch = "wasm32"))]
pub mod publisher_repos;
#[cfg(target_arch = "wasm32")]
pub mod opfs_cleanup;
#[cfg(target_arch = "wasm32")]
pub mod idb_cleanup;
pub mod storage_durability;
