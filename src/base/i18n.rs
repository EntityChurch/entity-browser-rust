//! Locale registry — the single source of truth for the app's languages and
//! layout direction. **Theming's structural twin** (see `theme_tokens.rs`):
//! where a theme is `name → color map` + a `scheme` (ltr/dark render mode),
//! a locale is `id → (label, dir)` + eventually a message catalog. This
//! module is the i18n counterpart of the theme *registry* — it owns the roster
//! of locales, boot detection, persistence, and the act of driving `lang`/`dir`
//! onto the DOM. The message *catalog* (`t()` / `t_plural()`, the compiled-in
//! `en` strings, plural selection) is a separate layer that lands in P1; this
//! is P0 — the wiring that makes the app *announce* its locale and light up
//! `dir` correctly, useful on its own even before a single string is
//! translated. Design: `docs/architecture/reviews/DESIGN-I18N-L10N.md` (§3.2,
//! §5 P0); format ADR: `docs/adr/0001-i18n-catalog-format.md`.
//!
//! ## The `dir` primitive (the load-bearing part)
//!
//! `dir` is to layout what a theme's `scheme` is to color: an irreducible,
//! per-locale primitive with exactly two values (`ltr` / `rtl`). Applying a
//! locale sets `lang`/`dir` on **two** elements (implementation-review
//! finding, DESIGN §3.2):
//!
//! - the **shadow host** (`#dom-layer`) — the app renders into an open shadow
//!   root, and `dir` on `<html>` does *not* cross that boundary. The host's
//!   `dir` inherits inward (the same way `dom/style.rs` pushes theme vars
//!   across `:host`). Setting only `<html>` is a silent RTL no-op.
//! - `<html>` — for the **light DOM** that lives outside the shadow root
//!   (status bar, `#site-layer` overlay, loading screen, runtime banners).
//!
//! Both, every time. The localStorage mirror (`LANG_LS_KEY`) lets [`boot_choice`]
//! pick the locale synchronously at first paint — no flash, no wait on the tree
//! round-trip (the same paint-hint pattern the theme boot mirror uses, and the
//! same reason: the Worker-arm settings read returns the default until the
//! cache seeds, so we detect from `navigator`/localStorage directly).

/// A registered locale: a stable id, a human label for the Settings picker,
/// and its layout direction. The twin of [`crate::base::theme_tokens::Theme`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locale {
    /// BCP-47 language id, persisted in `SettingsState.language` (e.g. `"en"`).
    pub id: &'static str,
    /// Human label for the Settings picker (e.g. `"English"`).
    pub label: &'static str,
    /// Layout direction: `"ltr"` or `"rtl"`. The non-string primitive — twin of
    /// a theme's `scheme`. Emitted as the `dir` attribute on the shadow host +
    /// `<html>`.
    pub dir: &'static str,
    /// A development pseudo-locale (e.g. `en-XA`), never auto-selected by
    /// [`detect`] — it exists to surface RTL / hardcoded-string bugs, not to be
    /// a real user language. Explicitly pickable in Settings.
    pub pseudo: bool,
}

/// The default locale id — always complete, compiled in, frame one.
pub const DEFAULT: &str = "en";

/// The locale roster. **P0 ships the real `en` plus one pseudo-locale**
/// (`en-XA`), deliberately: `en-XA` forces `dir=rtl` with *no* string change,
/// so the shadow-host `dir` plumbing and every physical-CSS layout bug become
/// visible and testable end-to-end *now* — before any catalog or translation
/// exists ("don't get blindsided by RTL", DESIGN §5.1). In P1 the same id grows
/// its string-mangling transform (bracket + accent + pad) once `t()` exists;
/// today it is dir-only. Real target locales (`es`/`ar`/`he`) join here as
/// their catalogs land (P4) — one row each, exactly as adding a built-in theme
/// is one entry in `THEMES`.
pub const LOCALES: &[Locale] = &[
    Locale { id: "en", label: "English", dir: "ltr", pseudo: false },
    // First real target locales (P4). Labels are endonyms (each language's own
    // name — picker convention). Their catalogs are the `locales/*.json`
    // overlays baked at build time; `he`/`ar` carry `dir: "rtl"` — the primitive
    // that drives the whole logical-CSS layout flip. A locale is pickable from
    // this roster even under a lean `en`-only build (strings fall back to `en`,
    // but `dir` still flips) — the roster and the embedded catalog are
    // independent (see `locales/README.md`).
    Locale { id: "es", label: "Español", dir: "ltr", pseudo: false },
    Locale { id: "he", label: "עברית", dir: "rtl", pseudo: false },
    Locale { id: "ar", label: "العربية", dir: "rtl", pseudo: false },
    // The broader major-language roster. Endonym labels; `fa`/`ur` are RTL. A
    // row is pickable (and flips `dir`) as soon as it lands here; its catalog
    // (`locales/<id>.json`) can arrive later — until then strings fall back to
    // `en` (the roster and the embedded catalog are independent). Plural rules
    // for every id here are pinned in `plural_category`.
    Locale { id: "fr", label: "Français", dir: "ltr", pseudo: false },
    Locale { id: "de", label: "Deutsch", dir: "ltr", pseudo: false },
    Locale { id: "it", label: "Italiano", dir: "ltr", pseudo: false },
    Locale { id: "pt", label: "Português", dir: "ltr", pseudo: false },
    Locale { id: "nl", label: "Nederlands", dir: "ltr", pseudo: false },
    Locale { id: "sv", label: "Svenska", dir: "ltr", pseudo: false },
    Locale { id: "da", label: "Dansk", dir: "ltr", pseudo: false },
    Locale { id: "no", label: "Norsk", dir: "ltr", pseudo: false },
    Locale { id: "fi", label: "Suomi", dir: "ltr", pseudo: false },
    Locale { id: "ru", label: "Русский", dir: "ltr", pseudo: false },
    Locale { id: "uk", label: "Українська", dir: "ltr", pseudo: false },
    Locale { id: "pl", label: "Polski", dir: "ltr", pseudo: false },
    Locale { id: "cs", label: "Čeština", dir: "ltr", pseudo: false },
    Locale { id: "ro", label: "Română", dir: "ltr", pseudo: false },
    Locale { id: "el", label: "Ελληνικά", dir: "ltr", pseudo: false },
    Locale { id: "hu", label: "Magyar", dir: "ltr", pseudo: false },
    Locale { id: "tr", label: "Türkçe", dir: "ltr", pseudo: false },
    Locale { id: "zh", label: "中文", dir: "ltr", pseudo: false },
    Locale { id: "ja", label: "日本語", dir: "ltr", pseudo: false },
    Locale { id: "ko", label: "한국어", dir: "ltr", pseudo: false },
    Locale { id: "vi", label: "Tiếng Việt", dir: "ltr", pseudo: false },
    Locale { id: "th", label: "ไทย", dir: "ltr", pseudo: false },
    Locale { id: "id", label: "Bahasa Indonesia", dir: "ltr", pseudo: false },
    Locale { id: "hi", label: "हिन्दी", dir: "ltr", pseudo: false },
    Locale { id: "bn", label: "বাংলা", dir: "ltr", pseudo: false },
    Locale { id: "fa", label: "فارسی", dir: "rtl", pseudo: false },
    Locale { id: "ur", label: "اردو", dir: "rtl", pseudo: false },
    // Pseudo-locale: RTL, no translation. The RTL-blindside detector.
    Locale { id: "en-XA", label: "Pseudo (RTL)", dir: "rtl", pseudo: true },
];

/// The full roster (for the Settings picker). Twin of `all_themes()`.
pub fn available_locales() -> &'static [Locale] {
    LOCALES
}

/// Look up a locale by id. `None` for an unknown id.
pub fn locale(id: &str) -> Option<&'static Locale> {
    LOCALES.iter().find(|l| l.id == id)
}

/// Resolve a locale by id, falling back to [`DEFAULT`] (`en`) for an unknown or
/// stale id (e.g. a persisted locale from before it existed / after removal).
/// Never fails — the twin of theming's `lookup(name) -> DARK` fallback.
pub fn resolve(id: &str) -> &'static Locale {
    locale(id).unwrap_or_else(|| locale(DEFAULT).expect("en locale always present"))
}

// ---------------------------------------------------------------------------
// Boot detection, persistence, and applying `lang`/`dir` (wasm)
// ---------------------------------------------------------------------------

/// localStorage key mirroring the chosen locale id. The tree
/// (`SettingsState.language`) is the durable record, but it isn't readable
/// until peers boot; this mirror lets [`boot_choice`] pick the locale
/// synchronously at first paint. Twin of [`crate::base::theme_tokens::THEME_LS_KEY`].
pub const LANG_LS_KEY: &str = "entity_language";

#[cfg(target_arch = "wasm32")]
fn ls_get(key: &str) -> Option<String> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|ls| ls.get_item(key).ok().flatten())
}

#[cfg(target_arch = "wasm32")]
fn ls_set(key: &str, value: Option<&str>) {
    if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        match value {
            Some(v) => {
                let _ = ls.set_item(key, v);
            }
            None => {
                let _ = ls.remove_item(key);
            }
        }
    }
}

/// Detect the user's preferred locale from `navigator.language`, intersected
/// with the **selectable** (non-pseudo) roster, matching on the primary subtag
/// (`"en-US"` → `en`). Falls back to [`DEFAULT`]. Pseudo-locales are never
/// auto-detected — they are dev tools, chosen explicitly in Settings.
#[cfg(target_arch = "wasm32")]
pub fn detect() -> String {
    let nav_lang = web_sys::window()
        .map(|w| w.navigator())
        .and_then(|n| n.language())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let primary = nav_lang.split('-').next().unwrap_or("");
    LOCALES
        .iter()
        .filter(|l| !l.pseudo)
        .find(|l| l.id.eq_ignore_ascii_case(&nav_lang) || l.id.eq_ignore_ascii_case(primary))
        .map(|l| l.id.to_string())
        .unwrap_or_else(|| DEFAULT.to_string())
}

/// Native stub — no `navigator`; always the default.
#[cfg(not(target_arch = "wasm32"))]
pub fn detect() -> String {
    DEFAULT.to_string()
}

/// The locale to install at boot: the localStorage mirror if it names a known
/// locale, else the `navigator.language` [`detect`]ion, else [`DEFAULT`].
/// Twin of [`crate::base::theme_tokens::boot_choice`].
#[cfg(target_arch = "wasm32")]
pub fn boot_choice() -> String {
    ls_get(LANG_LS_KEY)
        .filter(|id| locale(id).is_some())
        .unwrap_or_else(detect)
}

/// Native stub — no localStorage; always the default.
#[cfg(not(target_arch = "wasm32"))]
pub fn boot_choice() -> String {
    DEFAULT.to_string()
}

/// Apply a locale, the twin of [`crate::base::theme_tokens::apply_and_persist`]:
///
/// 1. set the process-active locale (what [`t`] resolves against),
/// 2. bump [`locale_generation`] so the frame loop force-rebuilds every open
///    window ([`mark_all_dirty`]) — a language switch changes baked DOM *text*
///    (unlike a CSS-only theme flip), so per-window dirty flags aren't enough
///    (DESIGN §3.2, finding 1),
/// 3. (wasm) persist the boot mirror + drive `lang`/`dir` onto the shadow host
///    (`#dom-layer`, inherits into the shadow tree) **and** `<html>` (light DOM).
///
/// The durable tree write is the caller's job (`SettingsState`); this is the
/// runtime side. Steps 1–2 run on native too so `t()` + the generation counter
/// are unit-testable.
pub fn apply(id: &str) {
    let loc = resolve(id);
    set_active(loc.id);
    mark_all_dirty();
    #[cfg(target_arch = "wasm32")]
    {
        ls_set(LANG_LS_KEY, Some(loc.id));
        install_lang_dir(loc);
    }
}

/// Set `lang`/`dir` on the shadow host + `<html>`. Idempotent; safe to call at
/// boot (the `#dom-layer` host exists in the static HTML before the shadow root
/// attaches — the attribute persists and inheritance applies once shadow
/// content renders).
#[cfg(target_arch = "wasm32")]
pub fn install_lang_dir(loc: &Locale) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    // `<html>` — light DOM (status bar, site overlay, loading screen, banners)
    // and the document's declared language.
    if let Some(html) = document.document_element() {
        let _ = html.set_attribute("lang", loc.id);
        let _ = html.set_attribute("dir", loc.dir);
    }
    // Shadow host — `dir` on `<html>` does NOT cross the shadow boundary, so it
    // must be set here for the app's rendered UI to flip (DESIGN §3.2, finding
    // 2). The same boundary the theme layer already crosses for `:host` vars.
    if let Some(host) = document.get_element_by_id("dom-layer") {
        let _ = host.set_attribute("lang", loc.id);
        let _ = host.set_attribute("dir", loc.dir);
    }
}

// ===========================================================================
// P1 — the message catalog + `t()` (the string seam)
// ===========================================================================
//
// The twin of the theme *token* layer: raw English → a message **key** resolved
// through one indirection (`t(key, args)`), just as raw hex became `var(--tok)`.
// P1 stands up the seam and its reactivity primitive; the 358-string extraction
// is P4. Only a small seed catalog + the Settings demonstrators flow through
// `t()` today ("migrate no strings yet" — the mechanism-first / theming play).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// CLDR plural categories. `en`/`es` use only `One`/`Other`; `he` uses
/// `One`/`Two`/`Other`; `ar` uses all six. Category sets are pinned to the
/// authoritative CLDR cardinal rules (see [`plural_category`] + its vector
/// tests, and ADR-0001 §"Plural resolution"). The selector stays **honest**
/// about which categories it supports — that honesty was the single input that
/// could have flipped the bespoke-vs-Fluent decision (design §8); it did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

/// One catalog entry: a simple template, or a set of CLDR plural forms selected
/// by the `n` argument. Templates carry `{named}` slots interpolated (and
/// bidi-isolated) by [`t`] / [`t_plural`].
pub enum Message {
    Simple(&'static str),
    Plural(&'static [(PluralCategory, &'static str)]),
}

