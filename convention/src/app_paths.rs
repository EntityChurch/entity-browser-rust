//! Application-level path conventions for entity-browser.
//!
//! These helpers encode the entity-browser namespace conventions per the
//! SDK domain spec (GUIDE-PEER-CONCERNS-AND-NAMESPACES.md). They are
//! application-specific — the SDK itself is generic and knows nothing
//! about app IDs, workspace layouts, or window IDs.
//!
//! Per PEER-CONCERNS §4.3 helper signatures take `app_id: &str` as the
//! first argument so the same helpers can serve any app's namespace.
//! Callers within entity-browser pass the [`APP_ID`] constant.
//!
//! Other applications using the SDK define their own path conventions
//! (potentially calling these helpers with their own app id).

use crate::WindowId;

/// Default application identifier for entity-browser.
/// Convention: `app/{app_id}/workspace/...` for per-window state,
/// `app/{app_id}/settings/...` for global configuration.
pub const APP_ID: &str = "entity-browser";

// ---------------------------------------------------------------------------
// WHICH PEER — the rule, because there was none and one feature already split
// ---------------------------------------------------------------------------
//
// Every helper here takes a `peer_id`, and nothing said which one to pass. The
// windowing feature ended up straddling both and each choice was locally
// reasoned and locally right:
//
// * `settings/ui` (`windowing_mode`, `tile_preset`, `new_window_at`,
//   `restore_windows`) → the **SYSTEM** peer.
// * `workspace/window-index` and `settings/window-sizes` → the **PRIMARY** peer.
//
// ⇒ **The rule, stated so the next piece of state is placed rather than
// copied:**
//
// * **SYSTEM** for what belongs to the *profile* — one value for the person,
//   independent of which peer anything is bound to. Preferences, the session
//   config, posture.
// * **PRIMARY** for what belongs to a *workspace* — anything whose meaning is
//   relative to a bound peer's tree. Per-window state is the governing case:
//   [`window_state_path`] is qualified by the bound peer, so an index of those
//   windows has to live in the same tree as the state it indexes, or the index
//   and its referents can drift apart.
//
// ⚠⚠ **The two are the SAME id today, which is exactly why this is written
// down.** A wrong choice is invisible now and becomes a bug on the day the
// system/primary split lands — and that split is already anticipated in the
// boot path. Getting it wrong costs a value that is written to one tree and
// read from another, i.e. a preference that silently never saved.
//
// ⚠ The reader and the writer must agree, and nothing checks that they do.
// `Action::SetTilePreset` carries a comment insisting on the system peer for
// precisely this reason. When you add a path, name the peer in its doc comment.
// (`AUDIT-2026-10-29-b` §7.)

/// Build a path under the app workspace.
/// e.g., `workspace_path(APP_ID, pid, "windows/3/state")` → `"/{pid}/app/entity-browser/workspace/windows/3/state"`
pub fn workspace_path(app_id: &str, peer_id: &str, suffix: &str) -> String {
    format!("/{}/app/{}/workspace/{}", peer_id, app_id, suffix)
}

/// Build a path under the app settings namespace.
/// e.g., `settings_path(APP_ID, pid, "ui")` → `"/{pid}/app/entity-browser/settings/ui"`
pub fn settings_path(app_id: &str, peer_id: &str, suffix: &str) -> String {
    format!("/{}/app/{}/settings/{}", peer_id, app_id, suffix)
}

/// Build a per-window state path.
/// e.g., `window_state_path(APP_ID, pid, 3)` → `"/{pid}/app/entity-browser/workspace/windows/3/state"`
pub fn window_state_path(app_id: &str, peer_id: &str, window_id: WindowId) -> String {
    workspace_path(app_id, peer_id, &format!("windows/{}/state", window_id))
}

/// ⭐ **The app's state key** (`S-1`, APPLICATION **R12**): every piece of an
/// app's private state hangs off `{id}-{h}`, `h` from the PUBLISHER — never the
/// app-set, never the version (`domain::apps::identity::state_key_segment` (the app)).
/// A host's grouping (`games`/`apps`) is presentation and stays out of the key,
/// so regrouping an app never moves its saves and two publishers' `calc` never
/// share one. ⚠ State written before 2026-11-11 is at the legacy
/// `apps/{set}/state/{id}` — kept in the tree (R8), not read: the operator's
/// one-time save reset.
///
/// One app's live save. e.g. `app_save_path(APP_ID, pid, "chess-1a2b…")` →
/// `"/{pid}/app/entity-browser/apps/state/chess-1a2b…"`
pub fn app_save_path(app_id: &str, peer_id: &str, state_key: &str) -> String {
    format!("{}{}", app_saves_prefix(app_id, peer_id), state_key)
}

/// Prefix holding every live save — [`app_save_path`]'s parent. Listed by the
/// Saves panel, and **watched** by the Apps window: on the Worker arm a read
/// only lands in the cache mirror for a subscribed prefix, so an unwatched save
/// prefix reads empty after a reload.
pub fn app_saves_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/apps/state/", peer_id, app_id)
}

/// Prefix holding one app's **working files** (`domain::apps::workspace` (the app)), one
/// entity per file at `{prefix}{path}` — visible in the entity tree.
/// A sibling of `state/` and `backups/`, **not under either**: the Apps window
/// watches those, and a watch covering this prefix would rebuild the player —
/// restarting the running app — on every save
/// (`the_workspace_is_outside_every_prefix_the_apps_window_watches`).
/// e.g. `"/{pid}/app/entity-browser/apps/work/alpine-1a2b…/"`
pub fn app_workspace_prefix(app_id: &str, peer_id: &str, state_key: &str) -> String {
    format!("/{}/app/{}/apps/work/{}/", peer_id, app_id, state_key)
}

