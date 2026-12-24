//! The Apps window — the JS-apps platform surface.
//!
//! **One** window over **both** app-sets. The `games` / `apps` split is a
//! *storage* partition (`/{peer}/apps/{set}/…`, decided at ingest by
//! [`paths::set_for_type`]) and it stays exactly that; it stopped being a
//! *window* partition when Games and Apps merged here. A person looking for
//! something to open should not have to know which of two windows a publisher's
//! `type` field routed it to — they get one launcher and a row of category
//! chips ([`crate::domain::apps::category`]).
//!
//! The launcher lists every set's apps in one grid and runs the selected one in
//! a **sandboxed iframe** (the entity-apps host contract).
//!
//! State model (all entity-backed):
//! - **catalog + bundles** live in the tree under `/{peer}/apps/{set}/…`
//!   ([`crate::domain::apps`]), one catalog per set, each with its own source
//!   resolution ([`app_sources`], one row per registered publisher); populated
//!   from a registered origin / publish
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

use crate::adapters::entity::writer_handle::WriterExt;

/// The player bar's size affordances (expand-in-window / fill-the-screen) as
/// rules, so the labels and what is offered are covered by `make test` rather
/// than living inside `create_element` calls.
pub mod stage;
#[cfg(target_arch = "wasm32")]
mod install;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use crate::domain::apps::category;
use crate::domain::apps::format::{AppBundle, AppEntry};
#[cfg(any(test, feature = "demo-apps"))]
use crate::domain::apps::format::AppCatalog;
#[cfg(feature = "demo-apps")]
use crate::domain::apps::format::APP_CATALOG_TYPE;
use crate::domain::apps::paths;
use crate::adapters::entity::window_watch::WindowWatch;
use entity_entity::Entity;

/// `WindowEvent` name a launcher tile / back button emits. Value = `"{set}/{id}"`
/// naming the app to open, or `""` to return to the grid. Defined here (not in
/// the wasm-only `dom` module) so the native `handle_action` can match on it.
pub const SELECT_EVENT: &str = "select_game";

/// The once-per-window key of a release fetch (`ensure_release`), and of the
/// give-up that turns *Opening…* into an answer (`B-238`).
#[cfg(target_arch = "wasm32")]
fn release_fetch_key(app: &crate::domain::apps::launcher::LauncherApp, hash: entity_hash::Hash) -> String {
    format!("{}:release:{}", app.publisher, hash.to_hex())
}

/// [`release_fetch_key`]'s twin for the payload blob (`ensure_payload`).
#[cfg(target_arch = "wasm32")]
fn payload_fetch_key(app: &crate::domain::apps::launcher::LauncherApp, payload: entity_hash::Hash) -> String {
    format!("{}:payload:{}", app.publisher, payload.to_hex())
}

/// `WindowEvent` name a category chip emits. Value = the chip key
/// ([`crate::domain::apps::category`]), `"all"` for no filter.
pub const FILTER_EVENT: &str = "filter_apps";
/// *Icons* (`""`) or *List* (`"list"`) — how the grid draws (`B-257` U5),
/// persisted per window in [`AppViewState::layout`].
pub const LAYOUT_EVENT: &str = "apps_layout";

/// ⭐ **Whose apps this window shows.** Value = a publisher's peer id, or `""`
/// to come back to this profile's own list
/// ([`crate::domain::apps::sources::AppScope`]).
///
/// Emitted by the way back out of a browse. The way *in* is
/// [`crate::shell::windowing::window::WindowView::aim`], not an event — a browse starts in
/// another window (the Registry Browser resolving a name) and arrives as a
/// spawn target.
pub const SUBJECT_EVENT: &str = "apps_subject";

/// ⭐ **Dig into one app** (`B-77`(2)). Value = a selection key
/// (`{set}/{id}@{publisher}`), or `""` to come back to the grid.
///
/// A sibling of [`SELECT_EVENT`] rather than a mode of it, because the two mean
/// different things to a person: *open this* runs an app, *details* tells them
/// what it is. Emitted by the control beside each card and by the way back.
pub const DETAIL_EVENT: &str = "apps_detail";
/// A word pressed on the details screen (`B-257` U6): back to the list,
/// filtered by it. Value = the filter key the word selects
/// ([`crate::domain::apps::category::key_of_word`]).
pub const DETAIL_TAG_EVENT: &str = "apps_detail_tag";

/// ⭐ Open (`"1"`) or leave (`""`) the *where your apps come from* view
/// (`B-77`(3), [`crate::shell::dom::app_sources`]).
pub const SOURCES_PANEL_EVENT: &str = "apps_sources";
/// *How apps work* (`B-257` U7): `"1"` opens the explainer, `""` leaves it.
pub const HELP_PANEL_EVENT: &str = "apps_help";
/// Add a publisher (the value, a peer id) to this profile's Apps list — §2.6's
/// *source*, `B-133`.
pub const ADD_SOURCE_EVENT: &str = "apps_add_source";
/// Take a publisher (the value) out of this profile's Apps list.
pub const REMOVE_SOURCE_EVENT: &str = "apps_remove_source";
/// Narrow the person's own list to one publisher (the value, a peer id; `""`
/// = all) — [`AppViewState::publisher`].
pub const PUBLISHER_FILTER_EVENT: &str = "apps_publisher_filter";
/// ⭐ **Install** the app the value (a selection key) names (`B-257` I4,
/// Amendment 4): adopt the release the catalog lists now (R13-gated) and hold
/// its whole closure. Also *Finish installing* and *Install anyway*.
pub const INSTALL_EVENT: &str = "apps_install";
/// **Uninstall** the app the value names — the adoption record only (R8); the
/// bytes stay as a cache, the saves stay.
pub const UNINSTALL_EVENT: &str = "apps_uninstall";
/// *Remove from My apps* — an app listed only because the person ran it
/// (`B-257`, [`crate::domain::apps::ran`]). Value: the app's selection key.
pub const REMOVE_RAN_EVENT: &str = "apps_remove_ran";

/// ⭐ **A keystroke in the Apps search box** (`B-146` §6). Value = the box's
/// whole text. **Session-only**, like Files' search: what a person is looking
/// for right now is navigation, not a structural choice a reload should keep.
/// *Read more publishers* — the next chunk of the registry walk (`B-257`).
/// Session-only: it asks again, and writes no view-state.
pub const WALK_MORE_EVENT: &str = "apps_walk_more";
pub const SEARCH_EVENT: &str = "apps_search";
/// The search box's draft-tracked field id (`components::text_input`).
pub const SEARCH_FIELD: &str = "apps-search";
/// Toggle whether the `maturity:debug` apps are listed (`B-146` §5) — the
/// filter row's checkbox. Session-only, for [`SEARCH_EVENT`]'s reason.
pub const DEBUG_EVENT: &str = "apps_show_debug";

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
/// Download a save (its R12 state key) or a backup (`"{key}/{stamp}"`) as a
/// `.entitysave` file.
pub const SAVES_DOWNLOAD_EVENT: &str = "apps_saves_download";
/// A save file was picked from this device; its bytes wait in
/// [`SavesUi::picked`].
pub const SAVES_PICKED_EVENT: &str = "apps_saves_picked";

/// Split a `"{key}/{stamp}"` backup reference (`S-1`: `key` is R12's
/// `{id}-{h}`, which holds no `/`).
pub fn parse_backup_ref(value: &str) -> Option<(&str, u64)> {
    let (key, stamp) = value.rsplit_once('/')?;
    if key.is_empty() || key.contains('/') {
        return None;
    }
    Some((key, stamp.parse().ok()?))
}

/// The display name of the app a state key belongs to, among the apps this
/// profile lists — else the id the key was derived from. Display only.
pub fn state_key_name(peers: &Peers, me: &str, key: &str) -> String {
    resolve_launcher(peers, me)
        .apps
        .iter()
        .find(|a| a.state_key() == key)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| crate::domain::apps::identity::id_of_state_key(key).unwrap_or(key).to_string())
}

/// Every publisher this profile lists an app with `id` from — the fact R12's
/// `rekey_decision` needs to file a pre-`S-1` save file (exactly one, or not).
pub fn publishers_of_id(peers: &Peers, me: &str, id: &str) -> Vec<String> {
    let mut out: Vec<String> = resolve_launcher(peers, me)
        .apps
        .iter()
        .filter(|a| a.id == id)
        .map(|a| a.publisher.clone())
        .collect();
    out.sort();
    out.dedup();
    out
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
    pub found: Vec<(String, crate::domain::apps::saves::SaveBundle)>,
    /// A list/pull is in flight — the button says so rather than looking inert.
    pub busy: bool,
    /// A save file picked from this device, waiting for the window to import
    /// it. Taken exactly once.
    pub picked: Option<(String, Vec<u8>)>,
}

/// [`SavesUi::status`] as a [`crate::shell::monitor::save_ack::NoticeSlot`].
struct SavesNotice {
    ui: std::rc::Rc<std::cell::RefCell<SavesUi>>,
    dirty: crate::adapters::entity::window_watch::DirtyFlag,
}

impl crate::shell::monitor::save_ack::NoticeSlot for SavesNotice {
    fn key(&self) -> usize {
        std::rc::Rc::as_ptr(&self.ui) as *const () as usize
    }

    fn current(&self) -> Option<String> {
        Some(self.ui.borrow().status.clone())
    }

    fn show(&self, text: String, _is_error: bool) {
        self.ui.borrow_mut().status = text;
        self.dirty.mark();
    }
}

/// ⭐ **The app a person just opened or left, drawn before the store shows it**
/// (`B-270` option C). A write is kept before it is seen, so the render that
/// follows a press reads the selection it replaced — and with a running app now
/// KEPT by a redraw, Back sat on the app until the store caught up (~1.4 s on
/// the Worker arm; measured 12-06). `MODEL-REACTIVE-DATA-FLOW` §2: draw local
/// feedback first; a subscription covers the rest.
///
/// A working copy of `selected` in the window's view-state record, and only
/// while it is ahead of it: dropped once the store reads the press, or reads
/// anything but what it read when the press was made (somebody else moved it).
/// What it read then is what the last render drew from — so a press reads
/// nothing, and no read sits beside the write it makes.
#[derive(Default)]
pub struct PressedSelection {
    /// What the store read at the last render.
    last: std::cell::RefCell<String>,
    /// `(what the store read, what was pressed)`, while the store is behind.
    pressed: std::cell::RefCell<Option<(String, String)>>,
}

impl PressedSelection {
    /// The person pressed `want`.
    pub fn press(&self, want: String) {
        let base = self.last.borrow().clone();
        *self.pressed.borrow_mut() = (base != want).then_some((base, want));
    }

    /// The selection to draw, given what the store reads now.
    pub fn resolve(&self, store: &mut String) {
        *self.last.borrow_mut() = store.clone();
        let mut pressed = self.pressed.borrow_mut();
        match pressed.as_ref() {
            Some((base, want)) if store == base => *store = want.clone(),
            Some(_) => *pressed = None,
            None => {}
        }
    }
}

/// Split a selection into `(set, id)`, **with any `@{publisher}` stripped**.
/// Returns `None` for `""` (the grid).
///
/// A **bare id with no `/`** is a selection persisted by the pre-merge Games or
/// Apps window; its set is unknown here and is resolved against the live
/// catalogs by the caller. Returning `("", id)` rather than refusing keeps a
/// returning user on the app they left open instead of bouncing them to the
/// grid for a reason they cannot see.
///
/// ⚠ **The publisher is dropped here on purpose, and that is why this stayed a
/// two-tuple** (`B-76`). Its callers ask *which app id, in which set* —
/// `views::programs` matches the id against its built-in registry, and the Apps
/// window resolves the set. The caller that needs the publisher is
/// [`crate::domain::apps::launcher::Launcher::find`], which takes the **whole**
/// selection string and does its own split, so widening this signature would
/// have made every caller handle a value only one of them wants.
pub fn parse_selection(value: &str) -> Option<(&str, &str)> {
    if value.is_empty() {
        return None;
    }
    let (set, id_part) = match value.split_once('/') {
        Some((set, id)) if !id.is_empty() => (set, id),
        _ => ("", value),
    };
    // An app id cannot contain `@` (`apps::release::is_app_id`), so the first
    // one begins the publisher. A trailing `@` leaves the id intact rather than
    // emptying it — same reason this function returns a bare id instead of
    // refusing.
    let id = match id_part.split_once('@') {
        Some((id, _)) if !id.is_empty() => id,
        _ => id_part,
    };
    Some((set, id))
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
    /// the actual chip fold ([`crate::domain::apps::category`]) rather than a fixture
    /// that all lands in `other`.
    category: &'static str,
    /// Launcher-card emoji (empty = letter fallback).
    glyph: &'static str,
    html: &'static str,
    /// entity-apps `type` (empty = ordinary `srcdoc` app). [`paths::APP_TYPE_L5`]
    /// marks an L5 app the host delivers via `src` (`?app-host={id}`); its `html`
    /// is an unused placeholder (the payload is browser-rust in stripped mode).
    app_type: &'static str,
    /// Declares the host's file verbs (`x-files`, [`crate::domain::apps::app_files`]).
    files: bool,
    /// Declares the person's files (`x-fs`, [`crate::domain::apps::app_fs`]).
    fs: bool,
    /// The release's `tags` (`B-146`; `key:value` facets and bare words).
    tags: &'static [&'static str],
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
            fs: false,
            tags: &[],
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
                fs: false,
                tags: &[],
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
                fs: false,
                tags: &[],
            },
            // The app side of the host's `x-file` verbs — with Folder Probe, the
            // fixtures that declare `x-files`; the others double as the not-declared case.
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
                fs: false,
                // `B-146` §5: the one fixture marked `labs`, so a browser sees the marker
                // (`data-maturity`). Not `debug`: that hides it, and later phases launch it.
                tags: &["maturity:labs"],
            },
            // The app side of `x-fs` — the ONE fixture that declares it. It lists
            // the folder it is handed in the same pass as the pick's answer
            // (`B-182`: the answer went out before the grant was kept).
            Token {
                id: "folder-probe",
                name: "Folder Probe", // i18n-ignore — e2e-only demo fixture, not in production builds
                description: "Asks for a folder and lists it the moment it is handed one.", // i18n-ignore — e2e-only demo fixture
                saves: false,
                category: "", // folds into `other`
                glyph: "📂",
                html: include_str!("fixtures/folder_probe.html"),
                app_type: "",
                // Both contracts, as entity-apps' own apps declare them (`B-242`).
                files: true,
                fs: true,
                tags: &[],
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
                fs: t.fs,
                tags: t.tags.iter().map(|t| t.to_string()).collect(),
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
/// ⚠ **Minted through [`crate::domain::apps::mint::mint_set`], never hand-built.** A
/// hand-built fixture is a second writer, and the reader would then be gated
/// against bytes the real writer never produces (`apps::view`'s rule, which is
/// why its own gate seeds through the minter).
///
/// ⚠ `category: "utility"` so the chip row this adds a card to is one that
/// already exists — a fixture must not change what the phase before it asserts.
#[cfg(feature = "demo-apps")]
pub fn ensure_demo_release(peers: &Peers, peer_id: &str) {
    use crate::domain::apps::mint::{mint_set, SourceDeclarations};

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
        // ⭐ The one release-pinned fixture, so the one that can be an *Open
        // with* target (§8 needs `AppPin::Release` and an `x-opens`): it declares
        // the person's files and opens `.txt` (`B-184` item 2's gate).
        fs: true,
        ..Default::default()
    };
    let mut ing = crate::domain::apps::ingest::IngestedApps::default();
    ing.bundles.push((entry.id.clone(), AppBundle::new(HTML)));
    let mut decls = std::collections::BTreeMap::new();
    decls.insert(
        entry.id.clone(),
        SourceDeclarations {
            version: Some("1.0.0".into()),
            opens: Some(serde_json::json!([{ "ext": ["txt"], "as": "view" }])),
            // ⭐ `B-250`: it TAKES a hand — an `open` row naming no type takes
            // its `x-opens` (`.txt`), so Hand Probe's text reaches it.
            handles: Some(serde_json::json!([{ "verb": "open" }])),
            ..Default::default()
        },
    );
    // ⭐ `B-250`: the hand's SENDER — a second release-pinned fixture, because
    // the declarations live on a release and a sender is never offered itself.
    // It hands a `.txt` inline (no `x-fs`, so Open with's *Other apps* — which
    // lists apps that take files — is unchanged), and `utility` keeps the chip
    // row the phases before it assert.
    let sender = AppEntry {
        id: "hand-probe".into(),
        name: "Hand Probe".into(), // i18n-ignore — e2e-only demo fixture
        description: "Hands a text to another app and shows the one answer.".into(), // i18n-ignore — e2e-only demo fixture
        category: Some("utility".into()),
        glyph: Some("🤝".into()),
        ..Default::default()
    };
    ing.bundles.push((sender.id.clone(), AppBundle::new(include_str!("fixtures/hand_probe.html"))));
    decls.insert(
        sender.id.clone(),
        SourceDeclarations {
            version: Some("1.0.0".into()),
            hands: Some(serde_json::json!([{ "verb": "open", "ext": ["txt"] }])),
            ..Default::default()
        },
    );

    // ⭐ One declared dataset, staged the way an ingest stages one, so
    // `mint_release` turns it into §2.3's `datasets` entry plus an
    // `app/application/dataset-index` named by hash — the shape the player's
    // pinned arm serves.
    let store: std::sync::Arc<dyn entity_store::ContentStore> =
        std::sync::Arc::new(entity_store::MemoryContentStore::new());
    let mut index = crate::domain::apps::assets::AssetIndex::default();
    // The dataset FILE's bytes — an app's own data, not host text.
    let (file_entry, file_content) =
        crate::domain::apps::assets::stage_bytes(b"hello from a pinned dataset\n", &store) // i18n-ignore
            .expect("staging into a memory store cannot fail");
    index.entries.insert(DATASET_KEY.to_string(), file_entry);
    ing.assets.push(crate::domain::apps::assets::IngestedBundle {
        app_id: entry.id.clone(),
        bundle: DATASET_BUNDLE.to_string(),
        index,
        content: file_content,
    });
    let mut entry = entry;
    entry.assets = vec![DATASET_BUNDLE.to_string()];
    ing.catalog.entries.push(entry);
    ing.catalog.entries.push(sender);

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
        .get_entity(peer_id, &crate::domain::apps::catalog::catalog_path(peer_id))
        .map(|e| e.data == catalog_entity.data)
        .unwrap_or(false);
    if up_to_date {
        return;
    }
    let Some(writer) = peers.writer_handle_for(peer_id) else {
        tracing::warn!(peer = %peer_id, "demo apps: unrouted peer — the §2 demo app was not seeded");
        return;
    };
    let mut content = crate::domain::apps::mint::content_closure(&minted);
    // ⚠ The dataset FILES' closure is the ingest's, not the mint's — a mint
    // that carried it would double every VM image (`apps::mint`'s own note).
    for b in &ing.assets {
        content.extend(b.content.iter().cloned());
    }
    let mut bindings: Vec<(String, Entity)> =
        minted.iter().map(|app| (app.release_path(), app.entity.clone())).collect();
    // ⭐ R13's detached signature for each release, as a publish writes one
    // (`publish_writer`, step 4) — at the kernel's invariant pointer, signed
    // with this profile's own authoring key, the one the feed signs with. A
    // release with none is *listable only*: it runs, and it cannot be
    // installed (`B-257` I6 found the demo fixture had never signed).
    if let Some(kp) = crate::domain::feed::feed_compose::authoring_keypair(peer_id) {
        for app in &minted {
            let hash = app.entity.content_hash;
            let sig = entity_types::SignatureData { target: hash, signer: kp.peer_identity_hash(), signature: kp.sign(&hash.to_bytes()) }
                .to_entity();
            match sig {
                Ok(sig) => bindings.push((entity_hash::invariant_signature_path(peer_id, &hash), sig)),
                Err(e) => tracing::warn!(error = ?e, "demo apps: a release signature did not encode — that release is listable only"),
            }
        }
    }
    bindings.push((crate::domain::apps::catalog::catalog_path(peer_id), catalog_entity));
    // The content KEPT before any release or the catalog names it (`B-165`, `-18-b`).
    crate::adapters::entity::writer_handle::run_local(async move {
        for e in content {
            if let Err(why) = writer.content_put_kept(e).await {
                tracing::warn!(%why, "demo apps: a content entity was not kept — the §2 demo app was not seeded");
                return;
            }
        }
        for (path, entity) in bindings {
            writer.put_detached(path, entity);
        }
    });
}

/// ⭐ **Seed a WORKSPACE with a nested path** — the one stored shape that makes
/// the File Manager draw a FOLDER, so `B-91` can be answered in a browser.
///
/// `B-83` increment 5 shipped folder rows and a breadcrumb with no browser
/// evidence that either renders, because **no e2e reaches the app-workspace
/// place**: `Workspace` is the only place whose files carry a stored path
/// containing `/`, and nothing in the e2e corpus declares `x-workspace`. Five
/// Files-window tests passed beside an unverified surface, which reads as six.
///
/// Two files on purpose, and the pair is the whole fixture:
/// - `src/main.rs` — nested, so a `📁 src` row must appear and be clickable;
/// - `README.md` — at the root of the same workspace, so the folder row and a
///   plain file row are drawn in **one list** (which is what `dom::files` does)
///   and a gate can tell "the folder is there" from "everything moved into it".
///
/// ⚠ **Written through [`workspace::save`], never hand-built** — the same rule
/// [`ensure_demo_release`] states for the minter. A hand-built `WorkFile` would
/// be a second writer, and the window would then be gated against bytes the
/// real writer never produces: `save` is what chunks the body into
/// `system/content`, computes the blob hash that *is* the version, and keys the
/// entity at `{prefix}{path}` with the path intact.
///
/// ⚠ **Its app id is in no catalog, deliberately.** A `Work` row's owner is the
/// address `{set}/{app}` straight from the tree, with no catalog lookup — so
/// this adds two rows to the Files window and **changes nothing** in the Apps
/// window, which earlier phases assert against. Same reasoning as
/// `ensure_demo_release`'s *"a fixture must not change what the phase before it
/// asserts"*.
///
/// ⛔ **Direct arm only, and it says so rather than seeding nothing.** A
/// workspace needs a content store; on `?worker=1` `WorkStore::usable` refuses
/// (`B-86`'s patch is what lifts that). The Worker-arm Files window therefore
/// shows an empty Workspace place, which is the truth about that arm today.
///
/// ⛔⛔ **OPT-IN BY `?demo_workspace`, and that is not tidiness — seeding
/// unconditionally BROKE a passing gate.** With no persisted choice the Files
/// window opens on *the first non-empty place* (`output`'s computed fallback),
/// and `Place::ALL` puts `Workspace` fourth. Every other Files gate was asserting
/// against a profile where **every** place is empty, so the fallback reached its
/// `unwrap_or(MyFiles)` — seeding two workspace files made the window cold-open
/// on *Working files*, and
/// `a_file_from_this_device_is_kept_in_my_files_and_shared_only_on_purpose`
/// failed on its first assertion. ⚠ **The fixture was right and the seeding point
/// was wrong**, which is `ensure_demo_release`'s *"a fixture must not change what
/// the phase before it asserts"* arriving from the one direction that note does
/// not mention: not what is asserted BEFORE it, but every cold boot AFTER it.
/// Same shape as `?remote_fixture`, and narrower — `demo-apps` AND wasm32, so it
/// does not exist in a release build.
#[cfg(all(feature = "demo-apps", target_arch = "wasm32"))]
pub fn ensure_demo_workspace(peers: &Peers, peer_id: &str) {
    use crate::domain::apps::workspace::{self, PutFile};

    /// Not in any catalog — see the note above.
    const APP: &str = "workspace-probe";
    const NESTED: &str = "src/main.rs";
    const AT_ROOT: &str = "README.md";

    let asked = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| s.contains("demo_workspace"))
        .unwrap_or(false);
    if !asked {
        return;
    }
    let Some(writer) = peers.writer_handle_for(peer_id) else {
        tracing::warn!(peer = %peer_id, "demo workspace: unrouted peer — nothing seeded");
        return;
    };
    if let Err(why) = workspace::WorkStore::usable(&writer) {
        tracing::debug!(%why, "demo workspace: this arm cannot hold working files — nothing seeded");
        return;
    }
    // Not in any catalog, so this profile is its publisher (R12's key needs one).
    let prefix = crate::app_paths::app_workspace_prefix(
        crate::app_paths::APP_ID,
        peer_id,
        &crate::domain::apps::identity::state_key_segment(peer_id, APP),
    );
    // Idempotent: a save of the same bytes is the same blob and the same
    // version, but re-running it on every window open would still rewrite two
    // entities each time. The listing is the cheap check.
    if let Ok((files, _)) = workspace::list(&writer, &prefix) {
        if files.iter().any(|(p, _)| p == NESTED) {
            return;
        }
    }
    // A fixed mtime (seconds, as the record stores it) so the row's date column
    // is stable across runs — a fixture that pins a clock pins what a gate may
    // assert about it (`D26`).
    const MTIME: u64 = 1_762_300_000;
    // ⚠ `i18n-ignore` on both bodies: these are a fixture file's BYTES, not
    // host copy. The prose scanner cannot tell the contents of a file from a
    // string shown to a person — and it is right to ask, because that is the
    // one distinction a `&str` does not carry.
    let put = vec![
        PutFile {
            path: NESTED.into(),
            mode: 0o644,
            mtime: MTIME,
            bytes: b"fn main() { println!(\"hello from a folder\"); }\n".to_vec(), // i18n-ignore — a fixture file's bytes
        },
        PutFile {
            path: AT_ROOT.into(),
            mode: 0o644,
            mtime: MTIME,
            bytes: b"# workspace probe\n".to_vec(), // i18n-ignore — a fixture file's bytes
        },
    ];
    wasm_bindgen_futures::spawn_local(async move {
        match workspace::save(&writer, &prefix, &put, &[]).await {
            Ok(report) if report.failed.is_empty() => {
                tracing::info!(saved = report.saved, prefix = %prefix, "demo workspace: seeded a nested path")
            }
            Ok(report) => tracing::warn!(?report.failed, "demo workspace: some files refused"),
            Err(refusal) => tracing::warn!(code = refusal.code(), "demo workspace: the save was refused"),
        }
    });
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