/// The compiled-in `en` base catalog — always complete, frame one (the twin of
/// the built-in `DARK` theme). Keys are dotted + namespaced by surface. P1 seeds
/// a small **base vocabulary** (shared across apps — translate once, extend
/// per-app, design §7) plus the Settings demonstrators actually wired through
/// `t()`; the long-tail extraction is P4.
pub const EN: &[(&str, Message)] = &[
    // -- base vocabulary (ecosystem-shareable common UI terms) --
    // Buttons/verbs — reused across every window; translate once, extend per-app.
    ("btn.save", Message::Simple("Save")),
    ("btn.cancel", Message::Simple("Cancel")),
    // Distinct from `btn.dismiss` on purpose: *dismiss* sends a notice away,
    // *close* leaves a surface you opened. Several locales land on one word for
    // both, which is the translator's call and not a reason to share a key.
    ("btn.close", Message::Simple("Close")),
    ("btn.delete", Message::Simple("Delete")),
    ("btn.copy", Message::Simple("Copy")),
    ("btn.connect", Message::Simple("Connect")),
    ("btn.edit", Message::Simple("Edit")),
    ("btn.refresh", Message::Simple("Refresh")),
    ("btn.back", Message::Simple("← Back")),
    ("btn.revert", Message::Simple("Revert")),
    ("btn.create", Message::Simple("Create")),
    ("btn.move", Message::Simple("Move")),
    ("btn.add_peer", Message::Simple("Add peer")),
    ("btn.find", Message::Simple("Find")),
    ("btn.count", Message::Simple("Count")),
    ("btn.trace", Message::Simple("Trace")),
    ("btn.dismiss", Message::Simple("Dismiss")),
    ("btn.reload", Message::Simple("Reload")),
    // The C7 update prompt. Says a new version is *available*, never that
    // anything is wrong — reloading is the user's call and at their
    // convenience, and the surrounding buttons (`btn.reload` / `btn.dismiss`)
    // are the existing shared ones.
    (
        "update.available",
        Message::Simple("A new version of Entity Browser is available."),
    ),
    ("btn.clear", Message::Simple("Clear")),
    ("btn.expand", Message::Simple("Expand")),
    ("btn.collapse", Message::Simple("Collapse")),
    // "Expand" fills the WINDOW; these fill the SCREEN. Two controls sit next
    // to each other in the app player, so the labels carry the distinction —
    // the glyphs alone (⤢ / ⛶) do not.
    ("btn.full_screen", Message::Simple("Full screen")),
    ("btn.fit_screen", Message::Simple("Fit screen")),
    ("btn.exit_full_screen", Message::Simple("Exit full screen")),
    // Field/section labels — common nouns shared across windows.
    ("label.status", Message::Simple("Status")),
    ("label.title", Message::Simple("Title")),
    ("label.peer", Message::Simple("Peer")),
    ("label.target", Message::Simple("Target")),
    ("label.address", Message::Simple("Address")),
    ("label.name", Message::Simple("Name")),
    ("label.label", Message::Simple("Label")),
    ("label.ice_servers", Message::Simple("Reflectors (STUN)")),
    // A relay is a different kind of thing from a reflector and the labels say
    // so: a reflector only tells you your own address, a relay forwards every
    // packet for you. Naming the protocol in parentheses keeps the field
    // findable for someone who was handed "TURN credentials" by an operator.
    ("label.relay", Message::Simple("Relay (TURN)")),
    ("label.relay_username", Message::Simple("Relay username")),
    ("label.relay_credential", Message::Simple("Relay credential")),
    ("label.role", Message::Simple("Role")),
    ("label.peer_id", Message::Simple("Peer ID")),
    // Deliberately NOT `label.peer_id`. This field is an *expectation* checked
    // against the dial, not the identifier of the thing being added — and it
    // reads as optional because it is. Sharing the plain label would put a
    // required-looking "Peer ID" box back at the top of a form whose whole
    // point is that you no longer need one.
    ("label.expected_peer_id", Message::Simple("Expected peer ID (optional)")),
    ("label.level", Message::Simple("Level")),
    ("label.results", Message::Simple("Results")),
    ("label.content", Message::Simple("Content")),
    ("label.system", Message::Simple("System")),
    ("label.user", Message::Simple("User")),
    // Generic switch verbs. One pair, shared by every on/off control, because
    // three adjacent switches that each invented their own verb ("Start
    // serving" / "Start serving the app") read as three different KINDS of
    // thing — and two of those verbs were the same word for different jobs,
    // which is precisely what made this surface unscannable. The row label says
    // what the switch is; the button says only which way it goes.
    //
    // Port forwarding deliberately keeps its own verb (`portmap_start`): it is
    // a REQUEST to a router that may be refused, not a switch this machine
    // controls, and it has an "Asking…" state that no switch has.
    ("label.turn_on", Message::Simple("Turn on")),
    ("label.turn_off", Message::Simple("Turn off")),
    ("label.state_path", Message::Simple("State: {path}")),
    // Target-selector option shared by File Transfer + Execute Console.
    ("label.remote_option", Message::Simple("Remote: {name}")),
    (
        "filetransfer.unreachable",
        Message::Simple("Can't reach this device right now. Its files will load again when it reconnects."),
    ),
    ("filetransfer.offers_failed", Message::Simple("Couldn't get the list of files this device is offering.")),
    // Transient status glyphs.
    ("status.copied", Message::Simple("Copied ✓")),
    ("status.loading", Message::Simple("Loading…")),
    ("status.saved", Message::Simple("saved")),
    ("status.stopped", Message::Simple("stopped")),
    // Status-bar durability label (capitalized, sentence position — distinct
    // from status.saved "saved" used as an inline chip).
    // Status-bar gauges (DESIGN-2026-09-16). The braille itself is aria-hidden,
    // so these labels are the ONLY thing a screen reader gets — they say the
    // reading in words, never "graph".
    ("statusbar.smoothness", Message::Simple("Smoothness: {ms} ms per second waiting")),
    (
        "statusbar.smoothness.tip",
        Message::Simple(
            "How much of each second this tab was held past one frame — the time taps and keys waited.",
        ),
    ),
    ("statusbar.drawing", Message::Simple("Drawing: {ms} ms per second")),
    (
        "statusbar.drawing.tip",
        Message::Simple("The part of the held time this app spent drawing its own windows."),
    ),
    ("statusbar.top_app", Message::Simple("{app}: {ms} ms per second, reported by the app")),
    (
        "statusbar.top_app.tip",
        Message::Simple("The busiest app that reports its own work. Most apps report nothing."),
    ),
    ("statusbar.saved", Message::Simple("Saved")),
    ("statusbar.not_saved", Message::Simple("Not saved")),
    // Inline on/off state words (system-peers posture line).
    ("status.on", Message::Simple("on")),
    ("status.off", Message::Simple("off")),
    // -- status chips (components::conn_chip / auth_chip) --
    ("chip.connected", Message::Simple("Connected")),
    ("chip.connecting", Message::Simple("Connecting…")),
    ("chip.offline", Message::Simple("Offline")),
    ("chip.not_connected", Message::Simple("Not connected")),
    ("chip.cant_connect", Message::Simple("Can't connect")),
    ("chip.authorized", Message::Simple("Authorized")),
    ("chip.not_authorized", Message::Simple("Not authorized")),
    ("chip.not_verified", Message::Simple("Not verified")),
    // -- service chips (components::service_chip) --
    // The third vocabulary, for a switch on THIS device rather than the state
    // of a peer. Five words and not two: a person told only "not on" cannot
    // tell whether to wait, to flip something else, or to go and reconfigure a
    // router — which is the one-sentence failure this whole area exists to end.
    ("chip.service_on", Message::Simple("On")),
    ("chip.service_incomplete", Message::Simple("Incomplete")),
    ("chip.service_pending", Message::Simple("Asking…")),
    ("chip.service_refused", Message::Simple("Refused")),
    ("chip.service_off", Message::Simple("Off")),
    // -- execute console surface --
    ("execute.handler", Message::Simple("Handler")),
    ("execute.operation", Message::Simple("Operation")),
    ("execute.handler_uri", Message::Simple("Handler URI")),
    ("execute.resource", Message::Simple("Resource")),
    ("execute.execute", Message::Simple("Execute")),
    ("execute.guided", Message::Simple("Guided")),
    ("execute.raw", Message::Simple("Raw")),
    // -- peer connections surface --
    ("peers.connect_device", Message::Simple("Connect by address")),
    ("peers.pair_qr", Message::Simple("Pair a device (QR)")),
    ("peers.scan_qr", Message::Simple("Scan a QR code")),
    (
        "peers.scan_hint",
        Message::Simple("Scan this from another device to connect it here."),
    ),
    ("peers.show_qr", Message::Simple("Show QR code")),
    ("peers.reconnect", Message::Simple("Reconnect")),
    ("peers.forget", Message::Simple("Forget")),
    // -- peer management window --
    ("peers.add_a_peer", Message::Simple("Add a peer")),
    ("peers.col_peer_id", Message::Simple("Peer ID")),
    ("peers.col_kind", Message::Simple("Kind")),
    ("peers.group_system", Message::Simple("System peers")),
    ("peers.group_system_sub", Message::Simple("always-on")),
    ("peers.group_user", Message::Simple("Your peers")),
    ("peers.group_user_sub", Message::Simple("created by you")),
    ("peers.open_tree", Message::Simple("Tree")),
    ("peers.start", Message::Simple("Start")),
    ("peers.stop", Message::Simple("Stop")),
    ("peers.footer_workers", Message::Simple("{peers} — 1 boot + {workers}")),
    // create-peer kind one-line descriptions (S6). Keep the technical acronyms
    // (IndexedDB/OPFS/Web Worker) verbatim; translate the surrounding prose.
    (
        "peers.kind_desc.frontend",
        Message::Simple("Main thread of this tab, in-memory. Temporary — cleared when you reload."),
    ),
    (
        "peers.kind_desc.frontend_idb",
        Message::Simple("Main thread of this tab, saved to IndexedDB. Survives reload."),
    ),
    (
        "peers.kind_desc.backend_memory",
        Message::Simple("A background Web Worker, in-memory. Temporary — cleared when you reload."),
    ),
    (
        "peers.kind_desc.backend_opfs",
        Message::Simple("A background Web Worker, saved to OPFS. Survives reload."),
    ),
    (
        "peers.kind_desc.native",
        Message::Simple("A separate native desktop process with its own on-disk store. Saved."),
    ),
    // create-peer kind short labels + unavailability reasons.
    ("peers.kind_label.frontend", Message::Simple("This tab · temporary")),
    ("peers.kind_label.frontend_idb", Message::Simple("This tab · saved")),
    ("peers.kind_label.backend_memory", Message::Simple("Background · temporary")),
    ("peers.kind_label.backend_opfs", Message::Simple("Background · saved")),
    ("peers.kind_label.native", Message::Simple("Native app · saved")),
    (
        "peers.kind_unavail.worker_mode",
        Message::Simple("not available in worker mode"),
    ),
    (
        "peers.kind_unavail.web_worker",
        Message::Simple("needs Web Worker support"),
    ),
    ("peers.kind_unavail.opfs", Message::Simple("needs OPFS storage")),
    ("peers.kind_unavail.desktop", Message::Simple("desktop app only")),
    // -- boot-surface descriptions --
    ("boot_surface.chrome", Message::Simple("Window chrome")),
    ("boot_surface.site", Message::Simple("Content site")),
    ("boot_surface.site_named", Message::Simple("Content site: {id}")),
    ("boot_surface.window", Message::Simple("Window: {label}")),
    // -- window-chrome tooltips (title attrs) --
    ("tooltip.window_grow", Message::Simple("Grow — half a screen taller")),
    ("tooltip.window_grow_wide", Message::Simple("Grow — half a screen wider")),
    ("tooltip.close_window", Message::Simple("Close window")),
    ("tooltip.open_windows", Message::Simple("Open windows")),
    ("tooltip.fill_window", Message::Simple("Fill the window")),
    ("tooltip.restore_size", Message::Simple("Back to normal size")),
    ("tooltip.fill_screen", Message::Simple("Fill the whole screen")),
    ("tooltip.leave_full_screen", Message::Simple("Back to the window")),
    ("tooltip.fit_screen", Message::Simple("Size this window so the app's whole screen shows at this width")),
    ("tooltip.window_size_grip", Message::Simple("Drag to change this window's height. Double-click for its default height.")),
    // The same sentence on the other axis — the scrolling row's grip
    // (`crate::shell::windowing::windowing_mode::Layout::Row`). ⚠ Two strings and not one with a
    // substituted noun: *height* and *width* decline differently in several of
    // the thirty locales, and a slot would make the translator guess which.
    ("tooltip.window_width_grip", Message::Simple("Drag to change this window's width. Double-click for its default width.")),
    ("tooltip.maximize_window", Message::Simple("Maximize window")),
    ("tooltip.restore_window", Message::Simple("Restore window")),
    ("tooltip.menu", Message::Simple("Menu")),
    ("tooltip.back", Message::Simple("Back")),
    ("tooltip.site_home", Message::Simple("Go to site home")),
    ("tooltip.unsaved", Message::Simple("Unsaved changes")),
    // -- input placeholders --
    ("kb.title_placeholder", Message::Simple("Article title")),
    ("theme.name_placeholder", Message::Simple("name (a-z, 0-9, dashes)")),
    // Built-in theme names, keyed `theme.<name>` (dashes → underscores) and
    // resolved by `theme_tokens::display_label`. The descriptive words are
    // translated; the scheme proper nouns (Solarized, Nord, Dracula, Gruvbox,
    // Monokai) name a specific published palette and stay as written, the way
    // a typeface name would.
    ("theme.dark", Message::Simple("Dark")),
    ("theme.light", Message::Simple("Light")),
    ("theme.sepia", Message::Simple("Sepia")),
    ("theme.neon", Message::Simple("Neon")),
    ("theme.solarized_dark", Message::Simple("Solarized Dark")),
    ("theme.solarized_light", Message::Simple("Solarized Light")),
    ("theme.nord", Message::Simple("Nord")),
    ("theme.nord_light", Message::Simple("Nord Light")),
    ("theme.dracula", Message::Simple("Dracula")),
    ("theme.gruvbox_dark", Message::Simple("Gruvbox Dark")),
    ("theme.gruvbox_light", Message::Simple("Gruvbox Light")),
    ("theme.monokai", Message::Simple("Monokai")),
    // Site-appearance dropdown.
    ("theme.site_theme", Message::Simple("Site's theme")),
    ("theme.match_system", Message::Simple("Match the app theme")),
    ("theme.always", Message::Simple("Always {theme}")),
    ("diag.parse_error", Message::Simple("Line {line}, column {col}: expected {expected}, found {found}.")),
    ("diag.expected_value", Message::Simple("a value")),
    ("diag.expected_number", Message::Simple("a number")),
    // User-theme name/scheme validation — surfaced on the Theme Editor status
    // line, so user-facing despite reading like developer errors.
    ("theme.err_name_empty", Message::Simple("theme name is empty")),
    (
        "theme.err_name_too_long",
        Message::Simple("theme name too long (max {max})"),
    ),
    (
        "theme.err_name_charset",
        Message::Simple("theme name must be lowercase letters, digits, and dashes"),
    ),
    (
        "theme.err_name_reserved",
        Message::Simple("“{name}” is a reserved appearance mode"),
    ),
    (
        "theme.err_name_builtin",
        Message::Simple("“{name}” is a built-in theme"),
    ),
    (
        "theme.err_scheme",
        Message::Simple("scheme must be “dark” or “light”, got “{got}”"),
    ),
    ("theme.err_no_tokens", Message::Simple("theme has no token values")),
    ("theme.label_placeholder", Message::Simple("display label")),
    // -- file transfer surface --
    (
        "filetransfer.no_results",
        Message::Simple("List or pull a file to see results."),
    ),
    ("filetransfer.device", Message::Simple("Device")),
    ("filetransfer.shared_files", Message::Simple("Shared files")),
    ("filetransfer.send_file", Message::Simple("Send a file")),
    ("filetransfer.from_peer", Message::Simple("From peer")),
    ("filetransfer.results", Message::Simple("Results")),
    ("filetransfer.pull_selected", Message::Simple("\u{2b07} Pull selected file")),
    ("filetransfer.keep_selected", Message::Simple("Save to {place}")),
    // Renders verbatim on the Pull card (`PullOutcome::Failed`), so the frame is
    // a catalog string and `{why}` carries the model's own English detail —
    // `doctor.rs`'s rule: the reasoning stays in the model, the wording here.
    (
        "filetransfer.pull_bad_content_id",
        Message::Simple("Unreadable content id: {why}"),
    ),
    ("filetransfer.upload_file", Message::Simple("Upload a file")),
    ("filetransfer.title_files", Message::Simple("Files — {label}")),
    ("filetransfer.not_shared", Message::Simple("They haven\u{2019}t shared anything with this device yet. A folder they share with you appears in Files.")),
    ("filetransfer.browse_shared", Message::Simple("Browse shared files")),
    ("filetransfer.share_empty", Message::Simple("This share is empty.")),
    // Distinct from `share_empty`, and the distinction is the whole fix: an
    // empty share is a peer that mounted a folder with nothing in it; THIS is a
    // peer with no folder to mount at all — every browser peer, which cannot
    // have one. It used to arrive as a red protocol error beside a file that
    // was transferring perfectly through the offers half.
    (
        "filetransfer.no_share",
        Message::Simple("This peer shares no folder — only files it offers directly."),
    ),
    ("filetransfer.offering", Message::Simple("Files you are offering")),
    (
        "filetransfer.offer_hint",
        Message::Simple(
            "Anyone you have met can pull these from this device — you do not \
             need to be connected when you put one up. Up to {limit} per file.",
        ),
    ),
    ("filetransfer.offer_file", Message::Simple("\u{2b06} Offer a file from this device")),
    ("filetransfer.offer_from_files", Message::Simple("Offer something from File Manager")),
    ("filetransfer.kept_moved", Message::Simple("Apps kept {n} file(s) here. They are listed in File Manager, where you can download them or offer them to peers.")),
    ("filetransfer.open_files", Message::Simple("Open File Manager")),
    (
        "filetransfer.offer_none",
        Message::Simple("You are not offering anything."),
    ),
    ("filetransfer.stop_offering", Message::Simple("Stop offering")),
    ("filetransfer.save_to_device", Message::Simple("Download")),
    ("filetransfer.from_app", Message::Simple("From {app}")),
    ("filetransfer.kept_title", Message::Simple("Kept by apps — here only")),
    ("filetransfer.offer_to_peers", Message::Simple("Offer to peers")),
    (
        "filetransfer.save_failed",
        Message::Simple("Could not download {name}: {why}"),
    ),
    ("files.export_tar", Message::Simple("Download all (.tar.gz)")),
    ("files.export_zip", Message::Simple("Download all (.zip)")),
    ("files.show_in_tree", Message::Simple("Show in Entity Tree")),
    ("files.exporting", Message::Simple("Packing {n} files…")),
    ("files.exported", Message::Simple("Downloaded {name}: {n} files.")),
    ("files.exported_partial", Message::Simple("Downloaded {name} with {n} files; {left} could not be read and were left out.")),
    // `B-153` H7: refused before a file is read. No reload advice: a reload
    // cannot make a folder fit, and it discards writes still waiting for the disk.
    ("files.export_no_room", Message::Simple("This export was not started: it holds every file in memory at once, about {needs} for {total} of files, and this tab has {left} left. Export one folder at a time.")),
    ("files.place_hub", Message::Simple("Files Hub")),
    ("files.app_output", Message::Simple("App output")),
    ("files.hint_hub", Message::Simple("Your files. Nothing here is shared until you share a folder, and then only with the people you choose.")),
    ("files.add_file", Message::Simple("Add a file from this device")),
    ("files.drop_hint", Message::Simple("…or drop files onto this window.")),
    ("files.add_failed", Message::Simple("Could not add {name}: {why}")),
    ("files.upload_confirm", Message::Simple("This upload is {n} files ({size}). It runs in the background and can take a while. Upload them?")),
    ("files.upload_go", Message::Simple("Upload")),
    ("files.upload_progress", Message::Simple("Uploading {done} of {total} files — {size_done} of {size_total}")),
    ("files.upload_stop", Message::Simple("Stop")),
    ("files.upload_done", Message::Simple("Uploaded {done} files.")),
    ("files.upload_stopped", Message::Simple("Upload stopped: {done} of {total} files added; the rest were not.")),
    ("files.upload_some_failed", Message::Simple("Uploaded {done} files; {failed} could not be added. First: {name}: {why}")),
    ("files.upload_also_failed", Message::Simple("Also not added: {names}.")),
    ("files.upload_also_failed_more", Message::Simple("Also not added: {names}, and {more} more.")),
    ("files.read_changed", Message::Simple("it changed or moved on disk while it was being uploaded. Pick it again to add it.")),
    ("files.read_failed", Message::Simple("this browser couldn\u{2019}t read it ({why}).")),
    ("deviceauth.connected", Message::Simple("New connections to your desktop see nothing until you share with them.")),
    ("deviceauth.review", Message::Simple("Review")),
    // `B-223`: B, the desktop's own peer, stopped answering the window. `{time}`
    // is a clock time in the reader's locale ("14:02", or "Dec 7, 14:02").
    ("backendsilent.since", Message::Simple("The desktop's background service hasn't answered since {time}.")),
    ("backendsilent.retry", Message::Simple("Retry")),
    (
        "feed.public_on",
        Message::Simple("Your feed is public: anyone who can reach this device can read your posts."),
    ),
    (
        "feed.public_off",
        Message::Simple("Your feed is private: nobody can read your posts until you share it."),
    ),
    ("feed.make_public", Message::Simple("Make my feed public")),
    ("files.new_folder", Message::Simple("New folder")),
    // ⭐ `B-131` — the file manager's own words.
    ("files.up", Message::Simple("Up one level")),
    ("files.upload", Message::Simple("Upload")),
    ("files.upload_folder", Message::Simple("Upload folder")),
    ("files.search_placeholder", Message::Simple("Search by name")),
    ("files.no_results", Message::Simple("Nothing here matches.")),
    ("files.found_in", Message::Simple("in {where}")),
    ("files.col_name", Message::Simple("Name")),
    ("files.col_kind", Message::Simple("Kind")),
    (
        "files.items",
        Message::Plural(&[(PluralCategory::One, "{n} item"), (PluralCategory::Other, "{n} items")]),
    ),
    ("files.app_storage", Message::Simple("App storage")),
    ("files.rename", Message::Simple("Rename")),
    ("files.more", Message::Simple("More")),
    ("files.new_folder_here", Message::Simple("Name of the new folder")),
    ("files.rename_to", Message::Simple("Rename {name} to")),
    ("files.open_with", Message::Simple("Open with…")),
    ("files.open_with_title", Message::Simple("Open {name} with")),
    ("files.open_with_none", Message::Simple("No app here says it opens .{ext} files.")),
    ("files.open_with_no_ext", Message::Simple("{name} has no file ending, so no app says it opens it.")),
    ("files.open_with_pending", Message::Simple("Still asking {n} more apps what they open…")),
    ("files.open_with_view", Message::Simple("{app} (view only)")),
    ("files.access", Message::Simple("Apps ({n})")),
    ("files.access_title", Message::Simple("Apps that can open {name}:")),
    ("files.access_none", Message::Simple("No app can open {name} now.")),
    ("files.access_can_edit", Message::Simple("{app} — can view and change it")),
    ("files.access_can_view", Message::Simple("{app} — can view it")),
    ("files.access_remove", Message::Simple("Remove")),
    ("files.access_remove_hint", Message::Simple("{app} will no longer be able to open {name}")),
    ("files.access_removed", Message::Simple("Removed — that app can no longer open {name}")),
    ("files.access_unknown_app", Message::Simple("An app that is no longer installed")),
    ("files.open_with_other_apps", Message::Simple("Other apps — not made for this kind of file, they may not read it:")),
    ("files.open_with_more", Message::Simple("Try another app…")),
    ("files.delete_confirm", Message::Simple("Delete {name}? This can\u{2019}t be undone.")),
    (
        "files.delete_folder_confirm",
        Message::Simple("Delete the folder {name} and everything in it? Anyone it is shared with loses it too. This can\u{2019}t be undone."),
    ),
    ("files.moving", Message::Simple("Moving {name}. Open the folder it should go in, then press Move here.")),
    ("files.move_here", Message::Simple("Move here")),
    ("files.renamed", Message::Simple("Renamed to {name}.")),
    ("files.rename_failed", Message::Simple("Could not rename {name}: {why}")),
    ("files.deleted", Message::Simple("Deleted {name}.")),
    ("files.moved", Message::Simple("Moved {name}.")),
    ("files.bad_name", Message::Simple("That name can\u{2019}t be used: {why}")),
    ("files.err_exists", Message::Simple("There\u{2019}s already something called {name} here.")),
    ("files.err_gone", Message::Simple("{name} isn\u{2019}t there any more.")),
    ("files.err_into_itself", Message::Simple("A folder can\u{2019}t go inside itself.")),
    ("files.err_not_folder", Message::Simple("{name} can\u{2019}t go inside a file.")),
    ("files.err_other", Message::Simple("Could not change {name}: {why}")),
    ("files.err_changed", Message::Simple("{name} changed somewhere else while this was happening, so it was left as it is now. Nothing was lost. Have a look, then try again.")),
    ("files.kind_folder", Message::Simple("Folder")),
    ("files.kind_picture", Message::Simple("Picture")),
    ("files.kind_document", Message::Simple("Document")),
    ("files.kind_spreadsheet", Message::Simple("Spreadsheet")),
    ("files.kind_presentation", Message::Simple("Presentation")),
    ("files.kind_pdf", Message::Simple("PDF document")),
    ("files.kind_text", Message::Simple("Text")),
    ("files.kind_sound", Message::Simple("Sound")),
    ("files.kind_video", Message::Simple("Video")),
    ("files.kind_archive", Message::Simple("Archive")),
    ("files.kind_code", Message::Simple("Code")),
    ("files.kind_other", Message::Simple("File")),
    // ⭐ `B-328` step 1b: a link's second line, its target as written (never followed).
    ("files.link_to", Message::Simple("link → {target}")),
    ("files.find_pictures", Message::Simple("Pictures")),
    ("files.find_documents", Message::Simple("Documents")),
    ("files.find_sound", Message::Simple("Sound")),
    ("files.find_video", Message::Simple("Video")),
    ("appfs.pick_folder", Message::Simple("{app} asks for a folder")),
    ("appfs.pick_open", Message::Simple("{app} asks to open a file")),
    ("appfs.handoff_why", Message::Simple("{app} will get a copy of the file you choose.")),
    ("appfs.from_device", Message::Simple("From this device…")),
    ("appfs.pick_save", Message::Simple("Save from {app}")),
    ("appfs.reach_write", Message::Simple("{app} will be able to read and change what you choose here, and nothing else in {place}.")),
    ("appfs.reach_read", Message::Simple("{app} will be able to read what you choose here, and nothing else in {place}.")),
    ("appfs.choose_folder", Message::Simple("Choose this folder")),
    ("appfs.choose_all", Message::Simple("Choose all of {place}")),
    ("appfs.save_here", Message::Simple("Save here")),
    ("appfs.replace", Message::Simple("Replace {name}")),
    ("appfs.not_this_kind", Message::Simple("{app} does not open this kind of file")),
    // `B-250`: the hand between apps — the chooser drawn over the sending app.
    ("hand.title_open", Message::Simple("{from} hands {name} on, to open")),
    ("hand.title_run", Message::Simple("{from} hands {name} on, to run")),
    ("hand.title_verb", Message::Simple("{from} hands {name} on ({verb})")),
    ("hand.why", Message::Simple("Which app takes it? It is given this one item, nothing else of {from}’s.")),
    ("hand.why_with", Message::Simple("Which app takes it? It is given this item and, to read, {with} — nothing else of {from}’s.")),
    ("hand.in_window", Message::Simple("{app} — in its open window")),
    ("hand.in_window_n", Message::Simple("{app} — open window {n}")),
    ("hand.open_new", Message::Simple("Open new")),
    ("hand.open_new_title", Message::Simple("Open {app} in a new window")),
    ("hand.default", Message::Simple("{app} (default)")),
    ("hand.output_folder", Message::Simple("{name} — output")),
    ("files.share_folder", Message::Simple("Share")),
    ("files.share_with", Message::Simple("Share with")),
    ("files.shared_with_nobody", Message::Simple("Only this device can see this folder.")),
    // ⭐ Shared with me — folders other peers share with this one, read live.
    ("files.place_shared_with_me", Message::Simple("Shared with me")),
    (
        "files.hint_shared_with_me",
        Message::Simple("Folders other peers have shared with you. Their files open from that peer; nothing is copied here."),
    ),
    ("files.shared_refresh", Message::Simple("Ask again")),
    (
        "files.shared_no_devices",
        Message::Simple("No peers yet. Connect to one in Peer Connections, and folders it shares with you show up here."),
    ),
    ("files.col_folder", Message::Simple("Folder")),
    ("files.col_from", Message::Simple("From")),
    (
        "files.shared_asking",
        Message::Plural(&[
            (PluralCategory::One, "Asking {n} peer\u{2026}"),
            (PluralCategory::Other, "Asking {n} peers\u{2026}"),
        ]),
    ),
    (
        "files.shared_nothing_from",
        Message::Simple("Nothing shared with you from: {names}."),
    ),
    ("files.shared_away", Message::Simple("Can\u{2019}t reach right now: {names}.")),
    (
        "files.shared_not_shared",
        Message::Simple("{name} hasn\u{2019}t shared this with you."),
    ),
    ("files.shared_unreachable", Message::Simple("Can\u{2019}t reach {name} right now.")),
    ("files.shared_faulted", Message::Simple("{name} answered with an error: {why}")),
    ("files.shared_folder_from", Message::Simple("{folder}, from {name}")),
    (
        "files.shared_live_note",
        Message::Simple("These files are on {name}. Saving one copies just that file here."),
    ),
    ("files.shared_opening", Message::Simple("Opening the folder on {name}\u{2026}")),
    ("files.sharing_title", Message::Simple("{folder} \u{b7} {count}")),
    ("files.sharing_inside", Message::Simple("{dir} is part of {folder}. Sharing is set for all of {folder}, not one folder inside it.")),
    ("files.sharing_manage", Message::Simple("Sharing for {folder}")),
    ("files.share_hub_confirm", Message::Simple("This shares the files at the top of {folder} ({count}) with {name}, and whatever is added there later. The folders beside them are shared one by one.")),
    ("files.share_hub_yes", Message::Simple("Share {folder}")),
    ("files.shared", Message::Simple("{name} is now shared.")),
    ("files.share_stopped", Message::Simple("Stopped sharing {name}.")),
    ("files.sync_share_first", Message::Simple("share it with someone first")),
    ("files.role_view", Message::Simple("Can view")),
    ("files.role_edit", Message::Simple("Can edit")),
    ("files.roles_note", Message::Simple("Can view: they open it here and can save a copy to their files. Can edit: they add it to their files and it stays in sync both ways, earlier versions included.")),
    ("files.role_edit_set", Message::Simple("They can edit {name} now. Once they add it to their files, it stays in sync both ways.")),
    ("files.role_view_set", Message::Simple("They can view {name} now. What they already have stays with them, but no longer syncs.")),
    ("files.col_access", Message::Simple("Your access")),
    ("files.add_to_my_files", Message::Simple("Add to {place}")),
    ("files.added_here", Message::Simple("Added to {place}, in sync both ways.")),
    ("files.save_copy", Message::Simple("Save a copy to {place}")),
    ("files.save_copy_note", Message::Simple("{name} lets you view this folder. A copy you save is yours, and it won\u{2019}t change when theirs does.")),
    ("files.copy_saving", Message::Simple("Saving a copy of {name}\u{2026}")),
    ("files.copy_saved", Message::Simple("Saved a copy of {name} to {place}. Files copied: {n}.")),
    ("files.copy_partial", Message::Simple("Saved a copy of {name}, but {missing} couldn\u{2019}t be copied (files copied: {n}). The first: {why}")),
    ("files.copy_short", Message::Simple("Saved a copy of {name} (files copied: {n}), but it isn\u{2019}t complete: the folder is too large to copy in full, or holds things that aren\u{2019}t files.")),
    ("files.copy_failed", Message::Simple("Couldn\u{2019}t save a copy of {name}: {why}")),
    ("files.page_prev", Message::Simple("Previous")),
    ("files.page_next", Message::Simple("Next")),
    ("files.page_of", Message::Simple("Page {page} of {pages} · {n} items")),
    ("files.synced_with", Message::Simple("Syncs with {names}")),
    ("files.keep_live_only", Message::Simple("{name} lets you view this folder, not edit it. You can save a copy to {place} instead.")),
    ("files.keeping", Message::Simple("Adding {name} to {place}\u{2026}")),
    ("files.keep_failed", Message::Simple("Couldn\u{2019}t add {name} to {place}: {why}")),
    ("files.sync_now", Message::Simple("Sync now")),
    ("files.syncing", Message::Simple("Syncing\u{2026}")),
    ("files.kept_status_unversioned", Message::Simple("{name} has this folder but hasn\u{2019}t turned on syncing for it, so there is nothing to bring over from them yet.")),
    ("files.kept_status_missing", Message::Simple("Files on this peer: {held} of {files}. Not here yet: {names}")),
    ("files.name_person", Message::Simple("Name them")),
    ("files.name_person_ask", Message::Simple("What do you call {name}? Only you see this name.")),
    ("files.lift_dir", Message::Simple("Make it a folder of its own")),
    ("files.lifted", Message::Simple("{name} is a folder of its own now. It isn\u{2019}t shared with anyone until you share it.")),
    ("files.lift_failed", Message::Simple("Couldn\u{2019}t make {name} a folder of its own: {why}")),
    ("files.sync_row_none", Message::Simple("Not synced yet")),
    ("files.sync_row_current", Message::Simple("In sync")),
    ("files.sync_row_current_since", Message::Simple("In sync since {when}")),
    ("files.sync_row_away", Message::Simple("Couldn\u{2019}t reach them at the last sync")),
    ("files.sync_row_away_since", Message::Simple("Couldn\u{2019}t reach them since {when}")),
    ("files.sync_row_refused", Message::Simple("Reached them, but they turned down the sync")),
    ("files.sync_row_gone", Message::Simple("Reached them, but they no longer have this folder")),
    ("files.sync_row_failed", Message::Simple("The last sync with them didn\u{2019}t work")),
    ("files.sync_row_missing", Message::Simple("Some files haven\u{2019}t come over yet")),
    ("files.sync_row_waiting", Message::Simple("Has a conflict to settle first, then their changes come over")),
    ("files.sync_row_unversioned", Message::Simple("Hasn\u{2019}t turned on syncing for this folder yet")),
    ("files.sync_all_here", Message::Simple("Every file is on this peer.")),
    ("files.people", Message::Simple("People")),
    ("files.shared_with_you", Message::Simple("Shared it with you")),
    ("files.stop_sharing_everyone", Message::Simple("Stop sharing with everyone")),
    ("files.sync_current", Message::Simple("{name} is up to date with {owner}, and every file is on this peer.")),
    ("files.sync_kept_not_current", Message::Simple("Every file in {name} is on this peer, but {owner} couldn\u{2019}t be reached to check for changes.")),
    ("files.sync_missing", Message::Simple("{name}: files not on this peer yet: {n}. They\u{2019}ll come over when {owner} can be reached.")),
    ("files.sync_missing_why", Message::Simple("{name}: files not on this peer yet: {n}. The last sync stopped: {why}")),
    ("files.sync_not_landed", Message::Simple("Nothing in {name} has come over from {owner} yet. The sync stopped: {why}")),
    ("files.sync_not_landed_bare", Message::Simple("Nothing in {name} has come over from {owner} yet.")),
    ("files.sync_incomplete", Message::Simple("{name} isn\u{2019}t complete on this peer. The last sync stopped: {why}")),
    ("files.sync_conflicts", Message::Simple("{name}: files changed on both peers: {n}. Pick which version to keep.")),
    ("files.conflict_row", Message::Simple("{name} was changed on both peers.")),
    ("files.conflict_keep_ours", Message::Simple("Keep this peer\u{2019}s")),
    ("files.conflict_keep_theirs", Message::Simple("Keep {name}\u{2019}s")),
    ("files.conflict_settled", Message::Simple("Kept one version of {name}.")),
    ("files.conflict_failed", Message::Simple("Couldn\u{2019}t settle {name}: {why}")),
    ("files.sync_waiting", Message::Simple("{name}: {owner} has a conflict to settle first. Nothing here was changed; syncing picks up after.")),
    ("files.take_anyway", Message::Simple("Take {name}’s version anyway")),
    ("files.conflict_holds_them", Message::Simple("{name} won’t take your changes to this folder until these are settled.")),
    ("files.conflict_compare", Message::Simple("Compare")),
    ("files.row_conflict", Message::Simple("Changed on both peers")),
    ("files.conflict_keep_both", Message::Simple("Keep both")),
    ("files.conflict_copy_label", Message::Simple("conflict copy")),
    ("files.conflict_kept_both", Message::Simple("Kept both versions of {name}. The other one is now {copy}.")),
    ("files.compare_loading", Message::Simple("Reading both versions\u{2026}")),
    ("files.compare_failed", Message::Simple("Couldn\u{2019}t read both versions: {why}")),
    ("files.compare_mine", Message::Simple("This peer\u{2019}s version \u{b7} {size}")),
    ("files.compare_theirs", Message::Simple("{name}\u{2019}s version \u{b7} {size}")),
    ("files.compare_mine_deleted", Message::Simple("This peer deleted it.")),
    ("files.compare_theirs_deleted", Message::Simple("{name} deleted it.")),
    ("files.compare_not_text", Message::Simple("Not text \u{2014} only the sizes can be compared.")),
    ("files.compare_too_many", Message::Simple("Too many changes to show line by line.")),
    ("files.compare_file", Message::Simple("{name} \u{b7} {size}")),
    ("files.keep_both_on_note", Message::Simple("If a file is changed on two devices at once, both copies are kept.")),
    ("files.keep_both_off_note", Message::Simple("If a file is changed on two devices at once, you choose which to keep.")),
    ("files.keep_both_applies", Message::Simple("A change applies after your devices next sync this folder. For a folder you share with someone else, it applies once they have taken your change.")),
    ("files.keep_both_turn_on", Message::Simple("Keep both copies instead")),
    ("files.keep_both_turn_off", Message::Simple("Let me choose instead")),
    ("files.keep_both_pair", Message::Simple("{name} was changed on two devices; the other version is {copy}.")),
    ("files.keep_both_keep", Message::Simple("Keep {name}")),
    ("files.keep_both_settled", Message::Simple("Kept one version of {name}; the other was removed.")),
    ("files.stopped_keeping", Message::Simple("You left this folder. It no longer syncs, and the people it synced with can no longer open your copy. Its files stay in {place}.")),
    ("files.leave", Message::Simple("Leave")),
    ("files.share_failed", Message::Simple("Could not change who can see {name}: {why}")),
    ("files.share_refused", Message::Simple("it kept changing while this was being saved, so nothing was changed. Try again")),
    ("files.folder_name", Message::Simple("What should this folder be called?")),
    ("files.folder_added", Message::Simple("Made the folder {name}.")),
    // ⛔ The degraded half of the same act, and it exists because `create_folder`
    // can succeed with its VERSIONING switched off (`B-103`): a folder whose
    // `revision:config` was refused is a working folder that keeps no earlier
    // versions, and F-12 calls what a reader of one gets a *live view*. Said in
    // what the person loses rather than in the mechanism that failed.
    // ⚠ *versioning* (`EXTENSION-REVISION`), never *history* — a different
    // extension, which is `query`/`rollback` and is what undo would rest on
    // (`person_files`' vocabulary note). The COPY says "earlier versions"
    // because that is what the person loses; the key says what we switched on.
    (
        "files.folder_added_no_versioning",
        Message::Simple("Made the folder {name}. Earlier versions of its files will not be kept: {why}"),
    ),
    (
        "files.unreadable_rows",
        Message::Simple("{n} item(s) here could not be read and are not listed: {names}"),
    ),
    ("files.place_app_files", Message::Simple("Kept by apps")),
    ("files.place_saves", Message::Simple("Saves")),
    ("files.place_workspace", Message::Simple("Working files")),
    ("files.place_offered", Message::Simple("Offered")),
    ("files.hint_app_files", Message::Simple("Files apps handed over. Not shared with anyone.")),
    ("files.hint_saves", Message::Simple("Apps' saves and their backups. Download a save file to carry it to another device, and import it there.")),
    ("files.hint_workspace", Message::Simple("Files apps keep while you work in them. Not shared with anyone.")),
    ("files.hint_offered", Message::Simple("Listed: devices you connect to can see these files and pull them.")),
    ("files.import_save", Message::Simple("Import a save file")),
    ("files.download_save", Message::Simple("Download save file")),
    ("files.stop_offering", Message::Simple("Stop offering")),
    ("files.remove", Message::Simple("Remove")),
    ("files.confirm_remove", Message::Simple("Remove {name} from your files? A copy you downloaded is not touched.")),
    ("files.removed_kept", Message::Simple("Removed from the list. Its bytes stay in storage here until storage cleanup exists.")),
    ("files.not_a_save", Message::Simple("{name} is not a save file. Pick a file ending in .entitysave.")),
    ("files.downloaded", Message::Simple("Downloaded {name} to this device, outside the browser.")),
    ("files.backup", Message::Simple("backup")),
    ("files.empty", Message::Simple("Nothing here yet.")),
    ("monitor.hint", Message::Simple("Live, once a second. Every figure says where it came from: counted by this app, reported by the browser, or reported by an app about itself.")),
    ("monitor.cpu", Message::Simple("This tab")),
    ("monitor.memory", Message::Simple("Memory")),
    ("monitor.storage", Message::Simple("Storage")),
    ("monitor.windows", Message::Simple("Windows")),
    ("monitor.windows_hint", Message::Simple("Drawing is the time this app spends redrawing each window. An app running inside a window does its own work, which the browser does not measure, so only an app that reports on itself shows a figure.")),
    ("monitor.frame_work", Message::Simple("{ms} ms per second spent drawing · {fps} frames per second")),
    ("monitor.freezes", Message::Simple("Longest freeze in the last second: {ms} ms · freezes over 50 ms since this monitor opened: {n}")),
    ("monitor.feel_smooth", Message::Simple("Smooth: taps and keys are answered right away.")),
    ("monitor.feel_sluggish", Message::Simple("Sluggish: taps and keys wait a little before they are answered.")),
    ("monitor.feel_struggling", Message::Simple("Struggling: this tab is frozen for much of every second, so taps and keys are slow or missed.")),
    ("monitor.feel_unknown", Message::Simple("Measuring…")),
    ("monitor.frozen", Message::Simple("Frozen {ms} ms of the last second")),
    ("monitor.frozen_drawing", Message::Simple("of which {ms} ms drawing this app's windows")),
    ("monitor.frozen_other", Message::Simple("of which {ms} ms other work on this tab's thread")),
    ("monitor.frozen_explain", Message::Simple("Frozen is time the browser could not answer you: while a tab is frozen, taps, keys and scrolling wait.")),
    ("monitor.other_firefox_apps", Message::Simple("In Firefox, apps running in windows share this tab's thread, so the other work is most likely theirs: {apps}. Closing one is the way to find out.")),
    ("monitor.other_unexplained", Message::Simple("Something other than drawing held this tab, such as garbage collection or background work. The browser does not say what.")),
    ("monitor.wasm_explain", Message::Simple("Memory this app's own code has reserved. It grows when needed and is not handed back while the tab stays open. Apps running in windows are not included.")),
    ("monitor.js_heap_of", Message::Simple("JavaScript heap: {used} of {limit}")),
    ("monitor.memory_hidden", Message::Simple("This browser does not tell a page how much JavaScript memory it uses, or how much memory the device has.")),
    ("monitor.app_memory", Message::Simple("{app}: {bytes}")),
    ("monitor.app_memory_silent", Message::Simple("Apps that do not report their own memory are not counted anywhere on this page.")),
    ("monitor.src_app", Message::Simple("reported by the app")),
    ("monitor.col_app", Message::Simple("App inside")),
    ("monitor.window_number", Message::Simple("window {n}")),
    ("monitor.app_core", Message::Simple("{pct}% of a core")),
    ("monitor.app_ips", Message::Simple("{m} million instructions/s")),
    ("monitor.app_not_reporting", Message::Simple("running, and not reporting how busy it is")),
    ("monitor.app_stopped_reporting", Message::Simple("stopped reporting how busy it is")),
    ("monitor.app_data", Message::Simple("{bytes} of data handed to it, {downloaded} downloaded")),
    ("monitor.window_fetched", Message::Simple("This window downloaded {bytes}")),
    ("monitor.app_reports", Message::Simple("An app can report its own work to this tab. The virtual machines do, from their emulator's own counters; apps that do not are shown as not reporting, never as idle.")),
    ("monitor.show", Message::Simple("Show")),
    ("monitor.pressure", Message::Simple("System CPU pressure: {state}")),
    ("monitor.pressure_waiting", Message::Simple("System CPU pressure: waiting for the browser (it reports only while this tab has focus)")),
    ("monitor.pressure_name", Message::Simple("System CPU pressure")),
    ("monitor.not_available", Message::Simple("{what}: not available in this browser")),
    ("monitor.wasm", Message::Simple("App code (WebAssembly)")),
    ("monitor.wasm_peak", Message::Simple("The most in use at once since this page loaded: {peak}. Memory grown well above this is space the allocator could not reuse, not data still held.")),
    ("monitor.wasm_in_use", Message::Simple("In use now: {used}, of a limit of {ceiling}. The figure above keeps its peak; this one comes back down.")),
    ("monitor.store_resident", Message::Simple("Stored data held in memory: {bytes}")),
    ("monitor.store_on_disk", Message::Simple("Items kept on disk: {n} ({bytes})")),
    ("monitor.store_cache", Message::Simple("Read back from disk and kept for reuse: {bytes} of {limit}")),
    ("monitor.store_quarantined", Message::Simple("{n} item(s) on this device's storage are damaged: the bytes no longer match. They are kept and not used; getting them again from where they came from replaces them.")),
    ("monitor.store_read_errors", Message::Simple("A large item this browser holds could not be read from the disk, {n} times. This is a bug; please report it.")),
    ("monitor.store_index_unavailable", Message::Simple("The storage index could not be opened, so this start read every stored item to find what it holds. Large items are still kept on disk, and the next start rebuilds the index.")),
    ("monitor.worker_wasm", Message::Simple("Background worker's memory (its own WebAssembly heap): {bytes}")),
    ("monitor.worker_journal", Message::Simple("Saved on disk by the background worker, removed items included: {bytes}")),
    ("monitor.store_pending", Message::Simple("Waiting to be saved: {n} ({bytes})")),
    ("save.saving", Message::Simple("Saving…")),
    // A share change waits for the permission, not only the row (`B-176` item 4).
    ("share.applying", Message::Simple("Changing who can see {name}…")),
    ("share.not_applied", Message::Simple("Who can see {name} has not changed yet — it is being retried. ({why})")),
    // Withdrawal (`share::WithdrawalNotice::claim`, the stopping-a-share
    // proposal §3.2): *access ended* only once every revoke has answered.
    ("share.access_ended", Message::Simple("{name}: access ended.")),
    ("share.no_new_access", Message::Simple("{name}: no new access. Ending access already given…")),
    ("share.no_new_access_failed", Message::Simple("{name}: no new access. Ending access already given did not finish — it is being retried. ({why})")),
    ("share.unlisted", Message::Simple("{name} is unlisted. Anyone who already has it can still fetch it.")),
    ("save.not_yet", Message::Simple("Not saved yet — it is kept, and saved as soon as this device allows.")),
    ("save.refused", Message::Simple("Not saved — too much is already waiting to be saved. Try again in a moment.")),
    // The refusal a build gives a profile a newer build saved (`DESIGN-2026-11-16-b` §4, gate 12).
    ("profile.newer.title", Message::Simple("This profile was saved by a newer version")),
    ("profile.newer.body", Message::Simple("A newer version of Entity Browser saved this profile, and this version cannot read it. Nothing has been opened or changed — your data is safe. Open the newest version to continue.")),
    ("profile.newer.detail", Message::Simple("Profile format {found}; this version reads format {reads}.")),
    ("monitor.store_full", Message::Simple("Storage is full: changes are not being saved.")),
    ("monitor.store_failing", Message::Simple("Saving is failing: {reason}")),
    ("monitor.store_in_worker", Message::Simple("Stored data is held by the background worker, which does not report its memory here yet.")),
    ("monitor.js_heap", Message::Simple("JavaScript heap")),
    ("monitor.device_memory", Message::Simple("Device memory: about {gb} GB")),
    ("monitor.device_memory_name", Message::Simple("Device memory")),
    ("monitor.storage_used", Message::Simple("{used} of {quota} used")),
    ("monitor.persisted_yes", Message::Simple("Protected: the browser will not clear this data on its own.")),
    ("monitor.persisted_no", Message::Simple("Not protected: the browser may clear this data when storage runs low.")),
    ("monitor.src_counted", Message::Simple("counted by this app")),
    ("monitor.src_browser", Message::Simple("reported by the browser")),
    ("monitor.col_window", Message::Simple("Window")),
    ("monitor.col_drawing", Message::Simple("Drawing")),
    ("monitor.render_ms", Message::Simple("{ms} ms per second")),
    ("monitor.load_idle", Message::Simple("idle")),
    ("monitor.load_active", Message::Simple("active")),
    ("monitor.load_busy", Message::Simple("busy")),
    ("monitor.load_unknown", Message::Simple("measuring")),
    ("monitor.this_monitor", Message::Simple("this monitor")),
    ("monitor.close", Message::Simple("Close")),
    ("monitor.about", Message::Simple("What your browser tells this tab")),
    ("monitor.engine", Message::Simple("Browser engine: {engine}")),
    ("monitor.cores", Message::Simple("Logical processor cores: {n}")),
    ("monitor.isolated_yes", Message::Simple("This tab is cross-origin isolated, so the browser allows precise timers.")),
    ("monitor.isolated_no", Message::Simple("This tab is not cross-origin isolated, so the browser withholds precise timers and per-frame memory figures.")),
    ("monitor.timers", Message::Simple("The clock this tab can read moves in steps of {ms} ms. Browsers coarsen it on purpose, to make timing attacks such as Spectre harder.")),
    ("monitor.model_firefox", Message::Simple("In Firefox, apps run on the same thread as this window: a busy app slows everything, and the browser cannot tell this tab which app it was.")),
    ("monitor.model_chromium", Message::Simple("In Chrome, sandboxed apps run in their own process: they cannot freeze this window, but the browser does not tell this tab how much they use.")),
    ("monitor.model_other", Message::Simple("How this browser runs apps alongside this window has not been measured yet.")),
    ("monitor.long_frames_yes", Message::Simple("This browser reports long animation frames, so a stall on this page can be traced to the script that caused it.")),
    ("monitor.long_frames_no", Message::Simple("This browser does not report long tasks, so a stall can be seen but not traced to its cause.")),
    ("monitor.hidden", Message::Simple("No browser tells a web page its CPU time per window, per app or per process, or how much memory other tabs use. Browsers keep these figures to themselves because they can reveal what other sites are doing.")),
    ("filetransfer.col_file", Message::Simple("File")),
    ("filetransfer.col_size", Message::Simple("Size")),
    // -- site editor surface --
    (
        "siteeditor.hint",
        Message::Simple(
            "Build a site as a tree of folders and pages. Saves write to your \
             peer's tree; the Site Browser window picks them up automatically.",
        ),
    ),
    ("siteeditor.create_site", Message::Simple("Create site")),
    ("siteeditor.delete_site", Message::Simple("Delete site")),
    ("siteeditor.save_page", Message::Simple("Save page")),
    ("siteeditor.delete_page", Message::Simple("Delete page")),
    ("siteeditor.title_optional", Message::Simple("Title (optional)")),
    ("siteeditor.page_title_ph", Message::Simple("Page title")),
    ("siteeditor.move_rename", Message::Simple("Move/rename to:")),
    ("siteeditor.editing", Message::Simple("Editing: {id}")),
    ("siteeditor.adding_to", Message::Simple("Adding to: {target}")),
    (
        "siteeditor.confirm_move_unsaved",
        Message::Simple("This page has unsaved changes that will be lost when it moves. Move anyway?"),
    ),
    // site editor — list / create / navigator / editor chrome
    ("siteeditor.your_sites", Message::Simple("Your sites")),
    ("siteeditor.new_site", Message::Simple("New site")),
    (
        "siteeditor.no_sites",
        Message::Simple("(none yet — use \u{201c}New site\u{201d} below)"),
    ),
    ("siteeditor.renders_ok", Message::Simple("Renders in the browser")),
    ("siteeditor.wont_render", Message::Simple("Won't render: {reason}")),
    (
        "siteeditor.site_id_placeholder",
        Message::Simple("new site-id (letters, digits, - _)"),
    ),
    (
        "siteeditor.confirm_delete_site",
        Message::Simple("Delete the entire site '{id}' and all its pages? This cannot be undone."),
    ),
    ("siteeditor.pages", Message::Simple("Pages")),
    ("siteeditor.site_root_row", Message::Simple("\u{1f3e0} / (site root)")),
    ("siteeditor.no_pages", Message::Simple("(no pages yet — add one below)")),
    ("siteeditor.site_root", Message::Simple("site root")),
    (
        "siteeditor.page_name_placeholder",
        Message::Simple("page or folder name"),
    ),
    ("siteeditor.add_page", Message::Simple("+ Add page")),
    ("siteeditor.add_folder", Message::Simple("+ Add folder")),
    ("siteeditor.markdown_label", Message::Simple("Markdown — {page}")),
    ("siteeditor.unsaved", Message::Simple("\u{25cf} Unsaved changes")),
    ("siteeditor.hide_preview", Message::Simple("Hide preview")),
    ("siteeditor.show_preview", Message::Simple("Show preview")),
    (
        "siteeditor.confirm_delete_page",
        Message::Simple("Delete the page '{page}'? This cannot be undone."),
    ),
    // site editor — model status notices
    (
        "siteeditor.site_exists",
        Message::Simple("A site '{site_id}' already exists."),
    ),
    (
        "siteeditor.default_page",
        Message::Simple("# {title}\n\nWelcome to **{title}**.\n"),
    ),
    (
        "siteeditor.site_created",
        Message::Simple("Created site '{site_id}'."),
    ),
    (
        "siteeditor.folder_note",
        Message::Simple("Folder '{name}' — add a page here to keep it."),
    ),
    (
        "siteeditor.select_site_page",
        Message::Simple("Select a site and page first."),
    ),
    ("siteeditor.page_saved", Message::Simple("Saved '{page}'.")),
    ("siteeditor.select_site", Message::Simple("Select a site first.")),
    (
        "siteeditor.page_exists",
        Message::Simple("A page '{slug}' already exists."),
    ),
    ("siteeditor.page_added", Message::Simple("Added page '{slug}'.")),
    ("siteeditor.page_deleted", Message::Simple("Deleted page '{slug}'.")),
    (
        "siteeditor.site_deleted",
        Message::Simple("Deleted site '{site_id}'."),
    ),
    (
        "siteeditor.same_path",
        Message::Simple("New path is the same as the current one."),
    ),
    (
        "siteeditor.no_page_to_move",
        Message::Simple("No page '{from}' to move."),
    ),
    (
        "siteeditor.page_moved",
        Message::Simple("Moved '{from}' → '{to}'."),
    ),
    // site editor — validation errors
    ("siteeditor.err_enter_site_id", Message::Simple("Enter a site id.")),
    (
        "siteeditor.err_site_id_long",
        Message::Simple("Site id is too long (max {max})."),
    ),
    (
        "siteeditor.err_site_id_chars",
        Message::Simple("Site id may use only letters, digits, '-' and '_'."),
    ),
    (
        "siteeditor.err_enter_page_name",
        Message::Simple("Enter a page name."),
    ),
    (
        "siteeditor.err_page_slashes",
        Message::Simple("Page name must not start or end with '/'."),
    ),
    (
        "siteeditor.err_page_empty_seg",
        Message::Simple("Page name has an empty path segment ('//')."),
    ),
    (
        "siteeditor.err_page_dots",
        Message::Simple("Page name must not contain '.' or '..' segments."),
    ),
    (
        "siteeditor.err_page_seg_long",
        Message::Simple("A page-name segment is too long (max {max})."),
    ),
    (
        "siteeditor.err_page_chars",
        Message::Simple("Page name may use only letters, digits, '-', '_' and '/'."),
    ),
    (
        "siteeditor.no_manifest",
        Message::Simple("no manifest for this site"),
    ),
    (
        "siteeditor.no_root_page",
        Message::Simple("no '{root}' page — create it to make the site render"),
    ),
    // -- entity tree surface --
    ("entitytree.source_none", Message::Simple("None (manual)")),
    (
        "entitytree.source_app",
        Message::Simple("App aggregate (peer: {peer})"),
    ),
    ("entitytree.up", Message::Simple("Up")),
    ("entitytree.selection_source", Message::Simple("Selection source")),
    ("entitytree.save_text", Message::Simple("Save as text file")),
    (
        "entitytree.select_prompt",
        Message::Simple("Select an entity from the tree"),
    ),
    ("entitytree.inspector", Message::Simple("Inspector")),
    ("entitytree.none_selected", Message::Simple("No entity selected")),
    ("entitytree.raw_hash", Message::Simple("Raw Hash")),
    ("entitytree.no_entity_at", Message::Simple("No entity at: {path}")),
    ("entitytree.type_line", Message::Simple("Type: {type}")),
    // -- developer tools: the field labels / hints that are real UI, as
    //    distinct from the command output around them (DESIGN-I18N-L10N §6) --
    ("queryconsole.type_filter", Message::Simple("Type Filter:")),
    (
        "queryconsole.type_filter_hint",
        Message::Simple("Exact type, glob (app/*), or * for all"),
    ),
    ("queryconsole.path_prefix", Message::Simple("Path Prefix:")),
    (
        "queryconsole.path_prefix_hint",
        Message::Simple("Filter results by path prefix (optional)"),
    ),
    ("queryconsole.ref_filter", Message::Simple("Ref Filter (hash):")),
    (
        "queryconsole.ref_filter_hint",
        Message::Simple("Find entities referencing a content hash (hex, optional)"),
    ),
    ("queryconsole.path_filter", Message::Simple("Path Filter:")),
    (
        "queryconsole.path_filter_hint",
        Message::Simple("Find entities linking to this path (optional)"),
    ),
    ("queryconsole.limit", Message::Simple("Limit:")),
    (
        "queryconsole.include_entities",
        // Leading space is intentional: it separates the label from its checkbox.
        Message::Simple(" Include full entities in results"),
    ),
    ("queryconsole.no_results", Message::Simple("(no results yet — run a query)")),
    (
        "chaintrace.hint",
        Message::Simple("Enter the chain_id to walk continuation + chain-error markers on this peer."),
    ),
    (
        "pathtap.hint",
        Message::Simple("Live dispatch facts from this peer (newest first; ring buffer)."),
    ),
    // Inspector field labels.
    ("entitytree.field_path", Message::Simple("Path")),
    ("entitytree.field_type", Message::Simple("Type")),
    ("entitytree.field_hash", Message::Simple("Hash")),
    ("entitytree.field_data_size", Message::Simple("Data size")),
    ("entitytree.field_algorithm", Message::Simple("Algorithm")),
    // Footer counts + the inspector's data-size value. Three cardinal plurals;
    // the footer joins its two with the app's neutral separator.
    (
        "entitytree.entity_count",
        Message::Plural(&[
            (PluralCategory::One, "{n} entity"),
            (PluralCategory::Other, "{n} entities"),
        ]),
    ),
    (
        "entitytree.path_count",
        Message::Plural(&[
            (PluralCategory::One, "{n} path"),
            (PluralCategory::Other, "{n} paths"),
        ]),
    ),
    // Worker arm: the footer shows the mirror's path count with this beside it.
    (
        "entitytree.counts_mirrored",
        Message::Simple("(mirrored in this tab, not the store's totals)"),
    ),
    (
        "entitytree.bytes",
        Message::Plural(&[
            (PluralCategory::One, "{n} byte"),
            (PluralCategory::Other, "{n} bytes"),
        ]),
    ),
    // -- system overview surface (the My Peers window, `B-422`) --
    ("sysoverview.clear_logs", Message::Simple("Clear logs")),
    ("sysoverview.logs", Message::Simple("Logs")),
    ("sysoverview.no_logs", Message::Simple("(no logs yet)")),
    (
        "sysoverview.backend_logs_note",
        Message::Simple(
            "The System backend runs in the desktop app. Its live logs aren't \
             streamed over this browser session yet — exposing them to an \
             authorized peer is planned.",
        ),
    ),
    // --- The two cards ---
    //
    // This window used to be ONE "Status" card holding identity facts, three
    // service switches and the pairing lines, all rendered as the same kind of
    // `label: value` row. Nothing said which rows described this machine, which
    // ones changed what other machines could do, and which ones were strings to
    // carry somewhere else — so the whole card read as a pile, and the operator
    // reported it as exactly that. Each card now answers ONE question, and its
    // heading is that question.
    //
    // (`sysoverview.card_connect` is RETIRED. A third card held the strings you
    // carry to another machine, which made turning a switch on and finding out
    // what it produced two separate reading tasks in two separate boxes. Each
    // string sits under the switch that produces it now, so there is nothing
    // left for that heading to head.)
    ("sysoverview.card_device", Message::Simple("This device")),
    ("sysoverview.card_offers", Message::Simple("What it offers other devices")),
    ("sysoverview.help_meet", Message::Simple("Help browsers meet")),
    ("sysoverview.this_window_link", Message::Simple("This window")),
    ("sysoverview.shared_folder", Message::Simple("Shared folder")),
    // The labels on the carry-strings, still ordered by `output::connect_steps`
    // — the URL is the whole flow, the pairing lines are the fallback, and that
    // ordering is now expressed as the ROW order (the app-server row leads).
    ("sysoverview.connect_url", Message::Simple("Open on other device")),
    (
        "sysoverview.connect_url_hint",
        Message::Simple(
            "Type this into a browser on the other device. It arrives ready to connect — \
             nothing to copy across, nothing to add, no reload.",
        ),
    ),
    (
        // The same URL, when this desktop is serving the app but is NOT a
        // rendezvous. It still hands over a working app, and its visitor still
        // cannot reach anybody — so the hint must not read as the finished
        // flow, and it names the switch that finishes it.
        "sysoverview.connect_url_hint_unprovisioned",
        Message::Simple(
            "Type this into a browser on the other device. It will load the app, but until \
             Rendezvous is on above, it has no way to reach anybody.",
        ),
    ),
    // The desktop IS its native peer; this window is a front end to it. Off is
    // the person's choice, so the strings say what off costs, not that it is
    // broken — and stopped-while-on is the one state that IS a fault.
    ("sysoverview.native_peer_switch", Message::Simple("Run the native peer")),
    (
        "sysoverview.native_peer_on",
        Message::Simple("Running — closing this window quits the desktop"),
    ),
    (
        "sysoverview.native_peer_on_tray",
        Message::Simple("Running — it keeps running when you close this window (tray → Quit to stop)"),
    ),
    ("sysoverview.quit_desktop", Message::Simple("Quit the desktop")),
    (
        "sysoverview.native_peer_stopped",
        Message::Simple("Switched on but not running — see the log below"),
    ),
    (
        "sysoverview.native_peer_off",
        Message::Simple("Switched off — this desktop is only a browser window until you turn it on"),
    ),
    (
        "sysoverview.native_peer_hint",
        Message::Simple(
            "The native peer is this desktop: it holds your files on disk, serves the app and \
             lets other devices reach you. It starts when the app starts.",
        ),
    ),
    ("sysoverview.not_listening", Message::Simple("(not listening)")),
    // --- Rendezvous (§6.5 signaling node) ---
    //
    // The vocabulary here is deliberate. "Rendezvous" rather than "signaling
    // node" because the row answers *what it does for you*, and the on-state
    // string carries the ADDRESS because "it's on" is not something a user can
    // act on — that address is what the other browser types into `connector
    // add`. The off-state says what turning it on would buy, since a person
    // arriving here is asking "why can't my two browsers find each other".
    (
        "sysoverview.rendezvous_on",
        Message::Simple("Browsers can meet here — {addr}"),
    ),
    // The off-state used to read "browsers cannot use this desktop to find each
    // other", which an operator with a perfectly good WebSocket link to this
    // backend reads as a fault in the connection they can see working. It is not
    // about *your* connection — it is a service this desktop can perform for
    // *other* devices — so the string says whose problem it is.
    (
        "sysoverview.rendezvous_off",
        Message::Simple("This desktop is not helping other devices find each other"),
    ),
    // `B-376`: what a settings change answered — B restarts for the rendezvous and port mapping,
    // and a refusal carries B's own sentence in `{why}`.
    ("sysoverview.settings_restarting", Message::Simple("The native peer is restarting to apply this.")),
    ("sysoverview.settings_refused", Message::Simple("The native peer did not apply this: {why}")),
    // A setting asked for and not yet in effect by B's record: the row says so at once, and offers
    // no second press (operator's desktop, 12-13).
    ("sysoverview.applying_on", Message::Simple("Turning on…")),
    ("sysoverview.applying_off", Message::Simple("Turning off…")),
    (
        "sysoverview.settings_unconfirmed",
        Message::Simple("The native peer has not shown this change yet. Its log may say why, or try again."),
    ),
    // (`rendezvous_start` / `rendezvous_stop` retired — this switch uses the
    // shared `label.turn_on` / `label.turn_off`. "Start serving" here and
    // "Start serving the app" one row down were two different jobs wearing one
    // verb.)
    (
        "sysoverview.rendezvous_hint",
        Message::Simple(
            "Lets two browsers on this network exchange a connection offer through this desktop, \
             so nobody has to run a server. Restarts the backend, which drops open connections.",
        ),
    ),
    // Serve the app. Three states, because "serving" and "serving usefully" are
    // different answers: with a rendezvous the other device types a URL and is
    // finished; without one it gets a working app that cannot reach anybody.
    ("sysoverview.appserver", Message::Simple("Serve the app")),
    // These two say what the switch DOES, not what to type. The address moved
    // to the "Connect another device" card, whose whole job is the strings you
    // carry elsewhere — so a state string here that still said "open this"
    // would be pointing at something no longer beside it.
    (
        "sysoverview.appserver_on",
        Message::Simple("Other devices can load this app from this desktop"),
    ),
    (
        "sysoverview.appserver_unprovisioned",
        Message::Simple(
            "They arrive with no way to reach anybody — turn on Rendezvous below",
        ),
    ),
    (
        "sysoverview.appserver_off",
        Message::Simple("Other devices cannot load the app from this desktop"),
    ),
    (
        "sysoverview.appserver_hint",
        Message::Simple(
            "Hands this app to a phone or laptop on this network, so you do not have to run a \
             separate web server. Takes effect immediately — nothing restarts.",
        ),
    ),
    // (`appserver_start` / `appserver_stop` retired — shared switch verbs.)
    // Pairing. The composition of the two rows around it: the one line a person
    // carries to the other machine, per address that works from where they are.
    ("sysoverview.pair_lan", Message::Simple("Pair (same network)")),
    ("sysoverview.pair_wan", Message::Simple("Pair (internet)")),
    (
        "sysoverview.pair_hint",
        Message::Simple(
            "Open the Shell on the other machine, paste this line, then reload that page.",
        ),
    ),
    // Port forwarding. Same shape as the rendezvous row above and for the same
    // reason: the ON string carries the ADDRESS, because "it's open" is not
    // something a person can act on and that address is exactly what someone
    // OUTSIDE this network puts into `connector add`. The three off-states are
    // deliberately three strings — "not asked", "asking", and "asked and got
    // nothing, here is why" send a user to three different places, and
    // collapsing them would rebuild the one-sentence failure on a new surface.
    ("sysoverview.portmap", Message::Simple("Port forwarding")),
    (
        "sysoverview.portmap_on",
        Message::Simple("Reachable from the internet at {addr}"),
    ),
    (
        "sysoverview.portmap_off",
        Message::Simple("Reachable only from your own network"),
    ),
    ("sysoverview.portmap_asking", Message::Simple("Asking your router…")),
    (
        // `{why}` arrives from the backend in English (`MapError`'s Display) —
        // a known mixed-language edge, tracked as buildout 23f. The frame is
        // localized because the frame is what most people read; the detail is
        // kept verbatim because "you are behind carrier-grade NAT" is worth
        // more to the person who needs it than uniform language is.
        "sysoverview.portmap_none",
        Message::Simple("No opening — {why}"),
    ),
    ("sysoverview.portmap_start", Message::Simple("Ask my router")),
    // Terminal (`B-375`): off unless turned on, and the row says what turning it on hands out.
    ("sysoverview.own_name", Message::Simple("Its name")),
    ("sysoverview.own_name_hint", Message::Simple("The name this desktop gives itself. Peers that connect see it beside its id until they name it themselves.")),
    ("sysoverview.own_name_placeholder", Message::Simple("e.g. home desktop")),
    ("sysoverview.terminal", Message::Simple("Terminal")),
    ("sysoverview.terminal_on", Message::Simple("This window may open a shell here: {program}")),
    ("sysoverview.terminal_off", Message::Simple("Off: nothing may open a shell on this computer")),
    (
        "sysoverview.terminal_hint",
        Message::Simple("A shell acts as your account on this computer: anything you can do, it can."),
    ),
    ("sysoverview.portmap_stop", Message::Simple("Stop asking")),
    (
        "sysoverview.portmap_hint",
        Message::Simple(
            "Asks your router to forward this port so people outside your network can reach \
             this desktop. Most routers only answer if UPnP or NAT-PMP is switched on. \
             Restarts the backend, which drops open connections.",
        ),
    ),
    (
        "sysoverview.no_backend",
        Message::Simple("No System backend provisioned."),
    ),
    ("sysoverview.loading_status", Message::Simple("Loading status…")),
    // `B-434`: per computer, by name; the reason is the dim line under it, never a guess in the headline.
    ("peerconn.devices_error_on", Message::Simple("Couldn't read who is connected to {computer}.")),
    // -- knowledge base surface --
    ("kb.new_article", Message::Simple("+ New article")),
    ("kb.back_to_list", Message::Simple("← Back to list")),
    ("kb.body_placeholder", Message::Simple("Markdown body")),
    ("kb.heading_new", Message::Simple("New Article")),
    ("kb.heading_edit", Message::Simple("Edit Article")),
    (
        "kb.empty_on_peer",
        // {button} is the "+ New article" control's own label, passed in by the
        // caller so the sentence can never drift from the button it names.
        Message::Simple("No articles yet on peer {peer}. Click \"{button}\" to create one."),
    ),
    ("kb.article_gone", Message::Simple("The selected article is no longer available.")),
    ("kb.err_title_empty", Message::Simple("Title cannot be empty")),
    (
        "kb.err_title_alnum",
        Message::Simple("Title must contain at least one alphanumeric character"),
    ),
    ("kb.err_no_selection", Message::Simple("No article selected to edit")),
    ("kb.err_not_editable", Message::Simple("Not in editable mode")),
    // -- settings surface (the P1 demonstrators — wired through t()) --
    ("settings.appearance", Message::Simple("Appearance")),
    ("settings.theme", Message::Simple("App theme")),
    ("settings.language", Message::Simple("Language")),
    ("settings.windows", Message::Simple("Windows")),
    ("settings.site_surface", Message::Simple("Site & Surface")),
    ("settings.rendering", Message::Simple("Rendering")),
    ("settings.network", Message::Simple("Network")),
    ("settings.boot_into", Message::Simple("Boot into")),
    ("settings.boot_chrome", Message::Simple("Chrome")),
    ("settings.boot_site", Message::Simple("Site")),
    ("settings.boot_window", Message::Simple("Window")),
    (
        "settings.lockdown_active",
        Message::Simple("Lockdown is active (set by this deployment's config)."),
    ),
    ("settings.site_appearance", Message::Simple("Site appearance")),
    (
        "settings.site_appearance.hint",
        Message::Simple("Controls the in-app site overlay's colors."),
    ),
    (
        "settings.singleton_windows",
        Message::Simple(
            "Single-instance windows: focus an open window instead of opening a duplicate",
        ),
    ),
    (
        "settings.restore_windows",
        Message::Simple("Re-open my windows when I come back"),
    ),
    (
        // Says BOTH halves on purpose. "Applies next time" because the setting
        // is read only on the boot path, so flipping it changes nothing on
        // screen now; and what OFF actually means, because "fresh slate" has to
        // be distinguishable from "your work is discarded" — nothing is closed
        // and nothing is deleted.
        "settings.restore_windows.hint",
        Message::Simple(
            "Applies the next time you open the app. Off starts you with a clean surface; \
             nothing is deleted, so turning it back on restores the windows you had.",
        ),
    ),
    (
        "settings.reset_window_layout",
        Message::Simple("Reset window layout"),
    ),
    (
        // Says what is KEPT as well as what goes, for the same reason the
        // restore hint does: a reset that might close things is the most
        // expensive misread button on the surface (B-44).
        "settings.reset_window_layout.hint",
        Message::Simple(
            "Puts every window back on one desk and forgets the splits. Nothing is closed.",
        ),
    ),
    // The Keybinds window (`crate::shell::keyboard`, `dom/keybinds.rs`).
    ("keyboard.anywhere", Message::Simple("Anywhere in the app")),
    ("keyboard.in_fields", Message::Simple("In particular places")),
    ("keyboard.col.keys", Message::Simple("Keys")),
    ("keyboard.col.does", Message::Simple("What it does")),
    ("keyboard.col.where", Message::Simple("Where")),
    ("keyboard.open_apps", Message::Simple("Open Apps, with the cursor in its search")),
    ("keyboard.command_palette", Message::Simple("Find and run any command, or open any window")),
    ("keyboard.next_window", Message::Simple("Go to the next window")),
    ("keyboard.previous_window", Message::Simple("Go to the previous window")),
    ("keyboard.app_focus", Message::Simple("These do nothing while you are inside a running app. Click outside the app first.")),
    ("keyboard.option_types", Message::Simple("In a text box, Option types a character instead. Click outside the box first.")),
    ("keyboard.app_keys", Message::Simple("Inside a running app, the app's own keys apply.")),
    ("keyboard.field.run", Message::Simple("Run the command")),
    ("keyboard.field.palette", Message::Simple("Move through the list, run the chosen command, or close")),
    ("keyboard.field.history", Message::Simple("Step through earlier commands")),
    ("keyboard.field.complete", Message::Simple("Complete the command")),
    ("keyboard.field.clear", Message::Simple("Clear the shell")),
    ("keyboard.field.send", Message::Simple("Send the message")),
    ("keyboard.field.trace", Message::Simple("Look up the chain")),
    ("keyboard.field.guide_search", Message::Simple("Search; on the results, open the first one")),
    ("keyboard.field.form", Message::Simple("In a form: Enter confirms, Esc cancels")),
    ("keyboard.field.pick_peer", Message::Simple("On the map: Enter shows the peer you are on")),
    ("keyboard.field.close_image", Message::Simple("Close the enlarged image")),
    ("keyboard.field.file_picker", Message::Simple("In an app's file picker: Enter creates the new folder, Esc closes the box")),
    ("keyboard.field.hand_chooser", Message::Simple("Close the chooser when one app hands something to another")),
    ("keyboard.field.terminal", Message::Simple("Every other key goes to the shell; this one pastes")),
    ("tooltip.minimize_window", Message::Simple("Minimize to the taskbar")),
    // -- The taskbar (desktop / tiled arrangements) --
    ("taskbar.start", Message::Simple("Menu")),
    (
        "taskbar.start_title",
        Message::Simple("Open the menu to start a window"),
    ),
    // -- Window arrangement (`crate::shell::windowing::windowing_mode`) --
    ("settings.windowing_mode", Message::Simple("Window arrangement")),
    (
        "settings.windowing_mode.hint",
        Message::Simple("How open windows are laid out. A narrow screen always scrolls."),
    ),
    // Named by what a person SEES, never by a split axis — tmux's
    // horizontal/vertical naming is its own documented source of confusion
    // (RESEARCH-2026-10-25-a §4).
    ("settings.windowing_mode.stack", Message::Simple("Scrolling column")),
    // ⭐ **One line per mode, on the mode** — `windowing_mode::description_key`
    // has the reasoning and the operator's words. These replaced a collapsed
    // *"How slots work"* that was shown under the picker in every mode, which
    // is help about one option filed under all of them (AP56's shape, one
    // surface out): *"how slots work is irrelevant if I'm using a scrolling
    // column."* Each says what the option IS and nothing about the others.
    // ⚠ Neither of the two scrolling descriptions says *newest first* any
    // more, and that is a correction rather than a trim: which end a new window
    // arrives at is a preference now (`settings.new_window_at`), so a
    // description that named one of the two answers was telling half the people
    // reading it something false about their own screen.
    (
        "settings.windowing_mode.stack_desc",
        Message::Simple("Windows sit in one column. Scroll to reach the rest."),
    ),
    // ⚠ *Scrolling row* is the deliberate twin of *Scrolling column* above —
    // see `WindowingMode::Rows` for why the near-collision with the tile
    // arrangement named *Rows* is accepted rather than dodged.
    ("settings.windowing_mode.rows", Message::Simple("Scrolling row")),
    (
        "settings.windowing_mode.rows_desc",
        Message::Simple(
            "Windows sit side by side, each one full height. Scroll sideways to reach \
             the rest.",
        ),
    ),
    // ⚠ Was "Desktop with taskbar", which stopped being true the day the tiled
    // arrangement grew a taskbar as well — the label named the furniture both
    // modes share instead of the thing that distinguishes them. The bar is its
    // own axis now (`windowing_mode::ShellBar`), so the label names the layout.
    ("settings.windowing_mode.desktop", Message::Simple("One window at a time")),
    (
        "settings.windowing_mode.desktop_desc",
        Message::Simple(
            "One window fills the screen. The taskbar holds the rest — click one to show it.",
        ),
    ),
    // ⚠ Was "Tiled — all at once", and the operator is right that it does not
    // describe what shipped: *"you can't even really call this tiled all at
    // once — call it tiled with slots or something, because we still have
    // weird windows."* The layout holds **places** that outlive the windows in
    // them and parks what does not fit, so "all at once" is the one claim it
    // cannot make. The noun a person has to learn is `slot`, so the label
    // teaches it. ("Tiled" alone would be a promise of i3, which it is not.)
    ("settings.windowing_mode.tiled", Message::Simple("Tiled with slots")),
    // ⭐⭐ **The answer to *"I can't figure out when it adds a new window versus
    // when it splits"*, and it is now ON the option it is true of.** Two
    // sentences, because the question has two halves: what a slot is, and where
    // the next window goes. Everything else about the layout (resize by
    // dragging an edge, the ⊞ arrows) is discoverable on the surface itself;
    // the insertion rule is the one thing the surface cannot say.
    (
        "settings.windowing_mode.tiled_desc",
        Message::Simple(
            "Windows share the screen, each in a slot. ⊞ on a window header divides its slot; \
             the next window you open fills an empty slot.",
        ),
    ),
    // ⭐ *Desks* — `Tiled with slots` with somewhere for the overflow to go.
    // The label is the operator's own word (`DESIGN-2026-10-26-b` §3 measured
    // `desk` as colliding with nothing on screen), and the description leads
    // with the thing that differs, because that is the only question somebody
    // comparing the two rows has.
    ("settings.windowing_mode.desks", Message::Simple("Desks")),
    (
        "settings.windowing_mode.desks_desc",
        Message::Simple(
            "Several screens of slots. A window with nowhere to go gets a desk of its own, \
             and the bar switches between them.",
        ),
    ),
    (
        "settings.windowing_mode.narrow_override",
        Message::Simple("This screen is too narrow — using {mode} instead."),
    ),
    // -- The tiled arrangement (`crate::shell::windowing::tiling`) --
    ("settings.tile_preset", Message::Simple("Tile arrangement")),
    (
        "settings.tile_preset.hint",
        Message::Simple("How the surface is divided between the open windows."),
    ),
    (
        "settings.tile_preset.hint_dormant",
        Message::Simple("Used by the tiled arrangement. Stored now, applied when you switch to it."),
    ),
    // ⭐ Where a new window appears (`crate::shell::windowing::window_order`). The label names
    // the question; the two options name the SURFACES they move, because the
    // whole point of the preference is that it moves all of them together —
    // five of them used to disagree with nothing on screen saying so.
    ("settings.new_window_at", Message::Simple("New windows appear")),
    (
        "settings.new_window_at.hint",
        Message::Simple(
            "Where a window you just opened goes — in the column, in the row, on the \
             taskbar and in the Open Windows list. One order for all of them.",
        ),
    ),
    ("settings.new_window_at.first", Message::Simple("First — at the top or the leading edge")),
    ("settings.new_window_at.last", Message::Simple("Last — at the bottom or the trailing edge")),
    ("settings.tile_preset.columns", Message::Simple("Columns")),
    ("settings.tile_preset.rows", Message::Simple("Rows")),
    ("settings.tile_preset.main_left", Message::Simple("Main window and a side column")),
    ("settings.tile_preset.grid", Message::Simple("Grid")),
    (
        "taskbar.tile_preset_title",
        Message::Simple("Arrangement: {preset}. Click for the next one."),
    ),
    (
        "taskbar.parked_title",
        Message::Simple("{title} — open, but not on screen. Click to put it in the selected slot."),
    ),
    // -- Slots and splitting (`crate::shell::windowing::parcel`, `crate::shell::windowing::desk`) --
    // The operator's own words: "you've got slots and parceling up". `slot`
    // and `occupant` had zero identifier collisions when grepped; `desk` is
    // not used on screen yet, so none of these say it.
    ("parcel.slot.empty", Message::Simple("Empty slot")),
    // B-186: drawn by the window frame for a subscription the substrate refused.
    ("watch.refused", Message::Simple("Not updating: watching {prefix} was refused ({reason}). What this window shows may be out of date.")),
    ("parcel.slot.open_here", Message::Simple("Open a window here")),
    ("parcel.slot.remove", Message::Simple("Remove slot")),
    // ⚠ Named by the side the new slot APPEARS on, never by the axis being
    // divided — tmux's horizontal/vertical naming is its own documented source
    // of confusion (RESEARCH-2026-10-25-a §4).
    ("parcel.split.title", Message::Simple("Split this slot — pick a side")),
    // The resize handle (`crate::shell::windowing::parcel::Boundary`). One sentence, because it
    // has to say BOTH ways in — a pointer and a keyboard — and the handle is
    // 10 px of transparent box with no room for a second line.
    (
        "parcel.divider.title",
        Message::Simple("Drag to move this edge, or use the arrow keys"),
    ),
    ("parcel.split.left", Message::Simple("New slot on the left")),
    ("parcel.split.right", Message::Simple("New slot on the right")),
    ("parcel.split.up", Message::Simple("New slot above")),
    ("parcel.split.down", Message::Simple("New slot below")),
    // -- The desk strip (`crate::shell::windowing::desks`) --
    // ⛔ **`parcel.reset` / `parcel.reset_title` were removed here**, and not
    // as tidying: `Reset layout` was the visible half of the clean↔authored bit
    // (B-40). With no generator there is nothing to reset — the arrangement
    // button applies an arrangement every time it is pressed — so a control
    // named *reset* would be describing a state the model no longer has.
    // ⚠ Two strings rather than one with a count in it, and the reason is a
    // plural we would be faking: *"{n} window(s)"* is not a sentence in any
    // language, and a real `t_plural` here would need a plural category on a
    // message that already carries a slot for the desk's number. The
    // distinction a person acts on is only *is there anything on it* — which
    // the strip also shows, dashed.
    ("taskbar.desk_title", Message::Simple("Desk {n}. Click to switch.")),
    ("taskbar.desk_title_empty", Message::Simple("Desk {n} — empty. Click to switch.")),
    ("taskbar.desk_add", Message::Simple("New desk")),
    (
        "taskbar.other_desk_title",
        Message::Simple("{title} — on desk {desk}. Click to go there."),
    ),
    (
        "settings.boot_hint",
        Message::Simple(
            "Applies at next launch — use the status-bar toggle to enter Site Mode now.",
        ),
    ),
    (
        "settings.show_toggle",
        Message::Simple("Show the site toggle in the status bar"),
    ),
    ("settings.show_inspector", Message::Simple("Show inspector panel")),
    ("settings.status_gauges", Message::Simple("Show performance gauges in the status bar")),
    ("settings.top_banners", Message::Simple("Show warnings as bars across the top")),
    (
        "settings.top_banners.hint",
        Message::Simple("Off: each warning is still listed in the notification centre (the bell) for as long as it holds."),
    ),
    ("settings.command_palette", Message::Simple("Command palette (Alt+K and its button in the top bar)")),
    (
        "settings.command_palette.hint",
        Message::Simple("Off: Alt+K does nothing and the button is hidden. The User Guide's steps still work."),
    ),
    (
        "settings.status_gauges.hint",
        Message::Simple(
            "Turning these off stops the measuring, not just the drawing. The window and peer counts stay.",
        ),
    ),
    (
        "settings.auto_connect",
        Message::Simple("Auto-connect to known peers on startup"),
    ),
    ("settings.no_targets", Message::Simple("(none available)")),
    ("settings.storage", Message::Simple("Storage")),
    ("settings.unsaved_limit", Message::Simple("Memory for changes not yet saved")),
    (
        "settings.unsaved_limit.hint",
        Message::Simple(
            "For a device short on memory. Past this, saving waits for the disk to catch up, and while the disk is refusing a change is turned away with an error instead of held. Applies after a reload.",
        ),
    ),
    (
        "settings.unsaved_limit.counts",
        Message::Simple(
            "It counts only changes and files waiting to be written to disk, not the app itself. The whole app has {ceiling} of memory, so the limit must stay well under that.",
        ),
    ),
    ("settings.unsaved_limit.off", Message::Simple("No limit (default)")),
    ("settings.unsaved_limit.in_force", Message::Simple("In force now: {limit}")),
    // -- theme editor surface --
    ("theme.themes", Message::Simple("Themes")),
    ("theme.new_from", Message::Simple("New theme from")),
    ("theme.scheme_dark", Message::Simple("Dark")),
    ("theme.scheme_light", Message::Simple("Light")),
    // theme editor card
    (
        "theme.no_theme",
        Message::Simple("No theme loaded — duplicate one above to start."),
    ),
    ("theme.edit_title", Message::Simple("Edit \"{label}\"")),
    (
        "theme.preview_hint",
        Message::Simple("Edits preview live across the whole app. Save keeps them; Revert restores the real theme."),
    ),
    ("theme.scheme", Message::Simple("Scheme")),
    (
        "theme.scheme_hint",
        Message::Simple("Not a color: browsers render native widgets (dropdown popups, scrollbars, carets) in one of exactly two modes, dark or light — pick the one your palette sits closest to so those widgets match."),
    ),
    ("theme.col_token", Message::Simple("Token")),
    ("theme.col_value", Message::Simple("Value")),
    ("theme.tab.gallery", Message::Simple("Gallery")),
    ("theme.tab.desktop", Message::Simple("App themes")),
    ("theme.tab.site", Message::Simple("Site themes")),
    ("theme.gallery.hint", Message::Simple("Pick a theme to see it as the app and as a site. Nothing changes until you preview it or use it.")),
    ("theme.gallery.yours", Message::Simple("Your themes")),
    ("theme.gallery.builtin", Message::Simple("Built in")),
    ("theme.gallery.styles", Message::Simple("Site styles")),
    ("theme.try", Message::Simple("Preview on the app")),
    ("theme.use", Message::Simple("Use this theme")),
    ("theme.status_using", Message::Simple("{name} is now your app theme.")),
    ("theme.yours_app", Message::Simple("Your app themes")),
    ("theme.yours_site", Message::Simple("Your site themes")),
    ("theme.kept_at", Message::Simple("Kept at {path}")),
    ("theme.untry", Message::Simple("Put my theme back")),
    ("theme.copy_desktop", Message::Simple("Edit a copy as an app theme")),
    ("theme.copy_site", Message::Simple("Edit a copy as a site theme")),
    ("theme.site.with_sheet", Message::Simple("Shown with the style's own stylesheet, so its decoration is what a site gets.")),
    ("theme.site.values_only", Message::Simple("Colours and fonts only: this theme has no stylesheet of its own.")),
    ("theme.as_app", Message::Simple("As the app")),
    ("theme.as_site", Message::Simple("As a site")),
    ("theme.sample.title", Message::Simple("A window")),
    ("theme.sample.text", Message::Simple("Body text, as windows show it.")),
    ("theme.sample.muted", Message::Simple("A hint, in the muted colour.")),
    ("theme.sample.link", Message::Simple("A link")),
    ("theme.sample.input", Message::Simple("Type here")),
    ("theme.sample.ok", Message::Simple("Saved")),
    ("theme.sample.warn", Message::Simple("Careful")),
    ("theme.sample.err", Message::Simple("Failed")),
    ("theme.site.hint", Message::Simple("A site theme is how a site looks: its colours, its fonts and, when started from a site style, that style's decoration.")),
    ("theme.site.none", Message::Simple("No site theme open. Start one above, or from the Gallery.")),
    ("theme.site.based_on", Message::Simple("Started from {theme}.")),
    ("sitedir.show_in", Message::Simple("Show sites in")),
    ("siteeditor.theme", Message::Simple("Site theme")),
    ("siteeditor.theme_hint", Message::Simple("The site carries this theme and publishes it. Edit site themes in the Theme Editor; an edit reaches every site that uses it.")),
    ("siteeditor.theme_none", Message::Simple("None — the reader's default look")),
    ("siteeditor.theme_set", Message::Simple("{site_id} now uses {theme}.")),
    ("siteeditor.theme_cleared", Message::Simple("{site_id} no longer names a theme.")),
    ("siteeditor.theme_no_site", Message::Simple("There is no site {site_id} to give a theme.")),
    ("siteeditor.theme_unknown", Message::Simple("There is no theme {theme}: it may have been deleted.")),
    ("theme.site.sheet", Message::Simple("Stylesheet")),
    ("theme.site.sheet_hint", Message::Simple("The CSS a site in this theme applies after its values. A style's sheet starts by importing the shared base sheet.")),
    ("theme.site.text", Message::Simple("The whole theme, as CBOR")),
    ("theme.site.text_hint", Message::Simple("The whole theme record in CBOR diagnostic notation: title, values, blocks, schemes and sheet. Edit it, then press Save the text.")),
    ("theme.site.save_text", Message::Simple("Save the text")),
    ("theme.site.text_not_map", Message::Simple("A theme is a map: { \"title\": …, \"values\": { … } }.")),
    ("theme.status_trying", Message::Simple("Previewing {name} on the app. Nothing is saved: Use this theme keeps it, Put my theme back undoes it.")),
    (
        "theme.in_use",
        Message::Simple("This theme is in use as your app theme or in Site appearance. Choose another in Settings → Appearance first."),
    ),
    // token group section titles (section_for)
    ("theme.section_fonts", Message::Simple("Fonts")),
    ("theme.section_status", Message::Simple("Status")),
    ("theme.section_peer_badges", Message::Simple("Peer badges")),
    ("theme.section_app_cards", Message::Simple("App cards")),
    ("theme.section_accents", Message::Simple("Accents")),
    ("theme.section_borders", Message::Simple("Borders")),
    ("theme.section_text", Message::Simple("Text")),
    ("theme.section_surfaces", Message::Simple("Surfaces")),
    // status-line outcomes
    ("theme.status_created", Message::Simple("Created \"{name}\"")),
    ("theme.status_saved", Message::Simple("Saved \"{name}\"")),
    ("theme.status_reverted", Message::Simple("Reverted")),
    ("theme.status_deleted", Message::Simple("Deleted \"{name}\"")),
    (
        "theme.status_unknown_base",
        Message::Simple("Unknown base theme \"{base}\""),
    ),
    (
        "settings.language.hint",
        Message::Simple("Sets the interface language and layout direction."),
    ),
    // -- menu category headers + blurbs (WindowCategory label/description) --
    ("category.apps", Message::Simple("Apps & Content")),
    ("category.peers", Message::Simple("Peer Management")),
    ("category.system", Message::Simple("System")),
    ("category.developer", Message::Simple("Developer")),
    ("category.apps.desc", Message::Simple("Your files, apps, chat, feeds and sites")),
    ("category.peers.desc", Message::Simple("Your peers, how they connect, and who may do what")),
    ("category.system.desc", Message::Simple("The guide, settings, notifications, themes, storage and monitor")),
    ("category.developer.desc", Message::Simple("Repositories, builds, the shell, the entity tree, consoles and logs")),
    // -- window titles (title bar + menu label, via i18n::window_title) --
    ("window.entity_tree", Message::Simple("Entity Tree")),
    ("window.apps", Message::Simple("Apps")),
    ("palette.running_title", Message::Simple("{window} · {app}")),
    ("palette.title", Message::Simple("Command palette")),
    ("palette.placeholder", Message::Simple("Type a command or a window name")),
    ("palette.ask_act", Message::Simple("This changes something: {line}. Press Enter again to run it, or Esc to cancel.")),
    ("palette.ask_destroy", Message::Simple("This removes something for good: {line}. Press Enter again to run it, or Esc to cancel.")),
    ("palette.unavailable", Message::Simple("{line} runs only in a Shell window. {open} puts it there for you.")),
    ("palette.open_in_shell", Message::Simple("Open in Shell")),
    ("palette.no_match", Message::Simple("No command matches.")),
    ("palette.elsewhere", Message::Simple("not on this peer · needs {handler}")),
    ("notice.research_label", Message::Simple("Experimental")),
    ("notice.research", Message::Simple("This is experimental research software. Read the specs, test it, and contribute — tell us what you find.")),
    ("notice.insecure_origin_label", Message::Simple("Not secure")),
    ("notice.no_webrtc_label", Message::Simple("No WebRTC")),
    ("notice.evictable_label", Message::Simple("May be cleared")),
    ("notice.not_saving_label", Message::Simple("This tab doesn't save")),
    ("notice.save_failing_label", Message::Simple("Saving is failing")),
    ("notice.backend_silent_label", Message::Simple("Desktop not answering")),
    ("notice.device_waiting_label", Message::Simple("Connections to review")),
    ("notice.centre", Message::Simple("Notifications")),
    // -- The bell's modes, its drop-down and the Notifications window (toolset model §6b, `B-392`) --
    ("window_about.notifications", Message::Simple("Everything you were notified about: open, dismiss or delete it")),
    ("settings.notifications", Message::Simple("Notifications")),
    ("settings.notice_bell", Message::Simple("Notification bell")),
    ("notice.bell.count", Message::Simple("Number")),
    ("notice.bell.count.hint", Message::Simple("The bell shows how many notifications are new.")),
    ("notice.bell.dot", Message::Simple("Dot")),
    ("notice.bell.dot.hint", Message::Simple("The bell shows a dot when something is new, without counting up as more arrive.")),
    ("notice.bell.mute", Message::Simple("None")),
    ("notice.bell.mute.hint", Message::Simple("The bell shows nothing. Every notification is still listed.")),
    ("notice.popups", Message::Simple("Pop-ups")),
    ("notice.popups.hint", Message::Simple("A new notification also shows briefly in the corner of the screen. Turn this off to be left alone; the bell still lists everything.")),
    ("notice.popups.on", Message::Simple("On")),
    ("notice.popups.off", Message::Simple("Off")),
    ("settings.notice_popups", Message::Simple("Show pop-ups")),
    ("notice.clear_all", Message::Simple("Clear all")),
    ("notice.all", Message::Simple("All notifications")),
    ("notice.open", Message::Simple("Open")),
    ("notice.empty", Message::Simple("No notifications yet. When someone sends you a chat message, it is listed here.")),
    ("notice.state.new", Message::Simple("New")),
    ("notice.state.read", Message::Simple("Seen")),
    ("notice.col.when", Message::Simple("When")),
    ("notice.col.what", Message::Simple("Notification")),
    ("notice.col.state", Message::Simple("State")),
    ("notice.chat.title", Message::Simple("Message from {who}")),
    ("notice.chat.invited.title", Message::Simple("{who} added you to {room}")),
    ("notice.chat.invited.body", Message::Simple("Open it to join the group.")),
    // -- Per-kind delivery and the connections producer (toolset model §6c, `B-392`) --
    ("settings.notice_kinds", Message::Simple("What notifies you")),
    ("settings.notice_kinds.hint", Message::Simple("For each kind of notification: show it and count it on the bell, show it without counting it, or turn it off.")),
    ("notice.delivery.count", Message::Simple("Show and count on the bell")),
    ("notice.delivery.list", Message::Simple("Show without counting")),
    ("notice.delivery.off", Message::Simple("Off")),
    ("notice.kind.chat", Message::Simple("Chat messages")),
    ("notice.kind.chat.hint", Message::Simple("A message someone sends you.")),
    ("notice.kind.peer_connected", Message::Simple("A peer connected")),
    ("notice.kind.peer_connected.hint", Message::Simple("A peer you were not connected to is now connected.")),
    ("notice.kind.peer_disconnected", Message::Simple("A peer disconnected")),
    ("notice.kind.peer_disconnected.hint", Message::Simple("A connected peer dropped. Off at first: turn it on if you want to know.")),
    ("notice.peer_connected.title", Message::Simple("{who} connected")),
    ("notice.peer_connected.body", Message::Simple("A connection to this peer is open.")),
    ("notice.peer_disconnected.title", Message::Simple("{who} disconnected")),
    ("notice.peer_disconnected.body", Message::Simple("The connection to this peer dropped.")),
    ("notice.kind.shared_with_me", Message::Simple("Folders shared with you")),
    ("notice.kind.shared_with_me.hint", Message::Simple("Someone shared a folder with you. Opening it goes to File Manager → Shared with me.")),
    ("notice.shared_with_me.title", Message::Simple("{who} shared “{folder}” with you")),
    ("notice.shared_with_me.body_edit", Message::Simple("You can view and edit it.")),
    ("notice.shared_with_me.body_view", Message::Simple("You can view it.")),
    ("notice.settings", Message::Simple("Notification settings")),
    // -- The User Guide (`shell::guide`, toolset model §5, `B-391`) --
    ("window.user_guide", Message::Simple("User Guide")),
    ("window_about.user_guide", Message::Simple("Where to start: topics, the words we use, and search")),
    ("guide.topics_lead", Message::Simple("New here? Pick a topic. Each one says what you can do and opens the window that does it.")),
    ("guide.topics", Message::Simple("Topics")),
    ("guide.glossary", Message::Simple("Glossary")),
    ("guide.search", Message::Simple("Search")),
    ("guide.way.glossary", Message::Simple("The words this app uses, explained")),
    ("guide.commands_tip", Message::Simple("Each Open button runs a command, shown beside it. You can type the same command in the command palette (Alt+K).")),
    ("guide.in_the_shell", Message::Simple("In the shell")),
    // Opt-in (operator 12-21): a person who wants the shell turns it on.
    ("guide.shell.show", Message::Simple("Show shell commands")),
    ("guide.shell.hide", Message::Simple("Hide shell commands")),
    ("guide.help", Message::Simple("FAQ & troubleshooting")),
    ("guide.help.lead", Message::Simple("What to do when something goes wrong, and what people ask. More is added as people run into things.")),
    ("guide.help.problems", Message::Simple("Something's wrong")),
    ("guide.help.questions", Message::Simple("Common questions")),
    ("guide.faq.stuck", Message::Simple("The app froze or stopped responding")),
    ("guide.faq.stuck.a", Message::Simple("Reload the page. Your saved data is kept.")),
    ("guide.faq.other_tab", Message::Simple("It says another tab is using my storage")),
    ("guide.faq.other_tab.a", Message::Simple("Only one tab can save at a time. Close the other tab, then reload this one.")),
    ("guide.faq.cant_reach", Message::Simple("Peers can't connect to me")),
    ("guide.faq.cant_reach.a", Message::Simple("If you chose a meeting point after this page loaded, reload once. {connections} says what is missing.")),
    ("guide.faq.site_theme", Message::Simple("I changed my theme, but a site looks the same")),
    ("guide.faq.site_theme.a", Message::Simple("Your app theme colours this app only. A site looks the way its site theme says, and you change that one here.")),
    ("guide.faq.where_data", Message::Simple("Where is my data kept?")),
    ("guide.faq.where_data.a", Message::Simple("As entities in your peers' trees, kept where each peer runs: in this browser, or on disk for a native peer. {topic} explains it.")),
    ("guide.faq.who_sees", Message::Simple("Who can see what I share?")),
    ("guide.faq.find_window", Message::Simple("I can't find a window")),
    ("guide.shell.settings_note", Message::Simple("The shell shows the setting. No command changes it yet: use the window.")),
    ("guide.shell.themes_note", Message::Simple("Each theme is one entity, named for the theme. Read one with cat and its path.")),
    ("guide.windows", Message::Simple("Windows for this")),
    ("guide.open_window", Message::Simple("Open {window}")),
    ("guide.col.window", Message::Simple("Window")),
    ("guide.col.about", Message::Simple("What it is")),
    ("guide.col.word", Message::Simple("Word")),
    ("guide.col.means", Message::Simple("Meaning")),
    ("guide.col.found", Message::Simple("In the guide")),
    ("guide.search_placeholder", Message::Simple("Search the guide")),
    ("guide.search_hint", Message::Simple("Type a word, such as theme, peer or share.")),
    ("guide.search_none", Message::Simple("Nothing in the guide matches that.")),
    ("guide.topic.start", Message::Simple("Getting around")),
    ("guide.topic.start.intro", Message::Simple("The menu, windows, the command palette, and where the app tells you things.")),
    ("guide.topic.tree", Message::Simple("Your data and the tree")),
    ("guide.topic.tree.intro", Message::Simple("Everything you have here is kept as entities in a peer's tree: your settings, themes, sites, files and posts. Each window shows part of it. The Entity Tree and the Shell show all of it, by path.")),
    ("guide.topic.apps", Message::Simple("Apps and what you can do")),
    ("guide.topic.apps.intro", Message::Simple("Play games, run apps, read sites, talk with people and follow what they post.")),
    ("guide.topic.themes", Message::Simple("Themes")),
    ("guide.topic.themes.intro", Message::Simple("There are two kinds. An app theme colours this app: its windows, menus and bars. A site theme is how a site looks, and it travels with the site, so everyone who reads it sees it.")),
    ("guide.topic.peers", Message::Simple("Peers")),
    ("guide.topic.peers.intro", Message::Simple("A peer is one participant in the network, with its own identity and its own data. This browser runs peers of its own.")),
    ("guide.topic.sharing", Message::Simple("Sharing and the network")),
    ("guide.topic.sharing.intro", Message::Simple("Share with other peers, see who can see what, and take it back.")),
    ("guide.topic.making", Message::Simple("Making and publishing")),
    ("guide.topic.making.intro", Message::Simple("Write sites, look at repositories and builds, and work with the data directly.")),
    ("guide.topic.hosting", Message::Simple("Running your own")),
    ("guide.topic.hosting.intro", Message::Simple("A native peer runs on a computer, outside the browser. It keeps its data on disk and stays reachable. The desktop app starts one.")),
    ("guide.topic.system", Message::Simple("System and settings")),
    ("guide.topic.system.intro", Message::Simple("Your preferences, and what this app is doing: storage, load, and who asked for what.")),
    ("guide.task.open_window", Message::Simple("Open a window")),
    ("guide.task.palette", Message::Simple("Run anything by name")),
    ("guide.task.notices", Message::Simple("Read your notifications")),
    ("guide.task.keys", Message::Simple("See every keyboard shortcut")),
    ("guide.task.see_tree", Message::Simple("See your tree")),
    ("guide.task.where_kept", Message::Simple("Find where something is kept")),
    ("guide.task.read_entity", Message::Simple("Read one entity")),
    ("guide.task.name_peer", Message::Simple("Name a peer in the shell")),
    ("guide.task.run_app", Message::Simple("Play a game or run an app")),
    ("guide.task.read_site", Message::Simple("Read a site")),
    ("guide.task.chat", Message::Simple("Talk with someone")),
    ("guide.task.follow", Message::Simple("Follow people")),
    ("guide.task.change_theme", Message::Simple("Change your theme")),
    ("guide.task.make_theme", Message::Simple("Make a theme")),
    ("guide.task.edit_site_theme", Message::Simple("Edit a site theme")),
    ("guide.task.theme_your_site", Message::Simple("Give your site a theme")),
    ("guide.task.read_in_theme", Message::Simple("Read every site in one theme")),
    ("guide.task.my_peers", Message::Simple("See your peer network")),
    ("guide.task.meet", Message::Simple("Meet and connect to a peer")),
    ("guide.task.add_peer", Message::Simple("Run another peer in this browser")),
    ("guide.task.identities", Message::Simple("See your peers' identities")),
    ("guide.task.share_folder", Message::Simple("Share a folder")),
    ("guide.task.who_sees", Message::Simple("See who can see what you share")),
    ("guide.task.get_file", Message::Simple("Get a file from another device")),
    ("guide.task.make_site", Message::Simple("Make a site")),
    ("guide.task.shell", Message::Simple("Type commands")),
    ("guide.task.native_peer", Message::Simple("Check the native peer")),
    ("guide.task.terminal", Message::Simple("Use a command line on it")),
    ("guide.task.preferences", Message::Simple("Change your preferences")),
    ("guide.task.space", Message::Simple("See where space goes")),
    ("guide.step.open_window", Message::Simple("The menu has four groups: {apps}, {peers}, {system} and {developer}. Pick a window there, or press an Open button in this guide.")),
    ("guide.step.palette", Message::Simple("Press Alt+K, or the command button at the top right, and type what you want.")),
    ("guide.step.palette_shell", Message::Simple("What you run there is kept, with your history. {open}, under what a command printed, shows it in a Shell.")),
    ("guide.step.notices", Message::Simple("The bell at the top right lists what the app wants you to know. Click a title to read more.")),
    ("guide.step.keys", Message::Simple("{keybinds} lists every key the app uses.")),
    ("guide.step.see_tree", Message::Simple("Every entity your peers keep, by path. Pick one to read it.")),
    ("guide.step.where_kept", Message::Simple("Your settings and themes are under app/entity-browser, your sites under sites, your files under files and your posts under app/feed.")),
    ("guide.step.read_entity", Message::Simple("In the Shell, type cat and a path. An entity is shown as CBOR, the form it is stored in.")),
    ("guide.step.name_peer", Message::Simple("@system is this browser's main peer, the one windows use unless you pick another. @self is the peer the Shell is on. pwd says where you are.")),
    ("guide.step.run_app", Message::Simple("Pick a card to run it.")),
    ("guide.step.read_site", Message::Simple("Sites are kept by peers: yours and other people's.")),
    ("guide.step.chat.connect", Message::Simple("First connect to their peer.")),
    ("guide.step.chat.start", Message::Simple("Then start a chat with them.")),
    ("guide.step.follow", Message::Simple("{follow} keeps you reading someone; {post} writes in your own feed.")),
    ("guide.step.change_theme", Message::Simple("Under {appearance}, change {theme}. It colours this app only, never a site's pages.")),
    ("guide.step.make_theme", Message::Simple("Pick {app} or {site}, then {from} and the theme to start from. Every theme can be copied, the built-in ones too.")),
    ("guide.step.edit_site_theme", Message::Simple("Open a site theme. Change its values, its {sheet}, or {text}, then {save}. The sample page redraws as you type.")),
    ("guide.step.theme_your_site", Message::Simple("On a site you made, choose its {site_theme}. The site carries that theme when you publish it, and editing the theme later updates the site.")),
    ("guide.step.read_in_theme", Message::Simple("In the sites list, pick a theme under {show_in} to draw every site in it. {own} shows each site as its author made it again.")),
    ("guide.step.my_peers", Message::Simple("A map of every peer you have and how they are linked. Click one to see what it offers and to manage it.")),
    ("guide.step.meet", Message::Simple("Meet a peer, connect to it, and answer requests.")),
    ("guide.step.add_peer", Message::Simple("Use {add}.")),
    ("guide.step.identities", Message::Simple("Each peer's public identity and role.")),
    ("guide.step.share_folder", Message::Simple("Pick a folder and use {share} to choose who can see it.")),
    ("guide.step.who_sees", Message::Simple("Every permission you gave is listed, and you can take each one back.")),
    ("guide.step.get_file", Message::Simple("The other device must be connected to you.")),
    ("guide.step.make_site", Message::Simple("Write and edit your pages there.")),
    ("guide.step.shell", Message::Simple("Type help to list every command.")),
    ("guide.step.native_peer", Message::Simple("See whether it is running, and what it offers.")),
    ("guide.step.terminal", Message::Simple("A command line on the computer the native peer runs on.")),
    ("guide.step.preferences", Message::Simple("Language, theme, what opens at start, and more.")),
    ("guide.step.space", Message::Simple("How much each peer stores, and where the space goes.")),
    // ⭐ The guide layer (operator 12-22): a guide's title, its card's line, its paragraphs, and its new tasks.
    ("guide.task.arrange", Message::Simple("Arrange your windows")),
    ("guide.step.arrange", Message::Simple("Windows can sit in a column, a row, slots or desks. {topic} explains each.")),
    ("guide.g.apps_run", Message::Simple("Apps, games and sites")),
    ("guide.g.apps_run.line", Message::Simple("Run what peers offer, and read their sites.")),
    ("guide.g.apps_people", Message::Simple("Chat and feeds")),
    ("guide.g.apps_people.line", Message::Simple("Talk with someone, and follow what they post.")),
    ("guide.g.peer_kinds", Message::Simple("What a peer is")),
    ("guide.g.peer_kinds.line", Message::Simple("Browsers and computers, and the map of every peer you know.")),
    ("guide.p.peer_kinds.what", Message::Simple("A peer has a key, which is who it is, and a tree, which is what it keeps. Peers reach each other over the network, and each sees only what the other lets it see.")),
    ("guide.p.peer_kinds.browser", Message::Simple("{browser}: a peer in a browser tab. It keeps its data in the browser and comes and goes with the tab. This browser runs one, your main peer, and can run more.")),
    ("guide.p.peer_kinds.computer", Message::Simple("{computer}: a native peer, running on a computer outside the browser. It keeps its data on disk and keeps running when browsers close. It can offer more: folders on its disk, a terminal, builds, running programs, and a meeting point for other peers.")),
    ("guide.p.peer_kinds.map", Message::Simple("Other people's peers, and yours on other devices, are peers of these same two kinds. {network} draws every peer you know: square for a computer, round for a browser, a green dot when it is connected, ⚙ when you manage it.")),
    ("guide.g.desktop", Message::Simple("The desktop app")),
    ("guide.g.desktop.line", Message::Simple("The computer's own peer, and what its window is for.")),
    ("guide.p.desktop.what", Message::Simple("The desktop app runs a native peer on your computer. That peer is the desktop: it keeps your data on disk and stays reachable while the app runs. The app's window is a way in to it, and a small peer of its own that talks only to the desktop.")),
    ("guide.p.desktop.browser", Message::Simple("Set the desktop up in its window, and use a browser for the rest. On Linux the window cannot connect directly to other peers, because it has no WebRTC. So meet and connect from a browser; the desktop can be the rendezvous node the browsers meet through.")),
    ("guide.p.desktop.name", Message::Simple("Give a computer you manage its name under {its_name}, on its card in {network}. Every peer it lets in sees that name beside its id, until they give it a name of their own.")),
    ("guide.task.full_access", Message::Simple("Manage the desktop from a browser")),
    ("guide.step.full_access", Message::Simple("On the desktop, open {connections} and press {full} on the browser's row. The browser can then do everything the desktop's window can.")),
    ("guide.step.full_access_back", Message::Simple("To end it, press {take} on that peer's row in {network}. It stops at once.")),
    ("guide.g.connect", Message::Simple("Connecting and rendezvous nodes")),
    ("guide.g.connect.line", Message::Simple("How two peers find each other, and what to do when they can't.")),
    ("guide.p.connect.node", Message::Simple("Peers connect directly to each other. To find each other first, they meet at a rendezvous node: a peer that introduces them and is never in the path of their data. A desktop app can be one.")),
    ("guide.p.connect.find", Message::Simple("In {connections}, type the node's address and press {find}. That chooses the node, keeps it across reloads, and looks for anyone who pressed the same at the same address. They will see this device.")),
    ("guide.p.connect.meet", Message::Simple("{meet} finds someone by a name instead of an id. {tag} meets anyone who types the same name, so anyone who guesses it can meet you too. {lobby} shows everyone at the node. Meeting only introduces you: it grants nothing on its own.")),
    ("guide.p.connect.ice", Message::Simple("A node may also offer a reflector (STUN), which helps devices find their way to each other across routers. Without one, devices offer only local addresses, which may not connect even on one Wi-Fi. A relay (TURN), which you add, carries the connection when nothing else gets through.")),
    ("guide.p.connect.requests", Message::Simple("Someone who connects to you sees nothing until you share with them. On a desktop, {requests} lists them. Name them before you share. To check it is them, compare the id under This device in their {connections} window with the one you see.")),
    ("guide.task.connect_two", Message::Simple("Connect two devices")),
    ("guide.step.connect_two.find", Message::Simple("On both devices, type the same rendezvous node's address and press {find}. Each tries the other for two minutes.")),
    ("guide.step.connect_two.save", Message::Simple("When the other device shows up, press {save} to keep it, then {name} to say who it is.")),
    ("guide.step.connect_two.share", Message::Simple("To let it see something, open a folder and use {share}.")),
    ("guide.g.local_peers", Message::Simple("More peers in this browser")),
    ("guide.g.local_peers.line", Message::Simple("Separate identities, each with its own tree, side by side.")),
    ("guide.p.local_peers", Message::Simple("This browser can run more than one peer. Each has its own key and its own tree, kept apart from the others. A window can be switched to another of them, but only your main peer can be connected back to from outside.")),
    ("guide.g.share_how", Message::Simple("How sharing works")),
    ("guide.g.share_how.line", Message::Simple("What a permission is, what you can share, and taking it back.")),
    ("guide.p.share.nothing", Message::Simple("Another peer sees nothing of yours until you give it permission. A permission is held by one peer on another: it names part of your tree, and what they may do with it: read it, or also see it change.")),
    ("guide.p.share.what", Message::Simple("You can share a folder, a site, your feed, a conversation, or a list of files you offer. Each is a permission, and {permissions} lists every one you gave, with who holds it and a way to take it back.")),
    ("guide.p.share.name", Message::Simple("Every peer you let in can read the name a peer gives itself, whether or not you share anything with it. Nothing else is seen until you share.")),
    ("guide.p.share.forget", Message::Simple("Forgetting a peer in {connections} stops reconnecting to it, but what you shared stays shared. To take it back, use {stop} in {permissions}.")),
    ("guide.g.share_files", Message::Simple("Files and names")),
    ("guide.g.share_files.line", Message::Simple("Get files from another device, and see where names are looked up.")),
    ("guide.task.names", Message::Simple("See where names are looked up")),
    ("guide.step.names", Message::Simple("The registries this app uses, what they carry, and what was checked.")),
    ("guide.g.windows", Message::Simple("Arranging windows")),
    ("guide.g.windows.line", Message::Simple("Columns, rows, slots and desks, and what a phone does.")),
    ("guide.p.windows.where", Message::Simple("In {settings}, {windows} has {arrangement}: how open windows are laid out. There are five, and you can switch at any time.")),
    ("guide.p.windows.scroll", Message::Simple("{column}: windows sit in one column, and you scroll to reach the rest. {row}: windows sit side by side, each full height, and you scroll sideways.")),
    ("guide.p.windows.one", Message::Simple("{one}: one window fills the screen, and the taskbar holds the rest. Click one there to show it.")),
    ("guide.p.windows.tiled", Message::Simple("{tiled}: windows share the screen, each in a slot. ⊞ on a window's header divides its slot, and the next window you open fills an empty slot. {tile} sets how the slots divide the screen.")),
    ("guide.p.windows.desks", Message::Simple("{desks}: several screens of slots. A window with nowhere to go gets a desk of its own, and the bar switches between desks.")),
    ("guide.p.windows.narrow", Message::Simple("On a narrow screen, such as a phone, the app always uses {column}, whatever you chose. Your choice is kept, and comes back on a wider screen.")),
    ("guide.p.windows.new_at", Message::Simple("{new_at} decides whether a window you open goes first or last: in the column, the row, the taskbar and {list} alike.")),
    ("guide.step.arrange_settings", Message::Simple("Under {windows}, pick {arrangement}.")),
    ("guide.g.prefs", Message::Simple("Preferences and space")),
    ("guide.g.prefs.line", Message::Simple("Language, theme, what opens at start, and how much is stored.")),
    ("guide.term.peer", Message::Simple("Peer")),
    ("guide.term.peer.means", Message::Simple("A participant in the network, with its own identity and its own data. Peers talk to each other directly.")),
    ("guide.term.native_peer", Message::Simple("Native peer")),
    ("guide.term.native_peer.means", Message::Simple("A peer that runs on a computer outside the browser, keeps its data on disk and stays reachable. The desktop app starts one.")),
    ("guide.term.tree", Message::Simple("Tree")),
    ("guide.term.tree.means", Message::Simple("Everything a peer keeps, as entities arranged by path, like files in folders. Your settings, themes, sites, files and posts are all in it.")),
    ("guide.term.window", Message::Simple("Window")),
    ("guide.term.window.means", Message::Simple("One tool in this app. Open windows from the menu, the command palette or this guide.")),
    ("guide.term.permission", Message::Simple("Permission")),
    ("guide.term.permission.means", Message::Simple("Leave one peer gives another to read or do something. Permissions lists the ones you gave.")),
    ("guide.term.site", Message::Simple("Site")),
    ("guide.term.site.means", Message::Simple("Pages a peer publishes for others to read.")),
    ("guide.term.publish", Message::Simple("Publish")),
    ("guide.term.publish.means", Message::Simple("Make something you made readable by other peers.")),
    ("guide.term.feed", Message::Simple("Feed")),
    ("guide.term.feed.means", Message::Simple("What someone posts, for the people who follow them.")),
    ("guide.term.registry", Message::Simple("Registry")),
    ("guide.term.registry.means", Message::Simple("Where a name is looked up, to find the peer it stands for.")),
    ("guide.term.command", Message::Simple("Command")),
    ("guide.term.command.means", Message::Simple("One thing the app can do, by name, such as open Settings. Buttons, keys, the palette, the shell and this guide all run commands.")),
    ("guide.term.palette", Message::Simple("Command palette")),
    ("guide.term.palette.means", Message::Simple("A search over every command. Press Alt+K, or the button at the top right.")),
    ("guide.term.theme", Message::Simple("Theme")),
    ("guide.term.theme.means", Message::Simple("How something looks. This app has two kinds: an app theme and a site theme.")),
    ("guide.term.app_theme", Message::Simple("App theme")),
    ("guide.term.app_theme.means", Message::Simple("The colours of this app's windows, menus and bars. Only this app reads it.")),
    ("guide.term.site_theme", Message::Simple("Site theme")),
    ("guide.term.site_theme.means", Message::Simple("How a site looks: its values and stylesheet, kept with the site so every reader sees them. You can also read every site in a theme you pick.")),
    ("guide.term.entity", Message::Simple("Entity")),
    ("guide.term.entity.means", Message::Simple("One piece of data in a peer's tree, at a path. A setting, a theme, a page and a post are each an entity.")),
    ("guide.term.path", Message::Simple("Path")),
    ("guide.term.path.means", Message::Simple("Where an entity is in the tree, such as sites/blog/manifest. It starts with the peer that keeps it.")),
    ("window.knowledge_base", Message::Simple("Knowledge Base")),
    ("window.key_manager", Message::Simple("Key Manager")),
    ("window.peer_connections", Message::Simple("Connections")),
    ("window.file_transfer", Message::Simple("File Transfer")),
    ("window.files", Message::Simple("File Manager")),
    // -- Sharing window (the capability surface) --
    ("window.sharing", Message::Simple("Permissions")),
    (
        "sharing.subtitle",
        Message::Simple("The grants you have given other peers, and taking them back."),
    ),
    (
        "sharing.empty",
        Message::Simple("You have not shared anything. Offering a file or starting a chat shares something, and it shows up here."),
    ),
    ("sharing.col_what", Message::Simple("What")),
    ("sharing.col_who", Message::Simple("Who can see it")),
    ("sharing.col_may", Message::Simple("They may")),
    ("sharing.kind_file", Message::Simple("File")),
    ("sharing.kind_offer_list", Message::Simple("Your list of offered files")),
    ("sharing.kind_conversation", Message::Simple("A conversation")),
    ("sharing.kind_site", Message::Simple("A site")),
    ("sharing.kind_feed", Message::Simple("Your feed")),
    ("sharing.kind_folder", Message::Simple("A folder")),
    ("sharing.kind_subtree", Message::Simple("Part of your tree")),
    (
        "sharing.who_anyone",
        Message::Simple("Anyone who can reach you"),
    ),
    (
        "sharing.who_nobody",
        Message::Simple("Nobody yet — shared with no one"),
    ),
    ("sharing.who_with_role", Message::Simple("{name} \u{b7} {role}")),
    ("sharing.may_read", Message::Simple("read it")),
    ("sharing.may_watch", Message::Simple("see it change")),
    ("sharing.stop_sharing", Message::Simple("Stop sharing")),
    ("sharing.stop_offering", Message::Simple("Stop offering")),
    ("sharing.stop_listing", Message::Simple("Stop listing")),
    (
        "sharing.err_gone",
        Message::Simple("That share is no longer here — nothing was changed."),
    ),
    (
        "sharing.err_unrouted",
        Message::Simple("This peer is not routed, so nothing could be changed."),
    ),
    (
        "sharing.caveat_bytes",
        Message::Simple("Stopping takes away the listing and the permission. A file someone already copied stays on their device."),
    ),
    (
        "sharing.caveat_handshake",
        Message::Simple("Someone already connected may need to reconnect before a change here reaches them."),
    ),
    ("window.execute_console", Message::Simple("Execute Console")),
    ("window.query_console", Message::Simple("Query Console")),
    ("window.settings", Message::Simple("Settings")),
    ("window.keybinds", Message::Simple("Keybinds")),
    ("window.event_log", Message::Simple("Event Log")),
    ("window.peers", Message::Simple("Internal Peers")),
    ("window.shell", Message::Simple("Shell")),
    ("window.chat", Message::Simple("Chat")),
    ("chat.conversation", Message::Simple("conversation: {id}")),
    ("chat.empty", Message::Simple("No messages yet — say something.")),
    ("chat.placeholder", Message::Simple("Message…")),
    ("chat.rooms", Message::Simple("Rooms")),
    ("chat.direct", Message::Simple("Direct messages")),
    ("chat.pick", Message::Simple("Pick a room or a person from the list.")),
    ("chat.open_connections", Message::Simple("Open Connections")),
    ("chat.new_group", Message::Simple("New group")),
    ("chat.group_title", Message::Simple("Group name")),
    ("chat.group_title_placeholder", Message::Simple("What is this group called?")),
    ("chat.group_members", Message::Simple("Who's in it")),
    ("chat.group_create", Message::Simple("Create group")),
    ("chat.group_with", Message::Simple("Group with {names}")),
    ("chat.lobby_room", Message::Simple("Lobby room")),
    ("chat.a_group", Message::Simple("a group")),
    ("chat.group_needs_member", Message::Simple("Pick at least one person to put in the group.")),
    ("chat.group_opening", Message::Simple("Opening the group…")),
    ("chat.group_not_created", Message::Simple("The group was not created. Try again.")),
    ("chat.group_not_joined", Message::Simple("Couldn't open this group: the person who shared it didn't answer. Try again when they're connected.")),
    ("chat.start_hint", Message::Simple("Connect to a peer (Peer Connections) to start a chat.")),
    ("chat.start_by_id_placeholder", Message::Simple("…or paste a peer id, then Enter")),
    ("chat.invalid_peer_id", Message::Simple("Not a valid peer id — paste the peer’s full id.")),
    ("chat.taken_back", Message::Simple("You stopped sharing this conversation, so they cannot read what you write here.")),
    ("chat.share_again", Message::Simple("Share again")),
    (
        "chat.no_establisher",
        Message::Simple(
            "This peer can’t be reached back — they can find you, but nothing can \
             connect to you. Switch this window to your main peer.",
        ),
    ),
    // --- Why the network could not carry it (`crate::adapters::connectivity::reachability`) ---
    //
    // Three rules these strings obey, from the design's §3.3:
    //   - never name a specific NAT type — we can observe our own candidate
    //     types, we cannot observe whether the far side is symmetric, and a
    //     confident wrong diagnosis is worse than a vague right one;
    //   - never promise a relay will fix it — it fixes the restrictive-NAT
    //     rows, and it does not fix a friend who closed their laptop, which is
    //     why `no_direct_path` describes the situation instead of predicting;
    //   - never quote a TTL or a retry count.
    // Each names the fix without naming a culprit.
    // The far side never answered. Says nothing about the network, deliberately
    // — nothing about it was tried.
    (
        "chat.reach_no_counterpart",
        Message::Simple(
            "That device didn’t answer. It has to be online with this app open, meeting \
             through the same rendezvous node.",
        ),
    ),
    (
        "chat.reach_no_reflector",
        Message::Simple(
            "No direct connection opened. This rendezvous node offers no reflector, so \
             only addresses on your local network were tried, and they didn't connect. \
             On one network, something may be keeping devices apart (guest Wi-Fi, a \
             firewall). Across networks, add a reflector to the rendezvous node.",
        ),
    ),
    (
        "chat.reach_reflector_unreachable",
        Message::Simple(
            "The reflector didn’t answer, so we never learned this device’s address \
             beyond your local network. Check its address, or its operator may be down.",
        ),
    ),
    (
        "chat.reach_no_direct_path",
        Message::Simple(
            "This network needs a relay — neither device can be reached directly. \
             Add a relay on the rendezvous node you meet through.",
        ),
    ),
    ("window.chain_trace", Message::Simple("Chain Trace")),
    ("window.path_tap", Message::Simple("Path Tap")),
    ("window.wire_recorder", Message::Simple("Wire Recorder")),
    ("window.content_stream", Message::Simple("Content Stream")),
    ("window.feed", Message::Simple("Feed")),
    ("window.site_browser", Message::Simple("Site Browser")),
    ("window.registry_browser", Message::Simple("Registry Browser")),
    ("window.storage", Message::Simple("Storage")),
    ("window.site_creator", Message::Simple("Site Creator")),
    ("window.system_overview", Message::Simple("Peer Network")),
    ("window.terminal", Message::Simple("Terminal")),
    ("window.repositories", Message::Simple("Repositories")),
    // The Terminal window (`B-375`): a shell on a native peer over `host/process`. "Hang up" is
    // the act's own name — closing a terminal IS a hangup, and it is what ends a shell.
    ("terminal.on_host", Message::Simple("{program} on {peer}")),
    (
        "terminal.none",
        Message::Simple("No native peer offers a terminal. Turn it on in Peer Network, under Terminal."),
    ),
    ("terminal.open", Message::Simple("Open a shell")),
    ("terminal.open_again", Message::Simple("Open another")),
    ("terminal.opening", Message::Simple("Opening…")),
    ("terminal.running", Message::Simple("Running")),
    ("terminal.hang_up", Message::Simple("Hang up")),
    ("terminal.ended", Message::Simple("Ended ({how})")),
    ("terminal.failed", Message::Simple("Could not open a shell: {why}")),
    ("terminal.input_failed", Message::Simple("Typing did not reach the shell: {why}")),
    ("terminal.idle_hangup", Message::Simple("The native peer hung this shell up: nothing was typed into it and nothing was following its output for a minute. Open a new one.")),
    ("terminal.output_refused", Message::Simple("This shell is running, but the native peer refuses this page its output, so nothing it prints can show here: {why}")),
    ("terminal.missed", Message::Simple("Some output was dropped before it was shown.")),
    ("terminal.echo", Message::Simple("Keys echo in {ms} ms")),
    ("terminal.echo_read", Message::Simple("Keys echo in {ms} ms, each read back")),
    (
        "terminal.echo_hint",
        Message::Simple("How long a key you type takes to appear, over this link: the middle of the last 20. Read back means the native peer's notifications are not reaching this page, so each key waits for a second request."),
    ),
    // Repositories (`B-374`): any peer's, read live.
    ("repos.whose", Message::Simple("Whose repositories")),
    ("repos.published_peer", Message::Simple("Published by {peer}")),
    // The picker says how many each publisher lists (`B-450`).
    (
        "repos.whose_count",
        Message::Plural(&[(PluralCategory::One, "{peer} — {n} repository"), (PluralCategory::Other, "{peer} — {n} repositories")]),
    ),
    ("repos.whose_none", Message::Simple("{peer} — no repositories")),
    ("repos.read_from", Message::Simple("Read from its publication at {origin}")),
    ("repos.compare", Message::Simple("Compare with…")),
    ("repos.no_changes", Message::Simple("These two versions hold the same files.")),
    ("repos.too_different", Message::Simple("The two versions of this file are too different to compare line by line.")),
    ("repos.older_not_served", Message::Simple("This version of the file is not available live: a connected peer serves only the files in its current version. A published copy of the repository can show it.")),
    ("repos.current_below", Message::Simple("Below: the file as it is now.")),
    ("repos.unreadable", Message::Simple("Could not read it: {why}")),
    // ⛔ No road is not *none* (arch `-23-b` BR-23b-2): the clause after *Could not read …:*, said at once.
    ("repos.no_road", Message::Simple("there is no way to reach {peer} from here: it is not connected, and no domain this app knows publishes it.")),
    ("repos.none", Message::Simple("No repositories here yet. A folder becomes one with `repo create <id> <folder>`, run on the peer that holds the folder.")),
    ("repos.listed_twice", Message::Simple("Broken: listed twice by its publisher")),
    ("repos.row_unreadable", Message::Simple("Broken: a row that could not be read")),
    ("repos.gone", Message::Simple("This repository is no longer listed.")),
    ("repos.head", Message::Simple("{branch} is at {version}")),
    ("repos.unattributed", Message::Simple("Unattributed")),
    ("repos.refused", Message::Simple("Record refused")),
    ("repos.no_record", Message::Simple("Not recorded")),
    ("repos.no_files", Message::Simple("This version holds no files.")),
    ("repos.kind_link", Message::Simple("Link to {target}")),
    ("repos.binary", Message::Simple("Not text ({bytes} bytes), so not shown.")),
    ("repos.too_large", Message::Simple("Too large to show here ({bytes} bytes).")),
    ("repos.all", Message::Simple("All repositories")),
    ("repos.history_note", Message::Simple("History starts when this peer first recorded the folder. A checkout's earlier git history is not brought in yet.")),
    ("repos.files", Message::Simple("Files")),
    ("repos.pick_file", Message::Simple("Pick a file.")),
    ("repos.wrap", Message::Simple("Wrap lines")),
    ("repos.gone_file", Message::Simple("This file is no longer in the repository.")),
    ("repos.viewer_failed", Message::Simple("The viewer did not start: {why}")),
    ("repos.build", Message::Simple("Build")),
    ("repos.build_starting", Message::Simple("Asking {host} to build this version…")),
    ("repos.build_on_host", Message::Simple("{host} is building this version: {done} of {n} steps done. It carries on if you close this window; the Builds window shows each step.")),
    ("repos.build_ended", Message::Simple("{host} built this version: {n} steps, {reused} of them already done.")),
    ("repos.build_no_file", Message::Simple("This version has no .entity/build.toml, so there is nothing to build.")),
    ("repos.build_failed", Message::Simple("{host} did not build this version: {why}")),
    ("repos.open_builds", Message::Simple("Open Builds")),
    ("repos.build_refused", Message::Simple("{host} does not build for this device: it has not given this device builds, or it has no container runner that works (a desktop builds with rootless podman).")),
    ("repos.keep", Message::Simple("Keep on {host}")),
    ("repos.keeping", Message::Simple("Asking {host} to keep it…")),
    ("repos.kept_on", Message::Simple("{host} keeps {peer}'s repository, as theirs: it copies it when it can reach them, keeps it current, and builds it there.")),
    ("repos.keep_failed", Message::Simple("{host} did not keep it: {why}")),
    // Builds (`B-381`): what a host built and ran, judged by nothing (PACKAGE A5-1).
    ("window.builds", Message::Simple("Builds")),
    ("builds.host", Message::Simple("Whose builds")),
    ("builds.runner", Message::Simple("Runner")),
    ("builds.runner_offered", Message::Simple("Offers a container runner: {runner}")),
    ("builds.runner_shown", Message::Simple("Offers a container runner: {runner}, shown working by the run {run}")),
    ("builds.runner_none", Message::Simple("{host} has not checked its container runner yet. It checks on the first build, on that build's own image.")),
    ("builds.preparing", Message::Simple("{host} is getting step {step} ready: its image is pulled or built first, which can take several minutes on a computer that has not built it before.")),
    ("builds.runs", Message::Simple("Runs")),
    ("builds.no_runs", Message::Simple("{host} has no runs yet. Every build or job it runs shows here, failed ones too.")),
    ("builds.no_published_runs", Message::Simple("{host} has published no runs.")),
    ("builds.partial", Message::Simple("Not all of {host}'s published runs were read: there are more than these.")),
    ("builds.from_publication", Message::Simple("Read from {host}'s publication at {origin}: the runs it published, all ended. A publication does not carry its runner.")),
    ("builds.aimed_missing", Message::Simple("The build that link points to is not among the runs {host} shows here.")),
    ("builds.inputs_published", Message::Simple("{host}'s publication names each input by its hash, under Details. Where each one came from is read from {host} itself.")),
    ("builds.refused", Message::Simple("{host} does not let this device read its builds.")),
    ("builds.unreadable", Message::Simple("Could not read {host}'s builds: {why}")),
    ("builds.no_road", Message::Simple("This device's peer is not ready to read anything yet.")),
    ("builds.no_road_to", Message::Simple("there is no way to reach {peer} from here: it is not connected, and no domain this app knows publishes it.")),
    ("builds.col_instance", Message::Simple("Job")),
    ("builds.col_run", Message::Simple("Run")),
    ("builds.col_state", Message::Simple("State")),
    ("builds.col_settings", Message::Simple("Settings")),
    ("builds.col_by", Message::Simple("Made by")),
    ("builds.show", Message::Simple("Show")),
    ("builds.exit", Message::Simple("exit {code}")),
    ("builds.ended_by", Message::Simple("ended by {by}")),
    ("builds.yes", Message::Simple("yes")),
    ("builds.no", Message::Simple("no")),
    ("builds.not_stated", Message::Simple("not stated")),
    ("builds.isolation", Message::Simple("network {network}, files {files}, privilege {privilege}")),
    ("builds.settings", Message::Simple("sandbox: {sandbox} · hermetic: {hermetic} · isolated: {isolation} · instance: {instance}")),
    ("builds.run", Message::Simple("Run")),
    ("builds.run_named", Message::Simple("Run {run} of {instance}")),
    ("builds.run_gone", Message::Simple("This run is no longer listed.")),
    ("builds.system", Message::Simple("System")),
    ("builds.description", Message::Simple("Description")),
    ("builds.attempt", Message::Simple("Attempt")),
    ("builds.input", Message::Simple("Input {name}")),
    ("builds.log", Message::Simple("Log")),
    ("builds.no_outputs", Message::Simple("This run left no outputs.")),
    ("builds.output", Message::Simple("Output {name}: {output}")),
    ("builds.no_records", Message::Simple("No build record on this host names this output yet.")),
    ("builds.records_refused", Message::Simple("This host does not let this device read the records about this output.")),
    ("builds.record_unreadable", Message::Simple("A record at {at} could not be read: {why}")),
    ("builds.key", Message::Simple("Key: {format} · request {request} · target {target} · inputs: {inputs}")),
    ("builds.several_outputs", Message::Simple("Outputs under this key: {n}. The build is not deterministic under it, or an input went unnamed.")),
    ("builds.output_records", Message::Simple("Output {output} · records: {records} · parties: {parties}")),
    ("builds.started", Message::Simple("Started")),
    ("builds.built_from", Message::Simple("Built from")),
    ("builds.from_version", Message::Simple("{repo} at version {version}")),
    ("builds.from_version_said", Message::Simple("{repo} at version {version}: “{message}”")),
    ("builds.from_not_repo", Message::Simple("Input {name} ({input}): not a version of a repository on this host")),
    ("builds.from_not_found", Message::Simple("Not among the newest {n} versions of {repo} ({input})")),
    ("builds.from_step", Message::Simple("The output of step {step}, run {run}")),
    ("builds.from_step_unknown", Message::Simple("The output of step {step} ({input}); no run kept here made it")),
    ("builds.files_none", Message::Simple("{host} does not hold this output's files.")),
    ("builds.files_digest_only", Message::Simple("Published by its hash only: another step was built from it, and its files stay with {host}.")),
    ("builds.files_empty", Message::Simple("This output is empty.")),
    ("builds.col_path", Message::Simple("Path")),
    ("builds.col_kind", Message::Simple("Kind")),
    ("builds.kind_file", Message::Simple("file")),
    ("builds.kind_program", Message::Simple("program (executable)")),
    ("builds.kind_link", Message::Simple("link to {target}")),
    ("builds.kind_folder", Message::Simple("empty folder")),
    ("builds.details", Message::Simple("Details")),
    ("builds.log_waiting", Message::Simple("The log can be read once the run ends.")),
    ("builds.log_none", Message::Simple("This run kept no log.")),
    ("builds.log_empty", Message::Simple("The run printed nothing.")),
    ("builds.log_live", Message::Simple("Live: what the run has printed so far, read again every second.")),
    ("builds.log_live_empty", Message::Simple("Nothing printed yet.")),
    ("builds.log_live_missed", Message::Simple("Earlier output is not shown here. All of it can be read once the run ends.")),
    ("builds.not_text", Message::Simple("{bytes} bytes, not text. Save it to keep it.")),
    ("builds.save_failed", Message::Simple("Not saved: {why}")),
    ("builds.saving", Message::Simple("Reading {path} from {host} to save it. A large file takes a while; the download starts once all of it is here.")),
    ("builds.step", Message::Simple("{repo} · step {step}")),
    ("builds.state_starting", Message::Simple("Starting")),
    ("builds.state_running", Message::Simple("Running")),
    ("builds.state_succeeded", Message::Simple("Succeeded")),
    ("builds.state_failed", Message::Simple("Failed")),
    ("builds.state_not_started", Message::Simple("Could not start")),
    ("builds.log_live_none", Message::Simple("No output yet. It shows here as soon as the run prints something.")),
    ("builds.following", Message::Simple("Following this build: each step opens here as it starts. Open another run to stop following.")),
    ("window.system_monitor", Message::Simple("System Monitor")),
    ("window.access_log", Message::Simple("Access Log")),
    ("window.notifications", Message::Simple("Notifications")),
    ("window.theme_editor", Message::Simple("Theme Editor")),
    // One line per window type (`B-389` item 4, toolset model §8 Stage 0): what it is FOR,
    // for a person and an agent alike. Every registered type has one (`window_registry` test).
    ("window_about.entity_tree", Message::Simple("Browse every entity in a peer's tree, read it and inspect it")),
    ("window_about.apps", Message::Simple("Install and run apps and games in this browser")),
    ("window_about.knowledge_base", Message::Simple("Read and write articles kept in a peer's tree")),
    ("window_about.programs", Message::Simple("Run the native programs that come with the app")),
    ("window_about.key_manager", Message::Simple("See your peers' public identities and roles")),
    ("window_about.peer_connections", Message::Simple("The peers you have met: connect, meet and answer requests")),
    ("window_about.files", Message::Simple("Your own files: what you kept, saved and shared")),
    ("window_about.file_transfer", Message::Simple("Get files from another device you are connected to")),
    ("window_about.sharing", Message::Simple("Who can see what you share, and how to take it back")),
    ("window_about.execute_console", Message::Simple("Call one operation on a peer by hand")),
    ("window_about.query_console", Message::Simple("Find and count entities by type, path or link")),
    ("window_about.registry_browser", Message::Simple("The registries this app uses, what they carry, and what was checked")),
    ("window_about.settings", Message::Simple("Your preferences: language, theme, what opens at start, and more")),
    ("window_about.keybinds", Message::Simple("Every keyboard shortcut the app uses")),
    ("window_about.event_log", Message::Simple("What happened in this app, newest first")),
    ("window_about.feed", Message::Simple("Follow people and read what they post")),
    ("window_about.peers", Message::Simple("Create, list and delete the peers this browser hosts")),
    ("window_about.shell", Message::Simple("Type commands to work with peers and their trees")),
    ("window_about.chat", Message::Simple("Talk with other people, one conversation at a time")),
    ("window_about.chain_trace", Message::Simple("Follow one chain of operations, step by step")),
    ("window_about.path_tap", Message::Simple("Watch operations as they are dispatched, live")),
    ("window_about.wire_recorder", Message::Simple("Watch the messages a peer sends and receives, live")),
    ("window_about.content_stream", Message::Simple("Watch handler bindings as they fire, live")),
    ("window_about.site_browser", Message::Simple("Read content sites, your own and other people's")),
    ("window_about.storage", Message::Simple("How much each peer stores, and where the space goes")),
    ("window_about.site_creator", Message::Simple("Write and edit your own sites")),
    ("window_about.system_overview", Message::Simple("Every peer you have and how to manage each, and a check of the one you are using")),
    ("window_about.system_monitor", Message::Simple("This tab's own load, live")),
    ("window_about.access_log", Message::Simple("Which peer asked for what, and whether it was allowed")),
    ("window_about.theme_editor", Message::Simple("Make and edit your own themes")),
    ("window_about.terminal", Message::Simple("A command line on a computer that runs a native peer")),
    ("window_about.repositories", Message::Simple("Browse a peer's repositories, their versions and files")),
    ("window_about.builds", Message::Simple("What a native peer built and ran, failed runs included")),
    // -- backend authorization profiles (GrantProfile::label / scope_summary
    //    return these keys; callers resolve them) --
    ("backend_auth.profile_file_transfer", Message::Simple("File transfer (pull only)")),
    ("backend_auth.profile_file_transfer_rw", Message::Simple("File transfer (two-way)")),
    ("backend_auth.profile_trusted", Message::Simple("Trusted (full access)")),
    (
        "backend_auth.scope_file_transfer",
        Message::Simple("Can list and read files in the shared folder."),
    ),
    (
        "backend_auth.scope_file_transfer_rw",
        Message::Simple("Can list, read, write, and delete files in the shared folder."),
    ),
    (
        "backend_auth.scope_trusted",
        Message::Simple("Full access — every handler, path, and operation on this backend."),
    ),
    // -- embedded-app launcher (one window over every app-set) --
    ("apps.empty", Message::Simple("No apps available yet.")),
    // An app a person picked whose bytes are still arriving (`B-238`).
    ("apps.opening", Message::Simple("Opening {app}…")),
    // The reason in `apphost.cannot_run` when a picked app's bytes never came (`B-238`).
    ("apps.fetch_gave_up", Message::Simple("its publisher did not send it — go back and pick it again to try once more")),
    // -- browsing SOMEBODY ELSE'S catalog (`B-79`) --
    //
    // ⭐ Translators: this window has two modes and the difference is the whole
    // point. `window.apps` heads **the person's own list**; `apps.browsing`
    // heads a publisher's catalog they went to look at, and **nothing has been
    // installed or taken** by being here. `{publisher}` is a host name or a
    // short fingerprint — never the publisher's own name for itself, which is
    // a claim (R15).
    ("apps.browsing", Message::Simple("Apps published by {publisher}")),
    ("apps.no_road", Message::Simple(
        "There is no way to reach {peer} from here: it is not connected, and no domain this app knows publishes it.")),
    ("apps.browse_empty", Message::Simple(
        "Nothing from this publisher is here yet \u{2014} they may publish no apps, or their \
         origin may not have answered.")),
    // -- where a card came from (`B-77`(1)) --
    //
    // ⭐ Four lines for four different facts, and **not one of them is what the
    // publisher calls itself.** `apps.pub_from`'s `{host}` is the host WE
    // fetched from — a fact about our own request. `{fp}` is a short
    // fingerprint of the publisher's peer-id, which exists to tell two
    // publishers apart when the host alone names both; it is not an
    // abbreviation of a name and must not be translated or reformatted.
    ("apps.pub_mine", Message::Simple("published here")),
    ("apps.pub_from", Message::Simple("from {host}")),
    ("apps.pub_from_fp", Message::Simple("from {host} \u{b7} publisher {fp}")),
    ("apps.pub_fp", Message::Simple("publisher {fp}")),
    // Category filter chips. `apps.filter.<key>` mirrors the chip keys in
    // `apps::category` — a rename there is a key rename here.
    // ⭐ The Tag select's first option (`B-257` U3): *All* alone, at the
    // head of a select, does not say what it is all of.
    ("apps.filter.all", Message::Simple("All tags")),
    ("apps.filter.by_publisher", Message::Simple("Filter by publisher")),
    ("apps.filter.by_tag", Message::Simple("Filter by tag")),
    // One option of a filter select: what it shows, and how many apps.
    ("apps.filter.counted", Message::Simple("{label} ({count})")),
    ("apps.filter.all_publishers", Message::Simple("All publishers")),
    ("apps.filter.games", Message::Simple("Games")),
    ("apps.filter.music", Message::Simple("Music")),
    ("apps.filter.art", Message::Simple("Art")),
    ("apps.filter.tools", Message::Simple("Tools")),
    // ⭐ Translators: two chips added 2026-11-06. Both name a **kind of app**,
    // not a person or a file: `media` covers players and streaming (`iptv`,
    // `player`), and `developer` covers tools you build software with
    // (`code-editor`, `runner`, `iade`) — so where your language distinguishes
    // *"development"* from *"a developer"*, the first is meant.
    ("apps.filter.media", Message::Simple("Media")),
    ("apps.filter.developer", Message::Simple("Developer")),
    // "VM-Apps" is the genre's name, not a description of it, and it is one
    // label in every locale — `VM` is a technical initialism and the catalog
    // owner named the genre. Allowlisted in `i18n_untranslated_check.py`.
    ("apps.filter.vm_apps", Message::Simple("VM-Apps")),
    ("apps.filter.other", Message::Simple("Other")),
    // -- `B-146`: the search box, the maturity markers, the debug toggle --
    //
    // ⭐ Translators: `apps.maturity.*` is a short marker on an app's card —
    // **Labs** = experimental, unfinished but usable; **Debug** = a tool for
    // developers, hidden unless asked for. `apps.show_debug` is the toggle
    // that lists those debug apps; a count follows it.
    ("apps.search_placeholder", Message::Simple("Search apps")),
    ("apps.no_results", Message::Simple("No apps match.")),
    ("apps.maturity.labs", Message::Simple("Labs")),
    ("apps.maturity.debug", Message::Simple("Debug")),
    ("apps.show_debug", Message::Simple("Debug apps")),
    // -- digging into ONE app (`B-77`(2), `crate::domain::apps::detail`) --
    //
    // ⭐ Translators: these are the facts a person reads **after** choosing to
    // look closer — the card itself says only what the app is and who published
    // it. Three groups, three different questions: what this is · where it came
    // from · what it asked for.
    //
    // ⚠ Three values are deliberately NOT translated and must be passed
    // through: the §5.1 capability words (`eval` / `wasm` / `worker`), an
    // origin host, and the short hex of a release. They are a convention's
    // vocabulary and an identifier, not prose.
    ("apps.details", Message::Simple("Details")),
    ("apps.open", Message::Simple("Open this app")),
    ("apps.back_to_mine", Message::Simple("My apps")),
    // -- a card's state and words (`B-257` U4) --
    ("apps.mark_in_my_apps", Message::Simple("In My apps")),
    ("apps.mark_available", Message::Simple("Available")),
    // After the first words on a minimal card: how many more it carries.
    // -- the List (`B-257` U5): its columns, and the view select --
    ("apps.col_app", Message::Simple("App")),
    ("apps.col_tags", Message::Simple("Tags")),
    ("apps.col_state", Message::Simple("State")),
    ("apps.layout_icons", Message::Simple("Icons")),
    ("apps.layout_list", Message::Simple("List")),
    ("apps.layout_label", Message::Simple("View")),
    ("apps.d_what", Message::Simple("What this is")),
    ("apps.d_whence", Message::Simple("Where it came from")),
    ("apps.d_asked", Message::Simple("What it asked for")),
    ("apps.f_version", Message::Simple("Version")),
    ("apps.f_kind", Message::Simple("Kind")),
    ("apps.f_saves", Message::Simple("Saved state")),
    ("apps.f_publisher", Message::Simple("Publisher")),
    ("apps.f_origin", Message::Simple("Origin")),
    ("apps.f_route", Message::Simple("How it got here")),
    ("apps.f_release", Message::Simple("Release")),
    ("apps.f_attribution", Message::Simple("Signature")),
    ("apps.f_requires", Message::Simple("Code it may run")),
    ("apps.f_network", Message::Simple("Network")),
    // ⚠ *"not declared"* is about the SHAPE an app was published in, never
    // about a failure: the older catalog shape has no field for a version, a
    // release hash or a signature, and saying so is the point.
    ("apps.v_unknown", Message::Simple("not declared")),
    ("apps.v_kind_web", Message::Simple("web document")),
    ("apps.v_kind_peer", Message::Simple("entity peer — held here, not run here")),
    ("apps.v_saves_yes", Message::Simple("kept in your own tree")),
    ("apps.v_saves_no", Message::Simple("none")),
    ("apps.v_not_held", Message::Simple("not here yet")),
    ("apps.v_not_pinned", Message::Simple("not pinned — the older catalog shape")),
    ("apps.v_attributed", Message::Simple("checked against the publisher's own key")),
    ("apps.v_unattributed", Message::Simple("not checked — listed only")),
    ("apps.v_requires_plain", Message::Simple("nothing beyond ordinary scripts")),
    (
        "apps.v_requires_unknown",
        Message::Simple("it asks for something this version does not know, so it will not run"),
    ),
    ("apps.v_net_none", Message::Simple("none — this app cannot reach the network")),
    ("apps.v_net_any", Message::Simple("any address it likes")),
    // ⭐ **How a publisher got here** — four answers, and the difference
    // between the second and the third is the whole of `B-79`: a deployment
    // chose to carry them, or you looked up a name and we kept the address.
    ("apps.route_mine", Message::Simple("published from this profile")),
    ("apps.route_deployment", Message::Simple("carried by this site")),
    ("apps.route_person", Message::Simple("a name you looked up")),
    ("apps.route_added", Message::Simple("you added this")),
    ("apps.add_source", Message::Simple("Add to my apps")),
    // -- How apps work (`B-257` U7). ⚠ Each sentence is a claim the code keeps:
    // *Installed* = adopted and held (`apps::install`); *none* under Network is
    // the frame's policy (`apps::app_reach`); saves outlive an app (R8);
    // nothing is added unless the person opens or adds it (`B-79`, `apps::ran`).
    ("apps.help.open", Message::Simple("How apps work")),
    ("apps.help.title", Message::Simple("How apps work")),
    ("apps.help.whence_title", Message::Simple("Where apps come from")),
    ("apps.help.whence", Message::Simple("Every app comes from a publisher. My apps shows the publishers this site carries, the ones you added, and any app you have opened. Search the registry looks through the publishers in this site's registry; opening an app from there adds just that app to My apps. Nothing is added or installed unless you do it.")),
    ("apps.help.offline_title", Message::Simple("Offline and installing")),
    ("apps.help.offline", Message::Simple("Opening an app fetches what it needs as it runs, so an app usually needs a connection the first time. Install keeps the whole app on this device; an app marked Installed is ready to open with no connection. Very large apps are not offered for install by default and run from the network.")),
    ("apps.help.network_title", Message::Simple("Network access")),
    ("apps.help.network", Message::Simple("An app's details list what it may reach under Network: none, a list of addresses, or any address. An app that says none cannot reach the network, installed or not. An app that reaches the network still does so when installed.")),
    ("apps.help.saves_title", Message::Simple("Your saves")),
    ("apps.help.saves", Message::Simple("What an app saves is kept in your own space on this device, apart from the app. Uninstalling an app or removing it from My apps keeps your saves. You can back them up or move them from Saves.")),
    ("apps.help.publishing_title", Message::Simple("Publishing")),
    ("apps.help.publishing", Message::Simple("Apps are published and signed under their publisher's key, so this site can tell who each one came from. Two publishers may offer the same app; they are shown as two apps, each with its own saves.")),
    // -- install (`B-257` I4, Amendment 4): the presses, the states, the marks --
    ("apps.install", Message::Simple("Install")),
    ("apps.install_anyway", Message::Simple("Install anyway")),
    ("apps.install_finish", Message::Simple("Finish installing")),
    ("apps.uninstall", Message::Simple("Uninstall")),
    ("apps.install_state.not_installed", Message::Simple("Not installed. Opening it fetches what it needs as it runs.")),
    ("apps.install_state.network_app", Message::Simple("Too large to install here ({size}). It runs from the network.")),
    ("apps.install_state.downloading", Message::Simple("Downloading… {percent}%")),
    ("apps.install_state.incomplete", Message::Simple("Partly installed: {percent}% is on this device.")),
    ("apps.install_state.installed_offline", Message::Simple("Installed. It works offline.")),
    ("apps.install_state.installed_network", Message::Simple("Installed. It still uses the network for some things.")),
    ("apps.install_state.checking_sig", Message::Simple("Checking the publisher's signature…")),
    ("apps.install_state.unsigned", Message::Simple("Can't install: this version isn't signed by its publisher.")),
    ("apps.install_state.uninstall_keeps", Message::Simple("Uninstalling keeps your saves.")),
    ("apps.install_state.size", Message::Simple("About {size}.")),
    ("apps.install_state.bytes_of", Message::Simple("{done} of {total}")),
    ("apps.install_state.held_size", Message::Simple("{size} on this device.")),
    ("apps.unreachable", Message::Simple("Couldn't reach {hosts}. Apps from there aren't shown.")),
    ("apps.mark_installed", Message::Simple("Installed")),
    ("apps.mark_downloading", Message::Simple("Downloading {percent}%")),
    ("apps.mark_incomplete", Message::Simple("{percent}% installed")),
    ("apps.remove_from_list", Message::Simple("Remove from My apps")),
    ("apps.remove_from_list_hint", Message::Simple("You opened this app, so it was added to your list. Removing it keeps your saves, and you can still find it from its publisher.")),
    ("apps.link_to_app", Message::Simple("Link to this app")),
    ("apps.remove_source", Message::Simple("Remove from my apps")),
    ("apps.route_none", Message::Simple("no address — showing what is already here")),
    // -- where your apps come from (`B-77`(3)) --
    ("apps.sources_open", Message::Simple("Where these come from")),
    ("apps.sources_title", Message::Simple("Where your apps come from")),
    (
        "apps.sources_hint",
        Message::Simple("Your list holds what this site carries. A name you looked up is an address, not a list — browse it to see what they publish."),
    ),
    ("apps.sources_held", Message::Simple("Here: {n}")),
    ("apps.sources_ran", Message::Simple("In your list: {n} you opened")),
    ("apps.sources_mine", Message::Simple("This profile")),
    // ⚠ The browse note says what has NOT happened, and that is its job: the
    // thing a person cannot see is that nothing was taken.
    (
        "apps.browse_note",
        Message::Simple("You are looking at someone else's catalog. Nothing here has been added to your apps."),
    ),
    // -- Search the registry (`B-257` chunk 3) --
    ("apps.search_registry", Message::Simple("Search the registry")),
    ("apps.registry_title", Message::Simple("Apps from publishers in {registry}")),
    ("apps.registry_empty", Message::Simple("No publisher in this registry has been found with apps yet.")),
    (
        "apps.registry_note",
        Message::Simple("These come from the publishers in this registry. Opening an app adds that one app to My apps; nothing else is added."),
    ),
    ("apps.walk_read", Message::Simple("Names read: {read} of {names} \u{b7} publishers with apps: {publishers}")),
    ("apps.walk_unread", Message::Simple("Not yet read: {count}")),
    ("apps.walk_partial", Message::Simple("The registry's list was cut short, so it may hold more names.")),
    ("apps.walk_reading", Message::Simple("Reading the registry\u{2026}")),
    ("apps.walk_more", Message::Simple("Read more publishers")),
    ("apps.no_registry", Message::Simple("No registry is pinned, so there is nothing to search.")),
    // -- the Saves panel (back up / restore / hand to another peer) --
    ("saves.open", Message::Simple("Saves")),
    (
        "saves.empty",
        Message::Simple("No app has saved anything on this peer yet."),
    ),
    ("saves.col_size", Message::Simple("Size")),
    ("saves.backup", Message::Simple("Back up")),
    ("saves.restore", Message::Simple("Restore")),
    ("saves.send", Message::Simple("Send")),
    ("saves.backups", Message::Simple("Backups ({n})")),
    ("saves.no_backups", Message::Simple("No backups yet.")),
    (
        "saves.import_heading",
        Message::Simple("Bring a save from another peer"),
    ),
    ("saves.file_heading", Message::Simple("From a file on this device")),
    (
        "saves.file_hint",
        Message::Simple("A .entitysave file — one you downloaded here, or one someone gave you. Importing backs up the save it replaces."),
    ),
    ("saves.scan", Message::Simple("Find saves")),
    ("saves.import", Message::Simple("Import")),
    ("saves.backed_up", Message::Simple("Backed up {app}.")),
    (
        "saves.unchanged",
        Message::Simple("{app} has not changed since its last backup."),
    ),
    (
        "saves.restored",
        Message::Simple("Restored {app} from a backup."),
    ),
    ("saves.backup_dropped", Message::Simple("Backup deleted.")),
    (
        "saves.offered",
        Message::Simple("Offered {app} — that peer can import it now."),
    ),
    ("saves.scanned", Message::Simple("{n} save(s) offered.")),
    ("saves.imported", Message::Simple("Imported {app}.")),
    (
        "saves.imported_replacing",
        Message::Simple("Imported {app}. The save it replaced was backed up first."),
    ),
    (
        "saves.import_unattributed",
        Message::Simple("Not imported: this {app} save file is from an older version and does not say which publisher's app it belongs to, and more than one (or none) is on this device."),
    ),
    (
        "saves.err_no_save",
        Message::Simple("{app} has no save on this peer."),
    ),
    (
        "saves.err_unreadable",
        Message::Simple("{app}'s save is here but could not be read from this device's storage."),
    ),
    (
        "saves.import_kept_unreadable",
        Message::Simple("Not imported: the {app} save already here could not be read, so it could not be backed up first. Nothing was changed."),
    ),
    (
        "saves.import_changed_meanwhile",
        Message::Simple("Not imported: the {app} save here changed during the import, so nothing was replaced. Import again to replace it."),
    ),
    (
        "saves.err_no_peer",
        Message::Simple("Connect to a peer first."),
    ),
    ("saves.err_offer", Message::Simple("Could not offer it: {why}")),
    // The Apps player's file verbs (`x-files`, crate::domain::apps::app_files). The button
    // reuses `filetransfer.send_file`: one English string, one key.
    ("apps.file.requested", Message::Simple("This app is asking for a file")),
    ("apps.file.sent", Message::Simple("Sent {name} to the app")),
    ("apps.file.placed", Message::Simple("Saved {name} in {place}")),
    ("apps.file.refused", Message::Simple("Did not save {name}: {why}")),
    ("apps.file.not_sent", Message::Simple("Did not send a file: {why}")),
    (
        "saves.err_scan",
        Message::Simple("Could not ask that peer: {why}"),
    ),
    // -- site directory rail --
    ("sitedir.sites_menu", Message::Simple("Sites \u{25be}")),
    ("sitedir.sites", Message::Simple("Sites")),
    ("sitedir.filter_mine", Message::Simple("My")),
    ("sitedir.filter_all", Message::Simple("All")),
    ("sitedir.filter_external", Message::Simple("External")),
    ("sitedir.empty_all", Message::Simple("No sites yet.")),
    ("sitedir.empty_mine", Message::Simple("No sites you own.")),
    ("sitedir.empty_external", Message::Simple("No external sites cached.")),
    ("sitedir.bookmark_add", Message::Simple("Bookmark this site")),
    ("sitedir.bookmark_remove", Message::Simple("Remove bookmark")),
    (
        "sitedir.keep_full",
        Message::Simple("Kept offline (full cache) — click to make manifest-pinned"),
    ),
    (
        "sitedir.keep_pinned",
        Message::Simple("Manifest-pinned — click to keep the full site offline"),
    ),
    // Row subline — provenance of a listed site (lowercase by design: it is a
    // compact metadata line, not a sentence).
    ("sitedir.sub_owned", Message::Simple("owned")),
    ("sitedir.sub_cached", Message::Simple("cached")),
    ("sitedir.sub_cached_from", Message::Simple("cached · {host}")),
    // **The verification state, which is NOT optional chrome.**
    // `guides/GUIDE-SERVING-MODE` §8 rules three states and forbids collapsing
    // them into two. `cached · {host}` alone was the first row's forbidden cell:
    // a *transport* fact ("which host served this") rendered as neutral chrome on
    // a page where **nothing has been verified**, which reads as "fine".
    //
    // These are the ruled strings, not invented ones — that guide is the declared
    // home for this wording, so a state we need but cannot express is an arch gap
    // to file rather than a string to make up here.
    //
    // `not_verified` is what the Site Browser's own fetch path earns today: the
    // two-hop hash check proves a body matches the pointer the same origin
    // served, which is real against corruption and proves nothing about
    // authorship. `verified_as_of` carries a **date, always** — bare "Verified"
    // is read as "this is current", the one claim a published root cannot
    // support, and the date is the only way a user can notice a stale site
    // against a withholding origin.
    ("sitedir.sub_not_verified", Message::Simple("not verified")),
    ("sitedir.sub_verified_as_of", Message::Simple("verified as of {date}")),
    ("sitedir.sub_verify_failed", Message::Simple("verification failed")),
    // -- registry browser --
    // The panel that answers "which registries am I pointed at, what do they
    // carry, and what was checked". Wording rules that are load-bearing:
    // `from_signed_root` says WHERE the names came from (not the host-served
    // `.list`, which commits to nothing); `truncated` must appear whenever a walk
    // was bounded, or a short list is indistinguishable from a small registry;
    // and `open_caveat` states plainly that opening does not make the pages
    // verified, because the Site Browser reads no signed root.
    ("registry.pinned", Message::Simple("Pinned registry")),
    ("registry.origin", Message::Simple("Origin")),
    ("registry.source", Message::Simple("Source")),
    ("registry.source_user", Message::Simple("pinned here")),
    ("registry.source_deployment", Message::Simple("seeded by this deployment")),
    ("registry.this_origin", Message::Simple("this origin")),
    ("registry.no_pin", Message::Simple(
        "No registry pinned. This deployment seeds none and none was typed, so name resolution \
         fails closed \u{2014} nothing is trusted by default.")),
    // The pin FORM. Until 2026-08-21 this window could only report a pin and
    // there was no way to set one anywhere in the GUI at all.
    ("registry.pin_pid_ph", Message::Simple("Registry peer id")),
    (
        "registry.pin_origin_ph",
        Message::Simple("Where it is published (leave empty for this site)"),
    ),
    ("registry.pin_btn", Message::Simple("Pin this registry")),
    // -- find a registry by its address (`B-412`) --
    //
    // Each refusal asks the person to do something different (retype, try later,
    // ask whoever runs the address), so they must stay different sentences.
    ("registry.lookup_label", Message::Simple("Registry address")),
    ("registry.lookup_ph", Message::Simple("e.g. entitychurchregistry.org")),
    ("registry.lookup_btn", Message::Simple("Look up")),
    ("registry.lookup_running", Message::Simple("Asking {addr}\u{2026}")),
    ("registry.lookup_found", Message::Simple(
        "{addr} names this registry. Its names are signed by the key below, and that is \
         what you pin: check the fingerprint if you have it from somewhere else.")),
    ("registry.lookup_key", Message::Simple("Key fingerprint")),
    ("registry.lookup_names", Message::Simple("{n} name(s), read from its signed root")),
    ("registry.lookup_names_partial", Message::Simple(
        "{n} name(s) read from its signed root so far; it holds more")),
    ("registry.lookup_by_peer_id", Message::Simple("Pin by peer id instead")),
    ("registry.lookup_not_address", Message::Simple(
        "That is not a web address. Type a domain, like entitychurchregistry.org.")),
    ("registry.lookup_unheard", Message::Simple(
        "{addr} did not answer. Check the address, or try again later.")),
    ("registry.lookup_no_document", Message::Simple(
        "{addr} answered, but it does not say which registry it uses. Pin by peer id if you have it.")),
    ("registry.lookup_unreadable", Message::Simple(
        "{addr} answered, but what it said about itself could not be read. Try again later.")),
    ("registry.lookup_names_none", Message::Simple(
        "{addr} does not name a registry. Pin by peer id if you have it.")),
    ("registry.lookup_root_failed", Message::Simple(
        "{addr} names a registry, but its signed names did not check out there, so it is not \
         offered for pinning: {why}")),
    ("registry.unpin_btn", Message::Simple("Unpin")),
    (
        "registry.pin_needs_peer_id",
        Message::Simple(
            "A registry is pinned by its peer id, not by its address \u{2014} pinning an address \
             would mean trusting whoever answers at it.",
        ),
    ),
    (
        "registry.pin_not_canonical",
        Message::Simple(
            "That peer id carries no public key, so nothing it publishes could be verified. \
             Registries are pinned by the modern peer-id form; the older form needs a key \
             supplied separately.",
        ),
    ),
    ("registry.sessions", Message::Simple("{n} publisher(s) pinned in this tab")),
    ("registry.names", Message::Simple("Names")),
    ("registry.browse", Message::Simple("Walk the signed root")),
    ("registry.names_idle", Message::Simple(
        "Not fetched yet \u{2014} this is not an empty registry.")),
    ("registry.walking", Message::Simple("Walking the signed root\u{2026}")),
    ("registry.names_none", Message::Simple(
        "The walk completed and this registry carries no names.")),
    ("registry.from_signed_root", Message::Simple(
        "{n} name(s), recovered from the registry's signed root ({nodes} node(s) fetched). The \
         host was trusted for nothing.")),
    ("registry.truncated", Message::Simple(
        "Partial list \u{2014} the walk hit its budget and stopped. There are more names than \
         these.")),
    ("registry.name_ph", Message::Simple("a name to resolve")),
    ("registry.resolve", Message::Simple("Resolve")),
    ("registry.resolve_a_name", Message::Simple("Resolve a name")),
    ("registry.resolving", Message::Simple("Resolving\u{2026}")),
    ("registry.checked", Message::Simple("Checked")),
    ("registry.association", Message::Simple("Association committed by the signed root")),
    ("registry.name_match", Message::Simple("Binding names the name asked for")),
    ("registry.revocation", Message::Simple("Revocation probed inside the signed tree")),
    ("registry.expires", Message::Simple("Believable until")),
    ("registry.no_origin", Message::Simple("no origin published")),
    ("registry.clamped", Message::Simple(
        "This resolver honors {honored} ms, not the {issued} ms the registry issued (local \
         ceiling).")),
    ("registry.needs_browser", Message::Simple(
        "This needs the browser \u{2014} the fetch is window.fetch, whose futures are !Send, so \
         the native build has no implementation rather than a silent empty result.")),
    ("registry.no_key", Message::Simple(
        "The pinned registry peer-id carries no public key, so it cannot be pinned (the SHA-256 \
         legacy form needs an out-of-band key).")),
    // -- what the resolved publisher carries (publication_probe) --
    //
    // A translator needs to know that these eight outcome lines are eight
    // DIFFERENT facts and must not converge: "they publish none" and "we could
    // not tell" are the pair that costs a reader most, and the five refusals
    // name three different parties (the origin, the publisher, this reader).
    // A line that reads as reassuring where the check established nothing is
    // the failure mode, exactly as in `doctor.rs`.
    //
    // `registry.open_in`'s `{viewer}` is a window's identity key ("Site
    // Browser", "Feed") and is NOT translated — window names are untranslated
    // throughout this product, including in the palette and the title bar, so a
    // translated button naming an untranslated window would be the odd one out.
    // It replaced the per-viewer `registry.open_site`, which could only ever
    // name one convention.
    ("registry.published", Message::Simple("Carries")),
    ("registry.published_idle", Message::Simple(
        "Not asked yet \u{2014} this is not a publisher who carries nothing.")),
    ("registry.probing", Message::Simple("Asking this publisher's signed root\u{2026}")),
    ("registry.pub_yes", Message::Simple("Published")),
    ("registry.pub_yes_n", Message::Simple("Published ({n})")),
    ("registry.pub_no", Message::Simple(
        "Not published \u{2014} their own signed root binds nothing here.")),
    ("registry.pub_partial", Message::Simple(
        "Could not finish looking ({nodes} node(s) fetched); there may be more.")),
    ("registry.pub_unreachable", Message::Simple("The origin did not answer.")),
    ("registry.pub_withheld", Message::Simple(
        "The origin withheld part of what its own signed root declares.")),
    ("registry.pub_unproven", Message::Simple(
        "This publisher's signed root did not verify.")),
    ("registry.pub_declined", Message::Simple(
        "This reader declined their signed root (its own anti-rollback floor).")),
    ("registry.pub_exhausted", Message::Simple(
        "The walk did not converge. Please report this.")),
    ("registry.published_no_origin", Message::Simple(
        "Resolved who, but not where \u{2014} there is no origin to ask.")),
    ("registry.published_no_key", Message::Simple(
        "That publisher's peer-id carries no public key, so their signed root cannot be \
         verified.")),
    ("registry.open_in", Message::Simple("Open in {viewer}")),
    // ⭐ **The Feed viewer's control, and it says *add* because it writes.**
    // Pressing it follows this publisher — a durable row in the reader's own
    // tree, carrying the name they just resolved, which is the only moment that
    // name exists. `registry.open_in` promises to show you a window and nothing
    // else, so it would be the button doing more than it says. Translators: this
    // is *add them to the list of publishers I read*, not *open a window*; the
    // window opening is the consequence, not the act.
    ("registry.add_to_feed", Message::Simple("Add to my feed")),
    // ⭐ **The Apps viewer's control, and it says *browse* because it does not
    // write.** Pressing it opens the Apps window **aimed at this publisher** —
    // their catalog, not the reader's own list — and nothing is taken. Taking
    // an app is a second act (an adoption record, §2.5) that does not exist
    // yet and will need its own caption for the reason `registry.add_to_feed`
    // has one. Translators: this is *look at the apps they publish*, and
    // explicitly NOT *install them*.
    ("registry.browse_apps", Message::Simple("Browse their apps")),
    ("registry.browse_repos", Message::Simple("Browse their repositories")),
    ("registry.browse_builds", Message::Simple("Browse their builds")),
    ("registry.open_caveat", Message::Simple(
        "This registers the origin the signed binding named. The pages themselves are not \
         verified \u{2014} the Site Browser reads no signed root, so that origin still chooses \
         which content each path points to.")),
    // -- content-site surface --
    ("contentsite.enter_peer", Message::Simple("Enter Peer")),
    ("contentsite.contents_menu", Message::Simple("Contents \u{25be}")),
    ("contentsite.share_link", Message::Simple("Share link \u{1f517}")),
    (
        "contentsite.share_link_hint",
        Message::Simple("Copy a link that re-opens this page in the live entity browser"),
    ),
    // Resolve states. The leading/trailing `_` are markdown emphasis — these
    // strings are rendered through the site's markdown pipeline, so keep them.
    ("contentsite.loading_page", Message::Simple("_Loading the live page…_")),
    (
        "contentsite.err_no_manifest",
        Message::Simple("No site manifest at '{site}' (peer: {peer})."),
    ),
    // The FOREIGN half of a missing manifest. The key above reads as "that
    // site does not exist", which is true for our own tree and false — and
    // badly misleading — for a site published by somebody else: measured
    // 2026-08-24, a shared link to a live site on another domain produced it.
    // Naming the origin we asked is the whole fix: it turns an apparently
    // deleted site into an obviously wrong lookup.
    // ⛔ The domain's OWN publisher, a site it does not publish (arch `-23-b` BR-23b-1, `B-475`): never "another
    // peer … its own domain". The reader is on that domain already.
    (
        "contentsite.err_home_peer_no_site",
        Message::Simple("{origin}'s publisher does not publish a site called '{site}'. Its sites are listed in the Site Browser."),
    ),
    (
        "contentsite.err_no_manifest_foreign",
        Message::Simple(
            "Nothing is published at '{site}' on {origin}. This site belongs to another \
             peer ({peer}) and is probably hosted on its own domain — open it there, or \
             find it in the Registry Browser.",
        ),
    ),
    // The same withdrawal, when the site is the one THIS DEPLOYMENT is built
    // around. The advice in `err_no_manifest_foreign` — go find the peer's own
    // domain — is absurd here: it is this domain, and the reader is on it. So
    // this says what is true and stops, rather than sending them somewhere.
    (
        "contentsite.err_home_site_withdrawn",
        Message::Simple(
            "This site's home page, '{site}', is no longer published at {origin}. The host \
             is up and answering; its publisher has removed the site. Nothing here can \
             restore it — the site's operator has to republish it.",
        ),
    ),
    // We asked an origin and heard nothing usable. Says only what we know.
    (
        "contentsite.err_origin_unreachable",
        Message::Simple(
            "Couldn't reach {origin} to load '{site}'. The site may be fine — we got no \
             answer, which tells us nothing about what's published there. Try again.",
        ),
    ),
    // The publisher was replaced and this reference still names the old one.
    // Reachable from a link, a `?site=` deep link, or a deployment document —
    // persisted navigation already resolves a retired peer at its decode point.
    (
        "contentsite.err_peer_retired",
        Message::Simple(
            "The publisher of '{site}' ({peer}) was replaced by {successor}. This link \
             names the old identity, which no longer publishes anything.",
        ),
    ),
    (
        "contentsite.err_page_not_found",
        Message::Simple("Page '{page}' not found in site '{site}'."),
    ),
    (
        "contentsite.err_unreachable",
        Message::Simple("Couldn't reach peer '{peer}' — no route is registered for it."),
    ),
    (
        "contentsite.offline_page_missing",
        Message::Simple("_This page isn't kept for offline viewing — reconnect to load it._"),
    ),
    (
        "contentsite.offline_source_unreachable",
        Message::Simple("_This site's source is unreachable. Showing its cached outline._"),
    ),
    // The cached-outline notice for a site the publisher WITHDREW. The line
    // above is false here in the way that matters: the source is up, answering,
    // and no longer carries the site — so "unreachable" sends the reader to
    // check their network, and "showing its cached outline" reads as a
    // temporary state when it is a permanent one. This is the second half of
    // AP33 (the first was the log line), and it is the half a user sees.
    (
        "contentsite.offline_source_withdrawn",
        Message::Simple(
            "_Its publisher has removed this site. What you're reading is the copy this \
             browser already had._",
        ),
    ),
    // A `format:html` document page whose body is empty. Its own state, not an
    // error and not the markdown empty-page path: the sandboxed frame would
    // otherwise render an empty rectangle indistinguishable from a document
    // that failed to display (D13 — we cannot see into an opaque origin).
    (
        "contentsite.document_empty",
        Message::Simple("This document is empty — the page carries no content."),
    ),
    // -- storage surface --
    (
        "storage.origin_disk",
        Message::Simple("Origin disk (IndexedDB + caches — whole origin)"),
    ),
    (
        "storage.backend_native",
        Message::Simple("System backend — native store"),
    ),
    ("storage.native_sqlite", Message::Simple("Native / SQLite")),
    ("storage.by_path", Message::Simple("By top-level path:")),
    (
        "storage.append_only_hint",
        Message::Simple(
            "Read-only. The content store is append-only — overwriting a path \
             leaves the old value behind; it isn't reclaimed until GC (GUIDE-GC).",
        ),
    ),
    (
        "storage.peer_not_created",
        Message::Simple("Peer not created — {reason}"),
    ),
    ("storage.refresh", Message::Simple("Refresh disk usage")),
    // -- Programs window (compute-program host) --
    ("window.programs", Message::Simple("Entity Native Apps")),
    (
        "programs.empty",
        Message::Simple("No programs available."),
    ),
    (
        "programs.subtitle",
        Message::Simple(
            "Transferable compute programs — authored once (workbench-go), \
             mounted from their descriptors, evaluated by this peer's compute engine.",
        ),
    ),
    ("programs.install", Message::Simple("Install")),
    ("programs.restart", Message::Simple("Restart")),
    ("programs.status_absent", Message::Simple("not installed")),
    ("programs.status_refused", Message::Simple("cannot mount")),
    (
        "programs.status_materializing",
        Message::Simple("installing {done}/{total}…"),
    ),
    ("programs.status_running", Message::Simple("running")),
    ("programs.status_faulted", Message::Simple("faulted")),
    (
        "programs.status_line",
        Message::Simple("{status} · tick {ticks} · {rate}/s"),
    ),
    (
        "programs.display_waiting",
        Message::Simple("waiting for the first frame"),
    ),
    // -- L5 app-host (the stripped ?app-host= boot) — failure surfaces the user
    //    sees INSIDE the sandboxed iframe. Never a blank/frozen frame (D13). The
    //    `{reason}` slot carries the diagnostic detail (which stage / which
    //    shape); the frame is what's translated.
    (
        "apphost.cannot_run",
        Message::Simple("{program} can't run here — {reason}"),
    ),
    (
        "apphost.stopped",
        Message::Simple("{program} stopped — {reason}"),
    ),
    ("storage.no_peers", Message::Simple("(no hosted peers)")),
    ("storage.used_quota", Message::Simple("Used / quota")),
    ("storage.persisted", Message::Simple("Persisted")),
    (
        "storage.persisted_yes",
        Message::Simple("yes (eviction-protected)"),
    ),
    (
        "storage.persisted_no",
        Message::Simple("no (best-effort / evictable)"),
    ),
    ("storage.persisted_unknown", Message::Simple("unknown")),
    // Technical acronyms (SQLite/OPFS/IDB) kept verbatim; prose translated.
    ("storage.on_disk_sqlite", Message::Simple("On-disk (SQLite)")),
    ("storage.content_blobs", Message::Simple("Content-store blobs")),
    ("storage.live_paths", Message::Simple("Live tree paths")),
    // ⛔ Worker arm (`B-193`, AP83): the only count there is the mirror's, so
    // it is labelled as that and not as the store's blobs or paths.
    ("storage.cached_paths", Message::Simple("Paths mirrored in this tab")),
    ("storage.live_bytes", Message::Simple("Live entity data")),
    ("storage.by_file_place", Message::Simple("Files, by File Manager place")),
    (
        "storage.backend_stopped",
        Message::Simple("(backend stopped — live counts unavailable)"),
    ),
    (
        "storage.orphaned_blobs",
        Message::Simple("Superseded / orphaned blobs (approx.)"),
    ),
    ("storage.save_state_paths", Message::Simple("Save-state paths")),
    (
        "storage.no_breakdown",
        Message::Simple("(per-prefix breakdown unavailable on the Worker/OPFS arm)"),
    ),
    // -- developer-tool prose --
    //
    // These windows had their hints and buttons localized in the dev-tools
    // pass; their empty states and attach errors were invisible to the gate
    // (blind spot #4 — they render as innerHTML). Extracting them brings the
    // windows to parity rather than leaving them half-translated.
    ("devtools.no_events", Message::Simple("(no events yet)")),
    ("state.loading", Message::Simple("Loading…")),
    // `B-153` M9: a held body whose read FAILED — an answer, never an endless
    // "Loading…". Reopening it is the retry (the failure is released once off screen).
    ("state.unreadable", Message::Simple("This could not be read from this device's storage. Open it again to try again.")),
    ("storage.unavailable_insecure", Message::Simple("Browsers report storage only to pages opened over https or from this device. This page was opened over plain http from another address, so it cannot see how much space it uses or whether its data is protected. Your data is stored normally.")),
    ("storage.unavailable_api", Message::Simple("This browser does not tell a page how much storage it uses.")),
    ("storage.unavailable_failed", Message::Simple("The browser did not answer when asked how much storage this page uses.")),
    ("entitytree.empty", Message::Simple("(empty tree)")),
    ("accesslog.direction_label", Message::Simple("Direction:")),
    ("peers.alias_placeholder", Message::Simple("alias (optional)")),
    (
        "filetransfer.no_peer_hint",
        Message::Simple(
            "No peer connected. Open {window} and pair a Tori-native backend \
             (scan its QR or connect its {scheme} address), then come back \
             here to transfer files.",
        ),
    ),
    // Peer runtime/storage chips (Peers, System Overview). `IndexedDB` and
    // `OPFS` are product names and stay as written everywhere; the descriptive
    // ones are words and get translated.
    (
        "peerdisplay.runtime_main_thread",
        Message::Simple("main thread"),
    ),
    ("peerdisplay.kind_primary", Message::Simple("primary")),
    ("peerdisplay.kind_local", Message::Simple("local")),
    ("peerdisplay.kind_remote", Message::Simple("remote")),
    ("peerdisplay.runtime_worker", Message::Simple("worker")),
    ("peerdisplay.runtime_native", Message::Simple("native")),
    ("peerdisplay.storage_in_memory", Message::Simple("in-memory")),
    ("peerdisplay.storage_indexeddb", Message::Simple("IndexedDB")),
    ("peerdisplay.storage_opfs", Message::Simple("OPFS")),
    (
        "peerdisplay.storage_native_store",
        Message::Simple("native store"),
    ),
    (
        "inspect.attach_failed",
        Message::Simple("Inspect routing failed to attach on this peer."),
    ),
    (
        "inspect.attach_failed_detail",
        Message::Simple(
            "No facts will arrive. Check tracing logs for the \
             install_inspect_sink error.",
        ),
    ),
    (
        "pathtap.empty",
        Message::Simple(
            "(no dispatch facts yet — trigger an exec, query, put, etc. on \
             this peer)",
        ),
    ),
    (
        // The header over the follow-by-id box, the follow list and the
        // gatherers — everything that CONFIGURES the feed rather than being it.
        "feed.manage",
        Message::Simple("Manage sources"),
    ),
    (
        "feed.hint",
        // ⭐ **Both routes, and the browse one first.** This said *"Follow a
        // publisher by peer id"*, which described the escape hatch as the way
        // in — on a surface where a visitor who has just arrived at a domain has
        // no peer id to paste. The second sentence is untouched and is the
        // valuable half.
        Message::Simple(
            "Read any publisher this deployment knows, or follow one by peer id. \
             Every post is checked against that publisher's own key, and one that \
             cannot be checked says so.",
        ),
    ),
    ("feed.known", Message::Simple("Publishers you can reach")),
    (
        "feed.no_known",
        // Never *"this deployment knows nobody"* — an empty origin registry is a
        // fact about this profile's routing, not a claim about the world.
        Message::Simple(
            "This profile has no route to any publisher yet. Follow one by peer id below.",
        ),
    ),
    ("feed.known.own", Message::Simple("you")),
    (
        // Translators: this filters the posts already on screen — it searches
        // nothing and asks nobody. Prefer a word that means *narrow what is
        // shown* over one that means *search*, which would promise a reach this
        // control does not have.
        "feed.filter_placeholder",
        Message::Simple("Filter these posts"),
    ),
    (
        // Shown in place of the posts when a filter matches none of them.
        // Translators: it must not read as *"this publisher has posted
        // nothing"* — the posts are there and the filter is hiding them, and
        // those two sentences send a person to opposite conclusions.
        "feed.filter_no_match",
        Message::Simple("No post here matches that. Clear the filter to see them all."),
    ),
    // S7's header row. Reused wording where the catalog already has it would be
    // wrong here — a column header is a noun naming a column, not the sentence
    // a button carries.
    ("feed.known.col.publisher", Message::Simple("Publisher")),
    ("feed.known.col.relation", Message::Simple("Relation")),
    ("feed.known.col.actions", Message::Simple("Actions")),
    ("feed.peer_placeholder", Message::Simple("peer id")),
    ("feed.follow", Message::Simple("Follow")),
    ("feed.unfollow", Message::Simple("Unfollow")),
    // The browse row's Open control. It used to be captioned with the peer id
    // itself — 45 characters of identifier as a button label, which could
    // neither be read nor selected to copy.
    ("feed.read", Message::Simple("Read")),
    // ⭐ The panel heading, replacing a peer id used as a section title.
    // Translators: these name *what this publisher is to the person reading*,
    // because this system has no display name for a publisher and may not
    // invent one. Keep them short — the full identifier is rendered immediately
    // below, and these sit above it as the orienting line.
    //
    // ⛔ **There is no third key here and that is the catalog's own rule
    // working.** The generic case reuses `feed.known.col.publisher`, because
    // "Publisher" already has a key and one English word gets one key — a
    // second is drift with a translator on the other end of it, which
    // `i18n-locale-check` caught the moment it was minted (Hungarian rendered
    // the two as `Kiadó` and `Közzétevő`). `feed.panel.you` is "You" rather than
    // "Your feed" for the same reason pointed the other way: `feed.compose.heading`
    // is already "Your feed", and the two would have sat on ONE screen naming
    // different things — what is in your tree, versus whose feed you are
    // reading over a road.
    ("feed.panel.you", Message::Simple("You")),
    // ⭐ **What following does, beside the button that does it.** Translators:
    // the load-bearing half is the SECOND clause. The first says where the
    // record goes; the second exists because every comparable product means
    // something stronger by this word — a notification, a subscription, a
    // background pull — and a person who assumes any of those has been misled
    // by a button we drew. Keep the limit explicit; do not soften it into
    // *"updates when you refresh"*, which reads as a promise about timing
    // rather than a statement about who is told (nobody).
    (
        "feed.follow.meaning",
        Message::Simple(
            "Following saves them to your own device, so this feed reads them each time you \
             refresh. Nobody is notified, and nothing is downloaded in the background.",
        ),
    ),
    ("feed.following", Message::Simple("Following")),
    (
        "feed.no_follows",
        Message::Simple("You are not following anyone yet."),
    ),
    // ⛔ **Two states, two sentences.** *Nobody has been chosen* and *there is
    // nobody to choose* are different facts, and the first sentence is wrong
    // advice in the second case: it says "above" on a screen where the list
    // above is empty and has just said to follow somebody below. Translators:
    // keep `nothing_to_read` free of any direction — the list immediately above
    // it already says what to do, and a second instruction can only disagree.
    (
        "feed.nothing_to_read",
        Message::Simple("Nothing to read yet."),
    ),
    (
        "feed.nobody_selected",
        Message::Simple("Choose a publisher above to read their feed."),
    ),
    (
        "feed.no_route",
        Message::Simple(
            "You are not connected to this publisher, and this deployment does \
             not know where they are hosted — so there is nowhere to ask.",
        ),
    ),
    ("feed.loading", Message::Simple("Reading this feed…")),
    // **Which of the two ways this feed arrived.** Not decoration: a live read
    // is as fresh as the author is and a published one is as fresh as their
    // last publish, so a reader asking whether they are seeing the newest post
    // cannot answer it without this line.
    (
        "feed.via.live",
        Message::Simple("Read live, directly from this publisher."),
    ),
    (
        "feed.via.published",
        Message::Simple("Read from this publisher's published site."),
    ),
    // ⛔ **The one place a gatherer's peer id may appear.** `FEED-R13` / §6.1
    // rule 3: attribution follows each entry's own signature, and a surface
    // naming the gatherer as the author is non-conformant. It says *"gathered
    // by"* and it says *"may be partial"*, because §6.1 rule 2 gives a mirror
    // no way to claim completeness — a reader deciding whether they have seen
    // everything needs both halves.
    (
        "feed.via.mirror",
        Message::Simple(
            "Read from {peer}, who gathered this publisher's posts. A gathered \
             view may be partial — each post below is still checked against its \
             own author's key.",
        ),
    ),
    // ⭐ How many posts are on screen. The surface rendered an unbroken scroll
    // with no number anywhere, so *"how much of this is there?"* had no answer —
    // and the control that reveals more of it needs something to sit beside.
    (
        "feed.post_count",
        Message::Plural(&[
            (PluralCategory::One, "{n} post"),
            (PluralCategory::Other, "{n} posts"),
        ]),
    ),
    // ⛔ **The honest hedge, and translators should keep it hedged.** One read
    // walks at most a fixed number of entries; when it comes back exactly full
    // we cannot tell a publisher who has that many from one who has more, so
    // this says *there may be* and never *there are*. Claiming either would be
    // a statement we did not check.
    (
        "feed.newest_only",
        Message::Simple(
            "This is the newest {n}. There may be older posts this read did not \
             reach.",
        ),
    ),
    // Where this deployment says the publisher is served. **A routing fact, not
    // a name** — translators: this is the host their bytes come from, never what
    // they are called.
    ("feed.hosted_at", Message::Simple("Hosted at {origin}")),
    // The petname box. `APP-CONVENTION-FEED` §2.4: *"local, chosen by the
    // reader, and never authoritative"* — it lives only in this profile's tree
    // and is shown to nobody else, which is what the placeholder should convey.
    (
        "feed.alias_placeholder",
        Message::Simple("your own name for them"),
    ),
    (
        "feed.no_posts",
        Message::Simple("This publisher has not posted anything."),
    ),
    // ⭐ **B-17 — the narrower claim, and the reason it is a separate key.**
    // `feed.no_posts` above is a statement about somebody's WORK ("they have
    // written nothing"), earned only when a leg actually enumerated. This one
    // is a statement about what we FOUND, which is all a source that cannot
    // enumerate lets us say. "here" is load-bearing: it scopes the sentence to
    // the legs that answered, which the detail line names.
    (
        "feed.no_feed",
        Message::Simple("This publisher does not publish a feed here."),
    ),
    (
        "feed.failed",
        Message::Simple("This feed could not be read."),
    ),
    ("feed.notice.followed", Message::Simple("Following.")),
    (
        "feed.notice.already",
        Message::Simple("You already follow this publisher."),
    ),
    (
        "feed.notice.thats_you",
        Message::Simple("That is your own peer id."),
    ),
    (
        "feed.notice.not_a_peer_id",
        Message::Simple("That is not a peer id."),
    ),
    // -- the third source leg: peers you read OTHERS through (§6's gatherers) --
    ("feed.gatherers", Message::Simple("Read through")),
    (
        "feed.gatherers_hint",
        Message::Simple(
            "Name a peer who republishes other people's posts, and this window \
             will try them when a publisher cannot be reached directly. Nothing \
             is read from them unless the publisher's own sources come up empty.",
        ),
    ),
    ("feed.gatherer_placeholder", Message::Simple("peer id of a gatherer")),
    ("feed.add_gatherer", Message::Simple("Add gatherer")),
    ("feed.remove_gatherer", Message::Simple("Remove")),
    (
        "feed.no_gatherers",
        Message::Simple("You are not reading through anyone."),
    ),
    (
        "feed.gatherer_no_route",
        Message::Simple(
            "this deployment does not know where they are hosted, so they cannot \
             be read yet",
        ),
    ),
    // Their own sentences where the sentence differs: *you already follow
    // them* and *you already read through them* are facts about two different
    // lists, and one shared string would name the wrong one.
    //
    // ⚠ **`ThatIsYou` deliberately REUSES `feed.notice.thats_you`**, and that is
    // the same rule pointed the other way: the sentence is identical in English,
    // so a second key would let thirty locales translate one sentence two ways —
    // the drift `i18n-locale-check` caught when a fresh `feed.refresh` rendered
    // "Refresh" differently from `btn.refresh` in four of them. **One English
    // sentence, one key**; two facts needing two sentences get two keys.
    ("feed.notice.gatherer_added", Message::Simple("Reading through them.")),
    (
        "feed.notice.gatherer_already",
        Message::Simple("You already read through this peer."),
    ),
    ("feed.attr.signed", Message::Simple("verified")),
    (
        "feed.attr.no_signature",
        Message::Simple("unsigned — nobody is named for this post"),
    ),
    (
        "feed.attr.cannot_check",
        Message::Simple("could not be checked — this peer id carries no key"),
    ),
    (
        "feed.attr.unreadable",
        Message::Simple("unsigned — the signature could not be read"),
    ),
    (
        "feed.attr.wrong_target",
        Message::Simple("unsigned — the signature covers a different post"),
    ),
    (
        "feed.attr.not_the_author",
        Message::Simple("unsigned — signed by someone other than the author"),
    ),
    (
        "feed.attr.bad_signature",
        Message::Simple("unsigned — the signature does not verify"),
    ),
    // ⛔ `FEED-R21` is a **MUST NOT**: a conformant application MUST NOT present
    // removal as deletion. §7.5 also says where this belongs — *"at the moment
    // of the action rather than in a help page"* — and supplies the wording,
    // which is taken here almost verbatim because it is the honest sentence and
    // because a paraphrase is where the promise creeps back in. Translators: the
    // second clause is the load-bearing one. There is no global takedown and no
    // protocol operation reaches into another peer's store, so any rendering
    // that reads as *erased*, *deleted* or *destroyed* is non-conformant, not
    // merely loose.
    (
        "feed.compose.removal_is_unpublication",
        Message::Simple(
            "Removed from your feed — people who already have it still have it.",
        ),
    ),
    ("feed.compose.heading", Message::Simple("Your feed")),
    ("feed.compose.post", Message::Simple("Post")),
    ("feed.compose.placeholder", Message::Simple("Write something")),
    ("feed.compose.remove", Message::Simple("Remove")),
    // Translators: a confirmation, and only that. It said *"Posted. Anyone
    // connected to you can read it."* — true, and a standing property of having
    // a feed at all rather than news about this post, so it was being restated
    // at the reader on every single press. Where a post reaches is said once, in
    // `feed.hint`. Keep this to the acknowledgement.
    ("feed.compose.posted", Message::Simple("Posted.")),
    ("feed.compose.empty", Message::Simple("Nothing to post.")),
    // Translators: this is not a failure the reader can retry or type their way
    // out of — the profile does not hold the signing key for this peer, so it
    // cannot author as them. Avoid wording that suggests trying again.
    (
        "feed.compose.not_our_peer",
        Message::Simple("You cannot post as this peer — this profile does not hold its key."),
    ),
    // Translators: NOT a refusal — the composer is right below this sentence and
    // works. The reader may post, the post is genuinely theirs and is signed,
    // and the one thing they need to know first is that it lives in this tab
    // only and goes when the tab closes. This browser tab is running on a
    // throwaway identity because another tab already has this profile open, or
    // because the browser is not storing anything; both causes are named because
    // we cannot tell which it is. Do NOT translate this as a key problem, a
    // permission problem, or anything that reads as "you cannot do this".
    (
        "feed.compose.session_identity",
        Message::Simple(
            "This tab is running on a temporary identity — another tab already has \
             this profile open, or this browser is not storing anything. You can \
             post, and it is yours and signed, but it lives in this tab only and \
             goes when you close it.",
        ),
    ),
    ("feed.compose.refused", Message::Simple("That post could not be written.")),
    ("feed.compose.no_posts", Message::Simple("You have not posted anything yet.")),
    (
        "contentstream.hint",
        Message::Simple(
            "Live binding events (entity writes/removes/snapshots) for this \
             peer (newest first; ring buffer).",
        ),
    ),
    (
        "contentstream.empty",
        Message::Simple(
            "(no binding events yet — trigger a put / remove / snapshot on \
             this peer)",
        ),
    ),
    (
        "wirerecorder.hint",
        Message::Simple(
            "Live wire frames for this peer (newest first; ring buffer). Only \
             populates when cross-peer traffic flows.",
        ),
    ),
    (
        "wirerecorder.empty",
        Message::Simple(
            "(no wire frames yet — connect to a remote peer or accept an \
             inbound dial to see traffic)",
        ),
    ),
    (
        "shell.scrollback_cleared",
        Message::Simple("(scrollback cleared)"),
    ),
    ("executeconsole.local", Message::Simple("Local ({peer})")),
    // -- chain trace surface --
    (
        "chaintrace.no_marker",
        Message::Simple(
            "(no continuation or chain-error marker bound for chain_id \
             {chain} on peer {peer})",
        ),
    ),
    (
        "chaintrace.body_redacted",
        Message::Simple("(body redacted per renderer policy)"),
    ),
    (
        "chaintrace.body_undecoded",
        Message::Simple("(body not yet decoded)"),
    ),
    ("chaintrace.chain_id", Message::Simple("Chain ID:")),
    ("chaintrace.continuations", Message::Simple("Continuations")),
    ("chaintrace.error_markers", Message::Simple("Chain-error markers")),
    (
        "chaintrace.enter_hint",
        Message::Simple("(enter a chain_id and press Trace)"),
    ),
    // -- window switcher / desktop chrome --
    ("windows.none_open", Message::Simple("No windows open")),
    // ⚠ The OTHER blank surface, and it must not borrow the string above —
    // "No windows open" is false when they are open and minimized, which is
    // exactly the lie B-36 said a one-line fix would ship.
    ("windows.all_minimized", Message::Simple("Nothing on screen")),
    (
        "windows.all_minimized_body",
        Message::Simple(
            "Your windows are still open — pick one from the taskbar to bring it back.",
        ),
    ),
    // -- key manager / peer connections header / site nav overflow --
    (
        "keymanager.subtitle",
        Message::Simple("Hosted-peer public identities (Ed25519)"),
    ),
    // The desktop adopting its OWN backend as a rendezvous. It is a real
    // connector row (listed, selectable, removable), so it gets a real label —
    // and the message names the reload, because the row takes effect for
    // *reaching* people only on the next load [AP22].
    ("connector.this_desktop", Message::Simple("This desktop")),
    // The node a browser was handed by the page it loaded — the app server's
    // `?webrtc_node_peer=…` redirect. A real row for the same reason the one
    // above is: it is listed, selectable and removable, and until 2026-09-16 it
    // was none of those. Named for what the user did ("I typed that machine's
    // address"), not for a peer-id they have never seen.
    ("connector.served_this_page", Message::Simple("The device serving this page")),
    (
        "connector.adopted_backend",
        Message::Simple(
            "Using this desktop as the meeting point ({addr}). Reload once so other devices \
             can connect back to this one.",
        ),
    ),
    (
        "peerconn.qr_failed",
        Message::Simple("Failed to generate QR code"),
    ),
    // The outcome of a manual Connect press. All three states are reported —
    // a success that named nobody was as opaque as the silent failure it sat
    // beside (D13). `{reason}` carries the connect future's own message.
    (
        "peerconn.connect_dialing",
        Message::Simple("Connecting to {addr}…"),
    ),
    (
        "peerconn.connect_failed",
        Message::Simple("Couldn't connect to {addr} — {reason}"),
    ),
    ("peerconn.connect_ok", Message::Simple("Connected to {peer}")),
    // B-234 hand notes (11-30 (f)): Reconnect reached someone else; Find peers
    // here says when it is over and that nothing needs pressing again; the
    // meet table says finding is not connecting; the desktop row says it has
    // no WebRTC.
    ("peerconn.connect_someone_else", Message::Simple("Reached {addr}, but a different peer answered there: {answered}. {expected} isn't at that address any more. Forget it if it's gone for good.")),
    ("peerconn.find_ended", Message::Simple("The search has ended.")),
    ("peerconn.find_ready", Message::Simple("{addr} is your meeting point, and it's kept across reloads. Press Find peers here again only to look for someone new.")),
    ("peerconn.meet_found_col", Message::Simple("Found")),
    ("peerconn.meet_found_hint", Message::Simple("Everyone found here is tried for two minutes, and only while they are looking too. Save to my list keeps them; Reconnect on their row tries again.")),
    // A row while `reach_window` is open (12-18): the rule a person must know,
    // that the other side has to be trying in the same two minutes.
    ("peerconn.trying", Message::Simple("Trying for two minutes. They have to be trying too: on their device, press Reconnect on this device's row.")),
    // What the last try saw, under a row that is not connected (12-18). {ours}
    // is ICE's own words (host, srflx, relay) — the line a person reads out when
    // asking for help.
    ("peerconn.last_try_answered", Message::Simple("Last try: they answered, {theirs} of their addresses arrived, this device offered {ours}.")),
    ("peerconn.last_try_unanswered", Message::Simple("Last try: they didn't answer at the rendezvous node; this device offered {ours}.")),
    ("peerconn.last_try_unknown", Message::Simple("Last try: stopped before reaching them; this device offered {ours}.")),
    // 12-19 (b): the Connections screen — S10 row panels, Forget said, what a node serves.
    ("peerconn.last_try_connected", Message::Simple("Last try: connected; this device offered {ours}.")),
    ("peerconn.forget_open", Message::Simple("Forget…")),
    ("peerconn.forget_title", Message::Simple("Forget {name}?")),
    ("peerconn.forget_does", Message::Simple("This device stops reconnecting to them, stops waiting for them at the rendezvous node, and drops the address it kept for them. Their row leaves this list.")),
    ("peerconn.forget_keeps_name", Message::Simple("The name you gave them stays: if they connect again, they show up under it.")),
    ("peerconn.forget_keeps_shares", Message::Simple("Anything you shared with them stays shared. To take it back, open the folder in Files.")),
    ("peerconn.forget_connected", Message::Simple("They are connected now. Forget doesn't end that connection, and their row stays until it closes.")),
    ("peerconn.forget_confirm", Message::Simple("Forget them")),
    ("peerconn.node_serves", Message::Simple("Serves")),
    ("peerconn.serves_rendezvous", Message::Simple("Rendezvous: helps peers find each other")),
    ("peerconn.serves_reflector_node", Message::Simple("Reflector (STUN) {uri}, the node's own")),
    ("peerconn.serves_reflector_typed", Message::Simple("Reflector (STUN) {uri}, added by you")),
    ("peerconn.serves_no_reflector", Message::Simple("No reflector: devices offer only local names, which may not connect even on one Wi-Fi")),
    ("peerconn.serves_relay", Message::Simple("Relay (TURN) {uri}, added by you")),
    ("peerconn.serves_no_relay", Message::Simple("No relay")),
    ("peerconn.node_edit_title", Message::Simple("Edit {node}")),
    ("peerconn.node_edit_ice_help", Message::Simple(
        "The node's own ({own}) is always used, even if you delete it here. Add others after it, separated by spaces.")),
    ("peerconn.node_edit_ice_help_none", Message::Simple(
        "The node offers none. Add one, like stun:stun.example.org:3478, or several separated by spaces.")),
    ("peerconn.by_address_only", Message::Simple("Reached at its address only: the desktop app doesn't use WebRTC.")),
    // My Peers (`B-422`): every peer, what it is, what you may do there.
    ("mypeers.list_title", Message::Simple("Your peers")),
    ("mypeers.empty", Message::Simple("No other peers yet. Connect one in Connections.")),
    ("mypeers.kind_computer", Message::Simple("Computer")),
    ("mypeers.kind_browser", Message::Simple("Browser")),
    ("mypeers.kind_not_known", Message::Simple("Not asked yet")),
    ("mypeers.this_desktop", Message::Simple("This desktop")),
    ("mypeers.showing", Message::Simple("Shown below")),
    ("mypeers.show", Message::Simple("Show")),
    ("mypeers.computer_stays", Message::Simple("Keeps running when browsers close.")),
    ("mypeers.computer_offers", Message::Simple("Keeps running when browsers close. Offers: {offers}.")),
    ("mypeers.serves_disk", Message::Simple("folders on its disk")),
    ("mypeers.serves_terminal", Message::Simple("a terminal")),
    ("mypeers.serves_programs", Message::Simple("running programs")),
    ("mypeers.serves_builds", Message::Simple("builds")),
    ("mypeers.serves_meeting_point", Message::Simple("a meeting point")),
    ("mypeers.serves_keeps_folders", Message::Simple("keeps shared folders")),
    ("mypeers.browser_comes_and_goes", Message::Simple("A browser: it comes and goes with its tab.")),
    ("mypeers.not_asked", Message::Simple("Not asked what it is yet: it is asked when it connects.")),
    ("mypeers.access_manage", Message::Simple("You manage it: its settings and what it runs.")),
    ("mypeers.access_shares_only", Message::Simple("Connected. You see only what it shares with you.")),
    ("mypeers.access_none", Message::Simple("Not connected now.")),
    ("mypeers.note_browser", Message::Simple("A browser: it comes and goes with its tab. There is nothing to manage on it from here yet.")),
    ("mypeers.note_not_managed", Message::Simple("This computer has not given you access to manage it. You see only what it shares with you.")),
    ("mypeers.note_not_known", Message::Simple("What this peer is is not known yet: it is asked when it connects, and it has not answered.")),
    // My Peers' map (`DESIGN-2026-12-21-b`): *You*, the hint under it, and *Seen before*.
    ("mypeers.this_browser", Message::Simple("This browser")),
    ("mypeers.this_window", Message::Simple("This window")),
    ("mypeers.self_named", Message::Simple("Called {name}. Peers that can read its name see it beside its key, {id}.")),
    ("peername.from_registry", Message::Simple("Name from the registry at {registry}.")),
    ("peername.own_claim", Message::Simple("The name this peer gives itself. Any peer can choose any name.")),
    ("mypeers.self_unnamed", Message::Simple("Not named. Other peers see only its key, {id}.")),
    ("mypeers.self_name_title", Message::Simple("Name this peer")),
    ("mypeers.self_name_ask", Message::Simple("What is this peer called? Peers that can read its name see it beside its key ({id}), and can still call it something else.")),
    ("mypeers.you_are_here", Message::Simple("You are here")),
    ("mypeers.you_manage", Message::Simple("You manage it")),
    ("sharing.full_access_on", Message::Simple("{peer} — on {computer}")),
    ("peerconn.peers_are_in_my_peers", Message::Simple("Your peers, and what you can do with each, are in Peer Network.")),
    ("peerconn.open_my_peers", Message::Simple("Open Peer Network")),
    ("mypeers.map_hint", Message::Simple("Click a peer to see it here. Square: a computer. Round: a browser. Green dot: connected now. ⚙: you manage it.")),
    ("mypeers.seen_before", Message::Simple("Seen before ({count})")),
    ("mypeers.seen_before_hint", Message::Simple("Peers this app has met that are not connected now, that you have not named, and that you do not manage.")),
    // Connections' class mark on a row (`B-422`); the line under it is My Peers' (`mypeers.*`).
    ("peerconn.class_native", Message::Simple("Native access")),
    ("peerconn.class_browser", Message::Simple("Browser peer")),
    ("peerconn.full_access", Message::Simple("Give full access")),
    ("peerconn.full_access_hint", Message::Simple("Everything this window can do on the native peer: its terminal, its builds when it runs them, repositories, files, its settings, and letting others in. It takes effect at once, and Take back ends it at once. For your own devices.")),
    ("peerconn.full_access_hint_no_terminal", Message::Simple("Everything this window can do on the native peer: its builds when it runs them, repositories, files, its settings, and letting others in. Its terminal is off, so no one gets a terminal; turn it on in Peer Network, under Terminal. It takes effect at once, and Take back ends it at once. For your own devices.")),
    ("peerconn.full_access_giving", Message::Simple("Giving {peer} full access…")),
    ("peerconn.full_access_given", Message::Simple("{peer} has full access. It is told at once and nothing needs to reconnect.")),
    ("peerconn.full_access_failed", Message::Simple("Could not change {peer}'s access: {why}")),
    ("peerconn.full_access_held", Message::Simple("Full access")),
    ("peerconn.full_access_take", Message::Simple("Take back")),
    ("peerconn.full_access_card_hint", Message::Simple("These peers can do everything this window can on the native peer, as the native peer itself reports. Take back ends it at once.")),
    ("peerconn.full_access_take_hint", Message::Simple("End this peer's full access now. Anything it was given by full access stops working at once, even mid-session.")),
    ("peerconn.full_access_taking", Message::Simple("Taking full access back from {peer}…")),
    ("peerconn.full_access_taken", Message::Simple("{peer} no longer has full access. What it held stopped working at once.")),
    ("peerconn.requests", Message::Simple("Requests")),
    ("peerconn.requests_hint", Message::Simple("Someone connected to your desktop. They see nothing until you share with them. Share only with someone you know; if you don't know them, Ignore.")),
    ("peerconn.request_checking", Message::Simple("A peer connected · checking who it is…")),
    ("peerconn.sees_nothing", Message::Simple("Connected · sees nothing yet")),
    ("peerconn.share", Message::Simple("Share…")),
    ("peerconn.ignore", Message::Simple("Ignore")),
    ("peerconn.name", Message::Simple("Name…")),
    ("peerconn.peer_short", Message::Simple("Peer · {id}")),
    ("peerconn.desktop_app", Message::Simple("Desktop app")),
    ("peerconn.this_tab", Message::Simple("This tab ({kind}). Its id, for the other side to check:")),
    ("peerconn.known_peers", Message::Simple("Known peers")),
    ("peerconn.sees_nothing_yet", Message::Simple("Sees nothing yet")),
    ("peerconn.earlier", Message::Simple("Connected to this desktop before ({count})")),
    ("peerconn.earlier_hint", Message::Simple("These connected to this desktop and aren't connected now. Nobody answered them, so they see nothing. Name or share with one you know; Ignore the rest.")),
    ("peerconn.not_connected", Message::Simple("Not connected · sees nothing")),
    ("peerconn.this_desktop", Message::Simple("This desktop. Devices that connect here see this id; it's the one they compare:")),
    ("peerconn.this_window", Message::Simple("This window is a peer of its own, which talks only to this desktop:")),
    ("peerconn.not_named", Message::Simple("Not named yet")),
    ("peerconn.name_title", Message::Simple("Who is this?")),
    ("peerconn.name_before_share", Message::Simple("Name this peer before you share anything with it, and share only with someone you know. To check it's them, ask them for the id under This device in their Connections window. It should match {id}.")),
    ("peerconn.name_ask", Message::Simple("What do you call this peer ({id})? The name is kept on this device only.")),
    ("peerconn.name_needed", Message::Simple("Give them a name first. Naming them is how you confirm who you're sharing with.")),
    ("peerconn.name_placeholder", Message::Simple("e.g. Ana's laptop")),
    ("peerconn.name_and_share", Message::Simple("Name and continue")),
    ("peerconn.name_save", Message::Simple("Save name")),
    ("peerconn.share_title", Message::Simple("Share with {name}")),
    ("peerconn.share_next", Message::Simple("{name} is in your list. In Files, open a folder and press Share to share it with {name}. They see only what you share.")),
    ("peerconn.open_files", Message::Simple("Open Files")),
    ("peerconn.setup", Message::Simple("Setup — how other devices reach this one")),
    ("btn.done", Message::Simple("Done")),
    // Find peers here — connect, use the same address as the rendezvous node,
    // and start a lobby meet, in one press. The hint says the lobby is public
    // to anyone at that node, because that is the one thing the press does
    // that the user cannot see.
    ("peerconn.find_peers", Message::Simple("Find peers here")),
    (
        "peerconn.find_hint",
        Message::Simple(
            "Find peers here uses that device to introduce you to anyone else who \
             presses it with the same address. They will see this device.",
        ),
    ),
    (
        "peerconn.find_switching",
        Message::Simple("{addr} answered. Getting ready to look for peers…"),
    ),
    (
        "peerconn.find_meeting",
        Message::Simple(
            "Looking for peers at {addr}. Anyone who presses Find peers here with the \
             same address shows up under Meet at a name.",
        ),
    ),
    (
        "peerconn.find_failed",
        Message::Simple("Couldn't find peers at {addr} — {reason}"),
    ),
    (
        "peerconn.find_not_in_use",
        Message::Simple("{addr} answered, but it did not become the rendezvous node in use"),
    ),
    // The connector registry — the nodes this peer may rendezvous through. The
    // same operations the `connector` shell verb exposes.
    //
    // **"Connector" survives in the code and nowhere on the screen.** It named
    // neither end of what it describes and was reported as meaning nothing;
    // "rendezvous node" is the same word System Overview already uses for the
    // switch on the other side of the same relationship (a desktop *offers*
    // rendezvous, a browser *picks* one). The module, the shell verb, the tree
    // path and the entity type keep the old name — renaming those is a data
    // migration for no gain — which is why these keys still read `connector`.
    ("peerconn.connectors", Message::Simple("Rendezvous nodes")),
    // Stated at the point of choosing, deliberately: a connector learns who is
    // looking for whom and nothing else — it introduces, then gets out of the
    // way. That property is what makes running a community node safe to offer,
    // and REVIEW-CONNECTIVITY-LAYER-COHERENCE §5.5 asks for it to be said
    // wherever the UI asks a user to pick one.
    (
        "peerconn.connectors_hint",
        Message::Simple(
            "Nodes that introduce peers to each other. Rendezvous only — never in the data path.",
        ),
    ),
    (
        "peerconn.connector_none",
        Message::Simple("No rendezvous nodes yet — add one below."),
    ),
    // The row for a node this session is using but never stored: it arrived in
    // the link the app was opened from, or was baked into this build. Saying
    // where it came from is the whole reason the row exists — a node with no
    // label sitting under "in use" raises exactly the question this answers.
    (
        "peerconn.connector_from_link",
        Message::Simple("from the link you opened"),
    ),
    // `B-411`: Delete removes the row, and a running session stays on the node
    // it armed until a reload. Said, so the Delete does not look like it failed.
    (
        "peerconn.connector_deleted_in_use",
        Message::Simple("Deleted from your list. Still in use until you reload."),
    ),
    // Adding is a round trip now: the node's peer-id is whatever answers at the
    // address. A press that goes quiet for the length of a dial reads as a dead
    // button, so both ends of that wait are said out loud.
    (
        "peerconn.connector_asking",
        Message::Simple("Asking {addr} who it is…"),
    ),
    (
        "peerconn.connector_added",
        Message::Simple("Added {addr}."),
    ),
    (
        "peerconn.node_addr_help",
        Message::Simple(
            "The only thing you need. Its peer ID is learned by dialing it — \
             nothing to copy from the other machine.",
        ),
    ),
    (
        "peerconn.node_advanced",
        Message::Simple("Advanced — pin a peer ID, reflectors, relay"),
    ),
    (
        "peerconn.expect_help",
        Message::Simple(
            "Optional. Leave empty to use whoever answers at that address. \
             Fill it in to pin one node: adding is refused if a different peer answers.",
        ),
    ),
    (
        "peerconn.connector_reload_pending",
        Message::Simple(
            "Your rendezvous node takes effect on reload — this session is still using the previous one.",
        ),
    ),
    (
        "peerconn.ice_help",
        Message::Simple(
            "Optional. Needed to connect across different networks; leave empty for same-network only.",
        ),
    ),
    (
        "peerconn.relay_help",
        Message::Simple(
            "Optional. Needed only when neither device can be reached directly — \
             the app tells you when that happens. Forwards your traffic, so it is \
             usually rented or self-hosted.",
        ),
    ),
    (
        "peerconn.relay_secret_help",
        Message::Simple(
            "Stored with your settings on this device, unencrypted. Both the \
             username and the credential are required.",
        ),
    ),
    ("peerconn.connector_add", Message::Simple("Add rendezvous node")),
    ("peerconn.connector_use", Message::Simple("Use")),
    ("peerconn.connector_in_use", Message::Simple("In use")),
    ("peerconn.connector_check", Message::Simple("Check")),
    (
        "peerconn.connector_serves",
        Message::Simple("{node} serves {endpoint} · lobby {lobby}"),
    ),
    // Meet at a name — the lobby/tag/secret rendezvous modes
    // (`crate::adapters::connectivity::rendezvous`), the localized surface over the `meet` shell verb.
    ("peerconn.meet", Message::Simple("Meet at a name")),
    // Both halves matter and neither is decoration: what rendezvous *is*
    // (introduction, never the data path, never authorization), and what a name
    // is worth — a tag is public by design, and a memorable "secret" is a tag in
    // disguise (EXTENSION-SIGNALING §2.2).
    (
        "peerconn.meet_hint",
        Message::Simple(
            "Find a device by name instead of by its id. Meeting only introduces you — it \
             grants nothing on its own.",
        ),
    ),
    (
        "peerconn.meet_needs_connector",
        Message::Simple("Choose a rendezvous node first — a meet happens at one."),
    ),
    // The meet runs, and the peers it finds are real — but they will not be able
    // to reach back, because this peer has no §6.5 establisher. Worth saying at
    // the moment of meeting: the alternative is a stranger holding an id that
    // silently never connects.
    //
    // THREE strings, not one. This was a single sentence for three situations
    // and it named the least common of them, so the case that actually reaches
    // people — a fresh profile with no rendezvous node at boot — was told to
    // switch to the peer it was already on. See `MeetReach`, which is where the
    // outcomes are decided and gated.
    //
    // This one is now ONLY the second-local-peer case: the establisher is
    // primary-only, and this window acts as the peer you selected, so switching
    // really is the fix here.
    (
        "peerconn.meet_no_establisher",
        Message::Simple(
            "Heads up: this peer can't be connected back to — peers you meet will \
             find you but won't reach you. Switch this window to your main peer to \
             be reachable.",
        ),
    ),
    // The engine itself has no `RTCPeerConnection`. The Linux Tauri WebView
    // (WebKitGTK) ships without the bindings compiled in — measured on Debian
    // 2.50.6 and Fedora 43 2.50.5 — so a desktop window is a rendezvous NODE and
    // a websocket peer, never a WebRTC peer. Says what still works rather than
    // only what does not: the desktop's value here is being the node the
    // browsers meet through.
    (
        "peerconn.meet_no_webrtc_api",
        Message::Simple(
            "Heads up: this app window has no WebRTC support, so peers you meet              will find you but can't connect directly. Meet from a browser              instead — this desktop can still serve as the rendezvous node they              connect through.",
        ),
    ),
    // The primary, with a rendezvous node available now but not when this tab
    // loaded. The establisher is a CONSTRUCTOR argument (it must be captured
    // before the peer's shared clones), so a node chosen mid-session cannot be
    // installed into the running peer — one reload applies it. Says what to do
    // rather than what is wrong: this is the one outcome with a one-click fix.
    (
        "peerconn.meet_needs_reload",
        Message::Simple(
            "Heads up: reload this page to become reachable. You chose a rendezvous \
             node after this tab loaded, so this session can still find peers but \
             they can't connect back to you yet.",
        ),
    ),
    // The primary, and nothing is configured at all — a fresh profile, a private
    // window, a first visit. Nothing to reload into yet, so the advice is to add
    // a connector first. Naming both steps because doing only the first leaves
    // the user exactly where they started.
    (
        "peerconn.meet_no_node",
        Message::Simple(
            "Heads up: peers you meet will find you but won't reach you — no \
             rendezvous node is chosen. Type its address and press Find peers here.",
        ),
    ),
    ("peerconn.meet_mode", Message::Simple("Meet by")),
    ("peerconn.meet_mode_tag", Message::Simple("A name you both type")),
    // Still the LABEL for a `secret` meet started from the Shell — the picker no
    // longer offers the mode (it is `tag` with a different domain byte), but a
    // running one still has to say what it is.
    ("peerconn.meet_mode_secret", Message::Simple("A private phrase")),
    ("peerconn.meet_mode_lobby", Message::Simple("Anyone at this rendezvous")),
    // What each mode does, shown under the picker for whichever is chosen. Names
    // in a dropdown are not self-explanatory: "Label (public)" and "Lobby
    // (anyone here)" were reported as indistinguishable, and they are, unless
    // something says one meets at a name you agree out loud and the other at a
    // constant the node itself publishes.
    //
    // **The tag note says the name never leaves the device, because it does
    // not** — every mode hashes its input locally and deposits 33 opaque bytes.
    // The old pair of notes offered privacy as the difference between two modes
    // that hash identically, so the honest thing to say about a name is about
    // its ENTROPY, which is the only thing that actually varies.
    (
        "peerconn.meet_mode_note_tag",
        Message::Simple(
            "Both devices type the same name. It is scrambled before it leaves this device, so \
             the rendezvous never learns it — but anyone who guesses the name meets you, so use \
             something long and random if that matters.",
        ),
    ),
    (
        "peerconn.meet_mode_note_lobby",
        Message::Simple(
            "Meets everyone else waiting at this rendezvous right now. Nothing to type and \
             nothing to agree on beforehand.",
        ),
    ),
    ("peerconn.meet_start", Message::Simple("Meet")),
    ("peerconn.meet_stop", Message::Simple("Stop")),
    // No counter. The poll count used to be here, climbing toward its bound with
    // nothing to say what the bound meant; what a person waiting for a friend to
    // press a button needs is roughly how long this goes on for.
    (
        "peerconn.meet_searching",
        Message::Simple("Searching at {mode} via {node} — {left}"),
    ),
    ("peerconn.meet_time_minutes", Message::Simple("about {n} min left")),
    ("peerconn.meet_time_under_minute", Message::Simple("under a minute left")),
    // The honest empty result, with the two things that have to be true for a
    // meet to work — otherwise "nobody there" reads as "this is broken".
    (
        "peerconn.meet_none",
        Message::Simple(
            "Nobody else was there. Both sides have to be searching at the same name, \
             through the same rendezvous node.",
        ),
    ),
    ("peerconn.meet_remember", Message::Simple("Save to my list")),
    ("peerconn.meet_remembered", Message::Simple("In your list")),
    // The caret is part of the affordance, so it lives in the value — that
    // also lets an RTL locale put it on the correct side.
    ("contentsite.more", Message::Simple("More \u{25be} ({n})")),
    // -- A page link that names an address, not a page (`B-472`, LR-3) --
    // Three refusals, three facts: a person must be able to tell *not an address*
    // from *nothing shows it* from *a version, not a place*. The link is quoted,
    // so the author can find it.
    (
        "contentsite.link_malformed",
        Message::Simple("This link is not a valid entity address, so it was not followed: {href}"),
    ),
    (
        "contentsite.link_pinned",
        Message::Simple("This link names one fixed version, and nothing in this app opens a version on its own: {href}"),
    ),
    (
        "contentsite.link_no_viewer",
        Message::Simple("Nothing in this app shows that kind of address, so the link was not followed: {href}"),
    ),
    (
        "contentsite.link_locked",
        Message::Simple("This site shows only its own pages, so the link was not opened: {href}"),
    ),
    // ⛶ is the site toggle's own face (`#site-toggle`), named as it is drawn.
    (
        "contentsite.link_way_back",
        Message::Simple("Opened in the app. \u{26f6} takes you back to the site."),
    ),
    ("windows.open_windows", Message::Simple("Open Windows")),
    ("windows.menu", Message::Simple("Menu")),
    (
        "windows.open_windows_hint",
        Message::Simple("— jump to or close your active windows"),
    ),
    // The palette's own group header. A separate key from `open_windows`
    // rather than `format!("{} ({})", …)` so a locale controls where the
    // count sits, and so `t()` bidi-isolates the number for RTL.
    (
        "windows.open_windows_count",
        Message::Simple("Open Windows ({n})"),
    ),
    (
        "windows.welcome_body",
        Message::Simple(
            "Entity Browser is a workspace over your entity tree. \
             Pick a window from the menu to get started.",
        ),
    ),
    (
        "windows.welcome_modes",
        Message::Simple(
            "Sites can open full-screen in Site Mode, and any window — games and \
             apps included — can be maximized to fill the screen. Explore and enjoy.",
        ),
    ),
    // -- storage durability / watchdog / peer-creation refusal --
    //
    // The copy a user reads when something has gone wrong: their tree is not
    // being saved, the UI froze, an action was refused. Least likely to be
    // seen in casual testing; most important to get right in every locale.
    (
        "durability.ephemeral_direct",
        Message::Simple(
            "Direct mode: your entity tree lives in memory only and is lost on \
             reload (your identity is preserved).",
        ),
    ),
    (
        "durability.storage_unavailable",
        Message::Simple(
            "Storage unavailable: background (Worker) storage failed to start, so \
             your entity tree won't be saved this session and any previously saved \
             tree isn't loaded. Try reloading.",
        ),
    ),
    (
        "durability.secondary_tab",
        Message::Simple(
            "This app is already open in another tab, which owns your saved data. \
             Changes in THIS tab are not being saved. Close the other tab and \
             reload here to edit your saved tree.",
        ),
    ),
    (
        // Said at boot, because everything up to and including "meet" keeps
        // working without WebRTC and the failure is otherwise silent.
        //
        // **It names the half that is lost, not the whole product.** WebRTC is
        // how we reach a peer that has no address — another browser. A peer
        // that HAS an address is reached by an ordinary WebSocket and is
        // untouched: connecting to a Tori install by address, browsing and
        // moving files through its shared folder, and everything served over
        // that connection all still work. An earlier wording said "nothing will
        // connect, in either direction", which is false and would send someone
        // to debug a path that is fine.
        "readiness.no_webrtc_api",
        Message::Simple(
            "WebRTC is unavailable here, so this app can’t reach another browser — \
             meeting a device by name will find it and then fail to connect. Devices \
             that have an address still work: use Connect by address to reach a Tori \
             install and its shared files. Run `net` in the Shell for details.",
        ),
    ),
    (
        "readiness.insecure_origin",
        Message::Simple(
            "This page is not on a secure origin ({origin}). The offline shell, \
             background storage and the camera are unavailable here — so this page \
             cannot be reopened while the computer serving it is asleep, and QR \
             pairing will not work; paste the pairing line instead. Peer \
             connections may still work; run `net` in the Shell for details. \
             Production sites should use https://.",
        ),
    ),
    (
        "durability.save_full",
        Message::Simple(
            "This device's storage is full, so your recent changes are not being saved. \
             They are kept while this tab stays open and will be lost if it closes. \
             Free up space on the device; saving resumes on its own.",
        ),
    ),
    (
        "durability.save_failing",
        Message::Simple(
            "Your recent changes are not being saved ({reason}). They are kept while \
             this tab stays open and saving is retried; they will be lost if it closes.",
        ),
    ),
    (
        "durability.evictable",
        Message::Simple(
            "Your data is saved on this device, but the browser hasn't granted \
             persistent storage — it may be cleared if the device runs low on space, \
             or (on iOS/Safari) after about a week without opening this site. \
             Bookmark or install to Home Screen to make it permanent.",
        ),
    ),
    (
        "watchdog.snag",
        Message::Simple(
            "The app hit a snag and briefly stopped responding. Reload to get back \
             to a clean state — your saved data is kept.",
        ),
    ),
    (
        "peercreate.disabled",
        Message::Simple("peer creation is disabled in this deployment"),
    ),
    (
        "peercreate.cannot_save",
        Message::Simple(
            "this tab can't save — another tab owns your storage, or storage is \
             unavailable. Close the other tab and reload to create peers here.",
        ),
    ),
    (
        "peercreate.log",
        Message::Simple("Cannot create peer: {reason}"),
    ),
    // -- access log surface --
    ("accesslog.operations", Message::Simple("operations: {n}")),
    (
        "accesslog.hint",
        Message::Simple(
            "Access crossing the boundary — → out (you called a peer), ← in \
             (a peer called this device), · local — showing who, the target, the \
             operation, and whether it was allowed or denied (newest first).",
        ),
    ),
    (
        "accesslog.empty_all",
        Message::Simple(
            "No operations yet. Dispatch something — browse a peer, run a shell \
             verb, transfer a file — and it appears here.",
        ),
    ),
    // The two filter labels are slots, not baked copy: they name options the
    // user has to find in the `<select>` above, and those options are
    // themselves localized (`accesslog.all_peers` / `accesslog.filter_all`).
    // Spelling them out here would let the instruction drift from the UI in
    // any of the 30 locales.
    (
        "accesslog.empty_filtered",
        Message::Simple(
            "Nothing for this peer / direction yet. Widen the filters (peer \
             “{peers}”, direction “{all}”) to see every access.",
        ),
    ),
    (
        "accesslog.caps_hint",
        Message::Simple(
            "What each peer has actually done — the minimal grant it would need if \
             enforcement were on. Aggregated from the activity log (this session). \
             Compare against what a peer is authorized for to find the gap. (Resource \
             path is captured on outbound calls only; “—” elsewhere means the path \
             wasn't exposed to the log, not that none was used.)",
        ),
    ),
    (
        "accesslog.caps_empty",
        Message::Simple(
            "No capabilities observed yet. Dispatch something — browse a peer, \
             transfer a file — and each peer's used grants appear here.",
        ),
    ),
    (
        "accesslog.no_grant",
        Message::Simple(
            "No explicit grant recorded — an owned system peer, or a device not \
             yet authorized.",
        ),
    ),
    (
        "accesslog.authorized_head",
        Message::Simple("Authorized: {profile} — {summary}"),
    ),
    // activity table + capability table columns
    ("accesslog.col_actor", Message::Simple("Actor")),
    ("accesslog.col_result", Message::Simple("Result")),
    ("accesslog.col_uses", Message::Simple("Uses")),
    // capability section: "<actor> — N capabilit{y,ies} observed"
    (
        "accesslog.capabilities_observed",
        Message::Plural(&[
            (PluralCategory::One, "{actor} — {n} capability observed"),
            (PluralCategory::Other, "{actor} — {n} capabilities observed"),
        ]),
    ),
    (
        "accesslog.grants_summary",
        Message::Simple("grants — handlers: {handlers} · operations: {operations} · paths: {paths}"),
    ),
    ("accesslog.own_peer", Message::Simple("— (own peer)")),
    ("accesslog.target_local", Message::Simple("(local)")),
    ("accesslog.all_peers", Message::Simple("All peers")),
    ("accesslog.peer_filter_label", Message::Simple("Peer:")),
    // direction tooltips (full words behind the → ← · glyphs)
    (
        "accesslog.dir_outbound",
        Message::Simple("Outbound — this app called a remote peer"),
    ),
    (
        "accesslog.dir_inbound",
        Message::Simple("Inbound — a remote peer called this device"),
    ),
    (
        "accesslog.dir_local",
        Message::Simple("Local — a dispatch on this app's own peer"),
    ),
    // outcome chips
    ("accesslog.result_allowed", Message::Simple("Allowed")),
    ("accesslog.result_denied", Message::Simple("Denied")),
    ("accesslog.result_error", Message::Simple("Error")),
    // direction filter <select> options
    ("accesslog.filter_all", Message::Simple("All")),
    (
        "accesslog.filter_outbound",
        Message::Simple("→ Outbound (you called a peer)"),
    ),
    (
        "accesslog.filter_inbound",
        Message::Simple("← Inbound (a peer called this device)"),
    ),
    (
        "accesslog.filter_local",
        Message::Simple("· Local (this app's own peer)"),
    ),
    // view switcher
    ("accesslog.tab_activity", Message::Simple("Activity (live log)")),
    ("accesslog.tab_capabilities", Message::Simple("Observed capabilities")),
    // system actor display names
    ("accesslog.actor_system_backend", Message::Simple("System backend")),
    ("accesslog.actor_system_peer", Message::Simple("System peer")),
    (
        "mod.learn_more",
        Message::Simple("Learn more and get involved at "),
    ),
    // -- QR scanner surface (dom/scanner.rs) --
    ("scanner.scanned_codes", Message::Simple("Scanned Codes")),
    ("scanner.scanned_codes_count", Message::Simple("Scanned Codes ({n} unique)")),
    ("scanner.photo_capture", Message::Simple("Photo Capture")),
    ("scanner.photo_hint", Message::Simple("Take a photo of a QR code")),
    ("scanner.take_photo", Message::Simple("Take Photo")),
    ("scanner.processing", Message::Simple("Processing…")),
    (
        "scanner.no_detector",
        Message::Simple("No BarcodeDetector — enter code manually"),
    ),
    ("scanner.detector_init_failed", Message::Simple("Detector init failed")),
    ("scanner.detect_call_failed", Message::Simple("Detect call failed")),
    ("scanner.qr_found", Message::Simple("QR code found!")),
    ("scanner.no_qr", Message::Simple("No QR found — try again")),
    ("scanner.decode_error", Message::Simple("Decode error")),
    ("scanner.live_scanner", Message::Simple("Live Scanner")),
    ("scanner.live_hint", Message::Simple("Real-time camera scanning")),
    ("scanner.start_live", Message::Simple("Start Live Scan")),
    ("scanner.stop", Message::Simple("Stop")),
    ("scanner.stopped", Message::Simple("Stopped")),
    ("scanner.camera_unavailable", Message::Simple("Camera not available")),
    ("scanner.camera_denied", Message::Simple("Camera denied")),
    ("scanner.starting_camera", Message::Simple("Starting camera…")),
    ("scanner.stream_error", Message::Simple("Stream error")),
    ("scanner.scanning", Message::Simple("Scanning…")),
    ("scanner.detector_failed", Message::Simple("Detector failed")),
    ("scanner.scan_detect_error", Message::Simple("Scan {n} — detect error")),
    ("scanner.found_continuing", Message::Simple("Found! Continuing scan…")),
    ("scanner.scan_n", Message::Simple("Scan {n}…")),
    ("scanner.scan_error", Message::Simple("Scan {n} — error")),
    // -- count plurals: the status-bar summary ("N windows · M peers · …") --
    (
        "peer.count",
        Message::Plural(&[
            (PluralCategory::One, "{n} peer"),
            (PluralCategory::Other, "{n} peers"),
        ]),
    ),
    (
        "window.count",
        Message::Plural(&[
            (PluralCategory::One, "{n} window"),
            (PluralCategory::Other, "{n} windows"),
        ]),
    ),
    (
        "worker.count",
        Message::Plural(&[
            (PluralCategory::One, "{n} dedicated worker"),
            (PluralCategory::Other, "{n} dedicated workers"),
        ]),
    ),
    // --- Problems / health checks (`src/shell/doctor.rs`) ------------------------
    // Extracted 2026-09-03. This surface shipped English-only by the operator's
    // call -- build it, look at it, then translate -- and this is the "then".
    // The reasoning for each string stays in `doctor.rs` beside the code that
    // chooses it; a catalog has nowhere to put a paragraph explaining why a
    // verdict must not read as reassuring.
    (
        "doctor.title",
        Message::Simple(
            "Problems",
        ),
    ),
    (
        "doctor.all_clear",
        Message::Simple(
            "No problems found.",
        ),
    ),
    (
        "doctor.checked",
        Message::Simple(
            "{n} checks ran just now.",
        ),
    ),
    (
        "doctor.checked_with_gaps",
        Message::Simple(
            "{n} checks ran just now; {q} had nothing to compare against yet.",
        ),
    ),
    (
        "doctor.checking",
        Message::Simple(
            "Checking…",
        ),
    ),
    (
        "doctor.recheck",
        Message::Simple(
            "Check again",
        ),
    ),
    (
        "doctor.what_was_checked",
        Message::Simple(
            "What was checked",
        ),
    ),
    (
        "doctor.belief",
        Message::Simple(
            "This machine:",
        ),
    ),
    (
        "doctor.source",
        Message::Simple(
            "Checked against:",
        ),
    ),
    (
        "doctor.some_undetermined",
        Message::Simple(
            "Some checks could not be completed, so this is not a clean bill of health.",
        ),
    ),
    (
        "doctor.check.domain_identity.title",
        Message::Simple(
            "Who publishes this site",
        ),
    ),
    (
        "doctor.check.fetch_failure.title",
        Message::Simple(
            "Whether a publisher is still answering",
        ),
    ),
    (
        "doctor.check.catalog_completeness.title",
        Message::Simple(
            "Whether everything finished loading",
        ),
    ),
    (
        "doctor.chip.diverges",
        Message::Simple(
            "needs attention",
        ),
    ),
    (
        "doctor.chip.undetermined",
        Message::Simple(
            "could not check",
        ),
    ),
    (
        "doctor.chip.source_silent",
        Message::Simple(
            "nothing to compare",
        ),
    ),
    (
        "doctor.chip.nothing_to_check",
        Message::Simple(
            "not checked yet",
        ),
    ),
    (
        "doctor.chip.agrees",
        Message::Simple(
            "all good",
        ),
    ),
    (
        "doctor.chip.user_owned",
        Message::Simple(
            "your choice",
        ),
    ),
    (
        "doctor.remedy.retry.label",
        Message::Simple(
            "Try loading them again",
        ),
    ),
    (
        "doctor.remedy.retry.effect",
        Message::Simple(
            "Asks any open Apps window to fetch the sets that failed, once more. Nothing is deleted, overwritten or reset, and anything already loaded stays as it is.",
        ),
    ),
    (
        "doctor.remedy.outcome.requested",
        Message::Simple(
            "Asked. This section updates on its own when the retry finishes — if the publisher still does not have them, it will say so again.",
        ),
    ),
    (
        "doctor.remedy.outcome.nobody_listening",
        Message::Simple(
            "Nothing happened: the Apps window is not open, and it is what does the loading. Open it and the sets that failed will be tried again.",
        ),
    ),
    (
        "doctor.check1.belief_none",
        Message::Simple(
            "no publisher recorded",
        ),
    ),
    (
        "doctor.check1.source.unheard",
        Message::Simple(
            "this domain did not answer",
        ),
    ),
    (
        "doctor.check1.detail.unheard",
        Message::Simple(
            "Nothing was heard from the domain, so nothing could be compared and nothing is known — this is not a clean bill of health. Everything already on this machine is unaffected and still accurate. Try again when you are back online.",
        ),
    ),
    (
        "doctor.check1.source.origin_error",
        Message::Simple(
            "this domain answered with an error (HTTP {status})",
        ),
    ),
    (
        "doctor.check1.detail.origin_error",
        Message::Simple(
            "The domain is reachable but returned a fault instead of its configuration, so nothing could be compared. That is a problem at the domain, not on this machine, and it says nothing about whether your publisher is current.",
        ),
    ),
    (
        "doctor.check1.source.refused",
        Message::Simple(
            "this domain would not serve its configuration (HTTP {status})",
        ),
    ),
    (
        "doctor.check1.detail.refused",
        Message::Simple(
            "The domain is reachable and refused to hand its configuration to this app. That is an access rule at the domain, not a fault and not a problem on this machine. Nothing could be compared, so nothing is known about whether your publisher is current.",
        ),
    ),
    (
        "doctor.check1.source.unreadable",
        Message::Simple(
            "this domain's configuration could not be read (HTTP {status})",
        ),
    ),
    (
        "doctor.check1.detail.unreadable",
        Message::Simple(
            "The domain answered with something this app could not parse — a truncated or half-written file, or an error page served as a success. Nothing could be compared, and nothing here is a statement about your machine.",
        ),
    ),
    (
        "doctor.check1.source.no_document",
        Message::Simple(
            "this domain serves no deployment document",
        ),
    ),
    (
        "doctor.check1.detail.no_document",
        Message::Simple(
            "The domain answered and publishes no configuration, which is a legitimate choice and not a fault. There is nothing here to check against.",
        ),
    ),
    (
        "doctor.check1.source.no_publisher",
        Message::Simple(
            "this domain's document names no publisher",
        ),
    ),
    (
        "doctor.check1.detail.no_publisher",
        Message::Simple(
            "The domain answered, and its configuration does not say who publishes it. There is nothing to compare against.",
        ),
    ),
    (
        "doctor.check1.source.declares",
        Message::Simple(
            "this domain publishes as {d}",
        ),
    ),
    (
        "doctor.check1.detail.nothing_to_check",
        Message::Simple(
            "This profile has not recorded a publisher of its own yet, so there is no belief to check. It will adopt the domain's on the next boot.",
        ),
    ),
    (
        "doctor.check1.detail.agrees",
        Message::Simple(
            "This profile is pointed at the publisher the domain currently declares. Routing is not your problem.",
        ),
    ),
    (
        "doctor.check1.detail.user_owned",
        Message::Simple(
            "This profile points somewhere you chose, which is not the site this domain publishes. That is not a fault and nothing will change it back — your choice is kept on every load. Change it in Settings if you want the domain's own home again.",
        ),
    ),
    (
        "doctor.check1.detail.diverges",
        Message::Simple(
            "This profile is pointed at a publisher this domain no longer uses. Everything already in your tree keeps rendering and nothing looks broken, but every request for anything new goes to the old publisher and comes back empty. Opening the app again repairs this on the next load; your content is not affected and must not be cleared.",
        ),
    ),
    (
        "doctor.check2.peer_refused",
        Message::Simple(
            "{peer} ({w} request(s) refused)",
        ),
    ),
    (
        "doctor.check2.belief.asking",
        Message::Simple(
            "this profile is asking {named}",
        ),
    ),
    (
        "doctor.check2.source.has_none",
        Message::Simple(
            "the publisher answered, and said it has none of it",
        ),
    ),
    (
        "doctor.check2.detail.diverges",
        Message::Simple(
            "The publisher is reachable and is refusing every single thing this profile asks it for. That is the signature of a publisher that moved: the address still resolves, and nothing is behind it any more. Check \"{check1}\" above — if that says the domain now names someone else, this is the same fault seen from the other end.",
        ),
    ),
    (
        "doctor.check2.belief.nothing_fetched",
        Message::Simple(
            "nothing has been fetched from a publisher yet",
        ),
    ),
    (
        "doctor.check2.source.no_request",
        Message::Simple(
            "no request has been made this session",
        ),
    ),
    (
        "doctor.check2.detail.nothing_to_check",
        Message::Simple(
            "This is recorded from the moment the app starts and is cleared by a reload, so an empty list means nothing has been asked for yet — not that everything succeeded. Open the Apps window and come back.",
        ),
    ),
    (
        "doctor.check2.belief.requests_made",
        Message::Simple(
            "{n} request(s) made this session",
        ),
    ),
    (
        "doctor.check2.source.truncated",
        Message::Simple(
            "more was asked than this session can keep track of",
        ),
    ),
    (
        "doctor.check2.detail.truncated",
        Message::Simple(
            "This session made more requests than the list can hold, so some are not represented and nothing can be concluded about them. Nothing here says anything is wrong; it says this check could not be completed.",
        ),
    ),
    (
        "doctor.check2.source.all_served",
        Message::Simple(
            "every publisher asked has served something",
        ),
    ),
    (
        "doctor.check2.detail.agrees",
        Message::Simple(
            "No publisher refused everything it was asked for, so nothing here points at a publisher that has moved.",
        ),
    ),
    (
        "doctor.check3.belief.nothing_loaded",
        Message::Simple(
            "nothing has been loaded from a publisher yet",
        ),
    ),
    (
        "doctor.check3.source.no_set_asked",
        Message::Simple(
            "no set has been asked for this session",
        ),
    ),
    (
        "doctor.check3.detail.nothing_to_check",
        Message::Simple(
            "Nothing has tried to load yet, so there is nothing to be missing. This is not the same as everything having loaded.",
        ),
    ),
    (
        "doctor.check3.belief.sets_loaded",
        Message::Simple(
            "{n} set(s) loaded",
        ),
    ),
    (
        "doctor.check3.source.attempts",
        Message::Simple(
            "{n} attempt(s) this session",
        ),
    ),
    (
        "doctor.check3.detail.agrees_truncated",
        Message::Simple(
            "Everything recorded loaded — but this session made more requests than the list can hold, so some are not represented here.",
        ),
    ),
    (
        "doctor.check3.detail.agrees",
        Message::Simple(
            "Everything this session asked a publisher for arrived. Nothing is missing from what you are looking at.",
        ),
    ),
    (
        "doctor.check3.failed_item",
        Message::Simple(
            "{what} (from {peer})",
        ),
    ),
    (
        "doctor.check3.what.site",
        Message::Simple(
            "the site “{name}”",
        ),
    ),
    (
        "doctor.check3.what.set",
        Message::Simple(
            "the list of “{name}”",
        ),
    ),
    (
        "doctor.check3.what.app",
        Message::Simple(
            "the app “{name}”",
        ),
    ),
    (
        "doctor.check3.what.app_files",
        Message::Simple(
            "the files of the app “{name}”",
        ),
    ),
    (
        "doctor.check3.what.app_catalog",
        Message::Simple(
            "the publisher's list of apps",
        ),
    ),
    (
        "doctor.check3.belief.did_not_load",
        Message::Simple(
            "{failed} of {total} set(s) did not load: {named}",
        ),
    ),
    (
        "doctor.check3.source.withheld_all",
        Message::Simple(
            "the publisher answered and does not have them",
        ),
    ),
    (
        "doctor.check3.source.unreachable_all",
        Message::Simple(
            "the publisher could not be reached",
        ),
    ),
    (
        "doctor.check3.source.mixed",
        Message::Simple(
            "some were refused, some could not be reached",
        ),
    ),
    (
        "doctor.check3.detail.diverges",
        Message::Simple(
            "What you are looking at is incomplete, and it does not say so on its own — a set that fails to load leaves the others rendering, so the screen looks finished. Nothing of yours was lost. If they were refused rather than unreachable, retrying will not help and the publisher no longer has them.",
        ),
    ),
];

