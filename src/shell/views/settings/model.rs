//! Settings model — typed accessor for the global settings entity.
//!
//! Architecture:
//!
//! - Settings state is **global** (single entity at
//!   `app/entity-browser/settings/ui`). Multiple Settings window
//!   instances share it.
//! - The model holds **no in-memory state**. Every action does
//!   read-modify-write directly against the tree; render reads from
//!   the tree. An in-memory mirror would go stale when another
//!   Settings window writes the shared path. Subscription would solve
//!   that but isn't worth the wiring for three trivial fields.
//! - Pull-based render: `render_output(&self, peers: &Peers)`
//!   reads the tree on demand. The renderer still receives a pure
//!   [`SettingsOutput`](super::output::SettingsOutput).
//!
//! No web-sys, no DOM imports.

use entity_entity::Entity;
use crate::adapters::entity::peers::Peers;

use crate::shell::windowing::window::WindowId;

use super::output::{
    LanguageOption, PeerOption, SessionSettings, SettingsOutput, SiteAppearanceOption,
    TargetOption, ThemeOption,
};
use crate::shell::session_config::{self, BootSurface};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// Tree path stem (under `app/{app-id}/settings/`) where the global
/// settings entity lives.
pub const SETTINGS_PATH: &str = "ui";

/// The global settings entity's full path for a peer.
///
/// Free function because **the Settings window is not the only reader.** The
/// app tier reads this entity every frame for the window arrangement, and the
/// taskbar's arrangement button writes it with no Settings window open at all —
/// so the path cannot live only on a window-scoped model. One spelling, here;
/// `SettingsModel` uses it too.
pub fn state_path_for(peer_id: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, peer_id, SETTINGS_PATH)
}

/// Read the global settings state, defaults if it is not there yet.
pub fn read_state_for(peers: &Peers, peer_id: &str) -> SettingsState {
    peers
        .get_entity(peer_id, &state_path_for(peer_id))
        .map(|e| SettingsState::from_entity(&e))
        .unwrap_or_default()
}

/// ⭐ **Change the settings over what was read** (`B-178`). Every setter
/// writes the WHOLE record, so each goes through here: a record another window
/// wrote meanwhile is re-read and `f` runs again on it, so `f` must SET a
/// value, never invert one (a toggle decides from what its window shows). ⛔
/// `B-161`: a record held and not read yet is left alone. Answers whether the
/// write was taken, so a live apply (theme, locale) follows only a kept choice.
/// ⭐ **The app theme, set** — the one road for Settings' *App theme* and the Theme Editor's *Use this theme*.
pub fn set_app_theme(peers: &Peers, peer_id: &str, value: &str) {
    let v = value.to_string();
    if change_state(peers, peer_id, move |state| state.theme = v.clone()) {
        // Recolor the live page + mirror the choice for next boot. The tree
        // write above is the durable record; this is the appearance side.
        crate::base::theme_tokens::apply_and_persist(value);
    }
}

fn change_state(peers: &Peers, peer_id: &str, f: impl Fn(&mut SettingsState) + 'static) -> bool {
    let written = peers.rewrite(peer_id, state_path_for(peer_id), move |now| {
        let mut state = now.map(SettingsState::from_entity).unwrap_or_default();
        f(&mut state);
        Some(state.to_entity())
    });
    matches!(written, crate::adapters::entity::peers::Rewrite::Wrote | crate::adapters::entity::peers::Rewrite::Sent)
}

/// Set *Site appearance* from outside a Settings window — the Site Browser's own choice of it (one setting, two
/// faces). As [`set_app_theme`]: the tree is the record, `apply_site_appearance` the look.
pub fn set_site_appearance(peers: &Peers, peer_id: &str, value: &str) {
    if !crate::base::theme_tokens::is_valid_site_appearance(value) {
        return;
    }
    let v = value.to_string();
    if change_state(peers, peer_id, move |state| state.site_appearance = v.clone()) {
        crate::base::theme_tokens::apply_site_appearance(value);
    }
}

/// Every *Site appearance* choice, the person's own site themes among them: `(value, label, selected)`.
pub fn site_appearance_options(peers: &Peers, peer_id: &str) -> Vec<(String, String, bool)> {
    let current = read_state_for(peers, peer_id).site_appearance;
    let own: Vec<(String, String)> =
        crate::shell::user_site_themes::list(peers).into_iter().map(|t| (t.name, t.title)).collect();
    crate::base::theme_tokens::site_appearance_choices(&own)
        .into_iter()
        .map(|(v, l)| {
            let on = v == current;
            (v, l, on)
        })
        .collect()
}

/// Set the tiled mode's arrangement from outside a Settings window.
///
/// ⚠ **Read-modify-write of the WHOLE entity**, which is what every other
/// setter here does and is only safe because the read is from the live tree
/// rather than from a cached struct (see this module's header). A caller that
/// held a `SettingsState` across a frame and wrote it back would clobber any
/// other field changed meanwhile.
pub fn set_tile_preset(peers: &Peers, peer_id: &str, key: &str) {
    let key = crate::shell::windowing::tiling::TilePreset::from_key(key).key().to_string();
    change_state(peers, peer_id, move |state| state.tile_preset = key.clone());
}

/// ⭐ **Set the notification bell's mode from outside a Settings window** — the drop-down's switch (toolset model §6b
/// item 1: one setting, two faces). A SET, never a flip, so a record another face wrote meanwhile is not undone.
pub fn set_notice_bell(peers: &Peers, peer_id: &str, mode: crate::base::notice_record::BellMode) {
    change_state(peers, peer_id, move |state| state.notice_bell = mode);
}

/// ⭐ **Pop-ups on or off from outside a Settings window** — the drop-down's switch. A SET, never a flip.
pub fn set_notice_popups(peers: &Peers, peer_id: &str, on: bool) {
    change_state(peers, peer_id, move |state| state.notice_popups = on);
}

/// Persisted settings state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsState {
    pub theme: String,
    /// The UI locale id (BCP-47, e.g. `"en"`). Drives `lang`/`dir` and (from
    /// P1) which message catalog `t()` resolves against. Validated against the
    /// locale roster on apply; an unknown id falls back to `en`
    /// ([`crate::i18n::resolve`]).
    pub language: String,
    /// How the Content Site overlay is colored, independent of `theme` (the
    /// chrome theme). One of: `"site"` (the overlay's own palette — default),
    /// `"system"` (follow the chrome theme), or a registered theme name (strict
    /// override). See [`crate::base::theme_tokens::site_appearance_catalog`].
    pub site_appearance: String,
    pub auto_connect: bool,
    pub show_inspector: bool,
    /// Single-instance ("immutable") windows: when on, opening a window type
    /// that's already open for the same peer focuses the existing window
    /// instead of spawning a duplicate. Off by default (preserves the
    /// historical multi-instance behavior).
    pub singleton_windows: bool,
    /// ⭐ **Show the top bar's warning bars** (operator 12-18: *"if we think it's something we would want, you add the
    /// setting, default it to what we want, and allow the user to change it"*). **On by default.** Off hides every
    /// bar across the top of the page (`data-top-bar`); each one is still a standing entry in the notification
    /// centre for as long as it holds (model §6), so nothing is lost by turning them off.
    pub top_banners: bool,
    /// ⭐ **The command palette** — Alt+K and its top-bar button. **On by default** (same ruling). Off: the key does
    /// nothing and the button is hidden. The User Guide's steps still run: they use the palette's runner, not its face.
    pub command_palette: bool,
    /// ⭐ **The notification bell's mode** (operator 12-18 (d); toolset model §6b item 1): count · dot · mute.
    /// **Count by default** — what the bell did before there was a choice. One field, two faces: Settings →
    /// Notifications and the drop-down's own switch both write it ([`set_notice_bell`]). Mute hides the mark only;
    /// every notification is still listed.
    pub notice_bell: crate::base::notice_record::BellMode,
    /// ⭐ **Pop-ups** (operator 12-19 (f): *"make it a setting"*): a counted notification also shows a small card in
    /// the corner for a few seconds — what Windows calls a *banner*. **Off by default**: the bell and its list are
    /// the notification; a pop-up is what a person turns on, and what they turn off to be left alone (*do not
    /// disturb*). One field, two faces: Settings → Notifications and the drop-down's switch.
    pub notice_popups: bool,
    /// Re-open the previous session's windows at boot
    /// ([`crate::shell::app::EntityApp::restore_windows`]).
    ///
    /// ⭐ **ON by default, and the default came with the option.** The operator
    /// asked for both halves in one breath: *"maybe that's a setting too, maybe
    /// defaults it's on, but if a user just wants to every time they come, they
    /// get a fresh clean slate, that's an option as well."*
    ///
    /// ⚠⚠ **`true` is the right ABSENT value and that is the opposite of this
    /// struct's usual rule.** Every other bool here defaults to the historical
    /// behaviour, because an absent field must not change what an existing
    /// profile does. This one defaults to the NEW behaviour on purpose: the
    /// historical behaviour is *"your windows vanish on reload"*, which is the
    /// defect, and a returning profile has no stored value to honour. So the
    /// absent case is a deliberate behaviour change for existing profiles —
    /// toward the thing they were reporting as broken — rather than an
    /// accidental one.
    ///
    /// ⚠ Off does **not** stop the index being written. The preference changes
    /// what boot *does*, never what is *recorded*, so turning it back on gives
    /// you the session you had rather than an empty one.
    pub restore_windows: bool,
    /// The status bar's live performance gauges (`DESIGN-2026-09-16`).
    ///
    /// **On by default, and off is a real off:** this does not hide a gauge
    /// that is still being computed — it drops the frame path's `MonitorHold`
    /// (`EntityApp::status_gauge_hold`), so the sampler goes dormant and the
    /// bar degrades to the three counts by the same route it takes when nobody
    /// has ever opened the System Monitor. A moving bar is not to everyone's
    /// taste and this is the escape hatch; a switch that still charged you for
    /// the sampling would be the wrong one.
    pub status_gauges: bool,
    /// How the window area arranges its windows
    /// ([`crate::shell::windowing::windowing_mode::WindowingMode`]) — stored as the mode's stable
    /// key.
    ///
    /// **A preference, not an instruction.** A narrow viewport overrides it
    /// unconditionally (`windowing_mode::effective`), so this is what the
    /// person asked for and not necessarily what is on screen. Stored as text
    /// rather than as the enum so that a value written by another build decodes
    /// to the mode that always works instead of failing the whole settings
    /// entity.
    pub windowing_mode: String,
    /// Which named arrangement the **tiled** mode uses
    /// ([`crate::shell::windowing::tiling::TilePreset`]) — stored as the preset's stable key.
    ///
    /// A second value rather than four more `windowing_mode` variants, because
    /// it answers a different question: the mode says *how many windows are on
    /// screen*, the preset says *how the surface is divided between them*. One
    /// enum spelling `tiled-columns`/`tiled-rows`/… would make
    /// `one_at_a_time()` and `wants_taskbar()` match on four values each to
    /// learn nothing new.
    ///
    /// **Read in every mode and used in one.** It is stored (and shown in
    /// Settings) even while `stack` is in force, so switching to tiled lands on
    /// the arrangement last chosen rather than resetting.
    pub tile_preset: String,
    /// Where a newly-opened window appears in every list of windows
    /// ([`crate::shell::windowing::window_order::NewWindowAt`]) — stored as the stable key.
    ///
    /// ⚠ **A PRESENTATION preference, and nothing else is derived from it.** It
    /// orders the scrolling column, the scrolling row, the taskbar's buttons,
    /// the Open Windows list, an arrangement's tiles and the automatic fill —
    /// all of which are *views* of a window set this value cannot change. In
    /// particular it is not a durable sequence: spawn order lives in
    /// `WindowManager::windows` and nothing here can reorder it, so flipping
    /// this cannot move a window between desks or change which window a
    /// remembered size belongs to.
    ///
    /// **Read in every mode**, like `tile_preset`, because four of the six
    /// surfaces it orders exist in more than one mode.
    pub new_window_at: String,
}

