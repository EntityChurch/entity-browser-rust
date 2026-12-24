//! `windowing_mode` — how the window area arranges its windows.
//!
//! One scrolling column was the only answer this shell ever had. It is the right
//! answer on a phone and the wrong one on a desktop, where the ask is *"let me
//! see the file transfer, the chat and the peer connections at once instead of
//! jumping around"*.
//!
//! **This module is pure.** No DOM, no peer, no tree — a mode, a decision
//! function, and the two encodings it needs. Everything that touches the screen
//! lives in `crate::shell::dom` and reads [`effective`]. That split is deliberate: the
//! only logic with a wrong answer is the mode decision, and it is the half that
//! runs under `make test`.
//!
//! ## The mode is a PREFERENCE, not a instruction
//!
//! [`effective`] is the whole reason this module exists rather than a bare enum
//! on the settings struct. A stored `Desktop` on a 390 px phone is a surface
//! nobody can use — a taskbar and a single full-bleed window on a screen that
//! fits one window anyway, minus the scrolling that made it work. So the stored
//! value is what the person *asked for* and [`effective`] is what they *get*,
//! and the narrow-screen override is not a setting anybody can switch off.
//!
//! `DESIGN-2026-10-25-a-WINDOWING-MODES-…` is the design; the prior-art read is
//! `RESEARCH-2026-10-25-a-TILING-PRIOR-ART-…`.

use crate::shell::windowing::window::WindowId;

/// What the window area does with its children — **the layout axis.**
///
/// ⭐ **One of the two axes a "mode" is made of** (`DESIGN-2026-10-26-b` §4.3,
/// §5.2). Before this split, `data-mode` carried both facts at once and the
/// stylesheet paid for it: **seven doubled selector groups**, every one of them
/// spelling `[data-mode="desktop"], [data-mode="tiled"]` because the rule was
/// really about the *bar* and not about the layout. Separating them turned
/// those seven pairs into seven single rules — the refactor **removes**
/// duplication rather than adding an abstraction.
///
/// It is also the prerequisite for a presentation that varies **per desk**
/// while the bar stays put: the thing that makes "mode included, fully per
/// desk" cheap instead of disorienting is that the furniture does not morph
/// underneath you.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layout {
    /// One scrolling column, newest at the top.
    Scroll,
    /// One scrolling **row** — every window full height, side by side, newest
    /// at the leading edge, and the surface scrolls sideways.
    ///
    /// ⭐ The same fact as [`Scroll`](Self::Scroll) on the other axis, which is
    /// why it is a sibling value and not a second mechanism:
    /// [`crate::shell::windowing::parcel::Presentation`] already names exactly this pair
    /// (`Row` / `Column`), and the renderer's only contribution to either is a
    /// `flex-direction` plus which overflow scrolls.
    ///
    /// ⚠ **Not a tiling mode.** A window keeps a readable width and the row
    /// runs off the edge — niri/PaperWM's answer, where every tiling WM's
    /// answer is to make all the windows narrower. That is the whole reason to
    /// have it beside `Parcel` rather than instead of a preset.
    Row,
    /// One window fills the surface; the rest are hidden (i3 calls this
    /// `tabbed`/`stacked`).
    Solo,
    /// The surface is divided into slots and the windows are in them
    /// ([`crate::shell::windowing::parcel`], [`crate::shell::windowing::desk`]).
    Parcel,
}

impl Layout {
    /// Stable key — the `data-layout` attribute. Never translated.
    pub fn key(self) -> &'static str {
        match self {
            Layout::Scroll => "scroll",
            Layout::Row => "row",
            Layout::Solo => "solo",
            Layout::Parcel => "parcel",
        }
    }
}

/// Where the shell's furniture is — **the bar axis.**
///
/// The other half of the split above. `RESEARCH-2026-10-26-a` §2.1's finding
/// was that *chrome is not part of a layout*; this is that finding with its
/// vocabulary corrected, because ⛔ **`chrome` was already taken** —
/// `BootSurface::Chrome`, `ENTITY_STARTUP_SURFACE=chrome` and the `?chrome=1`
/// operator escape are a documented, persisted, operator-typed value on a
/// different axis (`DESIGN-2026-10-26-b` §3). `shell bar` names what actually
/// varies, in the words already on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellBar {
    /// The command palette is a left sidebar, always open.
    Side,
    /// A taskbar along the bottom, and the palette becomes a start menu over
    /// it. One menu reached a different way — not a second menu.
    Task,
}

impl ShellBar {
    /// Stable key — the `data-bar` attribute. Never translated.
    pub fn key(self) -> &'static str {
        match self {
            ShellBar::Side => "side",
            ShellBar::Task => "task",
        }
    }
}

/// What happens to a window the surface has no room for — **the overflow
/// axis**, and the third one.
///
/// ⭐ It names the third line of `DESIGN-2026-10-26-b` §2.3's decision function
/// (`crate::shell::windowing::desks`), which is the only thing that differs between *Tiled with
/// slots* and *Desks*: fill a slot, divide one, and then either **bench** the
/// displaced window in the taskbar or give the new one **a desk of its own**.
///
/// ⚠ **Why an axis rather than a predicate on the mode.** Two reasons, and the
/// first is a gate: `every_mode_is_a_distinct_combination_of_axis_values` exists
/// because two modes resolving to the same axes means one of them is
/// unreachable on screen while still being pickable in Settings — and `Tiled`
/// and `Desks` are the same `(Layout::Parcel, ShellBar::Task)` pair. The second
/// is that the desk strip is a piece of furniture the stylesheet has to select
/// on, so the fact has to reach the DOM as an attribute either way.
///
/// ⚠ It only *varies* under [`Layout::Parcel`] today — the scrolling layouts
/// never run out of room and `Solo` hides everything but one window anyway — so
/// the other modes declare [`Overflow::Park`] as the honest "nothing overflows
/// here" value rather than a fourth variant meaning *not applicable*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overflow {
    /// The displaced window waits in the taskbar, visibly, and comes back when
    /// a slot frees up or you click it. One surface, one desk.
    Park,
    /// A new desk is created for the window, and **the view follows it there**
    /// (§1.7). Nothing is ever benched, because there is always somewhere else.
    Desk,
}