/// `en` catalog as a lookup map, built once. (Linear scan would do at this size;
/// the map keeps `t()` O(1) as the catalog grows toward P4.)
fn en_map() -> &'static HashMap<&'static str, &'static Message> {
    static MAP: OnceLock<HashMap<&'static str, &'static Message>> = OnceLock::new();
    MAP.get_or_init(|| EN.iter().map(|(k, m)| (*k, m)).collect())
}

/// A build-time-embedded overlay locale: a locale id + its `(key, message)`
/// entries, generated by `build.rs` from the JSON files under
/// `I18N_LOCALES_ROOT` (default `locales/`). `en` is **not** here — it is the
/// compiled-in [`EN`] base; these are the *additional* locales that layer over
/// it (a missing key falls back to `en`). The pseudo-locale (`en-XA`) is not
/// embedded either — it transforms `en`'s resolved string.
pub struct EmbeddedLocale {
    pub id: &'static str,
    pub entries: &'static [(&'static str, Message)],
}

// Generated by build.rs at compile time. Defines:
//   pub static EMBEDDED_LOCALES: &[EmbeddedLocale] = &[ … ];
include!(concat!(env!("OUT_DIR"), "/embedded_locales.rs"));

/// The embedded overlay catalogs as `id → (key → &Message)`, built once. Empty
/// on a lean `en`-only build.
fn embedded_map() -> &'static HashMap<&'static str, HashMap<&'static str, &'static Message>> {
    static MAP: OnceLock<HashMap<&'static str, HashMap<&'static str, &'static Message>>> =
        OnceLock::new();
    MAP.get_or_init(|| {
        EMBEDDED_LOCALES
            .iter()
            .map(|loc| (loc.id, loc.entries.iter().map(|(k, m)| (*k, m)).collect()))
            .collect()
    })
}