/// Running in the desktop app's window (Tauri) — the one host fact the windowing default reads.
fn desktop_app() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        crate::adapters::desktop::tauri_ipc::is_tauri()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            language: crate::i18n::DEFAULT.into(),
            site_appearance: "site".into(),
            auto_connect: false,
            show_inspector: true,
            singleton_windows: false,
            top_banners: true,
            command_palette: true,
            notice_bell: crate::base::notice_record::BellMode::default(),
            notice_popups: false,
            // ON — see the field's note on why this one defaults to the NEW
            // behaviour while every other bool here defaults to the old.
            restore_windows: true,
            status_gauges: true,
            // Today's surface in a browser; the desktop app opens on Desks (`B-474`). Either is then the person's.
            windowing_mode: crate::shell::windowing::windowing_mode::WindowingMode::default_for(desktop_app()).key().into(),
            tile_preset: crate::shell::windowing::tiling::TilePreset::default().key().into(),
            // The shipped behaviour of the one surface that had an opinion —
            // the scrolling column put the newest window at the top.
            new_window_at: crate::shell::windowing::window_order::NewWindowAt::default().key().into(),
        }
    }
}

impl SettingsState {
    pub fn from_entity(entity: &Entity) -> Self {
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let map = match value.as_map() {
            Some(m) => m,
            None => return Self::default(),
        };

        let mut state = Self::default();
        for (k, v) in map {
            match k.as_text() {
                Some("theme") => {
                    if let Some(s) = v.as_text() {
                        state.theme = s.to_string();
                    }
                }
                Some("language") => {
                    if let Some(s) = v.as_text() {
                        state.language = s.to_string();
                    }
                }
                Some("site_appearance") => {
                    if let Some(s) = v.as_text() {
                        state.site_appearance = s.to_string();
                    }
                }
                Some("auto_connect") => {
                    if let Some(b) = v.as_bool() {
                        state.auto_connect = b;
                    }
                }
                Some("show_inspector") => {
                    if let Some(b) = v.as_bool() {
                        state.show_inspector = b;
                    }
                }
                Some("singleton_windows") => {
                    if let Some(b) = v.as_bool() {
                        state.singleton_windows = b;
                    }
                }
                Some("top_banners") => {
                    if let Some(b) = v.as_bool() {
                        state.top_banners = b;
                    }
                }
                Some("command_palette") => {
                    if let Some(b) = v.as_bool() {
                        state.command_palette = b;
                    }
                }
                Some("notice_bell") => {
                    if let Some(s) = v.as_text() {
                        state.notice_bell = crate::base::notice_record::BellMode::from_key(s);
                    }
                }
                Some("notice_popups") => {
                    if let Some(b) = v.as_bool() {
                        state.notice_popups = b;
                    }
                }
                Some("restore_windows") => {
                    if let Some(b) = v.as_bool() {
                        state.restore_windows = b;
                    }
                }
                Some("status_gauges") => {
                    if let Some(b) = v.as_bool() {
                        state.status_gauges = b;
                    }
                }
                Some("windowing_mode") => {
                    if let Some(s) = v.as_text() {
                        // Normalize through the enum: an unknown key becomes
                        // `stack` here rather than reaching the renderer as a
                        // string nothing matches.
                        state.windowing_mode =
                            crate::shell::windowing::windowing_mode::WindowingMode::from_key(s).key().into();
                    }
                }
                Some("tile_preset") => {
                    if let Some(s) = v.as_text() {
                        // Normalized through the enum for the same reason as
                        // the mode above: an unknown key becomes the default
                        // here rather than reaching the layout as a string
                        // nothing matches.
                        state.tile_preset = crate::shell::windowing::tiling::TilePreset::from_key(s).key().into();
                    }
                }
                Some("new_window_at") => {
                    if let Some(s) = v.as_text() {
                        // Normalized through the enum, same reason as the two
                        // above. ⚠ An entity written by a build that predates
                        // this field simply has no `new_window_at` key, so the
                        // `Default` above stands — which is the behaviour that
                        // build shipped, so an older profile reads as unchanged.
                        state.new_window_at =
                            crate::shell::windowing::window_order::NewWindowAt::from_key(s).key().into();
                    }
                }
                _ => {}
            }
        }
        state
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "theme" => entity_ecf::text(&self.theme),
            "language" => entity_ecf::text(&self.language),
            "site_appearance" => entity_ecf::text(&self.site_appearance),
            "auto_connect" => entity_ecf::bool_val(self.auto_connect),
            "show_inspector" => entity_ecf::bool_val(self.show_inspector),
            "singleton_windows" => entity_ecf::bool_val(self.singleton_windows),
            "restore_windows" => entity_ecf::bool_val(self.restore_windows),
            "top_banners" => entity_ecf::bool_val(self.top_banners),
            "command_palette" => entity_ecf::bool_val(self.command_palette),
            "notice_bell" => entity_ecf::text(self.notice_bell.key()),
            "notice_popups" => entity_ecf::bool_val(self.notice_popups),
            "status_gauges" => entity_ecf::bool_val(self.status_gauges),
            "windowing_mode" => entity_ecf::text(&self.windowing_mode),
            "tile_preset" => entity_ecf::text(&self.tile_preset),
            "new_window_at" => entity_ecf::text(&self.new_window_at)
        });
        Entity::new("app/state/setting", data).unwrap()
    }
}

/// Settings model — stateless typed accessor.
#[derive(Debug)]
pub struct SettingsModel {
    window_id: WindowId,
    peer_id: String,
}

