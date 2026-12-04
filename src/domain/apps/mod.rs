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
//! - [`datasets`] — §2.3's `dataset` / `app/application/dataset-index`: the data
//!   an app ships beside its code, and the **adapter** onto `assets`' shipped
//!   bundles. Where `x-assets` lands in §8's table, and the one row of it that
//!   deletes a currency check instead of renaming a key — `B-62` increment 5.
//! - [`mint`] — the **writer** of the §2 shape: a publisher's `dist/` → a
//!   release per app, its payload as a blob, §2.3 indexes and §2.4's catalog.
//!   `AP74`'s per-diff question as a gate; 55/55 of the deployed corpus mints —
//!   `B-62` increment 6a.
//! - [`launcher`] — **which apps there are at all**, read off either shape: the
//!   dual read at the surface, one list, the new shape winning where a returning
//!   profile holds both — and ⛔ the set §2 cannot express (`A-113`) —
//!   `B-62` increment 6b.
//! - [`view`] — the **reader** of it, for one app a person picked: the release a
//!   catalog entry pins, verified (R2/R1), its payload resolved from content
//!   (APP-3), its datasets as pinned bundle bindings, and the `A-111` script
//!   waiver — `B-62` increment 6b.
//! - [`identity`] — **R1 and R12**: `{publisher, id}` is the app, and the
//!   `{id}-{h}` segment every piece of its private state hangs off. Carries
//!   `APP-21`'s published vector and R12's *unattributed state is kept, never
//!   assigned by assumption* rule — `B-62` increment 4b.
//! - [`requests`] — §6's `requests`: services, mount slots, handles and §7's
//!   reach, on the **release**. Where §8's table sends five of the six things
//!   the deployed catalog entry declares, and what the writer flip waits on —
//!   `B-62` increment 3.
//! - [`detail`] — ⭐ **one app, as a person digs into it**: §3's facts 3–6
//!   (origin · route · locality · currency) composed into the sentences the
//!   detail view reads out, and the finding that a disclosure surface must say
//!   what the host **granted** rather than what the publisher declared
//!   (`B-77`(2), `DESIGN-2026-11-05-b` §7 increment 3).
//! - [`sources`] — ⭐ **whose apps a surface is reading**: the estate a
//!   *deployer* curated vs one publisher a *person* went to look at. The pure
//!   half of the route/holdings split — *registering an origin says where a
//!   peer is, not what is mine* (`B-79`, `DESIGN-2026-11-05-b` §6).
//! - [`paths`] — the `/{peer}/apps/{set}/…` tree layout.
//! - [`category`] — the fold from published fine categories to the launcher's
//!   filter chips.

// An app's declared network reach and the per-frame content-security policy
// derived from what was granted — the enforcement half of
// `PROPOSAL-APP-CONVENTION-APPLICATION` §7, and a DIFFERENT mechanism from the
// sandbox tokens beside it (`sandbox` does not govern outbound `fetch`).
pub mod app_reach;
pub mod app_sandbox;
// The payload's own scripts, by hash — the conformant `script-src` floor of
// `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 amendment 1. Separate from
// `app_reach` because it is a fact about the HTML tokenizer, validated against
// the publisher's own lockdown policies, not a fact about a grant.
pub mod script_pin;
// A file crossing an app sandbox, host side: the `x-file` verb pair, opt-in per
// app via the catalog's `x-files`, landing as a `file_offer`. A local extension
// until entity-apps rules on the contract (ROUTING-2026-09-11-q).
pub mod app_files;
pub mod app_fs;
// One app hands an item to the app the person picks (`x-hand`, `B-250`) — the
// broker's pure half; `dom::app_hand` is the player's.
pub mod app_hand;
pub mod program_host;

// The catalog/bundle formats and the `/{peer}/apps/{set}/…` path helpers are the
// foundation for the ingester + catalog grid (next phase); some are not yet
// referenced by the de-risk slice (which loads a single bundled fixture).

pub mod added;
pub mod adoption;
pub mod assets;
pub mod catalog;
pub mod category;
pub mod datasets;
pub mod facets;
pub mod detail;
/// `APP-EXCHANGE-1` leg one's committed publisher corpus, read back through the
/// consumer's own two hops. Test-only: nothing in the product reads
/// `tests/fixtures/`, and a module that compiled into the binary would put a
/// path to the source tree in a shipped artifact.
#[cfg(test)]
pub mod exchange_fixture;
pub mod foreign;
pub mod format;
pub mod identity;
pub mod ingest;
pub mod install;
pub mod launcher;
pub mod mint;
pub mod paths;
pub mod ran;
pub mod registry_walk;
pub mod read;
pub mod release;
pub mod requests;
pub mod sources;
pub mod view;
pub mod save_retention;
pub mod saves;
pub mod workspace;