/// Look up `key` for `locale_id`: the active locale's own overlay catalog wins;
/// a key it doesn't define (a **partial** locale — the common case, since
/// catalogs start as the base vocabulary only) falls back to the compiled-in
/// `en` base. `en` itself and the pseudo-locale have no overlay → straight to
/// `en`. Never returns `None` for a key present in `en` — the D13 "always
/// render, never a raw key" guarantee rides on the `en` completeness.
/// Whether `locale_id`'s catalog defines `key`.
///
/// **For gates that assert a surface's keys exist**, which is worth having:
/// `t()` renders a missing key as the key itself, so a typo ships as
/// `feed.attr.signed` on screen rather than as a compile error or a red test.
/// A surface that enumerates its own keys can assert them here instead.
#[cfg_attr(not(test), allow(dead_code))] // for tests that enumerate their own keys
pub fn catalog_has(locale_id: &str, key: &str) -> bool {
    catalog_entry(locale_id, key).is_some()
}

fn catalog_entry(locale_id: &str, key: &str) -> Option<&'static Message> {
    if let Some(overlay) = embedded_map().get(locale_id) {
        if let Some(msg) = overlay.get(key) {
            return Some(*msg);
        }
    }
    en_map().get(key).copied()
}

/// Slugify a canonical window name into its catalog-key suffix:
/// `"File Transfer"` → `"file_transfer"` (non-alphanumerics → `_`).
fn window_slug(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The localized display title for a window, by its **canonical (English)
/// name**. The one place both the title bar (`WindowView::title`) and the
/// menu/picker label (`window::window_display_name`) resolve through, so they
/// stay in sync (the invariant `window.rs` flags). The canonical name remains
/// the identity key — matching, grouping, and persistence use it verbatim; only
/// the *rendered* title is translated. A name with no `window.<slug>` key
/// renders verbatim (never a raw `window.` key leaks to the user — D13).
/// The one-line description of a window type, by its canonical name: what the
/// window is FOR. One text for the person (a tooltip, the Guide's reference) and
/// the agent (a command's description). `None` for a name with no line —
/// `window_registry`'s test refuses that for every registered type.
pub fn window_description(name: &str) -> Option<String> {
    let key = format!("window_about.{}", window_slug(name));
    catalog_entry(active_id(), &key).map(|_| t(&key, &[]))
}

/// Test seam: the slug a window's `window.*` / `window_about.*` keys are made from.
#[cfg(test)]
pub fn window_slug_for_test(name: &str) -> String {
    window_slug(name)
}

/// Test seam: every key of the compiled-in `en` base that starts with `prefix`.
#[cfg(test)]
pub fn en_keys_with_prefix(prefix: &str) -> Vec<&'static str> {
    EN.iter().map(|(k, _)| *k).filter(|k| k.starts_with(prefix)).collect()
}

