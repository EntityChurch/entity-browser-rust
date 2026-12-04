//! Embedded-app (games) convention — host side.
//!
//! A sibling to `content_site`: self-contained HTML apps (today, games from the
//! `entity-apps` repo) ingested into the tree under `/{peer}/apps/{set}/…` and
//! run in a **sandboxed iframe** by the Games window.
//!
//! - [`assets`] — an app's asset bundles: named file sets read by key.
//! - [`workspace`] — an app's working files, kept in this profile's tree.
//! - [`format`] — the catalog / bundle / save-state entity formats.
//! - [`release`] — `app/application/release`, the app-exchange convention's own
//!   type (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §2.1). The shape
//!   `format`'s catalog + bundle migrate ONTO, per §8's table — `B-62`.
//! - [`catalog`] — `app/application/catalog` (§2.4), the §3 paths, R7's two
//!   refusals and ⏳ the dated dual read (`A-106`) — `B-62` increment 2.
//! - [`foreign`] — reading **somebody else's** apps: §3's paths, R2's
//!   verify-against-the-hash-we-asked-for, and R13's three outcomes (which
//!   reuse `feed_read::attribute`) — `B-62` increment 4a, the **exchange
//!   plane**, which R4 makes independent of whether we can run anything.
//! - [`requests`] — §6's `requests`: services, mount slots, handles and §7's
//!   reach, on the **release**. Where §8's table sends five of the six things
//!   the deployed catalog entry declares, and what the writer flip waits on —
//!   `B-62` increment 3.
//! - [`paths`] — the `/{peer}/apps/{set}/…` tree layout.
//! - [`category`] — the fold from published fine categories to the launcher's
//!   filter chips.

// The catalog/bundle formats and the `/{peer}/apps/{set}/…` path helpers are the
// foundation for the ingester + catalog grid (next phase); some are not yet
// referenced by the de-risk slice (which loads a single bundled fixture).
#![allow(dead_code)]

pub mod assets;
pub mod catalog;
pub mod category;
pub mod foreign;
pub mod format;
pub mod ingest;
pub mod paths;
pub mod read;
pub mod release;
pub mod requests;
pub mod save_retention;
pub mod saves;
pub mod workspace;