/// The app-set id for games (canvas games).
pub const GAMES_SET: &str = "games";
/// The app-set id for non-game apps (tools / utilities — calculator, calendar…).
pub const APPS_SET: &str = "apps";

/// Every app-set the platform knows, in display order. One window per set
/// (Games, Apps); publish emits each; discovery scans each.
pub const APP_SETS: &[&str] = &[GAMES_SET, APPS_SET];

/// Prefix holding the files **apps in one set handed the host** (`x-file`,
/// `domain::files::kept_files` (the app)), one manifest each at `{prefix}{app}/{blob-hex}`.
///
/// **Private, and deliberately not `offers/`.** A file pulled out of an app is
/// the person's own work; putting it where peers list offers would share it the
/// moment it left the app (field report 2026-09-14). Sharing is a separate,
/// deliberate act (File Transfer's "Offer to peers"). A sibling of `work/`,
/// outside every prefix the Apps window watches, for the reason
/// [`app_workspace_prefix`] gives.
/// e.g. `app_files_prefix(APP_ID, pid, "apps")` → `"/{pid}/app/entity-browser/apps/apps/files/"`
pub fn app_files_prefix(app_id: &str, peer_id: &str, set: &str) -> String {
    format!("/{}/app/{}/apps/{}/files/", peer_id, app_id, set)
}

/// One app-kept file's manifest path, keyed like an offer by the hex of its blob.
pub fn app_file_path(app_id: &str, peer_id: &str, set: &str, app_id_in_set: &str, file_id: &str) -> String {
    format!("{}{}/{}", app_files_prefix(app_id, peer_id, set), app_id_in_set, file_id)
}

/// Prefix holding **My files** — files a person brought onto this device, kept
/// privately (`domain::files::user_files` (the app)). One level, keyed by the hex of the blob.
/// e.g. `user_files_prefix(APP_ID, pid)` → `"/{pid}/app/entity-browser/files/"`
pub fn user_files_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/files/", peer_id, app_id)
}

/// One My files manifest path.
pub fn user_file_path(app_id: &str, peer_id: &str, file_id: &str) -> String {
    format!("{}{}", user_files_prefix(app_id, peer_id), file_id)
}

/// Prefix holding every backup of every app.
/// e.g. `"/{pid}/app/entity-browser/apps/backups/"`
pub fn app_backups_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/apps/backups/", peer_id, app_id)
}

/// Prefix holding one app's backups.
/// e.g. `"/{pid}/app/entity-browser/apps/backups/chess-1a2b…/"`
pub fn app_backups_for(app_id: &str, peer_id: &str, state_key: &str) -> String {
    format!("{}{}/", app_backups_prefix(app_id, peer_id), state_key)
}

/// One backup of one app's save, keyed by epoch-millisecond stamp.
///
/// The stamp is **zero-padded to 13 digits** so the tree's lexicographic
/// listing order IS chronological order — otherwise `999…` sorts after
/// `1000…` and the panel shows backups in an order the user cannot explain.
/// 13 digits covers epoch-ms through the year 2286.
/// e.g. `"/{pid}/app/entity-browser/apps/backups/chess-1a2b…/1755630000000"`
pub fn app_backup_path(app_id: &str, peer_id: &str, state_key: &str, stamp_ms: u64) -> String {
    format!("{}{:013}", app_backups_for(app_id, peer_id, state_key), stamp_ms)
}

/// Prefix for the site-origin registry — a bootstrap/override cache of
/// `target_peer_id → static HTTP origin` for fetching another peer's
/// published content sites over HTTP-poll. App-tier (frontend) state,
/// stored under OUR peer. NOT canonical discovery (that is the target
/// peer's advertised transport profile); see `content_site::origins`.
/// e.g. `site_origins_prefix(APP_ID, pid)` →
/// `"/{pid}/app/entity-browser/site-origins/"`
pub fn site_origins_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/site-origins/", peer_id, app_id)
}

/// Registry entry for one target peer's HTTP origin.
/// e.g. `site_origin_path(APP_ID, pid, "PEERB")` →
/// `"/{pid}/app/entity-browser/site-origins/PEERB"`
pub fn site_origin_path(app_id: &str, peer_id: &str, target_peer_id: &str) -> String {
    format!("{}{}", site_origins_prefix(app_id, peer_id), target_peer_id)
}

/// Prefix for the **feed follow** registry — `subject peer id → an
/// `app/feed/follow` record`. Flat, one level, the same shape as the
/// site-origin registry above (so the same immediate-children listing read is
/// correct for it).
///
/// ⚠ **App-scoped, NOT window-scoped, and that is a modelling decision rather
/// than convenience.** Who a person follows is a property of their profile: two
/// Feed windows open at once must agree, and closing one must not unfollow
/// anybody. Putting it under `workspace/windows/{id}/state` would make the
/// answer depend on which window you asked — and would inherit the reused-slot
/// hazard (AP42) for state that has nothing to do with a slot.
///
/// `APP-CONVENTION-FEED` §2.4 makes a follow record **the reader's private
/// data** that nothing publishes, so the path is ours to choose and no
/// cross-impl consumer depends on it.
/// e.g. `"/{pid}/app/entity-browser/feed-follows/"`
pub fn feed_follows_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/feed-follows/", peer_id, app_id)
}