pub fn window_title(name: &str) -> String {
    let key = format!("window.{}", window_slug(name));
    match catalog_entry(active_id(), &key) {
        Some(_) => t(&key, &[]),
        None => name.to_string(),
    }
}

thread_local! {
    /// The process-active locale id. WASM is single-threaded (render + apply
    /// share the main thread); on native each test thread carries its own,
    /// which is exactly what per-test isolation wants.
    static ACTIVE_LOCALE: std::cell::RefCell<&'static str> = const { std::cell::RefCell::new(DEFAULT) };
    /// Keys already logged missing — so a gap logs once, not every frame.
    static LOGGED_MISSING: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Monotonic locale generation. Bumped by [`mark_all_dirty`] on every locale
/// apply; the DOM frame loop compares it to its last-seen value and force-
/// rebuilds every open window when it advances (the "dirty all" the per-window
/// `WindowWatch` can't express). Process-global (an atomic), unlike the
/// thread-local active locale, because the one renderer is the sole reader.
static LOCALE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Set the process-active locale (resolved to a known id; unknown → `en`).
pub fn set_active(id: &str) {
    let loc = resolve(id);
    ACTIVE_LOCALE.with(|a| *a.borrow_mut() = loc.id);
}

/// The process-active locale id.
pub fn active_id() -> &'static str {
    ACTIVE_LOCALE.with(|a| *a.borrow())
}