/// **Every** publisher whose apps this profile should display, and the origin to
/// fetch each one's catalog from — the live-consumer source resolution
/// (`B-76`).
///
/// **Foreign-first, and every publisher the DEPLOYMENT registered.** A
/// deployment registers each hosting peer's origin, and a publisher's apps live
/// under THAT peer, not under the freshly-minted system peer — so every
/// *deployment-marked* foreign origin contributes, in
/// [`list_origins_marked`](crate::domain::content_site::origins::list_origins_marked)'
/// peer-id order. With **none** registered (plain dev / `make serve`) the
/// single fallback is the local peer's baked token. `peer == me` origins are
/// owned content (already local) and skipped.
///
/// ⛔ **A `user`-marked row is NOT in the estate** — see
/// [`scoped_app_sources`]. That row is an address somebody went and got by
/// resolving a name; reading it as an estate entry is what made *browse* and
/// *install* the same act.
///
/// Returns one entry per publisher — `(peer, Some(origin))` when fetching is
/// possible — or exactly one `(me, None)` for the local baked set.
///
/// ## ⛔ What this REPLACED, and why the preference it carried is gone
///
/// Until `B-76` this returned **one** `(publisher, origin)` and preferred the
/// publisher whose catalog we already held, else the first. With N registered
/// origins the launcher therefore rendered **one** of them and the other N−1
/// publishers' apps were never fetched and never listed. Not a bug in anything:
/// it was the single-publisher deployment this function was written for.
///
/// ⚠ **The preference existed for one reason and that reason does not survive
/// the fan-out**: it kept a newly-registered origin, sorting earlier, from
/// yanking a working set out from under a live session. Nothing is yanked when
/// everything is listed — a new origin **adds** cards. ⇒ deleted rather than
/// generalized, because *"prefer the publisher whose catalog we already hold"*
/// is a preference for **stale state**, and the one time it shipped without
/// [`list_origins`](crate::domain::content_site::origins::list_origins)' supersession
/// resolve in front of it, the production result (2026-09-05) was a returning
/// profile pinned to a **retired** publisher forever: the dead peer was the one
/// whose catalog it held, the new publisher could only earn a catalog by being
/// fetched, and the fetch was the thing the heuristic refused to make. The
/// surface then reported *the publisher withheld it* about a peer whose
/// replacement was serving those catalogs at 200.
///
/// ⇒ **the resolve is still load-bearing** (a superseded publisher must not be
/// listed at all), and it is still `list_origins`' chokepoint, not ours.
///
/// ⚠ **The SELECTION is a different question and keeps its stability** — it
/// lives in the view-state as [`crate::domain::apps::launcher::LauncherApp::selection_key`],
/// which names its publisher, so a re-sorted origin list cannot move what is
/// open.
#[cfg_attr(not(test), allow(dead_code))] // the estate-scoped form; only tests call it today
pub fn app_sources(peers: &Peers, me: &str) -> Vec<(String, Option<String>)> {
    scoped_app_sources(peers, me, &crate::domain::apps::sources::AppScope::Estate)
}

/// [`app_sources`] for an explicit scope — **the estate, or one publisher a
/// person went to look at** ([`crate::domain::apps::sources`]).
///
/// ⛔⛔ **The split this routes through is the reason `B-79` is three pieces
/// and not one.** Before it, every row in the origins registry was read as *a
/// publisher whose apps are mine to show*, including the rows the Registry
/// Browser writes when somebody resolves a name and presses one button
/// (`SOURCE_USER`). So the person-driven path did not merely not exist — the
/// nearest thing to it **enlisted a stranger's whole catalog permanently**,
/// which is the behaviour the operator rejected in as many words.
///
/// ⚠ **The I/O is here and the decision is next door**, deliberately: this
/// function reads the registry (which needs a `Peers` and an arm) and
/// [`crate::domain::apps::sources::sources_for`] decides (which needs neither, and is
/// therefore gated on every arm by `make test` — `AP79`).
pub fn scoped_app_sources(
    peers: &Peers,
    me: &str,
    scope: &crate::domain::apps::sources::AppScope,
) -> Vec<(String, Option<String>)> {
    let rows = crate::domain::content_site::origins::list_origins_marked(peers, me);
    // The walk is read only for the scope that shows it.
    let walked = match scope {
        crate::domain::apps::sources::AppScope::Registry => pinned_registry_id()
            .map(|reg| crate::domain::apps::registry_walk::sources(&peers.folder_peer(me), &reg))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    crate::domain::apps::sources::sources_for_added(&rows, me, scope, &crate::domain::apps::added::set(&peers.folder_peer(me)), &walked)
}

/// The pinned registry's peer id — the one the walk is keyed by. `None` when
/// nothing is pinned, and then there is no registry to search.
pub fn pinned_registry_id() -> Option<String> {
    crate::shell::session_config::pinned_registry().map(|(p, _)| p.peer_id)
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
    /// Which view is up: `""` = the grid / player, `"saves"`, `"sources"`,
    /// `"detail"`. Views, not modals — each replaces the window body, so each
    /// survives a reload like every other structural choice here.
    ///
    /// ⚠ **One field decides the view, and [`Self::detail`] only says which
    /// app** — a second field that could also mean *"we are in the detail
    /// view"* would be two sources for one question (`AP40`), and the two would
    /// disagree the first time something cleared one of them.
    /// ⚠ **An unknown word renders the grid** (the `_ => grid` arm), so a state
    /// written by a newer build opening in an older one lands somewhere real.
    pub panel: String,
    /// Which save's backup list is expanded in the panel, `"{set}/{id}"`.
    pub focus: String,
    /// ⭐ **Which app the detail view is about** — a selection key
    /// (`{set}/{id}@{publisher}`), empty when there is none.
    ///
    /// ⚠ **Its own field rather than `focus` or `selected`.** `focus` is the
    /// Saves panel's expanded row and `selected` is *the app that is RUNNING*:
    /// reusing either would mount a player the moment somebody pressed
    /// *Details*, or expand a backup list they never asked for when they came
    /// back. Three facts, three fields (`AP40`).
    pub detail: String,
    /// ⭐ **Whose apps this window is showing** — a publisher's peer id, or
    /// `""` for this profile's own estate
    /// ([`crate::domain::apps::sources::AppScope`]).
    ///
    /// Set by [`crate::shell::windowing::window::WindowView::aim`] when a resolved name is handed
    /// here, cleared by the way back. **Persisted like every other structural
    /// choice in this window**, so a reload keeps you where you were looking —
    /// and ⚠ that is the one durable thing a browse writes: *which publisher I
    /// am looking at*, in this window, in my own tree. It is **not** a holdings
    /// record and nothing reads it as one; taking an app is a second act
    /// (§2.5's adoption, unbuilt).
    ///
    /// ⚠ **Absent on a state written before browsing existed → `""`**, which
    /// decodes to [`AppScope::Estate`](crate::domain::apps::sources::AppScope::Estate)
    /// — the behaviour every such window already had.
    pub subject: String,
    /// ⭐ **Which publisher the person's own list is narrowed to** (`B-133`'s
    /// *by publisher*, as a chip in the one view rather than a mode) — a peer
    /// id, `""` for all of them. Only the person's own list draws the row;
    /// a browse is already one publisher.
    ///
    /// ⚠ **A filter, never a scope:** it narrows what the grid DRAWS from the
    /// estate and reads nothing else, so *by publisher* can no longer be the
    /// only way to see somebody's apps. A key no longer in the list draws all
    /// of it, as [`crate::domain::apps::category::effective`] does for a chip.
    pub publisher: String,
    /// ⭐ **How the list draws** (`B-257` U5): `""` = *Icons* (the minimal
    /// card, the default), `"list"` = the table. Per window and persisted, so
    /// a reload keeps it — the operator: *"just be an option and it would
    /// remember."* ⚠ Absent on an older state, or any other word → *Icons*.
    pub layout: String,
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
/// See [`crate::shell::views::programs::PROGRAMS_VIEW_TYPE`] (AP42).
pub const APP_VIEW_TYPE: &str = "app/state/games_view";

impl AppViewState {
    /// What one window event does to the view state. ⛔ Each arm SETS from
    /// the event and never inverts what is there: `B-178`'s rewrite runs it
    /// again on a state another writer changed meanwhile.
    fn apply_event(&mut self, event: &str, value: &str) {
        match event {
            // ⭐ **Picking an app to run LEAVES whatever view you were
            // in.** The panel check runs before the player in
            // `render_dom`, so a selection made from the detail view
            // would otherwise set `selected` and render the detail view
            // again — a primary button that visibly does nothing, which
            // is the operator-surface failure this repo keeps meeting.
            // ⚠ Only a NON-EMPTY selection leaves: the empty one is the
            // player's own way back to the grid, and it is already there.
            SELECT_EVENT => {
                self.selected = value.to_string();
                if !value.is_empty() {
                    self.panel.clear();
                    self.detail.clear();
                }
            }
            FILTER_EVENT => self.filter = value.to_string(),
            PUBLISHER_FILTER_EVENT => self.publisher = value.trim().to_string(),
            LAYOUT_EVENT => self.layout = if value.trim() == "list" { "list".into() } else { String::new() },
            DETAIL_TAG_EVENT => {
                self.filter = value.to_string();
                self.detail.clear();
                self.panel.clear();
            }
            // Digging into one app, and the way back out of it. ⛔ The
            // selection is deliberately NOT touched: a person who had
            // an app open, pressed Details on another card and came
            // back should land where they were.
            DETAIL_EVENT => {
                self.detail = value.trim().to_string();
                self.panel = if self.detail.is_empty() { String::new() } else { "detail".into() };
            }
            HELP_PANEL_EVENT => {
                self.panel = if value.is_empty() { String::new() } else { "help".into() };
                self.detail.clear();
            }
            SOURCES_PANEL_EVENT => {
                self.panel = if value.is_empty() { String::new() } else { "sources".into() };
                self.detail.clear();
            }
            // ⭐ **Leaving a publisher's catalog drops the selection
            // with it**, for `aim`'s reason: a selection names a
            // publisher, and the unqualified legacy form would resolve
            // against whoever sorts first in the list we are returning
            // to (R1).
            SUBJECT_EVENT => {
                self.subject = value.trim().to_string();
                self.selected.clear();
                // ⭐ A browse arrives at a GRID. Leaving the panel it
                // was pressed from is the whole point of the press —
                // the *where these come from* view offers Browse, and a
                // press that changed the subject under the panel would
                // look like it did nothing at all.
                self.panel.clear();
                self.detail.clear();
                // A chip that only existed in their catalog would show
                // an empty grid back home, which
                // `category::effective` already repairs — so the filter
                // is deliberately KEPT. One less thing a person loses
                // for looking at somebody else's apps.
            }
            SAVES_PANEL_EVENT => {
                self.panel = if value.is_empty() { String::new() } else { "saves".into() };
                // Leaving the panel forgets which row was expanded;
                // coming back to a half-open list you did not leave open
                // reads as the panel remembering the wrong thing.
                if self.panel.is_empty() {
                    self.focus.clear();
                }
            }
            _ => self.focus = value.to_string(),

        }
    }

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
                    Some("subject") => out.subject = v.as_text().unwrap_or("").to_string(),
                    Some("detail") => out.detail = v.as_text().unwrap_or("").to_string(),
                    // Absent on a state written before the chip → `""`, all.
                    Some("publisher") => out.publisher = v.as_text().unwrap_or("").to_string(),
                    // Absent on a state written before the List → `""`, *Icons*.
                    Some("layout") => out.layout = v.as_text().unwrap_or("").to_string(),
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
            (
                entity_ecf::Value::Text("subject".into()),
                entity_ecf::text(&self.subject),
            ),
            (
                entity_ecf::Value::Text("detail".into()),
                entity_ecf::text(&self.detail),
            ),
            (
                entity_ecf::Value::Text("publisher".into()),
                entity_ecf::text(&self.publisher),
            ),
            (
                entity_ecf::Value::Text("layout".into()),
                entity_ecf::text(&self.layout),
            ),
        ]));
        Entity::new(entity_type, data).unwrap()
    }
}

/// What a live-consumer fetch targets — **a mutable pointer, and only those.**
///
/// ⛔ A release, its signature and its payload are each named by a hash and are
/// deliberately NOT here: that is `crate::domain::apps::foreign`'s rule (increment 4a),
/// which `ForeignArtifact`'s closed enum exists to force. They are fetched by
/// [`AppWindow::ensure_release`] / [`AppWindow::ensure_payload`], which cannot
/// currency-check because there is nothing a hash could go stale against.
/// ⛔⛔ **NOT wasm-gated, and that is the `B-78` lesson in the cfg line.**
/// This enum's `key` is a pure string decision and it was behind
/// `cfg(target_arch = "wasm32")` — so `make test` could not reach the one
/// function whose correctness decided whether four publishers out of five got
/// fetched at all. A pure decision behind an arm cfg is a decision no native
/// gate covers, which is the charter's own rule (*every decision about what the
/// list is lives where `make test` reaches it*) applied to a cache key.
/// `ForeignArtifact` is native too, so nothing here needed the gate.
enum FetchWhat {
    Catalog,
    Bundle(String),
    /// §2.4's catalog — **the app convention's one and only mutable pointer**,
    /// one per publisher rather than one per set.
    ApplicationCatalog,
}

impl FetchWhat {
    /// De-dup key — **takes both axes and DERIVES the scope per kind**, so no
    /// call site can pass the wrong one.
    ///
    /// Each kind is one-of something different: the deployed catalog is one per
    /// `(publisher, set)`, a bundle one per `(publisher, set, id)`, and §2.4's
    /// catalog **one per publisher** regardless of set — so two sets resolving
    /// to the same publisher must share one key, or the one mutable pointer in
    /// the convention is fetched twice per open.
    ///
    /// ⛔⛔ **This signature is the fix, and the old one is why `B-78` happened.**
    /// It used to take a single opaque `scope: &str`, leaving each call site to
    /// decide what the request varied by — and there are **two** independent
    /// de-dup sets in this window:
    ///
    /// | set | what it is | was keyed by |
    /// |---|---|---|
    /// | `refreshed` | once per window-open | the SET |
    /// | `fetching` | in flight right now | the SET |
    ///
    /// `B-76` fanned the launcher out over N publishers and the first pass
    /// fixed `refreshed` and the deployed arms — and **missed `fetching`**,
    /// which `ensure_fetched` computed itself. So publisher 1's §2 catalog took
    /// the key `games:application-catalog` and publishers 2..N hit
    /// *"already in flight"* and returned: **one fetch where five were due, no
    /// error, no 404, no ledger entry, no note.** Measured in a browser as
    /// *zero cards over a four-publisher federation* while `list_origins`
    /// correctly returned all five.
    ///
    /// ⇒ **a de-dup key must be keyed on everything the request varies by, and
    /// the way to guarantee that is to make the key's own definition the only
    /// place that decides** — which is why `scope` is gone. `AP44`'s rule
    /// (*if the rule needs the word "every", the structure has to enforce it*)
    /// applied to a cache key.
    fn key(&self, publisher: &str, set: &str) -> String {
        let scope = match self {
            // One per publisher — the set is deliberately NOT in this key.
            FetchWhat::ApplicationCatalog => publisher.to_string(),
            FetchWhat::Catalog | FetchWhat::Bundle(_) => format!("{publisher}:{set}"),
        };
        match self {
            FetchWhat::Catalog => format!("{scope}:catalog"),
            FetchWhat::Bundle(id) => format!("{scope}:bundle:{id}"),
            FetchWhat::ApplicationCatalog => format!("{scope}:application-catalog"),
        }
    }

    /// The foreign artifact this is, for
    /// [`foreign_cache`](crate::domain::content_site::foreign_cache) — the single entry
    /// point that owns presence **and currency**. Both kinds are somebody
    /// else's bytes cached in our tree, which is why neither may be gated on
    /// "do I already have one".
    fn artifact(
        &self,
        apps_peer: &str,
        set: &str,
    ) -> crate::domain::content_site::foreign_cache::ForeignArtifact {
        use crate::domain::content_site::foreign_cache::ForeignArtifact;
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

/// The once-per-open and in-flight key of the registry walk, in the same two
/// sets every fetch here uses. One walk per window at a time.
#[cfg(target_arch = "wasm32")]
const WALK_KEY: &str = "registry-walk"; // i18n-ignore — a de-dup key

/// Where every set's apps come from — the **cross product** of
/// [`paths::APP_SETS`] and [`app_sources`], in set order then publisher order.
///
/// Separate from the read itself so [`crate::domain::apps::launcher`] stays free of
/// origin resolution and is gated natively: this half needs the origins
/// registry, that half needs nothing but the tree.
///
/// ⚠ **One row per (set, publisher) and the duplication is intended.**
/// `SetOrigin` is the *deployed* shape's unit — one catalog per set per
/// publisher — while §2.4 has one catalog per publisher regardless of set.
/// `read_launcher` and `refresh_catalogs` both collapse the publisher axis for
/// the §2 arm themselves (each documents how), so handing them the full product
/// is what lets one list cover both shapes without this function knowing which
/// shape anybody holds.
#[cfg(test)]
pub fn set_origins(peers: &Peers, me: &str) -> Vec<crate::domain::apps::launcher::SetOrigin> {
    scoped_set_origins(peers, me, &crate::domain::apps::sources::AppScope::Estate)
}

/// [`set_origins`] for an explicit scope — see [`scoped_app_sources`].
pub fn scoped_set_origins(
    peers: &Peers,
    me: &str,
    scope: &crate::domain::apps::sources::AppScope,
) -> Vec<crate::domain::apps::launcher::SetOrigin> {
    let sources = scoped_app_sources(peers, me, scope);
    paths::APP_SETS
        .iter()
        .flat_map(|set| {
            sources.iter().map(move |(apps_peer, origin)| crate::domain::apps::launcher::SetOrigin {
                set,
                apps_peer: apps_peer.clone(),
                origin: origin.clone(),
            })
        })
        .collect()
}

/// ⭐ **The list for a scope, with the apps the person ran** (`B-257` chunk 2,
/// [`crate::domain::apps::ran`]) — and the origins it was read from, which
/// `refresh_catalogs` keeps current. On the person's own list an app they ran
/// from a publisher they never added is listed **alone**: its publisher's
/// catalog is read, and only the ran apps are kept (`B-79`: looking is not
/// adopting). Browsing one publisher reads that catalog whole, as before.
pub fn scoped_launcher(
    peers: &Peers,
    me: &str,
    scope: &crate::domain::apps::sources::AppScope,
) -> (Vec<crate::domain::apps::launcher::SetOrigin>, crate::domain::apps::launcher::Launcher) {
    let mut origins = scoped_set_origins(peers, me, scope);
    let mut launcher = crate::domain::apps::launcher::read_launcher(&peers.folder_peer(me), &origins);
    if scope.is_browsing() {
        return (origins, launcher);
    }
    let ran = crate::domain::apps::ran::list(&peers.folder_peer(me));
    let mut extra: Vec<crate::domain::apps::launcher::SetOrigin> = Vec::new();
    for r in &ran {
        if origins.iter().chain(&extra).any(|o| o.apps_peer == r.publisher) {
            continue;
        }
        // A publisher the person never added nor looked up, found by the
        // registry walk: the walk knows where it is served.
        let origin = crate::domain::content_site::origins::get_origin(peers, me, &r.publisher).or_else(|| {
            pinned_registry_id()
                .and_then(|reg| crate::domain::apps::registry_walk::origin_of(&peers.folder_peer(me), &reg, &r.publisher))
        });
        for set in paths::APP_SETS {
            extra.push(crate::domain::apps::launcher::SetOrigin { set, apps_peer: r.publisher.clone(), origin: origin.clone() });
        }
    }
    if !extra.is_empty() {
        let more = crate::domain::apps::launcher::read_launcher(&peers.folder_peer(me), &extra);
        launcher.apps.extend(more.apps.into_iter().filter(|a| crate::domain::apps::ran::has(&ran, &a.publisher, &a.id)));
        launcher.notes.extend(more.notes);
        origins.extend(extra);
    }
    (origins, launcher)
}

/// Whether `{publisher, id}` is on the person's own list ONLY because they ran
/// it — the one case *Remove from My apps* is offered (`B-257`). An app whose
/// publisher is the person, the deployment's or one they added is listed by
/// its publisher, and taking out one app of a listed publisher is not built.
pub fn listed_only_as_ran(peers: &Peers, me: &str, publisher: &str, id: &str) -> bool {
    let estate = scoped_app_sources(peers, me, &crate::domain::apps::sources::AppScope::Estate);
    !estate.iter().any(|(p, _)| p == publisher)
        && crate::domain::apps::ran::has(&crate::domain::apps::ran::list(&peers.folder_peer(me)), publisher, id)
}

/// **The launcher's list, off whichever shape this profile holds** — the
/// deployed per-set catalog, §2.4's per-publisher one, or both mid-cutover
/// (`crate::domain::apps::launcher`, `B-62` increment 6b).
pub fn resolve_launcher(peers: &Peers, me: &str) -> crate::domain::apps::launcher::Launcher {
    let (_, mut launcher) = scoped_launcher(peers, me, &crate::domain::apps::sources::AppScope::Estate);
    // An installed app runs a held release (`B-257` I4) — here too, so *Open
    // with* and a link run the same bytes the Apps window does.
    crate::domain::apps::adoption::pin_taken(&mut launcher, &crate::domain::apps::adoption::list(&peers.folder_peer(me)), runs_listed(peers, me));
    launcher
}

/// ⭐ **May an installed app run the release listed now?** (`B-257` I4) Only
/// an update — a release whose `replaces` chain names the installed one, so a
/// stale or withheld catalog cannot roll an app back (§2.5) — and only once
/// it is wholly held, so offline the app runs what it holds.
fn runs_listed<'a>(peers: &'a Peers, me: &'a str) -> impl Fn(&crate::domain::apps::adoption::Adoption, &entity_hash::Hash) -> bool + 'a {
    move |a, listed| listed_held(listed) && update_of(peers, me, a, Some(*listed)).is_some()
}

/// The listed release when it is an UPDATE of `a` (§2.5's chain), else `None`.
fn update_of(
    peers: &Peers,
    me: &str,
    a: &crate::domain::apps::adoption::Adoption,
    listed: Option<entity_hash::Hash>,
) -> Option<entity_hash::Hash> {
    use crate::domain::apps::adoption::{held_replaces, standing, Standing};
    match standing(Some(a), listed, held_replaces(&peers.folder_peer(me), &a.publisher, &a.id)) {
        Standing::Update { listed } => Some(listed),
        _ => None,
    }
}

/// Is release `h` wholly held? The install pass's last census (`B-257` I4);
/// a native build holds nothing this way.
fn listed_held(h: &entity_hash::Hash) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        install::all_held(h)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = h;
        false
    }
}

/// ⭐ **Where an installed app stands** (`B-257` I4) — `update` (the listed
/// release when it is an update, [`update_of`]) when it is wholly held (that is
/// the one that runs), else the one installed.
/// `None` until a census of the relevant release has landed, so a card does
/// not flash *0%* before anything was counted.
#[cfg(target_arch = "wasm32")]
fn install_state(
    adopted: &crate::domain::apps::adoption::Adoption,
    update: Option<entity_hash::Hash>,
) -> Option<crate::domain::apps::install::State> {
    install_state_of(adopted, update).map(|(s, _)| s)
}

