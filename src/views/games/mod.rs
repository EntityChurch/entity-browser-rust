//! The Apps window — the JS-apps platform surface.
//!
//! **One** window over **both** app-sets. The `games` / `apps` split is a
//! *storage* partition (`/{peer}/apps/{set}/…`, decided at ingest by
//! [`paths::set_for_type`]) and it stays exactly that; it stopped being a
//! *window* partition when Games and Apps merged here. A person looking for
//! something to open should not have to know which of two windows a publisher's
//! `type` field routed it to — they get one launcher and a row of category
//! chips ([`crate::apps::category`]).
//!
//! The launcher lists every set's apps in one grid and runs the selected one in
//! a **sandboxed iframe** (the entity-apps host contract).
//!
//! State model (all entity-backed):
//! - **catalog + bundles** live in the tree under `/{peer}/apps/{set}/…`
//!   ([`crate::apps`]), one catalog per set, each with its own source
//!   resolution ([`app_source`]); populated from a registered origin / publish
//!   ingest. With no apps present the launcher shows the empty state. (A baked
//!   demo token is seeded only under the e2e-only `demo-apps` feature — see
//!   [`Token`].)
//! - **which app is open, and which filter is selected** are window view-state
//!   ([`AppViewState`]) at the per-window state path — so both survive rebuilds
//!   and reload.
//! - **per-app save-state** is written by the host loop (`dom::games`) under
//!   `app_paths::app_save_path` (keyed by set, so ids don't collide).
//!
//! **A selection is `(set, id)`, never a bare id.** Ids are only unique *within*
//! a set — which is why `app_save_path` is set-keyed — so with both catalogs in
//! one window a bare id can name two different apps with two different saves.
//! It travels through the DOM event as `"{set}/{id}"` ([`parse_selection`]).

/// The player bar's size affordances (expand-in-window / fill-the-screen) as
/// rules, so the labels and what is offered are covered by `make test` rather
/// than living inside `create_element` calls.
pub mod stage;

#[allow(unused_imports)]
use crate::action::Action;
#[allow(unused_imports)]
use crate::peers::Peers;
#[allow(unused_imports)]
use crate::window::{WindowId, WindowType, WindowView};

use crate::apps::category;
use crate::apps::format::{AppBundle, AppCatalog, AppEntry};
#[cfg(feature = "demo-apps")]
use crate::apps::format::APP_CATALOG_TYPE;
use crate::apps::paths;
use crate::window_watch::WindowWatch;
use entity_entity::Entity;

/// `WindowEvent` name a launcher tile / back button emits. Value = `"{set}/{id}"`
/// naming the app to open, or `""` to return to the grid. Defined here (not in
/// the wasm-only `dom` module) so the native `handle_action` can match on it.
pub const SELECT_EVENT: &str = "select_game";

/// `WindowEvent` name a category chip emits. Value = the chip key
/// ([`crate::apps::category`]), `"all"` for no filter.
pub const FILTER_EVENT: &str = "filter_apps";

/// Open (`"1"`) or leave (`""`) the Saves panel.
pub const SAVES_PANEL_EVENT: &str = "apps_saves";
/// Expand one save's backup list. Value = `"{set}/{id}"`, `""` to collapse.
pub const SAVES_FOCUS_EVENT: &str = "apps_saves_focus";
/// Snapshot a save. Value = `"{set}/{id}"`.
pub const SAVES_BACKUP_EVENT: &str = "apps_saves_backup";
/// Copy a snapshot back over the live save. Value = `"{set}/{id}/{stamp}"`.
pub const SAVES_RESTORE_EVENT: &str = "apps_saves_restore";
/// Delete a snapshot. Value = `"{set}/{id}/{stamp}"`.
pub const SAVES_DROP_EVENT: &str = "apps_saves_drop";
/// Choose the peer that send / import talks to. Value = its peer-id.
pub const SAVES_TARGET_EVENT: &str = "apps_saves_target";
/// Offer a save to the chosen peer. Value = `"{set}/{id}"`.
pub const SAVES_SEND_EVENT: &str = "apps_saves_send";
/// Ask the chosen peer what saves it is offering. Value unused.
pub const SAVES_SCAN_EVENT: &str = "apps_saves_scan";
/// Pull one of those and file it. Value = the offer id.
pub const SAVES_IMPORT_EVENT: &str = "apps_saves_import";
/// Download a save (`"{set}/{id}"`) or a backup (`"{set}/{id}/{stamp}"`) as a
/// `.entitysave` file.
pub const SAVES_DOWNLOAD_EVENT: &str = "apps_saves_download";
/// A save file was picked from this device; its bytes wait in
/// [`SavesUi::picked`].
pub const SAVES_PICKED_EVENT: &str = "apps_saves_picked";

/// Split a `"{set}/{id}/{stamp}"` backup reference. The id is taken from the
/// LEFT of the last `/` so an id containing a slash cannot swallow the stamp.
pub fn parse_backup_ref(value: &str) -> Option<(&str, &str, u64)> {
    let (set, rest) = value.split_once('/')?;
    let (id, stamp) = rest.rsplit_once('/')?;
    if set.is_empty() || id.is_empty() {
        return None;
    }
    Some((set, id, stamp.parse().ok()?))
}

/// Epoch milliseconds. Backup stamps are the only clock this window reads.
fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// The Saves panel's cross-peer half — **in memory, deliberately**.
///
/// Which peer you are sending to, and what a scan just found, are
/// action-in-progress rather than facts about the tree: they mean nothing after
/// a reload, and a tree-backed copy would be one more mirror to keep honest
/// (the same reasoning as `dial_markers`). The panel's durable state — which
/// panel is open, which row is expanded — stays in [`AppViewState`].
///
/// # ⚠ B-50 listed this window and the listing was wrong — re-decided 2026-10-29
///
/// The backlog entry read *"`saves_ui` (panel open + chosen send-to peer) — a
/// disclosure and a picked peer"*. **The disclosure half was already durable**
/// and had been since the Saves panel shipped: `panel` and `focus` are both
/// [`AppViewState`] fields at `window_state_path`, so *which panel is up* and
/// *which backup list is expanded* already survive a reload. The row conflated
/// them with the field beside them.
///
/// **The remaining half — [`Self::target`] — stays ephemeral**, and persisting
/// it would be worse than not:
/// [`saves_target`](AppWindow::saves_target) **discards a chosen peer that is
/// not currently connected** and falls back to the first one that is, on
/// purpose and for the same reason File Transfer's `effective_target` does — a
/// selection that silently outlives its peer sends into the void. A reload ends
/// every connection, so a durable `target` is a value that is *by construction*
/// ignored on the boot that reads it, until and unless that same peer dials back
/// in. That is a durable copy of a fact which is only valid while a connection
/// is live — the shape D24/AP30 make us pay for — bought for a narrow win on
/// one reconnect path.
///
/// So: nothing to do here, and the three windows B-50 was really about are
/// `access_log`, `files` and `system_monitor`.
#[derive(Default)]
pub struct SavesUi {
    /// Peer chosen for send / import. Empty = the first connected one.
    pub target: String,
    /// What the last attempt said, already written for a person.
    pub status: String,
    /// `(offer id, bundle)` pairs the last scan found.
    pub found: Vec<(String, crate::apps::saves::SaveBundle)>,
    /// A list/pull is in flight — the button says so rather than looking inert.
    pub busy: bool,
    /// A save file picked from this device, waiting for the window to import
    /// it. Taken exactly once.
    pub picked: Option<(String, Vec<u8>)>,
}

/// Split a `"{set}/{id}"` selection. Returns `None` for `""` (the grid).
///
/// A **bare id with no `/`** is a selection persisted by the pre-merge Games or
/// Apps window; its set is unknown here and is resolved against the live
/// catalogs by the caller. Returning `("", id)` rather than refusing keeps a
/// returning user on the app they left open instead of bouncing them to the
/// grid for a reason they cannot see.
pub fn parse_selection(value: &str) -> Option<(&str, &str)> {
    if value.is_empty() {
        return None;
    }
    match value.split_once('/') {
        Some((set, id)) if !id.is_empty() => Some((set, id)),
        _ => Some(("", value)),
    }
}

/// A baked demo token for one app-set — an **e2e-only test fixture**
/// (`#[cfg(feature = "demo-apps")]`, off by default). It lets the
/// launcher→sandboxed-player e2e (Phase 2h.2) render + launch a deterministic
/// app without a live origin. Production builds do NOT bake these: a real
/// deployment serves apps off a registered origin (or ingests them at publish),
/// and with none present the launcher shows the honest empty state rather than
/// fake placeholders. The old ~730 KB "bake every game" seed was dropped,
/// and the per-set demo token was demoted to this e2e-only gate.
#[cfg(feature = "demo-apps")]
struct Token {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    saves: bool,
    /// The published **fine** category (`cards`, `utility`, …; empty = none).
    /// Set to what the real corpus publishes for this app, so the e2e exercises
    /// the actual chip fold ([`crate::apps::category`]) rather than a fixture
    /// that all lands in `other`.
    category: &'static str,
    /// Launcher-card emoji (empty = letter fallback).
    glyph: &'static str,
    html: &'static str,
    /// entity-apps `type` (empty = ordinary `srcdoc` app). [`paths::APP_TYPE_L5`]
    /// marks an L5 app the host delivers via `src` (`?app-host={id}`); its `html`
    /// is an unused placeholder (the payload is browser-rust in stripped mode).
    app_type: &'static str,
    /// Declares the host's file verbs (`x-files`, [`crate::app_files`]).
    files: bool,
}

/// The minimal baked token(s) for a set (e2e-only; see [`Token`]). One small
/// game / one small app; other sets bake nothing.
#[cfg(feature = "demo-apps")]
fn demo_tokens(set: &str) -> &'static [Token] {
    match set {
        paths::GAMES_SET => &[Token {
            id: "war",
            name: "War", // i18n-ignore — e2e-only demo fixture, not in production builds
            description: "Flip the higher card to capture the pile — the classic luck game.", // i18n-ignore — e2e-only demo fixture
            saves: true,
            category: "cards", // the real corpus label for war/blackjack/solitaire
            glyph: "🃏",
            html: include_str!("fixtures/war.html"),
            app_type: "",
            files: false,
        }],
        paths::APPS_SET => &[
            Token {
                id: "calculator",
                name: "Calculator", // i18n-ignore — e2e-only demo fixture, not in production builds
                description: "A standard four-function calculator: +, −, ×, ÷, %, ±. Tap or type.", // i18n-ignore — e2e-only demo fixture
                saves: false,
                category: "utility", // the real corpus label for calculator/clock/timer
                glyph: "🧮",
                html: include_str!("fixtures/calculator.html"),
                app_type: "",
                files: false,
            },
            // L5 delivery smoke: browser-rust booted in stripped `?app-host=ping`
            // mode inside the sandboxed iframe, proving a WASM-peer payload can
            // round-trip `state` to the host (review G1/§4). `html` is an unused
            // placeholder — delivery is `src`, not `srcdoc`.
            Token {
                id: "ping",
                name: "Ping (L5)", // i18n-ignore — e2e-only demo fixture, not in production builds
                description: "L5 delivery smoke: a stripped browser-rust peer in a sandboxed iframe.", // i18n-ignore — e2e-only demo fixture
                saves: true,
                category: "", // no published category — exercises the `other` fallback
                glyph: "🛰",
                html: "<!doctype html><title>l5-placeholder</title>",
                app_type: paths::APP_TYPE_L5,
                files: false,
            },
            // The app side of the host's `x-file` verbs — the ONE fixture that
            // declares `x-files`, so the others double as the not-declared case.
            Token {
                id: "file-probe",
                name: "File Probe", // i18n-ignore — e2e-only demo fixture, not in production builds
                description: "Sends a file to the host and shows the files the host sends back.", // i18n-ignore — e2e-only demo fixture
                saves: false,
                category: "", // folds into `other`
                glyph: "📎",
                html: include_str!("fixtures/file_probe.html"),
                app_type: "",
                files: true,
            },
            // NOTE: the built-in COMPUTE programs (Life / Snake / Asteroids) are
            // NOT baked here anymore. They are the production `EMBEDDED_PROGRAMS`
            // reachable from the Programs launcher — the one honest "run a program"
            // surface (D21). Duplicating them as Apps demo tokens meant the same
            // `?app-host=<key>` payload had two launch surfaces AND put a "Life"
            // card in two windows at once; the e2e L5 phases (2h.2c/d/e) launch
            // them through the Programs window instead. Only `ping` (the L5
            // delivery smoke) stays as an Apps fixture.
        ],
        _ => &[],
    }
}

/// Seed a set's demo token(s) into the peer's tree if absent (or if the catalog
/// carries an older type tag). Arm-aware via [`Peers::seed_write`]. No-op for a
/// set with no baked token. E2e-only ([`Token`]) — not compiled into release
/// builds, so production launchers are never seeded with fixtures.
#[cfg(feature = "demo-apps")]
pub fn ensure_demo_set(peers: &Peers, peer_id: &str, set: &str) {
    let tokens = demo_tokens(set);
    if tokens.is_empty() {
        return;
    }
    let catalog = AppCatalog {
        entries: tokens
            .iter()
            .map(|t| AppEntry {
                id: t.id.to_string(),
                name: t.name.to_string(),
                description: t.description.to_string(),
                saves: t.saves,
                category: (!t.category.is_empty()).then(|| t.category.to_string()),
                glyph: (!t.glyph.is_empty()).then(|| t.glyph.to_string()),
                app_type: (!t.app_type.is_empty()).then(|| t.app_type.to_string()),
                files: t.files,
                ..Default::default()
            })
            .collect(),
    };
    let entity = catalog.to_entity();
    // Reseed when the stored catalog is absent, a stale type tag, OR baked
    // demo content drifted (e.g. a fixture gained a glyph) — comparing the
    // content data, not just the type, so presentation tweaks take effect.
    // It's still a no-op once the store matches (content-addressed dedup).
    let up_to_date = peers
        .get_entity(peer_id, &paths::catalog_path(peer_id, set))
        .map(|e| e.entity_type == APP_CATALOG_TYPE && e.data == entity.data)
        .unwrap_or(false);
    if up_to_date {
        return;
    }
    peers.seed_write(peer_id, paths::catalog_path(peer_id, set), entity);
    for t in tokens {
        peers.seed_write(
            peer_id,
            paths::bundle_path(peer_id, set, t.id),
            AppBundle::new(t.html).to_entity(),
        );
    }
}

