//! Renderer-neutral output types for the Settings window.
//!
//! Settings has a flat form layout with three sections (Appearance,
//! Rendering, Network). The output captures everything needed to draw
//! the form; section organization (h3 headings, layout) lives in the
//! renderer.

use crate::shell::windowing::window::WindowId;

/// Top-level output for one render pass of the Settings window.
#[derive(Debug, Clone)]
pub struct SettingsOutput {
    /// Used to scope per-window radio-group names so checked state in
    /// one Settings window doesn't bleed into another.
    pub window_id: WindowId,
    /// Tree path the state lives at — surfaced in the footer for
    /// transparency.
    pub state_path: String,
    /// Theme dropdown options (pre-flagged with `selected`).
    pub themes: Vec<ThemeOption>,
    /// Language dropdown options — the locale roster (pre-flagged `selected`).
    pub languages: Vec<LanguageOption>,
    /// "Site appearance" dropdown options — how the Content Site overlay is
    /// themed (its own theme / match system / a strict per-theme override).
    pub site_appearance: Vec<SiteAppearanceOption>,
    /// Whether the inspector panel should be shown.
    pub show_inspector: bool,
    /// Whether the app should auto-connect to known peers on startup.
    pub auto_connect: bool,
    /// Whether single-instance ("immutable") windows are enabled.
    pub singleton_windows: bool,
    /// Whether the warning bars across the top show (`SettingsState::top_banners`).
    pub top_banners: bool,
    /// Whether the command palette's key and button are offered (`SettingsState::command_palette`).
    pub command_palette: bool,
    /// The notification bell's mode (`SettingsState::notice_bell`).
    pub notice_bell: crate::base::notice_record::BellMode,
    /// Pop-ups on (`SettingsState::notice_popups`).
    pub notice_popups: bool,
    /// ⭐ **Each kind of notification and how it reaches the person** (toolset model §6 item 5) — one row per kind
    /// the SDK knows (`records::KINDS`), its choice read from the tree (not `SettingsState`: the SDK's `raise`
    /// applies it, on every host).
    pub notice_kinds: Vec<NoticeKindRow>,
    /// Whether boot re-opens the previous session's windows. Read only on the
    /// boot path, so its control carries a hint saying the change applies next
    /// time — a toggle with no visible effect otherwise reads as one that did
    /// not save.
    pub restore_windows: bool,
    /// Whether the status bar's live performance gauges are on.
    pub status_gauges: bool,
    /// "Memory for changes not yet saved" — the device's bound on unsaved bytes
    /// ([`crate::adapters::storage::persistence::unsaved_limit`]), pre-flagged `selected`. Not in
    /// the tree: a device setting, read before any peer opens.
    pub unsaved_limit: Vec<TargetOption>,
    /// The bound the store was opened with this load, as a label — what is in
    /// force until the next reload. `None` where there is no such store (native).
    pub unsaved_limit_in_force: Option<String>,
    /// "Window arrangement" options — how the window area lays its windows out
    /// (pre-flagged `selected`).
    pub windowing_modes: Vec<WindowingModeOption>,
    /// Set when the stored arrangement is **not** what is on screen, because
    /// the viewport is too narrow (`windowing_mode::effective`). Carries the
    /// mode actually in force, so the control can say so instead of looking
    /// broken.
    pub windowing_mode_overridden: Option<&'static str>,
    /// "Tile arrangement" options — how the **tiled** mode divides the surface
    /// ([`crate::shell::windowing::tiling::TilePreset`], pre-flagged `selected`). Shares
    /// [`WindowingModeOption`] because it is the same shape and the same
    /// control; a second identical struct would be a name, not a type.
    pub tile_presets: Vec<WindowingModeOption>,
    /// Is the tiled arrangement what is on screen right now? False means the
    /// control above it is stored-but-dormant, and it says so rather than
    /// implying the choice has an effect you can see.
    ///
    /// ⚠ True in **both** slot modes (`WindowingMode::parcelled`) — *Tiled with
    /// slots* and *Desks* apply the same arrangement, and reading this as
    /// `== Tiled` told anybody in Desks that a live control was dormant.
    pub tile_presets_in_force: bool,
    /// "New windows appear" options — where a newly-opened window lands in
    /// every list of windows ([`crate::shell::windowing::window_order::NewWindowAt`], pre-flagged
    /// `selected`). Shares [`WindowingModeOption`] for the same reason
    /// `tile_presets` does: same shape, same control.
    ///
    /// ⚠ **No `in_force` companion, deliberately.** Unlike the arrangement,
    /// this preference has an effect in every mode — it orders the column, the
    /// row, the taskbar, the Open Windows list, the tiles and the automatic
    /// fill — so there is no state in which it is dormant and nothing honest to
    /// dim it for.
    pub new_window_ats: Vec<WindowingModeOption>,
    /// Site & Surface settings, read from the session config entity.
    pub session: SessionSettings,
}