/// [`install_state`], and the release it describes — the one whose bytes the
/// details screen counts. A percent is [`install::progress_of`]'s: the census
/// with the payload's size and the member in flight, so a one-blob app moves
/// while it downloads (`B-257` 12-02 (d)).
#[cfg(target_arch = "wasm32")]
fn install_state_of(
    adopted: &crate::domain::apps::adoption::Adoption,
    update: Option<entity_hash::Hash>,
) -> Option<(crate::domain::apps::install::State, entity_hash::Hash)> {
    use crate::domain::apps::install::{state, State};
    let shown = |r: &entity_hash::Hash| install::progress_of(r).map_or(0, |p| p.percent);
    if let Some(l) = update {
        if install::all_held(&l) {
            return Some((State::Installed, l));
        }
        if install::holding(&l) && !install::all_held(&adopted.release) {
            return Some((State::Downloading { percent: shown(&l) }, l));
        }
    }
    let r = adopted.release;
    let census = install::census_of(&r);
    if census.is_none() && !install::holding(&r) {
        return None;
    }
    let s = match state(true, census.as_ref(), install::holding(&r), false) {
        State::Downloading { .. } => State::Downloading { percent: shown(&r) },
        State::Incomplete { .. } => State::Incomplete { percent: shown(&r) },
        other => other,
    };
    Some((s, r))
}

/// **How a publisher is named in the browse heading** — the origin we fetch
/// them from, or R15's fingerprint when there is none
/// ([`crate::domain::apps::sources::publisher_line`]).
///
/// ⚠ **Never `publisher_name`.** §2.4 carries one and R15 makes it a *claim*;
/// heading a window with it would put a stranger's self-description in the
/// window title, where a person reads it as the product's own word.
/// ⭐ **Told apart from the other publishers this profile knows of**
/// ([`crate::domain::apps::sources::heading_among`]): one host serving several
/// publishers is what `--register-origin=PEER@ORIGIN` makes ordinary, and a
/// heading that is only the host then names all of them. ⚠ The population is
/// the registry, not the grid — a person who arrives here from *where these
/// come from* must read the same string they pressed.
pub fn publisher_label(peers: &Peers, me: &str, publisher: &str) -> String {
    let rows = crate::domain::content_site::origins::list_origins_marked(peers, me);
    let population: Vec<(String, Option<String>)> =
        rows.into_iter().map(|(peer, origin, _)| (peer, Some(origin))).collect();
    let origin = crate::domain::content_site::origins::get_origin(peers, me, publisher);
    crate::domain::apps::sources::heading_among(publisher, origin.as_deref(), &population)
}

/// The grid's input: one card per app, display copies only
/// ([`crate::shell::dom::games::GridCard`] has why it is not an `AppEntry`).
///
/// `mine` is the person's own list as `(publisher, id)` pairs when the grid is
/// NOT that list — each card is marked *In My apps* or *Available* off it
/// (`B-257` U4) — and `None` on the list itself, where every card would say the
/// same thing.
#[cfg(target_arch = "wasm32")]
fn grid_cards(
    launcher: &crate::domain::apps::launcher::Launcher,
    mine: Option<&std::collections::BTreeSet<(String, String)>>,
    install_of: impl Fn(&crate::domain::apps::launcher::LauncherApp) -> Option<crate::domain::apps::install::State>,
) -> Vec<crate::shell::dom::games::GridCard> {
    launcher
        .apps
        .iter()
        .map(|a| crate::shell::dom::games::GridCard {
            set: a.set,
            id: a.id.clone(),
            publisher: a.publisher.clone(),
            name: a.name.clone(),
            description: a.description.clone(),
            glyph: a.glyph.clone(),
            icon: a.icon.clone(),
            category: a.category.clone(),
            tags: a.tags.clone(),
            install: install_of(a),
            mark: mine.map(|m| {
                if m.contains(&(a.publisher.clone(), a.id.clone())) {
                    crate::shell::dom::games::CardMark::InMyApps
                } else {
                    crate::shell::dom::games::CardMark::Available
                }
            }),
        })
        .collect()
}

/// The person's own list as `(publisher, id)` pairs — what [`grid_cards`]
/// marks a browse or the registry scope against. Read off the SAME
/// [`scoped_launcher`] the *My apps* tab draws, so a card marked *In My apps*
/// is a card that tab shows (`AP83`).
#[cfg(target_arch = "wasm32")]
fn own_list_keys(peers: &Peers, me: &str) -> std::collections::BTreeSet<(String, String)> {
    scoped_launcher(peers, me, &crate::domain::apps::sources::AppScope::Estate)
        .1
        .apps
        .into_iter()
        .map(|a| (a.publisher, a.id))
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
    /// mounted, because a rebuild replaced the player's `<iframe>` and restarted
    /// the running app at its start screen. ⭐ Since `B-270` option C a redraw in
    /// place keeps the player, so the gate now spares renders with nothing to
    /// show — and still guards the teardown path (`?morph=0`), which does not.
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
    /// views is up. See [`crate::adapters::entity::window_watch::RebuildGate`].
    player_gate: crate::adapters::entity::window_watch::RebuildGate,
    /// The host `message` listener for the current frame, owned for its
    /// lifetime; removed on rebuild / window drop so listeners don't stack.
    #[cfg(target_arch = "wasm32")]
    listener: std::cell::RefCell<Option<crate::shell::dom::games::HostListener>>,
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
    /// Release and payload fetches that gave up this window-open (`B-238`).
    /// A picked app whose bytes cannot come is an ANSWER — *Opening…* for good
    /// would be a wait nobody ends. Cleared, with the matching `refreshed`
    /// keys, by the next pick, which is how a person retries.
    #[cfg(target_arch = "wasm32")]
    gave_up: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// Publishers whose §2.4 catalog this window asked for and the origin
    /// answered **absent**. Only these are asked for the 0.10.0 per-set
    /// catalogs (`B-130` item 3): asking every publisher for both shapes on the
    /// first open cost two 404s per publisher on the new format, and each 404
    /// reached the health check as a withheld catalog.
    #[cfg(target_arch = "wasm32")]
    no_app_catalog: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// Catalog checks this window-open made whose first answer is in — or
    /// whose wait ran out ([`OPEN_WAIT_MS`]). Until then an app being OPENED
    /// waits (`awaiting_newest`, `B-270` option C): a running app is never
    /// swapped for an update, so what is opened must already be the newest.
    #[cfg(target_arch = "wasm32")]
    settled: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// The selected app's payload closure, read ahead of the render when its
    /// chunks are held but kept on disk (B-153 P2c). Held while the app is the
    /// selection; swept on the first render that does not ask for it.
    #[cfg(target_arch = "wasm32")]
    warm: crate::adapters::entity::writer_handle::WarmClosures,
    /// The retry generation this window has already acted on.
    ///
    /// `refreshed` above makes a failed set unrecoverable for the life of the
    /// window — the guard cannot tell "already fetched" from "already failed",
    /// so incident B's only escape was to close and re-open. System Overview's
    /// health section can now ask for a retry
    /// ([`Remedy::RetryFailedRefreshes`](crate::shell::doctor::Remedy)); it bumps a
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
    _retry_holder: crate::adapters::runtime::refresh_ledger::RetryHolder,
    /// The name of the app mounted in this window, set when the player mounts
    /// and cleared on any other view — what [`WindowView::running_app`] reports.
    running: std::cell::RefCell<Option<String>>,
    /// `{set}/{id}` of the same app — [`WindowView::running_app_key`].
    running_key: std::cell::RefCell<Option<String>>,
    /// ⭐ `B-146` §6 — what the search box holds. Session-only
    /// ([`SEARCH_EVENT`]).
    search: std::cell::RefCell<String>,
    /// ⭐ `B-146` §5 — the `maturity:debug` apps are listed. Off by default.
    show_debug: std::cell::Cell<bool>,
    /// The app just opened or left, ahead of the view-state record ([`PressedSelection`]).
    pressed: PressedSelection,
}