/// ⭐⭐ **Seed ONE app in the §2 shape** — a release, its payload as content, and
/// §2.4's catalog — so a browser exercises the reader half of the cutover
/// (`B-62` increment 6b) and not only `make test`.
///
/// E2e-only, beside [`ensure_demo_set`], and **deliberately a different id**:
/// the deployed tokens stay exactly as they were, so one profile holds both
/// shapes at once — which is the mid-cutover state a returning person is
/// actually in — and the two arms are both live in the same grid. The e2e then
/// proves the §2 path end to end: §2.4 catalog → display copies on a card →
/// `ReleaseRef::verify` (R2/R1) → the payload resolved out of content (APP-3) →
/// the player mounts.
///
/// ⚠ **Minted through [`crate::apps::mint::mint_set`], never hand-built.** A
/// hand-built fixture is a second writer, and the reader would then be gated
/// against bytes the real writer never produces (`apps::view`'s rule, which is
/// why its own gate seeds through the minter).
///
/// ⚠ `category: "utility"` so the chip row this adds a card to is one that
/// already exists — a fixture must not change what the phase before it asserts.
#[cfg(feature = "demo-apps")]
pub fn ensure_demo_release(peers: &Peers, peer_id: &str) {
    use crate::apps::mint::{mint_set, SourceDeclarations};

    // The fixture DOCUMENT lives beside the other demo bundles
    // (`fixtures/release_probe.html`) rather than inside a `concat!` here —
    // same as `war.html` and `file_probe.html`, and a document in a `.html`
    // file is one a person can open. It carries the `release-probe-ran` marker
    // a gate reads out of the frame's `srcdoc`, and it asks for one key out of
    // the dataset the release pins, so §2.3's pinned arm is exercised in a
    // browser. Its own comments say why each half is there.
    const HTML: &str = include_str!("fixtures/release_probe.html");

    /// The one file the fixture's dataset carries, and the key it asks for.
    const DATASET_BUNDLE: &str = "notes";
    const DATASET_KEY: &str = "hello.txt";

    let entry = AppEntry {
        id: "release-probe".into(),
        name: "Release Probe".into(), // i18n-ignore — e2e-only demo fixture
        description: "Runs from an app/application/release, not a bundle.".into(), // i18n-ignore — e2e-only demo fixture
        category: Some("utility".into()),
        glyph: Some("📦".into()),
        ..Default::default()
    };
    let mut ing = crate::apps::ingest::IngestedApps::default();
    ing.bundles.push((entry.id.clone(), AppBundle::new(HTML)));
    let mut decls = std::collections::BTreeMap::new();
    decls.insert(
        entry.id.clone(),
        SourceDeclarations { version: Some("1.0.0".into()), ..Default::default() },
    );

    // ⭐ One declared dataset, staged the way an ingest stages one, so
    // `mint_release` turns it into §2.3's `datasets` entry plus an
    // `app/application/dataset-index` named by hash — the shape the player's
    // pinned arm serves.
    let store: std::sync::Arc<dyn entity_store::ContentStore> =
        std::sync::Arc::new(entity_store::MemoryContentStore::new());
    let mut index = crate::apps::assets::AssetIndex::default();
    // The dataset FILE's bytes — an app's own data, not host text.
    let (file_entry, file_content) =
        crate::apps::assets::stage_bytes(b"hello from a pinned dataset\n", &store) // i18n-ignore
            .expect("staging into a memory store cannot fail");
    index.entries.insert(DATASET_KEY.to_string(), file_entry);
    ing.assets.push(crate::apps::assets::IngestedBundle {
        app_id: entry.id.clone(),
        bundle: DATASET_BUNDLE.to_string(),
        index,
        content: file_content,
    });
    let mut entry = entry;
    entry.assets = vec![DATASET_BUNDLE.to_string()];
    ing.catalog.entries.push(entry);

    // A §2.4 `publisher_name` is a publisher's CLAIM about itself (R15), never
    // host text — this one is the fixture's own.
    let Ok((minted, catalog, refusals)) = mint_set(peer_id, Some("Demo".into()), &ing, &decls) // i18n-ignore
    else {
        // R7 refuses a catalog listing somebody else's release; we are minting
        // under our own peer id, so this is unreachable — and silent is still
        // wrong (D13).
        tracing::warn!("demo apps: the §2 demo mint hit R7 — nothing seeded");
        return;
    };
    if !refusals.is_empty() {
        tracing::warn!(?refusals, "demo apps: the §2 demo app refused to mint");
        return;
    }
    let catalog_entity = catalog.to_entity();
    // Idempotent on the catalog's bytes, like `ensure_demo_set` — a minted
    // release is byte-stable, so an unchanged fixture re-mints to the same
    // catalog and this is a no-op.
    let up_to_date = peers
        .get_entity(peer_id, &crate::apps::catalog::catalog_path(peer_id))
        .map(|e| e.data == catalog_entity.data)
        .unwrap_or(false);
    if up_to_date {
        return;
    }
    for e in crate::apps::mint::content_closure(&minted) {
        peers.seed_content(peer_id, e);
    }
    // ⚠ The dataset FILES' closure is the ingest's, not the mint's — a mint
    // that carried it would double every VM image (`apps::mint`'s own note).
    for b in &ing.assets {
        for e in &b.content {
            peers.seed_content(peer_id, e.clone());
        }
    }
    for app in &minted {
        peers.seed_write(peer_id, app.release_path(), app.entity.clone());
    }
    peers.seed_write(peer_id, crate::apps::catalog::catalog_path(peer_id), catalog_entity);
}

/// Seed the demo token of every app-set ([`paths::APP_SETS`]). E2e-only
/// ([`Token`]) — not compiled into release builds. (Bare publishes no longer
/// seed fixtures; an app-less publish emits no apps, matching the empty-state
/// contract.)
#[cfg(all(not(target_arch = "wasm32"), feature = "demo-apps"))]
pub fn ensure_demo_apps(peers: &Peers, peer_id: &str) {
    for set in paths::APP_SETS {
        ensure_demo_set(peers, peer_id, set);
    }
}

/// Resolve which peer's apps to display and the origin (if any) to fetch them
/// from, for a given set — the **live-consumer** source resolution.
///
/// **Foreign-first.** A deployment registers the publish peer's origin, and the
/// published apps live under THAT peer (`/{publish}/apps/{set}/…`), not under
/// the freshly-minted system peer. So a registered foreign origin wins over the
/// locally-baked demo token: we prefer one whose catalog we already hold (a
/// stable choice across frames), else the first registered origin (its catalog
/// will fetch). With **no** origins registered (plain dev / `make serve`) we
/// fall back to the local peer's baked token. `peer == me` origins are owned
/// content (already local) and skipped.
///
/// Returns `(apps_peer, Some(origin))` when fetching is possible, or
/// `(me, None)` for the local baked set.
///
/// ⚠ **"whose catalog we already hold" is a preference for STALE STATE, and it
/// is only safe because [`list_origins`](crate::content_site::origins::list_origins)
/// resolves superseded publishers out of the list first.** Read that before
/// touching either.
///
/// It shipped without that resolve and the result was measured in production on
/// 2026-09-05: after a domain re-keyed, the peer whose catalog a returning
/// profile held was the **retired** one, so this function returned the dead peer
/// on every frame, forever. **Self-reinforcing** — the new publisher could only
/// earn a catalog by being fetched, and the fetch was the thing this heuristic
/// refused to make. The stale copy is precisely what made the dead peer look
/// like the "stable" choice. The surface then reported *the publisher withheld
/// it* about a publisher that was retired and whose replacement was serving
/// those catalogs at 200.
///
/// Note what the preference does **not** buy, so nobody restores it in a worse
/// form: `list_origins` returns a peer-id-sorted list, so "the first foreign
/// origin" is *already* stable across frames. What this adds is only that a
/// newly-registered origin sorting earlier will not yank a working set out from
/// under a session — a narrow win that must never outrank liveness.
pub fn app_source(peers: &Peers, me: &str, set: &str) -> (String, Option<String>) {
    let origins = crate::content_site::origins::list_origins(peers, me);
    // A foreign origin whose catalog we already hold → stable across frames.
    //
    // ⏳ **Either shape counts, and that is load-bearing through the cutover**
    // (`B-62` increment 6b): after the writer flips, a publisher serves §2.4's
    // one catalog per publisher and no per-set `app/app-catalog` at all. Asking
    // only the deployed path would make this preference blind the day the
    // publisher moves — and the preference is what keeps a *second* registered
    // origin from yanking a working set out from under a live session.
    for (peer, origin) in &origins {
        if peer == me {
            continue;
        }
        let holds = peers.get_entity(me, &paths::catalog_path(peer, set)).is_some()
            || peers.get_entity(me, &crate::apps::catalog::catalog_path(peer)).is_some();
        if holds {
            return (peer.clone(), Some(origin.clone()));
        }
    }
    // Else the first foreign origin (its catalog fetches on first render).
    for (peer, origin) in origins {
        if peer != me {
            return (peer, Some(origin));
        }
    }
    (me.to_string(), None)
}

/// Per-window view-state: which app is open (`""` = the grid) and which
/// category chip is selected (`""`/`"all"` = no filter).
///
/// `selected` is a `"{set}/{id}"` pair ([`parse_selection`]) — see the module
/// doc on why a bare id is not enough once both sets share a window. A state
/// written by the pre-merge windows holds a bare id and still decodes; the
/// render resolves its set against the live catalogs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppViewState {
    pub selected: String,
    pub filter: String,
    /// `"saves"` = the Saves panel is up; `""` = the grid / player. A third
    /// view, not a modal: it replaces the window body, so it survives a reload
    /// like every other structural choice here.
    pub panel: String,
    /// Which save's backup list is expanded in the panel, `"{set}/{id}"`.
    pub focus: String,
}

/// Entity type for the **Apps** window's view-state (app/state/ prefix).
///
/// `AppViewState` is the shared *shape*, not a shared *slot*: the Programs
/// window persists the same fields with the same meaning-per-window but a
/// different vocabulary for `selected` (it is always a `PROGRAMS_SET` key,
/// where the Apps window's names its set), and both persist at
/// `window_state_path`, whose id is **reused** across a reload. Two windows
/// sharing one entity type at a reused key is precisely the case a type guard
/// cannot separate — so they carry distinct types and share the codec via
/// [`AppViewState::from_entity_as`] / [`AppViewState::to_entity_as`].
/// See [`crate::views::programs::PROGRAMS_VIEW_TYPE`] (AP42).
pub const APP_VIEW_TYPE: &str = "app/state/games_view";

impl AppViewState {
    /// Decode a view-state written by the Apps window.
    pub fn from_entity(entity: &Entity) -> Self {
        Self::from_entity_as(entity, APP_VIEW_TYPE)
    }

    /// Decode a view-state, refusing any entity that is not `expected_type` —
    /// the window-id slot may hold another window's leftovers (AP42).
    pub fn from_entity_as(entity: &Entity, expected_type: &str) -> Self {
        if entity.entity_type != expected_type {
            return Self::default();
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        if let Some(map) = value.as_map() {
            for (k, v) in map {
                match k.as_text() {
                    Some("selected") => out.selected = v.as_text().unwrap_or("").to_string(),
                    // Absent on a state written before the merge → `""`, which
                    // `category::passes` reads as "show everything".
                    Some("filter") => out.filter = v.as_text().unwrap_or("").to_string(),
                    Some("panel") => out.panel = v.as_text().unwrap_or("").to_string(),
                    Some("focus") => out.focus = v.as_text().unwrap_or("").to_string(),
                    _ => {}
                }
            }
        }
        out
    }

    /// Encode as the Apps window's view-state.
    pub fn to_entity(&self) -> Entity {
        self.to_entity_as(APP_VIEW_TYPE)
    }

    /// Encode under a caller-chosen entity type — see [`APP_VIEW_TYPE`].
    pub fn to_entity_as(&self, entity_type: &str) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (
                entity_ecf::Value::Text("selected".into()),
                entity_ecf::text(&self.selected),
            ),
            (
                entity_ecf::Value::Text("filter".into()),
                entity_ecf::text(&self.filter),
            ),
            (
                entity_ecf::Value::Text("panel".into()),
                entity_ecf::text(&self.panel),
            ),
            (
                entity_ecf::Value::Text("focus".into()),
                entity_ecf::text(&self.focus),
            ),
        ]));
        Entity::new(entity_type, data).unwrap()
    }
}

/// What a live-consumer fetch targets — **a mutable pointer, and only those.**
///
/// ⛔ A release, its signature and its payload are each named by a hash and are
/// deliberately NOT here: that is `crate::apps::foreign`'s rule (increment 4a),
/// which `ForeignArtifact`'s closed enum exists to force. They are fetched by
/// [`AppWindow::ensure_release`] / [`AppWindow::ensure_payload`], which cannot
/// currency-check because there is nothing a hash could go stale against.
#[cfg(target_arch = "wasm32")]
enum FetchWhat {
    Catalog,
    Bundle(String),
    /// §2.4's catalog — **the app convention's one and only mutable pointer**,
    /// one per publisher rather than one per set.
    ApplicationCatalog,
}

#[cfg(target_arch = "wasm32")]
impl FetchWhat {
    /// In-flight de-dup key, scoped by kind + whatever that kind is *per*.
    ///
    /// ⚠ **`scope` is the SET for the deployed arms and the PUBLISHER for the
    /// §2 one**, because that is what each is one-of: two sets resolving to the
    /// same publisher share one §2 catalog, and a set-scoped key would fetch it
    /// twice.
    fn key(&self, scope: &str) -> String {
        match self {
            FetchWhat::Catalog => format!("{scope}:catalog"),
            FetchWhat::Bundle(id) => format!("{scope}:bundle:{id}"),
            FetchWhat::ApplicationCatalog => format!("{scope}:application-catalog"),
        }
    }