/// One "Window arrangement" option. Labels are translated, so owned.
#[derive(Debug, Clone)]
pub struct WindowingModeOption {
    /// The mode's stable key — what gets stored.
    pub value: &'static str,
    pub label: String,
    /// One line saying what this option **is** — rendered under its label.
    ///
    /// ⭐ Empty means *no description to show*, and the renderer draws nothing
    /// rather than an empty line. The tile arrangements share this struct and
    /// have none: their labels (*Columns*, *Grid*) are already the description,
    /// and a sentence restating a one-word label is noise.
    pub description: String,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct ThemeOption {
    pub value: &'static str,
    pub label: &'static str,
    pub selected: bool,
}

/// One language-picker option — the twin of [`ThemeOption`], driven by the
/// locale roster ([`crate::i18n::available_locales`]).
#[derive(Debug, Clone)]
pub struct LanguageOption {
    pub value: &'static str,
    pub label: &'static str,
    pub selected: bool,
}

/// One "Site appearance" option. Unlike [`ThemeOption`] the labels are computed
/// (e.g. `"Always Light"`), so these are owned `String`s.
#[derive(Debug, Clone)]
pub struct SiteAppearanceOption {
    /// The stored value: `"site"` / `"system"` / a registered theme name.
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// The "Site & Surface" settings section — a view onto the
/// [`SessionConfig`](crate::shell::session_config) spine (§5). The startup surface is a
/// **(peer, kind, target)** triple: which peer, what kind of surface (Chrome /
/// Site / Window), and which target on that peer. One row, declarative — pick
/// it, it's stored, boot honors it (handoff §5).
#[derive(Debug, Clone)]
pub struct SessionSettings {
    /// The boot-surface kind discriminant: `"chrome"` / `"site"` / `"window"`.
    /// The primary axis — drives the radio group and which target list is shown
    /// (it replaced the old profile-preset selector: pick the surface directly).
    pub boot_kind: &'static str,
    /// The peer dropdown — every reachable peer, the configured boot target
    /// pre-`selected`, default the system peer. Mirrors the command palette.
    pub peers: Vec<PeerOption>,
    /// The contextual target dropdown: site ids (kind=Site) or scope-filtered
    /// window-type names (kind=Window). Empty + `target_disabled` for Chrome.
    pub targets: Vec<TargetOption>,
    /// Chrome has no target → the target dropdown is disabled.
    pub target_disabled: bool,
    /// Whether the chrome ↔ site status-bar toggle is shown.
    pub show_toggle: bool,
    /// Whether Phase-1 fast paint is enabled (cut 2c): paint the remote home
    /// over HTTP while the peer boots. User-flippable kill switch.
    #[allow(dead_code)] // a held seam: the checkbox is unrendered while `boot_fast_paint::DISABLED_FOR_CONSOLIDATION` holds (`dom/settings.rs`, B-21)
    pub fast_paint: bool,
    /// Whether the overlay is locked (lockdown posture). Read-only in the UI
    /// for now — set by the per-domain deployment config (`site_mode.locked`).
    /// A user-facing locked toggle is deferred until it can be a deliberate,
    /// confirmed action (temp-password + documented recovery) so a tester can't
    /// strand themselves — the locked-surface SAFETY work, not this cut.
    pub locked: bool,
}

/// One peer in the startup-target dropdown.
#[derive(Debug, Clone)]
pub struct PeerOption {
    /// The peer id (the `<option value>` and what's persisted).
    pub id: String,
    /// Human label — display name + role glyph, as in the palette.
    pub label: String,
    pub selected: bool,
}

/// One target option (a site id or a window-type name) for the current kind.
#[derive(Debug, Clone)]
pub struct TargetOption {
    /// The stored value (site id or window-type name).
    pub value: String,
    /// Display label (today same as `value`).
    pub label: String,
    pub selected: bool,
}

/// One kind of notification, as Settings → Notifications offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeKindRow {
    /// The kind's id (`records::KINDS`) — the radio group's value prefix.
    pub kind: &'static str,
    /// i18n keys: its name, and what it is.
    pub label_key: &'static str,
    pub hint_key: &'static str,
    /// The person's choice, or the kind's default.
    pub chosen: crate::base::notice_record::Delivery,
}