impl SettingsModel {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self { window_id, peer_id }
    }

    /// Resolve the global settings path for this peer.
    fn state_path(&self, _peers: &Peers) -> String {
        state_path_for(&self.peer_id)
    }

    /// Ensure the global settings entity exists in the tree (writes
    /// defaults if absent). First render falls back to
    /// `SettingsState::default()` until the seed round-trips.
    ///
    /// Arm split matters here: on the Worker arm (the browser's durable
    /// default) **the cache mirror may be unseeded at window create** — a
    /// `get_entity` miss does NOT mean absent, and the old
    /// get-then-`dispatch_write` here silently overwrote persisted settings
    /// with defaults on every fresh Settings spawn (the chrome theme reset
    /// to "dark" after a reload — caught by e2e Phase 26.8). The arm-split
    /// that fixes it — and the whole clobber rationale — now lives on
    /// [`Peers::seed_state_if_absent`], the shared helper this delegates to
    /// (the same shape every window model's `ensure_state_in_tree` uses).
    pub fn ensure_state(&self, peers: &Peers) {
        let path = self.state_path(peers);
        peers.seed_state_if_absent(
            &self.peer_id,
            path,
            SettingsState::default().to_entity(),
            "settings",
        );
    }

    fn read_state(&self, peers: &Peers) -> SettingsState {
        let path = self.state_path(peers);
        peers
            .get_entity(&self.peer_id, &path)
            .map(|e| SettingsState::from_entity(&e))
            .unwrap_or_default()
    }

    fn change(&self, f: impl Fn(&mut SettingsState) + 'static, peers: &Peers) -> bool {
        change_state(peers, &self.peer_id, f)
    }

    // -- Action methods (read-modify-write directly to tree) --

    pub fn set_theme(&self, value: &str, peers: &Peers) {
        set_app_theme(peers, &self.peer_id, value);
    }

    /// Set the UI locale. Mirrors [`set_theme`](Self::set_theme): the tree
    /// write is the durable record, `i18n::apply` drives `lang`/`dir` live +
    /// mirrors the choice for boot.
    pub fn set_language(&self, value: &str, peers: &Peers) {
        let v = value.to_string();
        if self.change(move |state| state.language = v.clone(), peers) {
            crate::i18n::apply(value);
        }
    }

    /// Set how the Content Site overlay is themed (`"site"` / `"system"` /
    /// a registered theme name). Mirrors [`set_theme`](Self::set_theme): the
    /// tree write is the durable record, `apply_site_appearance` recolors the
    /// live overlay (rewrites `#site-theme-vars`) + mirrors the choice for boot.
    pub fn set_site_appearance(&self, value: &str, peers: &Peers) {
        let v = value.to_string();
        if self.change(move |state| state.site_appearance = v.clone(), peers) {
            crate::base::theme_tokens::apply_site_appearance(value);
        }
    }

    pub fn toggle_inspector(&self, peers: &Peers) {
        let on = !self.read_state(peers).show_inspector;
        self.change(move |state| state.show_inspector = on, peers);
    }

    pub fn toggle_autoconnect(&self, peers: &Peers) {
        let on = !self.read_state(peers).auto_connect;
        self.change(move |state| state.auto_connect = on, peers);
    }

    /// Flip the status bar's live gauges. See [`SettingsState::status_gauges`]:
    /// off drops the sampler hold, it does not merely hide a drawing.
    pub fn toggle_status_gauges(&self, peers: &Peers) {
        let on = !self.read_state(peers).status_gauges;
        self.change(move |state| state.status_gauges = on, peers);
    }

    /// Flip [`SettingsState::top_banners`].
    pub fn toggle_top_banners(&self, peers: &Peers) {
        let on = !self.read_state(peers).top_banners;
        self.change(move |state| state.top_banners = on, peers);
    }

    /// Set [`SettingsState::notice_bell`] from its stored key (an unknown key is the default).
    pub fn set_notice_bell(&self, peers: &Peers, value: &str) {
        let mode = crate::base::notice_record::BellMode::from_key(value);
        self.change(move |state| state.notice_bell = mode, peers);
    }

    /// Flip [`SettingsState::notice_popups`].
    pub fn toggle_notice_popups(&self, peers: &Peers) {
        let on = !self.read_state(peers).notice_popups;
        self.change(move |state| state.notice_popups = on, peers);
    }

    /// Flip [`SettingsState::command_palette`].
    pub fn toggle_command_palette(&self, peers: &Peers) {
        let on = !self.read_state(peers).command_palette;
        self.change(move |state| state.command_palette = on, peers);
    }

    pub fn toggle_singleton_windows(&self, peers: &Peers) {
        let on = !self.read_state(peers).singleton_windows;
        self.change(move |state| state.singleton_windows = on, peers);
    }

    /// Flip whether boot re-opens the previous session's windows. Read only on
    /// the boot path, so flipping it changes the *next* boot and nothing on
    /// screen now — which is why its control carries a hint saying so.
    pub fn toggle_restore_windows(&self, peers: &Peers) {
        let on = !self.read_state(peers).restore_windows;
        self.change(move |state| state.restore_windows = on, peers);
    }

    /// Choose how the window area arranges its windows. Takes the mode's stable
    /// key (the `<select>`'s value); an unknown one normalizes to `stack`
    /// rather than being stored verbatim.
    pub fn set_windowing_mode(&self, peers: &Peers, key: &str) {
        let mode = crate::shell::windowing::windowing_mode::WindowingMode::from_key(key).key().to_string();
        self.change(move |state| state.windowing_mode = mode.clone(), peers);
    }

    /// Choose the tiled mode's named arrangement. Same contract as
    /// [`Self::set_windowing_mode`] — a stable key in, normalized on the way to
    /// the tree.
    pub fn set_tile_preset(&self, peers: &Peers, key: &str) {
        set_tile_preset(peers, &self.peer_id, key);
    }

    /// Choose where a new window appears. Same contract as the two above — a
    /// stable key in, normalized on the way to the tree
    /// (`crate::shell::windowing::window_order`).
    pub fn set_new_window_at(&self, peers: &Peers, key: &str) {
        let at = crate::shell::windowing::window_order::NewWindowAt::from_key(key).key().to_string();
        self.change(move |state| state.new_window_at = at.clone(), peers);
    }

    // -- Session config (Site & Surface) — the startup-surface (peer, kind,
    //    target) triple. Thin controller: this computes a *complete* surface
    //    (sensible defaults, scope-valid window types) and delegates the write
    //    to the cohesive `session_config` mutators (config logic + tests live
    //    there). The config is the system peer's (this window is System-scoped,
    //    so `self.peer_id` IS the system peer). --

    /// Is `pid` the system peer? Routed through the single accessor.
    fn is_system_peer(&self, peers: &Peers, pid: &str) -> bool {
        pid == peers.system_peer_id()
    }

    /// The peer the startup target currently lives on, for the UI's selection +
    /// the mutators' "keep current peer" logic. Window → its peer; Site →
    /// home_site's peer; Chrome → system. Empty (= "system, resolved at boot")
    /// resolves to the system peer.
    fn current_boot_peer(&self, peers: &Peers) -> String {
        let cfg = session_config::read(peers, &self.peer_id);
        let raw = match &cfg.boot_surface {
            BootSurface::Window { peer_id, .. } => peer_id.clone(),
            BootSurface::Site => cfg.home_site.peer_id.clone(),
            BootSurface::Chrome => String::new(),
        };
        if raw.is_empty() {
            peers.system_peer_id().to_string()
        } else {
            raw
        }
    }

    /// The binding a `BootSurface::Window` may carry for `carried` — `carried`
    /// itself when this device hosts it, the system-peer sentinel otherwise.
    ///
    /// Mirrors `session_config::normalize_window_binding`, which is the
    /// enforcement point; this exists so *this* surface can compute the right
    /// window-type scope from the binding that will actually be persisted,
    /// rather than from the one it was about to persist. The normalization is
    /// not duplicated for safety — it is duplicated because the type list has
    /// to agree with it, and the gate pins the two together.
    fn window_binding_for(&self, peers: &Peers, carried: &str) -> String {
        if carried.is_empty() || !peers.peer_ids().iter().any(|p| p == carried) {
            return String::new();
        }
        carried.to_string()
    }

    /// A binding as the peer it will resolve to at boot — the sentinel means the
    /// system peer. Scoping anything against the bare sentinel would treat it as
    /// a non-system peer and silently narrow the roster.
    fn resolve_binding(&self, peers: &Peers, binding: &str) -> String {
        if binding.is_empty() {
            peers.system_peer_id().to_string()
        } else {
            binding.to_string()
        }
    }

    /// Window-type names valid as a boot target on `peer`. A non-system peer
    /// can only host **Peer-scoped** windows (System-scoped windows bind the
    /// system peer by definition — palette partition, handoff §4.4); the system
    /// peer can host any type (it also runs Peer-scoped windows, e.g. the
    /// default Entity Tree). Order preserved from the registry.
    fn scope_valid_window_types(&self, peers: &Peers, peer: &str) -> Vec<&'static str> {
        let system = self.is_system_peer(peers, peer);
        crate::shell::windowing::window_registry::standard_window_type_meta()
            .into_iter()
            .filter(|(_, scope)| system || *scope == crate::shell::windowing::window::WindowScope::Peer)
            .map(|(name, _)| name)
            .collect()
    }

    /// Change the boot-surface KIND (chrome/site/window), carrying the current
    /// peer over and picking a sensible default target for the new kind.
    pub fn set_boot_kind(&self, value: &str, peers: &Peers) {
        let peer = self.current_boot_peer(peers);
        match value {
            "chrome" => session_config::set_boot_surface(peers, &self.peer_id, BootSurface::Chrome),
            "site" => {
                // **Choosing the site SURFACE says nothing about whose site.**
                // This used to write `set_home_site(.., &peer, &id)`
                // unconditionally, and from `Chrome` the carried peer is the
                // local system peer — so switching chrome → site on a published
                // deployment re-pointed `home_site` from `{publisher}/{site}` to
                // `{me}/{site}`, a site this store does not hold. Worse,
                // `set_home_site` also stamps `home_site_source =
                // HomeSource::User`, the D25 provenance field: the misroute was
                // then indistinguishable from a deliberate user choice and
                // therefore protected from the warm-boot reconcile that would
                // have corrected it. B-19b, and it was reachable by B-19's own
                // documented workaround.
                //
                // Whose site is changed by `set_boot_peer` / `set_boot_target`,
                // which exist for exactly that. So: derive a home only when
                // there is none to preserve, and otherwise do not touch it —
                // which also keeps the provenance field honest, because not
                // writing is the only way to not claim authorship.
                // ⛔ Decided INSIDE the write (`set_home_site_if_none`), on the config it builds on:
                // a check on a separate read let a home that landed in between be written over.
                if session_config::read(peers, &self.peer_id).home_site.id.is_empty() {
                    let id = crate::domain::content_site::discovery::list_sites(&peers.folder_peer(&peer))
                        .into_iter()
                        .next()
                        .unwrap_or_default();
                    session_config::set_home_site_if_none(peers, &self.peer_id, &peer, &id);
                }
                session_config::set_boot_surface(peers, &self.peer_id, BootSurface::Site);
                // Refresh the owned+cached site index so the target picker is
                // current when the user lands on Site kind.
                crate::domain::content_site::discovery::refresh_site_index(peers, &self.peer_id);
            }
            "window" => {
                // **Resolve the binding BEFORE scoping the type list.** The
                // peer carried over may not be local — from `site` it is
                // `home_site.peer_id`, the publisher — and
                // `session_config::set_boot_surface` normalizes that to the
                // system-peer sentinel (B-19). Scoping the types against the
                // un-normalized peer was the quieter half of the same bug: it
                // offered only Peer-scoped window types for a surface that was
                // then going to boot on the system peer, so the default type
                // could be one the bound peer never hosts.
                let bound = self.window_binding_for(peers, &peer);
                let window_type = self
                    .scope_valid_window_types(peers, &self.resolve_binding(peers, &bound))
                    .first()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                session_config::set_boot_surface(
                    peers,
                    &self.peer_id,
                    // Choosing the `window` KIND names no address; this surface
                    // has no control for one, and a deployment document is where
                    // a target comes from (`deployment_config::window_target`).
                    BootSurface::Window { peer_id: bound, window_type, target: None },
                );
            }
            _ => {}
        }
    }

    /// Change the target PEER, preserving the current kind. Re-validates the
    /// Window target type against the new peer's scope (drops an invalid one to
    /// the first valid type).
    pub fn set_boot_peer(&self, value: &str, peers: &Peers) {
        if value.is_empty() {
            return;
        }
        let cfg = session_config::read(peers, &self.peer_id);
        match &cfg.boot_surface {
            BootSurface::Window { window_type, target, .. } => {
                // Resolve a legacy key first so a boot choice saved before a type
                // rename validates against its current key (not dropped to fallback).
                let window_type = crate::shell::windowing::window::canonical_window_type(window_type);
                let valid = self.scope_valid_window_types(peers, value);
                let window_type = if valid.contains(&window_type) {
                    window_type.to_string()
                } else {
                    valid.first().map(|s| s.to_string()).unwrap_or_default()
                };
                session_config::set_boot_surface(
                    peers,
                    &self.peer_id,
                    // The target is PRESERVED across a peer change: `peer_id` is
                    // the local store the window reads and the address names a
                    // publisher, so moving one says nothing about the other.
                    BootSurface::Window {
                        // The dropdown this comes from is already local-only
                        // (`peer_ids().filter(has_peer_context)`), so today this
                        // normalization is a no-op here — it is applied anyway
                        // because *"the picker only offers valid values"* is a
                        // property of a renderer, and this is the mutator. B-19
                        // reached production through the one binding write that
                        // had no such property.
                        peer_id: self.window_binding_for(peers, value),
                        window_type,
                        target: target.clone(),
                    },
                );
            }
            BootSurface::Site => {
                session_config::set_home_site(peers, &self.peer_id, value, &cfg.home_site.id);
            }
            BootSurface::Chrome => {} // no peer relevance for chrome
        }
    }

    /// Change the TARGET (site id or window type) within the current kind.
    ///
    /// ⛔ **The value must fit the branch the sync read picks, or nothing is written.**
    /// The kind comes from `session_config::read`, which on Worker is the tab's mirror,
    /// and the option the person clicked was built from the read of an earlier render.
    /// If the mirror moves in between, the value belongs to the other kind: a
    /// `{peer}/{site}` became a window type, and a window type became a bare site id
    /// that the old fallback wrote as `set_home_site(home_site.peer_id, "Feed")`. That
    /// is a `HomeSource::User` home nobody chose (`B-19b`'s class, `B-193` risk 3).
    /// A stale click writes nothing, and the next render shows the real kind.
    pub fn set_boot_target(&self, value: &str, peers: &Peers) {
        let cfg = session_config::read(peers, &self.peer_id);
        match &cfg.boot_surface {
            BootSurface::Window { peer_id, .. } => {
                // The same list the picker offers for this binding (`render_output`).
                let valid =
                    self.scope_valid_window_types(peers, &self.resolve_binding(peers, peer_id));
                if !valid.contains(&value) {
                    return;
                }
                session_config::set_boot_surface(
                    peers,
                    &self.peer_id,
                    // …and DROPPED when the window type changes, because an
                    // address belongs to a convention: handing the Feed window a
                    // `/sites/…` target would carry a setting forward into a
                    // viewer that can only answer `NotMine`. Losing it is the
                    // honest outcome of choosing a different viewer.
                    BootSurface::Window {
                        peer_id: peer_id.clone(),
                        window_type: value.to_string(),
                        target: None,
                    },
                );
            }
            BootSurface::Site => {
                // The Site target carries its OWN peer (the picker lists owned +
                // cached sites across the universal tree): value is `{peer}/{site}`,
                // and every option is built that way (an empty peer is the system
                // peer). A value with no `/` or no site id is not one it offered.
                let Some((peer, id)) = value.split_once('/') else { return };
                if id.is_empty() {
                    return;
                }
                session_config::set_home_site(peers, &self.peer_id, peer, id);
            }
            BootSurface::Chrome => {}
        }
    }

    pub fn toggle_show_toggle(&self, peers: &Peers) {
        session_config::toggle_show_toggle(peers, &self.peer_id);
    }

    /// The device's bound on unsaved bytes, in MiB (`"0"`: off). Not a tree
    /// write — see [`crate::adapters::storage::persistence::unsaved_limit`] — and it applies at the
    /// next reload, which the control says.
    pub fn set_unsaved_limit(&self, value: &str) {
        if let Ok(mib) = value.parse::<u64>() {
            crate::adapters::storage::persistence::unsaved_limit::choose_mib(mib);
        }
    }

    /// Toggle Phase-1 fast paint (cut 2c) and refresh the pre-peer localStorage
    /// mirror so the very next reload honors it (the durable config the toggle
    /// writes isn't readable before the peer exists).
    pub fn toggle_fast_paint(&self, peers: &Peers) {
        let Some(value) = session_config::toggle_fast_paint(peers, &self.peer_id) else { return };
        #[cfg(target_arch = "wasm32")]
        crate::shell::boot_fast_paint::write_enabled_mirror(value);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = value;
    }

    // -- Pure read API (called by renderer) --

    /// Materialize the renderer-neutral output. Pull-based: reads the
    /// tree on demand. Returns a struct with no peer references —
    /// renderer can build DOM without further I/O.
    pub fn render_output(&self, peers: &Peers) -> SettingsOutput {
        let state = self.read_state(peers);
        let state_path = self.state_path(peers);

        // Registry-driven: one option per registered theme — built-ins plus
        // user-defined (`theme_tokens::all_themes`). Adding a built-in is one
        // entry in THEMES; a user theme appears the moment it registers.
        // The theme that draws, which is the domain's default while the person has chosen none (BR-21o-2).
        let shown = crate::base::theme_tokens::shown_choice(&state.theme);
        let themes: Vec<ThemeOption> = crate::base::theme_tokens::all_themes()
            .into_iter()
            .map(|t| ThemeOption {
                value: t.name,
                label: t.label,
                selected: shown == t.name,
            })
            .collect();

        // AUDIT-THEME-DELETE-STALE-DROPDOWN Pass A (§3 H-A): the dropdown is a
        // pure projection of the registry, and this is the instant it is read.
        // Interleaved with the "user-themes: reconcile" line, the log shows
        // whether the render that paints the options ran BEFORE the reconcile
        // that corrects them — and whether any render follows the correction.
        tracing::info!(
            options = ?themes.iter().map(|t| t.value).collect::<Vec<_>>(),
            "settings: theme options built"
        );

        // Language: registry-driven, one option per locale in the roster
        // (`i18n::available_locales`) — real locales + the pseudo-locale. Adding
        // a locale is one entry, exactly like a built-in theme.
        let languages = crate::i18n::available_locales()
            .iter()
            .map(|l| LanguageOption {
                value: l.id,
                label: l.label,
                selected: state.language == l.id,
            })
            .collect();

        // Site appearance: two fixed modes ("Site's theme" / "Match system
        // theme") + a strict override per registered theme. Registry-driven via
        // the catalog so adding a theme adds an "Always X" override.
        let site_appearance = site_appearance_options(peers, &self.peer_id)
            .into_iter()
            .map(|(value, label, selected)| SiteAppearanceOption { selected, value, label })
            .collect();

        let cfg = session_config::read(peers, &self.peer_id);

        // The startup-surface (peer, kind, target) triple.
        let boot_kind = cfg.boot_surface.kind_str();
        let selected_peer = self.current_boot_peer(peers);

        // Peer dropdown — reachable peers, the boot target pre-selected, default
        // system. Mirrors the command palette's selector.
        let peers_list: Vec<PeerOption> = peers
            .peer_ids()
            .into_iter()
            .filter(|pid| peers.has_peer_context(pid))
            .map(|pid| PeerOption {
                selected: pid == selected_peer,
                label: crate::shell::views::display_name(peers, &pid),
                id: pid,
            })
            .collect();

        // Contextual target dropdown.
        let (targets, target_disabled) = match &cfg.boot_surface {
            BootSurface::Chrome => (Vec::new(), true),
            BootSurface::Site => {
                // Boot-target sites span the WHOLE universal tree — owned
                // (`/{me}/sites/...`) AND cached foreign (`/{them}/sites/...`,
                // P1 write-through). Read the derived index (refreshed async on
                // window create / kind-switch; this surface re-renders via the
                // index-path subscription). Each target carries its own peer as
                // `{peer}/{site}` so a cached foreign site is selectable even
                // though its peer has no local context (the gap the single-peer,
                // context-gated `list_sites` couldn't surface).
                let cur_peer = &cfg.home_site.peer_id;
                let cur_id = &cfg.home_site.id;
                // Union the derived index with the direct store scan so CACHED
                // foreign sites are selectable as boot targets, not just owned
                // ones — the picker must never omit a site the directory rail
                // can show (BUG-3 divergence). See `list_targetable_sites`.
                let targets = crate::domain::content_site::discovery::list_targetable_sites(peers, &self.peer_id)
                    .into_iter()
                    .map(|sr| TargetOption {
                        selected: &sr.peer == cur_peer && &sr.site == cur_id,
                        label: if sr.owned { sr.site.clone() } else { format!("{} (cached)", sr.site) },
                        value: format!("{}/{}", sr.peer, sr.site),
                    })
                    .collect();
                (targets, false)
            }
            BootSurface::Window { window_type, .. } => {
                let targets = self
                    .scope_valid_window_types(peers, &selected_peer)
                    .into_iter()
                    .map(|name| TargetOption {
                        selected: name == window_type,
                        // Display the friendly label; the durable key stays in `value`.
                        label: crate::shell::windowing::window::window_display_name(name).to_string(),
                        value: name.to_string(),
                    })
                    .collect();
                (targets, false)
            }
        };

        let session = SessionSettings {
            boot_kind,
            peers: peers_list,
            targets,
            target_disabled,
            show_toggle: cfg.site_mode.show_toggle,
            fast_paint: cfg.fast_paint,
            locked: cfg.site_mode.locked,
        };

        SettingsOutput {
            window_id: self.window_id,
            state_path,
            themes,
            languages,
            site_appearance,
            show_inspector: state.show_inspector,
            auto_connect: state.auto_connect,
            singleton_windows: state.singleton_windows,
            top_banners: state.top_banners,
            command_palette: state.command_palette,
            notice_bell: state.notice_bell,
            notice_popups: state.notice_popups,
            notice_kinds: crate::base::notice_record::KINDS
                .iter()
                .filter_map(|(kind, _)| {
                    let (label_key, hint_key) = crate::shell::app::notices::kind_text(kind)?;
                    Some(super::output::NoticeKindRow {
                        kind,
                        label_key,
                        hint_key,
                        chosen: crate::shell::app::notices::delivery(peers, &self.peer_id, kind),
                    })
                })
                .collect(),
            restore_windows: state.restore_windows,
            status_gauges: state.status_gauges,
            unsaved_limit: {
                let chosen = crate::adapters::storage::persistence::unsaved_limit::chosen_mib();
                // A choice no longer offered (an earlier build's) is still the
                // one in force: list it, so the control does not read "off".
                let mut choices = crate::adapters::storage::persistence::unsaved_limit::CHOICES_MIB.to_vec();
                if !choices.contains(&chosen) {
                    choices.push(chosen);
                }
                choices
                    .into_iter()
                    .map(|mib| TargetOption {
                        value: mib.to_string(),
                        label: unsaved_limit_label(mib),
                        selected: mib == chosen,
                    })
                    .collect()
            },
            unsaved_limit_in_force: crate::adapters::storage::persistence::unsaved_limit::in_force_mib()
                .map(unsaved_limit_label),
            windowing_modes: {
                let stored = crate::shell::windowing::windowing_mode::WindowingMode::from_key(&state.windowing_mode);
                crate::shell::windowing::windowing_mode::WindowingMode::ALL
                    .into_iter()
                    .map(|m| crate::shell::views::settings::output::WindowingModeOption {
                        value: m.key(),
                        label: crate::i18n::t(m.label_key(), &[]),
                        // Every mode carries its own line — the operator's
                        // correction to a constant block that was true of one
                        // of them (`WindowingMode::description_key`).
                        description: crate::i18n::t(m.description_key(), &[]),
                        selected: m == stored,
                    })
                    .collect()
            },
            tile_presets: {
                let stored = crate::shell::windowing::tiling::TilePreset::from_key(&state.tile_preset);
                crate::shell::windowing::tiling::TilePreset::ALL
                    .into_iter()
                    .map(|p| crate::shell::views::settings::output::WindowingModeOption {
                        value: p.key(),
                        label: crate::i18n::t(p.label_key(), &[]),
                        // ⇒ `WindowingModeOption::description`: an arrangement's
                        // label IS its description.
                        description: String::new(),
                        selected: p == stored,
                    })
                    .collect()
            },
            new_window_ats: {
                let stored = crate::shell::windowing::window_order::NewWindowAt::from_key(&state.new_window_at);
                crate::shell::windowing::window_order::NewWindowAt::ALL
                    .into_iter()
                    .map(|a| crate::shell::views::settings::output::WindowingModeOption {
                        value: a.key(),
                        label: crate::i18n::t(a.label_key(), &[]),
                        // The label names all four surfaces it moves; a second
                        // line per option would repeat it twice.
                        description: String::new(),
                        selected: a == stored,
                    })
                    .collect()
            },
            // The arrangement control is only *useful* in a mode whose surface
            // is divided into slots. Shown always and dimmed otherwise, rather
            // than appearing and disappearing: a control that vanishes when you
            // change a neighbour reads as a glitch, and the stored value matters
            // before the mode is switched (it decides what you land on).
            //
            // ⚠⚠ **`parcelled()`, not `== Tiled`** — which was a real defect
            // from the day *Desks* landed. Desks is the OTHER mode built out of
            // slots and it applies the same arrangement, so this told anybody in
            // it that the control they had just used was dormant. The axis
            // question is the one to ask; the operator's *"the tile arrangements
            // — obviously that's only relevant to the tiled ones"* is exactly
            // right and *the tiled ones* is two modes, not one.
            tile_presets_in_force: crate::shell::windowing::windowing_mode::effective_now(
                crate::shell::windowing::windowing_mode::WindowingMode::from_key(&state.windowing_mode),
            )
            .parcelled(),
            windowing_mode_overridden: {
                // Say so when the screen is too narrow for what was asked for,
                // rather than showing a selected mode that is not in force.
                let stored = crate::shell::windowing::windowing_mode::WindowingMode::from_key(&state.windowing_mode);
                let live = crate::shell::windowing::windowing_mode::effective_now(stored);
                (live != stored).then_some(live.key())
            },
            session,
        }
    }
}