    /// The foreign artifact this is, for
    /// [`foreign_cache`](crate::content_site::foreign_cache) — the single entry
    /// point that owns presence **and currency**. Both kinds are somebody
    /// else's bytes cached in our tree, which is why neither may be gated on
    /// "do I already have one".
    fn artifact(
        &self,
        apps_peer: &str,
        set: &str,
    ) -> crate::content_site::foreign_cache::ForeignArtifact {
        use crate::content_site::foreign_cache::ForeignArtifact;
        match self {
            FetchWhat::Catalog => ForeignArtifact::AppCatalog {
                peer: apps_peer.to_string(),
                set: set.to_string(),
            },
            FetchWhat::Bundle(id) => ForeignArtifact::AppBundle {
                peer: apps_peer.to_string(),
                set: set.to_string(),
                id: id.clone(),
            },
            FetchWhat::ApplicationCatalog => {
                ForeignArtifact::ApplicationCatalog { peer: apps_peer.to_string() }
            }
        }
    }
}

/// The window's stable English type identifier — an identity string used for
/// registry lookup / persistence, never rendered as UI text. The display label
/// resolves through `window.apps`.
pub const TYPE_NAME: &str = "Apps"; // i18n-ignore — stable type identifier, not UI text

/// Where every set's apps come from — [`app_source`] per set, in
/// [`paths::APP_SETS`] order.
///
/// Separate from the read itself so [`crate::apps::launcher`] stays free of
/// origin resolution and is gated natively: this half needs the origins
/// registry, that half needs nothing but the tree.
pub fn set_origins(peers: &Peers, me: &str) -> Vec<crate::apps::launcher::SetOrigin> {
    paths::APP_SETS
        .iter()
        .map(|set| {
            let (apps_peer, origin) = app_source(peers, me, set);
            crate::apps::launcher::SetOrigin { set, apps_peer, origin }
        })
        .collect()
}

/// **The launcher's list, off whichever shape this profile holds** — the
/// deployed per-set catalog, §2.4's per-publisher one, or both mid-cutover
/// (`crate::apps::launcher`, `B-62` increment 6b).
pub fn resolve_launcher(peers: &Peers, me: &str) -> crate::apps::launcher::Launcher {
    crate::apps::launcher::read_launcher(peers, me, &set_origins(peers, me))
}

/// An app's display name from whichever catalog still lists it, else its id —
/// a save outlives its catalog, and a file named by id is still a file.
pub fn catalog_name(peers: &Peers, me: &str, set: &str, id: &str) -> String {
    resolve_launcher(peers, me)
        .find(&format!("{set}/{id}"))
        .map(|a| a.name.clone())
        .unwrap_or_else(|| id.to_string())
}

/// The grid's input: one card per app, display copies only
/// ([`crate::dom::games::GridCard`] has why it is not an `AppEntry`).
#[cfg(target_arch = "wasm32")]
fn grid_cards(launcher: &crate::apps::launcher::Launcher) -> Vec<crate::dom::games::GridCard> {
    launcher
        .apps
        .iter()
        .map(|a| crate::dom::games::GridCard {
            set: a.set,
            id: a.id.clone(),
            name: a.name.clone(),
            description: a.description.clone(),
            glyph: a.glyph.clone(),
            icon: a.icon.clone(),
            category: a.category.clone(),
        })
        .collect()
}

/// The Apps window: one launcher over every app-set ([`paths::APP_SETS`]).
pub struct AppWindow {
    window_id: WindowId,
    peer_id: String,
    watch: WindowWatch,
    /// The Saves panel's transient half. Shared with the spawned send / scan /
    /// import tasks, which mark [`Self::watch`] themselves after mutating it —
    /// an in-memory render input owns its own dirty signal, or the panel shows
    /// a stale answer until something unrelated repaints it (AP21).
    saves_ui: std::rc::Rc<std::cell::RefCell<SavesUi>>,
    /// Whether a write under a prefix this window watches **for the launcher's
    /// sake** may rebuild it. Closed for exactly as long as a player is
    /// mounted, because a rebuild replaces the player's `<iframe>` and restarts
    /// the running app at its start screen.
    ///
    /// Two prefix families, one condition, so one gate — and they were closed a
    /// week apart because the second is only reachable from *another* window:
    ///
    ///  - **saves / backups.** This window is their writer as well as their
    ///    reader: a running app persists every few seconds, and marking dirty on
    ///    that write restarted it about a second after every move.
    ///  - **catalog / bundles.** Watched so the grid notices new app code
    ///    (`launcher_watch_prefixes`). Every Apps window watches the same
    ///    prefixes, so a catalog or bundle fetch performed by *one* of them —
    ///    another window opening, a retry, a republish — rebuilt **all** of
    ///    them, including any holding a mounted player. Reported as: start a VM,
    ///    open another app, and the VM is back at its boot screen.
    ///
    /// Neither is a suppression of something the window needs: while a player is
    /// up the launcher grid is not drawn, so there is nothing on screen for a
    /// catalog change to update, and coming back to the grid writes this
    /// window's own view state — which is *not* gated and rebuilds against the
    /// current store. The subscriptions stay live either way, so the Worker
    /// arm's cache mirror keeps filling.
    ///
    /// Set in [`Self::render_dom`] — the one place that knows which of the three
    /// views is up. See [`crate::window_watch::RebuildGate`].
    player_gate: crate::window_watch::RebuildGate,
    /// The host `message` listener for the current frame, owned for its
    /// lifetime; removed on rebuild / window drop so listeners don't stack.
    #[cfg(target_arch = "wasm32")]
    listener: std::cell::RefCell<Option<crate::dom::games::HostListener>>,
    /// Keys of in-flight live-consumer fetches so the render loop never
    /// re-spawns a fetch that's already running. Cleared on completion.
    #[cfg(target_arch = "wasm32")]
    fetching: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// Catalog refreshes already kicked this window-session. The catalog is
    /// re-fetched from the origin ONCE per open even when a cached copy exists,
    /// so a returning user whose durable store holds an OLDER catalog still
    /// sees newly-published apps. One-shot (not per-render) to avoid a storm.
    #[cfg(target_arch = "wasm32")]
    refreshed: std::cell::RefCell<std::collections::HashSet<String>>,
    /// The retry generation this window has already acted on.
    ///
    /// `refreshed` above makes a failed set unrecoverable for the life of the
    /// window — the guard cannot tell "already fetched" from "already failed",
    /// so incident B's only escape was to close and re-open. System Overview's
    /// health section can now ask for a retry
    /// ([`Remedy::RetryFailedRefreshes`](crate::doctor::Remedy)); it bumps a
    /// global counter rather than addressing this window, because the surface
    /// reporting the problem does not know which launchers exist and should not
    /// have to (AP44 — no listener registry to keep in step).
    #[cfg(target_arch = "wasm32")]
    retry_seen: std::cell::Cell<u64>,
    /// **Proof, for as long as this window lives, that a retry has somewhere to
    /// land.** Held rather than registered: the reporting surface still learns
    /// nothing about which windows exist, it only learns whether asking is
    /// worth anything — which is the difference between *"Asked"* and *"nothing
    /// happened, open the Apps window"* (audit F5). Dropped with the window, so
    /// there is no close path to remember.
    _retry_holder: crate::refresh_ledger::RetryHolder,
    /// The name of the app mounted in this window, set when the player mounts
    /// and cleared on any other view — what [`WindowView::running_app`] reports.
    running: std::cell::RefCell<Option<String>>,
    /// `{set}/{id}` of the same app — [`WindowView::running_app_key`].
    running_key: std::cell::RefCell<Option<String>>,
}