impl Overflow {
    /// Stable key — the `data-overflow` attribute. Never translated.
    pub fn key(self) -> &'static str {
        match self {
            Overflow::Park => "park",
            Overflow::Desk => "desk",
        }
    }
}

/// How the window area arranges its windows.
///
/// ⚠ **This is a NAMED COMPOSITION of the three axes above, not a fourth
/// fact.** Each variant is exactly one `(Layout, ShellBar, Overflow)` triple
/// ([`Self::layout`], [`Self::bar`], [`Self::overflow`]), and it survives as an
/// enum because it is what the person picks in Settings and what one stored key
/// round-trips through. ⭐ The third axis arrived with *Desks*, which is
/// `Tiled`'s own `(Parcel, Task)` pair differing in exactly one thing: what
/// happens when there is no room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowingMode {
    /// One scrolling column, newest at the top. The original surface, and the
    /// only one that works on a narrow screen.
    #[default]
    Stack,
    /// One scrolling **row**: every window full height, side by side, and the
    /// surface scrolls sideways. The operator asked for it beside the column —
    /// *"we may as well do a scrolling rows"* — and it is the layout a wide
    /// screen wants when `Stack` wastes 70% of the width on margin.
    ///
    /// ⚠ **Named in the same shape as `Stack`'s label, deliberately.** On
    /// screen these two are *Scrolling column* and *Scrolling row*, and the
    /// near-collision with the tile arrangements (*Columns*, *Rows*) is one the
    /// shipped vocabulary already carries for the column — the same word, the
    /// same two controls, and it has not confused anybody in use. Symmetry with
    /// what shipped beats a new noun invented to dodge half of a collision.
    Rows,
    /// One window fills the surface; the rest are hidden and reachable from a
    /// taskbar. **Not floating windows** — nothing overlaps, so there is no
    /// position and no stacking order to keep.
    ///
    /// ⚠ **Called `Solo` and not `Desktop`, deliberately** (renamed
    /// 2026-10-26). `desk` is now a type in this app ([`crate::shell::windowing::desk::Desk`])
    /// and `desktop` was two keystrokes from it in every identifier —
    /// `DESIGN-2026-10-26-b` §3 flagged the collision before it was written,
    /// and `Desk::focus` (a slot) sitting beside `SoloFocus` (a window) made
    /// it real within one increment. **The stored key is still `"desktop"`**:
    /// it is in persisted settings entities that older builds wrote, and a
    /// durable key is a contract, not a name.
    Solo,
    /// Every open window visible at once, the surface divided into slots —
    /// either by a named arrangement ([`crate::shell::windowing::tiling::TilePreset`]) or by the
    /// operator's own splits ([`crate::shell::windowing::desk::Desk`]). Also not floating: the
    /// tiles are computed, so there is still no position to drag and no
    /// stacking order to keep.
    ///
    /// One desk. A window with nowhere left to go waits in the taskbar
    /// ([`Overflow::Park`]).
    Tiled,
    /// ⭐ **The same slots, but the surface is one of SEVERAL desks**, and a
    /// window with nowhere to go gets a desk of its own instead of a seat on
    /// the bench ([`Overflow::Desk`]).
    ///
    /// *"Desks would fill, otherwise new windows go to new desks, and new desks
    /// are one-to-one with windows"* — which an unparcelled desk gives for free,
    /// because it has exactly one slot. Parcel a desk and it holds as many
    /// windows as it has places before anything overflows.
    Desks,
}

/// Widths at or below this get [`WindowingMode::Stack`] whatever is stored.
///
/// **Must stay equal to the `@media (max-width: 768px)` breakpoint in
/// [`crate::shell::dom::style`]** — the stylesheet's mobile block already re-lays the
/// palette at that width, and a mode that disagreed with it would produce a
/// surface neither half designed. There is no way to assert the two agree from
/// Rust (the stylesheet is one string), so they are held together by this
/// sentence and by `the_breakpoint_matches_the_stylesheet`.
pub const NARROW_MAX_PX: u32 = 768;

/// ⭐ S9 (`REFERENCE-UI-DESIGN`): below this WINDOW width a component answers
/// narrow — a table stacks as cards, a file list drops its Kind column and puts
/// its actions on their own line. A different question from [`NARROW_MAX_PX`]
/// (the SCREEN width that forces Stack): a window is narrow in a column on a
/// laptop too. Every `@container` rule in `dom/style.rs` uses it;
/// `the_narrow_token_is_the_only_container_width` holds them together.
pub const NARROW_CONTENT_PX: u32 = 560;