/// One follow record, keyed by the peer being followed.
/// e.g. `feed_follow_path(APP_ID, pid, "PEERB")` →
/// `"/{pid}/app/entity-browser/feed-follows/PEERB"`
pub fn feed_follow_path(app_id: &str, peer_id: &str, subject_peer_id: &str) -> String {
    format!("{}{}", feed_follows_prefix(app_id, peer_id), subject_peer_id)
}

/// Prefix for the publishers a person **added** to their Apps list —
/// `APP-CONVENTION-APPLICATION` §2.6's *sources* (`B-133`). e.g.
/// `"/{pid}/app/entity-browser/app-sources/"`
///
/// ⚠ **Host-private by the convention's own words** (§2.6: *"sources stay the
/// host's for now … pinned beside [the adoption record] once a second host
/// wants to share them"*), and app-scoped for `feed_follows_prefix`'s reason:
/// two Apps windows agree about what is in the list.
pub fn app_sources_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/app-sources/", peer_id, app_id)
}

/// One added publisher, keyed by its peer id.
pub fn app_source_path(app_id: &str, peer_id: &str, publisher: &str) -> String {
    format!("{}{}", app_sources_prefix(app_id, peer_id), publisher)
}

/// Prefix for the apps a person **ran** (`B-257`): one record per app, keyed
/// by R12's `{id}-{h}`. e.g. `"/{pid}/app/entity-browser/app-ran/"`
///
/// ⚠ Host-private, for [`app_sources_prefix`]'s reason. Running an app from a
/// publisher the person never added is what puts **that one app** in their
/// list — the operator, 2026-12-02: *"that would be enough of a signal to put
/// it in."*
pub fn app_ran_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/app-ran/", peer_id, app_id)
}

/// One ran app, keyed by its R12 state key `{id}-{h}`.
pub fn app_ran_path(app_id: &str, peer_id: &str, state_key: &str) -> String {
    format!("{}{}", app_ran_prefix(app_id, peer_id), state_key)
}

/// Prefix for **one registry's walk** (`B-257` chunk 3): which of the names a
/// pinned registry binds publish apps, read a few at a time. e.g.
/// `"/{pid}/app/entity-browser/registry-walk/{registry}/"`
///
/// ⚠ Cache class, host-private: every record under it is re-derivable from the
/// registry's signed root and the publishers' own, and is re-read when stale.
/// Keyed by the registry's peer id, so a second pin walks into its own prefix.
fn registry_walk_prefix(app_id: &str, peer_id: &str, registry: &str) -> String {
    format!("/{}/app/{}/registry-walk/{}/", peer_id, app_id, registry)
}

/// The registry's name listing, as last enumerated.
pub fn registry_walk_names_path(app_id: &str, peer_id: &str, registry: &str) -> String {
    format!("{}names", registry_walk_prefix(app_id, peer_id, registry))
}

/// Prefix for what each name was found to carry, one record per name.
pub fn registry_walk_reads_prefix(app_id: &str, peer_id: &str, registry: &str) -> String {
    format!("{}read/", registry_walk_prefix(app_id, peer_id, registry))
}

/// What one name was found to carry.
pub fn registry_walk_read_path(app_id: &str, peer_id: &str, registry: &str, name: &str) -> String {
    format!("{}{}", registry_walk_reads_prefix(app_id, peer_id, registry), name)
}

/// Prefix for the **gatherer** registry — peers this profile will read OTHER
/// authors through (`APP-CONVENTION-FEED` §6). e.g.
/// `"/{pid}/app/entity-browser/feed-gatherers/"`
///
/// ⚠ **Separate from `feed-follows/` because it is a different relationship**,
/// not a flag on the same one: you *follow* Alice to read Alice, and you name
/// Greg to be able to read **anybody** through Greg's mirrors. A gatherer need
/// not be followed and a followed peer need not gather.
///
/// It is ours and local, for §2.4's reason one convention over — a follow record
/// is *"the reader's private data"* that nothing publishes, and so is this. §6
/// names no path for it because it names **no discovery mechanism at all**: a
/// reader has no way to learn a gatherer exists, which is why this is a list
/// somebody types rather than one anything infers.
pub fn feed_gatherers_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/feed-gatherers/", peer_id, app_id)
}

/// One gatherer record, keyed by the gatherer's peer id.
pub fn feed_gatherer_path(app_id: &str, peer_id: &str, gatherer_peer_id: &str) -> String {
    format!("{}{}", feed_gatherers_prefix(app_id, peer_id), gatherer_peer_id)
}

/// Prefix for the peer-supersession registry — `retired_peer_id → the peer that
/// replaced it`. Flat, one level, same shape as the site-origin registry (so the
/// same `tree_children_async` immediate-children read is correct for it, on
/// both arms — `B-93`(2)'s converse half).
/// e.g. `"/{pid}/app/entity-browser/peer-supersessions/"`
pub fn peer_supersessions_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/peer-supersessions/", peer_id, app_id)
}

/// One supersession record.
/// e.g. `peer_supersession_path(APP_ID, pid, "PEERA")` →
/// `"/{pid}/app/entity-browser/peer-supersessions/PEERA"`
pub fn peer_supersession_path(app_id: &str, peer_id: &str, retired_peer_id: &str) -> String {
    format!("{}{}", peer_supersessions_prefix(app_id, peer_id), retired_peer_id)
}