impl AppWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id,
            watch: WindowWatch::new(),
            saves_ui: std::rc::Rc::new(std::cell::RefCell::new(SavesUi::default())),
            player_gate: crate::window_watch::RebuildGate::open(),
            #[cfg(target_arch = "wasm32")]
            listener: std::cell::RefCell::new(None),
            #[cfg(target_arch = "wasm32")]
            fetching: std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
            #[cfg(target_arch = "wasm32")]
            refreshed: std::cell::RefCell::new(std::collections::HashSet::new()),
            // Start at the CURRENT generation, not zero: a window opened after
            // a retry was requested has already re-fetched from scratch, and
            // arming it again would fire a second round of fetches for nothing.
            #[cfg(target_arch = "wasm32")]
            retry_seen: std::cell::Cell::new(crate::refresh_ledger::retry_generation()),
            _retry_holder: crate::refresh_ledger::RetryHolder::new(),
            running: std::cell::RefCell::new(None),
            running_key: std::cell::RefCell::new(None),
        }
    }

    /// This window's view-state path.
    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(
            crate::app_paths::APP_ID,
            &self.peer_id,
            self.window_id,
        )
    }

    /// This window's persisted view-state, or the default.
    fn view_state(&self, peers: &Peers) -> AppViewState {
        peers
            .get_entity(&self.peer_id, &self.state_path())
            .map(|e| AppViewState::from_entity(&e))
            .unwrap_or_default()
    }

    /// The peer send / import talks to: the explicit choice while it is still
    /// connected, else the first connected peer. Same resolution as File
    /// Transfer's `effective_target`, and for the same reason — a selection
    /// that silently survives its peer going away sends into the void.
    fn saves_target(&self, peers: &Peers) -> String {
        let chosen = self.saves_ui.borrow().target.clone();
        let connected = crate::connections::read_connections(peers);
        if !chosen.is_empty() && connected.iter().any(|p| p.remote_pid == chosen) {
            return chosen;
        }
        connected
            .first()
            .map(|p| p.remote_pid.clone())
            .unwrap_or_default()
    }

    /// Say something on the panel and repaint. Every cross-peer path ends here,
    /// including the failures: a button that reports nothing is one the user
    /// presses again.
    fn say(&self, message: impl Into<String>) {
        self.saves_ui.borrow_mut().status = message.into();
        self.watch.mark_dirty();
    }

    /// Snapshot the live save under a fresh timestamp (`saves::backup_live`).
    fn backup_save(&self, peers: &Peers, set: &str, id: &str) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        use crate::apps::saves::BackupOutcome;
        // Unchanged is said rather than silently doing nothing, which reads as a
        // dead button.
        let key = match crate::apps::saves::backup_live(peers, &writer, &self.peer_id, set, id, now_ms()) {
            BackupOutcome::BackedUp => "saves.backed_up",
            BackupOutcome::Unchanged => "saves.unchanged",
            BackupOutcome::NoSave => "saves.err_no_save",
        };
        self.say(crate::i18n::t(key, &[("app", id)]));
    }

    /// Copy a snapshot back over the live save (`saves::restore_backup`).
    fn restore_save(&self, peers: &Peers, set: &str, id: &str, stamp: u64) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        // The backup list is rendered from the tree it lives in, so a missing
        // backup is reachable only if it went away between paint and click — the
        // same sentence as a missing save.
        let key = if crate::apps::saves::restore_backup(peers, &writer, &self.peer_id, set, id, stamp) {
            "saves.restored"
        } else {
            "saves.err_no_save"
        };
        self.say(crate::i18n::t(key, &[("app", id)]));
    }

    /// Forget a snapshot, and reclaim its bytes if nothing else binds them.
    fn drop_backup(&self, peers: &Peers, set: &str, id: &str, stamp: u64) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        crate::apps::saves::drop_backup(peers, &writer, &self.peer_id, set, id, stamp);
        self.say(crate::i18n::t("saves.backup_dropped", &[]));
    }

    /// The display name the catalogs give an app, else its id. Advisory — it
    /// rides along in a bundle so the far end can show a word rather than a
    /// slug, and is never what the far end files by.
    fn app_display_name(&self, peers: &Peers, set: &str, id: &str) -> String {
        catalog_name(peers, &self.peer_id, set, id)
    }

    /// Hand a save or a backup to this device as a `.entitysave` file.
    fn download_save(&self, peers: &Peers, value: &str) {
        let name_of = |set: &str, id: &str| self.app_display_name(peers, set, id);
        let bundle = match parse_backup_ref(value) {
            Some((set, id, stamp)) => {
                crate::apps::saves::bundle_backup(peers, &self.peer_id, set, id, &name_of(set, id), stamp)
            }
            None => parse_selection(value).and_then(|(set, id)| {
                crate::apps::saves::bundle_live(peers, &self.peer_id, set, id, &name_of(set, id), now_ms())
            }),
        };
        let Some(bundle) = bundle else {
            self.say(crate::i18n::t("saves.err_no_save", &[("app", value)]));
            return;
        };
        let file = bundle.file_name();
        #[cfg(target_arch = "wasm32")]
        let result = crate::ops::download::save_bytes(&file, &bundle.to_bytes());
        #[cfg(not(target_arch = "wasm32"))]
        let result: Result<(), String> = Ok(());
        self.say(match result {
            Ok(()) => crate::i18n::t("files.downloaded", &[("name", &file)]),
            Err(why) => crate::i18n::t("filetransfer.save_failed", &[("name", &file), ("why", &why)]),
        });
    }

    /// Import the save file the picker read (`saves::import_file`, which backs
    /// up what it replaces).
    fn import_picked(&self, peers: &Peers) {
        let Some((name, bytes)) = self.saves_ui.borrow_mut().picked.take() else { return };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let outcome = crate::apps::saves::import_file(peers, &writer, &self.peer_id, &name, &bytes, now_ms());
        self.say(outcome.message());
    }

    /// Offer this save to the chosen peer, who pulls it.
    ///
    /// **Push is not on the table**: writing a save into a stranger's tree
    /// would need them to have granted us a write, and a save arriving
    /// unasked-for could overwrite a game in progress. So this publishes an
    /// offer on OUR side and the other end takes it — the same posture as every
    /// other file this browser serves.
    #[cfg(target_arch = "wasm32")]
    fn send_save(&self, peers: &Peers, value: &str) {
        let Some((set, id)) = parse_selection(value) else {
            return;
        };
        let target = self.saves_target(peers);
        if target.is_empty() {
            self.say(crate::i18n::t("saves.err_no_peer", &[]));
            return;
        }
        let live =
            crate::app_paths::app_save_path(crate::app_paths::APP_ID, &self.peer_id, set, id);
        let Some(ent) = peers.get_entity(&self.peer_id, &live) else {
            self.say(crate::i18n::t("saves.err_no_save", &[("app", id)]));
            return;
        };
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            return;
        };
        let bundle = crate::apps::saves::SaveBundle {
            set: set.to_string(),
            id: id.to_string(),
            app_name: self.app_display_name(peers, set, id),
            state: crate::apps::format::AppSave::from_entity(&ent).state,
            saved_at_ms: now_ms(),
        };
        // The other end has to be able to REACH us to pull this, and a browser
        // peer has no listener — being reachable is something it does, not
        // something it is (`reach_keeper`). Registering the intent here is what
        // makes an offer to a peer we merely remember actually collectable.
        crate::reach_keeper::global().want(&self.peer_id, &target);

        let ui = self.saves_ui.clone();
        let dirty = self.watch.flag();
        let name = bundle.file_name();
        let app = bundle.app_name.clone();
        let bytes = bundle.to_bytes();
        ui.borrow_mut().busy = true;
        dirty.mark();
        wasm_bindgen_futures::spawn_local(async move {
            let said = match crate::file_offer::offer_file(&dispatch, &name, &bytes).await {
                Ok(_) => crate::i18n::t("saves.offered", &[("app", &app)]),
                Err(e) => crate::i18n::t("saves.err_offer", &[("why", &e)]),
            };
            let mut ui = ui.borrow_mut();
            ui.busy = false;
            ui.status = said;
            drop(ui);
            dirty.mark();
        });
    }

    /// Ask the chosen peer what saves it is offering, and decode them.
    ///
    /// The scan **pulls** each candidate rather than listing names: a name is
    /// the offerer's word for what a file is, and filing a save against the
    /// wrong app on that word is exactly the failure [`SaveBundle`] exists to
    /// prevent. Candidates are pre-filtered by suffix so an ordinary shared
    /// file is not fetched just to be discarded; anything that fails to decode
    /// is dropped quietly, because a peer may legitimately offer other things.
    #[cfg(target_arch = "wasm32")]
    fn scan_peer_saves(&self, peers: &Peers) {
        let target = self.saves_target(peers);
        if target.is_empty() {
            self.say(crate::i18n::t("saves.err_no_peer", &[]));
            return;
        }
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            return;
        };
        crate::reach_keeper::global().want(&self.peer_id, &target);
        let ui = self.saves_ui.clone();
        let dirty = self.watch.flag();
        ui.borrow_mut().busy = true;
        dirty.mark();
        wasm_bindgen_futures::spawn_local(async move {
            let mut found = Vec::new();
            let said = match crate::file_offer::list_offers(&dispatch, &target).await {
                Ok(offers) => {
                    for offer in offers
                        .iter()
                        .filter(|o| o.name.ends_with(crate::apps::saves::BUNDLE_SUFFIX))
                    {
                        // The pull is keyed by the blob hash the manifest names;
                        // `id()` is that hash's hex, which is what the DOM
                        // carries and what `import_save` looks a bundle up by.
                        if let Ok(raw) =
                            crate::file_offer::pull_offer(&dispatch, &target, &offer.blob).await
                        {
                            if let Some(b) = crate::apps::saves::SaveBundle::from_bytes(&raw) {
                                found.push((offer.id(), b));
                            }
                        }
                    }
                    // An empty answer is an answer, and it must be said: a
                    // silent no-op here is indistinguishable from a scan that
                    // never ran.
                    crate::i18n::t("saves.scanned", &[("n", &found.len().to_string())])
                }
                Err(e) => crate::i18n::t("saves.err_scan", &[("why", &e)]),
            };
            let mut ui = ui.borrow_mut();
            ui.busy = false;
            ui.found = found;
            ui.status = said;
            drop(ui);
            dirty.mark();
        });
    }

    /// File a scanned bundle as this peer's save for that app
    /// (`saves::import_bundle`, which backs up whatever it replaces first).
    fn import_save(&self, peers: &Peers, offer_id: &str) {
        let Some(bundle) = self
            .saves_ui
            .borrow()
            .found
            .iter()
            .find(|(id, _)| id == offer_id)
            .map(|(_, b)| b.clone())
        else {
            return;
        };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        let key = match crate::apps::saves::import_bundle(peers, &writer, &self.peer_id, &bundle, now_ms()) {
            crate::apps::saves::ImportOutcome::ImportedReplacing => "saves.imported_replacing",
            crate::apps::saves::ImportOutcome::Imported => "saves.imported",
        };
        self.say(crate::i18n::t(key, &[("app", &bundle.app_name)]));
    }

    /// Assemble and draw the Saves panel.
    ///
    /// The save list comes from the SAVE prefix, then names are joined in from
    /// the catalogs — never the other way round. A save whose app is no longer
    /// published still has a row (labelled by its id): an origin going away
    /// must not look like the user's data going away.
    #[cfg(target_arch = "wasm32")]
    fn render_saves(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::dom::DomCtx,
        view: &AppViewState,
        launcher: &crate::apps::launcher::Launcher,
        back_label: &str,
    ) {
        let name_of = |set: &str, id: &str| -> String {
            launcher
                .find(&format!("{set}/{id}"))
                .map(|a| a.name.clone())
                .unwrap_or_else(|| id.to_string())
        };

        let saves: Vec<_> = crate::apps::saves::list_all_saves(peers, &self.peer_id)
            .into_iter()
            .map(|row| {
                let name = name_of(&row.set, &row.id);
                let backups = crate::apps::saves::list_backups(peers, &self.peer_id, &row.set, &row.id).len();
                (row, name, backups)
            })
            .collect();

        let backups = match parse_selection(&view.focus) {
            Some((set, id)) if !set.is_empty() => {
                crate::apps::saves::list_backups(peers, &self.peer_id, set, id)
            }
            _ => Vec::new(),
        };

        let target = self.saves_target(peers);
        let peer_options: Vec<(String, String)> = crate::connections::read_connections(peers)
            .iter()
            .map(|p| {
                (
                    p.remote_pid.clone(),
                    crate::views::display_name(peers, &p.remote_pid),
                )
            })
            .collect();

        let ui = self.saves_ui.borrow();
        let found: Vec<_> = ui
            .found
            .iter()
            .map(|(offer_id, b)| {
                (
                    offer_id.clone(),
                    b.app_name.clone(),
                    b.set.clone(),
                    b.id.clone(),
                )
            })
            .collect();

        crate::dom::app_saves::render(
            container,
            ctx,
            &crate::dom::app_saves::SavesView {
                saves,
                focus: &view.focus,
                backups,
                peers: peer_options,
                target: &target,
                found,
                status: &ui.status,
                busy: ui.busy,
                back_label,
                saves_ui: self.saves_ui.clone(),
            },
        );
    }

    /// Native builds have no async runtime for these WASM-only UI paths.
    #[cfg(not(target_arch = "wasm32"))]
    fn send_save(&self, _peers: &Peers, _value: &str) {}

    #[cfg(not(target_arch = "wasm32"))]
    fn scan_peer_saves(&self, _peers: &Peers) {}

    /// The Apps window type — games and tools in one launcher. The former
    /// `Games` type is a legacy alias resolved by
    /// [`crate::window::canonical_window_type`], so a persisted workspace, a
    /// saved startup surface, or a shell verb naming `Games` still opens this.
    pub fn apps_window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME, // i18n-ignore — identity key; display via window.apps
            description: "Run embedded self-contained HTML games and tools in a sandbox", // i18n-ignore — dead_code
            scope: crate::window::WindowScope::Peer,
            create: create_apps,
        }
    }

    /// Bring one set's `catalog` or a `bundle` **up to date** (browser only),
    /// caching into MY store at the **foreign peer's natural path**
    /// (`/{apps_peer}/apps/{set}/…`) — the same cache-at-natural-path shape as
    /// `precache_origin_sites`. In-flight guarded per `(set, kind)`, so the two
    /// sets' catalog fetches never de-dup together.
    ///
    /// **Currency, not presence.** This goes through
    /// [`foreign_cache::ensure_current`](crate::content_site::foreign_cache::ensure_current),
    /// which always issues hop 1 (the 58-byte pointer, `no-store`) and downloads
    /// the body only when the pointer moved. The caller may guard on "have I
    /// asked this session" — it may **not** guard on "do I already hold a copy",
    /// which is the defect that left every returning visitor running the app code
    /// they first downloaded (AP30's cache shape).
    #[cfg(target_arch = "wasm32")]
    fn ensure_fetched(
        &self,
        peers: &Peers,
        set: &'static str,
        apps_peer: &str,
        origin: &str,
        what: FetchWhat,
    ) {
        let key = what.key(set);
        if self.fetching.borrow().contains(&key) {
            return;
        }
        // Foreign content caches into MY store (the system peer's), at the
        // foreign path — route the writer by `self.peer_id`, never the
        // (unrouted) foreign peer.
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            tracing::warn!(peer = %self.peer_id, "apps: no writer handle — fetch skipped");
            return;
        };
        // What we hold RIGHT NOW, captured synchronously — nothing here borrows
        // `Peers` across the await (the `refresh_site_index` rule), so the pin
        // has to be read before the spawn, not inside it.
        let artifact = what.artifact(apps_peer, set);
        let held = crate::content_site::foreign_cache::held_hash(peers, &self.peer_id, &artifact);
        self.fetching.borrow_mut().insert(key.clone());
        let fetching = self.fetching.clone();
        // A clonable handle to THIS window's dirty flag. On a successful fetch we
        // mark it directly rather than relying on the store write firing a
        // watched-prefix subscription — the factory only watches the foreign
        // prefixes that existed at window-open, so a write to a peer whose origin
        // registered later would otherwise land silently with no re-render.
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        let origin = origin.to_string();
        let apps_peer = apps_peer.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            use crate::content_site::foreign_cache::{ensure_current, Currency};
            use crate::content_site::http_poll::FetchBinSource;
            // Counted against this window in the System Monitor (B-6).
            let src = crate::monitor::CountingSource::new(FetchBinSource, Some(window_id));
            // Bounded backoff retry. The render loop is **dirty-gated**: a failed
            // fetch writes nothing, fires no subscription, and so never flips the
            // window dirty — without a retry the grid/app stays wedged until the
            // user happens to reopen the window (the live-proven "sometimes loads,
            // sometimes not" bug). Localhost never fails so it hid; a real CDN
            // hiccups. Retry transient failures here (capped exponential), and on
            // final give-up log loudly (D13) rather than fail silent.
            //
            // **Which failures are "transient" is `ladder_step`'s call, not this
            // loop's** — it is pure and native, so the ladder's cost and its
            // terminal case are gated by `make test` rather than asserted here.
            let mut attempt: u32 = 0;
            loop {
                attempt += 1;
                match ensure_current(&src, &writer, held, &origin, &artifact).await {
                    // The source moved (or we held nothing): `ensure_current`
                    // has already written it durably. Flip dirty so the surface
                    // re-renders against the new bytes.
                    Currency::Fetched(_) => {
                        dirty.mark();
                        break;
                    }
                    // Our copy IS the current bytes. **Do not mark dirty** — a
                    // rebuild here would replace the player's `<iframe>` and
                    // restart a running app for no reason (the same hazard the
                    // save-write gate in `create_apps` exists for).
                    Currency::Unchanged => break,
                    // Whatever copy we already hold is still there and still
                    // renders either way — an origin that fails never removes a
                    // working app. What differs between the two stopping arms is
                    // what we may *say*, so they are two arms and not one.
                    Currency::Unavailable(e) => match ladder_step(&e, attempt) {
                        LadderStep::Retry { backoff_ms } => {
                            sleep_ms(backoff_ms as i32).await;
                        }
                        // The origin answered. Retrying cannot change that, and
                        // the advice the exhausted arm gives — *reopen the
                        // window* — would be wrong here: reopening asks the same
                        // question and gets the same answer.
                        // **Two different facts, and saying the first one about
                        // the second is what shipped in the 2026-09-05
                        // incident** — the surface reported *the publisher
                        // withheld it* about a publisher that had been RETIRED,
                        // whose replacement was serving those catalogs at 200.
                        // "The publisher does not carry this" is a statement
                        // about a live publisher's choice; asking a dead one is
                        // our mistake, not their decision (AP40).
                        //
                        // `list_origins` resolving supersession is what stops us
                        // asking a retired peer at all, so this arm is the
                        // belt-and-braces half: it is still reachable when the
                        // supersession records could not be loaded this boot
                        // (phase 1 read failed), which leaves the registry's
                        // dead row unresolvable rather than merely unresolved.
                        LadderStep::Withheld => {
                            if crate::peer_supersession::is_retired(&apps_peer) {
                                tracing::warn!(
                                    peer = %apps_peer,
                                    successor = %crate::peer_supersession::resolve(&apps_peer),
                                    key = %key, attempts = attempt, error = ?e,
                                    "apps: asked a RETIRED publisher — this is not a withholding, \
                                     it is us holding a stale source. The successor should be \
                                     serving this (recorded for Entity Doctor)"
                                );
                            } else {
                                tracing::warn!(
                                    peer = %apps_peer, key = %key, attempts = attempt, error = ?e,
                                    "apps: the origin answered and does not carry this — not \
                                     retried; the publisher withheld it (recorded for Entity Doctor)"
                                );
                            }
                            break;
                        }
                        // **Incident B's exact line.** Give up loudly (D13)
                        // rather than fail silent. The ledger entry that makes it
                        // reportable is written by `ensure_current` itself now —
                        // every one of its three consumers gets it, not just this
                        // one (AP44). This arm only has to say so loudly.
                        LadderStep::Exhausted => {
                            tracing::warn!(
                                peer = %apps_peer, key = %key, attempts = attempt, error = ?e,
                                "apps: live fetch failed after retries — reopen the window to \
                                 retry (recorded for Entity Doctor)"
                            );
                            break;
                        }
                    },
                }
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// Refresh every mutable pointer the launcher renders from, **once per
    /// window-open**.
    ///
    /// ⏳ Two shapes, and the §2 one is asked FIRST and always: it is the
    /// convention's only mutable pointer and one per publisher, so one request
    /// covers the publisher's whole subgraph (`apps::foreign`).
    ///
    /// ⚠ **A set's deployed catalog is skipped when we already hold that
    /// publisher's §2 catalog** — and that is not AP30's forbidden
    /// presence-guard, which is *"do not ask because I hold a copy of the thing
    /// I am asking about"*. This is a different question: a publisher that
    /// serves §2.4 does not serve `/{peer}/apps/{set}/catalog` at all after the
    /// flip (§8: *both sides move once*), so asking for it buys a 404 per set
    /// per open and files it in the refresh ledger as a withheld artifact — a
    /// Problems-card finding about a shape the publisher correctly stopped
    /// publishing. The §2 catalog is still refreshed unconditionally, which is
    /// the artifact AP30 is about.
    #[cfg(target_arch = "wasm32")]
    fn refresh_catalogs(&self, peers: &Peers, origins: &[crate::apps::launcher::SetOrigin]) {
        let mut asked_publishers: Vec<&str> = Vec::new();
        for src in origins {
            let Some(origin) = &src.origin else { continue };
            if !asked_publishers.contains(&src.apps_peer.as_str()) {
                asked_publishers.push(&src.apps_peer);
                let key = FetchWhat::ApplicationCatalog.key(&src.apps_peer);
                if self.refreshed.borrow_mut().insert(key) {
                    self.ensure_fetched(
                        peers,
                        src.set,
                        &src.apps_peer,
                        origin,
                        FetchWhat::ApplicationCatalog,
                    );
                }
            }
            if peers
                .get_entity(&self.peer_id, &crate::apps::catalog::catalog_path(&src.apps_peer))
                .is_some()
            {
                continue;
            }
            let key = FetchWhat::Catalog.key(src.set);
            if self.refreshed.borrow_mut().insert(key) {
                self.ensure_fetched(peers, src.set, &src.apps_peer, origin, FetchWhat::Catalog);
            }
        }
    }

    /// **Fetch one release by the hash its catalog entry pinned, verify it, and
    /// cache it at the publisher's own §3 path.**
    ///
    /// ⛔ **No pointer hop and no currency check, and that is R2 rather than an
    /// optimization**: the catalog entry already named the hash (authoritative
    /// under R3), `fetch_content` verifies the bytes against it, and
    /// [`ReleaseRef::verify`] adds R1's two refusals — so a release that
    /// arrives under the right name and is somebody else's app is refused here,
    /// at the fetch, and never written. A `.bin` pointer hop would ask a
    /// *path* what it holds, which is the question a content hash exists to
    /// stop asking.
    ///
    /// The copy lands at `/{publisher}/app/application/releases/{id}/{hex}` —
    /// the publisher's own path in my tree (core §1.4), which is also where
    /// `apps::view::read_app` looks.
    #[cfg(target_arch = "wasm32")]
    fn ensure_release(&self, peers: &Peers, app: &crate::apps::launcher::LauncherApp, hash: entity_hash::Hash) {
        use crate::apps::foreign::ReleaseRef;
        let Some(origin) = app.origin.clone() else { return };
        let rref = ReleaseRef {
            publisher: app.publisher.clone(),
            id: app.id.clone(),
            hash,
        };
        let key = format!("{}:release:{}", app.publisher, hash.to_hex());
        // Once per window-open, like the catalog and the bundle — and
        // recoverable the same way: `tick` clears `refreshed` when the Problems
        // card's *retry failed refreshes* remedy bumps the generation. Without
        // this, every repaint of a selected-but-unfetched app would kick the
        // fetch again; with it alone a failure would be unrecoverable for the
        // window's life, which is incident B. Both halves, or neither works.
        if !self.refreshed.borrow_mut().insert(key.clone()) {
            return;
        }
        if self.fetching.borrow().contains(&key) {
            return;
        }
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            tracing::warn!(peer = %self.peer_id, "apps: no writer handle — release fetch skipped");
            return;
        };
        self.fetching.borrow_mut().insert(key.clone());
        let fetching = self.fetching.clone();
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        wasm_bindgen_futures::spawn_local(async move {
            use crate::content_site::foreign_cache::{ensure_hashed_entity, HashedEntity};
            use crate::content_site::http_poll::FetchBinSource;
            let src = crate::monitor::CountingSource::new(FetchBinSource, Some(window_id));
            let mut attempt: u32 = 0;
            loop {
                attempt += 1;
                // ⛔ Through `foreign_cache`, which owns the currency question
                // for every foreign artifact — including the ones that cannot
                // have one (D24's exempt case, and `tools/foreign-cache-lint.sh`
                // is the boundary that keeps a second answer from growing in a
                // view). The R1/R2 check is ours and runs before the write.
                let got = ensure_hashed_entity(
                    &src,
                    &writer,
                    &origin,
                    &rref.hash,
                    &rref.tree_path(),
                    |e| rref.verify(e).map(|_| ()).map_err(|e| e.to_string()),
                )
                .await;
                match got {
                    Ok(HashedEntity::Stored) => {
                        dirty.mark();
                        break;
                    }
                    // The bytes hash to what we asked for and are not the app we
                    // asked for (R1). Loud, and nothing was cached.
                    Ok(HashedEntity::Refused(why)) => {
                        tracing::warn!(
                            publisher = %rref.publisher, app = %rref.id, why = %why,
                            "apps: fetched release refused — not caching it"
                        );
                        break;
                    }
                    Err(e) => match ladder_step(&e, attempt) {
                        LadderStep::Retry { backoff_ms } => sleep_ms(backoff_ms as i32).await,
                        LadderStep::Withheld => {
                            tracing::warn!(
                                publisher = %rref.publisher, app = %rref.id, error = ?e,
                                "apps: the publisher's catalog pins a release it does not serve"
                            );
                            break;
                        }
                        LadderStep::Exhausted => {
                            tracing::warn!(
                                publisher = %rref.publisher, app = %rref.id, attempts = attempt,
                                error = ?e,
                                "apps: release fetch failed after retries — reopen the window to retry"
                            );
                            break;
                        }
                    },
                }
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// **Bring a release's payload blob (and its chunk closure) into content.**
    ///
    /// `foreign_cache::ensure_content` is the one fetch in that module with no
    /// currency check, for the same reason as above — *"the caller can only
    /// name a hash, never a path"*. The bytes are verified against the hash
    /// there, and `apps::release::resolve_payload` checks them AGAIN against
    /// what the release names before anything reaches a frame (APP-3).
    #[cfg(target_arch = "wasm32")]
    fn ensure_payload(&self, peers: &Peers, app: &crate::apps::launcher::LauncherApp, payload: entity_hash::Hash) {
        let Some(origin) = app.origin.clone() else { return };
        let key = format!("{}:payload:{}", app.publisher, payload.to_hex());
        // Once per window-open and retry-generation-recoverable — `ensure_release`
        // above has the reasoning.
        if !self.refreshed.borrow_mut().insert(key.clone()) {
            return;
        }
        if self.fetching.borrow().contains(&key) {
            return;
        }
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            tracing::warn!(peer = %self.peer_id, "apps: no writer handle — payload fetch skipped");
            return;
        };
        self.fetching.borrow_mut().insert(key.clone());
        let fetching = self.fetching.clone();
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        let app_id = app.id.clone();
        wasm_bindgen_futures::spawn_local(async move {
            use crate::content_site::foreign_cache;
            use crate::content_site::http_poll::FetchBinSource;
            let src = crate::monitor::CountingSource::new(FetchBinSource, Some(window_id));
            let mut attempt: u32 = 0;
            loop {
                attempt += 1;
                match foreign_cache::ensure_content(&src, &writer, &origin, &payload).await {
                    Ok(()) => {
                        dirty.mark();
                        break;
                    }
                    Err(e) => match ladder_step(&e, attempt) {
                        LadderStep::Retry { backoff_ms } => sleep_ms(backoff_ms as i32).await,
                        LadderStep::Withheld | LadderStep::Exhausted => {
                            tracing::warn!(
                                app = %app_id, attempts = attempt, error = ?e,
                                "apps: payload fetch gave up — the app stays listed and unopened"
                            );
                            break;
                        }
                    },
                }
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// What the player needs from the **deployed** shape — today's path
    /// unchanged. `None` = the bundle is not here yet (a fetch was just kicked),
    /// which renders the grid.
    #[cfg(target_arch = "wasm32")]
    fn deployed_runnable(
        &self,
        peers: &Peers,
        app: &crate::apps::launcher::LauncherApp,
        entry: &AppEntry,
    ) -> Option<Runnable> {
        // **The bundle is refreshed once per window-open, NOT "only when
        // absent".** That gate is the defect that wedged every returning
        // visitor: a profile ran the app code it first downloaded, forever,
        // because nothing upstream moves when app code does (`AppEntry` carries
        // no content hash and no version, so a republish emits a byte-identical
        // catalog — measured on the fixture pair behind
        // `an_app_republished_under_a_stable_identity_reaches_a_returning_profile`).
        // ⭐ The §2 arm does not need this at all: the catalog entry names the
        // release's hash, so a republish moves the pointer by construction.
        if let Some(o) = &app.origin {
            let what = FetchWhat::Bundle(app.id.clone());
            if self.refreshed.borrow_mut().insert(what.key(app.set)) {
                self.ensure_fetched(peers, app.set, &app.publisher, o, what);
            }
        }
        let bundle = peers
            .get_entity(&self.peer_id, &paths::bundle_path(&app.publisher, app.set, &app.id))
            .map(|e| AppBundle::from_entity(&e))?;
        Some(Runnable {
            html: bundle.html,
            size: entry.size,
            // What the catalog declared, which today is also what is granted
            // (there is no consent surface yet, and `Reach::DENY` is what every
            // catalog shipped so far produces).
            reach: entry.reach.clone(),
            // ⏳ **The ONE dated exception to R5 in this crate**, and it is here
            // because this is the call site that knows it is reading a legacy
            // `app/app-catalog` — a shape with no way to say `wasm` or
            // `worker`. A release does not get this (see `release_runnable`).
            requires: entry.requires.legacy_catalog_cutover(),
            // ⏳ The same dated exception on the `script-src` SHAPE axis.
            script_posture: crate::app_reach::ScriptPosture::LegacyCatalog,
            // An L5 app (WASM-entity-peer payload) can't inline its wasm as
            // `srcdoc`, so it loads browser-rust in stripped mode via `src`
            // (`index.html?app-host={id}`), same-origin under `dist/`.
            delivery: if paths::is_l5_app(entry.app_type.as_deref()) {
                crate::dom::games::AppDelivery::Src(format!("index.html?app-host={}", app.id))
            } else {
                crate::dom::games::AppDelivery::Srcdoc
            },
            files: entry.files,
            assets: (!entry.assets.is_empty()).then(|| crate::apps::assets::AssetSource {
                apps_peer: app.publisher.clone(),
                set: app.set.to_string(),
                app_id: app.id.clone(),
                origin: app.origin.clone(),
                // ⏳ The deployed shape names an index by a TREE PATH, so each
                // bundle carries the pointer and the player currency-checks it
                // once per launch (`IndexBinding::LegacyPointer`).
                bundles: entry
                    .assets
                    .iter()
                    .map(|name| crate::apps::datasets::BundleBinding {
                        name: name.clone(),
                        index: crate::apps::datasets::IndexBinding::LegacyPointer {
                            peer: app.publisher.clone(),
                            set: app.set.to_string(),
                            id: app.id.clone(),
                            bundle: name.clone(),
                        },
                    })
                    .collect(),
            }),
            workspace: entry.workspace,
        })
    }

    /// What the player needs from a **§2.1 release** — `B-62` increment 6b.
    ///
    /// `Ok(None)` is *not here yet*: the release or its payload is missing, a
    /// fetch has been kicked, and the grid is what a person sees until the
    /// write flips this window dirty. `Err` is an **answer** — the refusal
    /// surface, with the reason (`crate::dom::games::render_refusal`).
    ///
    /// ⭐ Every declaration comes off the release and **nothing off the catalog
    /// entry** (R3). `requires` is a `Result` and the `?`-equivalent below is
    /// the only conformant response to `Err` — R4/APP-12: refuse to run and
    /// name the word.
    #[cfg(target_arch = "wasm32")]
    fn release_runnable(
        &self,
        peers: &Peers,
        app: &crate::apps::launcher::LauncherApp,
        hash: entity_hash::Hash,
    ) -> Result<Option<Runnable>, String> {
        use crate::apps::catalog::CatalogEntry;
        use crate::apps::release::{PayloadRefusal, PayloadKind};
        use crate::apps::requests::Service;
        use crate::apps::view::{self, PayloadError, ViewError};

        // Only the id and the hash decide anything — the display copies are the
        // launcher row's business and the release overrides them anyway (R3).
        let entry = CatalogEntry {
            id: app.id.clone(),
            release: hash,
            name: None,
            glyph: None,
            category: None,
            description: None,
        };
        let release_view = match view::read_app(peers, &self.peer_id, &app.publisher, &entry) {
            Ok(v) => v,
            // ⚠ **A wait only if somebody can answer.** With an origin this is
            // the ordinary cold state and the grid is what a person sees while
            // the fetch runs; with none, *we* are the publisher and the release
            // the catalog pins is simply not in this profile — an answer, and
            // the same `AP40` split the payload arm makes below.
            Err(e @ ViewError::ReleaseMissing(_)) => {
                if app.origin.is_none() {
                    return Err(e.to_string());
                }
                self.ensure_release(peers, app, hash);
                return Ok(None);
            }
            Err(e @ ViewError::ReleaseRefused(_)) => return Err(e.to_string()),
        };

        let requires = release_view.requires.clone().map_err(|u| u.to_string())?;
        let html = match release_view.html(peers, &self.peer_id) {
            Ok(h) => h,
            // ⛔⛔ **The payload's bytes are not here — and whether that is a
            // WAIT or an ANSWER is the arm's question, not the release's.**
            //
            // §2.1 puts an app's own document in **content** (R3: never
            // inline), and `WriterHandle::holds_content` is false on the
            // Worker/OPFS arm: the proxy has no content verb, so a release's
            // payload can never be held there. Measured in a browser by
            // `2h.2r` — on `?worker=1` every §2 app is **listable and not
            // openable**, which the deployed shape never was (its bundle is a
            // tree entity, and the mirror carries those).
            //
            // ⇒ three facts, not one `None`: fetchable (wait, grid, the write
            // flips this window dirty) · this arm cannot hold it (an answer,
            // and the remedy is the storage mode) · nothing to fetch from (an
            // answer: we are the publisher and our own bytes are gone).
            Err(PayloadError::Refused(PayloadRefusal::Unavailable(_))) => {
                if !peers.holds_content(&self.peer_id) {
                    return Err(WHY_THIS_ARM_HOLDS_NO_PAYLOAD.to_string());
                }
                match &app.origin {
                    Some(_) => {
                        self.ensure_payload(peers, app, release_view.release.payload);
                        return Ok(None);
                    }
                    None => return Err(WHY_THERE_IS_NOWHERE_TO_FETCH_FROM.to_string()),
                }
            }
            // R4's other half, a publisher's broken payload, or bytes that do
            // not hash to what the release names — all answers, not waits.
            Err(e) => return Err(e.to_string()),
        };
        debug_assert!(matches!(release_view.release.payload_kind, PayloadKind::WebDocument));

        Ok(Some(Runnable {
            html,
            size: release_view.preferred_size(),
            reach: release_view.declared_reach().clone(),
            // ⭐ Off the release's own §5.1 words — NOT through
            // `legacy_catalog_cutover`. An app that needs `wasm` says so,
            // because the mint widened it for the cutover and reported that it
            // did (`AP-16`).
            requires,
            // ⛔⛔ The `A-111` waiver, decided in `apps::view` and nowhere else.
            script_posture: release_view.script_posture,
            // ⛔ An `entity-peer` payload never reaches here — `html()` refuses
            // it above (R4), so there is no §2 arm for `?app-host=` delivery
            // yet. Measured: 0 of the 55 catalogued apps declare
            // `entity-peer-app`, so nothing in the corpus takes that path
            // today; the deployed arm still serves the built-in programs
            // window, which has no catalog at all.
            delivery: crate::dom::games::AppDelivery::Srcdoc,
            files: release_view.release.requests.declares(&Service::Files),
            // ⭐ **§2.3's bindings, PINNED** — straight off the release, which
            // named each index by a content hash. No currency check reaches
            // this arm at all (increment 5's deletion), and the player's
            // *"one index per session, fixed at mount"* property is structural
            // rather than policy once the index cannot change.
            assets: (!release_view.bundles.is_empty()).then(|| crate::apps::assets::AssetSource {
                apps_peer: app.publisher.clone(),
                set: app.set.to_string(),
                app_id: app.id.clone(),
                origin: app.origin.clone(),
                bundles: release_view.bundles.clone(),
            }),
            workspace: release_view.release.requests.declares(&Service::Workspace),
        }))
    }
}

/// **Why a release's payload could not be opened, as a person reads it** — two
/// facts a bare `None` cannot tell apart (`AP40`), and the remedy differs.
///
/// ⚠ **English detail inside a LOCALIZED frame** (`apphost.cannot_run`'s
/// `{reason}`) — the recorded shape `app_files::Refusal::describe` uses, and
/// the reason these are `// i18n-ignore`: a translated frame with the specific
/// reason dropped is worse than one English clause.
#[cfg(target_arch = "wasm32")]
const WHY_THIS_ARM_HOLDS_NO_PAYLOAD: &str = concat!(
    "this profile's storage mode cannot hold an app's own bytes ", // i18n-ignore
    "(Worker/OPFS has no content verb), so a release's payload cannot be ", // i18n-ignore
    "opened here — the default storage mode can", // i18n-ignore
);

/// The other half: the bytes are absent and **nothing will bring them**, because
/// this profile is the publisher.
#[cfg(target_arch = "wasm32")]
const WHY_THERE_IS_NOWHERE_TO_FETCH_FROM: &str = concat!(
    "this profile does not hold the app's own bytes, and the publisher is ", // i18n-ignore
    "this profile — there is no origin to fetch them from", // i18n-ignore
);

/// What the player is built from, once the shape it came from is behind us.
///
/// ⭐ **The two arms meet here**, and the fields are the same either way —
/// which is what makes the cutover a reader change and not a player change.
/// `dom::games::GamesHostConfig` is this plus the save, the ids and the window
/// keys, all of which are the launcher's and not the publisher's.
#[cfg(target_arch = "wasm32")]
struct Runnable {
    html: String,
    size: Option<crate::apps::format::AppSize>,
    reach: crate::app_reach::Reach,
    requires: crate::app_reach::Requires,
    script_posture: crate::app_reach::ScriptPosture,
    delivery: crate::dom::games::AppDelivery,
    files: bool,
    assets: Option<crate::apps::assets::AssetSource>,
    workspace: bool,
}

/// How many times the Apps window asks a **retryable** failure again.
///
/// Native (not `cfg(wasm32)`) so [`ladder_step`]'s tests can state the ladder's
/// total cost rather than repeat a number from a comment.
const MAX_ATTEMPTS: u32 = 5;

/// What the bounded retry ladder does after one failed attempt.
///
/// Three outcomes, each with its own word, because the two that stop differ in
/// what they license the surface to say (AP40): *the publisher does not carry
/// this* and *we could not reach the publisher* want different log lines and
/// different advice, and the ledger already keeps them apart one layer down
/// (`RefreshOutcome::{Withheld, Unreachable}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum LadderStep {
    /// Retryable, and the ladder has attempts left: wait this long, ask again.
    Retry { backoff_ms: u32 },
    /// The origin **answered**, and said it is not there. Stop now — the
    /// remaining attempts would cost the user seconds and buy nothing.
    Withheld,
    /// Retryable, but the ladder is spent.
    Exhausted,
}

/// The ladder's one decision, pure and native so `make test` gates it — its
/// only caller is a `spawn_local` inside a `cfg(wasm32)` block, which no native
/// test can reach, and *"a bounded ladder that burns ~9 s on an answer that will
/// not change"* is precisely the kind of claim that survives in a comment.
///
/// **A terminal answer is not retried at all** — the design's R3, open since it
/// was written and made user-visible by the refresh ledger: a withheld set used
/// to cost the full five attempts *before* the finding that reports it could
/// appear. Terminality is [`PollError::is_terminal`], which is the variant's own
/// ruling rather than a status test repeated here (AP40).
///
/// The terminal check comes **first**, deliberately: a withheld artifact on
/// attempt 1 must stop on attempt 1, which is the whole point.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn ladder_step(e: &crate::content_site::http_poll::PollError, attempt: u32) -> LadderStep {
    if e.is_terminal() {
        return LadderStep::Withheld;
    }
    if attempt >= MAX_ATTEMPTS {
        return LadderStep::Exhausted;
    }
    // 600ms, 1.2s, 2.4s, 4.8s — capped, and `saturating_sub` keeps the shift
    // defined if a caller ever starts counting at zero.
    let backoff_ms = 600u32
        .saturating_mul(1u32 << attempt.saturating_sub(1).min(16))
        .min(5000);
    LadderStep::Retry { backoff_ms }
}

/// Await a `setTimeout(ms)` — the async sleep the bounded-retry backoff needs.
/// The resolve callback is owned by the JS timer queue until it fires, so it
/// outlives the executor without an explicit `Closure` to keep alive.
#[cfg(target_arch = "wasm32")]
async fn sleep_ms(ms: i32) {
    use wasm_bindgen::JsCast;
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(win) = web_sys::window() {
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                resolve.unchecked_ref(),
                ms,
            );
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The window factory: build the window and register its watches — **every**
/// set's prefix under our own peer, the window state, and every set's prefix
/// under each routable foreign peer (the live-consumer re-render). Apps populate
/// from a registered origin / publish ingest; with none present the launcher
/// shows the empty state. (Under `demo-apps` — e2e only — baked fixtures are
/// seeded first so the launcher→player test has something to launch.)
///
/// Watching **both** sets is not a convenience: on the Worker arm a read lands
/// in the cache mirror only for a subscribed prefix, so a set this window reads
/// but does not watch is unreadable — the merged grid would silently show one
/// set. (`AGENTS.md`, the cache-mirror gotcha.)
fn create_apps(id: WindowId, peer_id: &str, pm: &Peers) -> Box<dyn WindowView> {
    #[cfg(feature = "demo-apps")]
    for set in paths::APP_SETS {
        ensure_demo_set(pm, peer_id, set);
    }
    // …and one app in the §2 shape beside them, so the reader half of the
    // cutover is exercised in a browser and not only natively.
    #[cfg(feature = "demo-apps")]
    ensure_demo_release(pm, peer_id);
    let mut window = AppWindow::new(id, peer_id.to_string());
    // The catalog and bundles, not the whole set prefix: the player writes
    // asset indexes under it, and a rebuild would restart the running app
    // (`paths::launcher_watch_prefixes`).
    //
    // **Gated on the player**, and narrowing the prefix was not enough. Every
    // Apps window watches these same two prefixes, so a fetch performed by any
    // ONE of them rebuilt all of them — and the fetch is ordinary traffic:
    // opening a second Apps window refreshes each catalog once, and launching an
    // app fetches its bundle. A window holding a mounted player was torn down by
    // another window's download. See [`AppWindow::player_gate`].
    for set in paths::APP_SETS {
        for prefix in paths::launcher_watch_prefixes(&window.peer_id, set) {
            pm.watch_prefix_gated(
                &mut window.watch,
                &window.peer_id,
                prefix,
                Some(window.player_gate.clone()),
            );
        }
    }
    // ⏳ The §2 twin of the pair above — the catalog this window renders from
    // and the releases a player is read out of (`B-62` increment 6b). D27: a
    // read of these is a read of a SUBSCRIPTION, and on the Worker arm an
    // unwatched §2 path reads empty after a reload.
    for prefix in crate::apps::catalog::application_watch_prefixes(&window.peer_id) {
        pm.watch_prefix_gated(
            &mut window.watch,
            &window.peer_id,
            prefix,
            Some(window.player_gate.clone()),
        );
    }
    pm.watch_prefix(
        &mut window.watch,
        &window.peer_id,
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &window.peer_id, id),
    );
    // ⭐⭐ The CONNECTIONS registry, on the **system** peer — what the Saves
    // panel's *send to* picker is built from (`saves_target` and
    // `peer_options`, both via `connections::read_connections`). **This window
    // read it and subscribed nothing covering it** until 2026-10-29, so on the
    // Worker arm the picker read empty and a save could not be sent to a peer
    // that was connected.
    //
    // ⚠⚠ **And the runtime sweep that found the same bug in Chat did NOT find
    // this one.** The lamp only warns about reads that actually RUN, and these
    // two are behind the Saves panel — opening the window does not exercise
    // them. It was found by the source-level check instead
    // (`every_window_that_reads_the_connections_registry_also_subscribes_it`),
    // which is why that gate exists rather than relying on the sweep.
    {
        // The SYSTEM peer, matching `read_connections`, which resolves the
        // registry there regardless of which peer this window is bound to.
        let sys_pid = pm.system_peer_id().to_string();
        pm.watch_prefix(
            &mut window.watch,
            &sys_pid,
            crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
        );
    }
    // Save-state and its backups. The player has always READ the live save at
    // render time without watching it — it worked because the write that put it
    // there seeded the mirror in the same session, and would have read empty
    // after a reload on the Worker arm. The Saves panel makes that latent hole
    // load-bearing (it lists the prefix, having written nothing), so both are
    // watched here.
    //
    // **Gated**, and that is not an optimization. This window is the only
    // WRITER of the save prefix as well as a reader: a running app persists on
    // every move, and marking dirty on that write rebuilds the section, which
    // runs `render_player`, which replaces the `<iframe>` — restarting the app
    // at its start screen about a second after every move. The subscription
    // stays live either way (the mirror keeps filling, which is what the Saves
    // panel needs on the Worker arm); only the rebuild is suppressed, and only
    // while a player is mounted. Backups are gated with them for symmetry:
    // nothing writes one while a player is up today, and an autosave-backup
    // would otherwise arrive at exactly this bug wearing a new name.
    for set in paths::APP_SETS {
        pm.watch_prefix_gated(
            &mut window.watch,
            &window.peer_id,
            crate::app_paths::app_saves_prefix(crate::app_paths::APP_ID, &window.peer_id, set),
            Some(window.player_gate.clone()),
        );
        pm.watch_prefix_gated(
            &mut window.watch,
            &window.peer_id,
            crate::app_paths::app_backups_prefix(crate::app_paths::APP_ID, &window.peer_id, set),
            Some(window.player_gate.clone()),
        );
    }
    // Live consumer: apps published under a registered origin land in MY store at
    // the foreign peer's natural `/{foreign}/apps/{set}/` path. Watch each
    // routable foreign peer's set prefixes so a fetched catalog/bundle flips dirty
    // and re-renders. An origin registered AFTER this window opens needs a re-open
    // — same bound as the content-site window.
    for (foreign, _origin) in crate::content_site::origins::list_origins(pm, &window.peer_id) {
        if foreign == window.peer_id {
            continue;
        }
        for set in paths::APP_SETS {
            for prefix in paths::launcher_watch_prefixes(&foreign, set) {
                pm.watch_prefix_gated(
                    &mut window.watch,
                    &window.peer_id,
                    prefix,
                    Some(window.player_gate.clone()),
                );
            }
        }
        // …and the same publisher's §2 paths, where a fetched catalog and a
        // fetched release land (at THEIR paths in MY tree, core §1.4).
        for prefix in crate::apps::catalog::application_watch_prefixes(&foreign) {
            pm.watch_prefix_gated(
                &mut window.watch,
                &window.peer_id,
                prefix,
                Some(window.player_gate.clone()),
            );
        }
    }
    Box::new(window)
}

impl WindowView for AppWindow {
    fn title(&self) -> String {
        crate::i18n::t("window.apps", &[])
    }

    fn running_app(&self) -> Option<String> {
        self.running.borrow().clone()
    }

    fn running_app_key(&self) -> Option<String> {
        self.running_key.borrow().clone()
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// Pick up a retry asked for from somewhere else in the app.
    ///
    /// **This belongs in `tick`, not in `render_dom`.** `render_dom` runs only
    /// when the window is dirty, and the whole situation being repaired is one
    /// where nothing is changing: a set failed to load, no write landed, no
    /// subscription fired, and the window is sitting still showing an
    /// incomplete grid. A check placed on the render path would wait for a
    /// repaint that is not coming — the button would appear to do nothing, and
    /// then work later for an unrelated reason, which is worse than not
    /// shipping it. `tick` runs every frame regardless, and marking dirty here
    /// is what makes the fetch loop run.
    ///
    /// Cheap by construction: one `Cell` compare per frame in the common case.
    #[cfg(target_arch = "wasm32")]
    fn tick(&mut self, _peers: &Peers) {
        let generation = crate::refresh_ledger::retry_generation();
        if self.retry_seen.get() == generation {
            return;
        }
        self.retry_seen.set(generation);
        // The guard cannot tell "already fetched" from "already failed", which
        // is exactly why a failed set stayed missing until the window was
        // closed and re-opened. Dropping it is the repair.
        self.refreshed.borrow_mut().clear();
        self.watch.mark_dirty();
        tracing::info!(
            generation,
            "apps: retry requested — dropped the once-per-open fetch guard"
        );
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { event, value, .. } = action else {
            return;
        };
        match event.as_str() {
            // -- view state: four fields, ONE entity --------------------------
            //
            // Each of these edits the same state entity, so each must carry the
            // others forward — writing only the field that changed would reset
            // the filter every time an app is opened, drop the open app every
            // time a chip is pressed, and collapse the backup list on every
            // action taken inside it.
            SELECT_EVENT | FILTER_EVENT | SAVES_PANEL_EVENT | SAVES_FOCUS_EVENT => {
                let mut st = self.view_state(peers);
                match event.as_str() {
                    SELECT_EVENT => st.selected = value.clone(),
                    FILTER_EVENT => st.filter = value.clone(),
                    SAVES_PANEL_EVENT => {
                        st.panel = if value.is_empty() { String::new() } else { "saves".into() };
                        // Leaving the panel forgets which row was expanded;
                        // coming back to a half-open list you did not leave open
                        // reads as the panel remembering the wrong thing.
                        if st.panel.is_empty() {
                            st.focus.clear();
                        }
                    }
                    _ => st.focus = value.clone(),
                }
                peers.seed_write(&self.peer_id, self.state_path(), st.to_entity());
                self.watch.mark_dirty();
            }

            // -- local save management ---------------------------------------
            SAVES_BACKUP_EVENT => {
                if let Some((set, id)) = parse_selection(value) {
                    self.backup_save(peers, set, id);
                }
            }
            SAVES_RESTORE_EVENT => {
                if let Some((set, id, stamp)) = parse_backup_ref(value) {
                    self.restore_save(peers, set, id, stamp);
                }
            }
            SAVES_DROP_EVENT => {
                if let Some((set, id, stamp)) = parse_backup_ref(value) {
                    self.drop_backup(peers, set, id, stamp);
                }
            }

            // -- cross-peer --------------------------------------------------
            SAVES_TARGET_EVENT => {
                let mut ui = self.saves_ui.borrow_mut();
                ui.target = value.clone();
                // A different peer's offers are a different answer; keeping the
                // old list beside a new target is how someone imports a save
                // from a peer they just switched away from.
                ui.found.clear();
                ui.status.clear();
                drop(ui);
                self.watch.mark_dirty();
            }
            SAVES_SEND_EVENT => self.send_save(peers, value),
            SAVES_SCAN_EVENT => self.scan_peer_saves(peers),
            SAVES_IMPORT_EVENT => self.import_save(peers, value),
            SAVES_DOWNLOAD_EVENT => self.download_save(peers, value),
            SAVES_PICKED_EVENT => self.import_picked(peers),

            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::dom::DomCtx,
    ) {
        use crate::apps::format::AppSave;

        // Nothing is running until the player mounts below.
        self.running.replace(None);
        self.running_key.replace(None);

        // No player is mounted from here until one is, so the gated prefixes may
        // rebuild again. Opening it BEFORE the listener drops is deliberate:
        // dropping the listener flushes any pending save, and that write should
        // reach whichever view we are about to render (the grid, or the Saves
        // panel that is about to list it). Re-closed at the bottom if this
        // render mounts a player.
        self.player_gate.set_open(true);

        // Drop any stale listener before (re)building the section.
        if let Some(old) = self.listener.borrow_mut().take() {
            crate::dom::games::remove_listener(&old);
        }

        let grid_title = crate::i18n::t("window.apps", &[]);
        let empty_msg = crate::i18n::t("apps.empty", &[]);

        // Where every set's apps come from, then the list itself — off
        // whichever shape this profile holds (`apps::launcher`, and the dated
        // dual read `A-106`). Reads route by `self.peer_id` (MY store, where
        // foreign content is cached) at the publisher's own paths; saves stay
        // under `self.peer_id`.
        let origins = set_origins(peers, &self.peer_id);
        let launcher = crate::apps::launcher::read_launcher(peers, &self.peer_id, &origins);

        // Every mutable pointer the list renders from, refreshed once per
        // window-open even when a cached copy already renders — see
        // `refresh_catalogs` for which shape is asked and why one of them is
        // conditional.
        self.refresh_catalogs(peers, &origins);

        // An entry the read could not use is not silent: it is one app's
        // problem and the other cards still render, so the launcher logs which
        // (the surface for it is `B-58`'s neighbourhood, and the note carries
        // the sentence when there is somewhere to put it).
        for note in &launcher.notes {
            tracing::warn!(note = %note, "apps: launcher read");
        }

        let view = self.view_state(peers);

        // The Saves panel is the window's third view and takes precedence over
        // a selected app: you reach it from the grid, and while it is up no
        // player is mounted (so nothing is writing a save under the panel that
        // is showing it).
        if view.panel == "saves" {
            self.render_saves(container, peers, ctx, &view, &launcher, &grid_title);
            return;
        }

        // The grid, drawn by every path that is not a mounted player — nothing
        // selected, a selection whose app is gone, and *"not here yet"* while a
        // fetch runs. One closure so those three cannot drift apart.
        let grid = || {
            let cards = grid_cards(&launcher);
            let chips = category::chips_for(cards.iter().map(|c| (c.set, c.category.as_deref())));
            crate::dom::games::render_grid(
                container,
                ctx,
                &crate::dom::games::GridView {
                    entries: &cards,
                    chips: &chips,
                    filter: &view.filter,
                    saves_entry: true,
                    title: &grid_title,
                    empty_msg: &empty_msg,
                },
            );
        };

        // An unpublished (or never-held) selection falls back to the grid
        // rather than a blank player.
        let Some(app) = launcher.find(&view.selected) else {
            grid();
            return;
        };

        let runnable = match &app.pin {
            crate::apps::launcher::AppPin::Deployed(entry) => {
                self.deployed_runnable(peers, app, entry)
            }
            crate::apps::launcher::AppPin::Release(hash) => {
                match self.release_runnable(peers, app, *hash) {
                    Ok(r) => r,
                    // ⛔ An ANSWER, not a wait — R4, APP-12, R2 and R1 all land
                    // here, with the reason and the way back.
                    Err(why) => {
                        crate::dom::games::render_refusal(
                            container,
                            ctx,
                            &grid_title,
                            &app.name,
                            &why,
                        );
                        return;
                    }
                }
            }
        };
        let Some(runnable) = runnable else {
            grid();
            return;
        };

        // Read the live save once: its parsed state seeds the app, its content
        // hash seeds the retention ring (so the host loop's first reclaim drops
        // the prior session's superseded blob — see `apps::save_retention`).
        //
        // ⚠ **Keyed by `{set}/{id}`, which is why the set survives the
        // cutover** (`apps::launcher::set_for_release`): a release says nothing
        // about sets, and an app that changed set here would look for its save
        // where nothing put one.
        let save_ent = peers.get_entity(
            &self.peer_id,
            &crate::app_paths::app_save_path(
                crate::app_paths::APP_ID,
                &self.peer_id,
                app.set,
                &app.id,
            ),
        );
        let init_save_hash = save_ent.as_ref().map(|e| e.content_hash);
        let init_state = save_ent
            .map(|e| AppSave::from_entity(&e).state)
            .unwrap_or_default();

        let cfg = crate::dom::games::GamesHostConfig {
            peer_id: self.peer_id.clone(),
            set: app.set.to_string(),
            // One window now, so the back button reads "← Apps" whichever set
            // the running app came from.
            back_label: grid_title.clone(),
            // The app's preferred-size hint, or None → the per-set default
            // (games square-capped, tools fill).
            size: runnable.size,
            game_id: app.id.clone(),
            game_name: app.name.clone(),
            bundle_html: runnable.html,
            // ⚠ **Granted, not declared** — the two are the same value today
            // because there is no consent surface yet (§2.5's `granted`, and
            // `B-58` is where it has to become visible). Which shape the
            // declaration was READ from is `Runnable`'s business, one call
            // above.
            reach: runnable.reach,
            requires: runnable.requires,
            script_posture: runnable.script_posture,
            delivery: runnable.delivery,
            init_state,
            init_save_hash,
            files: runnable.files,
            assets: runnable.assets,
            // The person's working files live in THIS profile's tree, whoever
            // published the app (`crate::apps::workspace`).
            workspace: runnable.workspace.then(|| crate::apps::workspace::WorkspaceSource {
                app_id: app.id.clone(),
                prefix: crate::app_paths::app_workspace_prefix(
                    crate::app_paths::APP_ID,
                    &self.peer_id,
                    app.set,
                    &app.id,
                ),
            }),
            size_key: crate::window_size::size_key(TYPE_NAME, Some(&app.key())),
        };
        self.running.replace(Some(cfg.game_name.clone()));
        self.running_key.replace(Some(format!("{}/{}", cfg.set, cfg.game_id)));
        debug_assert_eq!(
            cfg.size_key,
            crate::window_size::size_key(TYPE_NAME, self.running_key.borrow().as_deref()),
            "the player files a fit under the key the renderer reads"
        );
        let listener = crate::dom::games::render_player(container, peers, ctx, &cfg);
        *self.listener.borrow_mut() = listener;

        // A player is live: a rebuild from here replaces the iframe we just
        // mounted and restarts the app. Neither this window's own save writes
        // nor another Apps window's catalog/bundle download may do that.
        self.player_gate.set_open(false);
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for AppWindow {
    fn drop(&mut self) {
        if let Some(l) = self.listener.borrow_mut().take() {
            crate::dom::games::remove_listener(&l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::content_site::http_poll::PollError;

    /// **R3 — do not retry a 404.** The one that was open: a withheld set burned
    /// the full five attempts before the finding that reports it could appear,
    /// so the user waited ~9 s for an answer the origin gave in the first 200 ms.
    #[test]
    fn a_withheld_artifact_is_not_retried_at_all() {
        assert_eq!(
            ladder_step(&PollError::NotFound(404), 1),
            LadderStep::Withheld,
            "the origin answered on attempt 1 — there is nothing to wait for"
        );
        assert_eq!(ladder_step(&PollError::NotFound(410), 1), LadderStep::Withheld);
    }

    /// The retryable half is unchanged, and that is the point: this fix must not
    /// buy R3 by making a CDN hiccup fatal. Every attempt below the cap still
    /// waits the documented backoff.
    #[test]
    fn a_retryable_failure_still_climbs_the_documented_ladder() {
        let e = PollError::Decode("truncated".into());
        for (attempt, expected) in [(1, 600), (2, 1200), (3, 2400), (4, 4800)] {
            assert_eq!(
                ladder_step(&e, attempt),
                LadderStep::Retry { backoff_ms: expected },
                "attempt {attempt}"
            );
        }
        assert_eq!(
            ladder_step(&e, MAX_ATTEMPTS),
            LadderStep::Exhausted,
            "the ladder is spent at the cap — and 'spent' is not 'withheld'"
        );
    }

    /// The comment says *~9 s of coverage for a blip*. A number in a comment
    /// drifts; this is the same number, computed. It is also what makes the
    /// withheld case's cost concrete — that is the wait R3 removes.
    #[test]
    fn the_ladder_costs_what_its_comment_says() {
        let e = PollError::HashMismatch;
        let total: u32 = (1..MAX_ATTEMPTS)
            .map(|a| match ladder_step(&e, a) {
                LadderStep::Retry { backoff_ms } => backoff_ms,
                other => panic!("attempt {a} should still retry, got {other:?}"),
            })
            .sum();
        assert_eq!(total, 9000, "600 + 1200 + 2400 + 4800");
    }

    /// **The three stopping/continuing outcomes stay apart** (AP40). `Withheld`
    /// and `Exhausted` both end the loop, and collapsing them is how the
    /// launcher ends up telling a user to *reopen the window to retry* a
    /// publisher that already said it does not carry the set.
    #[test]
    fn a_withheld_answer_and_a_spent_ladder_are_different_words() {
        assert_ne!(
            ladder_step(&PollError::NotFound(404), MAX_ATTEMPTS),
            ladder_step(&PollError::Decode("x".into()), MAX_ATTEMPTS),
            "at the cap both stop, but only one of them was answered"
        );
    }

    #[test]
    fn the_apps_window_type_is_peer_scoped() {
        let a = AppWindow::apps_window_type();
        assert_eq!(a.name, TYPE_NAME);
        assert!(matches!(a.scope, crate::window::WindowScope::Peer));
    }

    /// The merge removed the `Games` window type. Anything holding that key —
    /// a persisted workspace, a baked startup surface, a shell verb — must
    /// still land on the launcher rather than resolving to no factory and
    /// silently opening nothing.
    #[test]
    fn the_retired_games_key_still_opens_the_launcher() {
        assert_eq!(crate::window::canonical_window_type("Games"), TYPE_NAME);
        assert!(crate::window_registry::standard_window_types()
            .iter()
            .any(|t| t.name == TYPE_NAME));
        assert!(
            !crate::window_registry::standard_window_types()
                .iter()
                .any(|t| t.name == "Games"),
            "Games must no longer be registered — the alias is the only path"
        );
    }

    #[test]
    fn view_state_round_trips() {
        let s = AppViewState {
            selected: "games/chess".into(),
            filter: "games".into(),
            panel: "saves".into(),
            focus: "games/chess".into(),
        };
        assert_eq!(AppViewState::from_entity(&s.to_entity()), s);
        assert_eq!(s.to_entity().entity_type, APP_VIEW_TYPE);
    }

    /// A state written by the pre-merge windows carries `selected` and no
    /// `filter`. It must decode rather than reset to the grid, and the absent
    /// filter must read as "no filter" — not as a chip key nothing matches.
    #[test]
    fn a_pre_merge_view_state_decodes_with_no_filter() {
        let legacy = Entity::new(
            APP_VIEW_TYPE,
            entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
                entity_ecf::Value::Text("selected".into()),
                entity_ecf::text("chess"),
            )])),
        )
        .unwrap();
        let st = AppViewState::from_entity(&legacy);
        assert_eq!(st.selected, "chess");
        assert_eq!(st.filter, "");
        assert!(category::passes(&st.filter, paths::GAMES_SET, Some("cards")));
    }

    #[test]
    fn a_backup_reference_names_a_set_an_id_and_a_stamp() {
        assert_eq!(
            parse_backup_ref("games/chess/1755630000000"),
            Some(("games", "chess", 1_755_630_000_000))
        );
        assert_eq!(parse_backup_ref("games/chess"), None);
        assert_eq!(parse_backup_ref("games/chess/not-a-stamp"), None);
        assert_eq!(parse_backup_ref(""), None);
    }

    /// Drive backup → restore → delete through `handle_action` — the real entry
    /// point, not the helpers underneath it — because the panel's buttons are
    /// the only way a user reaches any of this.
    #[tokio::test]
    async fn a_save_can_be_snapshotted_rolled_back_and_the_snapshot_dropped() {
        use crate::apps::format::AppSave;
        use crate::apps::saves;

        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let mut w = (a.create)(1, &pid, &peers);

        let save_path =
            crate::app_paths::app_save_path(crate::app_paths::APP_ID, &pid, paths::GAMES_SET, "chess");
        let fire = |w: &mut Box<dyn WindowView>, peers: &Peers, event: &str, value: &str| {
            w.handle_action(
                &Action::WindowEvent {
                    window_id: 1,
                    event: event.to_string(),
                    value: value.to_string(),
                },
                peers,
            );
        };

        // Move one: a position worth keeping.
        peers.seed_write(&pid, save_path.clone(), AppSave::new("position-A").to_entity());
        fire(&mut w, &peers, SAVES_BACKUP_EVENT, "games/chess");
        let backups = saves::list_backups(&peers, &pid, paths::GAMES_SET, "chess");
        assert_eq!(backups.len(), 1, "one snapshot: {backups:?}");
        let stamp = backups[0].stamp_ms;

        // Move two: a position worth undoing.
        peers.seed_write(&pid, save_path.clone(), AppSave::new("position-B").to_entity());
        assert_eq!(
            AppSave::from_entity(&peers.get_entity(&pid, &save_path).unwrap()).state,
            "position-B"
        );

        fire(
            &mut w,
            &peers,
            SAVES_RESTORE_EVENT,
            &format!("games/chess/{stamp}"),
        );
        assert_eq!(
            AppSave::from_entity(&peers.get_entity(&pid, &save_path).unwrap()).state,
            "position-A",
            "restore must put the snapshot back over the live save"
        );
        // …and the snapshot is still there: restoring is a copy, not a move, so
        // it can be done twice.
        assert_eq!(
            saves::list_backups(&peers, &pid, paths::GAMES_SET, "chess").len(),
            1
        );

        fire(
            &mut w,
            &peers,
            SAVES_DROP_EVENT,
            &format!("games/chess/{stamp}"),
        );
        assert!(saves::list_backups(&peers, &pid, paths::GAMES_SET, "chess").is_empty());
        // Dropping a backup must not touch the live save — even when the live
        // save was restored FROM it and the two share one content blob.
        assert_eq!(
            AppSave::from_entity(&peers.get_entity(&pid, &save_path).unwrap()).state,
            "position-A",
            "deleting the snapshot must not take the live save's bytes with it"
        );
    }

    /// The panel is a third view and its openness is durable. A reload must put
    /// the user back in it, and the four state fields must not overwrite each
    /// other — each event edits one field of one entity.
    #[tokio::test]
    async fn the_panel_and_the_filter_survive_each_other() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let mut w = (a.create)(1, &pid, &peers);
        let state_path =
            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1);
        let read = |peers: &Peers| {
            AppViewState::from_entity(&peers.get_entity(&pid, &state_path).unwrap())
        };
        let fire = |w: &mut Box<dyn WindowView>, peers: &Peers, event: &str, value: &str| {
            w.handle_action(
                &Action::WindowEvent {
                    window_id: 1,
                    event: event.to_string(),
                    value: value.to_string(),
                },
                peers,
            );
        };

        fire(&mut w, &peers, FILTER_EVENT, "games");
        fire(&mut w, &peers, SAVES_PANEL_EVENT, "1");
        fire(&mut w, &peers, SAVES_FOCUS_EVENT, "games/chess");
        let st = read(&peers);
        assert_eq!((st.filter.as_str(), st.panel.as_str()), ("games", "saves"));
        assert_eq!(st.focus, "games/chess");

        // Leaving drops the expanded row but keeps the filter you chose.
        fire(&mut w, &peers, SAVES_PANEL_EVENT, "");
        let st = read(&peers);
        assert_eq!(st.panel, "");
        assert_eq!(st.focus, "", "the expanded row is not remembered across a leave");
        assert_eq!(st.filter, "games", "the chip choice is");
    }

    #[test]
    fn a_selection_names_a_set_and_an_id() {
        assert_eq!(parse_selection("games/chess"), Some(("games", "chess")));
        assert_eq!(parse_selection(""), None);
        // The pre-merge form: no set, resolved against the live catalogs.
        assert_eq!(parse_selection("chess"), Some(("", "chess")));
    }

    /// Default (no `demo-apps`): opening a launcher window must NOT seed fake
    /// apps — with no origin/ingest the tree stays empty so the UI shows the
    /// honest empty state.
    #[cfg(not(feature = "demo-apps"))]
    #[tokio::test]
    async fn factory_does_not_seed_fake_apps() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let _ = (a.create)(1, &pid, &peers);
        for set in paths::APP_SETS {
            assert!(
                peers
                    .get_entity(&pid, &paths::catalog_path(&pid, set))
                    .is_none(),
                "set {set} must not be seeded with a fake catalog"
            );
        }
    }

    /// Under `demo-apps` (e2e only): opening each launcher seeds its baked
    /// fixture so the launcher→player e2e has a deterministic app.
    #[cfg(feature = "demo-apps")]
    #[tokio::test]
    async fn the_one_factory_seeds_every_set() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        let a = AppWindow::apps_window_type();
        let _ = (a.create)(1, &pid, &peers);

        let gcat = peers
            .get_entity(&pid, &paths::catalog_path(&pid, paths::GAMES_SET))
            .map(|e| AppCatalog::from_entity(&e))
            .expect("games catalog seeded");
        assert!(gcat.entries.iter().any(|e| e.id == "war"));
        assert!(peers
            .get_entity(&pid, &paths::bundle_path(&pid, paths::GAMES_SET, "war"))
            .is_some());

        let acat = peers
            .get_entity(&pid, &paths::catalog_path(&pid, paths::APPS_SET))
            .map(|e| AppCatalog::from_entity(&e))
            .expect("apps catalog seeded");
        assert!(acat.entries.iter().any(|e| e.id == "calculator"));
    }

    /// The merge in one assertion: ONE window, and the grid it renders holds
    /// entries from BOTH sets. Before the merge no single window could.
    #[cfg(feature = "demo-apps")]
    #[tokio::test]
    async fn one_window_shows_both_sets_and_tags_each_entry_with_its_set() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let _ = (a.create)(1, &pid, &peers);

        let launcher = resolve_launcher(&peers, &pid);
        let war = launcher.find("war").expect("the games-set fixture is in the merged grid");
        let calc = launcher
            .find("calculator")
            .expect("the apps-set fixture is in the merged grid");
        assert_eq!(war.set, paths::GAMES_SET);
        assert_eq!(calc.set, paths::APPS_SET);

        // …and the chips fold those into the coarse row, counts included.
        let chips =
            category::chips_for(launcher.apps.iter().map(|a| (a.set, a.category.as_deref())));
        let keys: Vec<&str> = chips.iter().map(|c| c.key).collect();
        assert_eq!(
            keys,
            vec![category::ALL, category::GAMES, category::TOOLS, category::OTHER],
            "war -> Games, calculator -> Tools, ping (no category) -> Other"
        );
    }

    /// A selection is resolved against the live catalogs — including the bare
    /// id the pre-merge windows persisted, whose set has to be recovered by
    /// lookup. Without this a returning user is bounced to the grid.
    #[cfg(feature = "demo-apps")]
    #[tokio::test]
    async fn a_pre_merge_bare_id_still_resolves_to_its_app() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let _ = (a.create)(1, &pid, &peers);
        let launcher = resolve_launcher(&peers, &pid);

        let app = launcher.find("war").expect("bare id resolves");
        assert_eq!((app.set, app.id.as_str()), (paths::GAMES_SET, "war"));

        let app = launcher.find("apps/calculator").expect("qualified resolves");
        assert_eq!((app.set, app.id.as_str()), (paths::APPS_SET, "calculator"));

        // A set-qualified id that does not exist in THAT set is not silently
        // served from the other one.
        assert!(launcher.find("apps/war").is_none());
        // An unpublished app falls back to the grid rather than a blank player.
        assert!(launcher.find("games/gone").is_none());
    }

    #[test]
    fn app_source_is_local_when_no_origins() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        assert_eq!(app_source(&peers, &me, paths::GAMES_SET), (me.clone(), None));
        assert_eq!(app_source(&peers, &me, paths::APPS_SET), (me, None));
    }

    #[test]
    fn app_source_prefers_a_registered_foreign_origin() {
        use crate::content_site::origins;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        origins::set_origin(&peers, &me, "PUBPEER", "http://pub.example");
        assert_eq!(
            app_source(&peers, &me, paths::APPS_SET),
            ("PUBPEER".to_string(), Some("http://pub.example".to_string()))
        );
    }

    /// **The re-key gate for the Apps surface. Its PRECONDITION is the test.**
    ///
    /// Incident, 2026-09-05, found on a real deployment after a domain re-keyed:
    /// the home and content-site surfaces healed and Apps never did, because
    /// `peer_supersession::resolve` had two call sites and both were in
    /// `views/content_site/model.rs`.
    ///
    /// **Warming the retired peer's catalog first is what makes this a gate
    /// rather than theatre**, and it is why the obvious version of this test is
    /// worthless: with no catalog held for either peer, `app_source`'s first
    /// loop finds nothing, falls through to "the first foreign origin", and the
    /// answer depends on which peer id happens to sort first — so an unwarmed
    /// fixture can pass with the defect fully present. The production profile
    /// held the OLD peer's catalog, which is exactly what made the dead peer win
    /// and kept it winning: the new publisher could only earn a catalog by being
    /// fetched, and the fetch was what the heuristic refused to make.
    ///
    /// Falsified: revert `list_origins` to return `list_origins_raw` and this
    /// reds with `apps_peer == RETIRED`.
    #[test]
    fn a_rekeyed_domain_stops_serving_apps_from_the_retired_publisher() {
        use crate::content_site::origins;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();

        // REAL peer ids, because `catalog_path` is peer-qualified
        // (`/{peer}/apps/{set}/catalog`) and the store rejects a path whose peer
        // segment is not one — a placeholder string makes the warming `put` a
        // silent no-op and the precondition unreachable.
        //
        // The RETIRED one is chosen to sort FIRST, so that even the fallback
        // arm ("the first foreign origin") would hand back the dead peer. That
        // removes sort order as an accidental source of a pass.
        let a = Peers::new_direct().primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let (retired, live) = if a < b { (a, b) } else { (b, a) };
        let (retired, live) = (retired.as_str(), live.as_str());

        // Both are registered: the adoption path only ever ADDS, so a re-key
        // leaves the retired row in place beside the new one.
        origins::set_origin(&peers, &me, retired, "http://old.example");
        origins::set_origin(&peers, &me, live, "http://new.example");

        // THE PRECONDITION. A returning profile holds the retired publisher's
        // catalog and nothing else — the stale copy the heuristic reads as
        // "stable". Written through the `WriterHandle`, which is the same path
        // `foreign_cache::ensure_current` uses to land a fetched catalog, so the
        // fixture reproduces the profile rather than approximating it.
        peers
            .writer_handle_for(&me)
            .expect("direct arm always has a writer")
            .put(
                paths::catalog_path(retired, paths::APPS_SET),
                AppCatalog::default().to_entity(),
            );
        assert!(
            peers
                .get_entity(&me, &paths::catalog_path(retired, paths::APPS_SET))
                .is_some(),
            "precondition not established — without the warmed stale catalog this \
             test cannot distinguish the fix from the defect"
        );

        crate::peer_supersession::set_all(
            [(retired.to_string(), live.to_string())].into_iter().collect(),
        );

        let (apps_peer, origin) = app_source(&peers, &me, paths::APPS_SET);
        crate::peer_supersession::set_all(Default::default());

        assert_eq!(
            apps_peer, live,
            "the Apps surface is still sourcing from the RETIRED publisher after a \
             re-key. This is the production incident: the profile holds the dead \
             peer's catalog, so it looks like the stable choice, and the live peer \
             can never earn one because the fetch that would give it a catalog is \
             the one this refuses to make."
        );
        assert_eq!(origin.as_deref(), Some("http://new.example"));
    }

    #[cfg(feature = "demo-apps")]
    #[test]
    fn ensure_demo_apps_seeds_each_set() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        ensure_demo_apps(&peers, &pid);
        for set in paths::APP_SETS {
            assert!(
                peers
                    .get_entity(&pid, &paths::catalog_path(&pid, set))
                    .is_some(),
                "set {set} seeded"
            );
        }
    }
}
