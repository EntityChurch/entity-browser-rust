//! A **Share** — a titled grant.
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_browser_files_host::share`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `WriterHandle`, a
//! window watch, or the app's words.

pub use entity_browser_files_host::share::*;

#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_capability::{GrantEntry, IdScope, PathScope, POLICY_FALLBACK_SEGMENT};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, uinteger, Value};
use entity_entity::Entity;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;

#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::file_offer::{FileOffer, NAMESPACE};

pub mod conversation;

mod publish;

mod reconcile;

pub use publish::*;
pub use reconcile::*;
// Named, so it shadows both globs: the package's `ShareSync` takes a port, and
// this one is its wrapper over `Peers` (S4.2), for the gates and the probe: the duty itself is
// `peer-duties`' (`B-341` 1c).
#[cfg(any(test, feature = "probes"))]
pub use reconcile::ShareSync;
#[cfg(test)]
mod tests;

// Under `tests/` so a path-keyed scan (the vocabulary analyzer's) classes them as tests.
#[cfg(test)]
#[path = "tests/withdrawal_tests.rs"]
mod withdrawal_tests;