impl WindowingMode {
    /// Stable key — what the settings entity stores. Never translated.
    ///
    /// ⚠ **`"desktop"` is [`WindowingMode::Solo`]'s key and must stay that
    /// way**: it is written into persisted settings entities, so changing it
    /// would silently demote every existing profile to `Stack` on the next
    /// boot (`from_key`'s fallback). The variant was renamed; the contract was
    /// not.
    pub fn key(self) -> &'static str {
        match self {
            WindowingMode::Stack => "stack",
            WindowingMode::Rows => "rows",
            WindowingMode::Solo => "desktop",
            WindowingMode::Tiled => "tiled",
            WindowingMode::Desks => "desks",
        }
    }

    /// Parse a stored key. An unknown value is [`WindowingMode::Stack`], not an
    /// error: this reads a persisted entity that an older or newer build wrote,
    /// and the safe direction is the mode that always works.
    pub fn from_key(key: &str) -> WindowingMode {
        match key {
            "rows" => WindowingMode::Rows,
            "desktop" => WindowingMode::Solo,
            "tiled" => WindowingMode::Tiled,
            "desks" => WindowingMode::Desks,
            _ => WindowingMode::Stack,
        }
    }

    /// ⭐ **The mode a profile that never chose one gets, by host** (`B-474`, the operator 12-23: *"desktop apps
    /// default to the desk interface"*): the desktop app (Tauri) opens on [`Desks`](Self::Desks) — taskbar, start
    /// menu, desks of slots — and a browser on [`Stack`](Self::Stack). Still a preference: [`effective`] narrows
    /// either on a small screen, and a stored choice always wins.
    pub fn default_for(desktop_app: bool) -> WindowingMode {
        if desktop_app {
            WindowingMode::Desks
        } else {
            WindowingMode::Stack
        }
    }

    /// Every mode, in the order the settings control offers them.
    pub const ALL: [WindowingMode; 5] = [
        WindowingMode::Stack,
        WindowingMode::Rows,
        WindowingMode::Solo,
        WindowingMode::Tiled,
        WindowingMode::Desks,
    ];

    /// The i18n key for this mode's label in the settings control.
    pub fn label_key(self) -> &'static str {
        match self {
            WindowingMode::Stack => "settings.windowing_mode.stack",
            WindowingMode::Rows => "settings.windowing_mode.rows",
            WindowingMode::Solo => "settings.windowing_mode.desktop",
            WindowingMode::Tiled => "settings.windowing_mode.tiled",
            WindowingMode::Desks => "settings.windowing_mode.desks",
        }
    }

    /// The i18n key for this mode's **one-line description** — what picking it
    /// gets you, shown with its label in the picker.
    ///
    /// ⭐ **This replaced a constant block, and the operator's objection to that
    /// block is the whole reason it exists**: a collapsed *"How slots work"* sat
    /// under the picker in every mode, and — *"how slots work is irrelevant if
    /// I'm using a scrolling column, so why would we have it there? We really
    /// just want it for all the different window types."* Right on the merits.
    /// Help that is true of **one** option belongs on that option, and an
    /// option with no description is the one nobody can choose between.
    ///
    /// ⇒ So the answer to *"when does a new window fill a slot and when does it
    /// divide one"* is the **tiled** row's own description, where it is read by
    /// somebody deciding to switch, and the other modes say what they are in
    /// the same breath instead of being silent beside it.
    pub fn description_key(self) -> &'static str {
        match self {
            WindowingMode::Stack => "settings.windowing_mode.stack_desc",
            WindowingMode::Rows => "settings.windowing_mode.rows_desc",
            WindowingMode::Solo => "settings.windowing_mode.desktop_desc",
            WindowingMode::Tiled => "settings.windowing_mode.tiled_desc",
            WindowingMode::Desks => "settings.windowing_mode.desks_desc",
        }
    }

    /// Which layout axis this mode is. See [`Layout`].
    pub fn layout(self) -> Layout {
        match self {
            WindowingMode::Stack => Layout::Scroll,
            WindowingMode::Rows => Layout::Row,
            WindowingMode::Solo => Layout::Solo,
            WindowingMode::Tiled | WindowingMode::Desks => Layout::Parcel,
        }
    }

    /// Which overflow axis this mode is. See [`Overflow`].
    pub fn overflow(self) -> Overflow {
        match self {
            WindowingMode::Desks => Overflow::Desk,
            // ⚠ Not "not applicable" — `Park` is what these layouts do with a
            // window they cannot show, and two of them never reach that state
            // at all. See `Overflow`'s note on why there is no fourth variant.
            WindowingMode::Stack
            | WindowingMode::Rows
            | WindowingMode::Solo
            | WindowingMode::Tiled => Overflow::Park,
        }
    }

    /// May this mode create desks? The question the renderer's bar asks, and
    /// the one `crate::shell::windowing::desks` takes as policy.
    pub fn desks_enabled(self) -> bool {
        self.overflow() == Overflow::Desk
    }

    /// Which bar axis this mode is. See [`ShellBar`].
    pub fn bar(self) -> ShellBar {
        match self {
            // ⚠ The scrolling row keeps the SIDEBAR, and that is a decision
            // rather than a default: scrolling is already how you reach an
            // off-screen window there, so a taskbar would be a second answer
            // to the same question — and the palette's own Open Windows list
            // is the one the sidebar already carries.
            WindowingMode::Stack | WindowingMode::Rows => ShellBar::Side,
            WindowingMode::Solo | WindowingMode::Tiled | WindowingMode::Desks => ShellBar::Task,
        }
    }

    /// Does this mode show exactly one window at a time, hiding the rest?
    ///
    /// The question the renderer actually asks. A fourth class state
    /// (`display: none`) is driven from this, and it is phrased as a capability
    /// over the *axis* rather than `== Solo` so that adding a mode does not
    /// mean auditing every comparison against the old ones.
    pub fn one_at_a_time(self) -> bool {
        self.layout() == Layout::Solo
    }

    /// Does this mode want a taskbar? Now literally the bar axis — kept as a
    /// predicate because it reads as the question the caller is asking.
    pub fn wants_taskbar(self) -> bool {
        self.bar() == ShellBar::Task
    }

    /// Is the surface divided into slots this mode? The question the parcel
    /// reconcile asks (`crate::shell::windowing::desk`).
    pub fn parcelled(self) -> bool {
        self.layout() == Layout::Parcel
    }
}