/// The current locale generation — read by the DOM frame loop.
pub fn locale_generation() -> u64 {
    LOCALE_GENERATION.load(Ordering::Relaxed)
}

/// Advance the locale generation, signalling the frame loop to rebuild **every**
/// open window on its next pass. Called by [`apply`]; the reactivity primitive
/// the whole feature rides on (DESIGN §3.2, finding 1).
pub fn mark_all_dirty() {
    LOCALE_GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Resolve a message key to a localized, interpolated string. Args fill
/// `{named}` slots and are **bidi-isolated by construction** (wrapped in
/// FSI/PDI) so an LTR datum (a peer id, a URI) dropped into an RTL sentence
/// can't reorder the surrounding text — no call site can forget it (DESIGN
/// §3.2, finding 4). A missing key falls back to `en`, and if absent there too
/// logs once and returns the key (never a silent blank — D13). Twin of a
/// `var(--token)` lookup.
pub fn t(key: &str, args: &[(&str, &str)]) -> String {
    let active = active_id();
    let pseudo = resolve(active).pseudo;
    match catalog_entry(active, key) {
        Some(Message::Simple(template)) => render_template(template, args, pseudo),
        Some(Message::Plural(_)) => {
            // A plural key rendered without a count — caller should use
            // `t_plural`. Fall back to the `Other` form so we still show text.
            plural_render(key, PluralCategory::Other, args, pseudo).unwrap_or_else(|| {
                log_missing(key);
                key.to_string()
            })
        }
        None => {
            log_missing(key);
            key.to_string()
        }
    }
}

/// Resolve a plural message key, selecting the CLDR form for `n` in the active
/// locale. Args (typically `("n", n)`) are bidi-isolated like [`t`].
///
/// The plural half of the P1 string seam — unit-tested, with no non-test caller
/// until the P4 extraction routes count strings (`"{n} peers"`) through it.
pub fn t_plural(key: &str, n: i64, args: &[(&str, &str)]) -> String {
    let active = active_id();
    let pseudo = resolve(active).pseudo;
    let cat = plural_category(active, n);
    plural_render(key, cat, args, pseudo).unwrap_or_else(|| {
        log_missing(key);
        key.to_string()
    })
}

/// Select the CLDR **cardinal** plural category for `n` in `locale_id`.
///
/// Rules pinned to the authoritative CLDR source (`unicode-org/cldr-json`
/// `supplemental/plurals.json`, corroborated against the `unicode.org/cldr`
/// chart — ADR-0001 §"Plural resolution"), for the **integer-count scope** the
/// app actually renders: every count is a non-negative integer, so the CLDR
/// operands collapse to `v=t=f=e=0` and `i=n`. Under that scope each language's
/// rule reduces to one of a handful of families:
///
/// - **`other`-only** (no count distinction): `zh` `ja` `ko` `vi` `th` `id`.
/// - **`one`⇔n=1** (+ the `en`-derived pseudo): `en` `es` `de` `it` `nl` `sv`
///   `da` `nb`/`no` `fi` `el` `hu` `tr` `ur`. (CLDR `da`'s `t≠0` branch is
///   fraction-only; several carry a compact-notation `many` we never emit.)
/// - **`one`⇔n∈{0,1}**: `fr` `pt` `hi` `bn` `fa`.
/// - **`he`**: `one`⇔1, `two`⇔2, else `other` (no `many` since CLDR v42).
/// - **`ar`**: the full six — `zero`/`one`/`two` exact, `few`⇔n%100∈3..10,
///   `many`⇔n%100∈11..99, else `other`.
/// - **`ru`/`uk`**: `one`⇔n%10=1∧n%100≠11; `few`⇔n%10∈2..4∧n%100∉12..14; else
///   `many` (`other` is fraction-only, unreachable for integers).
/// - **`pl`**: `one`⇔n=1; `few`⇔n%10∈2..4∧n%100∉12..14; else `many`.
/// - **`cs`**: `one`⇔1, `few`⇔2..4, else `other` (`many` is fraction-only).
/// - **`ro`**: `one`⇔1; `few`⇔n=0∨n%100∈1..19; else `other`.
///
/// An unknown locale falls through to the `en` rule — documented, not silent —
/// until its own rule lands here.
fn plural_category(locale_id: &str, n: i64) -> PluralCategory {
    use PluralCategory::*;
    let base = locale_id.split('-').next().unwrap_or(locale_id);
    // CLDR operands under the integer scope; rem_euclid keeps the modulo correct
    // even if a negative ever slips in (counts are non-negative in practice).
    let m10 = n.rem_euclid(10);
    let m100 = n.rem_euclid(100);
    match base {
        // other-only — no grammatical count distinction.
        "zh" | "ja" | "ko" | "vi" | "th" | "id" => Other,
        // one ⇔ n = 1.
        "en" | "es" | "de" | "it" | "nl" | "sv" | "da" | "nb" | "no" | "fi" | "el" | "hu"
        | "tr" | "ur" => {
            if n == 1 {
                One
            } else {
                Other
            }
        }
        // one ⇔ n ∈ {0, 1}.
        "fr" | "pt" | "hi" | "bn" | "fa" => {
            if n == 0 || n == 1 {
                One
            } else {
                Other
            }
        }
        "he" => match n {
            1 => One,
            2 => Two,
            _ => Other,
        },
        "ar" => match n {
            0 => Zero,
            1 => One,
            2 => Two,
            _ if (3..=10).contains(&m100) => Few,
            _ if (11..=99).contains(&m100) => Many,
            _ => Other,
        },
        // East Slavic — one/few/many; `other` is fraction-only (unreachable here).
        "ru" | "uk" => {
            if m10 == 1 && m100 != 11 {
                One
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Few
            } else {
                Many
            }
        }
        "pl" => {
            if n == 1 {
                One
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Few
            } else {
                Many
            }
        }
        "cs" => match n {
            1 => One,
            2..=4 => Few,
            _ => Other,
        },
        "ro" => {
            if n == 1 {
                One
            } else if n == 0 || (1..=19).contains(&m100) {
                Few
            } else {
                Other
            }
        }
        _ => {
            if n == 1 {
                One
            } else {
                Other
            }
        }
    }
}

/// Render a plural key's `cat` form (falling back to `Other`, then the first
/// listed form), interpolated. `None` if the key isn't a plural entry.
fn plural_render(
    key: &str,
    cat: PluralCategory,
    args: &[(&str, &str)],
    pseudo: bool,
) -> Option<String> {
    let active = active_id();
    let Some(Message::Plural(forms)) = catalog_entry(active, key) else {
        return None;
    };
    let pick = |c: PluralCategory| forms.iter().find(|(fc, _)| *fc == c).map(|(_, t)| *t);
    let template = pick(cat)
        .or_else(|| pick(PluralCategory::Other))
        .or_else(|| forms.first().map(|(_, t)| *t))?;
    Some(render_template(template, args, pseudo))
}

/// Interpolate `{named}` slots and (for a pseudo-locale) transform the literal
/// text. Args are wrapped in Unicode isolates (FSI `\u{2068}` … PDI `\u{2069}`)
/// so bidi reordering can't leak across them. In pseudo mode the *literal*
/// segments are accented, bracketed (`⟦…⟧`), and padded +~33% — placeholders
/// and their (real, un-accented) arg values pass through untouched, so the
/// pseudo output still reads structurally while flagging un-extracted strings
/// and truncation.
fn render_template(template: &str, args: &[(&str, &str)], pseudo: bool) -> String {
    const FSI: char = '\u{2068}';
    const PDI: char = '\u{2069}';
    let mut out = String::new();
    if pseudo {
        out.push('⟦');
    }
    let mut literal_len = 0usize;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut name = String::new();
            for nc in chars.by_ref() {
                if nc == '}' {
                    break;
                }
                name.push(nc);
            }
            let val = args
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| *v)
                .unwrap_or("");
            out.push(FSI);
            out.push_str(val);
            out.push(PDI);
        } else {
            out.push(if pseudo { accent(c) } else { c });
            literal_len += 1;
        }
    }
    if pseudo {
        for _ in 0..(literal_len / 3) {
            out.push('·');
        }
        out.push('⟧');
    }
    out
}