/// Prefix for the **app-tier** site-cache preferences for a cached foreign
/// site — the browser's own bookkeeping (visit count, bookmarked, is-home,
/// last-viewed-page). The FIELD-SPLIT counterpart to the SDK-tier provenance
/// ledger (`domain::content_site::cache` (the app), which lives under
/// `/{me}/system/cache/...`): provenance is uniform across every L5 app and is
/// SDK-tier; preferences are genuinely Content-Site-specific and stay in the
/// app namespace. Keyed by `(foreign_peer, site)`, mirroring the content tail.
/// e.g. `site_cache_pref_prefix(APP_ID, me, "BOB", "blog")` →
/// `"/{me}/app/entity-browser/site-cache/BOB/sites/blog/"`
pub(crate) fn site_cache_pref_prefix(
    app_id: &str,
    peer_id: &str,
    foreign_peer_id: &str,
    site_id: &str,
) -> String {
    format!(
        "/{}/app/{}/site-cache/{}/sites/{}/",
        peer_id, app_id, foreign_peer_id, site_id
    )
}

/// The whole app-tier site-cache preferences ledger prefix — every
/// `(peer, site)` preference record this peer holds. A Worker-arm surface
/// that reads preferences (the site-aware Content Site window) must observe
/// this prefix, exactly like the SDK-tier provenance ledger
/// (`domain::content_site::cache::provenance_prefix` (the app)) — the cache mirror only
/// feeds subscribed prefixes (`feedback_worker_cache_get_needs_subscription`).
/// e.g. `site_cache_prefix(APP_ID, me)` → `"/{me}/app/entity-browser/site-cache/"`
pub fn site_cache_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/site-cache/", peer_id, app_id)
}

/// Leaf path of the preference record for one `(peer, site)` — the `prefs`
/// entity under [`site_cache_pref_prefix`]. `peer` may be MY own id (prefs on
/// an owned site, e.g. is-home) or a foreign id (prefs on a cached site); the
/// keying is uniform either way.
/// e.g. `site_cache_prefs_path(APP_ID, me, "BOB", "blog")` →
/// `"/{me}/app/entity-browser/site-cache/BOB/sites/blog/prefs"`
pub fn site_cache_prefs_path(
    app_id: &str,
    peer_id: &str,
    site_peer_id: &str,
    site_id: &str,
) -> String {
    format!(
        "{}prefs",
        site_cache_pref_prefix(app_id, peer_id, site_peer_id, site_id)
    )
}

/// Path to the **derived site index** — a small app-tier cache of every site
/// my store holds (owned + cached), refreshed by an async
/// `domain::content_site::discovery::list_all_sites` (the app) type-query and read
/// synchronously by surfaces that can't await (the Settings picker). The query
/// is the source of truth; this is just its materialized, subscribable result —
/// a sync surface reads it, and a normal subscription on this path re-renders
/// the surface when a refresh repopulates it.
/// e.g. `site_index_path(APP_ID, me)` → `"/{me}/app/entity-browser/site-index"`
pub fn site_index_path(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/site-index", peer_id, app_id)
}

/// Prefix for the **user-defined themes** — one entity per theme, keyed by
/// its registered name, on the system peer. The runtime theme registry
/// (`theme_tokens`) is a rebuildable projection of this prefix, synced by
/// the app-level watch in `shell::user_themes` (the app) (a Worker-arm reader needs
/// that subscription for the cache mirror to feed the listing).
/// e.g. `user_themes_prefix(APP_ID, me)` → `"/{me}/app/entity-browser/themes/"`
pub fn user_themes_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/themes/", peer_id, app_id)
}

/// Path for one user theme entity, keyed by theme name (validated
/// `[a-z0-9-]` — see `theme_tokens::validate_theme_name` — so it is always
/// a safe single path segment).
pub fn user_theme_path(app_id: &str, peer_id: &str, name: &str) -> String {
    format!("{}{}", user_themes_prefix(app_id, peer_id), name)
}

/// Prefix for the **connector registry** — the durable, user-editable list of
/// signaling nodes this deployment may rendezvous through (§5.5 of
/// `REVIEW-CONNECTIVITY-LAYER-COHERENCE-2026-08-11`). One entity per node.
///
/// e.g. `connectors_prefix(APP_ID, me)` → `"/{me}/app/entity-browser/connectors/"`
///
/// This is a *list of peers we know how to reach*, deliberately the same shape
/// as any other peer (peer-id + address). It is NOT an address book for data
/// peers — routes to those are kernel-owned transport profiles
/// (`transport_profiles.rs`). A connector is infrastructure the user chose:
/// "my connector, or a community's".
pub fn connectors_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/connectors/", peer_id, app_id)
}

/// Path for one connector, keyed by the **node's peer-id** — which is unique
/// per node and already a safe single path segment (Base58, validated by
/// `adapters::connectivity::connectors::validate_node_peer_id` (the app) before it is ever used here).
///
/// Keying by peer-id rather than a nickname means re-adding the same node is an
/// idempotent overwrite instead of a duplicate row pointing at one node.
pub fn connector_path(app_id: &str, peer_id: &str, node_peer_id: &str) -> String {
    format!("{}{}", connectors_prefix(app_id, peer_id), node_peer_id)
}