/// What the person actually gets: the stored preference, narrowed by the
/// viewport.
///
/// `viewport_width` is CSS pixels. `None` means *we could not read it* — which
/// resolves to the stored preference rather than to [`WindowingMode::Stack`],
/// because the alternative silently demotes every desktop to the scrolling
/// column the one time `inner_width()` throws.
pub fn effective(stored: WindowingMode, viewport_width: Option<u32>) -> WindowingMode {
    match viewport_width {
        Some(px) if px <= NARROW_MAX_PX => WindowingMode::Stack,
        _ => stored,
    }
}

/// What a one-at-a-time surface is currently showing.
///
/// ⛔ **This is an enum because `Option<WindowId>` was a BUG, found in a browser
/// on the first run (2026-10-25).** `None` was spelled the same way for two
/// different facts — *nobody has picked a window yet* and *the person minimized
/// the one they had* — so the reconcile's "repair a stale pick" branch fired on
/// a deliberate minimize and re-showed the window on the very next frame.
/// Minimize was impossible, and the renderer was correct about every state it
/// could name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoloFocus {
    /// Nothing has been chosen yet — the mode was just entered, or the last
    /// window closed. The surface should adopt one.
    #[default]
    Unset,
    /// The person is deliberately looking at the desktop. **Do not adopt a
    /// window**; that is the whole difference from [`Self::Unset`].
    Backdrop,
    /// This window fills the surface.
    Window(WindowId),
}

impl SoloFocus {
    /// The window on screen, if any.
    pub fn window(self) -> Option<WindowId> {
        match self {
            SoloFocus::Window(id) => Some(id),
            _ => None,
        }
    }
}

/// Resolve what a one-at-a-time surface should show this frame.
///
/// Pure, and called once per frame from the renderer's reconcile. `open` is
/// every open window id **in spawn order, oldest first**; `maximized` is what
/// the app considers maximized, so arriving from another mode with one blown up
/// keeps looking at it.
///
/// ⚠⚠ **`open` is ORDERED and rule 3 depends on it.** This used to take an
/// unordered set and read *"the newest window"* off `.max()` of the ids, which
/// is a different window the moment the durable index re-opens a `(type, peer)`
/// pair onto its own previous id (`WindowManager::claims`) — a restored window
/// holding id 9 beat the one that had just spawned as id 2. See
/// [`crate::shell::windowing::window_order::newest`].
///
/// Four rules, in this order:
/// 0. ⭐ **a window that just opened takes focus.** Opening something is an
///    explicit act and the person expects to be looking at it. Without this,
///    every new window in desktop mode opens *hidden behind the current one* —
///    the Apps launcher spawns, nothing appears to happen, and the app looks
///    like it failed to load. Found in a browser (2026-10-25) with the frame
///    measured at 0×0 inside a `display: none` section.
/// 1. a focused window that is still open stays focused;
/// 2. **[`SoloFocus::Backdrop`] is left alone** — a deliberate minimize is
///    not a stale pick;
/// 3. anything else adopts the maximized window if it is open, else the newest
///    open window, else the backdrop.
pub fn resolve_focus(
    focus: SoloFocus,
    open: &[WindowId],
    maximized: Option<WindowId>,
    newly_opened: Option<WindowId>,
) -> SoloFocus {
    // Rule 0 beats even a deliberate backdrop: opening a window while looking
    // at the desktop should show the window, not keep the desktop.
    if let Some(id) = newly_opened.filter(|id| open.contains(id)) {
        return SoloFocus::Window(id);
    }
    if let SoloFocus::Window(id) = focus {
        if open.contains(&id) {
            return SoloFocus::Window(id);
        }
    }
    if focus == SoloFocus::Backdrop {
        return SoloFocus::Backdrop;
    }
    maximized
        .filter(|id| open.contains(id))
        .or_else(|| crate::shell::windowing::window_order::newest(open))
        .map(SoloFocus::Window)
        .unwrap_or(SoloFocus::Backdrop)
}