impl AppWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            window_id,
            peer_id,
            watch: WindowWatch::new(),
            saves_ui: std::rc::Rc::new(std::cell::RefCell::new(SavesUi::default())),
            player_gate: crate::adapters::entity::window_watch::RebuildGate::open(),
            #[cfg(target_arch = "wasm32")]
            listener: std::cell::RefCell::new(None),
            #[cfg(target_arch = "wasm32")]
            fetching: std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
            #[cfg(target_arch = "wasm32")]
            refreshed: std::cell::RefCell::new(std::collections::HashSet::new()),
            #[cfg(target_arch = "wasm32")]
            gave_up: std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
            #[cfg(target_arch = "wasm32")]
            no_app_catalog: std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
            #[cfg(target_arch = "wasm32")]
            settled: std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
            #[cfg(target_arch = "wasm32")]
            warm: crate::adapters::entity::writer_handle::WarmClosures::new(),
            // Start at the CURRENT generation, not zero: a window opened after
            // a retry was requested has already re-fetched from scratch, and
            // arming it again would fire a second round of fetches for nothing.
            #[cfg(target_arch = "wasm32")]
            retry_seen: std::cell::Cell::new(crate::adapters::runtime::refresh_ledger::retry_generation()),
            _retry_holder: crate::adapters::runtime::refresh_ledger::RetryHolder::new(),
            running: std::cell::RefCell::new(None),
            running_key: std::cell::RefCell::new(None),
            search: std::cell::RefCell::new(String::new()),
            show_debug: std::cell::Cell::new(false),
            pressed: PressedSelection::default(),
        }
    }

    /// This window's view-state path.
    /// The app an aim at `target` runs, if it names one.
    ///
    /// ⭐ `releases/{id}/{hex}` names ONE app — run it (Files' *Open with*,
    /// HOST-FILES §8). `{id}@{publisher}` is a selection `Launcher::find`
    /// reads; the publisher is the address's, never a guess — and a bare
    /// `{id}` for my list, which `find` resolves against what the list holds.
    fn selection_for(&self, target: &crate::base::entity_ref::EntityRef, payload: &str) -> Option<String> {
        let mine = target.peer() == self.peer_id;
        let id = payload.strip_prefix("releases/").and_then(|r| r.split('/').next()).filter(|id| crate::domain::apps::release::is_app_id(id))?;
        Some(if mine { id.to_string() } else { format!("{id}@{}", target.peer()) })
    }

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
        let connected = crate::adapters::connectivity::connections::read_connections(peers);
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

    /// The saves status line, where a save's outcome lands once it is on disk.
    fn saves_notice(&self) -> SavesNotice {
        SavesNotice {
            ui: self.saves_ui.clone(),
            dirty: self.watch.flag(),
        }
    }

    /// Snapshot the live save under a fresh timestamp (`saves::backup_live`).
    fn backup_save(&self, peers: &Peers, key: &str) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        use crate::domain::apps::saves::BackupOutcome;
        let app = self.app_display_name(peers, key);
        let say_copied = self.copied_then_saved(peers, crate::i18n::t("saves.backed_up", &[("app", &app)]), &app);
        // Unchanged is said rather than silently doing nothing, which reads as a
        // dead button.
        let msg = match crate::domain::apps::saves::backup_live(peers, &writer, &self.peer_id, key, now_ms(), say_copied) {
            // Said by the copy, once it exists and is on disk.
            BackupOutcome::BackedUp => return,
            BackupOutcome::Unchanged => "saves.unchanged",
            BackupOutcome::NoSave => "saves.err_no_save",
        };
        self.say(crate::i18n::t(msg, &[("app", &app)]));
    }

    /// Copy a snapshot back over the live save (`saves::restore_backup`).
    fn restore_save(&self, peers: &Peers, key: &str, stamp: u64) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        // The backup list is rendered from the tree it lives in, so a missing
        // backup is reachable only if it went away between paint and click — the
        // same sentence as a missing save.
        let app = self.app_display_name(peers, key);
        let say_copied = self.copied_then_saved(peers, crate::i18n::t("saves.restored", &[("app", &app)]), &app);
        if !crate::domain::apps::saves::restore_backup(peers, &writer, &self.peer_id, key, stamp, say_copied) {
            self.say(crate::i18n::t("saves.err_no_save", &[("app", &app)]));
        }
    }

    /// What a spawned copy calls when it is done: `saved` once the copy is on
    /// disk (`DESIGN-2026-11-16-b` §1b), *no save* if there was nothing, and
    /// *could not be read* if there was and it could not.
    fn copied_then_saved(
        &self,
        peers: &Peers,
        saved: String,
        app: &str,
    ) -> impl FnOnce(crate::adapters::entity::writer_handle::Copied) + 'static {
        let written = peers.written_so_far(&self.peer_id);
        let slot = self.saves_notice();
        let app = app.to_string();
        move |copied| match copied {
            crate::adapters::entity::writer_handle::Copied::Done(_) => crate::shell::monitor::save_ack::acknowledge(written.again(), saved, slot),
            crate::adapters::entity::writer_handle::Copied::Nothing => crate::shell::monitor::save_ack::NoticeSlot::show(
                &slot,
                crate::i18n::t("saves.err_no_save", &[("app", &app)]),
                true,
            ),
            crate::adapters::entity::writer_handle::Copied::Unreadable => crate::shell::monitor::save_ack::NoticeSlot::show(
                &slot,
                crate::i18n::t("saves.err_unreadable", &[("app", &app)]),
                true,
            ),
        }
    }

    /// What an import calls once it is settled: its sentence, once on disk —
    /// or, when `said` answers `(text, true)`, a refusal that wrote nothing,
    /// shown as an error now rather than waited on.
    fn imported_then_saved<O>(
        &self,
        peers: &Peers,
        said: impl FnOnce(O) -> (String, bool) + 'static,
    ) -> impl FnOnce(O) + 'static {
        let written = peers.written_so_far(&self.peer_id);
        let slot = self.saves_notice();
        move |outcome| match said(outcome) {
            (text, true) => crate::shell::monitor::save_ack::NoticeSlot::show(&slot, text, true),
            (text, false) => crate::shell::monitor::save_ack::acknowledge(written.again(), text, slot),
        }
    }

    /// Forget a snapshot, and reclaim its bytes if nothing else binds them.
    fn drop_backup(&self, peers: &Peers, key: &str, stamp: u64) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        let mark = peers.written_so_far(&self.peer_id);
        crate::domain::apps::saves::drop_backup(peers, &writer, &self.peer_id, key, stamp);
        crate::shell::monitor::save_ack::acknowledge(
            mark.again(),
            crate::i18n::t("saves.backup_dropped", &[]),
            self.saves_notice(),
        );
    }

    /// The display name the catalogs give an app, else its id. Advisory — it
    /// rides along in a bundle so the far end can show a word rather than a
    /// slug, and is never what the far end files by.
    fn app_display_name(&self, peers: &Peers, key: &str) -> String {
        state_key_name(peers, &self.peer_id, key)
    }

    /// Hand a save or a backup to this device as a `.entitysave` file.
    fn download_save(&self, peers: &Peers, value: &str) {
        let (key, stamp) = match parse_backup_ref(value) {
            Some((key, stamp)) => (key.to_string(), Some(stamp)),
            None => (value.to_string(), None),
        };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        let name = self.app_display_name(peers, &key);
        let me = self.peer_id.clone();
        let value = value.to_string();
        let ui = self.saves_ui.clone();
        let dirty = self.watch.flag();
        // Read with an await (`saves::bundle_at`): a large save is on disk.
        crate::adapters::entity::writer_handle::run_local(async move {
            let said = match crate::domain::apps::saves::bundle_at(&writer, &me, &key, stamp, &name, now_ms()).await {
                Ok(Some(bundle)) => {
                    let file = bundle.file_name();
                    #[cfg(target_arch = "wasm32")]
                    let result = crate::adapters::entity::ops::download::save_bytes(&file, &bundle.to_bytes());
                    #[cfg(not(target_arch = "wasm32"))]
                    let result: Result<(), String> = Ok(());
                    match result {
                        Ok(()) => crate::i18n::t("files.downloaded", &[("name", &file)]),
                        Err(why) => crate::i18n::t("filetransfer.save_failed", &[("name", &file), ("why", &why)]),
                    }
                }
                Ok(None) => crate::i18n::t("saves.err_no_save", &[("app", &value)]),
                Err(_) => crate::i18n::t("saves.err_unreadable", &[("app", &value)]),
            };
            ui.borrow_mut().status = said;
            dirty.mark();
        });
    }

    /// Import the save file the picker read (`saves::import_file`, which backs
    /// up what it replaces).
    fn import_picked(&self, peers: &Peers) {
        let Some((name, bytes)) = self.saves_ui.borrow_mut().picked.take() else { return };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let me = self.peer_id.clone();
        let outcome = crate::domain::apps::saves::import_file(
            peers,
            &writer,
            &self.peer_id,
            &name,
            &bytes,
            |id| publishers_of_id(peers, &me, id),
            now_ms(),
            self.imported_then_saved(peers, |o: crate::domain::apps::saves::FileImport| (o.message(), o.is_error())),
        );
        if outcome.is_error() {
            self.say(outcome.message());
        }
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
        // `value` is the save's R12 state key (`S-1`).
        let key = value;
        if key.is_empty() {
            return;
        }
        let target = self.saves_target(peers);
        if target.is_empty() {
            self.say(crate::i18n::t("saves.err_no_peer", &[]));
            return;
        }
        let live = crate::app_paths::app_save_path(crate::app_paths::APP_ID, &self.peer_id, key);
        if !peers.has_entity(&self.peer_id, &live) {
            self.say(crate::i18n::t("saves.err_no_save", &[("app", key)]));
            return;
        }
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            return;
        };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return;
        };
        let app_name = self.app_display_name(peers, key);
        let me = self.peer_id.clone();
        let key = key.to_string();
        // The other end has to be able to REACH us to pull this, and a browser
        // peer has no listener — being reachable is something it does, not
        // something it is (`reach_keeper`). Registering the intent here is what
        // makes an offer to a peer we merely remember actually collectable.
        crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &target);
        crate::adapters::connectivity::reach_window::arm(&target); // a button press: two minutes (B-272)

        let ui = self.saves_ui.clone();
        let dirty = self.watch.flag();
        ui.borrow_mut().busy = true;
        dirty.mark();
        wasm_bindgen_futures::spawn_local(async move {
            // Read with an await (`saves::bundle_at`): a large save is on disk,
            // and a synchronous read of it said "no save" (`B-153`).
            let said = match crate::domain::apps::saves::bundle_at(&writer, &me, &key, None, &app_name, now_ms()).await {
                Ok(None) => crate::i18n::t("saves.err_no_save", &[("app", &key)]),
                Err(_) => crate::i18n::t("saves.err_unreadable", &[("app", &key)]),
                Ok(Some(bundle)) => {
                    let name = bundle.file_name();
                    match crate::domain::files::file_offer::offer_file(&dispatch, &name, &bundle.to_bytes()).await {
                        Ok(_) => crate::i18n::t("saves.offered", &[("app", &bundle.app_name)]),
                        Err(e) => crate::i18n::t("saves.err_offer", &[("why", &e)]),
                    }
                }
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
        crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &target);
        crate::adapters::connectivity::reach_window::arm(&target); // a button press: two minutes (B-272)
        let renew = peers.renew_peer(&self.peer_id, &target);
        let ui = self.saves_ui.clone();
        let dirty = self.watch.flag();
        ui.borrow_mut().busy = true;
        dirty.mark();
        wasm_bindgen_futures::spawn_local(async move {
            let mut found = Vec::new();
            // Renew once on a refusal: an offer made after we connected is
            // under a grant our connection predates (`B-104`, as File Transfer).
            let said = match crate::domain::files::file_offer::list_offers_renewing(&dispatch, &target, renew).await {
                Ok(offers) => {
                    for offer in offers
                        .iter()
                        .filter(|o| o.name.ends_with(crate::domain::apps::saves::BUNDLE_SUFFIX))
                    {
                        // The pull is keyed by the blob hash the manifest names;
                        // `id()` is that hash's hex, which is what the DOM
                        // carries and what `import_save` looks a bundle up by.
                        if let Ok(raw) =
                            crate::domain::files::file_offer::pull_offer(&dispatch, &target, &offer.blob).await
                        {
                            if let Some(b) = crate::domain::apps::saves::SaveBundle::from_bytes(&raw) {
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
        let held = if bundle.key.is_empty() { publishers_of_id(peers, &self.peer_id, &bundle.id) } else { Vec::new() };
        let app = bundle.app_name.clone();
        let said = move |o: crate::domain::apps::saves::ImportOutcome| {
            let msg = match o {
                crate::domain::apps::saves::ImportOutcome::ImportedReplacing => "saves.imported_replacing",
                crate::domain::apps::saves::ImportOutcome::Imported => "saves.imported",
                crate::domain::apps::saves::ImportOutcome::Unattributed => "saves.import_unattributed",
                crate::domain::apps::saves::ImportOutcome::NotImportedUnreadable => "saves.import_kept_unreadable",
                crate::domain::apps::saves::ImportOutcome::NotImportedChanged => "saves.import_changed_meanwhile",
            };
            crate::i18n::t(msg, &[("app", &app)])
        };
        let on_disk = self.imported_then_saved(peers, {
            let said = said.clone();
            move |o: crate::domain::apps::saves::ImportOutcome| {
                let refused = o.refused();
                (said(o), refused)
            }
        });
        let outcome = crate::domain::apps::saves::import_bundle(peers, &writer, &self.peer_id, &bundle, &held, now_ms(), on_disk);
        if outcome == crate::domain::apps::saves::ImportOutcome::Unattributed {
            self.say(said(outcome));
        }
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
        ctx: &crate::shell::dom::DomCtx,
        view: &AppViewState,
        launcher: &crate::domain::apps::launcher::Launcher,
        back_label: &str,
    ) {
        let name_of = |row: &crate::domain::apps::saves::SaveRow| -> String {
            launcher
                .apps
                .iter()
                .find(|a| a.state_key() == row.key)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| row.id().to_string())
        };

        let saves: Vec<_> = crate::domain::apps::saves::list_all_saves(peers, &self.peer_id)
            .into_iter()
            .map(|row| {
                let name = name_of(&row);
                let backups = crate::domain::apps::saves::list_backups(peers, &self.peer_id, &row.key).len();
                (row, name, backups)
            })
            .collect();

        // `focus` is the expanded row's state key (`S-1`); a value persisted
        // before it (`set/id`) names no save and lists nothing.
        let backups = if view.focus.is_empty() || view.focus.contains('/') {
            Vec::new()
        } else {
            crate::domain::apps::saves::list_backups(peers, &self.peer_id, &view.focus)
        };

        let target = self.saves_target(peers);
        let peer_options: Vec<(String, String)> = crate::adapters::connectivity::connections::read_connections(peers)
            .iter()
            .map(|p| {
                (
                    p.remote_pid.clone(),
                    crate::shell::views::display_name(peers, &p.remote_pid),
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
                    if b.key.is_empty() { b.id.clone() } else { b.key.clone() },
                    b.id.clone(),
                )
            })
            .collect();

        crate::shell::dom::app_saves::render(
            container,
            ctx,
            &crate::shell::dom::app_saves::SavesView {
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

    /// **Every publisher this profile has anything to say about, with what we
    /// hold from each** — the input to *where your apps come from*
    /// (`B-77`(3)).
    ///
    /// ⭐ **The widest read in this window, and the only one that is.** The
    /// grid reads a *scope* (the estate, or one browsed publisher); this reads
    /// the estate **plus** the addresses a person resolved themselves **plus**
    /// our own tree, because the question is *where do these come from* and an
    /// answer that silently omitted the rows `B-79` took out of the grid would
    /// be the same omission one surface over — a person who added an address
    /// and cannot find it anywhere has no way to know it is there.
    ///
    /// ⛔ **Nothing is fetched.** `refresh_catalogs` is driven by the grid's
    /// scope and is not called here: this counts what is already in the tree,
    /// which is what *held* means.
    ///
    /// ⚠ **Not `cfg`-gated, and that is deliberate** (`AP79`): it is a pure
    /// read plus a count, so `make test` can reach it on the native target.
    /// Only its one call site is wasm.
    fn source_rows(&self, peers: &Peers) -> Vec<crate::domain::apps::sources::SourceRow> {
        let rows = crate::domain::content_site::origins::list_origins_marked(peers, &self.peer_id);

        // One `SetOrigin` per (set, publisher) over EVERY publisher we know of
        // — the same cross product `scoped_set_origins` builds, with a wider
        // publisher list. `read_launcher` collapses the publisher axis for the
        // §2 arm itself.
        let added = crate::domain::apps::added::set(&peers.folder_peer(&self.peer_id));
        let mut publishers: Vec<(String, Option<String>)> = vec![(self.peer_id.clone(), None)];
        for (peer, origin, _) in &rows {
            if !publishers.iter().any(|(p, _)| p == peer) {
                publishers.push((peer.clone(), Some(origin.clone())));
            }
        }
        // Added with no address: what is held still counts (`B-133`).
        for peer in &added {
            if !publishers.iter().any(|(p, _)| p == peer) {
                publishers.push((peer.clone(), None));
            }
        }
        let origins: Vec<crate::domain::apps::launcher::SetOrigin> = paths::APP_SETS
            .iter()
            .flat_map(|set| {
                publishers.iter().map(move |(apps_peer, origin)| {
                    crate::domain::apps::launcher::SetOrigin {
                        set,
                        apps_peer: apps_peer.clone(),
                        origin: origin.clone(),
                    }
                })
            })
            .collect();

        let launcher = crate::domain::apps::launcher::read_launcher(&peers.folder_peer(&self.peer_id), &origins);
        let mut held: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for app in &launcher.apps {
            *held.entry(app.publisher.clone()).or_default() += 1;
        }
        let mut out = crate::domain::apps::sources::source_rows_added(&rows, &self.peer_id, &held, &added);
        // `B-257`: an app the person opened from a publisher whose catalog is
        // not on their list — counted where it is held, so a ran record whose
        // catalog is gone counts nothing (the grid cannot show it either).
        let ran = crate::domain::apps::ran::list(&peers.folder_peer(&self.peer_id));
        for row in out.iter_mut() {
            use crate::domain::apps::sources::AppRoute;
            if matches!(row.route, AppRoute::Mine | AppRoute::Deployment | AppRoute::Added) {
                continue;
            }
            row.ran = launcher
                .apps
                .iter()
                .filter(|a| a.publisher == row.publisher && crate::domain::apps::ran::has(&ran, &a.publisher, &a.id))
                .map(|a| (&a.publisher, &a.id))
                .collect::<std::collections::BTreeSet<_>>()
                .len();
        }
        out
    }

    /// **One app's detail view** (`B-77`(2)) — resolve the release it pins, then
    /// hand the pure composer ([`crate::domain::apps::detail`]) everything it needs.
    ///
    /// ⭐ **A §2 app whose release is not held kicks the fetch for it**, and
    /// that is the one write this view causes: the publisher's own declaration,
    /// by hash, through `foreign_cache` like everything else, under
    /// `ensure_release`'s once-per-open guard. Without it, pressing *Details*
    /// on a freshly-browsed catalog would answer *not here yet* in five rows
    /// forever — the catalog is what a browse fetches, and the declarations
    /// live one hop down (§2.4 carries display copies and a hash, R3).
    ///
    /// ⛔ **The PAYLOAD is not fetched** — that is megabytes of app code for a
    /// view that only reads facts, and `release_runnable` already fetches it at
    /// the moment somebody actually opens the app.
    #[cfg(target_arch = "wasm32")]
    fn render_detail(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
        app: &crate::domain::apps::launcher::LauncherApp,
        back_label: &str,
        scope: &crate::domain::apps::sources::AppScope,
        // What the catalog lists now, when the app is installed and `app.pin`
        // is therefore the release that runs (`pin_taken`).
        listed_now: Option<entity_hash::Hash>,
    ) {
        let release = match &app.pin {
            crate::domain::apps::launcher::AppPin::Release(hash) => {
                let entry = crate::domain::apps::catalog::CatalogEntry {
                    id: app.id.clone(),
                    release: *hash,
                    name: None,
                    glyph: None,
                    category: None,
                    description: None,
                    tags: Vec::new(),
                };
                match crate::domain::apps::view::read_app(&peers.folder_peer(&self.peer_id), &app.publisher, &entry) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        // Both arms are *the facts are not readable*: missing
                        // bytes (fetch them) or a release that is not the one
                        // the entry asked for (R2/R1 — nothing to fetch, and
                        // the row says *not here yet* rather than inventing a
                        // reason this view cannot act on).
                        if matches!(e, crate::domain::apps::view::ViewError::ReleaseMissing(_)) {
                            self.ensure_release(peers, app, *hash);
                        } else {
                            tracing::warn!(
                                publisher = %app.publisher, app = %app.id, why = %e,
                                "apps: detail view could not read the release"
                            );
                        }
                        None
                    }
                }
            }
            crate::domain::apps::launcher::AppPin::Deployed(..) => None,
        };

        let rows = crate::domain::content_site::origins::list_origins_marked(peers, &self.peer_id);
        let detail_route = crate::domain::apps::sources::route_for_added(
            &rows,
            &self.peer_id,
            &app.publisher,
            &crate::domain::apps::added::set(&peers.folder_peer(&self.peer_id)),
        );
        let detail = crate::domain::apps::detail::detail_of(&crate::domain::apps::detail::DetailInput {
            app,
            me: &self.peer_id,
            route: detail_route,
            release: release.as_ref(),
        });

        crate::shell::dom::app_detail::render(
            container,
            ctx,
            &crate::shell::dom::app_detail::DetailView {
                detail: &detail,
                back_label,
                browsing: scope.is_browsing(),
                remove_from_list: !scope.is_browsing()
                    && listed_only_as_ran(peers, &self.peer_id, &app.publisher, &app.id),
                // The Saves panel is this profile's own state — the same rule
                // the grid's `saves_entry` follows.
                offer_saves: !scope.is_browsing(),
                // The short `app:<id>` only when the SITE carries the publisher:
                // that bare form resolves against the visitor's list, so an app
                // the person added, or their own, must be named or the link they
                // share opens nothing for anybody else.
                link: web_sys::window()
                    .and_then(|w| {
                        let l = w.location();
                        Some(format!("{}{}", l.origin().ok()?, l.pathname().ok()?))
                    })
                    .map(|base| crate::domain::open_link::app_link(&base, &app.id, &app.publisher, detail_route.shared_by_the_site())),
                // ⭐ `B-257` U6: the words and the state, under the name — the
                // same derivations the card and the List draw from (`AP83`).
                tags: crate::domain::apps::facets::shown_tags(&app.tags, app.category.as_deref())
                    .into_iter()
                    .map(|w| (w.to_string(), crate::domain::apps::category::key_of_word(w)))
                    .collect(),
                mark: (*scope != crate::domain::apps::sources::AppScope::Estate).then(|| {
                    if own_list_keys(peers, &self.peer_id).contains(&(app.publisher.clone(), app.id.clone())) {
                        crate::shell::dom::games::CardMark::InMyApps
                    } else {
                        crate::shell::dom::games::CardMark::Available
                    }
                }),
                maturity: crate::domain::apps::facets::maturity(&app.tags),
                install: self.install_view(peers, app, release.as_ref(), listed_now),
            },
        );
    }

    /// ⭐ **The details screen's install section** (`B-257` I4, Amendment 4):
    /// where the app stands, and what pressing does. `None` for an app with no
    /// release to install (the deployed catalog shape). Kicks the signature
    /// fetch a foreign release needs before it may be adopted (R13).
    #[cfg(target_arch = "wasm32")]
    fn install_view(
        &self,
        peers: &Peers,
        app: &crate::domain::apps::launcher::LauncherApp,
        shown: Option<&crate::domain::apps::view::ReleaseView>,
        listed_now: Option<entity_hash::Hash>,
    ) -> Option<crate::shell::dom::app_detail::InstallView> {
        use crate::domain::apps::install::{self as decide, State};
        use crate::i18n::t;
        let shown = shown?;
        let adopted = crate::domain::apps::adoption::get(&peers.folder_peer(&self.peer_id), &app.publisher, &app.id);
        // ⭐ **The size is the payload's and the datasets', or it is not said**
        // (`B-257` 12-02 (f)). `declared_bytes` counts datasets only, so an app
        // with none read *About 0 B*, and the true size appeared after Install.
        // The payload's comes from its blob entity ([`install::weigh`]: one
        // small fetch, no chunk); until it lands, nothing is said.
        let plan = decide::plan(&shown.release, |_| None);
        let size = match (install::payload_bytes(&shown.hash), plan.declared_bytes) {
            (Some(p), Some(d)) => Some(p + d),
            _ => None,
        };
        if install::payload_bytes(&shown.hash).is_none() {
            if let Some(writer) = peers.writer_handle_for(&self.peer_id) {
                install::weigh(writer, app.origin.clone(), shown.release.payload, shown.hash, self.window_id, self.watch.flag());
            }
        }
        let size_text = size.map(crate::base::bytes::human_bytes);
        // The line reads the whole when it is known — a 500 MB payload with no
        // datasets weighed 0 against it, and installed without *Install anyway*.
        let over_line = size.map_or_else(|| plan.over_line(decide::DEFAULT_SIZE_LINE), |b| b > decide::DEFAULT_SIZE_LINE);
        let (state, described) = match &adopted {
            Some(a) => match install_state_of(a, update_of(peers, &self.peer_id, a, listed_now)) {
                Some((s, r)) => (s, Some(r)),
                None => (State::Incomplete { percent: 0 }, Some(a.release)),
            },
            None => (decide::state(false, None, false, over_line), None),
        };
        // ⭐ The bytes behind the percent (`B-257` 12-02 (d): *"more details to
        // the installation"*) — *3.1 MB of 7.4 MB* while it comes, the size kept
        // once it is here. Nothing when no size is known: a percent alone then.
        let progress = described.and_then(|r| install::progress_of(&r)).filter(|p| p.bytes > 0);
        let bytes_line = progress.and_then(|p| match state {
            State::Downloading { .. } | State::Incomplete { .. } => Some(t(
                "apps.install_state.bytes_of",
                &[
                    ("done", &crate::base::bytes::human_bytes(p.held_bytes)),
                    ("total", &crate::base::bytes::human_bytes(p.bytes)),
                ],
            )),
            State::Installed => Some(t("apps.install_state.held_size", &[("size", &crate::base::bytes::human_bytes(p.bytes))])),
            _ => None,
        });
        let offline = decide::offline_capable(&shown.release);
        let pct = |p: u8| p.to_string();
        let sentence = match state {
            State::NotInstalled => t("apps.install_state.not_installed", &[]),
            State::NetworkApp => t("apps.install_state.network_app", &[("size", size_text.as_deref().unwrap_or("?"))]),
            State::Downloading { percent } => t("apps.install_state.downloading", &[("percent", &pct(percent))]),
            State::Incomplete { percent } => t("apps.install_state.incomplete", &[("percent", &pct(percent))]),
            State::Installed if offline => t("apps.install_state.installed_offline", &[]),
            State::Installed => t("apps.install_state.installed_network", &[]),
        };
        // The press, and R13 on the release it would adopt — the one shown when
        // not installed, else the one listed now.
        let press_key = match state {
            State::NotInstalled => Some("apps.install"),
            State::NetworkApp => Some("apps.install_anyway"),
            State::Incomplete { .. } => Some("apps.install_finish"),
            State::Downloading { .. } | State::Installed => None,
        };
        let (press, blocked) = match press_key {
            None => (None, None),
            Some(key) => match &shown.disposition {
                d if d.may_adopt() => (Some(t(key, &[])), None),
                crate::domain::apps::foreign::ExchangeDisposition::ListableOnly(
                    crate::domain::feed::feed_read::Unattributed::NoSignature,
                ) if app.origin.is_some() => {
                    self.ensure_signature(peers, app, shown.hash);
                    (None, Some(t("apps.install_state.checking_sig", &[])))
                }
                _ => (None, Some(t("apps.install_state.unsigned", &[]))),
            },
        };
        Some(crate::shell::dom::app_detail::InstallView {
            sentence,
            word: state.word(),
            size: size_text
                .filter(|_| matches!(state, State::NotInstalled))
                .map(|s| t("apps.install_state.size", &[("size", &s)]))
                .or(bytes_line),
            progress: match state {
                State::Downloading { percent } | State::Incomplete { percent } => Some(percent),
                _ => None,
            },
            press,
            blocked,
            uninstall: adopted.is_some(),
            selection: app.selection_key(),
        })
    }

    /// **Bring release `hash`'s detached signature (R13) into the tree** — what
    /// lets another publisher's app be installed at all. Once per window-open.
    #[cfg(target_arch = "wasm32")]
    fn ensure_signature(&self, peers: &Peers, app: &crate::domain::apps::launcher::LauncherApp, hash: entity_hash::Hash) {
        let Some(origin) = app.origin.clone() else { return };
        let key = format!("{}:signature:{}", app.publisher, hash.to_hex());
        if !self.refreshed.borrow_mut().insert(key.clone()) || self.fetching.borrow().contains(&key) {
            return;
        }
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let rref = crate::domain::apps::foreign::ReleaseRef { publisher: app.publisher.clone(), id: app.id.clone(), hash };
        // The release is what the signature is verified against, so it must be
        // held first (the detail view fetched it to draw).
        let Some(release) = peers
            .get_entity(&self.peer_id, &rref.tree_path())
            .and_then(|e| rref.verify(&e).ok())
        else {
            return;
        };
        self.fetching.borrow_mut().insert(key.clone());
        let fetching = self.fetching.clone();
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        wasm_bindgen_futures::spawn_local(async move {
            let src = crate::shell::monitor::CountingSource::new(crate::domain::content_site::http_poll::FetchBinSource, crate::shell::monitor::window_note(Some(window_id)));
            let got = crate::domain::content_site::foreign_cache::ensure_signature(
                &src,
                &writer,
                &origin,
                &rref.publisher,
                &rref.signature_key(),
                // ⛔ R13, before the write: a signature by the release's OWN
                // publisher over this release's hash, or nothing is kept.
                |sig| {
                    if crate::domain::apps::foreign::ExchangeDisposition::of(&release, &rref.hash, Some(sig)).may_adopt() {
                        Ok(())
                    } else {
                        Err("the signature does not verify against the release's publisher".into()) // i18n-ignore — a log field
                    }
                },
            )
            .await;
            match got {
                Ok(crate::domain::content_site::foreign_cache::HashedEntity::Stored) => dirty.mark(),
                other => tracing::warn!(publisher = %rref.publisher, app = %rref.id, ?other, "apps: release signature not kept"),
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// ⭐ **Installed apps, once per window-open** (`B-257` I4): survey what of
    /// the installed release is held, and when the catalog lists a different
    /// release, hold that one in the background — an update lands by being
    /// downloaded, and runs once it is whole ([`crate::domain::apps::adoption::pin_taken`]).
    /// `launcher` is the list as the catalogs give it, before the pin.
    #[cfg(target_arch = "wasm32")]
    fn install_passes(
        &self,
        peers: &Peers,
        launcher: &crate::domain::apps::launcher::Launcher,
        adoptions: &[crate::domain::apps::adoption::Adoption],
    ) {
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let port = peers.folder_peer(&self.peer_id);
        for a in adoptions {
            let Some(app) = launcher.apps.iter().find(|x| x.publisher == a.publisher && x.id == a.id) else { continue };
            let listed = app.pin.release();
            // A listed release that is not the installed one is fetched only
            // when it is an UPDATE; while the chain is undecided, the missing
            // link is what is fetched (`ensure_release`), and a release that
            // does not descend is never downloaded on the person's behalf.
            if let crate::domain::apps::adoption::Standing::Checking { missing, .. } = crate::domain::apps::adoption::standing(
                Some(a),
                listed,
                crate::domain::apps::adoption::held_replaces(&port, &a.publisher, &a.id),
            ) {
                self.ensure_release(peers, app, missing);
            }
            let update = update_of(peers, &self.peer_id, a, listed);
            for (hash, fetch) in [(Some(a.release), false), (update, true)] {
                let Some(hash) = hash else { continue };
                if !self.refreshed.borrow_mut().insert(format!("install:{}", hash.to_hex())) {
                    continue;
                }
                let Some(release) = self.release_of(peers, app, hash) else { continue };
                if fetch {
                    install::hold(writer.clone(), app.origin.clone(), release, hash, self.window_id, self.watch.flag());
                } else {
                    install::survey(writer.clone(), release, hash, self.watch.flag());
                }
            }
        }
    }

    /// Release `hash` of `app`, read from the tree and verified (R2/R1), or
    /// `None` with its fetch kicked when it is not held yet.
    #[cfg(target_arch = "wasm32")]
    fn release_of(
        &self,
        peers: &Peers,
        app: &crate::domain::apps::launcher::LauncherApp,
        hash: entity_hash::Hash,
    ) -> Option<crate::domain::apps::release::AppRelease> {
        let entry = crate::domain::apps::catalog::CatalogEntry {
            id: app.id.clone(),
            release: hash,
            name: None,
            glyph: None,
            category: None,
            description: None,
            tags: Vec::new(),
        };
        match crate::domain::apps::view::read_app(&peers.folder_peer(&self.peer_id), &app.publisher, &entry) {
            Ok(v) => Some(v.release),
            Err(crate::domain::apps::view::ViewError::ReleaseMissing(_)) => {
                self.ensure_release(peers, app, hash);
                None
            }
            Err(_) => None,
        }
    }

    /// The app `selection` names, as the catalog lists it NOW, re-read from the
    /// tree at the moment of the act.
    fn listed_app(&self, peers: &Peers, selection: &str) -> Option<crate::domain::apps::launcher::LauncherApp> {
        let scope = crate::domain::apps::sources::AppScope::from_subject(&self.view_state(peers).subject);
        scoped_launcher(peers, &self.peer_id, &scope).1.find(selection).cloned()
    }

    /// Native builds have no async runtime for these WASM-only UI paths.
    #[cfg(not(target_arch = "wasm32"))]
    fn send_save(&self, _peers: &Peers, _value: &str) {}

    #[cfg(not(target_arch = "wasm32"))]
    fn scan_peer_saves(&self, _peers: &Peers) {}

    /// The Apps window type — games and tools in one launcher. The former
    /// `Games` type is a legacy alias resolved by
    /// [`crate::shell::windowing::window::canonical_window_type`], so a persisted workspace, a
    /// saved startup surface, or a shell verb naming `Games` still opens this.
    pub fn apps_window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME, // i18n-ignore — identity key; display via window.apps
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: create_apps,
        }
    }

    /// Is a catalog check for `app`'s publisher in flight this window-open, with
    /// no answer yet? Either shape: §2.4's one catalog, or 0.10.0's per set.
    #[cfg(target_arch = "wasm32")]
    fn awaiting_newest(&self, app: &crate::domain::apps::launcher::LauncherApp) -> bool {
        let (fetching, settled) = (self.fetching.borrow(), self.settled.borrow());
        [FetchWhat::ApplicationCatalog, FetchWhat::Catalog]
            .iter()
            .map(|what| what.key(&app.publisher, app.set))
            .any(|key| fetching.contains(&key) && !settled.contains(&key))
    }

    /// Bring one set's `catalog` or a `bundle` **up to date** (browser only),
    /// caching into MY store at the **foreign peer's natural path**
    /// (`/{apps_peer}/apps/{set}/…`) — the same cache-at-natural-path shape as
    /// `precache_origin_sites`. In-flight guarded per `(set, kind)`, so the two
    /// sets' catalog fetches never de-dup together.
    ///
    /// **Currency, not presence.** This goes through
    /// [`foreign_cache::ensure_current`](crate::domain::content_site::foreign_cache::ensure_current),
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
        // ⭐ Both axes, so the in-flight key varies by publisher. This line
        // computed `what.key(set)` until `B-78`, which silently dropped every
        // publisher after the first — see `FetchWhat::key`.
        let key = what.key(apps_peer, set);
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
        let held = crate::domain::content_site::foreign_cache::held_hash_at(&peers.folder_peer(&self.peer_id), &artifact);
        let app_catalog_absent =
            matches!(what, FetchWhat::ApplicationCatalog).then(|| self.no_app_catalog.clone());
        self.fetching.borrow_mut().insert(key.clone());
        let fetching = self.fetching.clone();
        // A clonable handle to THIS window's dirty flag. On a successful fetch we
        // mark it directly rather than relying on the store write firing a
        // watched-prefix subscription — the factory only watches the foreign
        // prefixes that existed at window-open, so a write to a peer whose origin
        // registered later would otherwise land silently with no re-render.
        let dirty = self.watch.flag();
        // ⭐ The first answer to a catalog check, or the wait running out —
        // whichever comes first — is what an app being opened waits for
        // (`awaiting_newest`). It repaints only a window with no player up: a
        // running app is never what this wakes.
        let settle: std::rc::Rc<dyn Fn()> = {
            let (settled, key, gate, dirty) = (self.settled.clone(), key.clone(), self.player_gate.clone(), dirty.clone());
            std::rc::Rc::new(move || {
                if settled.borrow_mut().insert(key.clone()) && gate.is_open() {
                    dirty.mark();
                }
            })
        };
        {
            let settle = settle.clone();
            wasm_bindgen_futures::spawn_local(async move {
                sleep_ms(OPEN_WAIT_MS).await;
                settle();
            });
        }
        let window_id = self.window_id;
        let origin = origin.to_string();
        let apps_peer = apps_peer.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            use crate::domain::content_site::foreign_cache::{ensure_current, Currency};
            use crate::domain::content_site::http_poll::FetchBinSource;
            // Counted against this window in the System Monitor (B-6).
            let src = crate::shell::monitor::CountingSource::new(FetchBinSource, crate::shell::monitor::window_note(Some(window_id)));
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
                let answer = ensure_current(&src, &writer, held, &origin, &artifact, entity_sdk::exchange::Trigger::Need).await;
                // Whatever it says, the check has answered once. Synchronous to
                // the arms below, so a `Fetched` is written and the key is out of
                // `fetching` before the repaint this may ask for runs.
                settle();
                match answer {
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
                    // A timer's answer; this loop asks on need, so never here.
                    Currency::NotLooked => break,
                    // Current at the origin, and this device did not keep it:
                    // nothing new to draw, and asking again re-fetches.
                    Currency::NotKept(why) => {
                        tracing::warn!(error = %why, "apps: the fetched catalog was not kept");
                        break;
                    }
                    // ⛔ `B-280`: the publisher's signed root does not bind it, so
                    // the publisher no longer publishes it. `ensure_current` has
                    // removed the held copy; repaint so it leaves the grid. For
                    // §2.4 this is the same fact as a 404, so the per-set
                    // catalogs are asked next, and the root answers those too.
                    Currency::Unbound => {
                        tracing::info!(peer = %apps_peer, key = %key, "apps: the publisher's signed root does not bind this catalog — unlisted");
                        if let Some(absent) = &app_catalog_absent {
                            absent.borrow_mut().insert(apps_peer.clone());
                        }
                        dirty.mark();
                        break;
                    }
                    // Whatever copy we already hold is still there and still
                    // renders either way — an origin that fails never removes a
                    // working app. What differs between the stopping arms is
                    // what we may *say*, so they are separate arms.
                    // ⛔ `B-326`: this reader's own verdict on what arrived (an
                    // older root our floor declined, something it cannot keep).
                    // The held copy stands and the pointer was not read. Not
                    // retried: the same bytes get the same verdict. Repaint, so
                    // the grid reads the ledger entry just written.
                    Currency::Unavailable(e)
                        if !e.is_terminal() && !crate::domain::content_site::foreign_cache::worth_retrying(&e) =>
                    {
                        tracing::warn!(peer = %apps_peer, key = %key, outcome = ?e,
                            "apps: what the publisher served could not be used — the held catalog stands (recorded for Entity Doctor)");
                        dirty.mark();
                        break;
                    }
                    // ⭐ DX §20-2: whether to retry is the outcome's, never the
                    // layer that found it (`foreign_cache::worth_retrying`).
                    Currency::Unavailable(e) => match ladder_for(e.is_terminal(), attempt) {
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
                            if crate::adapters::storage::peer_supersession::is_retired(&apps_peer) {
                                tracing::warn!(
                                    peer = %apps_peer,
                                    successor = %crate::adapters::storage::peer_supersession::resolve(&apps_peer),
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
                            // No §2.4 catalog here: the next render asks for
                            // the 0.10.0 per-set ones (`refresh_catalogs`).
                            if let Some(absent) = &app_catalog_absent {
                                absent.borrow_mut().insert(apps_peer.clone());
                                dirty.mark();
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
                            // Repaint: the grid names a host it could not
                            // reach (`B-257` 12-02 (d)), and it reads the ledger
                            // entry this failure has just written.
                            dirty.mark();
                            break;
                        }
                    },
                }
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// ⭐ **One pass of the registry walk, once per window-open** (`B-257`
    /// chunk 3, [`crate::domain::apps::registry_walk`]) — and again on *Read
    /// more publishers*. It reads at most [`registry_walk::CHUNK`] names and
    /// repaints the grid as each lands.
    ///
    /// ⚠ **In this scope the walk is the catalogs' currency trigger**, not
    /// `refresh_catalogs`: a publisher's catalog is asked (pointer-first) when
    /// its name is read, and its name is read again once the read is
    /// [`registry_walk::STALE_AFTER_MS`] old. Asking every walked publisher on
    /// every open is the cost the chunks exist to bound.
    ///
    /// [`registry_walk::CHUNK`]: crate::domain::apps::registry_walk::CHUNK
    /// [`registry_walk::STALE_AFTER_MS`]: crate::domain::apps::registry_walk::STALE_AFTER_MS
    #[cfg(target_arch = "wasm32")]
    fn walk_registry(&self, peers: &Peers) {
        use crate::domain::apps::registry_walk;
        if self.fetching.borrow().contains(WALK_KEY) || !self.refreshed.borrow_mut().insert(WALK_KEY.to_string()) {
            return;
        }
        let Some((pin, _)) = crate::shell::session_config::pinned_registry() else { return };
        let Some(session) = crate::domain::content_site::session_cache::session_for(&pin.peer_id, &pin.origin) else {
            tracing::warn!(registry = %pin.peer_id, "registry walk: the pin carries no key");
            return;
        };
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else { return };
        let me = self.peer_id.clone();
        let names = registry_walk::names(&peers.folder_peer(&me), &pin.peer_id);
        let reads = registry_walk::reads(&peers.folder_peer(&me), &pin.peer_id);
        // What I hold of every catalog a walked publisher or a route names —
        // captured now, because nothing borrows `Peers` across the await.
        let mut held = std::collections::BTreeMap::new();
        let known = reads
            .values()
            .filter_map(|r| r.publisher.clone())
            .chain(crate::domain::content_site::origins::list_origins_marked(peers, &me).into_iter().map(|(p, _, _)| p));
        for p in known {
            let art = crate::domain::content_site::foreign_cache::ForeignArtifact::ApplicationCatalog { peer: p.clone() };
            held.insert(p, crate::domain::content_site::foreign_cache::held_hash_at(&peers.folder_peer(&me), &art));
        }
        let pass = registry_walk::Pass {
            me,
            registry: pin.peer_id.clone(),
            session,
            names,
            reads,
            held,
            writer,
            policy: crate::domain::content_site::named_site::ResolverPolicy {
                max_ttl_ms: crate::shell::session_config::active_resolver_ceiling_ms(),
            },
            now: now_ms(),
            chunk: registry_walk::CHUNK,
        };
        self.fetching.borrow_mut().insert(WALK_KEY.to_string());
        let fetching = self.fetching.clone();
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        wasm_bindgen_futures::spawn_local(async move {
            let src = crate::shell::monitor::CountingSource::new(
                crate::domain::content_site::http_poll::FetchBinSource,
                crate::shell::monitor::window_note(Some(window_id)),
            );
            let n = registry_walk::run_pass(&src, pass, || dirty.mark()).await;
            tracing::info!(read = n, "registry walk: pass done");
            fetching.borrow_mut().remove(WALK_KEY);
            dirty.mark();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn walk_registry(&self, _peers: &Peers) {}

    /// What the registry scope says about its walk ([`stage::walk_line`]).
    #[cfg(target_arch = "wasm32")]
    fn walk_line(&self, peers: &Peers) -> stage::WalkLine {
        use crate::domain::apps::registry_walk;
        let reading = self.fetching.borrow().contains(WALK_KEY);
        let status = pinned_registry_id().and_then(|reg| {
            registry_walk::names(&peers.folder_peer(&self.peer_id), &reg)
                .map(|names| registry_walk::status(&names, &registry_walk::reads(&peers.folder_peer(&self.peer_id), &reg)))
        });
        stage::walk_line(status.as_ref(), reading)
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
    fn refresh_catalogs(&self, peers: &Peers, origins: &[crate::domain::apps::launcher::SetOrigin]) {
        let mut asked_publishers: Vec<&str> = Vec::new();
        for src in origins {
            let Some(origin) = &src.origin else { continue };
            if !asked_publishers.contains(&src.apps_peer.as_str()) {
                asked_publishers.push(&src.apps_peer);
                let key = FetchWhat::ApplicationCatalog.key(&src.apps_peer, src.set);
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
                .get_entity(&self.peer_id, &crate::domain::apps::catalog::catalog_path(&src.apps_peer))
                .is_some()
            {
                continue;
            }
            // ⭐ `B-130` item 3: and not until the §2.4 catalog was asked for
            // and found absent. A publisher on the new format serves no per-set
            // catalog, so asking for one in the same pass bought two 404s per
            // publisher on every first open, each filed as withheld for the
            // health check to report.
            if !self.no_app_catalog.borrow().contains(&src.apps_peer) {
                continue;
            }
            // `FetchWhat::key` derives the scope; this call site only has to
            // say which publisher and which set it is asking about.
            let key = FetchWhat::Catalog.key(&src.apps_peer, src.set);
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
    fn ensure_release(&self, peers: &Peers, app: &crate::domain::apps::launcher::LauncherApp, hash: entity_hash::Hash) {
        use crate::domain::apps::foreign::ReleaseRef;
        let Some(origin) = app.origin.clone() else { return };
        let rref = ReleaseRef {
            publisher: app.publisher.clone(),
            id: app.id.clone(),
            hash,
        };
        let key = release_fetch_key(app, hash);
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
        let gave_up = self.gave_up.clone();
        let dirty = self.watch.flag();
        let window_id = self.window_id;
        wasm_bindgen_futures::spawn_local(async move {
            if !fetch_release(&writer, &origin, &rref, Some(window_id)).await {
                gave_up.borrow_mut().insert(key.clone());
            }
            fetching.borrow_mut().remove(&key);
            dirty.mark();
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
    fn ensure_payload(&self, peers: &Peers, app: &crate::domain::apps::launcher::LauncherApp, payload: entity_hash::Hash) {
        let Some(origin) = app.origin.clone() else { return };
        let key = payload_fetch_key(app, payload);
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
        let gave_up = self.gave_up.clone();
        let dirty = self.watch.flag();
        let warm = self.warm.clone();
        let window_id = self.window_id;
        let app_id = app.id.clone();
        wasm_bindgen_futures::spawn_local(async move {
            use crate::domain::content_site::foreign_cache;
            use crate::domain::content_site::http_poll::FetchBinSource;
            let src = crate::shell::monitor::CountingSource::new(FetchBinSource, crate::shell::monitor::window_note(Some(window_id)));
            let mut attempt: u32 = 0;
            loop {
                attempt += 1;
                match foreign_cache::ensure_content(&src, &writer, &origin, &payload).await {
                    Ok(()) => {
                        // Held now: a warm that found it absent is stale.
                        warm.forget(&payload);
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
                            gave_up.borrow_mut().insert(key.clone());
                            dirty.mark();
                            break;
                        }
                    },
                }
            }
            fetching.borrow_mut().remove(&key);
        });
    }

    /// What the player needs from the **deployed** shape — today's path
    /// unchanged. `Ok(None)` = the bundle is not here yet (a fetch was just
    /// kicked), which renders the grid. `Err` = the bundle is held and could not
    /// be read (`B-153` M9): an answer, never a grid shown for good.
    #[cfg(target_arch = "wasm32")]
    fn deployed_runnable(
        &self,
        peers: &Peers,
        app: &crate::domain::apps::launcher::LauncherApp,
        entry: &AppEntry,
        vocabulary: crate::domain::apps::app_reach::CatalogVocabulary,
    ) -> Result<Option<Runnable>, String> {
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
            // Two publishers' `games/chess` are different apps (R1), and a
            // publisher-blind key fetches the first one's bundle and silently
            // serves it as the second's. `FetchWhat::key` derives the scope.
            let what = FetchWhat::Bundle(app.id.clone());
            let key = what.key(&app.publisher, app.set);
            if self.refreshed.borrow_mut().insert(key) {
                self.ensure_fetched(peers, app.set, &app.publisher, o, what);
            }
        }
        // ⛔ A bundle is a whole `.html` (every shipped one is over the large-body
        // line, up to 15 MB): on the Direct arm it is on disk after a reload, and a
        // synchronous read of it is `None`, so the app sat on the grid for good
        // (`B-153`). Warmed off the render; the window is dirtied when it lands.
        let dirty = self.watch.flag();
        let bundle = match crate::adapters::entity::writer_handle::read_for_render(
            peers,
            &self.peer_id,
            &paths::bundle_path(&app.publisher, app.set, &app.id),
            &self.warm,
            move || dirty.mark(),
        ) {
            crate::adapters::entity::writer_handle::ForRender::Ready(e) => AppBundle::from_entity(&e),
            crate::adapters::entity::writer_handle::ForRender::Unreadable => return Err(crate::i18n::t("state.unreadable", &[])),
            crate::adapters::entity::writer_handle::ForRender::Loading | crate::adapters::entity::writer_handle::ForRender::Absent => return Ok(None),
        };
        Ok(Some(Runnable {
            html: bundle.html,
            size: entry.size,
            // What the catalog declared, which today is also what is granted
            // (there is no consent surface yet, and `Reach::DENY` is what every
            // catalog shipped so far produces).
            reach: entry.reach.clone(),
            // ⏳ **The dated exception to R5 on the CAPABILITY axis** — and
            // since `B-82` it is **scoped to a catalog that cannot say the
            // words**, not applied to every deployed entry. A catalog carrying
            // `x-wasm`/`x-worker` is taken at its word in both directions, so 49
            // of 55 apps stop being granted two capabilities they never asked
            // for. A pre-`AP-16` catalog in a returning profile's tree keeps the
            // widening, because there silence is *"could not say"*.
            //
            // ⛔ **This is the call site that GRANTS it** — the one whose value
            // becomes a real CSP — so a narrowing that reached the minter and
            // not here would have been honesty in the paperwork only. A release
            // does not get this at all (see `release_runnable`).
            requires: entry.requires.granted_for_deployed(vocabulary),
            // ⏳ The same dated exception on the `script-src` SHAPE axis.
            script_posture: crate::domain::apps::app_reach::ScriptPosture::LegacyCatalog,
            // An L5 app (WASM-entity-peer payload) can't inline its wasm as
            // `srcdoc`, so it loads browser-rust in stripped mode via `src`
            // (`index.html?app-host={id}`), same-origin under `dist/`.
            delivery: if paths::is_l5_app(entry.app_type.as_deref()) {
                crate::shell::dom::games::AppDelivery::Src(format!("index.html?app-host={}", app.id))
            } else {
                crate::shell::dom::games::AppDelivery::Srcdoc
            },
            files: entry.files,
            assets: (!entry.assets.is_empty()).then(|| crate::domain::apps::assets::AssetSource {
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
                    .map(|name| crate::domain::apps::datasets::BundleBinding {
                        name: name.clone(),
                        index: crate::domain::apps::datasets::IndexBinding::LegacyPointer {
                            peer: app.publisher.clone(),
                            set: app.set.to_string(),
                            id: app.id.clone(),
                            bundle: name.clone(),
                        },
                    })
                    .collect(),
            }),
            workspace: entry.workspace,
            fs: entry.fs,
            // A deployed entry carries neither `x-hands` nor `x-handles`
            // (source manifest only, `B-250`): it neither gives nor takes.
            hand: None,
        }))
    }

    /// What the player needs from a **§2.1 release** — `B-62` increment 6b.
    ///
    /// `Ok(None)` is *not here yet*: the release or its payload is missing, a
    /// fetch has been kicked, and *Opening ‹app›…* is what a person sees until the
    /// write flips this window dirty. `Err` is an **answer** — the refusal
    /// surface, with the reason (`crate::shell::dom::games::render_refusal`).
    ///
    /// ⭐ Every declaration comes off the release and **nothing off the catalog
    /// entry** (R3). `requires` is a `Result` and the `?`-equivalent below is
    /// the only conformant response to `Err` — R4/APP-12: refuse to run and
    /// name the word.
    #[cfg(target_arch = "wasm32")]
    fn release_runnable(
        &self,
        peers: &Peers,
        app: &crate::domain::apps::launcher::LauncherApp,
        hash: entity_hash::Hash,
    ) -> Result<Option<Runnable>, String> {
        use crate::domain::apps::catalog::CatalogEntry;
        use crate::domain::apps::release::{PayloadRefusal, PayloadKind};
        use crate::domain::apps::requests::Service;
        use crate::domain::apps::view::{self, PayloadError, ViewError};

        // Only the id and the hash decide anything — the display copies are the
        // launcher row's business and the release overrides them anyway (R3).
        let entry = CatalogEntry {
            id: app.id.clone(),
            release: hash,
            name: None,
            glyph: None,
            category: None,
            description: None,
            tags: Vec::new(),
        };
        let release_view = match view::read_app(&peers.folder_peer(&self.peer_id), &app.publisher, &entry) {
            Ok(v) => v,
            // ⚠ **A wait only if somebody can answer.** With an origin this is
            // the ordinary cold state and *Opening ‹app›…* is what a person sees while
            // the fetch runs; with none, *we* are the publisher and the release
            // the catalog pins is simply not in this profile — an answer, and
            // the same `AP40` split the payload arm makes below.
            Err(e @ ViewError::ReleaseMissing(_)) => {
                if app.origin.is_none() {
                    return Err(e.to_string());
                }
                if self.gave_up.borrow().contains(&release_fetch_key(app, hash)) {
                    return Err(crate::i18n::t("apps.fetch_gave_up", &[]));
                }
                self.ensure_release(peers, app, hash);
                return Ok(None);
            }
            Err(e @ ViewError::ReleaseRefused(_)) => return Err(e.to_string()),
        };

        let requires = release_view.requires.clone().map_err(|u| u.to_string())?;
        // ⭐ A payload held in full is read with an await, off this render: its
        // chunks may be ones the store keeps on disk, which a synchronous read
        // answers *not held* (B-153 P2c). *Opening ‹app›…* shows until it lands and the
        // window is marked dirty. Not held at all: the arms below decide.
        let payload = release_view.release.payload;
        // ⛔ `B-153` M9: a payload held and NOT readable is an answer, not a wait —
        // the grid shown for good was the old *loading*.
        if self.warm.failed(&payload) {
            return Err(crate::i18n::t("state.unreadable", &[]));
        }
        let html = match self.warm.get(&payload) {
            Some(closure) => release_view.html_from(crate::adapters::entity::writer_handle::closure_lookup(&closure)),
            None => {
                // ⭐ `B-72`: on the Worker arm `closure_held` cannot answer, so it
                // says *warm*, and the warm is the question. A warm that found
                // it not held falls through to the fetch below.
                if let Some(writer) = peers.writer_handle_for(&self.peer_id) {
                    if !self.warm.absent(&payload) && writer.closure_held(&payload) {
                        let dirty = self.watch.flag();
                        self.warm.warm(&writer, payload, move || dirty.mark());
                        return Ok(None);
                    }
                }
                release_view.html(&peers.folder_peer(&self.peer_id))
            }
        };
        let html = match html {
            Ok(h) => h,
            // ⛔⛔ **The payload's bytes are not here — and whether that is a
            // WAIT or an ANSWER is the arm's question, not the release's.**
            //
            // §2.1 puts an app's own document in **content** (R3: never
            // inline). Until `B-72` the Worker arm held no content, and on
            // `?worker=1` every §2 app was **listable and not openable**
            // (measured by `2h.2r`); it now holds it through the proxy.
            //
            // ⇒ three facts, not one `None`: fetchable (wait, *Opening…*, the write
            // flips this window dirty) · this arm cannot hold it (an answer,
            // and the remedy is the storage mode) · nothing to fetch from (an
            // answer: we are the publisher and our own bytes are gone).
            Err(PayloadError::Refused(PayloadRefusal::Unavailable(_))) => {
                if !peers.holds_content(&self.peer_id) {
                    return Err(WHY_THIS_ARM_HOLDS_NO_PAYLOAD.to_string());
                }
                match &app.origin {
                    Some(_) => {
                        if self.gave_up.borrow().contains(&payload_fetch_key(app, release_view.release.payload)) {
                            return Err(crate::i18n::t("apps.fetch_gave_up", &[]));
                        }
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
            delivery: crate::shell::dom::games::AppDelivery::Srcdoc,
            files: release_view.release.requests.declares(&Service::Files),
            // ⭐ **§2.3's bindings, PINNED** — straight off the release, which
            // named each index by a content hash. No currency check reaches
            // this arm at all (increment 5's deletion), and the player's
            // *"one index per session, fixed at mount"* property is structural
            // rather than policy once the index cannot change.
            assets: (!release_view.bundles.is_empty()).then(|| crate::domain::apps::assets::AssetSource {
                apps_peer: app.publisher.clone(),
                set: app.set.to_string(),
                app_id: app.id.clone(),
                origin: app.origin.clone(),
                bundles: release_view.bundles.clone(),
            }),
            workspace: release_view.release.requests.declares(&Service::Workspace),
            // DRAFT 4's `folder_pick` is `x-fs`'s successor (`B-56`).
            fs: release_view.release.requests.folder_pick.is_some(),
            // ⏳ entity-apps' hand (`B-250`): what it takes and hands on, off
            // the release. An app that declares neither is offered nothing.
            hand: {
                let r = &release_view.release.requests;
                let me = crate::domain::apps::app_hand::HandApp {
                    key: app.state_key(),
                    name: app.name.clone(),
                    takes_files: r.folder_pick.is_some(),
                    opens: r.opens.clone(),
                    hands: r.hands.clone(),
                    handles: r.handles.clone(),
                };
                me.declares_any().then_some(me)
            },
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
///
/// Since `B-72` both storage modes hold content, so this is reached only for a
/// peer no arm routes.
#[cfg(target_arch = "wasm32")]
const WHY_THIS_ARM_HOLDS_NO_PAYLOAD: &str = concat!(
    "this peer has no storage this window can reach, so a release's ", // i18n-ignore
    "payload cannot be opened here", // i18n-ignore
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
    size: Option<crate::domain::apps::format::AppSize>,
    reach: crate::domain::apps::app_reach::Reach,
    requires: crate::domain::apps::app_reach::Requires,
    script_posture: crate::domain::apps::app_reach::ScriptPosture,
    delivery: crate::shell::dom::games::AppDelivery,
    files: bool,
    assets: Option<crate::domain::apps::assets::AssetSource>,
    workspace: bool,
    fs: bool,
    hand: Option<crate::domain::apps::app_hand::HandApp>,
}

/// How many times the Apps window asks a **retryable** failure again.
///
/// Native (not `cfg(wasm32)`) so [`ladder_step`]'s tests can state the ladder's
/// total cost rather than repeat a number from a comment.
const MAX_ATTEMPTS: u32 = 5;

/// How long an app being opened waits for this window-open's catalog check
/// before it mounts what is held (`AppWindow::awaiting_newest`). The first
/// answer usually comes well inside it; the bound is for a host that does not
/// answer at all, which must not hold an app the device already has.
#[cfg(target_arch = "wasm32")]
const OPEN_WAIT_MS: i32 = 2500;

/// **Bring one foreign release into this profile's tree** — the Apps window's
/// fetch, and the one Files' *Open with* uses to learn what an app opens
/// (`x-opens` lives only on the release). `true` when the release is stored.
#[cfg(target_arch = "wasm32")]
pub(crate) async fn fetch_release(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    origin: &str,
    rref: &crate::domain::apps::foreign::ReleaseRef,
    window_id: Option<crate::shell::windowing::window::WindowId>,
) -> bool {
    use crate::domain::content_site::foreign_cache::{ensure_hashed_entity, HashedEntity};
    use crate::domain::content_site::http_poll::FetchBinSource;
    let src = crate::shell::monitor::CountingSource::new(FetchBinSource, crate::shell::monitor::window_note(window_id));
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
            Ok(HashedEntity::Stored) => return true,
            // The bytes hash to what we asked for and are not the app we
            // asked for (R1). Loud, and nothing was cached.
            Ok(HashedEntity::Refused(why)) => {
                tracing::warn!(
                    publisher = %rref.publisher, app = %rref.id, why = %why,
                    "apps: fetched release refused — not caching it"
                );
                return false;
            }
            Ok(HashedEntity::NotKept(why)) => {
                tracing::warn!(publisher = %rref.publisher, app = %rref.id, why = %why, "apps: fetched release not kept by this device");
                return false;
            }
            Err(e) => match ladder_step(&e, attempt) {
                LadderStep::Retry { backoff_ms } => sleep_ms(backoff_ms as i32).await,
                LadderStep::Withheld => {
                    tracing::warn!(
                        publisher = %rref.publisher, app = %rref.id, error = ?e,
                        "apps: the publisher's catalog pins a release it does not serve"
                    );
                    return false;
                }
                LadderStep::Exhausted => {
                    tracing::warn!(
                        publisher = %rref.publisher, app = %rref.id, attempts = attempt,
                        error = ?e,
                        "apps: release fetch failed after retries — reopen the window to retry"
                    );
                    return false;
                }
            },
        }
    }
}

/// What the bounded retry ladder does after one failed attempt.
///
/// Three outcomes, each with its own word, because the two that stop differ in
/// what they license the surface to say (AP40): *the publisher does not carry
/// this* and *we could not reach the publisher* want different log lines and
/// different advice, and the ledger already keeps them apart one layer down
/// (`RefreshOutcome::{Withheld, Unreachable}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
fn ladder_step(e: &crate::domain::content_site::http_poll::PollError, attempt: u32) -> LadderStep {
    ladder_for(e.is_terminal(), attempt)
}

/// The ladder over whether the answer was the source's choice: shared by a
/// `PollError` ([`ladder_step`]) and a report's outcome (the catalog's
/// `Currency::Unavailable`, DX §6.2.2).
fn ladder_for(terminal: bool, attempt: u32) -> LadderStep {
    if terminal {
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
    for prefix in crate::domain::apps::catalog::application_watch_prefixes(&window.peer_id) {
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
    pm.watch_prefix_gated(
        &mut window.watch,
        &window.peer_id,
        crate::app_paths::app_saves_prefix(crate::app_paths::APP_ID, &window.peer_id),
        Some(window.player_gate.clone()),
    );
    pm.watch_prefix_gated(
        &mut window.watch,
        &window.peer_id,
        crate::app_paths::app_backups_prefix(crate::app_paths::APP_ID, &window.peer_id),
        Some(window.player_gate.clone()),
    );
    // ⭐⭐ **THE ORIGINS REGISTRY ITSELF — D27, and `B-76` is what made it bite.**
    //
    // This window READS `list_origins` (twice: here, to build the foreign watch
    // set, and on every render via `app_sources`) and subscribed **nothing
    // covering it**. The bound was known and written down one comment below —
    // *"an origin registered AFTER this window opens needs a re-open"* — and
    // with a single-publisher deployment it was nearly unreachable: one origin,
    // registered early in boot, long before anyone opens Apps.
    //
    // Boot adopts `dc.origins` with a 5 s seed timeout each, so a window opened
    // mid-boot can see fewer rows than the document declares, and without this
    // nothing ever told it otherwise. The fetch itself already self-signals
    // (`ensure_fetched` marks dirty directly, for this very reason), so the
    // chain is: a newly-registered origin flips dirty → the render re-reads
    // `app_sources` → `refresh_catalogs` asks the new publisher → that fetch
    // marks dirty again → the cards appear.
    //
    // ⚠⚠ **NECESSARY AND NOT SUFFICIENT — do not read this as the fix for
    // `B-78`.** It was added while chasing a measured browser-only defect (a
    // four-publisher federation lists ZERO apps and fetches only the home
    // peer's catalog) and it did **not** resolve it: a warm boot, with all five
    // origins durable under the window's own peer, behaves identically. The
    // remaining cause is in `list_origins` on the wasm Direct arm and is
    // bounded in `B-78`. This subscription is kept because the hole it closes
    // is real on its own terms (D27: this window reads that registry and
    // subscribed nothing covering it) — not because it made anything pass.
    //
    // ⚠ **Gated**, like every other launcher prefix: a player must not be torn
    // down and restarted because an unrelated origin registered. The
    // subscription stays live either way — only the rebuild is suppressed.
    pm.watch_prefix_gated(
        &mut window.watch,
        &window.peer_id,
        crate::app_paths::site_origins_prefix(crate::app_paths::APP_ID, &window.peer_id),
        Some(window.player_gate.clone()),
    );
    // The publishers the person added (`B-133`): an Add or Remove re-reads the
    // list — gated like the registry above, so a running app is not restarted.
    pm.watch_prefix_gated(
        &mut window.watch,
        &window.peer_id,
        crate::app_paths::app_sources_prefix(crate::app_paths::APP_ID, &window.peer_id),
        Some(window.player_gate.clone()),
    );
    // What the person installed (`B-257` I4): an install or an uninstall
    // re-reads the list — gated, so a running app is not restarted.
    pm.watch_prefix_gated(
        &mut window.watch,
        &window.peer_id,
        crate::domain::apps::adoption::adoptions_prefix(&window.peer_id),
        Some(window.player_gate.clone()),
    );
    // Live consumer: apps published under a registered origin land in MY store at
    // the foreign peer's natural `/{foreign}/apps/{set}/` path. Watch each
    // routable foreign peer's set prefixes so a fetched catalog/bundle flips dirty
    // and re-renders.
    //
    // ⚠ This list is still the one that existed at window-open — an origin
    // registered later is covered by the subscription above (which re-renders)
    // plus `ensure_fetched`'s own `dirty.mark()` (which shows the result), not
    // by growing this set. Growing it would need interior mutability on the
    // watch for a signal we already have twice.
    for (foreign, _origin) in crate::domain::content_site::origins::list_origins(pm, &window.peer_id) {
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
        for prefix in crate::domain::apps::catalog::application_watch_prefixes(&foreign) {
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

/// ⭐ **What a mounted player is FOR** (`B-270` option C) — `None` when this view
/// mounts none. A redraw with the same identity keeps the running player
/// (`HostListener::is_live_for`); a different one replaces it. In it: the app
/// the person opened, whose list they opened it from (the back button names
/// it), and the language, which an app learns only at `init`.
///
/// ⛔ **The release is NOT in it** (operator, 2026-12-06): an update that lands
/// while an app runs waits until the person goes Back and opens it again. It had
/// been applied by whatever unrelated redraw came next, restarting the app at a
/// moment nobody chose.
#[cfg(any(target_arch = "wasm32", test))] // the player is wasm-only; its tests are native
fn player_identity(view: &AppViewState) -> Option<String> {
    // The panels take precedence over a selection (`render_dom`), and none mounts a player.
    let panel = matches!(view.panel.as_str(), "saves" | "help" | "sources" | "detail");
    (!panel && !view.selected.is_empty())
        .then(|| format!("{}|{}|{}", view.selected, view.subject, crate::i18n::active_id())) // i18n-ignore — a key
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

    fn holds_live_document(&self) -> bool {
        !self.player_gate.is_open()
    }

    /// `B-270`: **the launcher and the player both redraw in place** (option C,
    /// 12-06). The player's session owns its listeners, and a redraw while the
    /// same app is open draws it as kept twins (`player_identity`,
    /// `dom::games::render_kept_player`) — so its frame and the session behind
    /// it go on together.
    fn redraws_in_place(&self) -> bool {
        true
    }

    /// An app open here — running now, or the one its stored state will run
    /// once it mounts — is replaced by an aim at a different one (`B-260`).
    fn aim_would_replace(&self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> bool {
        if self.holds_live_document() {
            return true;
        }
        let held = self.view_state(peers).selected;
        if held.is_empty() {
            return false;
        }
        let Some(payload) = crate::domain::open_target::payload(target, crate::domain::open_target::APPS_SEGMENT) else {
            return false;
        };
        self.selection_for(target, payload).as_deref() != Some(held.as_str())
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
        // `x-fs` watches: told off the player's own subscription, every frame,
        // whether or not this window repaints (it does not while a player is up).
        if let Some(listener) = self.listener.borrow().as_ref() {
            listener.poll_fs();
        }
        let generation = crate::adapters::runtime::refresh_ledger::retry_generation();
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

    /// ⭐⭐ **Open showing a named publisher's apps — and taking one is a
    /// separate act.**
    ///
    /// The Feed window's `aim` says the rule this is the second instance of:
    /// *"an aim shows you somebody without quietly adding them to a durable
    /// list you did not ask for — naming a source is not asking to keep
    /// reading them."* Here the list in question is the person's launcher, and
    /// the act that would be wrong is **enlisting a stranger's whole catalog**
    /// (`DESIGN-2026-11-05-b` §6; the operator's own words were *"you don't
    /// just auto install every app"*).
    ///
    /// So this sets [`AppViewState::subject`] and nothing else: the window
    /// reads that one publisher's catalog, from their origin, and writes no
    /// holdings record anywhere. §2.5's adoption is the act that would, and it
    /// is unbuilt.
    ///
    /// ⚠ **The selection is cleared with the subject**, because a selection is
    /// `{set}/{id}@{publisher}` — carrying one publisher's open app into
    /// another's catalog would either resolve to nothing (the grid, confusing)
    /// or, for an unqualified legacy selection, resolve to a **different
    /// publisher's app of the same id**, which is R1's own defect arriving
    /// through the back door.
    ///
    /// ⚠ **The binding is untouched.** The subject is whose apps; the binding
    /// is whose store we read, and the publisher's catalog is cached in **mine**
    /// at their paths (core §1.4) — `open_target`'s own doc has the window that
    /// shipped bound to the publisher and rendered an empty rail.
    ///
    /// ⛔ **A read-modify-write at SPAWN, so it reads awaited and binds**
    /// (`B-178`). The synchronous read it had answered from a Worker mirror not
    /// filled yet, so an aim carried `filter`/`focus` forward as their defaults
    /// and wrote them over what was persisted. Now the state is read from the
    /// durable store and the aim is applied over it (`rewrite_awaited`).
    fn aim(&mut self, target: &crate::base::entity_ref::EntityRef, peers: &Peers) -> crate::shell::windowing::window::Aim {
        use crate::shell::windowing::window::Aim;
        // §3 pins `app/application/catalog` and the releases beneath it. A
        // deeper payload names one release and this surface has no way to be
        // aimed at a single app yet (`B-77`'s detail view is where that lands),
        // so the publisher is the whole of what it can honour — not a second
        // outcome, a term we do not read.
        let Some(payload) = crate::domain::open_target::payload(target, crate::domain::open_target::APPS_SEGMENT) else {
            return Aim::NotMine;
        };
        if target.peer().is_empty() {
            // An `Aim` detail is a D13 log field, never a label.
            return Aim::Unusable("names no publisher, and a catalog is somebody's"); // i18n-ignore
        }
        // ⭐ **An address at THIS profile's own peer is "my list"** (`B-134`'s
        // `?open=app:<id>`): the person's whole estate, not a browse of
        // themselves — so the link a site shares opens the app from whichever
        // publisher the site carries it from, with no peer id in the URL.
        let mine = target.peer() == self.peer_id;
        let subject = if mine { String::new() } else { target.peer().to_string() };
        let selected = self.selection_for(target, payload);
        let Some(writer) = peers.writer_handle_for(&self.peer_id) else {
            return Aim::Unusable("this profile cannot write its window state"); // i18n-ignore
        };
        let path = self.state_path();
        crate::adapters::entity::writer_handle::write_now(async move {
            crate::adapters::entity::peers::rewrite_awaited(writer, path, move |now| {
                let mut st = now.map(AppViewState::from_entity).unwrap_or_default();
                st.subject = subject.clone();
                st.selected = selected.clone().unwrap_or_default();
                if selected.is_some() {
                    st.panel.clear();
                }
                Some(st.to_entity())
            })
            .await;
        });
        self.watch.mark_dirty();
        Aim::Aimed
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { event, value, .. } = action else {
            return;
        };
        match event.as_str() {
            // -- session-only narrowing (`B-146`): no view-state write ---------
            SEARCH_EVENT => {
                *self.search.borrow_mut() = value.clone();
                self.watch.mark_dirty();
            }
            // A checkbox says only *changed* (`components::checkbox` sends ""),
            // so the press toggles (`B-257` U3: it was a chip carrying "1"/"").
            DEBUG_EVENT => {
                self.show_debug.set(!self.show_debug.get());
                self.watch.mark_dirty();
            }
            // The guard is once per window-open; a press is a person asking for
            // the next chunk now, so it is dropped and the render walks again.
            WALK_MORE_EVENT => {
                #[cfg(target_arch = "wasm32")]
                self.refreshed.borrow_mut().remove(WALK_KEY);
                self.watch.mark_dirty();
            }
            // -- view state: four fields, ONE entity --------------------------
            //
            // Each of these edits the same state entity, so each must carry the
            // others forward — writing only the field that changed would reset
            // the filter every time an app is opened, drop the open app every
            // time a chip is pressed, and collapse the backup list on every
            // action taken inside it.
            SELECT_EVENT | FILTER_EVENT | PUBLISHER_FILTER_EVENT | LAYOUT_EVENT | DETAIL_TAG_EVENT | SAVES_PANEL_EVENT | SAVES_FOCUS_EVENT
            | SUBJECT_EVENT | DETAIL_EVENT | SOURCES_PANEL_EVENT | HELP_PANEL_EVENT => {
                // A pick — or the way back — is a person's retry of a fetch
                // that gave up (`B-238`): forget it, and let it be kicked again.
                #[cfg(target_arch = "wasm32")]
                if event == SELECT_EVENT {
                    let mut refreshed = self.refreshed.borrow_mut();
                    for key in self.gave_up.borrow_mut().drain() {
                        refreshed.remove(&key);
                    }
                }
                // ⭐ `B-257`: opening an app is what puts it on the person's own
                // list — recorded against the app the press names, in the scope
                // it was pressed in (a browsed catalog included).
                if event == SELECT_EVENT && !value.is_empty() {
                    if let Some(app) = self.listed_app(peers, value) {
                        crate::domain::apps::ran::record(&peers.folder_peer(&self.peer_id), &app.publisher, &app.id, now_ms());
                    }
                }
                // ⛔ B-161: a state still being read is read awaited, and the
                // press applied to it — never dropped (`rewrite_act`: on Worker
                // under load, picking War here wrote nothing, and the app never
                // mounted). ⛔ B-178: the state is one entity written whole, so
                // it is written over what was read, and every arm SETS a field
                // from the event, so re-applying it on a fresh read is the same act.
                if event == SELECT_EVENT {
                    self.pressed.press(value.clone());
                }
                let (event, value) = (event.clone(), value.clone());
                peers.rewrite_act(&self.peer_id, self.state_path(), move |now| {
                    let mut st = now.map(AppViewState::from_entity).unwrap_or_default();
                    st.apply_event(&event, &value);
                    Some(st.to_entity())
                });
                self.watch.mark_dirty();
            }

            // -- install (`B-257` I4, Amendment 4) ---------------------------
            // Adopt what the catalog lists NOW, re-read from the tree with R13
            // checked at the moment of the act, then hold its whole closure.
            INSTALL_EVENT => {
                let Some(app) = self.listed_app(peers, value) else {
                    tracing::warn!(selection = %value, "apps: install — that app is not listed");
                    return;
                };
                let Some(hash) = app.pin.release() else {
                    tracing::warn!(app = %app.id, "apps: install — the deployed shape names no release");
                    return;
                };
                let entry = crate::domain::apps::catalog::CatalogEntry {
                    id: app.id.clone(),
                    release: hash,
                    name: None,
                    glyph: None,
                    category: None,
                    description: None,
                    tags: Vec::new(),
                };
                let view = match crate::domain::apps::view::read_app(&peers.folder_peer(&self.peer_id), &app.publisher, &entry) {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!(app = %app.id, why = %e, "apps: install — the release is not readable");
                        return;
                    }
                };
                let outcome = crate::domain::apps::adoption::adopt(&peers.folder_peer(&self.peer_id), &app.publisher, &app.id, hash, &view.disposition, now_ms());
                tracing::info!(publisher = %app.publisher, app = %app.id, release = %hash.to_hex(), ?outcome, "apps: install");
                #[cfg(target_arch = "wasm32")]
                if outcome.is_ok() {
                    if let Some(writer) = peers.writer_handle_for(&self.peer_id) {
                        install::hold(writer, app.origin.clone(), view.release, hash, self.window_id, self.watch.flag());
                    }
                }
                self.watch.mark_dirty();
            }
            UNINSTALL_EVENT => {
                if let Some(app) = self.listed_app(peers, value) {
                    crate::domain::apps::adoption::remove(&peers.folder_peer(&self.peer_id), &app.publisher, &app.id);
                    tracing::info!(publisher = %app.publisher, app = %app.id, "apps: uninstall — the record only; saves kept, bytes kept as a cache");
                }
                self.watch.mark_dirty();
            }

            REMOVE_RAN_EVENT => {
                if let Some(app) = self.listed_app(peers, value) {
                    crate::domain::apps::ran::remove(&peers.folder_peer(&self.peer_id), &app.publisher, &app.id);
                    tracing::info!(publisher = %app.publisher, app = %app.id, "apps: removed from my apps — the record only; saves and files kept");
                }
                // Back to the grid: the detail named an app the list no longer has.
                let (event, value) = (DETAIL_EVENT.to_string(), String::new());
                peers.rewrite_act(&self.peer_id, self.state_path(), move |now| {
                    let mut st = now.map(AppViewState::from_entity).unwrap_or_default();
                    st.apply_event(&event, &value);
                    Some(st.to_entity())
                });
                self.watch.mark_dirty();
            }

            // -- the person's own list (`B-133`) -------------------------------
            ADD_SOURCE_EVENT => {
                // `via` stays empty: this press has a peer id, not the name
                // the person typed, and an origin's host is a different fact.
                let outcome = crate::domain::apps::added::add(&peers.folder_peer(&self.peer_id), value, now_ms(), None);
                tracing::info!(publisher = %value, ?outcome, "apps: add to my apps");
                self.watch.mark_dirty();
            }
            REMOVE_SOURCE_EVENT => {
                crate::domain::apps::added::remove(&peers.folder_peer(&self.peer_id), value);
                tracing::info!(publisher = %value, "apps: removed from my apps");
                self.watch.mark_dirty();
            }

            // -- local save management ---------------------------------------
            SAVES_BACKUP_EVENT => {
                if !value.is_empty() && !value.contains('/') {
                    self.backup_save(peers, value);
                }
            }
            SAVES_RESTORE_EVENT => {
                if let Some((key, stamp)) = parse_backup_ref(value) {
                    self.restore_save(peers, key, stamp);
                }
            }
            SAVES_DROP_EVENT => {
                if let Some((key, stamp)) = parse_backup_ref(value) {
                    self.drop_backup(peers, key, stamp);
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
        ctx: &crate::shell::dom::DomCtx,
    ) {
        use crate::domain::apps::format::AppSave;

        // Release a payload the previous render did not ask for: the person left
        // that app, so its bytes go.
        self.warm.sweep();

        // ⭐ The view-state decides what this window shows (whose apps, and which
        // one is open) — and first, whether the app running here goes on running.
        let mut view = self.view_state(peers);
        self.pressed.resolve(&mut view.selected);

        // ⭐⭐ **A running app is kept** (`B-270` option C): a redraw while the
        // person is still in the app they opened draws the player as kept twins,
        // before anything is read or dropped — so its frame, its session and full
        // screen go on. Only Back, another app, or a language switch replace it.
        if let Some(identity) = player_identity(&view) {
            if let Some(live) = self.listener.borrow().as_ref().filter(|l| l.is_live_for(&identity)) {
                crate::shell::dom::games::render_kept_player(container, ctx, live);
                return;
            }
        }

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
            crate::shell::dom::games::remove_listener(&old);
        }

        // ⭐ **The view-state is read FIRST (above), because it decides whose apps
        // these are.** It used to be read after the launcher, which was fine
        // while the list was always this profile's own estate — once a window
        // can be aimed at a publisher, the scope is an *input* to the read.
        let scope = crate::domain::apps::sources::AppScope::from_subject(&view.subject);

        // The grid's own heading. Two forms, and the difference is the whole
        // point of the browse: *Apps* is the person's list, and a browse says
        // **whose** catalog they are looking at instead — a title that said
        // "Apps" over somebody else's grid is the surface claiming their apps
        // are yours.
        let own_title = crate::i18n::t("window.apps", &[]);
        // The caption on the way out of a browse — *my apps*, which says where
        // you are going rather than naming the window you are already in.
        let back_to_mine = crate::i18n::t("apps.back_to_mine", &[]);
        let (grid_title, empty_msg) = match &scope {
            crate::domain::apps::sources::AppScope::Estate => {
                (own_title.clone(), crate::i18n::t("apps.empty", &[]))
            }
            crate::domain::apps::sources::AppScope::Publisher(who) => (
                crate::i18n::t(
                    "apps.browsing",
                    &[("publisher", &publisher_label(peers, &self.peer_id, who))],
                ),
                crate::i18n::t("apps.browse_empty", &[]),
            ),
            // ⚠ *Apps from publishers in {registry}*, never *all apps*
            // (`EXTENSION-REGISTRY` §6a.3a): the scope is the registry's.
            crate::domain::apps::sources::AppScope::Registry => match pinned_registry_id() {
                Some(reg) => (
                    crate::i18n::t(
                        "apps.registry_title",
                        &[("registry", &publisher_label(peers, &self.peer_id, &reg))],
                    ),
                    crate::i18n::t("apps.registry_empty", &[]),
                ),
                None => (crate::i18n::t("apps.search_registry", &[]), crate::i18n::t("apps.no_registry", &[])),
            },
        };
        let walk_line = (scope == crate::domain::apps::sources::AppScope::Registry).then(|| self.walk_line(peers));
        // ⭐ **The hosts that never answered** (`B-257` 12-02 (d): the operator's
        // phone showed no apps and no reason — the deployment named both
        // publishers at `localhost`). The person's list asks of every registered
        // origin, a browse of one; the registry scope has its walk line instead.
        let unreachable_line = {
            let origins = crate::domain::content_site::origins::list_origins(peers, &self.peer_id);
            let asked: Vec<(&str, &str)> = origins
                .iter()
                .filter(|(p, _)| match &scope {
                    crate::domain::apps::sources::AppScope::Estate => true,
                    crate::domain::apps::sources::AppScope::Publisher(who) => p == who,
                    crate::domain::apps::sources::AppScope::Registry => false,
                })
                .map(|(p, o)| (p.as_str(), o.as_str()))
                .collect();
            let ledger = crate::adapters::runtime::refresh_ledger::snapshot();
            let records: Vec<(&str, bool, bool)> = ledger
                .records
                .iter()
                .map(|r| {
                    let unreachable = matches!(r.outcome, crate::adapters::runtime::refresh_ledger::RefreshOutcome::Unreachable(_));
                    (r.peer_id.as_str(), r.outcome.is_current(), unreachable)
                })
                .collect();
            let hosts = crate::domain::apps::sources::unreachable_hosts(asked, records);
            (!hosts.is_empty()).then(|| crate::i18n::t("apps.unreachable", &[("hosts", &hosts.join(", "))]))
        };
        let registry_pinned = pinned_registry_id().is_some();

        // Where every set's apps come from, then the list itself — off
        // whichever shape this profile holds (`apps::launcher`, and the dated
        // dual read `A-106`). Reads route by `self.peer_id` (MY store, where
        // foreign content is cached) at the publisher's own paths; saves stay
        // under `self.peer_id`.
        let (origins, mut launcher) = scoped_launcher(peers, &self.peer_id, &scope);
        // ⭐ Installed apps (`B-257` I4): survey what is held, fetch an update
        // in the background — off the catalog as listed, before the pin below
        // swaps in what the person installed.
        let adoptions = crate::domain::apps::adoption::list(&peers.folder_peer(&self.peer_id));
        self.install_passes(peers, &launcher, &adoptions);
        // An installed app runs a release that is held.
        let listed = crate::domain::apps::adoption::pin_taken(&mut launcher, &adoptions, runs_listed(peers, &self.peer_id));
        // ⭐ The browse's one durable verb (`B-133`): add this publisher to my
        // list, or take them out. Decided off the SAME route the sources view
        // shows, so the button and *how it got here* cannot disagree.
        let list_control = match &scope {
            crate::domain::apps::sources::AppScope::Publisher(who) if who != &self.peer_id => {
                let rows = crate::domain::content_site::origins::list_origins_marked(peers, &self.peer_id);
                let added = crate::domain::apps::added::set(&peers.folder_peer(&self.peer_id));
                match crate::domain::apps::sources::route_for_added(&rows, &self.peer_id, who, &added) {
                    crate::domain::apps::sources::AppRoute::Added => {
                        Some(crate::shell::dom::games::ListControl { publisher: who.clone(), added: true })
                    }
                    crate::domain::apps::sources::AppRoute::Person | crate::domain::apps::sources::AppRoute::NoRoute => {
                        Some(crate::shell::dom::games::ListControl { publisher: who.clone(), added: false })
                    }
                    _ => None,
                }
            }
            _ => None,
        };

        // Every mutable pointer the list renders from, refreshed once per
        // window-open even when a cached copy already renders — see
        // `refresh_catalogs` for which shape is asked and why one of them is
        // conditional.
        if scope == crate::domain::apps::sources::AppScope::Registry {
            self.walk_registry(peers);
        } else {
            self.refresh_catalogs(peers, &origins);
        }

        // An entry the read could not use is not silent: it is one app's
        // problem and the other cards still render, so the launcher logs which
        // (the surface for it is `B-58`'s neighbourhood, and the note carries
        // the sentence when there is somewhere to put it).
        for note in &launcher.notes {
            tracing::warn!(note = %note, "apps: launcher read");
        }

        // The Saves panel is the window's third view and takes precedence over
        // a selected app: you reach it from the grid, and while it is up no
        // player is mounted (so nothing is writing a save under the panel that
        // is showing it).
        // ⚠ The Saves panel's back label is **this profile's own** heading, not
        // the browse heading: the panel is only reachable from the person's own
        // grid (`saves_entry` below is false while browsing), and a back button
        // reading *"Apps published by Acme"* over the person's own saves would
        // attribute their state to a publisher.
        if view.panel == "saves" {
            self.render_saves(container, peers, ctx, &view, &launcher, &own_title);
            return;
        }

        // ⭐ *Where your apps come from* (`B-77`(3)) — the accounting view.
        // Reads WIDER than the grid on purpose: the grid shows the estate (or
        // one browsed publisher), and this answers *where do these come from*
        // over every publisher this profile knows of, including the addresses
        // the person went and got themselves. Nothing is fetched for it.
        // ⭐ *How apps work* (`B-257` U7) — reads nothing; it explains.
        if view.panel == "help" {
            crate::shell::dom::app_help::render(container, ctx, &own_title);
            return;
        }
        if view.panel == "sources" {
            crate::shell::dom::app_sources::render(
                container,
                ctx,
                &crate::shell::dom::app_sources::SourcesView {
                    rows: &self.source_rows(peers),
                    me: &self.peer_id,
                    back_label: &own_title,
                },
            );
            return;
        }

        // The grid, drawn by every path that is not a mounted player — nothing
        // selected, a selection whose app is gone, and *"not here yet"* while a
        // fetch runs. One closure so those three cannot drift apart.
        let mine = (scope != crate::domain::apps::sources::AppScope::Estate).then(|| own_list_keys(peers, &self.peer_id));
        let grid = || {
            let all_cards = grid_cards(&launcher, mine.as_ref(), |a| {
                let adopted = adoptions.iter().find(|x| x.publisher == a.publisher && x.id == a.id)?;
                install_state(adopted, update_of(peers, &self.peer_id, adopted, listed.get(&a.selection_key()).copied()))
            });
            // ⭐ `B-77`(1) — **who published each card**, decided over the whole
            // list rather than per card: a publisher line on every tile of a
            // single-publisher grid is noise, and the question only exists when
            // there is more than one answer (`apps::sources::publisher_lines`).
            let lines = crate::domain::apps::sources::publisher_lines(
                launcher.apps.iter().map(|a| (a.publisher.as_str(), a.origin.as_deref())),
                &self.peer_id,
            );
            // ⭐ *By publisher*, as a chip row in the one view (`B-133`) — the
            // person's own list only, and only when it has more than one
            // publisher (the same test `lines` makes). Category chips count
            // what the publisher chip leaves, so a count never promises cards
            // the grid then hides.
            let publisher_chips = if scope.is_browsing() {
                Vec::new()
            } else {
                crate::domain::apps::sources::publisher_chips(all_cards.iter().map(|c| c.publisher.as_str()), &lines)
            };
            let publisher_filter = crate::domain::apps::sources::effective_publisher(&publisher_chips, &view.publisher);
            let cards: Vec<_> =
                all_cards.into_iter().filter(|c| publisher_filter.is_empty() || c.publisher == publisher_filter).collect();
            // ⭐ `B-146` §5–§6: debug apps out of the default view, then the
            // search box — over every card the estate lists (all publishers
            // the chip above leaves). Chips are drawn off the LISTED population
            // so the row does not reshape under typing, and COUNT what the
            // search leaves, so a count never promises cards the grid hides
            // (`AP83`). The chip, the publisher and the search AND together.
            let query = self.search.borrow().clone();
            let narrowing = crate::domain::apps::facets::narrow(
                cards.iter().map(|c| (c.name.as_str(), c.description.as_str(), c.tags.as_slice())),
                &query,
                self.show_debug.get(),
            );
            let mut chips = category::chips_for(
                cards.iter().zip(&narrowing.listed).filter(|(_, l)| **l).map(|(c, _)| c.chip_entry()),
            );
            category::recount(
                &mut chips,
                cards.iter().zip(&narrowing.matches).filter(|(_, m)| **m).map(|(c, _)| c.chip_entry()),
            );
            let any_listed = narrowing.listed.iter().any(|l| *l);
            let cards: Vec<_> =
                cards.into_iter().zip(narrowing.matches.iter()).filter(|(_, m)| **m).map(|(c, _)| c).collect();
            let no_results = crate::i18n::t("apps.no_results", &[]);
            let empty_msg = if any_listed { &no_results } else { &empty_msg };
            crate::shell::dom::games::render_grid(
                container,
                ctx,
                &crate::shell::dom::games::GridView {
                    entries: &cards,
                    chips: &chips,
                    filter: &view.filter,
                    // ⭐ Every affordance around the cards, from ONE fact:
                    // which launcher this is (`stage::launcher_chrome`).
                    chrome: stage::launcher_chrome(match scope {
                        crate::domain::apps::sources::AppScope::Estate => stage::LauncherKind::OwnList,
                        crate::domain::apps::sources::AppScope::Publisher(_) => stage::LauncherKind::Browsing,
                        crate::domain::apps::sources::AppScope::Registry => stage::LauncherKind::Registry,
                    }),
                    title: &grid_title,
                    empty_msg,
                    // ⚠ Captioned *my apps*, not the window's name: *"← Apps"*
                    // over somebody else's grid named the window a person was
                    // already in, which is the operator's *"how do I get in and
                    // out of the view"* in one label.
                    back_label: &back_to_mine,
                    publisher_lines: &lines,
                    list_control: list_control.clone(),
                    publishers: &publisher_chips,
                    publisher_filter,
                    // No box over a list with nothing in it to search.
                    search: any_listed.then_some(crate::shell::dom::games::SearchBox { query: &query }),
                    debug: (narrowing.debug > 0).then_some(crate::shell::dom::games::DebugToggle {
                        shown: self.show_debug.get(),
                        count: narrowing.debug,
                    }),
                    registry_pinned,
                    walk: walk_line.clone(),
                    unreachable: unreachable_line.as_deref(),
                    in_registry: scope == crate::domain::apps::sources::AppScope::Registry,
                    layout: Some(if view.layout == "list" {
                        crate::shell::dom::games::Layout::List
                    } else {
                        crate::shell::dom::games::Layout::Icons
                    }),
                },
            );
        };

        // ⭐ **One app, as a person digs into it** (`B-77`(2)). After the grid
        // closure so an unresolvable detail key falls back to it — a selection
        // can name an app a republish withdrew, and a blank panel would be the
        // same dead end `launcher.find`'s fallback exists to avoid.
        if view.panel == "detail" {
            match launcher.find(&view.detail) {
                Some(app) => {
                    let listed_now = listed.get(&app.selection_key()).copied();
                    self.render_detail(container, peers, ctx, app, &grid_title, &scope, listed_now);
                    return;
                }
                None => {
                    grid();
                    return;
                }
            }
        }

        // An unpublished (or never-held) selection falls back to the grid
        // rather than a blank player.
        let Some(app) = launcher.find(&view.selected) else {
            grid();
            return;
        };

        // ⭐ **What is opened is the newest this window can learn of** (`B-270`
        // option C): a running app is never swapped for an update (the operator,
        // 12-06), so a reload that restores an app, or a pick in a window just
        // opened, waits for the check this open makes for one — its first answer,
        // or `OPEN_WAIT_MS` — before the app mounts.
        if self.awaiting_newest(app) {
            crate::shell::dom::games::render_opening(container, ctx, &grid_title, &app.name);
            return;
        }

        let runnable = match &app.pin {
            crate::domain::apps::launcher::AppPin::Deployed(entry, vocabulary) => {
                self.deployed_runnable(peers, app, entry, *vocabulary)
            }
            crate::domain::apps::launcher::AppPin::Release(hash) => self.release_runnable(peers, app, *hash),
        };
        let runnable = match runnable {
            Ok(r) => r,
            // ⛔ An ANSWER, not a wait — R4, APP-12, R2 and R1 all land here, with
            // the reason and the way back; and since `B-153` M9 a held bundle or
            // payload that could not be read.
            Err(why) => {
                crate::shell::dom::games::render_refusal(container, ctx, &grid_title, &app.name, &why);
                return;
            }
        };
        // ⭐ Not here yet: the picked app says so (`B-238`) — the grid it was
        // picked from, drawn again unchanged, read as a press that did nothing.
        let Some(runnable) = runnable else {
            crate::shell::dom::games::render_opening(container, ctx, &grid_title, &app.name);
            return;
        };

        // Read the live save once: its parsed state seeds the app, its content
        // hash seeds the retention ring (so the host loop's first reclaim drops
        // the prior session's superseded blob — see `apps::save_retention`).
        //
        // ⭐ **Keyed by R12's `{id}-{h}`** (`S-1`): the publisher's, never the
        // set — so a regrouping never moves a save and two publishers' same-id
        // apps never share one.
        let state_key = app.state_key();
        let save_path = crate::app_paths::app_save_path(crate::app_paths::APP_ID, &self.peer_id, &state_key);
        let dirty = self.watch.flag();
        let save_ent = match crate::adapters::entity::writer_handle::read_for_render(
            peers,
            &self.peer_id,
            &save_path,
            &self.warm,
            move || dirty.mark(),
        ) {
            crate::adapters::entity::writer_handle::ForRender::Ready(e) => Some(e),
            crate::adapters::entity::writer_handle::ForRender::Absent => None,
            // ⛔⛔ A save that is HELD and not yet read is not an empty save.
            // Launching with an empty state here is how a large save was lost:
            // the app's first save wrote over it (`B-153`). Wait for it, and say
            // so (`B-238`).
            crate::adapters::entity::writer_handle::ForRender::Loading => {
                crate::shell::dom::games::render_opening(container, ctx, &grid_title, &app.name);
                return;
            }
            // …and one that could not be read is said, never launched over
            // (`B-153` M9): the app would start empty and save over it.
            crate::adapters::entity::writer_handle::ForRender::Unreadable => {
                crate::shell::dom::games::render_refusal(
                    container,
                    ctx,
                    &grid_title,
                    &app.name,
                    &crate::i18n::t("state.unreadable", &[]),
                );
                return;
            }
        };
        let init_save_hash = save_ent.as_ref().map(|e| e.content_hash);
        let init_state = save_ent
            .map(|e| AppSave::from_entity(&e).state)
            .unwrap_or_default();

        let cfg = crate::shell::dom::games::GamesHostConfig {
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
            // published the app (`crate::domain::apps::workspace`).
            workspace: runnable.workspace.then(|| crate::domain::apps::workspace::WorkspaceSource {
                app_id: app.id.clone(),
                prefix: crate::app_paths::app_workspace_prefix(crate::app_paths::APP_ID, &self.peer_id, &state_key),
            }),
            // Grants are filed under R12's key, in THIS profile's tree.
            fs: runnable.fs.then(|| crate::domain::apps::app_fs::FsSource { app_key: state_key.clone(), app_name: app.name.clone() }),
            hand: runnable.hand,
            size_key: crate::shell::windowing::window_size::size_key(TYPE_NAME, Some(&state_key)),
            state_key: state_key.clone(),
        };
        self.running.replace(Some(cfg.game_name.clone()));
        self.running_key.replace(Some(cfg.state_key.clone()));
        debug_assert_eq!(
            cfg.size_key,
            crate::shell::windowing::window_size::size_key(TYPE_NAME, self.running_key.borrow().as_deref()),
            "the player files a fit under the key the renderer reads"
        );
        let identity = player_identity(&view).unwrap_or_default();
        let listener = crate::shell::dom::games::render_player(container, peers, ctx, &cfg, &identity);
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
            crate::shell::dom::games::remove_listener(&l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::domain::content_site::http_poll::PollError;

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
        assert!(matches!(a.scope, crate::shell::windowing::window::WindowScope::Peer));
    }

    /// The merge removed the `Games` window type. Anything holding that key —
    /// a persisted workspace, a baked startup surface, a shell verb — must
    /// still land on the launcher rather than resolving to no factory and
    /// silently opening nothing.
    #[test]
    fn the_retired_games_key_still_opens_the_launcher() {
        assert_eq!(crate::shell::windowing::window::canonical_window_type("Games"), TYPE_NAME);
        assert!(crate::shell::windowing::window_registry::standard_window_types()
            .iter()
            .any(|t| t.name == TYPE_NAME));
        assert!(
            !crate::shell::windowing::window_registry::standard_window_types()
                .iter()
                .any(|t| t.name == "Games"),
            "Games must no longer be registered — the alias is the only path"
        );
    }

    /// Fire one window event at a built window — the real entry point, which
    /// is the only way a person reaches any of this.
    fn fire(w: &mut Box<dyn WindowView>, peers: &Peers, event: &str, value: &str) {
        w.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: event.to_string(),
                value: value.to_string(),
            },
            peers,
        );
    }

    fn state_of(peers: &Peers, pid: &str) -> AppViewState {
        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, pid, 1);
        peers
            .get_entity(pid, &path)
            .map(|e| AppViewState::from_entity(&e))
            .unwrap_or_default()
    }

    /// ⭐⭐ **The four views are reachable and every one of them has a way
    /// out**, driven through `handle_action` rather than through the fields.
    ///
    /// The operator's report was *"it's not clear how to actually dig into it
    /// or control it … how do I get in and out of the view?"* — so what this
    /// asserts is the *out* of each one, which is the half that was missing.
    #[tokio::test]
    async fn every_view_is_reachable_and_every_one_of_them_has_a_way_out() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = (AppWindow::apps_window_type().create)(1, &pid, &peers);
        let key = "apps/calculator@2KPub";

        // Details → out.
        fire(&mut w, &peers, DETAIL_EVENT, key);
        let st = state_of(&peers, &pid);
        assert_eq!(st.panel, "detail");
        assert_eq!(st.detail, key);
        fire(&mut w, &peers, DETAIL_EVENT, "");
        assert_eq!(state_of(&peers, &pid).panel, "");
        assert_eq!(state_of(&peers, &pid).detail, "");

        // Where these come from → out.
        fire(&mut w, &peers, SOURCES_PANEL_EVENT, "1");
        assert_eq!(state_of(&peers, &pid).panel, "sources");
        fire(&mut w, &peers, SOURCES_PANEL_EVENT, "");
        assert_eq!(state_of(&peers, &pid).panel, "");

        // Saves → out, unchanged by any of the above.
        fire(&mut w, &peers, SAVES_PANEL_EVENT, "1");
        assert_eq!(state_of(&peers, &pid).panel, "saves");
        fire(&mut w, &peers, SAVES_PANEL_EVENT, "");
        assert_eq!(state_of(&peers, &pid).panel, "");
    }

    /// ⛔⛔ **Open, from the detail view, LEAVES the detail view.**
    ///
    /// `render_dom` checks the panel before the player, so a selection made
    /// while a panel is up would set `selected` and render the panel again —
    /// a primary button that visibly does nothing. ⚠ And the empty selection
    /// (the player's own way back) must NOT clear a panel, or pressing *back*
    /// inside a running app would also close something it never opened.
    #[tokio::test]
    async fn opening_an_app_from_the_detail_view_leaves_it_and_the_way_back_does_not() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = (AppWindow::apps_window_type().create)(1, &pid, &peers);
        let key = "apps/calculator@2KPub";

        fire(&mut w, &peers, DETAIL_EVENT, key);
        fire(&mut w, &peers, SELECT_EVENT, key);
        let st = state_of(&peers, &pid);
        assert_eq!(st.selected, key, "the app a person asked to open");
        assert_eq!(st.panel, "", "the detail view is behind us");
        assert_eq!(st.detail, "", "and so is which app it was about");

        // The player's back button: an empty selection, and it leaves panels
        // alone.
        fire(&mut w, &peers, SAVES_PANEL_EVENT, "1");
        fire(&mut w, &peers, SELECT_EVENT, "");
        assert_eq!(state_of(&peers, &pid).panel, "saves");
    }

    /// ⭐ **Browsing from the accounting view lands on a GRID.** The *where
    /// these come from* panel offers Browse; a press that changed the subject
    /// *under* the panel would look like it did nothing.
    #[tokio::test]
    async fn browsing_from_where_these_come_from_lands_on_that_publishers_grid() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = (AppWindow::apps_window_type().create)(1, &pid, &peers);

        fire(&mut w, &peers, SOURCES_PANEL_EVENT, "1");
        fire(&mut w, &peers, DETAIL_EVENT, "apps/x@2KPub");
        fire(&mut w, &peers, SUBJECT_EVENT, "2KPub");
        let st = state_of(&peers, &pid);
        assert_eq!(st.subject, "2KPub");
        assert_eq!(st.panel, "", "a browse arrives at a grid");
        assert_eq!(st.detail, "");
        assert_eq!(st.selected, "", "a selection names a publisher (R1)");
    }

    /// ⭐⭐ **The accounting view reads WIDER than the grid, and that is the
    /// point of it.** `B-79` took the person's own routes *out of the grid* —
    /// if they were also absent here, somebody who looked up a name would have
    /// nowhere at all to see that the address is in their profile.
    #[tokio::test]
    async fn where_these_come_from_lists_the_estate_and_the_routes_the_grid_does_not() {
        use crate::domain::apps::format::{AppCatalog as DeployedCatalog, AppEntry};
        use crate::domain::apps::sources::AppRoute;

        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // ⚠ **Real peer ids, because the store validates the path's peer
        // segment** — a catalog seeded at `/2KEstate/apps/...` is silently
        // dropped, and the fixture then measures an empty tree. (The origins
        // registry tolerates a made-up id because those rows live under MY
        // peer's own namespace; a foreign catalog does not.)
        let estate = Peers::new_direct().primary_peer_id().to_string();
        let looked_up = Peers::new_direct().primary_peer_id().to_string();
        // Order the assertions below can rely on: `list_origins` is peer-id
        // sorted, and `source_rows` groups by route before that.
        let (estate, looked_up) = (estate.as_str(), looked_up.as_str());

        // One publisher the deployment carries, one address the person went and
        // got, and two of the first publisher's apps cached in MY tree at
        // THEIR paths (core §1.4).
        crate::domain::content_site::origins::seed_deployment_origin(
            &peers,
            &pid,
            estate,
            "https://estate.example",
        );
        crate::domain::content_site::origins::set_origin(
            &peers,
            &pid,
            looked_up,
            "https://stranger.example",
        );
        let catalog = DeployedCatalog {
            entries: vec![
                AppEntry { id: "calculator".into(), ..Default::default() },
                AppEntry { id: "clock".into(), ..Default::default() },
            ],
        };
        peers.seed_write(
            &pid,
            paths::catalog_path(estate, paths::APPS_SET),
            catalog.to_entity(),
        );

        let w = AppWindow::new(1, pid.clone());
        let rows = w.source_rows(&peers);
        assert_eq!(
            rows.iter().map(|r| r.publisher.as_str()).collect::<Vec<_>>(),
            vec![pid.as_str(), estate, looked_up],
        );
        // ⚠ Measured against the GRID's own list in the same fixture, below.
        assert_eq!(rows[1].route, AppRoute::Deployment);
        assert_eq!(rows[1].held, 2, "what we hold from them, counted off the tree");
        assert_eq!(rows[2].route, AppRoute::Person);
        assert_eq!(rows[2].held, 0, "nothing fetched from an address nobody browsed yet");

        // …and the grid still shows only the estate — the `B-79` split, from
        // the other side, in the same fixture.
        let grid_publishers: Vec<String> =
            app_sources(&peers, &pid).into_iter().map(|(p, _)| p).collect();
        // ⭐ This profile's own tree **and** the estate — never the address
        // the person went and got, which is the `B-79` split; and never
        // without my own apps, which is the defect the accounting view found
        // (`sources_for`'s `Estate` arm).
        assert_eq!(grid_publishers, vec![pid.clone(), estate.to_string()]);
    }

    #[test]
    fn view_state_round_trips() {
        let s = AppViewState {
            selected: "games/chess".into(),
            filter: "games".into(),
            panel: "saves".into(),
            focus: "games/chess".into(),
            subject: "2KSomePublisher".into(),
            detail: "games/chess@2KSomePublisher".into(),
            publisher: "2KOtherPublisher".into(),
            layout: "list".into(),
        };
        assert_eq!(AppViewState::from_entity(&s.to_entity()), s);
        assert_eq!(s.to_entity().entity_type, APP_VIEW_TYPE);
    }

    /// ⭐ `B-257` U5: the layout is *Icons* unless the event says `list`, and any
    /// other word — a newer build's, a typo — is *Icons*, never a blank window.
    #[test]
    fn the_layout_is_icons_unless_the_event_says_list() {
        let mut st = AppViewState::default();
        assert_eq!(st.layout, "");
        st.apply_event(LAYOUT_EVENT, "list");
        assert_eq!(st.layout, "list");
        assert_eq!(AppViewState::from_entity(&st.to_entity()).layout, "list");
        st.apply_event(LAYOUT_EVENT, "mosaic");
        assert_eq!(st.layout, "");
        st.apply_event(LAYOUT_EVENT, "list");
        st.apply_event(FILTER_EVENT, "games");
        assert_eq!(st.layout, "list", "a filter keeps the layout");
    }

    /// ⭐ `B-257` U6: a word pressed on the details screen goes back to the
    /// list, filtered by it — the view is left, the layout kept.
    #[test]
    fn a_word_pressed_in_details_leaves_for_the_list_filtered_by_it() {
        let mut st = AppViewState { layout: "list".into(), ..AppViewState::default() };
        st.apply_event(DETAIL_EVENT, "games/war@2KPub");
        assert_eq!(st.panel, "detail");
        st.apply_event(DETAIL_TAG_EVENT, "tag:cards");
        assert_eq!((st.panel.as_str(), st.detail.as_str(), st.filter.as_str()), ("", "", "tag:cards"));
        assert_eq!(st.layout, "list");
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
        // ⭐ …and the same holds for `subject`, which is newer still: a window
        // persisted before browsing existed must come back on **its own
        // estate**, not on a publisher named by a field that was not there.
        assert_eq!(st.subject, "");
        assert_eq!(
            crate::domain::apps::sources::AppScope::from_subject(&st.subject),
            crate::domain::apps::sources::AppScope::Estate
        );
    }

    #[test]
    fn a_backup_reference_names_a_state_key_and_a_stamp() {
        assert_eq!(
            parse_backup_ref("chess-0123456789abcdef/1755630000000"),
            Some(("chess-0123456789abcdef", 1_755_630_000_000))
        );
        assert_eq!(parse_backup_ref("chess-0123456789abcdef"), None);
        assert_eq!(parse_backup_ref("chess-0123456789abcdef/not-a-stamp"), None);
        assert_eq!(parse_backup_ref("games/chess/1755630000000"), None, "a pre-S-1 set/id ref names nothing");
        assert_eq!(parse_backup_ref(""), None);
    }

    /// Drive backup → restore → delete through `handle_action` — the real entry
    /// point, not the helpers underneath it — because the panel's buttons are
    /// the only way a user reaches any of this.
    #[tokio::test]
    async fn a_save_can_be_snapshotted_rolled_back_and_the_snapshot_dropped() {
        use crate::domain::apps::format::AppSave;
        use crate::domain::apps::saves;

        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let a = AppWindow::apps_window_type();
        let mut w = (a.create)(1, &pid, &peers);

        const CHESS: &str = "chess-0123456789abcdef";
        let save_path = crate::app_paths::app_save_path(crate::app_paths::APP_ID, &pid, CHESS);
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
        fire(&mut w, &peers, SAVES_BACKUP_EVENT, CHESS);
        let backups = saves::list_backups(&peers, &pid, CHESS);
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
            &format!("{CHESS}/{stamp}"),
        );
        assert_eq!(
            AppSave::from_entity(&peers.get_entity(&pid, &save_path).unwrap()).state,
            "position-A",
            "restore must put the snapshot back over the live save"
        );
        // …and the snapshot is still there: restoring is a copy, not a move, so
        // it can be done twice.
        assert_eq!(
            saves::list_backups(&peers, &pid, CHESS).len(),
            1
        );

        fire(
            &mut w,
            &peers,
            SAVES_DROP_EVENT,
            &format!("{CHESS}/{stamp}"),
        );
        assert!(saves::list_backups(&peers, &pid, CHESS).is_empty());
        // Dropping a backup must not touch the live save — even when the live
        // save was restored FROM it and the two share one content blob.
        assert_eq!(
            AppSave::from_entity(&peers.get_entity(&pid, &save_path).unwrap()).state,
            "position-A",
            "deleting the snapshot must not take the live save's bytes with it"
        );
    }

    /// ⛔ **B-178, red first**: a link aims the window at a publisher while a
    /// chip is chosen in it. The aim wrote the whole state from its own read,
    /// and the chip was put back as it had been read.
    #[tokio::test]
    async fn an_aim_keeps_a_chip_chosen_while_it_is_applied() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = (AppWindow::apps_window_type().create)(1, &pid, &peers);
        let other = peers.writer_handle_for(&pid).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            other.put_detached(path.to_string(), AppViewState { filter: "games".into(), ..AppViewState::default() }.to_entity());
        });
        let target = crate::base::entity_ref::EntityRef::live("2KPublisher", "/app/application/catalog");
        assert_eq!(w.aim(&target, &peers), crate::shell::windowing::window::Aim::Aimed);
        assert!(raced.fired(), "the aim's write is not bound to what it read");
        let st = state_of(&peers, &pid);
        assert_eq!(st.subject, "2KPublisher", "the aim landed");
        assert_eq!(st.filter, "games", "a chip chosen meanwhile was written over");
    }

    /// ⛔ **B-178, red first**: something else selects an app while a filter
    /// chip's write is in flight. The state is one entity written whole, so the
    /// blind write put back the selection it had read: none.
    #[tokio::test]
    async fn a_selection_made_while_a_chip_is_pressed_is_kept() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut w = (AppWindow::apps_window_type().create)(1, &pid, &peers);
        let other = peers.writer_handle_for(&pid).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            let theirs = AppViewState { selected: "apps/calculator@2KPub".into(), ..AppViewState::default() };
            other.put_detached(path.to_string(), theirs.to_entity());
        });
        fire(&mut w, &peers, FILTER_EVENT, "games");
        assert!(raced.fired(), "the view state's write is not bound to what it read");
        let st = state_of(&peers, &pid);
        assert_eq!(st.filter, "games", "the chip landed");
        assert_eq!(st.selected, "apps/calculator@2KPub", "the selection made meanwhile was written over");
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

        // The publisher chip writes its own field and leaves the category's
        // (`B-133`) — and reaches the state at all: its arm sat behind a guard
        // that did not list it, and the browser was the first to notice.
        fire(&mut w, &peers, PUBLISHER_FILTER_EVENT, "2KSomePub");
        assert_eq!(read(&peers).publisher, "2KSomePub");
        fire(&mut w, &peers, PUBLISHER_FILTER_EVENT, "");
        assert_eq!(read(&peers).publisher, "");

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

        // ⭐ `B-146`: the search box and the debug toggle are SESSION-only —
        // no view-state write, so the persisted chip key is untouched and a
        // reload does not reopen the grid narrowed to a half-typed word.
        let before = peers.get_entity(&pid, &state_path).unwrap().content_hash;
        fire(&mut w, &peers, SEARCH_EVENT, "calc");
        fire(&mut w, &peers, DEBUG_EVENT, "1");
        assert_eq!(peers.get_entity(&pid, &state_path).unwrap().content_hash, before);
        assert_eq!(read(&peers).filter, "games", "a search ANDs with the chip, never replaces it");
    }

    /// `B-270` option C: a press is drawn until the store shows it — or shows
    /// anything else, which is somebody else's write and wins.
    #[test]
    fn a_pressed_selection_is_drawn_until_the_store_shows_it_or_moves_on() {
        let p = PressedSelection::default();
        let draw = |store: &str| {
            let mut s = store.to_string();
            p.resolve(&mut s);
            s
        };
        assert_eq!(draw("apps/war"), "apps/war", "nothing pressed: the store");
        p.press("".into());
        assert_eq!(draw("apps/war"), "", "Back, before the store has kept it");
        assert_eq!(draw("apps/war"), "", "…for as long as the store has not");
        assert_eq!(draw(""), "", "kept");
        assert_eq!(draw("apps/war"), "apps/war", "dropped once kept: a later write is the store's");
        p.press("apps/calc".into());
        assert_eq!(draw("apps/sketch"), "apps/sketch", "the store moved somewhere else: it wins");
        assert_eq!(draw("apps/war"), "apps/war", "and the press is gone");
        p.press("apps/war".into());
        assert_eq!(draw("apps/war"), "apps/war", "a press of what is there holds nothing");
        assert_eq!(draw(""), "", "…so the store is drawn as it moves");
    }

    /// `B-270` option C: what a running player is for. The same app from the same
    /// list keeps it whatever else the view holds; a panel mounts none; another
    /// app or another list replaces it.
    #[test]
    fn a_running_app_is_kept_by_what_it_is_for_and_nothing_else() {
        let open = |selected: &str, subject: &str| AppViewState {
            selected: selected.into(),
            subject: subject.into(),
            ..Default::default()
        };
        let id = player_identity(&open("apps/war", "")).expect("an open app mounts a player");
        let mut busy = open("apps/war", "");
        busy.filter = "games".into();
        busy.layout = "list".into();
        busy.publisher = "PUB".into();
        assert_eq!(player_identity(&busy).as_deref(), Some(id.as_str()), "the grid's own choices are not the player's");
        assert_ne!(player_identity(&open("apps/calc", "")).as_deref(), Some(id.as_str()));
        assert_ne!(player_identity(&open("apps/war", "PUB")).as_deref(), Some(id.as_str()), "the back button names the list");
        assert_eq!(player_identity(&open("", "")), None);
        for panel in ["saves", "help", "sources", "detail"] {
            let mut v = open("apps/war", "");
            v.panel = panel.into();
            assert_eq!(player_identity(&v), None, "{panel} mounts no player");
        }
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
        let keys: Vec<&str> = chips.iter().map(|c| c.key.as_str()).collect();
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

    /// ⛔⛔ **`B-78`'s gate: a de-dup key must distinguish every request it is
    /// asked to distinguish.**
    ///
    /// The shipped defect: `ensure_fetched` keyed the in-flight set on the SET
    /// alone, so publisher 1's §2 catalog took `games:application-catalog` and
    /// publishers 2..N returned early as *"already in flight"* — one fetch where
    /// five were due, with **no error, no 404, no ledger entry and no note**.
    /// A four-publisher federation listed zero apps while `list_origins`
    /// correctly returned all five.
    ///
    /// ⚠ **It escaped because `FetchWhat` was wasm-gated**, so no native test
    /// could reach a pure string function. The cfg is gone; this is the gate
    /// that replaces it.
    ///
    /// Falsified by reverting `key` to a single `scope` taken from the set:
    /// the publisher assertions red immediately.
    #[test]
    fn a_fetch_key_separates_publishers_and_joins_a_publishers_two_sets() {
        let (p, q) = ("PUBP", "PUBQ");

        // §2.4's catalog is ONE PER PUBLISHER: two sets must share a key, or
        // the convention's single mutable pointer is fetched twice per open…
        assert_eq!(
            FetchWhat::ApplicationCatalog.key(p, paths::GAMES_SET),
            FetchWhat::ApplicationCatalog.key(p, paths::APPS_SET),
            "one §2 catalog per publisher — the set must not be in this key"
        );
        // …and two PUBLISHERS must not.
        assert_ne!(
            FetchWhat::ApplicationCatalog.key(p, paths::APPS_SET),
            FetchWhat::ApplicationCatalog.key(q, paths::APPS_SET),
            "this is B-78: a publisher-blind key drops every publisher after the first"
        );

        // The deployed catalog is one per (publisher, set) — both axes matter.
        assert_ne!(
            FetchWhat::Catalog.key(p, paths::APPS_SET),
            FetchWhat::Catalog.key(q, paths::APPS_SET),
        );
        assert_ne!(
            FetchWhat::Catalog.key(p, paths::GAMES_SET),
            FetchWhat::Catalog.key(p, paths::APPS_SET),
        );

        // A bundle is one per (publisher, set, id) — all three.
        let b = |pub_: &str, set, id: &str| FetchWhat::Bundle(id.into()).key(pub_, set);
        assert_ne!(b(p, paths::APPS_SET, "chess"), b(q, paths::APPS_SET, "chess"));
        assert_ne!(b(p, paths::APPS_SET, "chess"), b(p, paths::GAMES_SET, "chess"));
        assert_ne!(b(p, paths::APPS_SET, "chess"), b(p, paths::APPS_SET, "checkers"));

        // ⚠ And no two KINDS may collide, which a shared scope makes possible:
        // an in-flight deployed catalog must not suppress a §2 catalog fetch.
        let all = [
            FetchWhat::Catalog.key(p, paths::APPS_SET),
            FetchWhat::ApplicationCatalog.key(p, paths::APPS_SET),
            b(p, paths::APPS_SET, "chess"),
        ];
        let uniq: std::collections::BTreeSet<&String> = all.iter().collect();
        assert_eq!(uniq.len(), all.len(), "three kinds, three keys: {all:?}");
    }

    #[test]
    fn app_sources_is_the_local_peer_alone_when_no_origins() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        assert_eq!(app_sources(&peers, &me), vec![(me.clone(), None)]);
        // And the per-set product is one row per set, not one per set per
        // nothing — `set_origins` must not emit an empty list for a plain dev
        // profile, which would render the empty state over a baked set.
        let rows = set_origins(&peers, &me);
        assert_eq!(rows.len(), paths::APP_SETS.len(), "{rows:?}");
        assert!(rows.iter().all(|r| r.apps_peer == me && r.origin.is_none()));
    }

    #[test]
    fn app_sources_lists_a_registered_foreign_origin() {
        use crate::domain::content_site::origins;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        origins::seed_deployment_origin(&peers, &me, "PUBPEER", "http://pub.example");
        assert_eq!(
            app_sources(&peers, &me),
            // ⭐ This profile's own tree first — ALWAYS, not only when the
            // deployment registered nobody (`apps::sources::sources_for`'s
            // `Estate` arm, and the defect a browser found) — then the
            // registered publisher with its own origin.
            vec![
                (me.clone(), None),
                ("PUBPEER".to_string(), Some("http://pub.example".to_string())),
            ]
        );
    }

    /// ⭐⭐⭐ **`B-79`'s behaviour change, through the real registry: resolving
    /// a name and pressing one button must NOT enlist a stranger's catalog —
    /// and must still let you look at it.**
    ///
    /// The defect this replaces was total and silent. `app_sources` read every
    /// row `list_origins` returned, and the Registry Browser's press writes one
    /// (`SOURCE_USER`), so **one click added a publisher's entire app catalog
    /// to the launcher permanently** — nothing said so and nothing could
    /// remove it. The operator met it from the other end: the site browser was
    /// full of entries after only one or two clicks.
    ///
    /// ⚠ **Both halves, in one fixture holding both kinds of row** — which is
    /// the live shape the instant somebody resolves a name on a federated
    /// deployment. A gate asserting only the exclusion passes for an
    /// implementation that filters everything (and so **empties** a launcher on
    /// the first press — same defect, opposite sign); one asserting only the
    /// browse passes for an implementation that filters nothing.
    ///
    /// Falsified by dropping the `source != SOURCE_USER` filter in
    /// `apps::sources::sources_for`: the first assertion reds with the stranger
    /// in the estate.
    #[test]
    fn a_hand_added_route_is_not_in_the_estate_and_is_still_browsable() {
        use crate::domain::apps::sources::AppScope;
        use crate::domain::content_site::origins;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();

        origins::seed_deployment_origin(&peers, &me, "PUBDEPLOYED", "http://estate.example");
        // ⭐ The REAL writer the Registry Browser's press uses — not a
        // hand-built `user`-marked entity. If `register_route` ever stops going
        // through `set_origin`, this gate stops measuring the press.
        origins::set_origin(&peers, &me, "PUBSTRANGER", "http://stranger.example");

        assert_eq!(
            app_sources(&peers, &me),
            // My own tree, then what the DEPLOYER registered — and never the
            // address the person went and got.
            vec![
                (me.clone(), None),
                ("PUBDEPLOYED".to_string(), Some("http://estate.example".to_string())),
            ],
            "a route somebody added by resolving a name is not an estate the deployer curated"
        );

        // …and the stranger is reachable by LOOKING at them, with their own
        // origin, so the browse can actually fetch the §2.4 catalog.
        assert_eq!(
            scoped_app_sources(&peers, &me, &AppScope::Publisher("PUBSTRANGER".into())),
            vec![("PUBSTRANGER".to_string(), Some("http://stranger.example".to_string()))],
        );
        // A browse is one publisher: the deployed one is NOT also listed while
        // looking at the stranger, which is what makes the heading honest.
        let rows = scoped_set_origins(&peers, &me, &AppScope::Publisher("PUBSTRANGER".into()));
        assert!(
            rows.iter().all(|r| r.apps_peer == "PUBSTRANGER"),
            "a browse must read one publisher's catalog: {rows:?}"
        );
        assert_eq!(rows.len(), paths::APP_SETS.len(), "one row per set, one publisher");
    }

    /// ⭐⭐ **An aim shows you a publisher and takes nothing** — the Feed
    /// window's own rule, arriving on the surface where the thing that would be
    /// taken is an app.
    ///
    /// Three claims, because each is a different way for this to go wrong:
    ///
    /// 1. the subject is set, so the window is actually pointed somewhere
    ///    (`Aim::Aimed` without it is the *"aim that quietly did nothing"* the
    ///    whole seam exists to prevent);
    /// 2. the **selection is cleared** — a `{set}/{id}@{publisher}` selection
    ///    carried into another publisher's catalog resolves to nothing, and an
    ///    unqualified legacy one resolves to a **different publisher's app of
    ///    the same id**, which is R1's defect through the back door;
    /// 3. ⛔ **nothing else is written**: no origin row, no follow. Browsing is
    ///    not taking, and the act that would take is §2.5's adoption record,
    ///    which does not exist.
    ///
    /// ⭐ Files' *Open with* opens the Apps window aimed at ONE release: that
    /// app runs, from that publisher (HOST-FILES §8, B-132).
    /// ⭐ `B-260`: an open link must not re-aim an Apps window that already
    /// holds a different app — read from the STORED state, because at boot a
    /// restored window has not mounted and holds no live document yet.
    #[test]
    fn an_aim_at_another_app_would_replace_the_one_this_window_holds() {
        use crate::shell::windowing::window::{Aim, WindowView};
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let f = AppWindow::apps_window_type();
        let mut w = (f.create)(1, &me, &peers);
        let editor = crate::base::entity_ref::EntityRef::live("PUBPEER", "/app/application/releases/code-editor/ab12");
        let chess = crate::base::entity_ref::EntityRef::live("PUBPEER", "/app/application/releases/chess/cd34");
        assert!(!w.aim_would_replace(&editor, &peers), "an empty window replaces nothing");
        assert_eq!(w.aim(&editor, &peers), Aim::Aimed);
        assert!(!w.aim_would_replace(&editor, &peers), "aimed at the same app again: nothing replaced");
        assert!(w.aim_would_replace(&chess, &peers), "a different app would replace the one it holds");
    }

    #[test]
    fn aiming_the_apps_window_at_a_release_runs_that_app() {
        use crate::shell::windowing::window::{Aim, WindowView};
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let f = AppWindow::apps_window_type();
        let mut w = (f.create)(1, &me, &peers);
        let state_path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &me, 1);
        let target = crate::base::entity_ref::EntityRef::live("PUBPEER", "/app/application/releases/code-editor/ab12");
        assert_eq!(w.aim(&target, &peers), Aim::Aimed);
        let st = AppViewState::from_entity(&peers.get_entity(&me, &state_path).unwrap());
        assert_eq!((st.subject.as_str(), st.selected.as_str()), ("PUBPEER", "code-editor@PUBPEER"));
        // Not an app id: pointed at the publisher, nothing run.
        let bad = crate::base::entity_ref::EntityRef::live("PUBPEER", "/app/application/releases/Not An Id/ab12");
        assert_eq!(w.aim(&bad, &peers), Aim::Aimed);
        let st = AppViewState::from_entity(&peers.get_entity(&me, &state_path).unwrap());
        assert_eq!(st.selected, "");
        // `?open=app:<id>` (B-134): my own peer is MY LIST — the estate, and a
        // bare id `Launcher::find` resolves against whoever carries it.
        let mine = crate::base::entity_ref::EntityRef::live(me.clone(), "/app/application/releases/sudoku");
        assert_eq!(w.aim(&mine, &peers), Aim::Aimed);
        let st = AppViewState::from_entity(&peers.get_entity(&me, &state_path).unwrap());
        assert_eq!((st.subject.as_str(), st.selected.as_str()), ("", "sudoku"));
    }

    #[test]
    fn aiming_the_apps_window_at_a_publisher_takes_nothing_from_them() {
        use crate::shell::windowing::window::{Aim, WindowView};
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let f = AppWindow::apps_window_type();
        let mut w = (f.create)(1, &me, &peers);

        // A returning person's state: an app open, a chip chosen.
        let state_path =
            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &me, 1);
        peers.seed_write(
            &me,
            state_path.clone(),
            AppViewState {
                selected: "games/chess".into(),
                filter: "games".into(),
                ..Default::default()
            }
            .to_entity(),
        );

        let before = crate::domain::content_site::origins::list_origins(&peers, &me);
        let target = crate::domain::open_target::directory(
            "PUBPEER",
            crate::domain::open_target::viewers()
                .iter()
                .find(|v| v.window_type == crate::domain::open_target::APPS)
                .unwrap(),
        );
        assert_eq!(w.aim(&target, &peers), Aim::Aimed);

        let st = AppViewState::from_entity(&peers.get_entity(&me, &state_path).unwrap());
        assert_eq!(st.subject, "PUBPEER", "the window is pointed at the publisher");
        assert_eq!(st.selected, "", "a selection names a publisher and does not travel");
        assert_eq!(st.filter, "games", "the chip is the person's and is kept");

        assert_eq!(
            crate::domain::content_site::origins::list_origins(&peers, &me),
            before,
            "an aim must not register anything — the PRESS registers the route, and that \
             is a different act in a different window"
        );
        assert!(
            !crate::domain::feed::feed_follows::is_following(&peers, &me, "PUBPEER"),
            "browsing somebody's apps is not following them"
        );
    }

    /// The two refusals, which are **different facts** and must not collapse
    /// (`AP40`): an address belonging to another convention, and one of ours
    /// that names nobody.
    #[test]
    fn an_aim_refuses_another_conventions_address_and_an_anonymous_one() {
        use crate::shell::windowing::window::{Aim, WindowView};
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let f = AppWindow::apps_window_type();
        let mut w = (f.create)(1, &me, &peers);

        assert_eq!(
            w.aim(&crate::domain::open_target::feed("PUBPEER"), &peers),
            Aim::NotMine,
            "a feed head is the Feed window's address, not ours"
        );
        assert_eq!(
            w.aim(&crate::domain::open_target::site_directory("PUBPEER"), &peers),
            Aim::NotMine
        );
        assert!(
            matches!(
                w.aim(&crate::base::entity_ref::EntityRef::live("", "/app/application"), &peers),
                Aim::Unusable(_)
            ),
            "a catalog is somebody's; an address naming no publisher cannot be opened"
        );
        // ⚠ And a refusal writes nothing — including no subject, which would
        // leave the window browsing a publisher it refused to open.
        let st = AppViewState::from_entity(
            &peers
                .get_entity(
                    &me,
                    &crate::app_paths::window_state_path(crate::app_paths::APP_ID, &me, 1),
                )
                .unwrap_or_else(|| AppViewState::default().to_entity()),
        );
        assert_eq!(st.subject, "");
    }

    /// ⭐ **The way back out of a browse** — and what it does and does not take
    /// with it. Driven through `handle_action`, the real entry point, because
    /// the back button is the only way a person reaches this.
    #[test]
    fn the_way_back_leaves_the_browse_and_keeps_the_persons_own_chip() {
        use crate::shell::windowing::window::WindowView;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let f = AppWindow::apps_window_type();
        let mut w = (f.create)(1, &me, &peers);
        let state_path =
            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &me, 1);
        peers.seed_write(
            &me,
            state_path.clone(),
            AppViewState {
                selected: "games/chess@PUBPEER".into(),
                filter: "games".into(),
                subject: "PUBPEER".into(),
                ..Default::default()
            }
            .to_entity(),
        );

        w.handle_action(
            &Action::WindowEvent {
                window_id: 1,
                event: SUBJECT_EVENT.to_string(),
                value: String::new(),
            },
            &peers,
        );

        let st = AppViewState::from_entity(&peers.get_entity(&me, &state_path).unwrap());
        assert_eq!(st.subject, "", "back to this profile's own estate");
        assert_eq!(
            st.selected, "",
            "the open app was THEIRS — carrying the selection home resolves it against \
             whoever sorts first (R1)"
        );
        assert_eq!(st.filter, "games", "the chip is the person's own and survives");
    }

    /// ⭐⭐ **`B-76`'s whole subject: with N registered origins the launcher
    /// must source from N publishers, not one.**
    ///
    /// Falsified by restoring the old body (`return` the first foreign origin):
    /// reds with one publisher where three are declared.
    ///
    /// ⚠ The ids are REAL generated peer-ids rather than labels, because
    /// `list_origins` returns them peer-id sorted and a test that asserts an
    /// order has to use values that sort the way production's do.
    #[test]
    fn every_registered_publisher_is_a_source_in_peer_id_order() {
        use crate::domain::content_site::origins;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();

        let mut declared: Vec<String> =
            (0..3).map(|_| Peers::new_direct().primary_peer_id().to_string()).collect();
        for p in &declared {
            origins::seed_deployment_origin(&peers, &me, p, &format!("http://{p}.example"));
        }
        declared.sort();

        // ⚠ `skip(1)`: row 0 is this profile's own tree, which is always
        // first and has no origin (`sources_for`'s `Estate` arm).
        let got: Vec<String> =
            app_sources(&peers, &me).into_iter().skip(1).map(|(p, _)| p).collect();
        assert_eq!(got, declared, "every declared publisher, in peer-id order");

        // Each one keeps its OWN origin — the hop that "fetches the right bytes
        // from the wrong host" if the publisher is read off the wrong row.
        for (publisher, origin) in app_sources(&peers, &me).into_iter().skip(1) {
            assert_eq!(origin.as_deref(), Some(format!("http://{publisher}.example").as_str()));
        }

        // The per-set product: every set x every publisher, so a profile
        // holding the DEPLOYED shape still finds each publisher's per-set
        // catalog. (The §2 arm collapses the publisher axis itself.)
        let rows = set_origins(&peers, &me);
        // +1 publisher per set: this profile's own tree.
        assert_eq!(rows.len(), paths::APP_SETS.len() * (declared.len() + 1), "{rows:?}");
        for set in paths::APP_SETS {
            let for_set: Vec<&str> = rows
                .iter()
                .filter(|r| r.set == *set)
                .map(|r| r.apps_peer.as_str())
                .collect();
            let mut want = vec![me.as_str()];
            want.extend(declared.iter().map(String::as_str));
            assert_eq!(for_set, want);
        }
    }

    /// **The re-key gate for the Apps surface. Its PRECONDITION is the test.**
    ///
    /// Incident, 2026-09-05, found on a real deployment after a domain re-keyed:
    /// the home and content-site surfaces healed and Apps never did, because
    /// `peer_supersession::resolve` had two call sites and both were in
    /// `views/content_site/model.rs`.
    ///
    /// ## ⚠⚠ What this gate covered, and what it covers NOW — say which (`B-76`)
    ///
    /// It was built around `app_source`'s **preference for a publisher whose
    /// catalog we already hold**: the production profile held the OLD peer's
    /// catalog, which made the dead peer look like the stable choice and kept it
    /// winning, because the live peer could only earn a catalog by being fetched
    /// and the fetch was what the heuristic refused to make. Warming the
    /// retired peer's catalog was what made the gate real rather than theatre.
    ///
    /// ⛔ **That preference is GONE** — the launcher lists every declared
    /// publisher, so nothing is out-ranked and nothing is self-reinforcing. ⇒
    /// **the mechanism this gate was cut against is no longer expressible, and
    /// that is coverage lost, not coverage fixed.** What survives is the
    /// property underneath it, which is the one that actually failed in
    /// production: `list_origins` must resolve supersession, or a retired
    /// publisher is **listed**.
    ///
    /// ⭐ **The warming is kept deliberately**, and it now asserts something
    /// slightly different and still worth asserting: *holding a retired
    /// publisher's catalog does not resurrect it*. That is the guard against
    /// anyone reintroducing a hold-based preference, which is the only way the
    /// original incident comes back.
    ///
    /// Falsified: revert `list_origins` to return `list_origins_raw` and this
    /// reds with the retired publisher in the list.
    #[test]
    fn a_rekeyed_domain_stops_serving_apps_from_the_retired_publisher() {
        use crate::domain::content_site::origins;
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
        origins::seed_deployment_origin(&peers, &me, retired, "http://old.example");
        origins::seed_deployment_origin(&peers, &me, live, "http://new.example");

        // THE PRECONDITION. A returning profile holds the retired publisher's
        // catalog and nothing else — the stale copy the heuristic reads as
        // "stable". Written through the `WriterHandle`, which is the same path
        // `foreign_cache::ensure_current` uses to land a fetched catalog, so the
        // fixture reproduces the profile rather than approximating it.
        peers
            .writer_handle_for(&me)
            .expect("direct arm always has a writer")
            .put_detached(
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

        crate::adapters::storage::peer_supersession::set_all(
            [(retired.to_string(), live.to_string())].into_iter().collect(),
        );

        let sources = app_sources(&peers, &me);
        crate::adapters::storage::peer_supersession::set_all(Default::default());

        assert_eq!(
            // Row 0 is this profile's own tree, always (`sources_for`).
            sources,
            vec![
                (me.clone(), None),
                (live.to_string(), Some("http://new.example".to_string())),
            ],
            "the Apps surface is still sourcing from the RETIRED publisher after a \
             re-key. This is the production incident: the retired peer is still in the \
             list, so every window-open asks it for a catalog it no longer serves, and \
             its stale apps are still on the grid under a key that is dead."
        );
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

    /// ⭐ `B-257` chunk 2: **running an app from a publisher the person never
    /// added lists THAT app, not the catalog** (`B-79`: looking is not
    /// adopting), and *Remove from My apps* takes it out again. An app of a
    /// publisher already on the list is listed by its publisher, so it is not
    /// offered for removal.
    #[tokio::test]
    async fn a_ran_app_is_listed_alone_and_removing_it_takes_only_it() {
        use crate::domain::apps::format::{AppBundle, AppCatalog as DeployedCatalog, AppEntry};
        use crate::domain::apps::sources::AppScope;
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // A real peer id: the store refuses a write under a path that names no peer.
        let stranger = Peers::new_direct().primary_peer_id().to_string();
        let stranger = stranger.as_str();
        let entry = |id: &str| AppEntry { id: id.into(), name: id.into(), ..Default::default() };
        // A stranger's catalog, cached in MY tree at THEIR paths, as a browse leaves it.
        let catalog = DeployedCatalog { entries: vec![entry("chess"), entry("go"), entry("war")] };
        for e in &catalog.entries {
            peers.seed_write(&me, paths::bundle_path(stranger, paths::APPS_SET, &e.id), AppBundle::new("<!doctype html>").to_entity());
        }
        peers.seed_write(&me, paths::catalog_path(stranger, paths::APPS_SET), catalog.to_entity());
        crate::domain::content_site::origins::set_origin(&peers, &me, stranger, "http://stranger.example");

        let ids = |l: &crate::domain::apps::launcher::Launcher| {
            l.apps.iter().filter(|a| a.publisher == stranger).map(|a| a.id.clone()).collect::<Vec<_>>()
        };
        let (_, before) = scoped_launcher(&peers, &me, &AppScope::Estate);
        assert!(ids(&before).is_empty(), "looked up, never run: nothing of theirs is listed");
        let (_, browsing) = scoped_launcher(&peers, &me, &AppScope::Publisher(stranger.into()));
        assert_eq!(ids(&browsing).len(), 3, "browsing reads the whole catalog");

        crate::domain::apps::ran::record(&peers.folder_peer(&me), stranger, "go", 1);
        let (origins, after) = scoped_launcher(&peers, &me, &AppScope::Estate);
        assert_eq!(ids(&after), vec!["go".to_string()], "the ran app, and only it");
        assert!(
            origins.iter().any(|o| o.apps_peer == stranger && o.origin.as_deref() == Some("http://stranger.example")),
            "its catalog is kept current from its address: {origins:?}"
        );
        assert!(listed_only_as_ran(&peers, &me, stranger, "go"));
        assert!(!listed_only_as_ran(&peers, &me, stranger, "war"), "never ran");

        // Added publisher: the app is listed by its publisher, not offered for removal.
        crate::domain::apps::added::add(&peers.folder_peer(&me), stranger, 2, None);
        assert!(!listed_only_as_ran(&peers, &me, stranger, "go"));
        crate::domain::apps::added::remove(&peers.folder_peer(&me), stranger);

        crate::domain::apps::ran::remove(&peers.folder_peer(&me), stranger, "go");
        let (_, removed) = scoped_launcher(&peers, &me, &AppScope::Estate);
        assert!(ids(&removed).is_empty(), "removed from My apps");
    }
}