/// The **selected** connector — which entry of the registry provisioning should
/// use. A single entity holding one node peer-id, deliberately NOT a `selected`
/// flag on each row: a flag makes "exactly one is selected" an invariant that
/// two writers can break, and a half-broken selection is invisible.
///
/// Lives *outside* [`connectors_prefix`] so a listing of the registry never has
/// to filter the selection entity out of its own rows.
pub fn connector_selection_path(app_id: &str, peer_id: &str) -> String {
    settings_path(app_id, peer_id, "connector-selection")
}

/// Prefix for the **file offers** this peer is serving — one manifest entity
/// per offered file (`domain::files::file_offer` (the app)). A counterpart *lists this prefix on
/// our tree*, so unlike most app-tier state it is read by strangers: it is the
/// browser's answer to the native peer's `local/files` share, and the reason a
/// browser can be the serving side of a transfer at all.
///
/// The bytes themselves live in `system/content` (hash-addressed, chunked);
/// these entities are what give a hash a filename.
///
/// e.g. `offers_prefix(APP_ID, me)` → `"/{me}/app/entity-browser/offers/"`
pub fn offers_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/offers/", peer_id, app_id)
}

/// Path for one offer, keyed by the **hex of its blob hash** — already a safe
/// single segment, and content-derived, so re-offering identical bytes is an
/// idempotent overwrite rather than a duplicate row for one file.
pub fn offer_path(app_id: &str, peer_id: &str, offer_id: &str) -> String {
    format!("{}{}", offers_prefix(app_id, peer_id), offer_id)
}

/// Prefix for the **shares** this peer publishes — the generalization of
/// [`offers_prefix`] to any kind of published thing (`domain::share` (the app)). Like
/// offers, a counterpart lists this prefix *on our tree*, so it is app-tier
/// state read by strangers.
///
/// **This path is provisional and lives here alone on purpose.** The design
/// argues a share belongs in a system namespace — a share only one app's
/// namespace can name is not shareable, and `entity-workbench-go` put its
/// equivalent at `system/config/local/files/*`. But inventing a `system/`
/// convention unilaterally is what AGENTS-STANDARD forbids, so it stays app-tier
/// until arch rules (`ROUTING-2026-08-16-g` Q2). Keeping both helpers as the
/// only construction sites makes that migration one edit.
pub fn shares_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/shares/", peer_id, app_id)
}

/// Path for one share. `share_id` is `domain::share::Share::id` (the app) — the blob hex
/// for a content share, a prefix slug for a subtree share; both already safe
/// single segments, and both content/target-derived so a re-share is an
/// idempotent overwrite rather than a duplicate row.
pub fn share_path(app_id: &str, peer_id: &str, share_id: &str) -> String {
    format!("{}{}", shares_prefix(app_id, peer_id), share_id)
}

/// The share reconcile's ledger: one record per `system/capability` policy key
/// it authored — what it wrote there, and what it is withdrawing and has not
/// yet seen revoked (`B-164`, `domain::share::LedgerRecord` (the app)). Beside the shares
/// rather than under them, so a listing of the shares is only shares.
pub fn share_policy_ledger_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/share-policy/", peer_id, app_id)
}

/// One ledger record. `policy_key` is a hex identity, a Base58 PeerID or
/// `default` — each a safe single segment.
pub fn share_policy_ledger_path(app_id: &str, peer_id: &str, policy_key: &str) -> String {
    format!("{}{}", share_policy_ledger_prefix(app_id, peer_id), policy_key)
}

/// Every conversation this peer keeps current (`B-333`, DX §20-6): one record
/// per conversation and other member, `{conversation_id}/{other}`, of type
/// [`crate::chat::CONVERSATION_KEEP_TYPE`]. Host-local, like the folder members.
pub fn conversation_keeps_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/conversation-keeps/", peer_id, app_id)
}

/// One keep: this peer keeps `other`'s side of `conversation_id` current.
pub fn conversation_keep_path(app_id: &str, peer_id: &str, conversation_id: &str, other: &str) -> String {
    format!("{}{}/{}", conversation_keeps_prefix(app_id, peer_id), conversation_id, other)
}

/// The peers this peer pulls each of its folders from (`DESIGN-2026-11-27-s` §3): one
/// record per `(folder, remote)` at `{prefix}{folder_id}/{remote_peer_id}`. ⭐ **Both
/// prefixes are `files/{folder_id}/`**, the local one here and the same id at the remote
/// (FILES A7-1), so a record names no prefix and none can be steered (A7-2).
///
/// Host-local and off the folder (F-14, A10-1). Provisional: Q10's K-1 rules out any one
/// host's `app/{app-id}/`, and DRAFT 1 names the portable path.
pub fn folder_members_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/folder-members/", peer_id, app_id)
}

/// One member record: this peer pulls `files/{folder_id}/` from `remote_peer_id`.
pub fn folder_member_path(app_id: &str, peer_id: &str, folder_id: &str, remote_peer_id: &str) -> String {
    format!("{}{}/{}", folder_members_prefix(app_id, peer_id), folder_id, remote_peer_id)
}

/// Where THIS peer's copy of `folder_id` came from: written when the person
/// joins a folder someone shared, absent for a folder made here. Host-local,
/// off the folder: the convention gives a folder no origin (A6-1), and this
/// decides no label and no merge — only what the window says and offers.
pub fn folder_origin_path(app_id: &str, peer_id: &str, folder_id: &str) -> String {
    format!("{}{}", folder_origin_prefix(app_id, peer_id), folder_id)
}

