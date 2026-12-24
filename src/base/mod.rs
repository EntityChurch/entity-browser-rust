//! ⭐ **The vocabulary below every part** (`tools/part-map.py`, `base`): names
//! and helpers any module may use because they use nothing of ours.
//!
//! An item belongs here when a lower part needs it and it was living in a
//! higher one only because that is where it was first written (`window`,
//! `views`, `dom`). The higher module re-exports it, so moving it rewrites the
//! wrong-way callers and nothing else (`PLAN-2026-11-20-a` P4).

pub mod addr;
// CBOR diagnostic notation: the text form of a record a person reads and edits (operator 12-20).
pub mod cbor_diag;
// A spawned task's result, handed to the next frame: the app's spawned-task queues (P6).
// Generic and uses nothing of ours, so it is base (REVIEW-2026-11-23-b §3.2).
pub mod inbox;
pub use entity_sdk_files::bytes; // moved: files-host/ (DESIGN-2026-11-27-j S3)
pub mod clock;
pub mod deployment;
pub mod ids;
pub mod webrtc;

// Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5), and named through the
// part since §3b Q4 (`crate::base::ids`) but `i18n` and `app_paths`, which `main.rs` re-exports for good.
pub mod app_paths;
pub mod archive;
pub mod ansi;
pub use entity_sdk_files::line_diff; // moved: files-host/ (DESIGN-2026-11-27-j S3)
pub mod file_types;
// The applications domain's foundational atom (`APP-CONVENTION-REFERENCE`) and
// the percent-encoding both it and `session_config` read. `entity_ref` mints no
// entity type and reaches no published surface until a type that carries one
// ships — it is here because every FEED field is a reference.
pub use entity_sdk_records::entity_ref;
// `APP-CONVENTION-EMBED` §3's input surface. Distinct from
// `content_site::embed`, which is the SITE convention's inline-directive
// grammar — §3 says that grammar belongs to the consuming convention.
pub use entity_sdk_records::embed;
// `publish_axes`' list read backwards: given an address, which viewer shows it.
// `Action::SpawnWindow` carried a window kind and a peer and no address, so the
// two callers that knew what a reader wanted to look at used a side channel.
pub use entity_sdk_records::obtained;
// `entity_ref`, `embed`, `percent` and `obtained` live in `records/` (a package B links); re-exported at their old paths.
pub use entity_sdk_records::percent;
pub mod format;
// The content-site WIRE vocabulary — manifest, page, nav, asset and their CBOR
// codec. Moved out of `content_site` (P5): it uses only `embed`, and the
// publisher, the readers and the asset store below the domain all speak it.
// Not `base::format`, which is the CBOR pretty-printer above. In `entity-sdk-site`
// since `B-345` slice 3; re-exported here.
pub use entity_sdk_site::site_format;
#[cfg(feature = "measurement")]
pub mod frame_counters;
pub mod i18n;
pub mod notices;
// The notification centre's records (toolset model §6a–§6b, `B-392`): pure data, written by `shell::app::notices`.
pub mod notice_record;
pub mod peer_mode;
// Which window a `DOM: HIGH REBUILD RATE` warning is about. Native, because
// `src/shell/dom/` is wasm-only and a decision reachable solely through Selenium is
// one `make test` cannot gate.
pub mod rebuild_attribution;
pub mod vault_codec;
pub mod render_policy;
pub mod reconcile;
pub mod site_styles;
pub mod theme_styles;
pub mod theme_tokens;
pub mod site_look;
// THE cache-immutability rule (C15) — one expression, four call sites, pinned
// to tools/cache-policy-vectors.txt. A mis-cached mutable file is a deployment
// nobody can correct for a year. In THIS crate only tests read it; the shipped
// Rust caller is src-tauri's app server, which `#[path]`-includes the rule.
#[cfg(test)]
pub mod cache_policy;
pub mod watchdog_policy;