/// The viewport width in CSS pixels, or `None` if it cannot be read.
///
/// **The one platform-coupled function in this module, and it exists so there
/// is exactly ONE reader.** The renderer applies the mode and the settings
/// control explains it; if each measured the viewport its own way they could
/// disagree, and the person would be told they are in a mode they are not in.
///
/// `None` on a native build (there is no viewport) and `None` if `inner_width`
/// throws or is not a number — both of which [`effective`] treats as *keep the
/// stored preference*, never as *demote to `Stack`*.
pub fn viewport_width_px() -> Option<u32> {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()?.inner_width().ok()?.as_f64().map(|w| w as u32)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// The mode in force right now: the stored preference, narrowed by the real
/// viewport. The renderer and the settings control both call this.
pub fn effective_now(stored: WindowingMode) -> WindowingMode {
    effective(stored, viewport_width_px())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_app_defaults_to_desks_and_a_browser_to_the_column() {
        assert_eq!(WindowingMode::default_for(true), WindowingMode::Desks);
        assert_eq!(WindowingMode::default_for(false), WindowingMode::Stack);
        assert_eq!(WindowingMode::default_for(false), WindowingMode::default(), "a browser keeps today's surface");
        assert_eq!(effective(WindowingMode::default_for(true), Some(NARROW_MAX_PX)), WindowingMode::Stack, "narrow still wins");
    }

    #[test]
    fn a_narrow_viewport_overrides_any_stored_mode() {
        for stored in WindowingMode::ALL {
            assert_eq!(
                effective(stored, Some(390)),
                WindowingMode::Stack,
                "a phone must get the scrolling column whatever {stored:?} says"
            );
        }
    }

    /// The boundary is inclusive, and it is stated as a test because an
    /// off-by-one here is a mode flip at exactly the width where the
    /// stylesheet's mobile block also flips.
    #[test]
    fn the_breakpoint_is_inclusive_and_one_pixel_wider_is_not_narrow() {
        assert_eq!(effective(WindowingMode::Solo, Some(NARROW_MAX_PX)), WindowingMode::Stack);
        assert_eq!(
            effective(WindowingMode::Solo, Some(NARROW_MAX_PX + 1)),
            WindowingMode::Solo
        );
    }

    /// ⭐ An unreadable viewport must not demote the mode. The failure this
    /// guards is silent: every desktop quietly becomes a scrolling column and
    /// nothing reports why.
    #[test]
    fn an_unknown_viewport_keeps_the_stored_preference() {
        assert_eq!(effective(WindowingMode::Solo, None), WindowingMode::Solo);
        assert_eq!(effective(WindowingMode::Tiled, None), WindowingMode::Tiled);
    }

    #[test]
    fn a_wide_viewport_passes_the_stored_mode_through() {
        for stored in WindowingMode::ALL {
            assert_eq!(effective(stored, Some(1920)), stored);
        }
    }

    #[test]
    fn keys_round_trip_and_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for m in WindowingMode::ALL {
            assert_eq!(WindowingMode::from_key(m.key()), m, "{m:?} did not round-trip");
            assert!(seen.insert(m.key()), "duplicate key {}", m.key());
        }
    }

    /// An entity written by another build must not break this one.
    #[test]
    fn an_unknown_stored_key_falls_back_to_the_mode_that_always_works() {
        for junk in ["", "floating", "DESKTOP", "tiled ", "🪟"] {
            assert_eq!(
                WindowingMode::from_key(junk),
                WindowingMode::Stack,
                "{junk:?} should have fallen back"
            );
        }
    }

    // -- SoloFocus: the bug a browser found, and the rules around it ----

    /// ⭐⭐ THE REGRESSION. A deliberate minimize must survive the next frame.
    /// With `Option<WindowId>` this re-showed the window immediately, because
    /// "minimized" and "nothing picked yet" were the same value.
    #[test]
    fn a_deliberate_minimize_is_not_a_stale_pick() {
        let after = resolve_focus(SoloFocus::Backdrop, &[1, 2, 3], Some(2), None);
        assert_eq!(
            after,
            SoloFocus::Backdrop,
            "minimizing must show the desktop even with windows open and one maximized"
        );
    }

    #[test]
    fn a_focused_window_that_is_still_open_stays_focused() {
        assert_eq!(
            resolve_focus(SoloFocus::Window(2), &[1, 2, 3], Some(1), None),
            SoloFocus::Window(2),
            "a live pick must beat the app's maximized window"
        );
    }

    /// The other half of the same repair: a pick that pointed at a window
    /// which has since been CLOSED must not leave the surface blank.
    #[test]
    fn a_focus_on_a_closed_window_adopts_another() {
        assert_eq!(resolve_focus(SoloFocus::Window(9), &[1, 2], None, None), SoloFocus::Window(2));
    }

    #[test]
    fn entering_the_mode_adopts_the_maximized_window_then_the_newest() {
        // Arriving with one blown up keeps looking at it.
        assert_eq!(resolve_focus(SoloFocus::Unset, &[1, 2, 3], Some(1), None), SoloFocus::Window(1));
        // A maximized window that is not open is ignored.
        assert_eq!(resolve_focus(SoloFocus::Unset, &[1, 2], Some(7), None), SoloFocus::Window(2));
        // Otherwise the newest — **the LAST in spawn order**, which is the
        // list's own order and not the highest id.
        assert_eq!(resolve_focus(SoloFocus::Unset, &[1, 2, 3], None, None), SoloFocus::Window(3));
    }

    /// ⭐⭐ **The id-is-not-a-spawn-counter regression.** A restored window
    /// carries its previous id, so `[9, 2]` is *window 9 was restored, then
    /// window 2 opened* — and `.max()` answered 9. Nothing on screen would say
    /// why the surface adopted the older window.
    #[test]
    fn the_newest_window_is_the_last_one_opened_not_the_highest_id() {
        assert_eq!(resolve_focus(SoloFocus::Unset, &[9, 2], None, None), SoloFocus::Window(2));
    }

    #[test]
    fn with_nothing_open_the_surface_is_the_backdrop() {
        for f in [SoloFocus::Unset, SoloFocus::Backdrop, SoloFocus::Window(1)] {
            assert_eq!(resolve_focus(f, &[], Some(1), None), SoloFocus::Backdrop, "{f:?}");
        }
    }

    /// Resolving twice must not drift — the renderer calls this every frame.
    #[test]
    fn resolve_is_idempotent() {
        for f in [SoloFocus::Unset, SoloFocus::Backdrop, SoloFocus::Window(2), SoloFocus::Window(9)] {
            let once = resolve_focus(f, &[1, 2], Some(1), None);
            assert_eq!(resolve_focus(once, &[1, 2], Some(1), None), once, "drifted from {f:?}");
        }
    }

    /// ⭐ RULE 0. A window that just opened takes focus — without it, every
    /// new window in desktop mode opens hidden behind the current one and the
    /// app inside it measures 0x0, which is indistinguishable from "the app
    /// failed to load".
    #[test]
    fn a_newly_opened_window_takes_focus() {
        assert_eq!(
            resolve_focus(SoloFocus::Window(1), &[1, 2], Some(1), Some(2)),
            SoloFocus::Window(2),
            "opening a window must show it, not leave it behind the current one"
        );
    }

    /// …and it beats a deliberate backdrop: opening something while looking at
    /// the desktop should show the thing you opened.
    #[test]
    fn opening_a_window_from_the_backdrop_shows_it() {
        assert_eq!(
            resolve_focus(SoloFocus::Backdrop, &[1, 2], None, Some(2)),
            SoloFocus::Window(2)
        );
    }

    /// A `newly_opened` that is not actually open is ignored rather than
    /// blanking the surface — the renderer diffs id sets and a race there must
    /// not be able to hide everything.
    #[test]
    fn a_bogus_newly_opened_id_is_ignored() {
        assert_eq!(
            resolve_focus(SoloFocus::Window(1), &[1, 2], None, Some(99)),
            SoloFocus::Window(1)
        );
    }

    #[test]
    fn only_a_focused_window_puts_one_on_screen() {
        assert_eq!(SoloFocus::Window(4).window(), Some(4));
        assert_eq!(SoloFocus::Backdrop.window(), None);
        assert_eq!(SoloFocus::Unset.window(), None);
    }

    #[test]
    fn the_default_is_todays_behaviour() {
        assert_eq!(WindowingMode::default(), WindowingMode::Stack);
    }

    /// The constant and the stylesheet's `@media (max-width: 768px)` are one
    /// decision in two files and no compiler checks it. This reads the
    /// stylesheet and fails if the number moved on one side only.
    ///
    /// ⚠ **Reads the SOURCE, not the constant** — `crate::shell::dom` is
    /// `#[cfg(target_arch = "wasm32")]`, so a gate that referenced
    /// `DOM_STYLES` would compile to nothing in `make test` and report green
    /// without ever running. `include_str!` is resolved by the compiler on
    /// every target, which is the same reason `app_reach` reads its pinned
    /// policy that way.
    /// ⭐ S9 (`B-239`): ONE narrow width for every component. Before it there
    /// were three (`@media 768`, `@media 640`, `@container 560`), and a fourth
    /// would have arrived with the next window. Every `@container (max-width:
    /// …)` in `dom/style.rs` must be [`NARROW_CONTENT_PX`]. Source-read for
    /// the reason the test below gives (`dom` is wasm-only).
    #[test]
    fn the_narrow_token_is_the_only_container_width() {
        let css = include_str!("../dom/style.rs");
        let widths: Vec<&str> = css
            .match_indices("@container (max-width: ")
            .map(|(i, m)| css[i + m.len()..].split(')').next().unwrap_or(""))
            .collect();
        assert!(!widths.is_empty(), "no @container rule in style.rs — the narrow layout is gone");
        for w in &widths {
            assert_eq!(
                *w, "NARROW_CONTENT",
                "a container rule at {w} — S9 has ONE narrow width: write `NARROW_CONTENT`, which \
                 `style::styles()` fills from NARROW_CONTENT_PX ({NARROW_CONTENT_PX}px)"
            );
        }
        assert!(css.contains("NARROW_CONTENT_PX"), "style::styles() no longer fills the token from the constant");
        // A container query reads the nearest container; a component that
        // stacks must BE one, or it answers whatever ancestor happens to be.
        for c in [".eb-table-wrap { container-type: inline-size; }", ".fm-list-wrap { container-type: inline-size;"] {
            assert!(css.contains(c), "style.rs lost `{c}` — that component no longer answers its own width");
        }
        // ⭐ Every window is one, so a window's layout answers the window
        // (`B-239`: the Entity Tree's stacking lived only in the screen-width
        // `@media` block, and a 360px window kept its Inspector 177px outside).
        let window_content = css.split(".window-content {").nth(1).and_then(|b| b.split('}').next()).unwrap_or("");
        assert!(window_content.contains("container-type: inline-size;"), "`.window-content` is no longer a container");
        assert!(!window_content.contains("overflow-wrap: anywhere"),
            "`.window-content` carries `overflow-wrap: anywhere` again — it lets every column be squeezed to one letter");

        // The site renderer carries its own sheet (it also mounts outside the
        // shadow root), so the same one width is checked there by name.
        let site = include_str!("../dom/content_site.rs");
        assert!(!site.contains("@media (max-width:"),
            "content_site.rs went back to a screen-width rule — a site in a narrow window is not narrow to it");
        let site_widths: Vec<&str> = site
            .match_indices("@container (max-width:")
            .map(|(i, m)| site[i + m.len()..].split(')').next().unwrap_or(""))
            .collect();
        assert!(!site_widths.is_empty(), "the site renderer has no narrow layout");
        assert!(site_widths.iter().all(|w| *w == "NARROW_CONTENT"), "a site container rule with its own width: {site_widths:?}");
        assert!(site.contains("container-type:inline-size;"), "the site wrapper is no longer a container");
    }

    #[test]
    fn the_breakpoint_matches_the_stylesheet() {
        let css = include_str!("../dom/style.rs");
        let needle = format!("max-width: {NARROW_MAX_PX}px");
        assert!(
            css.contains(&needle),
            "NARROW_MAX_PX is {NARROW_MAX_PX} but dom/style.rs has no `{needle}` — the mode \
             override and the mobile stylesheet have to flip at the same width"
        );
    }

    #[test]
    fn only_desktop_shows_one_window_at_a_time() {
        assert!(WindowingMode::Solo.one_at_a_time());
        assert!(!WindowingMode::Stack.one_at_a_time());
        assert!(!WindowingMode::Rows.one_at_a_time());
        assert!(!WindowingMode::Tiled.one_at_a_time());
    }

    /// ⭐ **Every mode is offered, and this is the gate that says so.**
    ///
    /// `Tiled` shipped wired-but-unadvertised behind a `selectable()` predicate
    /// while its layout was unbuilt — the right call then, and a trap to leave
    /// lying around: the next unfinished mode would have been added to the same
    /// exception instead of to the picker. The layout landed
    /// (`crate::shell::windowing::tiling`), the predicate is deleted, and what remains is the
    /// invariant it was an exception to. A mode that cannot be chosen is a mode
    /// nobody has.
    #[test]
    fn every_mode_is_offered_and_decodes() {
        for m in WindowingMode::ALL {
            assert_eq!(WindowingMode::from_key(m.key()), m, "{m:?} does not decode");
        }
        assert_eq!(WindowingMode::ALL.len(), 5, "a new mode needs a picker entry, not an exception");
    }

    // -- the two axes (`DESIGN-2026-10-26-b` §5.2) --------------------------

    /// ⭐ **Every mode is exactly one combination of axis values, and the
    /// combinations are distinct.** The gate that says `WindowingMode` is a
    /// *name for a composition* and not an independent fact — if two modes ever
    /// resolved to the same axes, one of them would be unreachable on screen
    /// while remaining pickable in Settings.
    ///
    /// ⚠ **This gate is what made `Overflow` an axis.** `Desks` is `Tiled`'s
    /// `(Parcel, Task)` pair, so with two axes it failed by construction — and
    /// the honest fix was to name the third thing that differs rather than to
    /// relax the check.
    #[test]
    fn every_mode_is_a_distinct_combination_of_axis_values() {
        let mut seen = std::collections::HashSet::new();
        for m in WindowingMode::ALL {
            assert!(
                seen.insert((m.layout(), m.bar(), m.overflow())),
                "{m:?} resolves to the same axes as another mode"
            );
        }
        assert_eq!(seen.len(), WindowingMode::ALL.len());
    }

    /// The overflow axis, variant by variant — and the one claim that matters:
    /// exactly one mode creates desks.
    #[test]
    fn exactly_one_mode_overflows_to_a_desk() {
        let with_desks: Vec<WindowingMode> =
            WindowingMode::ALL.into_iter().filter(|m| m.desks_enabled()).collect();
        assert_eq!(with_desks, vec![WindowingMode::Desks], "{with_desks:?}");
        for m in WindowingMode::ALL {
            assert_eq!(m.desks_enabled(), m.overflow() == Overflow::Desk, "{m:?}");
        }
    }

    /// ⚠ Both parcelled modes are the SAME layout, which is what makes the
    /// renderer's slot machinery shared rather than duplicated — and what makes
    /// switching between them cost nothing on screen but the bar's desk strip.
    #[test]
    fn the_two_parcelled_modes_differ_only_in_overflow() {
        assert_eq!(WindowingMode::Tiled.layout(), WindowingMode::Desks.layout());
        assert_eq!(WindowingMode::Tiled.bar(), WindowingMode::Desks.bar());
        assert_ne!(WindowingMode::Tiled.overflow(), WindowingMode::Desks.overflow());
        assert!(WindowingMode::Desks.parcelled());
    }

    #[test]
    fn the_axes_are_what_the_old_predicates_asked() {
        assert_eq!(WindowingMode::Stack.layout(), Layout::Scroll);
        assert_eq!(WindowingMode::Stack.bar(), ShellBar::Side);
        assert_eq!(WindowingMode::Rows.layout(), Layout::Row);
        assert_eq!(WindowingMode::Rows.bar(), ShellBar::Side);
        assert_eq!(WindowingMode::Solo.layout(), Layout::Solo);
        assert_eq!(WindowingMode::Solo.bar(), ShellBar::Task);
        assert_eq!(WindowingMode::Tiled.layout(), Layout::Parcel);
        assert_eq!(WindowingMode::Tiled.bar(), ShellBar::Task);
        for m in WindowingMode::ALL {
            assert_eq!(m.one_at_a_time(), m.layout() == Layout::Solo, "{m:?}");
            assert_eq!(m.wants_taskbar(), m.bar() == ShellBar::Task, "{m:?}");
            assert_eq!(m.parcelled(), m.layout() == Layout::Parcel, "{m:?}");
        }
    }

    /// ⚠ The axis keys are **CSS attribute values the stylesheet selects on**,
    /// in a file no compiler reads. A renamed key with no stylesheet change is
    /// a mode that silently renders as the default one — which is the exact
    /// shape of the six defects this feature shipped on its first day. So the
    /// gate reads the stylesheet source, the way `the_breakpoint_matches_the_
    /// stylesheet` does and for the same reason.
    #[test]
    fn every_axis_key_is_selected_on_by_the_stylesheet() {
        let css = include_str!("../dom/style.rs");
        for key in [Layout::Scroll.key(), Layout::Row.key(), Layout::Solo.key(), Layout::Parcel.key()]
        {
            // `scroll` is the default and needs no rules of its own — it IS
            // `.window-area`. The other two must be addressed.
            if key == Layout::Scroll.key() {
                continue;
            }
            let needle = format!("data-layout=\"{key}\"");
            assert!(css.contains(&needle), "no stylesheet rule selects `{needle}`");
        }
        {
            let key = ShellBar::Task.key();
            let needle = format!("data-bar=\"{key}\"");
            assert!(css.contains(&needle), "no stylesheet rule selects `{needle}`");
        }
        // The overflow axis: `park` is the default and needs no rules (it IS
        // the taskbar, with no desk strip); `desk` has to be addressed, because
        // the strip only exists under it.
        {
            let needle = format!("data-overflow=\"{}\"", Overflow::Desk.key());
            assert!(css.contains(&needle), "no stylesheet rule selects `{needle}`");
        }
        // And the attribute the axes REPLACED must be gone from the stylesheet
        // entirely: a leftover `[data-mode=…]` rule would be dead CSS that
        // reads as live, which is how a stale selector survives a refactor.
        assert!(
            !css.contains("data-mode"),
            "`data-mode` still appears in the stylesheet — it was split into \
             data-layout + data-bar, so any remaining rule is dead"
        );
    }

    /// ⭐⭐ **ONE RESIZE LANGUAGE FOR BOTH HANDLES, and this is its only
    /// enforcement point.**
    ///
    /// A window's height grip (`.win-grip`, the scrolling column) and a
    /// boundary's handle (`.slot-divider`, the slot layouts) are the same
    /// control — *drag this to move an edge* — on two unrelated hosts. They
    /// shipped looking nothing alike, and the operator read it straight off the
    /// screen: two different styles for one kind of bar, and the one that
    /// highlights the whole bar is worse than the one that shows a small
    /// highlight in the middle.
    ///
    /// There is no shared CSS class to assert on (the hosts are built by
    /// different functions into different layers), so the thing that holds them
    /// together is **a declaration that names both selectors** — and nothing in
    /// the compiler can see a selector list being split in two. This can.
    ///
    /// ⚠ The second half is as important as the first: the divider must not
    /// paint its own box. A `background` on `.slot-divider:hover` is the old
    /// full-bleed accent bar coming back, and it would light up 10px of overlap
    /// across two tiles instead of the pill.
    #[test]
    fn one_resize_language_for_both_handles() {
        let css = include_str!("../dom/style.rs");
        for needle in [
            // The pill itself, and its hover colour: both handles, one rule.
            ".win-grip::after,\n.slot-divider::after {",
            ".slot-divider:hover::after,\n.slot-divider:focus-visible::after {",
            // …and its size, per axis — the vocabulary both handles share.
            ".win-grip[data-axis=\"y\"]::after,\n.slot-divider[data-axis=\"y\"]::after {",
            ".win-grip[data-axis=\"x\"]::after,\n.slot-divider[data-axis=\"x\"]::after {",
            // …and a finger's pill, likewise shared.
            ".win-grip[data-axis=\"y\"]::after,\n    .slot-divider[data-axis=\"y\"]::after {",
        ] {
            assert!(
                css.contains(needle),
                "the two resize handles have drifted apart — no rule spells\n{needle}"
            );
        }
        // The handle's own box stays transparent: the pill is the whole visual.
        let hover = css
            .split(".slot-divider:hover,\n.slot-divider:focus-visible {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("the divider's hover rule");
        assert!(
            !hover.contains("background"),
            "`.slot-divider:hover` paints its own 10px box again — that is the \
             full-bleed accent bar the pill replaced: {hover:?}"
        );
    }

    #[test]
    fn the_axis_keys_are_distinct_and_stable() {
        let mut seen = std::collections::HashSet::new();
        for k in [Layout::Scroll.key(), Layout::Row.key(), Layout::Solo.key(), Layout::Parcel.key()] {
            assert!(seen.insert(k), "duplicate layout key {k}");
        }
        let mut seen = std::collections::HashSet::new();
        for k in [ShellBar::Side.key(), ShellBar::Task.key()] {
            assert!(seen.insert(k), "duplicate bar key {k}");
        }
        let mut seen = std::collections::HashSet::new();
        for k in [Overflow::Park.key(), Overflow::Desk.key()] {
            assert!(seen.insert(k), "duplicate overflow key {k}");
        }
    }

    /// ⚠⚠ **The rename must not have moved the stored key.** `Desktop` became
    /// `Solo` in the code; `"desktop"` is in persisted settings entities on
    /// real profiles, and if this round-trip breaks, every one of them silently
    /// boots into the scrolling column with nothing logged.
    #[test]
    fn the_renamed_mode_still_decodes_the_key_that_was_persisted() {
        assert_eq!(WindowingMode::from_key("desktop"), WindowingMode::Solo);
        assert_eq!(WindowingMode::Solo.key(), "desktop");
    }

    #[test]
    fn only_the_two_scrolling_layouts_have_no_taskbar() {
        assert!(!WindowingMode::Stack.wants_taskbar());
        assert!(!WindowingMode::Rows.wants_taskbar());
        assert!(WindowingMode::Solo.wants_taskbar());
        assert!(WindowingMode::Tiled.wants_taskbar());
    }
}