/// Every [`folder_origin_path`] of a peer.
pub fn folder_origin_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/folder-origin/", peer_id, app_id)
}

/// What the last sync of a kept folder found — **one record per (folder, member)**,
/// written only when the answer changes. A cache of an observation, never a choice:
/// losing it costs one sync. Per member because each member's run is its own
/// observation: keyed by folder alone, the last run to end overwrote the others',
/// and a panel with two members could not say which one was away (`B-216` item 2).
pub fn folder_sync_status_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/folder-sync/", peer_id, app_id)
}

pub fn folder_sync_status_path(app_id: &str, peer_id: &str, folder_id: &str, remote_peer_id: &str) -> String {
    format!("{}{}/{}", folder_sync_status_prefix(app_id, peer_id), folder_id, remote_peer_id)
}

/// Build a per-window results path.
pub fn window_results_path(app_id: &str, peer_id: &str, window_id: WindowId) -> String {
    workspace_path(app_id, peer_id, &format!("windows/{}/results", window_id))
}

/// The prefix every per-window slot lives under — `windows/{id}/…`.
///
/// The listing target for the window-index sweep, and the reason it is a helper
/// rather than an inline `format!`: the sweep parses ids back out of paths under
/// this prefix, so the two have to move together
/// (`window_index::ids_in_listing`).
pub fn windows_prefix(app_id: &str, peer_id: &str) -> String {
    workspace_path(app_id, peer_id, "windows/")
}

/// The **window index** — the durable list of which windows exist, as against
/// the per-window state of each one.
///
/// A sibling of `windows/`, not a child: it describes the whole set, and a child
/// of `windows/` would be indistinguishable from a window whose id happened to
/// parse. See `shell::windowing::window_index` (the app) for why the set needs recording at all —
/// `{window_id}` is a per-session ordinal, so per-window state alone cannot say
/// whose state it is.
pub fn window_index_path(app_id: &str, peer_id: &str) -> String {
    workspace_path(app_id, peer_id, "window-index")
}

/// The **window layout** — *where* the windows are: the desks, each desk's
/// parcel and who is in which slot, the desk in view, and which window fills a
/// one-at-a-time surface.
///
/// The index's sibling, on the same peer (**PRIMARY**, by the rule above: it
/// names window ids, which mean something only beside the index that holds
/// them). The guide draws the line this pair follows — *membership is portable,
/// arrangement is not* (`GUIDE-ENTITY-WORKBENCH-APP` §4.2a) — so the index is a
/// cross-impl type and this is an app-internal one, `app/entity-browser/window-layout`.
/// Not portable is not the same as not persisted: both are the workspace, and
/// both live in the tree. See `shell::windowing::window_layout` (the app).
pub fn window_layout_path(app_id: &str, peer_id: &str) -> String {
    workspace_path(app_id, peer_id, "window-layout")
}

/// The **shell's own choices** — the palette groups expanded, the peer new
/// windows open on, the name registry pinned (`B-265`). The layout's sibling,
/// on the same PRIMARY peer; app-internal, `app/entity-browser/shell-choices`.
/// See `shell::windowing::shell_choices` (the app).
pub fn shell_choices_path(app_id: &str, peer_id: &str) -> String {
    workspace_path(app_id, peer_id, "shell-choices")
}

/// Per-panel selection slot — a panel's own "what is selected here"
/// state. Panels publish here on navigate/select; other panels that
/// want to track a specific panel's cursor subscribe to this exact
/// path.
///
/// Path namespace uses **panels**, not **windows** — matches
/// workbench-go's rename (`workspace/panels/{id}/selection`).
/// Rust-side type stays `WindowId` for now; the `windows` vs `panels`
/// distinction is purely on-disk / on-wire for cross-impl portability
/// of the selection schema. The full window-id → panel-id rename in
/// Rust code is tracked separately (design doc §11 deferred item).
///
/// e.g., `panel_selection_path(APP_ID, pid, 5)` →
/// `"/{pid}/app/entity-browser/workspace/panels/5/selection"`
pub fn panel_selection_path(app_id: &str, peer_id: &str, window_id: WindowId) -> String {
    workspace_path(app_id, peer_id, &format!("panels/{}/selection", window_id))
}

/// App-aggregate selection slot — the flat-app analog of the Go
/// reference's per-screen aggregate. Panels publish here on
/// navigate/select with `Propagation::App`; consumers (future
/// inspector, KB co-orient, …) subscribe to this exact path.
///
/// e.g., `app_selection_path(APP_ID, pid)` →
/// `"/{pid}/app/entity-browser/workspace/selection"`
pub fn app_selection_path(app_id: &str, peer_id: &str) -> String {
    workspace_path(app_id, peer_id, "selection")
}

/// Prefix path for the app's event log entries.
/// Each entry lives at `{prefix}{seq:020}` where `seq` is a monotonic counter.
pub fn event_log_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/event-log/", peer_id, app_id)
}

/// Path for a specific event log entry by sequence number.
pub fn event_log_entry_path(app_id: &str, peer_id: &str, seq: u64) -> String {
    format!("/{}/app/{}/event-log/{:020}", peer_id, app_id, seq)
}

/// Prefix path for the app's connected-peers registry. Each connected
/// remote peer is recorded as one entity under this prefix.
pub fn connections_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/connections/", peer_id, app_id)
}