/// How an unsaved-bytes bound reads in Settings: off, or a size.
fn unsaved_limit_label(mib: u64) -> String {
    if mib == 0 {
        crate::i18n::t("settings.unsaved_limit.off", &[])
    } else {
        crate::adapters::storage::persistence::unsaved_limit::size_label(mib)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ `B-161`: a setter writes the WHOLE record back. With the record held
    /// and not read yet (every body after a boot, since core step 5 (e)) it
    /// wrote the defaults and its one field — one click reset every setting.
    #[tokio::test]
    async fn a_setter_never_writes_the_defaults_over_a_record_still_being_read() {
        let store = std::sync::Arc::new(crate::adapters::entity::dispatch_ext::tests::WaitsOnceStore::default());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let path = state_path_for(&pid);
        let chosen = SettingsState { theme: "b161-chosen-theme".into(), ..SettingsState::default() };
        let entity = chosen.to_entity();
        store.keep_on_medium(entity.content_hash);
        peers.seed_write(&pid, &path, entity);

        set_tile_preset(&peers, &pid, "columns");
        for _ in 0..64 {
            if peers.get_entity(&pid, &path).is_some() {
                break;
            }
            tokio::task::yield_now().await;
        }
        let kept = read_state_for(&peers, &pid);
        assert_eq!(kept.theme, "b161-chosen-theme", "a setter reset the record it could not read yet");
    }

    fn pm() -> Peers {
        Peers::new_direct()
    }

    async fn flush_writes() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    #[test]
    fn state_default_values() {
        let s = SettingsState::default();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.site_appearance, "site", "overlay defaults to its own theme");
        assert!(!s.auto_connect);
        assert!(s.show_inspector);
        assert!(!s.singleton_windows, "multi-instance is the default");
        assert!(
            s.restore_windows,
            "restoring the previous session's windows is the DEFAULT — the operator set the \
             default with the option ('maybe defaults it's on'), and the historical behaviour \
             this replaces is the defect, not a preference to preserve"
        );
    }

    #[tokio::test]
    async fn toggle_restore_windows_flips_value() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.toggle_restore_windows(&pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert!(
            !SettingsState::from_entity(&entity).restore_windows,
            "the toggle must persist OFF — it starts on, so a flip that did nothing would \
             look identical to a flip that worked if this asserted `true`"
        );
    }

    /// ⭐⭐ **BOTH COMPATIBILITY DIRECTIONS for `restore_windows`**, and the
    /// backward one is the opposite of every other bool on this entity.
    ///
    /// The usual rule is that an absent field reads as the *historical*
    /// behaviour, so an existing profile is unchanged. Here the historical
    /// behaviour is *"your windows vanish on reload"* — the thing being fixed —
    /// and a returning profile has no stored value to honour. So absent must
    /// read **`true`**, which is a deliberate behaviour change for existing
    /// profiles rather than an accidental one. This test is where that is
    /// written down, because the natural edit (make it match its neighbours)
    /// would silently un-ship the feature for everybody who already has a
    /// settings entity — i.e. for every real user.
    #[test]
    fn the_restore_windows_field_is_compatible_in_both_directions() {
        // ← BACKWARD: an entity an older build wrote has no `restore_windows`
        //   key. Absent ⇒ ON.
        let old = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "theme" => entity_ecf::text("light"),
                "singleton_windows" => entity_ecf::bool_val(true)
            }),
        )
        .unwrap();
        let read = SettingsState::from_entity(&old);
        assert!(
            read.restore_windows,
            "a profile written before the field existed must read as ON — see this test's note"
        );
        assert_eq!(read.theme, "light", "and its other fields must survive");
        assert!(read.singleton_windows);

        // → FORWARD: the field round-trips, and an unknown neighbour from a
        //   later build does not take the rest of the entity with it.
        let newer = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "theme" => entity_ecf::text("dark"),
                "restore_windows" => entity_ecf::bool_val(false),
                "some_field_from_a_later_build" => entity_ecf::text("whatever")
            }),
        )
        .unwrap();
        let read = SettingsState::from_entity(&newer);
        assert!(!read.restore_windows, "an explicit OFF must survive the round trip");
        assert_eq!(read.theme, "dark", "an unknown neighbour must not drop the rest");

        // And a stored OFF must survive OUR OWN encoder, not just the decoder —
        // a field missing from `to_entity` reads back as the default, which for
        // this one means the setting silently turns itself back on.
        let off = SettingsState { restore_windows: false, ..Default::default() };
        assert!(
            !SettingsState::from_entity(&off.to_entity()).restore_windows,
            "to_entity must carry the field, or OFF resurrects as ON on the next read"
        );
    }

    #[tokio::test]
    async fn toggle_singleton_windows_flips_value() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.toggle_singleton_windows(&pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert!(SettingsState::from_entity(&entity).singleton_windows);
    }

    /// ⭐⭐ **BOTH COMPATIBILITY DIRECTIONS for the new `new_window_at` field.**
    ///
    /// The settings entity is a durable shape on a real profile, so adding a
    /// field to it is a change to something somebody else's bytes are read back
    /// from — the same obligation `window_size`'s
    /// `a_row_with_only_a_width_survives_a_build_that_does_not_know_about_widths`
    /// carries, and for the same reason. Two directions, and both of them are
    /// silent failures if they break: a demoted preference reads as *"the
    /// setting did not save"*, and a dropped neighbour reads as *"my theme
    /// reset itself"*.
    ///
    /// ⚠ The decoder is a **field-by-field match with a `_ => {}` arm**, so an
    /// unknown key is ignored rather than failing the whole entity. That is
    /// what makes the forward direction work at all; this says so where a
    /// change to that arm would be caught.
    #[test]
    fn the_new_window_order_field_is_compatible_in_both_directions() {
        // ← BACKWARD: an entity an older build wrote has no `new_window_at`
        //   key at all, so the default must stand — and the default is that
        //   build's own behaviour, so the profile reads as unchanged.
        let old = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "theme" => entity_ecf::text("light"),
                "windowing_mode" => entity_ecf::text("tiled"),
                "tile_preset" => entity_ecf::text("grid")
            }),
        )
        .unwrap();
        let read = SettingsState::from_entity(&old);
        assert_eq!(
            read.new_window_at,
            crate::shell::windowing::window_order::NewWindowAt::default().key(),
            "a profile written before the field existed must read as the default"
        );
        assert_eq!(read.theme, "light", "and its other fields must survive");
        assert_eq!(read.windowing_mode, "tiled");

        // → FORWARD: an entity THIS build wrote, read by a decoder that does
        //   not know the key. Simulated the only way a single build can: assert
        //   the unknown-key arm exists by feeding one in and checking that
        //   nothing else was lost.
        let newer = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "theme" => entity_ecf::text("dark"),
                "new_window_at" => entity_ecf::text("last"),
                "some_field_from_a_later_build" => entity_ecf::text("whatever")
            }),
        )
        .unwrap();
        let read = SettingsState::from_entity(&newer);
        assert_eq!(read.new_window_at, "last", "the field itself round-trips");
        assert_eq!(read.theme, "dark", "an unknown neighbour must not drop the rest");

        // …and a value neither build knows normalizes rather than being stored
        // verbatim, so nothing downstream matches on a string it cannot handle.
        let junk = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! {
                "new_window_at" => entity_ecf::text("sideways")
            }),
        )
        .unwrap();
        assert_eq!(
            SettingsState::from_entity(&junk).new_window_at,
            crate::shell::windowing::window_order::NewWindowAt::default().key()
        );
    }

    /// The two top-bar settings (operator 12-18) are ON when a stored profile predates them: an absent field keeps
    /// today's behaviour, the bars and the palette.
    #[test]
    fn top_banners_and_the_palette_default_on_and_an_older_record_keeps_them() {
        let d = SettingsState::default();
        assert!(d.top_banners && d.command_palette);
        let older = Entity::new(
            "app/state/setting",
            entity_ecf::to_ecf(&entity_ecf::cbor_map! { "theme" => entity_ecf::text("light") }),
        )
        .unwrap();
        let read = SettingsState::from_entity(&older);
        assert!(read.top_banners && read.command_palette, "an older record has neither field: both stay on");
        assert_eq!(read.notice_bell, crate::base::notice_record::BellMode::Count, "an older record counts, as the bell did");
    }

    #[test]
    fn state_round_trip() {
        let s = SettingsState {
            theme: "light".into(),
            language: "es".into(),
            site_appearance: "light".into(),
            auto_connect: true,
            show_inspector: false,
            singleton_windows: true,
            // Non-default on purpose (it defaults to ON): a round trip
            // through the default value proves nothing about the field
            // being carried.
            restore_windows: false,
            // Non-default on purpose: a round trip through the default value
            // proves nothing about the field being carried.
            status_gauges: false,
            // Both default ON: carried only if a round trip keeps an OFF.
            top_banners: false,
            command_palette: false,
            // Not the default: carried only if a round trip keeps it.
            notice_bell: crate::base::notice_record::BellMode::Dot,
            // Off by default: carried only if a round trip keeps an ON.
            notice_popups: true,
            windowing_mode: crate::shell::windowing::windowing_mode::WindowingMode::Solo.key().into(),
            tile_preset: crate::shell::windowing::tiling::TilePreset::Grid.key().into(),
            new_window_at: crate::shell::windowing::window_order::NewWindowAt::Last.key().into(),
        };
        let e = s.to_entity();
        let s2 = SettingsState::from_entity(&e);
        assert_eq!(s, s2);
    }

    #[tokio::test]
    async fn ensure_state_writes_defaults_when_absent() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);
        // ensure_state uses dispatch_write (fire-and-forget L1 put).
        // Wait for the put to propagate before reading.
        flush_writes().await;

        let path = model.state_path(&pm);
        let entity = pm.get_entity(&pid, &path).unwrap();
        let state = SettingsState::from_entity(&entity);
        assert_eq!(state, SettingsState::default());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn ensure_state_does_not_overwrite_existing() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let custom = SettingsState {
            theme: "light".into(),
            language: "en".into(),
            site_appearance: "system".into(),
            auto_connect: true,
            show_inspector: false,
            singleton_windows: true,
            // Non-default on purpose (it defaults to ON): a round trip
            // through the default value proves nothing about the field
            // being carried.
            restore_windows: false,
            // Non-default on purpose: a round trip through the default value
            // proves nothing about the field being carried.
            status_gauges: false,
            // Both default ON: carried only if a round trip keeps an OFF.
            top_banners: false,
            command_palette: false,
            // Not the default: carried only if a round trip keeps it.
            notice_bell: crate::base::notice_record::BellMode::Dot,
            // Off by default: carried only if a round trip keeps an ON.
            notice_popups: true,
            windowing_mode: crate::shell::windowing::windowing_mode::WindowingMode::Solo.key().into(),
            tile_preset: crate::shell::windowing::tiling::TilePreset::Grid.key().into(),
            new_window_at: crate::shell::windowing::window_order::NewWindowAt::Last.key().into(),
        };
        let path = crate::app_paths::settings_path(crate::app_paths::APP_ID, &pid, SETTINGS_PATH);
        let ctx = pm.test_seed_ctx(&pid);
        ctx.store()
            .put_async(&path, custom.clone().to_entity())
            .await
            .expect("seed write");

        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        let entity = pm.get_entity(&pid, &path).unwrap();
        assert_eq!(SettingsState::from_entity(&entity), custom);
    }

    #[tokio::test]
    async fn set_theme_persists() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.set_theme("light", &pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).theme, "light");
    }

    #[test]
    fn state_default_language_is_en() {
        assert_eq!(SettingsState::default().language, "en");
    }

    #[tokio::test]
    async fn set_language_persists() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.set_language("en-XA", &pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).language, "en-XA");
    }

    #[tokio::test]
    async fn set_site_appearance_persists() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.set_site_appearance("system", &pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert_eq!(SettingsState::from_entity(&entity).site_appearance, "system");

        // The catalog is what the dropdown renders: "site"/"system" + a strict
        // override per theme. The persisted value selects one of them.
        let out = model.render_output(&pm);
        let sys = out
            .site_appearance
            .iter()
            .find(|o| o.value == "system")
            .expect("system option present");
        assert!(sys.selected, "persisted system value is pre-selected");
        assert!(out.site_appearance.iter().any(|o| o.value == "site"));
    }

    /// ⛔ **B-178, red first**: one window picks a theme while another picks
    /// a language. The record is written whole, so the blind write put the
    /// language back as it had been read.
    #[tokio::test]
    async fn a_theme_and_a_language_chosen_in_two_windows_at_once_are_both_kept() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);
        flush_writes().await;
        let other = pm.dispatch_handle(&pid).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            other.put_detached(path.to_string(), SettingsState { language: "fr".into(), ..SettingsState::default() }.to_entity());
        });
        model.set_theme("light", &pm);
        flush_writes().await;
        assert!(raced.fired(), "the setting's write is not bound to what it read");
        let st = SettingsState::from_entity(&pm.get_entity(&pid, &model.state_path(&pm)).unwrap());
        assert_eq!(st.theme, "light", "this window's choice landed");
        assert_eq!(st.language, "fr", "the other window's choice was written over");
    }

    /// ⛔ **The re-review's risk 3, red first** (`B-193`): choosing the *site* kind derives a home only
    /// when none is set, and another window sets one between this window's read and its write. The
    /// re-derive after the conflict wrote the derived home over it, stamped `User`.
    ///
    /// Falsify: call `set_home_site` (unconditional) instead of `set_home_site_if_none`.
    #[tokio::test]
    async fn a_home_set_meanwhile_is_not_written_over_by_the_site_kind() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);
        // The premise: no home. The default config HAS one (`home_site_default`), and with it the
        // site kind writes no home at all and this row would race nothing (measured: green both ways).
        let path = crate::shell::session_config::state_path(&pid);
        let mut homeless = crate::shell::session_config::SessionConfig::default();
        homeless.home_site.peer_id.clear();
        homeless.home_site.id.clear();
        pm.seed_write(&pid, path.clone(), homeless.to_entity());
        flush_writes().await;
        assert!(crate::shell::session_config::read(&pm, &pid).home_site.id.is_empty(), "fixture: no home set");
        let other = pm.dispatch_handle(&pid).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |at| {
            if at == path {
                let mut cfg = crate::shell::session_config::SessionConfig::default();
                cfg.home_site.peer_id = "2KTheirs".into();
                cfg.home_site.id = "their-site".into();
                other.put_detached(at.to_string(), cfg.to_entity());
            }
        });
        model.set_boot_kind("site", &pm);
        flush_writes().await;
        assert!(raced.fired(), "the home's write is not bound to what it read");
        let cfg = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(cfg.home_site.id, "their-site", "a home set meanwhile was written over");
    }

    /// ⛔ **B-178, red first**: two windows both turn the inspector off at once.
    /// A flip inside the write re-flipped it on.
    #[tokio::test]
    async fn the_inspector_turned_off_in_two_windows_at_once_stays_off() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);
        flush_writes().await;
        let other = pm.dispatch_handle(&pid).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            other.put_detached(path.to_string(), SettingsState { show_inspector: false, ..SettingsState::default() }.to_entity());
        });
        model.toggle_inspector(&pm);
        flush_writes().await;
        assert!(raced.fired(), "the toggle's write is not bound to what it read");
        let st = SettingsState::from_entity(&pm.get_entity(&pid, &model.state_path(&pm)).unwrap());
        assert!(!st.show_inspector, "two clicks meaning off left it on");
    }

    #[tokio::test]
    async fn toggle_inspector_flips_value() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.toggle_inspector(&pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert!(!SettingsState::from_entity(&entity).show_inspector);
    }

    #[tokio::test]
    async fn toggle_autoconnect_flips_value() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.ensure_state(&pm);

        model.toggle_autoconnect(&pm);
        flush_writes().await;

        let entity = pm.get_entity(&pid, &model.state_path(&pm)).unwrap();
        assert!(SettingsState::from_entity(&entity).auto_connect);
    }

    #[tokio::test]
    async fn second_model_sees_first_models_writes() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let m1 = SettingsModel::new(1, pid.clone());
        let m2 = SettingsModel::new(2, pid.clone());
        m1.ensure_state(&pm);

        m1.set_theme("light", &pm);
        flush_writes().await;

        // m2 reads the same global path → sees m1's write.
        let out = m2.render_output(&pm);
        assert_eq!(out.themes[0].value, "dark");
        assert!(!out.themes[0].selected);
        assert_eq!(out.themes[1].value, "light");
        assert!(out.themes[1].selected);
    }

    #[test]
    fn render_output_reflects_default_state() {
        let pm = pm();
        let pid = pm.primary_peer_id().to_string();
        let model = SettingsModel::new(1, pid);
        model.ensure_state(&pm);

        let out = model.render_output(&pm);
        assert_eq!(out.themes.len(), crate::base::theme_tokens::all_themes().len());
        assert!(out.themes[0].selected); // "dark"
        assert!(!out.themes[1].selected);
        assert!(out.show_inspector);
        assert!(!out.auto_connect);
        assert!(out.state_path.contains("app/entity-browser/settings/ui"));
    }

    #[test]
    fn startup_default_is_chrome_with_disabled_target_and_system_peer_selected() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        let s = model.render_output(&pm).session;
        assert_eq!(s.boot_kind, "chrome");
        assert!(s.target_disabled, "chrome has no target");
        assert!(s.targets.is_empty());
        // The lone (system) peer is present and pre-selected.
        let sys = s.peers.iter().find(|p| p.id == pid).expect("system peer listed");
        assert!(sys.selected, "system peer is the default boot target");
    }

    #[test]
    fn set_boot_kind_window_populates_scope_valid_targets() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid);
        model.set_boot_kind("window", &pm);
        let s = model.render_output(&pm).session;
        assert_eq!(s.boot_kind, "window");
        assert!(!s.target_disabled);
        // On the system peer ALL window types are valid targets (derived from
        // the registry so a new window can't silently break this), and exactly
        // one is pre-selected (the default the mutator picked).
        let roster = crate::shell::windowing::window_registry::standard_window_types().len();
        assert_eq!(s.targets.len(), roster, "system peer hosts every window type");
        assert_eq!(s.targets.iter().filter(|t| t.selected).count(), 1);
    }

    /// ⛔ **B-19 — switching `site → window` must not put a PUBLISHER in the
    /// binding slot, and the surface the user chose must survive the boot.**
    ///
    /// Reported from production 2026-09-22: *"I set window mode in Settings and
    /// it never starts back up in windowed mode — now it just starts in the
    /// window chrome."* The chain was two statements apart.
    /// `current_boot_peer` returns `home_site.peer_id` for the `Site` kind —
    /// **the publisher's** id, foreign on any real deployment — and
    /// `set_boot_kind` carried it into `BootSurface::Window { peer_id }`, which
    /// is *the local store the window reads*. `boot_load` validates that slot
    /// against `peer_manager.peer_ids()`, **locally-hosted peers only**, so the
    /// guard is structurally unsatisfiable for a foreign id: the surface was
    /// discarded on every boot, with only a `tracing::warn!` to show for it.
    ///
    /// **The assertion is the boot predicate itself, not a literal.** Asserting
    /// `peer_id == ""` would pin today's repair (the system-peer sentinel) and
    /// go green on a future one that is equally valid and differently spelled —
    /// and it would not say *why* the value matters. What has to hold is that
    /// **Settings cannot persist a binding boot would refuse**, so the test
    /// evaluates `boot_load`'s own check.
    ///
    /// Why no gate caught it: `"targets a peer that no longer exists"` appears
    /// in `src/shell/app/mod.rs` and **nowhere in `tests/`**, and the declared path
    /// (`deployment_config.rs` writing the sentinel) takes the arm that works,
    /// so every fixture and every fresh profile missed it.
    #[test]
    fn the_settings_surface_cannot_persist_a_binding_boot_would_refuse() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());

        // A deployment whose home site belongs to somebody else — the ordinary
        // case for any published domain, and the state the operator was in.
        // Order matters and the reason is itself a finding: `set_boot_kind("site")`
        // rewrites `home_site.peer_id` to the carried peer, so seeding the
        // publisher BEFORE the kind switch has it clobbered by the local peer.
        // See `switching_to_site_kind_must_not_re_point_a_foreign_home_site`.
        const PUBLISHER: &str = "2KLoskzrRgWZoUEFnotalocalpeeratall";
        model.set_boot_kind("site", &pm);
        crate::shell::session_config::set_home_site(&pm, &pid, PUBLISHER, "main");
        assert_eq!(
            model.current_boot_peer(&pm),
            PUBLISHER,
            "PRECONDITION: on the `site` kind the carried peer must BE the foreign publisher — \
             that is the whole source of the defect. If this fails the fixture stopped \
             reproducing it and everything below is vacuous"
        );

        // The transition the operator made.
        model.set_boot_kind("window", &pm);

        let cfg = crate::shell::session_config::read(&pm, &pid);
        let BootSurface::Window { peer_id, window_type, .. } = &cfg.boot_surface else {
            panic!("set_boot_kind(\"window\") did not persist a Window surface: {:?}", cfg.boot_surface);
        };

        // `boot_load`'s predicate, evaluated here rather than described.
        let bound = if peer_id.is_empty() { pid.clone() } else { peer_id.clone() };
        assert!(
            pm.peer_ids().iter().any(|p| p == &bound),
            "THE SURFACE THE USER CHOSE WILL BE DISCARDED AT BOOT. `set_boot_kind` persisted a \
             Window bound to `{peer_id}` (resolving to `{bound}`), which this device does not \
             host — so `boot_load`'s validation cannot be satisfied and it falls back to chrome. \
             A window's bound peer is the local store it READS; the publisher belongs in \
             `target`, not here. This is B-19"
        );

        // And the type offered must belong to the peer that is actually bound —
        // the quieter half of the same bug, since the roster is scoped by peer.
        assert!(
            model.scope_valid_window_types(&pm, &bound).contains(&window_type.as_str()),
            "the persisted window type `{window_type}` is not valid on the bound peer \
             `{bound}` — the type list was scoped against the un-normalized peer"
        );
    }

    /// ⛔ **B-19b — `chrome → site` re-points a FOREIGN home site at the local
    /// peer and stamps it as the user's own choice. Found 2026-10-01 by writing
    /// the gate above, not by looking for it.**
    ///
    /// `set_boot_kind("site")` ends with
    /// `set_home_site(peers, me, &peer, &id)` where `peer = current_boot_peer()`
    /// — and from `Chrome` that resolves to **the system peer**. So on any
    /// published deployment, switching to Chrome and back to Site rewrites
    /// `home_site` from `{publisher}/{site}` to `{me}/{site}`: a site id that
    /// does not exist in the local store. The site renders as missing.
    ///
    /// ⭐ **And it is worse than a wrong pointer, because of what else that
    /// setter writes.** `set_home_site` sets `home_site_source = HomeSource::User`.
    /// That is the **D25 provenance field** the warm-boot reconcile consults to
    /// decide what it may refresh — so a home the *deployment* declared is now
    /// indistinguishable from one the *user* deliberately chose, and the
    /// reconcile that would have corrected it on the next boot is the thing
    /// provenance now protects it from. A transient misroute is made permanent
    /// by the mechanism built to prevent exactly that
    /// (`a_home_the_user_chose_is_not_overwritten_by_the_deployments_declaration`
    /// is the gate for the other direction of the same field).
    ///
    /// ⚠ **This is reachable by B-19's own documented workaround** — *"Settings
    /// → Chrome, apply → then Window + Site Browser"* — which means the advice
    /// in the backlog trades a discarded startup surface for a mis-provenanced
    /// home site. The workaround note has been corrected.
    ///
    /// Same root confusion as B-19 and as `registry_browser::open_target`: a
    /// peer id is being used as *whose content* in one breath and *whose local
    /// store* in the next. **Fourth instance.**
    #[test]
    fn switching_to_site_kind_must_not_re_point_a_foreign_home_site() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());

        const PUBLISHER: &str = "2KLoskzrRgWZoUEFnotalocalpeeratall";
        // The state a deployment leaves a visitor in: home site on the
        // publisher, declared by the document rather than chosen by the user.
        crate::shell::session_config::set_home_site(&pm, &pid, PUBLISHER, "main");
        crate::shell::session_config::set_boot_surface(&pm, &pid, BootSurface::Chrome);
        assert_eq!(
            crate::shell::session_config::read(&pm, &pid).home_site.peer_id,
            PUBLISHER,
            "PRECONDITION: the home site must start out on the publisher"
        );

        // The user switches the startup kind back to Site. They said nothing
        // about WHOSE site — only about which surface.
        model.set_boot_kind("site", &pm);

        let cfg = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(
            cfg.home_site.peer_id, PUBLISHER,
            "CHOOSING A SURFACE RE-POINTED THE CONTENT. `set_boot_kind(\"site\")` carried the \
             current peer into `home_site.peer_id`, and from Chrome that is the LOCAL system \
             peer — so the home site now names `{}/{}`, a site this store does not have. The \
             user asked for a surface, not for a different publisher (B-19b)",
            cfg.home_site.peer_id, cfg.home_site.id
        );
    }

    /// The other direction, so the fix is not "never carry a peer over".
    ///
    /// `chrome → window` and a LOCAL `site → window` must still carry the peer:
    /// that is what the carry-over is for, and a repair that dropped every
    /// binding to the sentinel would pass the gate above while quietly removing
    /// a feature.
    #[test]
    fn a_local_peer_is_still_carried_into_the_window_binding() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());

        // A home site on a peer we DO host — the bundled-demo shape.
        crate::shell::session_config::set_home_site(&pm, &pid, &pid, "demo");
        model.set_boot_kind("site", &pm);
        assert_eq!(model.current_boot_peer(&pm), pid, "PRECONDITION: the carried peer is local");

        model.set_boot_kind("window", &pm);

        let cfg = crate::shell::session_config::read(&pm, &pid);
        let BootSurface::Window { peer_id, .. } = &cfg.boot_surface else {
            panic!("expected a Window surface, got {:?}", cfg.boot_surface);
        };
        assert_eq!(
            peer_id, &pid,
            "a LOCAL peer must still be carried into the binding — the B-19 repair is \
             'do not carry a foreign peer', not 'never carry one'"
        );
    }

    #[test]
    fn set_boot_target_changes_the_window_type() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.set_boot_kind("window", &pm);
        model.set_boot_target("Shell", &pm);
        let cfg = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(
            cfg.boot_surface,
            BootSurface::Window { peer_id: pid.clone(), window_type: "Shell".into(), target: None }
        );
    }

    #[test]
    fn site_targets_include_cached_foreign_sites() {
        // The boot-target picker must offer CACHED foreign sites, not just owned
        // ones — the gap the user hit (booted into a cached site, couldn't set it
        // as a target). A cached manifest physically in my store + its origin,
        // with NO async index refresh (plain #[test] = no runtime → the refresh
        // task is dropped), must still surface via the direct scan union.
        use crate::base::site_format::SiteManifest;
        use crate::domain::content_site::{origins, paths};
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let foreign = Peers::new_direct().primary_peer_id().to_string();
        pm.seed_write(
            &pid,
            paths::manifest_path(&foreign, "labs"),
            SiteManifest::new("labs", "Labs", "index", vec![]).to_entity(),
        );
        origins::set_origin(&pm, &pid, &foreign, "http://labs.example");

        let model = SettingsModel::new(1, pid.clone());
        model.set_boot_kind("site", &pm);
        let s = model.render_output(&pm).session;
        assert_eq!(s.boot_kind, "site");
        let cached = s
            .targets
            .iter()
            .find(|t| t.value == format!("{}/labs", foreign))
            .expect("cached foreign site offered as a boot target");
        assert!(cached.label.contains("cached"), "cached label: {}", cached.label);
    }

    #[test]
    fn set_boot_target_site_parses_peer_and_site_for_cached_targets() {
        // The Site picker lists owned + cached sites across the universal tree,
        // each target carrying its own peer as `{peer}/{site}`. Booting into a
        // CACHED foreign site must set home_site to that foreign peer — not the
        // current/boot peer (the gap that made foreign sites unselectable).
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());
        model.set_boot_kind("site", &pm);
        model.set_boot_target("FOREIGNPEER/labs", &pm);
        let cfg = crate::shell::session_config::read(&pm, &pid);
        assert!(matches!(cfg.boot_surface, BootSurface::Site));
        assert_eq!(cfg.home_site.peer_id, "FOREIGNPEER");
        assert_eq!(cfg.home_site.id, "labs");

        // A bare value is not a site this picker offers: nothing is written.
        model.set_boot_target("aboutme", &pm);
        let cfg = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(cfg.home_site.peer_id, "FOREIGNPEER");
        assert_eq!(cfg.home_site.id, "labs");
    }

    /// `B-193` risk 3, both directions of the render/click race: the kind moved
    /// under an option built for the other kind. Neither click may write.
    #[test]
    fn a_target_from_the_other_kind_writes_nothing() {
        let pm = pm();
        let pid = pm.system_peer_id().to_string();
        let model = SettingsModel::new(1, pid.clone());

        // A window-type option clicked after the config became Site: the old
        // bare-id fallback stamped `home_site = {current}/Feed`, `HomeSource::User`.
        model.set_boot_kind("site", &pm);
        let before = crate::shell::session_config::read(&pm, &pid);
        model.set_boot_target("Feed", &pm);
        let after = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(after.home_site, before.home_site, "a window type was written as a home site");
        assert_eq!(after.home_site_source, before.home_site_source);

        // A site option clicked after the config became Window.
        model.set_boot_kind("window", &pm);
        let before = crate::shell::session_config::read(&pm, &pid);
        model.set_boot_target("FOREIGNPEER/labs", &pm);
        let after = crate::shell::session_config::read(&pm, &pid);
        assert_eq!(after.boot_surface, before.boot_surface, "a site was written as a window type");
    }
}