/// Accent a Latin letter for the pseudo-locale (leaves everything else alone).
fn accent(c: char) -> char {
    match c {
        'a' => 'á',
        'e' => 'é',
        'i' => 'í',
        'o' => 'ó',
        'u' => 'ú',
        'n' => 'ñ',
        'c' => 'ç',
        's' => 'š',
        'A' => 'Á',
        'E' => 'É',
        'I' => 'Í',
        'O' => 'Ó',
        'U' => 'Ú',
        'N' => 'Ñ',
        other => other,
    }
}

/// Log a missing catalog key once (per thread). A gap is a bug to fix, not a
/// crash — never render a raw key silently to the user (D13).
fn log_missing(key: &str) {
    LOGGED_MISSING.with(|set| {
        if set.borrow_mut().insert(key.to_string()) {
            tracing::warn!(key, "i18n: missing catalog key (rendered fallback)");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn en_is_present_and_ltr() {
        let en = locale("en").expect("en present");
        assert_eq!(en.dir, "ltr");
        assert!(!en.pseudo);
    }

    #[test]
    fn resolve_falls_back_to_en() {
        assert_eq!(resolve("zz-nonexistent").id, "en");
        assert_eq!(resolve("zz-nonexistent").dir, "ltr");
    }

    #[test]
    fn pseudolocale_is_rtl_and_flagged() {
        let xa = locale("en-XA").expect("pseudo present");
        assert_eq!(xa.dir, "rtl");
        assert!(xa.pseudo, "pseudo-locale must be flagged so detect() skips it");
    }

    #[test]
    fn default_is_a_real_locale() {
        let d = locale(DEFAULT).expect("DEFAULT resolves");
        assert!(!d.pseudo, "the default must be a real, selectable locale");
    }

    #[test]
    fn roster_is_well_formed() {
        use std::collections::HashSet;
        let mut ids = HashSet::new();
        for l in LOCALES {
            assert!(ids.insert(l.id), "duplicate roster id: {}", l.id);
            assert!(l.dir == "ltr" || l.dir == "rtl", "{} bad dir '{}'", l.id, l.dir);
            assert!(!l.label.is_empty(), "{} has an empty picker label", l.id);
        }
        // plural_category is total over the roster — every selectable locale
        // resolves a category across a wide range without panicking.
        for l in LOCALES {
            for n in [0i64, 1, 2, 5, 11, 21, 100, 1001] {
                let _ = plural_category(l.id, n);
            }
        }
    }

    // -- P1: catalog + t() -------------------------------------------------

    #[test]
    fn t_resolves_a_seeded_key() {
        set_active("en");
        assert_eq!(t("btn.save", &[]), "Save");
        assert_eq!(t("settings.language", &[]), "Language");
    }

    #[test]
    fn t_missing_key_returns_the_key_not_blank() {
        set_active("en");
        // D13: never a silent blank; the key itself surfaces the gap.
        assert_eq!(t("no.such.key", &[]), "no.such.key");
    }

    #[test]
    fn t_interpolates_and_bidi_isolates_args() {
        set_active("en");
        // en has no interpolated seed key, so exercise the renderer directly.
        let s = render_template("hi {name}!", &[("name", "Ann")], false);
        assert_eq!(s, "hi \u{2068}Ann\u{2069}!", "args must be FSI/PDI-wrapped");
    }

    #[test]
    fn pseudolocale_transforms_literals_but_not_args() {
        set_active("en-XA");
        let s = t("btn.save", &[]);
        assert!(s.starts_with('⟦') && s.ends_with('⟧'), "bracketed: {s:?}");
        assert!(s.contains('š') || s.contains('á'), "accented: {s:?}");
        // Args stay real (un-accented) even in pseudo mode.
        let interp = render_template("x {v}", &[("v", "raw")], true);
        assert!(interp.contains("raw"), "arg value must survive: {interp:?}");
    }

    #[test]
    fn t_plural_selects_by_count() {
        set_active("en");
        assert_eq!(t_plural("peer.count", 1, &[("n", "1")]), "\u{2068}1\u{2069} peer");
        assert_eq!(t_plural("peer.count", 3, &[("n", "3")]), "\u{2068}3\u{2069} peers");
        // zero uses Other in en/es.
        assert_eq!(t_plural("peer.count", 0, &[("n", "0")]), "\u{2068}0\u{2069} peers");
    }

    // -- P4: CLDR cardinal plural vectors (ADR-0001 §"Plural resolution") -----
    //
    // Boundaries pinned to the authoritative CLDR source (unicode.org/cldr v47
    // chart + unicode-org/cldr-json plurals.json, corroborated) — asserted, not
    // trusted to memory. Representative n per category, including the modulo
    // boundaries that are the real correctness test. Integer scope (v=0).

    use PluralCategory::{Few, Many, Other, Two, Zero};

    #[test]
    fn cldr_plural_es_one_other() {
        // es: one ⇔ n=1, else other. (CLDR `many` is compact-notation only.)
        assert_eq!(plural_category("es", 1), PluralCategory::One);
        for n in [0, 2, 3, 11, 100, 1000] {
            assert_eq!(plural_category("es", n), Other, "es n={n}");
        }
    }

    #[test]
    fn cldr_plural_he_one_two_other_no_many() {
        // he: one ⇔ n=1, two ⇔ n=2, else other. Crucially NO `many` — 20/30/100
        // (old memory-rule multiples of ten) are `other`, not `many`.
        assert_eq!(plural_category("he", 1), PluralCategory::One);
        assert_eq!(plural_category("he", 2), Two);
        for n in [0, 3, 10, 17, 20, 30, 100, 1000] {
            assert_eq!(plural_category("he", n), Other, "he n={n}");
        }
    }

    #[test]
    fn cldr_plural_ar_all_six_with_modulo_boundaries() {
        // ar: the six-category worst case — the modulo logic is the real test.
        assert_eq!(plural_category("ar", 0), Zero);
        assert_eq!(plural_category("ar", 1), PluralCategory::One);
        assert_eq!(plural_category("ar", 2), Two);
        // few: n%100 = 3..10 (CLDR examples: 3~10, 103~110, 1003)
        for n in [3, 10, 103, 110, 1003] {
            assert_eq!(plural_category("ar", n), Few, "ar few n={n}");
        }
        // many: n%100 = 11..99 (CLDR examples: 11~26, 111, 1011)
        for n in [11, 26, 99, 111, 1011] {
            assert_eq!(plural_category("ar", n), Many, "ar many n={n}");
        }
        // other: n%100 ∈ {0,1,2} for n≥100 (CLDR examples: 100~102, 200~202, 1000)
        for n in [100, 101, 102, 200, 202, 1000] {
            assert_eq!(plural_category("ar", n), Other, "ar other n={n}");
        }
    }

    #[test]
    fn cldr_plural_family_one_other_variants() {
        use PluralCategory::One;
        // one⇔n=1 family: 0 and 2+ are other.
        for loc in ["de", "it", "nl", "sv", "da", "nb", "no", "fi", "el", "hu", "tr", "ur"] {
            assert_eq!(plural_category(loc, 1), One, "{loc} n=1");
            for n in [0, 2, 5, 11, 21, 100] {
                assert_eq!(plural_category(loc, n), Other, "{loc} n={n}");
            }
        }
        // one⇔n∈{0,1} family (fr/pt/hi/bn/fa): 0 is ALSO one.
        for loc in ["fr", "pt", "hi", "bn", "fa"] {
            assert_eq!(plural_category(loc, 0), One, "{loc} n=0 must be one");
            assert_eq!(plural_category(loc, 1), One, "{loc} n=1");
            for n in [2, 5, 11, 100] {
                assert_eq!(plural_category(loc, n), Other, "{loc} n={n}");
            }
        }
    }

    #[test]
    fn cldr_plural_family_other_only() {
        // No count distinction — every n is other (incl. 1).
        for loc in ["zh", "ja", "ko", "vi", "th", "id"] {
            for n in [0, 1, 2, 5, 11, 100] {
                assert_eq!(plural_category(loc, n), Other, "{loc} n={n}");
            }
        }
    }

    #[test]
    fn cldr_plural_ru_uk_one_few_many() {
        use PluralCategory::One;
        // Pinned to CLDR ru/uk cardinal examples (integer scope; other is
        // fraction-only and unreachable here).
        for loc in ["ru", "uk"] {
            // one: n%10=1 and n%100≠11 (1, 21, 31, 101; NOT 11)
            for n in [1, 21, 31, 101, 1001] {
                assert_eq!(plural_category(loc, n), One, "{loc} one n={n}");
            }
            // few: n%10=2..4 and n%100∉12..14 (2~4, 22~24, 102~104)
            for n in [2, 3, 4, 22, 24, 104] {
                assert_eq!(plural_category(loc, n), Few, "{loc} few n={n}");
            }
            // many: n%10=0, or n%10=5..9, or n%100=11..14 (0,5~9,11~14,25~29,111)
            for n in [0, 5, 9, 11, 12, 13, 14, 25, 100, 111] {
                assert_eq!(plural_category(loc, n), Many, "{loc} many n={n}");
            }
        }
    }

    #[test]
    fn cldr_plural_pl_differs_from_ru_at_teens_and_ones() {
        use PluralCategory::One;
        // pl: one is ONLY n=1 (not 21/31 — that's where it diverges from ru).
        assert_eq!(plural_category("pl", 1), One);
        assert_eq!(plural_category("pl", 21), Many, "pl 21 is many, not one (≠ ru)");
        // few: n%10=2..4 and n%100∉12..14
        for n in [2, 3, 4, 22, 23, 24] {
            assert_eq!(plural_category("pl", n), Few, "pl few n={n}");
        }
        // many: everything else (0, 5~21, 25, teens…)
        for n in [0, 5, 11, 12, 14, 25, 111] {
            assert_eq!(plural_category("pl", n), Many, "pl many n={n}");
        }
    }

    #[test]
    fn cldr_plural_cs_and_ro() {
        use PluralCategory::One;
        // cs: one⇔1, few⇔2..4, else other (many is fraction-only).
        assert_eq!(plural_category("cs", 1), One);
        for n in [2, 3, 4] {
            assert_eq!(plural_category("cs", n), Few, "cs few n={n}");
        }
        for n in [0, 5, 11, 22, 100] {
            assert_eq!(plural_category("cs", n), Other, "cs other n={n}");
        }
        // ro: one⇔1, few⇔n=0 or n%100∈1..19, else other.
        assert_eq!(plural_category("ro", 1), One);
        for n in [0, 2, 12, 19, 101, 119] {
            assert_eq!(plural_category("ro", n), Few, "ro few n={n}");
        }
        for n in [20, 21, 99, 100, 120] {
            assert_eq!(plural_category("ro", n), Other, "ro other n={n}");
        }
    }

    #[test]
    fn unknown_locale_falls_back_to_en_rule() {
        // Documented fallback (not silent): an un-modeled locale uses en's rule.
        assert_eq!(plural_category("zz", 1), PluralCategory::One);
        assert_eq!(plural_category("zz", 5), Other);
    }

    // -- P4: the embedded overlay catalogs (loader) ------------------------

    #[test]
    fn embedded_locales_have_no_orphan_keys_and_matching_shape() {
        // Subset-VALIDITY, not completeness: an overlay may be partial (missing
        // keys fall back to `en` by design — the "partial → English" policy).
        // But every key it DOES define must exist in `en` (else it's a
        // typo/orphan that silently never renders), and its Simple/Plural shape
        // must match `en` so the selector behaves. The i18n analog of theming's
        // key-parity test, deliberately weakened: a missing string is a safe en
        // fallback; a missing color is a broken render.
        for loc in EMBEDDED_LOCALES {
            for (key, msg) in loc.entries {
                let en_msg = en_map().get(key).copied().unwrap_or_else(|| {
                    panic!(
                        "overlay locale '{}' defines key '{key}' not in the en \
                         base catalog (orphan/typo)",
                        loc.id
                    )
                });
                assert_eq!(
                    matches!(en_msg, Message::Plural(_)),
                    matches!(msg, Message::Plural(_)),
                    "overlay '{}' key '{key}': Simple/Plural shape differs from en",
                    loc.id
                );
            }
        }
    }

    #[test]
    fn overlay_locale_is_consulted() {
        // Each overlay Simple entry must resolve to ITS OWN template through the
        // full `t()` path — proves `catalog_entry` consults the overlay, not en.
        for loc in EMBEDDED_LOCALES {
            for (key, msg) in loc.entries {
                if let Message::Simple(tpl) = msg {
                    set_active(loc.id);
                    assert_eq!(
                        t(key, &[]),
                        render_template(tpl, &[], false),
                        "overlay '{}' key '{key}' must resolve to its own template",
                        loc.id
                    );
                }
            }
        }
        set_active("en");
    }

    #[test]
    fn overlay_ar_plural_selects_distinct_forms() {
        // The ar worst case, integrated: Arabic peer.count carries all six CLDR
        // forms, and the selector must pick DISTINCT templates across categories
        // *through the overlay* (few ≠ many ≠ other). Guards the plural × overlay
        // × selector wiring. Skipped on a lean en-only build (no ar overlay →
        // en's one/other fallback can't distinguish the categories).
        if !EMBEDDED_LOCALES.iter().any(|l| l.id == "ar") {
            return;
        }
        set_active("ar");
        let few = t_plural("peer.count", 3, &[("n", "3")]); // n%100=3 → few
        let many = t_plural("peer.count", 11, &[("n", "11")]); // n%100=11 → many
        let other = t_plural("peer.count", 100, &[("n", "100")]); // → other
        set_active("en");
        assert_ne!(few, many, "ar few vs many must select different forms");
        assert_ne!(many, other, "ar many vs other must select different forms");
        assert!(few.contains('3'), "the count arg must render: {few:?}");
    }

    #[test]
    fn window_title_maps_and_falls_back() {
        set_active("en");
        assert_eq!(window_title("File Transfer"), "File Transfer");
        // The type key stays `System Overview` (saved layouts); the title is Peer Network (12-21 (i); My Peers before it, `B-422`).
        assert_eq!(window_title("System Overview"), "Peer Network");
        // An unkeyed name renders verbatim — never a raw `window.<slug>` key.
        let unknown = window_title("Totally Unknown Window");
        assert_eq!(unknown, "Totally Unknown Window");
        assert!(!unknown.starts_with("window."), "raw key leaked: {unknown}");
    }

    #[test]
    fn every_registered_window_has_a_title_key() {
        // Parity guard: adding a window without a `window.<slug>` en key would
        // silently fall back to the verbatim name (untranslatable). Catch it.
        for wt in crate::shell::windowing::window_registry::standard_window_types() {
            let key = format!("window.{}", window_slug(wt.name));
            assert!(
                en_map().contains_key(key.as_str()),
                "window '{}' has no '{key}' key in the EN catalog",
                wt.name
            );
        }
    }

    #[test]
    fn plural_forms_cover_every_category_the_selector_can_produce() {
        // `tools/i18n_locale_check.py` checks that a locale's plural keys agree
        // with **its own `peer.count`** — self-referential, the same shape as
        // the `es`-as-reference bug. If `peer.count` itself carries the wrong
        // category set for a locale, every other plural key agrees with the
        // wrong set and the gate reports clean. The non-circular reference is
        // the CLDR-pinned selector itself.
        //
        // A gap is not a crash: `plural_render` degrades cat -> Other -> first
        // form. It renders the WRONG grammatical form silently, which is
        // exactly the kind of thing no reviewer notices and no test catches.
        for loc in EMBEDDED_LOCALES {
            // Categories actually reachable for integer counts. 0..=200 covers
            // every modulo-100 branch (ar's 3..10 / 11..99, the Slavic
            // 12..14 exclusions, ro's 1..19).
            let mut reachable: Vec<PluralCategory> = Vec::new();
            for n in 0..=200 {
                let c = plural_category(loc.id, n);
                if !reachable.contains(&c) {
                    reachable.push(c);
                }
            }

            for (key, msg) in loc.entries {
                let Message::Plural(forms) = msg else {
                    continue;
                };
                let have: Vec<PluralCategory> = forms.iter().map(|(c, _)| *c).collect();
                let missing: Vec<_> =
                    reachable.iter().filter(|c| !have.contains(c)).collect();
                assert!(
                    missing.is_empty(),
                    "locale '{}' key '{key}': no form for {missing:?}, which the \
                     CLDR selector produces for some count — renders the wrong \
                     grammatical form via the Other fallback. Has {have:?}",
                    loc.id
                );
                let dead: Vec<_> =
                    have.iter().filter(|c| !reachable.contains(c)).collect();
                assert!(
                    dead.is_empty(),
                    "locale '{}' key '{key}': form(s) {dead:?} can never be \
                     selected for an integer count — dead translation. \
                     Reachable: {reachable:?}",
                    loc.id
                );
            }
        }
    }

    #[test]
    fn every_embedded_locale_is_pickable_and_dir_is_right() {
        // A catalog that ships without a LOCALES row is embedded but
        // unreachable — the user can never select it. The reverse (a roster row
        // with no catalog) silently renders English for that language.
        for loc in EMBEDDED_LOCALES {
            let row = locale(loc.id).unwrap_or_else(|| {
                panic!(
                    "embedded catalog '{}' has no LOCALES row — it ships in the \
                     binary but cannot be selected in Settings",
                    loc.id
                )
            });
            assert!(!row.pseudo, "'{}' is a real catalog, not a pseudo-locale", loc.id);
        }
        // The four RTL languages, and only those, carry dir=rtl.
        const RTL: [&str; 4] = ["ar", "he", "fa", "ur"];
        for row in LOCALES {
            let want = if RTL.contains(&row.id) || row.pseudo { "rtl" } else { "ltr" };
            assert_eq!(
                row.dir, want,
                "locale '{}' has dir={} — expected {want}",
                row.id, row.dir
            );
        }
    }

    #[test]
    fn every_window_title_key_has_a_registered_window() {
        // The reverse of `every_registered_window_has_a_title_key`, and the
        // direction nothing covered: renaming or removing a window leaves its
        // old `window.<slug>` key behind, rendering nowhere while all 30
        // overlays still carry a translation for it. Neither the catalog gate
        // (which compares overlays to EN) nor the prose scanner can see that —
        // the key exists and is "referenced" by the `format!("window.{}")`
        // lookup, so it looks live from every angle except this one.
        let registered: std::collections::HashSet<String> =
            crate::shell::windowing::window_registry::standard_window_types()
                .iter()
                .map(|wt| window_slug(wt.name))
                .collect();
        for (key, _) in EN {
            let Some(slug) = key.strip_prefix("window.") else {
                continue;
            };
            // `window.count` is the open-window plural, not a title.
            if slug == "count" {
                continue;
            }
            assert!(
                registered.contains(slug),
                "EN key '{key}' has no registered window — a stale title key \
                 from a rename/removal, still translated in all 30 overlays"
            );
        }
    }

    /// ⭐ **Both directions on the windowing-mode picker's keys**, and it is the
    /// enforcement point `tools/i18n_callsite_check.py` cannot be: a mode's
    /// label and description are reached through
    /// `WindowingMode::{label_key, description_key}`, so the key is a *value*
    /// and no literal-scanning gate sees it.
    ///
    /// - a mode whose key is absent from EN renders the raw key on screen (D13);
    /// - an EN `settings.windowing_mode.*_desc` with no mode behind it is a
    ///   stale string translated into all 30 overlays, rendering nowhere —
    ///   the exact shape `every_window_title_key_has_a_registered_window`
    ///   exists for, one surface over.
    #[test]
    fn every_windowing_mode_has_a_label_and_a_description_and_no_key_is_orphaned() {
        let present: std::collections::HashSet<&str> = EN.iter().map(|(k, _)| *k).collect();
        let mut wanted = std::collections::HashSet::new();
        for m in crate::shell::windowing::windowing_mode::WindowingMode::ALL {
            for key in [m.label_key(), m.description_key()] {
                assert!(present.contains(key), "{m:?}: EN has no '{key}'");
                assert!(wanted.insert(key), "two modes share the key '{key}'");
            }
        }
        // Everything under the prefix is a per-mode string EXCEPT these three,
        // which are about the group. Spelled as an exception list rather than a
        // pattern so that a key invented for a *fourth* group-level purpose has
        // to be declared here — the alternative (match `_desc` only) is a gate
        // that misses exactly the debris it is for, which is how the four
        // `slots_help_*` lines could have outlived the control that read them.
        const GROUP_KEYS: [&str; 3] = [
            "settings.windowing_mode",
            "settings.windowing_mode.hint",
            "settings.windowing_mode.narrow_override",
        ];
        for (key, _) in EN {
            if !key.starts_with("settings.windowing_mode") || GROUP_KEYS.contains(key) {
                continue;
            }
            assert!(
                wanted.contains(key),
                "EN key '{key}' belongs to no windowing mode — a stale picker string, \
                 still translated in all 30 overlays"
            );
        }
    }

    #[test]
    fn overlay_missing_key_falls_back_to_en() {
        // The user's "partial → English" policy: a key an overlay lacks renders
        // the `en` template verbatim (not the raw key, not a blank).
        for loc in EMBEDDED_LOCALES {
            let overlay: std::collections::HashSet<&str> =
                loc.entries.iter().map(|(k, _)| *k).collect();
            let fallback_key = EN
                .iter()
                .filter(|(k, m)| matches!(m, Message::Simple(_)) && !overlay.contains(k))
                .map(|(k, _)| *k)
                .next();
            if let Some(key) = fallback_key {
                set_active(loc.id);
                let via_locale = t(key, &[]);
                set_active("en");
                let via_en = t(key, &[]);
                assert_eq!(
                    via_locale, via_en,
                    "overlay '{}' lacks '{key}' → must render the en fallback verbatim",
                    loc.id
                );
            }
        }
        set_active("en");
    }

    #[test]
    fn apply_bumps_locale_generation() {
        let before = locale_generation();
        apply("en-XA");
        assert!(locale_generation() > before, "apply must advance the generation");
        assert_eq!(active_id(), "en-XA");
        apply("en"); // restore for other tests on this thread
    }
}