/// Path for a specific connection entry, keyed by remote peer id.
pub fn connection_entry_path(app_id: &str, peer_id: &str, remote_pid: &str) -> String {
    format!("/{}/app/{}/connections/{}", peer_id, app_id, remote_pid)
}

/// Prefix for the app's per-peer authorization mirror. Each authorized
/// remote peer is recorded as one entity here holding the granted
/// **profile name** (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §4`). Kept
/// separate from [`connections_prefix`] so the fire-and-forget connect
/// path (which overwrites the whole connection entity) can never clobber
/// the authorization state.
pub fn authz_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/authz/", peer_id, app_id)
}

/// Path for a specific authorization mirror entry, keyed by remote peer
/// id. Written only by the authorize/revoke action, never by connect.
pub fn authz_entry_path(app_id: &str, peer_id: &str, remote_pid: &str) -> String {
    format!("/{}/app/{}/authz/{}", peer_id, app_id, remote_pid)
}

/// Prefix for **what the person calls each peer** (`B-232` item 7): a
/// petname, local and chosen by the person, never the peer's own claim. A
/// sibling of the connections registry for `authz`'s reason — the connect
/// path overwrites a connection row whole, and a name must survive it.
pub fn peer_names_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/peer-names/", peer_id, app_id)
}

/// Path for the person's name for one peer, keyed by its peer id.
pub fn peer_name_path(app_id: &str, peer_id: &str, remote_pid: &str) -> String {
    format!("/{}/app/{}/peer-names/{}", peer_id, app_id, remote_pid)
}

/// Prefix for the connections the person chose to **Ignore**
/// (`REFERENCE-CONNECTIONS-UI` §5): one entity per peer, keyed by the key the
/// desktop reports a connection under (its identity-hash hex), so a Requests row
/// can be ignored before anyone knows its peer id. Hidden for good; it grants
/// and refuses nothing (a connected peer sees what is shared with it, and an
/// ignored one is shared nothing).
pub fn ignored_peers_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/peers-ignored/", peer_id, app_id)
}

/// Path for one ignored connection, keyed as [`ignored_peers_prefix`] says.
pub fn ignored_peer_path(app_id: &str, peer_id: &str, key: &str) -> String {
    format!("/{}/app/{}/peers-ignored/{}", peer_id, app_id, key)
}

/// Prefix for the **backend-auth observation mirror** — the local, watchable
/// cache of a remote backend's authorization state
/// (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §2, §3 Step 3`). The observability read
/// is an async one-shot `execute` against a remote backend B (its
/// `system/peer/session/*` + `system/capability/policy/*`); the derived rows
/// are written here on the local system peer so the synchronous window render
/// can read them and a `WindowWatch` on this prefix wakes the re-render. One
/// entity per observed backend, keyed by backend peer id. Distinct from
/// [`authz_prefix`] (which mirrors *our* grant decisions) — this mirrors what
/// B's own tree reports.
pub fn backend_auth_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/backend-auth/", peer_id, app_id)
}

/// Path for one backend's observation entity, keyed by backend peer id.
pub fn backend_auth_entry_path(app_id: &str, peer_id: &str, backend_pid: &str) -> String {
    format!("/{}/app/{}/backend-auth/{}", peer_id, app_id, backend_pid)
}

/// Prefix for the hosted-peer registry. Every peer the app hosts
/// (primary + frontend + backend) is recorded as one entity under this
/// prefix in the system (primary) peer's tree. Peer-aware windows
/// subscribe here and render the roster directly from the tree, like
/// every other entity-backed window — this is the single
/// peer-membership reactivity mechanism (the in-tree peer registry).
pub fn peers_registry_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/system/peers/", peer_id, app_id)
}

/// Path for a single hosted-peer registry record, keyed by hosted peer
/// id. Mirrors [`connection_entry_path`]'s shape.
pub fn peer_registry_entry_path(app_id: &str, peer_id: &str, hosted_pid: &str) -> String {
    format!("/{}/app/{}/system/peers/{}", peer_id, app_id, hosted_pid)
}

/// Prefix for the **authoritative peer roster** — the durable spawn list
/// that replaces the localStorage `entity_peers` lines (set A). One PUBLIC
/// entity per peer (`{peer_id, mode, label}`, NO private key — design §13
/// inv. 8) under the system peer's tree, keyed on the **seed-derived id**.
/// Distinct from [`peers_registry_prefix`] (`system/peers/`, the *derived*
/// display set C) so the authoritative source and the display projection
/// stay separable during the migration. Boot reads this to know which peers
/// to spawn; the private key for each is fetched from the localStorage vault
/// by id.
pub fn roster_prefix(app_id: &str, peer_id: &str) -> String {
    format!("/{}/app/{}/system/roster/", peer_id, app_id)
}

/// Path for a single authoritative roster entry, keyed by the seed-derived
/// hosted peer id. See [`roster_prefix`].
pub fn roster_entry_path(app_id: &str, peer_id: &str, hosted_pid: &str) -> String {
    format!("/{}/app/{}/system/roster/{}", peer_id, app_id, hosted_pid)
}

/// Prefix under an author's namespace holding their messages for one
/// conversation. Trailing slash — a subscribe/list prefix.
///
/// `/{author}/app/chat/{conversation_id}/messages/`
pub fn conversation_messages_prefix(author: &str, conversation_id: &str) -> String {
    format!("/{}/app/chat/{}/messages/", author, conversation_id)
}

/// The conversation id [`conversation_messages_prefix`] built `prefix` from, for
/// `author`; `None` for any other path. Its one inverse, so a reader of a
/// conversation share never re-spells the layout (`B-323`).
pub fn conversation_of_messages_prefix<'a>(author: &str, prefix: &'a str) -> Option<&'a str> {
    let id = prefix.strip_prefix('/')?.strip_prefix(author)?.strip_prefix("/app/chat/")?.strip_suffix("/messages/")?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_prefix_reads_back_to_its_id_and_nothing_else_does() {
        let p = conversation_messages_prefix("PA", "c0ffee");
        assert_eq!(conversation_of_messages_prefix("PA", &p), Some("c0ffee"));
        assert_eq!(conversation_of_messages_prefix("PB", &p), None, "another author's prefix");
        assert_eq!(conversation_of_messages_prefix("PA", "/PA/app/chat/c0ffee/"), None);
        assert_eq!(conversation_of_messages_prefix("PA", "/PA/app/chat/a/b/messages/"), None);
        assert_eq!(conversation_of_messages_prefix("PA", "/PA/app/chat//messages/"), None);
    }

    #[test]
    fn workspace_path_builds_correctly() {
        let path = workspace_path(APP_ID, "PEER1", "ui/selection");
        assert_eq!(path, "/PEER1/app/entity-browser/workspace/ui/selection");
    }

    #[test]
    fn settings_path_builds_correctly() {
        let path = settings_path(APP_ID, "PEER1", "ui");
        assert_eq!(path, "/PEER1/app/entity-browser/settings/ui");
    }

    #[test]
    fn window_state_path_builds_correctly() {
        let path = window_state_path(APP_ID, "PEER1", 5);
        assert_eq!(path, "/PEER1/app/entity-browser/workspace/windows/5/state");
    }

    #[test]
    fn window_layout_path_is_the_index_sibling() {
        assert_eq!(
            window_layout_path(APP_ID, "PEER1"),
            "/PEER1/app/entity-browser/workspace/window-layout"
        );
    }

    #[test]
    fn shell_choices_path_is_the_layout_sibling() {
        assert_eq!(
            shell_choices_path(APP_ID, "PEER1"),
            "/PEER1/app/entity-browser/workspace/shell-choices"
        );
    }

    #[test]
    fn window_results_path_builds_correctly() {
        let path = window_results_path(APP_ID, "PEER1", 5);
        assert_eq!(path, "/PEER1/app/entity-browser/workspace/windows/5/results");
    }

    #[test]
    fn panel_selection_path_builds_correctly() {
        let path = panel_selection_path(APP_ID, "PEER1", 5);
        assert_eq!(
            path,
            "/PEER1/app/entity-browser/workspace/panels/5/selection"
        );
    }

    #[test]
    fn app_selection_path_builds_correctly() {
        let path = app_selection_path(APP_ID, "PEER1");
        assert_eq!(path, "/PEER1/app/entity-browser/workspace/selection");
    }

    #[test]
    fn peers_registry_paths_build_correctly() {
        assert_eq!(
            peers_registry_prefix(APP_ID, "SYS1"),
            "/SYS1/app/entity-browser/system/peers/"
        );
        assert_eq!(
            peer_registry_entry_path(APP_ID, "SYS1", "PEER2"),
            "/SYS1/app/entity-browser/system/peers/PEER2"
        );
    }

    #[test]
    fn backend_auth_paths_build_correctly() {
        assert_eq!(
            backend_auth_prefix(APP_ID, "SYS1"),
            "/SYS1/app/entity-browser/backend-auth/"
        );
        assert_eq!(
            backend_auth_entry_path(APP_ID, "SYS1", "BPID"),
            "/SYS1/app/entity-browser/backend-auth/BPID"
        );
    }

    #[test]
    fn site_cache_pref_prefix_builds_correctly() {
        assert_eq!(
            site_cache_pref_prefix(APP_ID, "ME", "BOB", "blog"),
            "/ME/app/entity-browser/site-cache/BOB/sites/blog/"
        );
    }

    #[test]
    fn site_cache_prefix_and_prefs_path_build_correctly() {
        // The broad ledger prefix (what a site-aware window subscribes).
        assert_eq!(
            site_cache_prefix(APP_ID, "ME"),
            "/ME/app/entity-browser/site-cache/"
        );
        // A leaf prefs record nests the `prefs` entity under the per-site prefix,
        // so it sits inside the broad ledger prefix (subscription covers it).
        let leaf = site_cache_prefs_path(APP_ID, "ME", "BOB", "blog");
        assert_eq!(leaf, "/ME/app/entity-browser/site-cache/BOB/sites/blog/prefs");
        assert!(leaf.starts_with(&site_cache_prefix(APP_ID, "ME")));
        assert!(leaf.starts_with(&site_cache_pref_prefix(APP_ID, "ME", "BOB", "blog")));
        // Owned-site prefs key by my own id — uniform with the cached case.
        assert_eq!(
            site_cache_prefs_path(APP_ID, "ME", "ME", "demo"),
            "/ME/app/entity-browser/site-cache/ME/sites/demo/prefs"
        );
    }

    #[test]
    fn parameterized_app_id_changes_namespace() {
        // Demonstrates the parameterization: a different app_id yields a
        // different namespace, so the same helpers can serve any app.
        let path = workspace_path("other-app", "PEER1", "x");
        assert_eq!(path, "/PEER1/app/other-app/workspace/x");
    }
}
