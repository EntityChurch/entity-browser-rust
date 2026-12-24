//! DOM renderer — web-sys HTML renderer with Shadow DOM encapsulation.
//!
//! Renders a command palette + dynamic window sections matching the
//! WindowManager's active instances.

pub mod access_log;
pub mod app_assets;
pub mod app_detail;
pub mod app_help;
pub mod app_sources;
pub mod app_workspace;
pub mod app_fs;
pub mod app_hand;
pub mod app_saves;
pub mod chain_trace;
pub mod chat;
pub mod components;
pub mod content_site;
pub mod content_stream;
pub mod entity_tree;
pub mod path_tap;
pub mod feed;
pub mod event_log;
#[cfg(target_arch = "wasm32")]
pub mod games;
pub mod guide;
pub mod execute_console;
pub mod file_transfer;
pub mod keybinds;
pub mod morph;
pub mod key_manager;
pub mod sharing;
pub mod files;
pub mod icons;
pub mod knowledge_base;
pub mod peer_connections;
pub mod peer_management;
pub mod programs;
pub mod query_console;
pub mod registry_browser;
pub mod scanner;
pub mod settings;
pub mod site_directory;
pub mod site_editor;
pub mod site_overlay;
pub mod shell;
pub mod status_bar;
pub mod storage;
pub mod system_monitor;
pub mod style;
pub mod system_overview;
pub mod terminal;
pub mod xterm;
pub mod codemirror;
pub mod command_palette;
// The drop-down under the bell: its records, its switch, its way to the Notifications window (toolset model §6b).
pub mod notice_bell;
pub mod builds;
pub mod repos;
pub mod theme;
pub mod notifications;
pub mod theme_editor;
pub mod top_bar_prefs;
pub mod util;
pub mod view_state;
pub mod wire_recorder;

pub use util::DomCtx;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use wasm_bindgen::JsCast;

use crate::base::inbox::Inbox;
use crate::shell::action::Action;
use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::{
    ClosureVec, RepaintFn, WindowId, WindowManager, WindowScope, WindowType,
};

use web_sys::{Element, ShadowRoot, ShadowRootInit, ShadowRootMode};

/// Per-window section state — tracked across renders so each window's
/// section can be updated independently.
///
/// The section element is **stable** across renders. When a window's
/// content_hash changes, only its section's contents are rebuilt
/// (header + body cleared and re-rendered into the same section
/// element). When the hash is unchanged, the section is left
/// completely alone — its DOM, event listeners, and any DOM-side
/// state (input/textarea contents, scroll position, focus) are
/// preserved.
///
/// Each section has its own `closures` vec so the closures for a
/// rebuilt section can be dropped without affecting other sections'
/// listeners.
struct WindowSectionState {
    section_el: Element,
    /// The header's maximize/restore button. Held so its glyph + title
    /// can be reconciled **per-frame** alongside the `.maximized` class
    /// (see [`DomRenderer::render`]) — a maximize toggle must NOT mark the
    /// window dirty, because rebuilding the section tears down and recreates
    /// live DOM-side state the tree can't reconstruct (most importantly the
    /// Games/Apps sandboxed `<iframe>`, whose internal app state would reset).
    max_btn: Element,
    /// The header's *running app* label, beside the title. Reconciled per-frame
    /// like [`Self::max_btn`]: the app is named during the rebuild that mounts
    /// it, after the header was built, and a second rebuild to show the name
    /// would restart the app it names.
    app_el: Element,
    /// The geometry the per-frame reconcile last wrote, so an unchanged
    /// geometry costs a comparison and not a style write.
    geom: SectionGeom,
    /// Closures kept alive for this section's listeners. Cleared
    /// when the section is rebuilt. Dropping the section state
    /// drops these (which dereferences the JS-side closures).
    closures: ClosureVec,
    /// In-flight input drafts (keyed by field_id) for `tracked_input`/
    /// `tracked_textarea` consumers. Lifetime tied to the section
    /// state — closing the window evaporates the typing buffer.
    /// Persists across section *rebuilds* (the whole point) so
    /// async-completion rebuilds don't clobber typing.
    drafts: util::DraftsMap,
    /// Open file choosers — like `drafts`, kept across rebuilds
    /// ([`util::ChooserSlots`]).
    choosers: util::ChooserSlots,
    /// What the person opened in this window ([`view_state::ViewState`]): a
    /// menu, a sidebar, a list revealed past its first page. Cleared when the
    /// window's scroll scope moves.
    view_state: view_state::ViewState,
    /// Where the person has scrolled in this window, per scope
    /// ([`util::ScrollMarks`]) — kept across rebuilds, put back after each.
    scroll_marks: util::ScrollMarks,
    /// What the window showed at its last rebuild (`WindowView::scroll_scope`).
    scroll_scope: std::rc::Rc<std::cell::RefCell<String>>,
    /// The section's `scroll` listener, for the section's life (not
    /// `closures`, which a rebuild clears).
    _on_scroll: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
}

/// Pixels between neighbouring tiles, and half that at the surface's edges.
///
/// Matches the `gap`/`padding` the scrolling column already uses, so switching
/// arrangement does not also change how much air the windows have. It is a
/// pixel and not a percentage because a gap that grew with the viewport would
/// stop being a gap and start being a margin.
const TILE_GAP_PX: f64 = 4.0;

/// Where a window's box comes from this frame.
///
/// ⭐ **One owner for a section's geometry, because there are now two sources
/// for it and they write the same CSS properties.** `crate::shell::windowing::window_size`
/// remembers a height per window type; `crate::shell::windowing::tiling` computes a whole
/// rectangle. Before this existed there was one `applied_size` field and the
/// tile's inline `height` would have been silently undone by the size
/// reconcile on the next frame (or vice versa, depending on frame order) — a
/// window flickering between two heights with no state anywhere disagreeing.
/// Making it one enum means the reconcile cannot apply half of each.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SectionGeom {
    /// An entry in the scrolling column, or desktop mode's single surface: a
    /// remembered height and nothing else. The flex column places it.
    Column(crate::shell::windowing::window_size::Applied),
    /// An entry in the scrolling ROW: a remembered **width** and nothing else.
    /// The flex row places it, and the surface sets the height.
    ///
    /// ⚠ **Its own variant rather than a field on `Column`**, for this enum's
    /// founding reason: a window carries a remembered height *and* a remembered
    /// width, each set in a different layout, and writing both at once would
    /// put a column's height on a row's window — geometry from a layout nobody
    /// is in, which is the defect this type exists to make unrepresentable.
    Row(crate::shell::windowing::window_size::Applied),
    /// A tile: an absolutely positioned rectangle in fractions of the window
    /// area, written as `calc()` percentages so it survives a viewport resize
    /// with no measurement and no resize listener.
    Tile(crate::shell::windowing::tiling::TileRect),
}

/// DOM renderer with Shadow DOM encapsulation.
pub struct DomRenderer {
    shadow_root: ShadowRoot,
    /// `.window-manager` — the flex container the palette, the window area and
    /// the taskbar are children of. Held because **the arrangement is a
    /// property of this element**: `stack` lays its children out in a row (the
    /// palette is a sidebar), `desktop` in a column (the taskbar is a bottom
    /// bar and the palette becomes a popup over it). `data-mode` and
    /// `data-menu-open` live here.
    root: Element,
    palette: Element,
    window_area: Element,
    pending_actions: Inbox<Action>,
    /// Per-group disclosure open/closed state, keyed by
    /// [`WindowCategory::key`]. Seeded from `open_by_default()` and updated by
    /// each group's `<details>` toggle so rebuilds preserve what the user
    /// expanded/collapsed.
    group_open: Rc<RefCell<HashMap<&'static str, bool>>>,
    /// Mobile only: whether the whole palette is expanded. On small screens the
    /// palette collapses behind a single `☰ Menu` toggle so it doesn't hog the
    /// viewport; default closed. Desktop ignores this (CSS keeps the body shown).
    /// Preserved across rebuilds so an unrelated palette rebuild can't snap it
    /// shut mid-use; spawn buttons reset it so the menu auto-closes after a pick.
    shell_open: Rc<RefCell<bool>>,
    /// Mobile only: whether the "Open Windows" panel is expanded. Independent of
    /// `shell_open` so the active-windows list has its own one-tap toggle in the
    /// split menu bar (☰ Menu | Open Windows) — you can pop your windows without
    /// digging through the spawn menu. Desktop ignores it (CSS always shows it).
    windows_open: Rc<RefCell<bool>>,
    /// Selected peer for spawning peer-scoped windows.
    /// Defaults to system peer. Updated by the peer selector dropdown.
    selected_peer: Rc<RefCell<String>>,
    /// The peer the PERSON picked in that dropdown — durable (`B-265`), and
    /// kept apart from `selected_peer` because the frame falls back to the
    /// system peer while the picked one is not loaded yet, and that fallback is
    /// not their choice.
    chosen_peer: Rc<RefCell<String>>,
    repaint: RepaintFn,
    /// Last palette signature — when this changes, the palette is
    /// rebuilt. Includes things that affect palette rendering (window
    /// list, peer list, log/connection counts) but NOT individual
    /// window content.
    last_palette_signature: String,
    /// Closures owned by the command palette. Cleared and refilled
    /// when the palette is rebuilt; otherwise stable across frames.
    palette_closures: ClosureVec,
    /// Per-window section state. Each entry has its own section
    /// element + closures + last content hash. Sections are added
    /// when a window opens, removed when it closes, and updated
    /// in-place when their content hash changes.
    window_sections: HashMap<WindowId, WindowSectionState>,
    /// Windows whose rebuild was held back while their grip was dragged
    /// ([`crate::shell::windowing::window_size::holding`]); rebuilt on the first frame after.
    /// Kept here rather than re-marked on the watch, because a closed
    /// `RebuildGate` would drop a re-mark and the change with it.
    deferred_rebuild: std::collections::HashSet<WindowId>,
    /// First-run / all-windows-closed hint shown in the otherwise-blank window
    /// area. Present only while no window is open; removed when one opens and
    /// re-added when the last one closes. `None` when not currently shown.
    /// The element, and **which variant it is**: `true` = "windows are open,
    /// none on screen" (minimized), `false` = "nothing is open at all". The
    /// flag is held because the two say different things and a transition
    /// between them has to rebuild (B-36).
    empty_state: Option<(Element, bool)>,
    /// Diagnostics: track rebuild frequency.
    rebuild_count: u64,
    last_rebuild_log: f64,
    rebuilds_since_log: u64,
    /// Who rebuilt, over the current log interval. The rate alone is a number;
    /// this is what makes it evidence (`crate::base::rebuild_attribution`).
    rebuild_tally: crate::base::rebuild_attribution::RebuildTally,
    /// Rebuilds-per-second above which the rate warning fires. `?rebuildrate=<n>`
    /// lowers it so a gate can reach the branch inside a scenario the harness can
    /// build — the same affordance shape, and the same reason, as `?bootstall=`
    /// and `?deadinstance=`. Nothing in the product sets it.
    rebuild_rate_threshold: u64,
    /// Desktop mode's **current** window — the one that fills the surface while
    /// the rest sit in the taskbar.
    ///
    /// ⚠ **Deliberately NOT `App::maximized_window`** — that is the stacking
    /// modes' one-deep maximize; this is which window a one-at-a-time surface
    /// shows. The working copy lives here because the taskbar sets it from a
    /// closure; **the record is in the tree**, in the window layout
    /// ([`Self::window_layout`], `crate::shell::windowing::window_layout`, B-37).
    /// Resolved every frame by [`crate::shell::windowing::windowing_mode::resolve_focus`], which
    /// is where the rules (and their tests) live.
    ///
    /// `Rc<RefCell<_>>` because the taskbar's buttons set it from a closure,
    /// the same shape as `shell_open` and `windows_open` above.
    solo_focus: Rc<RefCell<crate::shell::windowing::windowing_mode::SoloFocus>>,
    /// The desks: how each surface is divided into slots, which window is in
    /// each one, and which desk you are looking at (`crate::shell::windowing::desk`,
    /// `crate::shell::windowing::desks`). Read and reconciled every frame in `Layout::Parcel`,
    /// untouched in the other two.
    ///
    /// ⭐ **The working copy; the record is in the tree.** The click handlers
    /// mutate this synchronously, and the app derives
    /// `crate::shell::windowing::window_layout::WindowLayout` from it every
    /// frame ([`Self::window_layout`]) and writes it on a byte change — so it
    /// survives a reload and is adopted back at boot
    /// ([`Self::adopt_window_layout`]). ⛔ It was held here *instead of* the
    /// tree for two months on the reason *"the feature can be reworked without
    /// touching a persisted entity"*, which is a convenience of the builders and
    /// cost the operator every layout he made (B-37, `AUDIT-2026-12-03-d`).
    ///
    /// ⭐ **Switching modes is still free** (`DESIGN-2026-10-26-b` §2.5): going
    /// to the scrolling column and back does not rebuild the renderer, so the
    /// parcel is still here — *"I scroll in column for a while, then go back to
    /// tiles and it goes back to that"*.
    ///
    /// `Rc<RefCell<_>>` because the split strip, the empty-slot affordances and
    /// the taskbar all mutate it from closures — the same shape as
    /// `shell_open` and `solo_focus`.
    desks: Rc<RefCell<crate::shell::windowing::desks::Desks>>,
    /// Which arrangement the desk in view was last ARRANGED for, or `None`
    /// when the parcel layout is not in force.
    ///
    /// ⭐⭐ **This is what replaced the per-frame generator, and with it B-40.**
    /// A named arrangement is applied at three moments a person can name —
    /// arriving in a slot layout, choosing a different arrangement, and pressing
    /// the bar's button — and this is how the first two are recognised: the
    /// value moved since last frame. Nothing re-lays the surface in between, so
    /// opening a window can only ever do what `crate::shell::windowing::desks`'s one rule says.
    /// ⚠ **Cleared on the way out of the layout, and that is not tidiness.**
    /// Windows opened while you were in the scrolling column have no slot, so
    /// coming BACK has to arrange — otherwise they are all parked on arrival and
    /// the surface looks like it lost them. `None` ⇒ *arrange on the next
    /// parcelled frame*, which is what makes "arriving" a trigger at all.
    last_arranged: Option<crate::shell::windowing::tiling::TilePreset>,
    /// Which end a new window appears at, as last written to the window area's
    /// `data-neworder`. Its own compare rather than part of `last_mode`: it is a
    /// preference and not an axis of the mode, and it changes independently of
    /// one (`crate::shell::windowing::window_order`).
    last_new_window_at: Option<crate::shell::windowing::window_order::NewWindowAt>,
    /// The empty-slot placeholders currently on screen, and the signature they
    /// were built for. They hold no live state (no iframe, no typing), so they
    /// are rebuilt wholesale when the signature moves rather than reconciled —
    /// which is why the *windows* are reconciled and these are not.
    empty_slot_els: Vec<Element>,
    last_slots_signature: String,
    /// Closures owned by those placeholders. Cleared when they are rebuilt.
    slot_closures: ClosureVec,
    /// The resize handles, paired with the boundary each one drags.
    ///
    /// ⚠⚠ **These are RECONCILED, never rebuilt, and that is the whole
    /// design.** A divider is the one element on this surface that is moved by
    /// the pointer currently holding it, so rebuilding it on a geometry change
    /// would destroy it mid-drag — the window grip needed
    /// [`crate::shell::windowing::window_size::HOLD_STALE_MS`] to survive exactly that, measured
    /// in Chromium. [`crate::shell::windowing::parcel::Boundary::key`] is deliberately not a
    /// function of position, so a *drag* leaves the key list unchanged and only
    /// the inline style is written; a *split* changes it and the layer is
    /// rebuilt, which can never happen under a pointer that is holding a line.
    divider_els: Vec<(Element, crate::shell::windowing::parcel::Boundary)>,
    /// Closures owned by those handles. Cleared only on a topology rebuild.
    divider_closures: ClosureVec,
    /// The drag in progress: `(pointer id, boundary key)`. Runtime only.
    ///
    /// Held here rather than per-element because the handler has to answer *is
    /// this my pointer* and *is my line still there* against the live parcel,
    /// and because a drag must survive the reconcile that repositions it.
    divider_drag: Rc<RefCell<Option<(i32, String)>>>,
    /// The taskbar element — a third sibling of the palette and the window
    /// area, present in every mode and hidden by CSS in [`
    /// crate::shell::windowing::windowing_mode::WindowingMode::Stack`]. Its contents are rebuilt
    /// only when its signature changes.
    taskbar: Element,
    /// Last taskbar signature (ids + titles + which is current), so the taskbar
    /// is left alone on frames that do not change it.
    last_taskbar_signature: String,
    /// Closures owned by the taskbar, cleared when it is rebuilt.
    taskbar_closures: ClosureVec,
    /// The click-the-desktop-to-dismiss listener, attached once in
    /// [`Self::try_new`]. Separate from every rebuildable vec so a palette or
    /// taskbar rebuild cannot drop it.
    #[allow(dead_code)]
    palette_dismiss_closures: ClosureVec,
    /// Whether the last frame told the root the menu was open, so an unchanged
    /// state costs a comparison rather than an attribute write.
    last_menu_open: bool,
    /// The mode the last frame applied, so an unchanged mode costs a comparison
    /// rather than a class write on the window area.
    last_mode: Option<crate::shell::windowing::windowing_mode::WindowingMode>,
    /// Window ids the focus logic has already considered, so a window that
    /// appears this frame can be told from one that was already open. Pruned
    /// to the open set each frame, so closing and reopening the same id counts
    /// as new again.
    focus_seen: std::collections::HashSet<WindowId>,
    /// A window a verb just asked to SHOW, and whether its primary field
    /// (`[data-window-primary]`) takes the cursor. Applied at the END of the
    /// next frame, because until the mode's reconcile has run a window may be
    /// `display: none` (one at a time) or have no section yet, and neither can
    /// be scrolled to or focused. A request in flight, never a record.
    pending_show: std::cell::Cell<Option<(WindowId, bool)>>,
    /// The order the last frame drew the windows in — `window_order::present`'s
    /// answer, kept so a verb between frames (Alt+], `Self::step_order`) walks
    /// the taskbar's order without deciding it a second time (D18).
    shown_order: Vec<WindowId>,
    /// The app-wide key listener (`crate::shell::keyboard`), attached once on
    /// the document in [`Self::try_new`] and taken off when the renderer drops
    /// — held for that drop, never read.
    _keyboard_closures: ClosureVec,
    /// The command palette (Alt+K, toolset model §4b): built once, its listeners in their own vector for the
    /// renderer's life.
    command_palette: command_palette::PaletteFace,
    _command_palette_closures: ClosureVec,
    /// The current mode, readable from a long-lived event closure. A window
    /// header's surface button is built once and never rebuilt on a mode
    /// change, so it reads the mode at CLICK time from here rather than
    /// capturing it.
    mode_cell: Rc<std::cell::Cell<crate::shell::windowing::windowing_mode::WindowingMode>>,
    /// Last locale generation this renderer acted on. When
    /// `i18n::locale_generation()` advances (a language switch), every open
    /// window is force-rebuilt for one frame so `t()` strings re-resolve — the
    /// "dirty all" the per-window `WindowWatch` can't express (i18n P1).
    last_locale_generation: u64,
    /// Twin of [`Self::last_locale_generation`] for `crate::adapters::connectivity::reachability` —
    /// the diagnosis store is mutated off the frame loop and carries no
    /// per-window flag, so this compare is its only path to the screen.
    last_reachability_generation: u64,
    /// Twin of [`Self::last_locale_generation`] for the SDK's body copy
    /// (`entity_sdk::body_copy`, B-161): a read a render could not answer at
    /// once lands off this loop, with no tree write, so this compare is how
    /// the window that drew *loading* draws the body.
    last_body_copy_generation: u64,
    /// [`crate::adapters::connectivity::connectors::mirror_generation`] at the last frame.
    last_mirror_generation: u64,
    /// [`crate::adapters::connectivity::reach_window::generation`] at the last frame.
    last_reach_window_generation: u64,
}

impl DomRenderer {
    /// Initialize by attaching Shadow DOM to #dom-layer.
    pub fn new(repaint: RepaintFn) -> Option<Self> {
        match Self::try_new(repaint) {
            Ok(renderer) => Some(renderer),
            Err(e) => {
                tracing::error!("DomRenderer initialization failed: {}", e);
                web_sys::console::error_1(
                    &format!("[Entity Browser] DomRenderer init failed: {}", e).into(),
                );
                None
            }
        }
    }

    fn try_new(repaint: RepaintFn) -> Result<Self, String> {
        let dom_layer = util::get_element_by_id("dom-layer")
            .ok_or("could not find #dom-layer element")?; // i18n-ignore — fatal boot, never rendered

        let shadow_init = ShadowRootInit::new(ShadowRootMode::Open);
        let shadow_root = dom_layer
            .attach_shadow(&shadow_init)
            .map_err(|e| format!("attach_shadow on #dom-layer failed: {:?}", e))?;

        // Inject styles.
        let style_el = util::document()
            .create_element("style")
            .map_err(|e| format!("create <style> element failed: {:?}", e))?;
        style_el.set_text_content(Some(&style::styles()));
        shadow_root
            .append_child(&style_el)
            .map_err(|e| format!("append <style> to shadow root failed: {:?}", e))?;

        // Root container.
        let root = util::document()
            .create_element("div")
            .map_err(|e| format!("create root <div> failed: {:?}", e))?;
        root.set_class_name("window-manager");
        shadow_root
            .append_child(&root)
            .map_err(|e| format!("append root to shadow root failed: {:?}", e))?;

        // Command palette.
        let palette = util::document()
            .create_element("nav")
            .map_err(|e| format!("create <nav> palette failed: {:?}", e))?;
        palette.set_class_name("command-palette");
        root.append_child(&palette)
            .map_err(|e| format!("append palette to root failed: {:?}", e))?;

        // Window area for dynamic window sections.
        let window_area = util::document()
            .create_element("div")
            .map_err(|e| format!("create window-area <div> failed: {:?}", e))?;
        window_area.set_class_name("window-area");
        root.append_child(&window_area)
            .map_err(|e| format!("append window-area to root failed: {:?}", e))?;

        // The taskbar. Created once, after the window area so it sits below it,
        // and hidden by CSS in the modes that do not want it — rather than
        // created and destroyed per mode, which would make a mode switch a
        // structural change to the tree the sections live in.
        let taskbar = util::document()
            .create_element("div")
            .map_err(|e| format!("create taskbar <div> failed: {:?}", e))?;
        taskbar.set_class_name("taskbar");
        root.append_child(&taskbar)
            .map_err(|e| format!("append taskbar to root failed: {:?}", e))?;

        // Lives as long as the renderer: the dismiss listener below is attached
        // once and never rebuilt, so its closure must not be in a vec that any
        // rebuild clears.
        let palette_dismiss_closures = crate::shell::windowing::window::new_closure_vec();

        let pending_actions = Inbox::new();
        let group_open: HashMap<&'static str, bool> = crate::shell::windowing::window::WindowCategory::all()
            .iter()
            .map(|c| (c.key(), c.open_by_default()))
            .collect();
        let group_open = Rc::new(RefCell::new(group_open));
        let shell_open = Rc::new(RefCell::new(false));
        let windows_open = Rc::new(RefCell::new(false));
        let selected_peer = Rc::new(RefCell::new(String::new()));
        let chosen_peer = Rc::new(RefCell::new(String::new()));

        // Dismiss the start menu by clicking the desktop, the way a start menu
        // behaves everywhere. Attached ONCE here, not per frame — a listener
        // added during a render would pile up a closure every frame. Clicks
        // inside an app's cross-origin iframe never reach this, which is
        // correct: that click belongs to the app.
        {
            let (so, repaint) = (shell_open.clone(), repaint.clone());
            util::listen(
                &window_area,
                "click",
                move |_| {
                    if *so.borrow() {
                        *so.borrow_mut() = false;
                        repaint();
                    }
                },
                &palette_dismiss_closures,
            );
        }

        // ⭐ **The app-wide keys** (`crate::shell::keyboard`). On the document,
        // not the shadow root: a key pressed with nothing focused targets the
        // body and never enters the shadow tree, while one pressed in a window
        // is composed and bubbles out to here. After every field's own
        // listener, so a field that handled its key (`defaultPrevented`) keeps it.
        let command_palette_closures = crate::shell::windowing::window::new_closure_vec();
        let command_palette = command_palette::PaletteFace::build(
            &root,
            pending_actions.clone(),
            repaint.clone(),
            &command_palette_closures,
        );
        let keyboard_closures = crate::shell::windowing::window::new_closure_vec();
        // The same palette from the top bar's button: a phone has no Alt (model §4b).
        command_palette::wire_top_bar_button(&command_palette, &keyboard_closures);
        // The notification centre's bell, first of the top bar's right-hand group (model §6).
        command_palette::wire_bell();
        // …its records, the bell's three modes and *All notifications* (model §6b).
        notice_bell::wire(pending_actions.clone(), repaint.clone(), &keyboard_closures);
        // The User Guide's button, beside the bell (model §5, ruled 12-17 (o)).
        command_palette::wire_guide_button(pending_actions.clone(), repaint.clone(), &keyboard_closures);
        if let Some(html) = util::document().document_element() {
            let (inbox, rp) = (pending_actions.clone(), repaint.clone());
            let palette = command_palette.clone();
            let option_types = util::option_key_types();
            util::listen(
                &html,
                "keydown",
                move |ev| {
                    let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
                    if !k.alt_key() || ev.default_prevented() {
                        return;
                    }
                    let (code, key) = (k.code(), k.key());
                    let press = crate::shell::keyboard::Press {
                        code: &code,
                        key: &key,
                        alt: true,
                        ctrl: k.ctrl_key(),
                        meta: k.meta_key(),
                        shift: k.shift_key(),
                        in_text_field: util::typing_target(&ev),
                        option_types,
                    };
                    let Some(cmd) = crate::shell::keyboard::command_for(&press) else { return };
                    ev.prevent_default();
                    tracing::info!(command = ?cmd, "keyboard: binding");
                    use crate::shell::keyboard::Command;
                    inbox.push(match cmd {
                        // The palette is this renderer's own: it opens with no frame in between.
                        Command::OpenPalette => {
                            // Off in Settings: the key does nothing (`top_bar_prefs`).
                            if top_bar_prefs::palette_on() {
                                palette.toggle();
                            }
                            return;
                        }
                        Command::OpenApps => Action::OpenWindow { type_name: crate::shell::views::games::TYPE_NAME },
                        Command::NextWindow => Action::StepWindow { forward: true },
                        Command::PreviousWindow => Action::StepWindow { forward: false },
                    });
                    rp();
                },
                &keyboard_closures,
            );
        }

        Ok(Self {
            shadow_root,
            root,
            palette,
            window_area,
            pending_actions,
            group_open,
            shell_open,
            windows_open,
            selected_peer,
            chosen_peer,
            repaint,
            last_palette_signature: String::new(),
            palette_closures: crate::shell::windowing::window::new_closure_vec(),
            window_sections: HashMap::new(),
            deferred_rebuild: std::collections::HashSet::new(),
            empty_state: None,
            rebuild_count: 0,
            last_rebuild_log: 0.0,
            rebuilds_since_log: 0,
            rebuild_tally: Default::default(),
            solo_focus: Rc::new(RefCell::new(Default::default())),
            desks: Rc::new(RefCell::new(crate::shell::windowing::desks::Desks::new())),
            last_arranged: None,
            last_new_window_at: None,
            empty_slot_els: Vec::new(),
            last_slots_signature: String::new(),
            slot_closures: crate::shell::windowing::window::new_closure_vec(),
            divider_els: Vec::new(),
            divider_closures: crate::shell::windowing::window::new_closure_vec(),
            divider_drag: Rc::new(RefCell::new(None)),
            taskbar,
            last_taskbar_signature: String::new(),
            taskbar_closures: crate::shell::windowing::window::new_closure_vec(),
            palette_dismiss_closures,
            last_menu_open: false,
            last_mode: None,
            focus_seen: std::collections::HashSet::new(),
            pending_show: std::cell::Cell::new(None),
            shown_order: Vec::new(),
            _keyboard_closures: keyboard_closures,
            command_palette,
            _command_palette_closures: command_palette_closures,
            mode_cell: Rc::new(std::cell::Cell::new(Default::default())),
            rebuild_rate_threshold: rebuild_rate_threshold(),
            // Seed from the current generation (boot already applied a locale),
            // so the first frame doesn't spuriously force-rebuild everything.
            last_locale_generation: crate::i18n::locale_generation(),
            last_reachability_generation: crate::adapters::connectivity::reachability::generation(),
            last_body_copy_generation: entity_sdk::body_copy::generation(),
            last_mirror_generation: crate::adapters::connectivity::connectors::mirror_generation(),
            last_reach_window_generation: crate::adapters::connectivity::reach_window::generation(),
        })
    }

    /// The shared pending-action sink, drained at the top of each
    /// [`render`](Self::render). Light-DOM controls outside the shadow
    /// root (the status-bar Site Mode toggle) push here so their actions
    /// flow through the normal frame-loop dispatch.
    pub fn action_sink(&self) -> Inbox<Action> {
        self.pending_actions.clone()
    }

    /// A clone of the repaint signal, for the same light-DOM controls.
    /// What the palette's last line produced (`crate::shell::app::palette`); `close` when it only queued a
    /// follow-up and raised no error.
    pub fn palette_show(&self, rows: &[std::sync::Arc<crate::shell::views::shell::output::ScrollbackEntry>], close: bool) {
        self.command_palette.show(rows, close);
    }

    /// The palette's face, for a result that lands after the frame that asked (its composition read).
    pub fn palette_face(&self) -> command_palette::PaletteFace {
        self.command_palette.clone()
    }

    pub fn repaint_handle(&self) -> RepaintFn {
        self.repaint.clone()
    }

    /// **Show an open window** — make it the one you are looking at in whatever
    /// mode is in force, scroll it into view (smoothly, and not at all when it
    /// is already wholly visible: `util::reveal`, `B-237`) and put focus on it,
    /// or on its primary field when `primary`. The verb behind `ShowWindow`,
    /// `OpenWindow` on an open window, singleton reuse and Alt+]/Alt+[.
    pub fn show_window(&self, id: WindowId, primary: bool) {
        // ⭐ **One verb, every mode** — and before it existed, a scroll was the
        // whole of it: in one-at-a-time mode every other window is
        // `display: none`, so *open Apps* with Apps already open did nothing
        // you could see, and on desks a window on another desk stayed there.
        //   · one at a time → it becomes the window shown;
        //   · slots → look at it here, go to its desk (`Desks::reveal`, D8),
        //     or, parked, bring it into the focused slot — the taskbar's
        //     answers, minus its toggle and its empty-slot move;
        //   · scrolling → the scroll, at the end of the next frame.
        let mode = self.mode_cell.get();
        if mode.one_at_a_time() {
            *self.solo_focus.borrow_mut() = crate::shell::windowing::windowing_mode::SoloFocus::Window(id);
        } else if mode.parcelled() {
            let mut desks = self.desks.borrow_mut();
            match desks.current().slot_of(id) {
                Some(slot) => desks.current_mut().set_focus(slot),
                None => {
                    if !desks.reveal(id) {
                        let slot = desks.current().focus();
                        desks.bring(slot, id);
                    }
                }
            }
        }
        self.pending_show.set(Some((id, primary)));
        (self.repaint)();
    }

    /// The window the person is on, for Alt+] to step from: the one holding
    /// focus, else the one a one-at-a-time surface shows, else the focused
    /// slot's. `None` in a scrolling layout with nothing focused.
    pub fn current_window(&self) -> Option<WindowId> {
        let focused = self
            .shadow_root
            .active_element()
            .and_then(|a| a.closest("section.window").ok().flatten())
            .and_then(|s| s.get_attribute("data-instance"))
            .and_then(|v| v.parse().ok());
        if focused.is_some() {
            return focused;
        }
        let mode = self.mode_cell.get();
        if mode.one_at_a_time() {
            return self.solo_focus.borrow().window();
        }
        if mode.parcelled() {
            let desks = self.desks.borrow();
            let here = desks.current();
            return here.slots().get(here.focus()).copied().flatten();
        }
        None
    }

    /// What Alt+] steps through, in the order the last frame drew: every
    /// window, except in a slot layout, where only windows already on a desk —
    /// stepping onto a parked one would bring it into the slot, and a key press
    /// would rearrange the saved layout.
    pub fn step_order(&self) -> Vec<WindowId> {
        if !self.mode_cell.get().parcelled() {
            return self.shown_order.clone();
        }
        let desks = self.desks.borrow();
        self.shown_order.iter().copied().filter(|&w| desks.desk_of(w).is_some()).collect()
    }

    /// **Where the windows are**, as the tree records it — derived, never
    /// stored here twice. The app calls this every frame and writes on a byte
    /// difference (`EntityApp::sync_window_layout`), so no verb has to
    /// remember to save (AP44).
    /// `maximized` is the app's (`EntityApp::maximized_window`), passed in so
    /// the record is assembled in one place.
    pub fn window_layout(
        &self,
        maximized: Option<WindowId>,
    ) -> crate::shell::windowing::window_layout::WindowLayout {
        crate::shell::windowing::window_layout::WindowLayout {
            desks: self.desks.borrow().clone(),
            solo: *self.solo_focus.borrow(),
            arranged_for: self.last_arranged,
            maximized,
        }
    }

    /// Put a recorded layout back — at boot, **after** the restore has
    /// re-opened the windows and before the next frame, so the frame's
    /// `Desks::sync` finds them already placed (`window_layout` module docs).
    ///
    /// ⚠ The windows open now are marked as seen, and that is the other half
    /// of putting them back: an unseen window is *newly opened*, and a newly
    /// opened window is what a one-at-a-time surface jumps to and what the
    /// insertion rule places — over the record we just adopted.
    ///
    /// Takes a layout already through [`WindowLayout::adopt`](crate::shell::windowing::window_layout::WindowLayout::adopt);
    /// its `maximized` is the app's to apply.
    pub fn adopt_window_layout(
        &mut self,
        layout: crate::shell::windowing::window_layout::WindowLayout,
        open: &[WindowId],
    ) {
        *self.desks.borrow_mut() = layout.desks;
        *self.solo_focus.borrow_mut() = layout.solo;
        self.last_arranged = layout.arranged_for;
        self.focus_seen.extend(open.iter().copied());
    }

    /// The shell's own choices as they stand — what
    /// [`crate::shell::windowing::shell_choices`] records. The registry pin is
    /// the app's to add; this renderer does not hold it.
    pub fn shell_choices(&self) -> crate::shell::windowing::shell_choices::ShellChoices {
        let mut groups: Vec<(String, bool)> = self.group_open.borrow().iter().map(|(k, v)| (k.to_string(), *v)).collect();
        groups.sort();
        crate::shell::windowing::shell_choices::ShellChoices {
            groups,
            spawn_peer: self.chosen_peer.borrow().clone(),
            registry_pin: None,
        }
    }

    /// Put the recorded choices back (`B-265`) and rebuild the palette they
    /// show in. A group key this build does not know is skipped.
    pub fn adopt_shell_choices(&mut self, choices: &crate::shell::windowing::shell_choices::ShellChoices) {
        {
            let mut open = self.group_open.borrow_mut();
            for cat in crate::shell::windowing::window::WindowCategory::all() {
                if let Some((_, o)) = choices.groups.iter().find(|(k, _)| k == cat.key()) {
                    open.insert(cat.key(), *o);
                }
            }
        }
        *self.chosen_peer.borrow_mut() = choices.spawn_peer.clone();
        self.last_palette_signature.clear();
    }

    /// **Reset window layout** (`B-44`): one home desk, undivided, nothing
    /// chosen — the surface a new profile has. **Nothing is closed**; the next
    /// frame places every open window by the ordinary rule for the mode in
    /// force. Now that a layout survives a reload, a reload is no longer the
    /// reset, so this is.
    pub fn reset_window_layout(&mut self) {
        let fresh = crate::shell::windowing::window_layout::WindowLayout::default();
        *self.desks.borrow_mut() = fresh.desks;
        *self.solo_focus.borrow_mut() = fresh.solo;
        self.last_arranged = fresh.arranged_for;
    }

    /// Render DOM for all windows. Always drains pending actions.
    ///
    /// Two-tier rendering:
    /// 1. The command **palette** is rebuilt only when its signature
    ///    changes (window list, peer list, etc.). Palette closures
    ///    live in their own vec.
    /// 2. Each window's **section** is rebuilt only when its
    ///    `content_hash` changes. Each section has its own closures
    ///    vec, so rebuilding one section doesn't affect others.
    ///
    /// This is what preserves DOM-side state (input/textarea contents,
    /// scroll position, focus) across rebuilds caused by unrelated
    /// activity.
    pub fn render(
        &mut self,
        peers: &Peers,
        window_manager: &WindowManager,
        actions: &mut Vec<Action>,
        maximized: Option<WindowId>,
        mode: crate::shell::windowing::windowing_mode::WindowingMode,
        preset: crate::shell::windowing::tiling::TilePreset,
        // ⭐ Where a new window appears, read from the settings entity by the
        // app tier beside `mode` and `preset` — one reader, so no surface can
        // hold a different answer than another (`crate::shell::windowing::window_order`).
        new_window_at: crate::shell::windowing::window_order::NewWindowAt,
        dial_markers: &crate::adapters::connectivity::dial_markers::DialMarkers,
        connect_attempt: &crate::adapters::runtime::connect_attempt::ConnectAttempt,
        offer_attempt: &crate::adapters::runtime::offer_attempt::OfferAttempt,
        pull_attempt: &crate::adapters::runtime::pull_attempt::PullAttempt,
        provisioning_drifted: bool,
    ) {
        // Always drain pending actions.
        actions.extend(self.pending_actions.drain());

        let frame_start = js_sys::Date::now();

        // ⭐⭐ **THE sequence, built once at the top of the frame and read by
        // every surface that lists windows** — the palette's Open Windows
        // group, the taskbar, an arrangement's tiles, the automatic fill, and
        // (through `data-neworder` below) the scrolling column and row.
        //
        // ⚠ `spawn_order` is the durable fact and `shown` is the presentation
        // of it. Both exist because they answer genuinely different questions:
        // *which window is newest* is about when things opened and must not
        // move when somebody flips a list order, and *what does the second
        // button mean* is the preference. Five surfaces used to answer the
        // second question two different ways with nothing on screen saying so
        // (G2) — *"the location and the view is actually not matching."*
        //
        // ⚠ Computed BEFORE the palette rebuild, because the palette is one of
        // the five.
        let spawn_order: Vec<WindowId> =
            window_manager.windows.iter().filter(|w| w.open).map(|w| w.id).collect();
        let shown: Vec<WindowId> = crate::shell::windowing::window_order::present(new_window_at, &spawn_order);
        self.shown_order.clone_from(&shown);

        // Update the palette if its signature changed.
        let palette_signature = Self::compute_palette_signature(peers, window_manager, &shown);
        let palette_changed = palette_signature != self.last_palette_signature;
        if palette_changed {
            self.last_palette_signature = palette_signature;
            self.rebuild_palette(peers, window_manager, &shown);
        }

        // Update window sections (per-section, only changed ones —
        // each window's `WindowWatch` decides whether to rebuild).
        // `section_timings` is populated regardless; the cost is one
        // js_sys::Date::now() per rebuilt window — negligible next to
        // the DOM ops themselves — and the breakdown is only emitted
        // when the slow-rebuild warning fires.
        let mut section_timings: Vec<(String, WindowId, f64)> = Vec::new();
        let pass =
            self.update_window_sections(peers, window_manager, &mut section_timings, maximized, dial_markers, connect_attempt, offer_attempt, pull_attempt, provisioning_drifted);
        let any_section_changed = pass.any_changed;
        // The System Monitor's hooks — no-ops unless a monitor is open. The
        // timings were always measured; this is where they stop being thrown away.
        crate::shell::monitor::sampler::note_sections(&section_timings);
        if crate::shell::monitor::sampler::active() {
            crate::shell::monitor::sampler::note_open_windows(
                window_manager
                    .windows
                    .iter()
                    .filter(|w| w.open)
                    .map(|w| crate::shell::monitor::sampler::OpenWindow {
                        id: w.id,
                        type_name: w.view.type_name(),
                        title: crate::shell::windowing::window::display_title(w.view.as_ref()),
                        app: w.view.running_app(),
                    }),
            );
        }

        // (The first-run / nothing-to-look-at hint is reconciled further down,
        // after the mode and the desk are resolved — what counts as "nothing to
        // look at" is a question only the layout in force can answer.)

        // Reconcile the maximized surface every frame, independent of the
        // dirty-gated section rebuild: a maximize/restore toggle changes no
        // tree state, so the owning window's watch may be clean and its
        // section won't rebuild — but the `.maximized` class still must track
        // `maximized`. Cheap idempotent classList writes. (The app also marks
        // the affected windows dirty so the button label rebuilds; this keeps
        // the full-screen promotion correct regardless.)
        // The grip's release handler takes the iframe shield down; a grip replaced
        // before its release never runs it, and a shield left up makes every app
        // in the window area unclickable. So no held grip means no shield.
        if !crate::shell::windowing::window_size::holding_any(js_sys::Date::now()) {
            let _ = self.window_area.class_list().remove_1("grip-drag"); // i18n-ignore — CSS class name
        }
        // Same sweep, same reason, for a boundary drag (`build_divider`): a
        // handle replaced before its release never runs its end handler, and a
        // shield left up makes every app in the area unclickable. No armed
        // drag ⇒ no shield. ⚠ The condition is the drag cell and NOT a
        // timestamp: `sync_dividers` clears the cell whenever it rebuilds the
        // layer, which is the one way a handle can disappear mid-gesture, so
        // there is nothing here that needs a staleness window.
        if self.divider_drag.borrow().is_none() {
            set_divider_shield(&self.window_area, None);
        }

        // -- The window arrangement (`crate::shell::windowing::windowing_mode`) ----------------
        // A mode is a class on the window AREA plus a per-section class state
        // below. Nothing is reparented and nothing is rebuilt, which is what
        // lets a mode switch happen with a VM running in an Apps window.
        self.mode_cell.set(mode);
        if self.last_mode != Some(mode) {
            // ⭐ TWO attributes, one per axis (`DESIGN-2026-10-26-b` §4.3).
            // `data-layout` is what the window area does with its children;
            // `data-bar` is where the furniture is. They are written on all
            // four elements rather than one each, because which element a rule
            // needs is a stylesheet decision and splitting them by element
            // here would make `style.rs` unable to ask a question it has every
            // right to ask.
            //
            // ⚠ The ROOT carries them too, and that is the load-bearing one:
            // `.window-manager` is the flex container, so the arrangement of
            // the palette / window area / taskbar is ITS property. Setting the
            // mode only on the window area was the first version of this and it
            // left the palette a permanent sidebar and put the taskbar down the
            // right-hand edge (the root is a flex ROW in stack mode).
            //
            // And the shadow HOST (`#dom-layer`), so `:host([data-bar=…])` can
            // drop the 4px card inset and go edge to edge. Styling the host
            // from inside the shadow tree keeps this in `style.rs` instead of
            // adding a third index.html contract no compiler checks.
            // ⭐ THREE axes since the desks landed: `data-overflow` is what
            // happens to a window the surface has no room for, and the only
            // thing *Tiled with slots* and *Desks* differ in. The desk strip is
            // furniture that exists under one value of it, so the fact has to
            // reach the DOM like the other two.
            let (layout, bar, overflow) =
                (mode.layout().key(), mode.bar().key(), mode.overflow().key());
            for el in [
                &self.root,
                &self.window_area,
                &self.taskbar,
                &self.shadow_root.host(),
            ] {
                let _ = el.set_attribute("data-layout", layout);
                let _ = el.set_attribute("data-bar", bar);
                let _ = el.set_attribute("data-overflow", overflow);
            }
            self.last_mode = Some(mode);
        }

        // ⭐ Where a new window appears, on the window area only — the two
        // scrolling layouts take their order from its flex direction, and the
        // other two have no flow order to reverse (`crate::shell::windowing::window_order`, and
        // the stylesheet block of the same name). Its own compare rather than a
        // fourth attribute in the block above: this is a preference, not an
        // axis of the mode, and it changes on its own schedule.
        if self.last_new_window_at != Some(new_window_at) {
            let _ = self.window_area.set_attribute("data-neworder", new_window_at.key());
            self.last_new_window_at = Some(new_window_at);
        }


        // The start menu's open state, on the root, so desktop mode's popup is
        // a pure CSS consequence. Driven from here rather than from the
        // palette's own class because `shell_open` is flipped by the taskbar
        // button, which does not rebuild the palette — and a signature-gated
        // palette would not re-class, so the menu would never appear.
        let menu_open = *self.shell_open.borrow();
        if self.last_menu_open != menu_open {
            if menu_open {
                let _ = self.root.set_attribute("data-menu-open", "1"); // i18n-ignore — attribute value
            } else {
                let _ = self.root.remove_attribute("data-menu-open");
            }
            self.last_menu_open = menu_open;
        }

        // Desktop mode's current window, resolved before the per-section pass.
        //
        // Two repairs, both of which are states a person reaches in seconds:
        // a current window that has since been CLOSED (stale id → nothing
        // visible but the backdrop, with windows still open), and arriving in
        // desktop mode with nothing current at all (every window hidden and no
        // way to pick one, since the taskbar is how you pick and the backdrop
        // looks like an empty session).
        // Which windows are open, and which of them we had not seen before —
        // "newly opened" is rule 0 of `resolve_focus`, and it is why opening a
        // window in desktop mode shows it instead of hiding it behind the
        // current one. Tracked in EVERY mode, so a window spawned while in
        // stack mode and then switched to desktop is not reported as new.
        //
        // ⚠⚠ **Spawn order, not `window_sections.keys()`, and not `.max()`.**
        // Both of those were wrong in the same way and it did not show: the
        // keys of a `HashMap` come out in no order at all, so the only thing
        // making this deterministic was taking the maximum *id* — and an id is
        // not a spawn counter. The durable window index re-opens a
        // `(type, peer)` pair onto **its own previous id**
        // (`WindowManager::claims`), so after any reload a window that just
        // opened can hold a lower id than one that was restored, and *"the
        // newest window"* resolved to the restored one. `spawn_order` is the
        // vector's own order, which is the only honest record of what opened
        // when (`window_order::newest`).
        let open: &[WindowId] = &spawn_order;
        let newly_opened = crate::shell::windowing::window_order::newest(
            &open.iter().copied().filter(|id| !self.focus_seen.contains(id)).collect::<Vec<_>>(),
        );
        self.focus_seen.retain(|id| open.contains(id));
        self.focus_seen.extend(open.iter().copied());
        if mode.one_at_a_time() {
            let resolved = crate::shell::windowing::windowing_mode::resolve_focus(
                *self.solo_focus.borrow(),
                open,
                maximized,
                newly_opened,
            );
            *self.solo_focus.borrow_mut() = resolved;
        }
        let current = mode
            .one_at_a_time()
            .then(|| self.solo_focus.borrow().window())
            .flatten();

        // -- The desk: which slot each window is in (`crate::shell::windowing::desk`) ----------
        // Resolved once per frame for the whole set, because a slot is a
        // property of the DESK and not of a window. Keyed to spawn order
        // (`window_manager.windows`) — NOT DOM order, which is newest-first
        // because sections are prepended. The second taskbar button and the
        // second tile have to be the same window or nothing about the surface
        // is learnable.
        //
        // ⭐⭐ **ONE path, and that is the fix for B-40.** There used to be two
        // — a generator that re-laid the whole surface on every frame while a
        // hidden `authored` bit was false, and slot-filling once it flipped —
        // and the operator could not tell them apart: *"I can't figure out when
        // it adds a new window versus when it splits."* Now a frame does
        // nothing to a desk but *read* it; `crate::shell::windowing::desks::Desks::sync` applies
        // one insertion rule, and a named arrangement is applied only when
        // somebody asks (see `last_arranged` below).
        let mut tiles: std::collections::HashMap<WindowId, crate::shell::windowing::tiling::TileRect> =
            std::collections::HashMap::new();
        let mut slot_of: std::collections::HashMap<WindowId, usize> =
            std::collections::HashMap::new();
        let mut parked: Vec<WindowId> = Vec::new();
        let mut empty_slots: Vec<(usize, crate::shell::windowing::tiling::TileRect)> = Vec::new();
        let mut boundaries: Vec<crate::shell::windowing::parcel::Boundary> = Vec::new();
        let mut focus_slot = 0usize;
        // ⭐⭐ Is the desk ONE EMPTY SLOT — i.e. the whole surface, with nothing
        // in it? That state is **the backdrop**, and it gets the welcome, not a
        // slot card. The operator's report, and he is describing a real defect
        // with two halves:
        //
        //   *"somehow it's treating the whole window as a slot … you can't
        //   close the base slot, so this is just a bug but it thinks it's a
        //   slot. And then I open File Manager and now it's treating it like a
        //   full-size window."*
        //
        // Both halves come from drawing the degenerate slot as a slot:
        //   1. a dashed `Empty slot` card the size of the screen, with a `×`
        //      that **cannot work** — `Desk::remove_slot` refuses the last slot
        //      (correctly: a desk always has one), so the control was dead;
        //   2. it announces *slot mode is active* on a surface that has not
        //      been parcelled at all, so the window you then open looks like it
        //      arrived in some full-screen mode rather than simply being the
        //      only window.
        //
        // ⇒ `DESIGN-2026-10-26-b` §4.6 already says *the backdrop is an empty
        // slot rendered at full size* — this is that sentence read the other
        // way round: when there is exactly one slot and it is empty, the
        // **backdrop** is the honest rendering of it. A slot is worth drawing
        // as a slot when it is one of several, i.e. when the surface really has
        // been divided.
        let mut sole_empty_slot = false;
        let mut desk_of: std::collections::HashMap<WindowId, crate::shell::windowing::desk::DeskId> =
            std::collections::HashMap::new();
        if mode.parcelled() {
            // ⚠ **The PRESENTATION order** (`shown`), which is the preference
            // applied to spawn order. It decides which window gets the second
            // tile and which one the automatic fill pulls in first — and it has
            // to be the same sequence the taskbar draws below, or the second
            // button and the second tile are different windows again (G2).
            let order: &[WindowId] = &shown;
            // ⚠ **The surface, measured, in CSS pixels** — the parcel is
            // fractions by design, so the pure half genuinely cannot know how
            // big a tile is, and *"would this split leave a usable tile?"* is
            // the question the insertion rule turns on. `client_width/height`
            // is the padding box of the window area, which is exactly what the
            // percentages resolve against.
            let surface = crate::shell::windowing::desk::Surface {
                w: self.window_area.client_width() as f64,
                h: self.window_area.client_height() as f64,
            };
            let policy = crate::shell::windowing::desks::Policy {
                // ⭐ The two policy values the mode resolves to, and the whole
                // table in `crate::shell::windowing::desks`'s module docs is their product.
                // `Tiled` divides and benches; `Desks` fills and overflows.
                insertion: if mode.desks_enabled() {
                    crate::shell::windowing::desks::Insertion::FillSlots
                } else {
                    crate::shell::windowing::desks::Insertion::AutoSplit
                },
                overflow: mode.overflow(),
                surface,
                min: crate::shell::windowing::desk::MinTile::DEFAULT,
            };
            let mut desks = self.desks.borrow_mut();
            // ⭐⭐ **A mode with no desk strip stands on desk 1**, and it is
            // folded HERE rather than being left to `sync` so the count is
            // available to the decision below — a fold that moved something is
            // the signal that the parcel in view no longer holds what it held a
            // frame ago. `sync` and `arrange` still fold (idempotently, moving
            // nothing) because they are also reached from the gates, where the
            // invariant has to hold without a renderer.
            let folded = if policy.overflow == crate::shell::windowing::windowing_mode::Overflow::Park {
                desks.fold_onto_the_home_desk()
            } else {
                0
            };
            // ⭐⭐ **When a named arrangement is applied, and when it is NOT.**
            //
            // ⚠ This is the ONE call site of `arrange` in the renderer, and
            // that is the property worth keeping: anything else that re-laid a
            // desk would be the generator coming back under another name (B-40).
            //
            // ⚠ The ARRANGEMENT goes in, not a parcel: the slot count has to
            // come from the list of windows that is actually laid out, and
            // building it here from `order.len()` was how *"one window in and
            // then all the three empty slots"* happened (`Desks::arrange`).
            //
            // ⚠ **The three conditions are a PURE function in `crate::shell::windowing::desks`**
            // (`should_arrange`), with the reasoning and a truth table there.
            // They lived here as inlined booleans and `make test` cannot reach
            // this module at all — it is wasm-only — so a rule written here had
            // no enforcement point but a browser. Two of the three are
            // corrections to behaviour the operator reported; this is what
            // keeps them from coming back.
            let arriving = self.last_arranged.is_none();
            let want_arrange = crate::shell::windowing::desks::should_arrange(crate::shell::windowing::desks::ArrangeAsk {
                arriving,
                arrangement_changed: !arriving && self.last_arranged != Some(preset),
                folded,
                overflow: policy.overflow,
                shaped: desks.current().shaped(),
            });
            self.last_arranged = Some(preset);
            if want_arrange {
                desks.arrange(preset, crate::shell::windowing::tiling::MAIN_DEFAULT, order, policy.overflow);
            }
            desks.sync(order, newly_opened, policy);
            for w in order {
                if let Some(id) = desks.desk_of(*w) {
                    desk_of.insert(*w, id);
                }
            }
            let desk = desks.current();
            let rects = desk.parcel().rects();
            for (slot, (occupant, rect)) in desk.slots().iter().zip(rects).enumerate() {
                match occupant {
                    Some(id) => {
                        tiles.insert(*id, rect);
                        slot_of.insert(*id, slot);
                    }
                    // An empty slot is a place that exists with nothing in it —
                    // the whole point of the model — so it gets a rectangle and
                    // an affordance, not a hole.
                    None => empty_slots.push((slot, rect)),
                }
            }
            // ⚠ **"Not on screen" is now two facts, and they are rendered the
            // same way**: a window with no slot anywhere (parked, the bench)
            // and a window on another desk. Both are `display: none`, both keep
            // their iframe document, and the taskbar is how both come back —
            // the difference is only what the bar says about them.
            parked = order
                .iter()
                .copied()
                .filter(|w| desk.slot_of(*w).is_none())
                .collect();
            focus_slot = desk.focus();
            sole_empty_slot = desk.slots().len() == 1 && desk.occupant(0).is_none();
            if sole_empty_slot {
                // Drawn as the backdrop below instead. ⚠ Cleared rather than
                // never collected: the rectangle is still what the slot IS, and
                // `empty_slots` is also what the divider pass and the coverage
                // gate read — keeping the collection in one place means the
                // decision is visible here rather than hidden in the loop.
                empty_slots.clear();
            }
            // Every line between two tiles, for the resize handles. Read from
            // the same parcel the rectangles above came from, in the same
            // borrow, so a handle can never describe a boundary of a parcel
            // that is one frame old.
            boundaries = desk.parcel().boundaries();
        } else {
            // Left the layout: the next arrival arranges (see `last_arranged`).
            self.last_arranged = None;
        }

        for (id, state) in self.window_sections.iter_mut() {
            // The window's remembered height AND width (`crate::shell::windowing::window_size`).
            // Both read for every window in every mode; which one gets
            // *written* is `SectionGeom`'s decision below.
            let (applied, applied_width) = match window_manager.get(*id) {
                Some(win) => {
                    let key = crate::shell::windowing::window_size::size_key(
                        win.view.type_name(),
                        win.view.running_app_key().as_deref(),
                    );
                    let app = win.view.running_app().unwrap_or_default();
                    if state.app_el.text_content().unwrap_or_default() != app {
                        util::set_text(&state.app_el, &app);
                        if app.is_empty() {
                            let _ = state.app_el.set_attribute("hidden", "");
                        } else {
                            let _ = state.app_el.remove_attribute("hidden");
                        }
                    }
                    (
                        crate::shell::windowing::window_size::applied(*id, &key),
                        crate::shell::windowing::window_size::applied_width(*id, &key),
                    )
                }
                None => (crate::shell::windowing::window_size::Applied::Natural, crate::shell::windowing::window_size::Applied::Natural),
            };
            let is_max = maximized == Some(*id);
            // ⚠ A maximized window is NOT a tile. `.window.maximized` is
            // `position: fixed; inset: 0` — the whole viewport — and an inline
            // rect left on top of that would shrink the "maximized" window back
            // into its tile, which is a maximize that visibly does nothing.
            //
            // ⭐ The scrolling ROW is the third case, and it is the axis twin of
            // the first: there the surface sets the height and the person sets
            // the WIDTH, so the geometry owner writes `width` and nothing else.
            let want_geom = match tiles.get(id) {
                Some(rect) if !is_max => SectionGeom::Tile(*rect),
                _ if !is_max && mode.layout() == crate::shell::windowing::windowing_mode::Layout::Row => {
                    SectionGeom::Row(applied_width)
                }
                _ => SectionGeom::Column(applied),
            };
            if state.geom != want_geom {
                Self::apply_section_geom(&state.section_el, want_geom);
                state.geom = want_geom;
            }
            // A tile IS a window with an explicit outer height, so it takes the
            // same `.sized` treatment (`min-height: 0`, and the app stage's
            // floor released) — reuse rather than a fifth class state.
            let sized = match want_geom {
                SectionGeom::Tile(_) => true,
                SectionGeom::Column(a) => matches!(a, crate::shell::windowing::window_size::Applied::Px(_)),
                // ⚠ **A width is not a height, and `.sized` is about the
                // height**: it releases content floors so a window can be
                // SHORTER than its content wants. In the row the height comes
                // from the surface and the row layout already sets
                // `min-height: 0`, so claiming `.sized` here would turn a
                // width drag into a height change nobody asked for.
                SectionGeom::Row(_) => false,
            };
            // ⚠ The fourth state. A window with nowhere to be on screen is
            // `display: none` — NOT removed and NOT moved, so its iframe keeps
            // its document and a running app survives.
            //
            // Two ways to get there, one mechanism:
            //   · `solo` — every window but the current one;
            //   · `parcel` — a window with no slot, i.e. PARKED. It can only
            //     happen on an authored desk (an arrangement makes exactly one
            //     slot per window), and the taskbar is how it comes back.
            let is_hidden = if mode.one_at_a_time() {
                current != Some(*id)
            } else {
                parked.contains(id)
            };
            // ⚠⚠ `set_class_name` below replaces the WHOLE class list every
            // frame, so every class a mode wants has to come out of this one
            // match. Adding a class anywhere else is silently undone on the
            // next frame.
            let want = match (is_hidden, is_max, sized) {
                (true, _, _) => "window hidden", // i18n-ignore — CSS class names
                (false, true, _) => "window maximized", // i18n-ignore — CSS class names
                (false, false, true) => "window sized", // i18n-ignore — CSS class names
                (false, false, false) => "window",
            };
            if state.section_el.class_name() != want {
                state.section_el.set_class_name(want);
            }
            // Which slot this window is in, and whether it is the focused one.
            // ⚠ **Attributes, not classes** — `set_class_name` above replaces
            // the whole list every frame, so a focus class would have to join
            // that match and multiply its arms. These are also what the probe
            // reads, which is why they are stable keys and not styling hooks.
            match slot_of.get(id) {
                Some(slot) => {
                    util::set_attr(&state.section_el, "data-slot", &slot.to_string());
                    if *slot == focus_slot {
                        util::set_attr(&state.section_el, "data-slot-focus", "1"); // i18n-ignore — attribute value
                    } else {
                        let _ = state.section_el.remove_attribute("data-slot-focus");
                    }
                }
                None => {
                    let _ = state.section_el.remove_attribute("data-slot");
                    let _ = state.section_el.remove_attribute("data-slot-focus");
                }
            }
            // The header glyph tracks maximize state the same way — reconciled
            // here, NOT via a dirty-mark + section rebuild, so toggling maximize
            // never tears down live DOM-side state (the Games/Apps iframe).
            let glyph = surface_btn_glyph(mode.one_at_a_time(), is_max);
            if state.max_btn.text_content().as_deref() != Some(glyph) {
                util::set_text(&state.max_btn, glyph);
                util::set_attr(
                    &state.max_btn,
                    "title",
                    &crate::i18n::t(surface_btn_tooltip(mode.one_at_a_time(), is_max), &[]),
                );
            }
        }

        // The empty slots, drawn from the same rectangles the windows got.
        // Outside the parcel layout there are none, and the call clears any
        // that a previous frame left behind.
        // `removable` is the desk's own answer to *can this slot be taken
        // away*, computed where the desk is borrowed and passed down — a slot
        // that cannot be removed must not draw the control that would remove
        // it. One slot is the surface, and the surface stays.
        let removable = empty_slots.len() + tiles.len() > 1;
        self.sync_empty_slots(&empty_slots, focus_slot, removable);
        // …and the handles on the lines between them. After the slots, so a
        // divider is the last child of the window area and therefore paints
        // over both the tiles and the placeholders it sits between.
        self.sync_dividers(&boundaries);

        // -- Is there anything on the surface to look at? --------------------
        // ⭐ **The operator's report, fixed** (`DESIGN-2026-10-26-b` §4.6):
        // *"I have a window open — we added the minimize button, but now it
        // doesn't show 'hey you have no windows up', it doesn't show me the
        // desktop."* This used to ask `any_open`, which is the wrong question
        // in every layout but the first one.
        let anything_on_screen = match mode.layout() {
            // The two scrolling layouts show everything that is open, so the
            // open set IS the answer. ⚠ Matched by VARIANT and not through a
            // predicate on purpose: a fifth layout must not inherit an answer
            // to this question, it must be made to give one, and an exhaustive
            // match is the only thing that insists.
            crate::shell::windowing::windowing_mode::Layout::Scroll | crate::shell::windowing::windowing_mode::Layout::Row => {
                window_manager.windows.iter().any(|w| w.open)
            }
            // ⭐ The FOCUS, not the open set. Minimizing the last window leaves
            // windows open and nothing on screen, and `SoloFocus::Backdrop`
            // draws nothing at all — so without this the surface is blank and
            // the hint is withheld precisely when it is wanted.
            crate::shell::windowing::windowing_mode::Layout::Solo => current.is_some(),
            // Every empty slot draws its own affordance — a helpful line plus
            // the next action, which is what an empty state is for (S5) — so
            // the welcome hint would be a second answer to the same question
            // stacked on the first. ⭐ **Except for the degenerate desk**: one
            // empty slot IS the whole surface, nothing has been parcelled, and
            // the honest rendering of that is the backdrop (see
            // `sole_empty_slot` above for the defect this fixes).
            crate::shell::windowing::windowing_mode::Layout::Parcel => !sole_empty_slot,
        };
        self.sync_empty_state(
            anything_on_screen,
            window_manager.windows.iter().any(|w| w.open),
        );

        // The taskbar, after the section pass so `current` is settled. Its own
        // signature gate means an unchanged taskbar costs one string compare.
        self.reconcile_taskbar(window_manager, mode, preset, current, &shown);

        // A window a verb asked to show, now that this frame has made it
        // visible (`Self::show_window`). ⚠ BEFORE the no-op return below:
        // showing a window that is already drawn changes no section, and the
        // first build put this after it — Alt+] then did nothing in the
        // scrolling column, where nothing else moves.
        if let Some((id, primary)) = self.pending_show.take() {
            match self.shadow_root.query_selector(&window_selector(id)) {
                Ok(Some(section)) => {
                    util::reveal(&section);
                    let field = primary
                        .then(|| section.query_selector("[data-window-primary]").ok().flatten())
                        .flatten();
                    let target = field.unwrap_or_else(|| section.clone());
                    if let Some(el) = target.dyn_ref::<web_sys::HtmlElement>() {
                        util::focus_in_place(el);
                    }
                    tracing::info!(window_id = id, primary, "show_window: shown");
                }
                _ => tracing::info!(window_id = id, "show_window: no section to show"),
            }
        }
        // Diagnostics: only count this as a rebuild if we actually
        // touched the DOM. Pure no-op frames (every window's hash
        // unchanged AND palette unchanged) are silently skipped.
        if !palette_changed && !any_section_changed {
            return;
        }

        self.rebuild_count += 1;
        self.rebuilds_since_log += 1;

        // Accumulate the culprit tally for this frame. `section_timings` holds
        // exactly the sections that rebuilt; the frame-level facts come from the
        // pass, because a forced sweep EXPLAINS a per-window tally rather than
        // adding to it. Both are recorded on every counted rebuild frame, not
        // only once the warning threshold is crossed — the interval that trips
        // the threshold is over by the time the threshold is read.
        self.rebuild_tally.note_frame(pass.forced, palette_changed, pass.closed);
        for (name, id, _) in &section_timings {
            self.rebuild_tally.note_section(name, *id as u64);
        }

        if frame_start - self.last_rebuild_log > 1000.0 {
            // Taken unconditionally: the tally is per-interval, and one that
            // survived a quiet second would keep naming a window that has gone
            // quiet — and would grow without bound.
            let attribution = self.rebuild_tally.take();
            if self.rebuilds_since_log > self.rebuild_rate_threshold {
                tracing::warn!(
                    rebuilds_per_sec = self.rebuilds_since_log,
                    total = self.rebuild_count,
                    // The half this warning shipped without: 32 of these lines
                    // in the 2026-09-15 crash capture named a rate and no
                    // window. `src/base/rebuild_attribution.rs` has the reasoning.
                    attributed_to = %attribution.summary(),
                    "DOM: HIGH REBUILD RATE"
                );
            }
            self.rebuilds_since_log = 0;
            self.last_rebuild_log = frame_start;
        }

        let elapsed = js_sys::Date::now() - frame_start;
        // Threshold raised from 16ms → 33ms (60fps → 30fps). Bulk
        // operations like peer-deletion fire many subscriptions and
        // routinely land in the 17–24ms range — not user-visible
        // but enough to spam the console. Sustained sub-30fps IS
        // visible, so 33ms keeps the alarm useful.
        if elapsed > 33.0 {
            // Per-window breakdown of which sections rebuilt + their
            // wall times. Peer-delete is the canonical case that fires
            // 3+ subscribed windows in one frame (Peer Mgmt, Peer
            // Connections, Key Manager) — the breakdown identifies the
            // expensive ones.
            let breakdown: String = section_timings
                .iter()
                .map(|(name, id, ms)| format!("{}#{}={:.1}ms", name, id, ms))
                .collect::<Vec<_>>()
                .join(", ");
            tracing::warn!(
                elapsed_ms = elapsed,
                palette_rebuilt = palette_changed,
                sections = breakdown,
                "DOM: SLOW REBUILD — exceeded 30fps budget"
            );
        }
    }

    /// Add or remove the empty-window-area hint to match whether the surface
    /// has anything on it. Idempotent: only touches the DOM on the transition.
    ///
    /// ⭐ **The condition is "is there anything to look at", not "is anything
    /// open"** — a measured defect, reported by the operator and confirmed in
    /// this function (`DESIGN-2026-10-26-b` §4.6). It used to key on `any_open`
    /// alone, so **minimizing the last window in `solo` layout left a blank
    /// surface**: windows were still open, so the hint was withheld, and
    /// `SoloFocus::Backdrop` renders nothing at all. You asked for the desktop
    /// and got a void.
    ///
    /// ⚠ So the *whole* question is passed in rather than re-derived here, and
    /// `showing_a_window` is the renderer's own answer from this same frame —
    /// not a second opinion about what the mode is doing.
    /// ⚠ **Two variants, because one string would be a LIE.** `windows.none_open`
    /// reads *"No windows open"*, and the state this fix made reachable is the
    /// opposite one: windows open, minimized, none on screen. B-36 flagged
    /// exactly that trap — *"the condition wants to be `focus == Backdrop`, but
    /// then the string is a lie"* — so `any_open` is passed in beside the first
    /// answer and picks the copy. The welcome legend (*"here is what the menu
    /// has"*) is also wrong for somebody who just minimized something, so the
    /// minimized variant is title + one line and nothing else.
    fn sync_empty_state(&mut self, showing_a_window: bool, any_open: bool) {
        if showing_a_window {
            if let Some((el, _)) = self.empty_state.take() {
                el.remove();
            }
            return;
        }
        // ⚠ The VARIANT is part of the state, not just the presence. Without
        // this, closing the last window while the minimized hint was up would
        // leave *"pick one from the taskbar"* on screen with nothing to pick.
        if self.empty_state.as_ref().is_some_and(|(_, m)| *m == any_open) {
            return;
        }
        if let Some((el, _)) = self.empty_state.take() {
            el.remove();
        }
        let el = build_empty_state(any_open);
        util::append(&self.window_area, &el);
        self.empty_state = Some((el, any_open));
    }

    /// Draw the **empty slots** — the places that exist with nothing in them.
    ///
    /// ⭐ This is the surface that makes the whole model visible, and it is the
    /// half `DESIGN-2026-10-26-b` §1.3 found KWin and FancyZones shipping
    /// without an affordance: they hold the slot and then make you *drag* a
    /// window into it (somebody wrote a third-party script purely to automate
    /// that). Ours says what it is and offers the one thing you would want.
    ///
    /// Rebuilt wholesale on a signature change rather than reconciled: unlike a
    /// window section there is no live DOM state in here to preserve — no
    /// iframe, no typing, no scroll position — so a diff would be cost without
    /// a benefit. The signature is the slot geometry plus the focus, which is
    /// everything these elements draw.
    fn sync_empty_slots(
        &mut self,
        slots: &[(usize, crate::shell::windowing::tiling::TileRect)],
        focus: usize,
        removable: bool,
    ) {
        let signature = slots
            .iter()
            .map(|(i, r)| format!("{i}:{:.4},{:.4},{:.4},{:.4}", r.x, r.y, r.w, r.h))
            // ⚠ `removable` is IN the signature. It changes which children get
            // built, and leaving it out would leave a dead `×` on screen
            // whenever the last-but-one slot went away without the geometry
            // changing — the whole class of bug this gate exists to avoid.
            .chain(std::iter::once(format!("f{focus}r{removable}")))
            .collect::<Vec<_>>()
            .join("|");
        if signature == self.last_slots_signature {
            return;
        }
        self.last_slots_signature = signature;
        for el in self.empty_slot_els.drain(..) {
            el.remove();
        }
        self.slot_closures.borrow_mut().clear();
        for (slot, rect) in slots {
            let el = util::create_element_with_class("div", "slot-empty"); // i18n-ignore — CSS class name
            util::set_attr(&el, "data-slot", &slot.to_string());
            if *slot == focus {
                util::set_attr(&el, "data-slot-focus", "1"); // i18n-ignore — attribute value
            }
            // ⭐ Placed by **the same writer a tile is placed by**, not by a
            // hand-rolled style string: an empty slot IS a slot, so if the two
            // ever disagreed the difference would be a stripe of backdrop in a
            // layout that claims to cover the surface. `SectionGeom::Tile` is
            // that writer, and reusing it is also what keeps the inline
            // properties identical down to the `calc()` text.
            Self::apply_section_geom(&el, SectionGeom::Tile(*rect));

            let inner = util::create_element_with_class("div", "slot-empty-inner"); // i18n-ignore — CSS class name
            let label = util::create_element_with_class("div", "slot-empty-label"); // i18n-ignore — CSS class name
            util::set_text(&label, &crate::i18n::t("parcel.slot.empty", &[]));
            util::append(&inner, &label);

            // S3: exactly one primary per group. Opening something here is it.
            let open_btn = components::button_el(
                &crate::i18n::t("parcel.slot.open_here", &[]),
                components::ButtonKind::Primary,
            );
            util::set_attr(&open_btn, "data-field", "slot-open");
            util::set_attr(&open_btn, "data-slot", &slot.to_string());
            {
                // Point the desk at this slot, then open the menu. The next
                // window opened lands here, because `Desk::sync` places a new
                // window in the empty slot nearest the focus — so "open
                // something here" is the existing decision function being
                // *told where you are looking*, not a second placement path.
                let (desks, so, rp, slot) =
                    (self.desks.clone(), self.shell_open.clone(), self.repaint.clone(), *slot);
                util::listen(
                    &open_btn,
                    "click",
                    move |ev| {
                        desks.borrow_mut().current_mut().set_focus(slot);
                        *so.borrow_mut() = true;
                        // Without this the window area's own click listener
                        // closes the menu again on the way back up.
                        ev.stop_propagation();
                        rp();
                    },
                    &self.slot_closures,
                );
            }
            util::append(&inner, &open_btn);

            // …and the way back out, which ships in the same increment as the
            // way in (§1.3a — a layout you can build and cannot leave is worse
            // than no layout).
            //
            // ⭐ **An `×` in the top-right corner, the operator's own
            // correction**: removing a slot belongs in its top-right corner,
            // the way a window is closed, not in a button in the middle of the
            // card. Right on the merits, and the reason is a vocabulary
            // one: **every other box on this surface is dismissed from its
            // top-right corner**, and a slot is a box. The mid-card button also
            // competed with `Open a window here` for the same glance, which
            // broke S3 (one primary per group) in spirit — two buttons stacked,
            // one of them destructive.
            //
            // ⚠ It is the SAME glyph as a window's close button and does a
            // different thing (removes the *place*; a window's `×` closes the
            // *window*). They are never on the same box — an empty slot has no
            // window in it, by definition — and the `title` says which. Same
            // metrics and same inset, which was the operator's second
            // correction about it (`.slot-close` in `style.rs`).
            //
            // ⚠⚠ **And it is not drawn at all when the removal would be
            // refused.** `Desk::remove_slot` returns `false` for the last slot,
            // so on an undivided desk this button was a control that did
            // nothing, every time, forever — *"you can't close the base slot,
            // so this is just a bug."* A refusal the surface could have known
            // about belongs in the surface, not in a click handler.
            // The split strip, on the empty slot too: dividing a slot you are
            // standing in front of is the same act as dividing one with a
            // window in it, and a person exploring will try it here first.
            util::append(
                &inner,
                &build_split_strip(
                    SplitTarget::Slot(*slot),
                    &self.desks,
                    &self.repaint,
                    &self.slot_closures,
                ),
            );
            util::append(&el, &inner);
            // After the inner column, so the corner button is on top of it.
            if removable {
                let close_btn = util::create_element_with_class("button", "slot-close"); // i18n-ignore — CSS class name
                util::set_text(&close_btn, "\u{00d7}"); // i18n-ignore — glyph
                util::set_attr(&close_btn, "data-field", "slot-remove");
                util::set_attr(&close_btn, "data-slot", &slot.to_string());
                // One glyph, so `title` is not an accessible name — the lesson
                // the split arrows were earned on, applied before shipping.
                let label = crate::i18n::t("parcel.slot.remove", &[]);
                util::set_attr(&close_btn, "title", &label);
                util::set_attr(&close_btn, "aria-label", &label);
                {
                    let (desks, rp, slot) = (self.desks.clone(), self.repaint.clone(), *slot);
                    util::listen(
                        &close_btn,
                        "click",
                        move |ev| {
                            // The occupant, if any, comes back out parked — the
                            // next `sync` re-homes it, which is the same path a
                            // window takes when its desk goes away.
                            desks.borrow_mut().current_mut().remove_slot(slot);
                            ev.stop_propagation();
                            rp();
                        },
                        &self.slot_closures,
                    );
                }
                util::append(&el, &close_btn);
            }
            util::append(&self.window_area, &el);
            self.empty_slot_els.push(el);
        }
    }

    /// Reconcile the **resize handles** — one per line between two tiles.
    ///
    /// ⚠⚠ **Two tiers, and which one runs is the entire correctness story.**
    ///
    /// - **Topology changed** (a split, a removal, a reset, a mode switch): the
    ///   layer is rebuilt. Keys come from [`crate::shell::windowing::parcel::Boundary::key`],
    ///   which names a boundary by its split and not by its position.
    /// - **Topology the same**: nothing is created or destroyed, and only the
    ///   four inline properties are written.
    ///
    /// A drag only ever moves a line, so it only ever takes the second path —
    /// which is why the element under the pointer survives it. Rebuilding on
    /// every geometry change would destroy the handle on its first pointer
    /// move, and the drag would end there with the pointer still down. That is
    /// not hypothetical: the window grip hit it, in a browser, and needed
    /// [`crate::shell::windowing::window_size::HOLD_STALE_MS`] to survive a rebuild it could not
    /// avoid. This layer avoids it instead.
    fn sync_dividers(&mut self, bounds: &[crate::shell::windowing::parcel::Boundary]) {
        let same_topology = self.divider_els.len() == bounds.len()
            && self
                .divider_els
                .iter()
                .zip(bounds)
                // ⛔ The axis too, not the key alone: columns turned to rows have the same keys, and
                // a column handle kept over a row line drags along the wrong axis (12-21).
                .all(|((_, had), want)| had.same_handle(want));
        if !same_topology {
            for (el, _) in self.divider_els.drain(..) {
                el.remove();
            }
            self.divider_closures.borrow_mut().clear();
            // ⚠ The handles a drag was reporting to are gone, so the drag is
            // over. Leaving it armed would make the next hover resize a
            // boundary nobody is holding.
            *self.divider_drag.borrow_mut() = None;
            for b in bounds {
                let el = build_divider(
                    b,
                    &self.desks,
                    &self.window_area,
                    &self.divider_drag,
                    &self.repaint,
                    &self.divider_closures,
                );
                apply_divider_geom(&el, b);
                util::append(&self.window_area, &el);
                self.divider_els.push((el, b.clone()));
            }
            return;
        }
        for ((el, had), want) in self.divider_els.iter_mut().zip(bounds) {
            if had != want {
                apply_divider_geom(el, want);
                *had = want.clone();
            }
        }
    }


    /// Compute a signature string that captures everything affecting
    /// the **command palette** (NOT individual window content). When
    /// this changes the palette is rebuilt; per-window sections are
    /// rebuilt independently based on their own content hash.
    fn compute_palette_signature(
        peers: &Peers,
        window_manager: &WindowManager,
        // ⚠ **The presentation order is IN the signature**, because the Open
        // Windows group is drawn from it. Without this, flipping the preference
        // changes no window, no title and no peer — so the signature would not
        // move, the palette would not rebuild, and the one list that is built
        // eagerly would keep the old order until something unrelated happened.
        shown: &[WindowId],
    ) -> String {
        let mut s = String::new();
        for id in shown {
            s.push_str(&format!("{id},"));
        }
        s.push(';');
        for win in &window_manager.windows {
            if win.open {
                s.push_str(&format!(
                    "{}:{}:{};",
                    win.id,
                    win.view.type_name(),
                    crate::shell::windowing::window::display_title(win.view.as_ref())
                ));
            }
        }
        // Peer list affects the peer selector dropdown.
        for pid in peers.peer_ids() {
            let display = crate::adapters::desktop::peer_display::PeerDisplay::classify(peers, &pid);
            let label = peers
                .peer_metadata(&pid)
                .and_then(|m| m.label)
                .unwrap_or_default();
            s.push_str(&format!("{}:{}:{};", pid, display, label));
        }
        s
    }

    /// Tear down and rebuild the command palette. Drops all palette
    /// closures (their DOM elements are about to be removed). Builds
    /// a fresh palette and stores its closures in `palette_closures`.
    fn rebuild_palette(
        &mut self,
        peers: &Peers,
        window_manager: &WindowManager,
        shown: &[WindowId],
    ) {
        util::clear_children(&self.palette);
        self.palette_closures.borrow_mut().clear();

        let system_pid = peers.system_peer_id().to_string();

        // Mobile: the palette collapses behind a split toggle bar so it doesn't
        // dominate the screen — `☰ Menu` (≈75%) reveals the spawn menu (`body`),
        // `Open Windows` (≈25%) reveals just the active-windows panel, each
        // independently. This lets a phone user pop their open windows in one tap
        // instead of opening the menu, expanding a group, then closing it again.
        // Desktop CSS hides the bar and always shows both (the sidebar is
        // unchanged). The shell's classes (`menu-open` / `windows-open`) gate the
        // two panels; toggle clicks recompute the class via `shell_class`.
        let open_count = window_manager.windows.iter().filter(|w| w.open).count();
        // No windows → nothing to show in the Open Windows panel. Keep it closed
        // so its toggle can't flash an empty panel (the 0-count jitter); the
        // toggle is also disabled below.
        if open_count == 0 {
            *self.windows_open.borrow_mut() = false;
        }
        let shell = util::create_element_with_class("div", "palette-shell");
        shell.set_class_name(&shell_class(
            *self.shell_open.borrow(),
            *self.windows_open.borrow(),
        ));

        let bar = util::create_element_with_class("div", "palette-bar");
        let menu_toggle = util::create_element_with_class("button", "palette-toggle");
        util::set_text(
            &menu_toggle,
            &format!("☰ {}", crate::i18n::t("windows.menu", &[])),
        );
        {
            let so = self.shell_open.clone();
            let wo = self.windows_open.clone();
            let shell_ref = shell.clone();
            let rp = self.repaint.clone();
            util::listen(
                &menu_toggle,
                "click",
                move |_| {
                    let now = !*so.borrow();
                    *so.borrow_mut() = now;
                    shell_ref.set_class_name(&shell_class(now, *wo.borrow()));
                    rp();
                },
                &self.palette_closures,
            );
        }
        util::append(&bar, &menu_toggle);

        let windows_toggle =
            util::create_element_with_class("button", "palette-windows-toggle");
        // Symbol + count instead of the word "Windows" — the word truncated to
        // "Window…" in the narrow (~25%) slot. ⧉ (two joined squares) reads as
        // "windows" without saying it; the count rides alongside.
        util::set_text(&windows_toggle, &format!("\u{29c9} {open_count}")); // i18n-ignore — glyph + count, language-neutral
        util::set_attr(&windows_toggle, "title", &crate::i18n::t("tooltip.open_windows", &[]));
        // Nothing to open at zero — disable so a tap is a no-op (no empty-panel
        // jitter). Re-enabled on the next rebuild once a window exists.
        if open_count == 0 {
            util::set_attr(&windows_toggle, "disabled", "");
        }
        {
            let so = self.shell_open.clone();
            let wo = self.windows_open.clone();
            let shell_ref = shell.clone();
            let rp = self.repaint.clone();
            util::listen(
                &windows_toggle,
                "click",
                move |_| {
                    let now = !*wo.borrow();
                    *wo.borrow_mut() = now;
                    shell_ref.set_class_name(&shell_class(*so.borrow(), now));
                    rp();
                },
                &self.palette_closures,
            );
        }
        util::append(&bar, &windows_toggle);
        util::append(&shell, &bar);

        let body = util::create_element_with_class("div", "palette-body");
        // A little header bar (mobile-only via CSS) so when both panels are open
        // it's obvious where the menu ends and the windows list begins.
        util::append(&body, &panel_head(&crate::i18n::t("windows.menu", &[])));
        util::append(&shell, &body);
        util::append(&self.palette, &shell);

        // Ensure the selected peer is still valid; default to the system peer.
        // The person's pick wins whenever it is loaded (`B-265`).
        {
            let all_ids = peers.peer_ids();
            let chosen = self.chosen_peer.borrow().clone();
            if !chosen.is_empty() && all_ids.contains(&chosen) {
                *self.selected_peer.borrow_mut() = chosen;
            }
            let current = self.selected_peer.borrow().clone();
            if current.is_empty() || !all_ids.contains(&current) {
                *self.selected_peer.borrow_mut() = system_pid.clone();
            }
        }

        // Peers we can actually bind a window to. The selector only earns its
        // space when there's a real choice — a single-peer user never sees it,
        // and their peer-scoped windows bind the system peer silently.
        let selectable: Vec<String> = peers
            .peer_ids()
            .into_iter()
            .filter(|pid| peers.has_peer_context(pid))
            .collect();
        if selectable.len() > 1 {
            self.append_peer_selector(&body, peers, &selectable);
        }

        // Grouped, collapsible spawn sections. The roster→group mapping lives in
        // `window_registry::window_groups`; only the everyday group starts open.
        for (cat, names) in crate::shell::windowing::window_registry::window_groups() {
            let open = self
                .group_open
                .borrow()
                .get(cat.key())
                .copied()
                .unwrap_or_else(|| cat.open_by_default());

            let details = util::create_element_with_class("details", "palette-group");
            if open {
                util::set_attr(&details, "open", "");
            }
            let summary = util::create_element("summary");
            util::set_text(&summary, &cat.label_i18n());
            util::append(&details, &summary);

            // Persist this group's open/closed state across rebuilds.
            {
                let go = self.group_open.clone();
                let key = cat.key();
                util::listen(
                    &details,
                    "toggle",
                    move |event: web_sys::Event| {
                        if let Some(el) = event.target() {
                            if let Some(d) = el.dyn_ref::<web_sys::HtmlDetailsElement>() {
                                go.borrow_mut().insert(key, d.open());
                            }
                        }
                    },
                    &self.palette_closures,
                );
            }

            for name in names {
                if let Some(wtype) = window_manager.types.iter().find(|t| t.name == name) {
                    self.append_spawn_button(&details, wtype, &system_pid);
                }
            }
            util::append(&body, &details);
        }

        // Active windows live in their own panel (own mobile toggle); on desktop
        // it sits below the spawn menu in the sidebar, as before.
        let windows = util::create_element_with_class("div", "palette-windows");
        util::append(&windows, &panel_head(&crate::i18n::t("windows.open_windows", &[])));
        self.append_active_windows(&windows, window_manager, shown);
        util::append(&shell, &windows);
    }

    /// Append a spawn button for `wtype`. System-scoped windows bind the system
    /// peer; peer-scoped windows bind whatever the selector last chose (the
    /// system peer when there's no selector).
    fn append_spawn_button(&self, parent: &Element, wtype: &WindowType, system_pid: &str) {
        let btn = util::create_element_with_class("button", "spawn-btn");
        util::set_text(&btn, &format!("+ {}", wtype.display_name()));
        // The window's identity key, which a rename of its caption does not
        // move. A gate finds the button by this, never by translated text
        // (11-30 (h): *Peer Connections* → *Connections* reddened two gates
        // that matched the caption).
        btn.set_attribute("data-window-type", wtype.name).ok();
        // What the window is FOR, one line (`B-389` item 4) — the same text the
        // Guide's reference and a command's description read.
        if let Some(about) = crate::i18n::window_description(wtype.name) {
            util::set_attr(&btn, "title", &about);
        }
        let actions_rc = self.pending_actions.clone();
        let rp = self.repaint.clone();
        let name: &'static str = wtype.name;
        match wtype.scope {
            WindowScope::System => {
                let pid = system_pid.to_string();
                let so = self.shell_open.clone();
                util::listen(
                    &btn,
                    "click",
                    move |_| {
                        actions_rc.push(Action::SpawnWindow {
                            type_name: name,
                            peer_id: Some(pid.clone()),
                            // The palette names a window, never a subject.
                            target: None,
                        });
                        *so.borrow_mut() = false; // auto-close the mobile menu
                        rp();
                    },
                    &self.palette_closures,
                );
            }
            WindowScope::Peer => {
                let sp = self.selected_peer.clone();
                let so = self.shell_open.clone();
                util::listen(
                    &btn,
                    "click",
                    move |_| {
                        let pid = sp.borrow().clone();
                        actions_rc.push(Action::SpawnWindow {
                            type_name: name,
                            peer_id: if pid.is_empty() { None } else { Some(pid) },
                            target: None,
                        });
                        *so.borrow_mut() = false; // auto-close the mobile menu
                        rp();
                    },
                    &self.palette_closures,
                );
            }
        }
        util::append(parent, &btn);
    }

    /// The peer selector that targets peer-scoped spawns. Only rendered when
    /// more than one peer is bindable (see caller).
    fn append_peer_selector(&self, parent: &Element, peers: &Peers, selectable: &[String]) {
        let label = util::create_element("h3");
        util::set_text(&label, &crate::i18n::t("label.peer", &[]));
        util::append(parent, &label);

        let select = util::create_element("select");
        util::set_attr(
            &select,
            "style",
            "width: 100%; margin-bottom: 8px; padding: 6px; background: var(--bg, #1a1a2e); \
             color: var(--text, #e0e0e0); border: 1px solid var(--border-strong, #444); border-radius: 3px; font-size: 0.85em;",
        );

        // Authoritative mode map, read once (not per peer).
        let modes = crate::adapters::storage::persistence::peer_modes();
        for pid in selectable {
            let option = util::create_element("option");
            util::set_attr(&option, "value", pid);
            // Glyph + alias-or-pid + role, e.g. "◆⛁ notes-store (backend (opfs))".
            let (_, glyph, role) = crate::adapters::desktop::peer_display::resolve_role(peers, pid, &modes);
            let name = crate::shell::views::display_name(peers, pid);
            util::set_text(&option, &format!("{} {} ({})", glyph, name, role));
            if *self.selected_peer.borrow() == *pid {
                util::set_attr(&option, "selected", "");
            }
            util::append(&select, &option);
        }

        {
            let (sp, cp) = (self.selected_peer.clone(), self.chosen_peer.clone());
            let rp = self.repaint.clone();
            util::listen(
                &select,
                "change",
                move |event: web_sys::Event| {
                    if let Some(target) = event.target() {
                        if let Some(sel) = target.dyn_ref::<web_sys::HtmlSelectElement>() {
                            *sp.borrow_mut() = sel.value();
                            *cp.borrow_mut() = sel.value();
                            rp();
                        }
                    }
                },
                &self.palette_closures,
            );
        }
        util::append(parent, &select);
    }

    /// Write one section's geometry. Called only when it actually changed.
    ///
    /// **Both arms clear what the other one sets**, which is the whole reason
    /// this is one function: a window that leaves the tiled arrangement must
    /// lose its `position`/`left`/`top`/`width`, or it stays pinned where its
    /// tile was while the flex column lays out around it — a window floating
    /// over the scrolling list, which is what the first version did.
    ///
    /// `position` is written inline rather than from the stylesheet so that a
    /// maximized window's `position: fixed` is never in a specificity fight
    /// with a mode selector: the inline rule is removed, so the class rule
    /// simply applies.
    /// What `data-size` says about an applied size: the number with its axis
    /// prefix, or `natural`. One function so the two axes cannot spell the
    /// *absence* of a size two different ways.
    fn applied_key(applied: crate::shell::windowing::window_size::Applied, prefix: &str) -> String {
        match applied {
            crate::shell::windowing::window_size::Applied::Px(px) => format!("{prefix}{px}"),
            crate::shell::windowing::window_size::Applied::Natural => "natural".to_string(), // i18n-ignore — attribute value
        }
    }

    fn apply_section_geom(section_el: &Element, geom: SectionGeom) {
        let Some(el) = section_el.dyn_ref::<web_sys::HtmlElement>() else { return };
        let style = el.style();
        match geom {
            SectionGeom::Tile(rect) => {
                let css = crate::shell::windowing::tiling::tile_css(rect, TILE_GAP_PX);
                let _ = style.set_property("position", "absolute"); // i18n-ignore — CSS
                let _ = style.set_property("left", &css.left); // i18n-ignore — CSS
                let _ = style.set_property("top", &css.top); // i18n-ignore — CSS
                let _ = style.set_property("width", &css.width); // i18n-ignore — CSS
                let _ = style.set_property("height", &css.height); // i18n-ignore — CSS
                let _ = section_el.set_attribute("data-size", "tile"); // i18n-ignore — attribute value
            }
            SectionGeom::Column(applied) => {
                for prop in ["position", "left", "top", "width"] {
                    let _ = style.remove_property(prop);
                }
                match applied {
                    crate::shell::windowing::window_size::Applied::Px(px) => {
                        let _ = style.set_property("height", &format!("{px}px")); // i18n-ignore — CSS
                    }
                    crate::shell::windowing::window_size::Applied::Natural => {
                        let _ = style.remove_property("height");
                    }
                }
                let _ = section_el.set_attribute("data-size", &Self::applied_key(applied, ""));
            }
            // The row's axis. ⚠ `height` is REMOVED, not left: a window that
            // was given a height in the column keeps that preference stored,
            // and writing it here would be the layout wearing another layout's
            // geometry. (The stylesheet's `height: auto !important` would win
            // anyway — which is exactly why removing it has to be deliberate
            // rather than relied on.)
            SectionGeom::Row(applied) => {
                for prop in ["position", "left", "top", "height"] {
                    let _ = style.remove_property(prop);
                }
                match applied {
                    crate::shell::windowing::window_size::Applied::Px(px) => {
                        let _ = style.set_property("width", &format!("{px}px")); // i18n-ignore — CSS
                    }
                    crate::shell::windowing::window_size::Applied::Natural => {
                        let _ = style.remove_property("width");
                    }
                }
                // ⚠ `w` prefixed, because `data-size` is read by the probe and
                // by a person in dev tools: a bare `720` next to a column's
                // bare `420` would be two numbers on two axes spelled the same.
                let _ = section_el.set_attribute("data-size", &Self::applied_key(applied, "w"));
            }
        }
    }

    /// Reconcile the taskbar: a start button plus one button per open window.
    ///
    /// Rebuilt only when its signature changes, the same two-tier discipline
    /// the palette uses — the taskbar sits beside a running app and a rebuild
    /// per frame would churn listeners for nothing.
    ///
    /// **The start button is the palette**, not a second menu: it flips
    /// `shell_open`, which is the same state the mobile `☰ Menu` toggle drives.
    /// One menu, two ways in.
    fn reconcile_taskbar(
        &mut self,
        window_manager: &WindowManager,
        mode: crate::shell::windowing::windowing_mode::WindowingMode,
        preset: crate::shell::windowing::tiling::TilePreset,
        current: Option<WindowId>,
        // ⭐ The presentation order, built once in `render` — **not**
        // `window_manager.windows`, which is spawn order. The bar used to read
        // spawn order unconditionally while the scrolling column read the
        // reverse, which is G2: the second button and the second card down the
        // column were different windows and nothing said so.
        shown: &[WindowId],
    ) {
        if !mode.wants_taskbar() {
            // Leave whatever is there; CSS hides it. Clearing would mean
            // rebuilding on every mode flip for no visible gain.
            return;
        }
        let open: Vec<(WindowId, String)> = shown
            .iter()
            .filter_map(|id| window_manager.get(*id))
            .map(|w| (w.id, crate::shell::windowing::window::display_title(w.view.as_ref())))
            .collect();
        // ⚠ The mode and the preset are both in the signature. Without the
        // mode, switching desktop→tiled leaves the arrangement button off the
        // bar (same windows, same current, unchanged signature); without the
        // preset the button's own label never updates after you press it.
        // …and in the parcel layout the DESKS are in it too: which windows are
        // off screen, which desk each one is on, and the desk roster itself all
        // change what the bar draws, and none of them changes the window set.
        let (roster, off_screen) = {
            let desks = self.desks.borrow();
            let here = desks.current();
            let off: Vec<(WindowId, Option<crate::shell::windowing::desk::DeskId>)> = open
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| here.slot_of(*id).is_none())
                .map(|id| (id, desks.desk_of(id)))
                .collect();
            (desks.roster(), off)
        };
        let signature = format!(
            "{}|{current:?}|{}|{}|{}|{roster:?}|{off_screen:?}",
            open.iter()
                .map(|(id, t)| format!("{id}:{t}"))
                .collect::<Vec<_>>()
                .join(","),
            *self.shell_open.borrow(),
            mode.key(),
            preset.key(),
        );
        if signature == self.last_taskbar_signature {
            return;
        }
        self.last_taskbar_signature = signature;
        util::clear_children(&self.taskbar);
        self.taskbar_closures.borrow_mut().clear();

        // -- Start: opens the command palette --
        let start = util::create_element_with_class("button", "tb-start"); // i18n-ignore — CSS class name
        util::set_text(&start, &crate::i18n::t("taskbar.start", &[]));
        util::set_attr(&start, "data-field", "taskbar-start");
        util::set_attr(&start, "title", &crate::i18n::t("taskbar.start_title", &[]));
        if *self.shell_open.borrow() {
            util::set_attr(&start, "data-open", "1"); // i18n-ignore — attribute value
        }
        {
            let (so, repaint) = (self.shell_open.clone(), self.repaint.clone());
            util::listen(
                &start,
                "click",
                move |_| {
                    let now = !*so.borrow();
                    *so.borrow_mut() = now;
                    repaint();
                },
                &self.taskbar_closures,
            );
        }
        util::append(&self.taskbar, &start);

        // -- One button per open window --
        let list = util::create_element_with_class("div", "tb-list"); // i18n-ignore — CSS class name
        for (wid, title) in &open {
            let btn = util::create_element_with_class("button", "tb-win"); // i18n-ignore — CSS class name
            // Char-safe truncation, for the same reason the palette's list does
            // it: a multibyte boundary at a byte index panics, and a panic in
            // the render loop takes the app down (D13).
            let short = if title.chars().count() > 24 {
                let head: String = title.chars().take(21).collect();
                format!("{head}...")
            } else {
                title.clone()
            };
            util::set_text(&btn, &short);
            util::set_attr(&btn, "data-instance", &wid.to_string());
            util::set_attr(&btn, "data-field", "taskbar-window");
            util::set_attr(&btn, "title", title);
            if current == Some(*wid) {
                util::set_attr(&btn, "data-current", "1"); // i18n-ignore — attribute value
            }
            // ⭐ A window that is NOT on screen, and the bar is the only
            // place it exists — `display: none`, document intact. It has to
            // look different from a window you can see, or the bar is lying
            // about what is on screen.
            //
            // ⚠ **Two reasons to be off screen, and they are different
            // sentences**: *parked* (no slot anywhere — the bench) and *on
            // another desk*. Telling a person their window is "waiting" when it
            // is sitting on desk 3 is the kind of small lie that makes a
            // surface unlearnable, so the desk's number is in the tooltip.
            if let Some((_, on_desk)) = off_screen.iter().find(|(id, _)| id == wid) {
                util::set_attr(&btn, "data-parked", "1"); // i18n-ignore — attribute value
                match on_desk.and_then(|id| roster.iter().position(|(r, _, _)| *r == id)) {
                    Some(i) => {
                        util::set_attr(&btn, "data-desk", &(i + 1).to_string());
                        util::set_attr(
                            &btn,
                            "title",
                            &crate::i18n::t(
                                "taskbar.other_desk_title",
                                &[("title", title), ("desk", &(i + 1).to_string())],
                            ),
                        );
                    }
                    None => {
                        util::set_attr(
                            &btn,
                            "title",
                            &crate::i18n::t("taskbar.parked_title", &[("title", title)]),
                        );
                    }
                }
            }
            {
                // What this button does depends on the layout, and both
                // answers are "put this window where I can see it":
                //
                //   · `solo` — click the current window to minimize it (back
                //     to the backdrop), click any other to bring it up. One
                //     button, both directions, which is what a taskbar button
                //     does everywhere else and why minimize needs no second
                //     control.
                //   · `parcel` — put this window in the focused slot, swapping
                //     with whoever is there. ⭐ That is the operator's *"split
                //     and then move around"*, and it is also the ONLY way a
                //     parked window comes back. Before this, a taskbar click
                //     in the tiled mode set a value nothing read: the button
                //     was visibly there and did nothing at all.
                let (cur, desks, mode_cell, so, repaint, wid) = (
                    self.solo_focus.clone(),
                    self.desks.clone(),
                    self.mode_cell.clone(),
                    self.shell_open.clone(),
                    self.repaint.clone(),
                    *wid,
                );
                util::listen(
                    &btn,
                    "click",
                    move |ev| {
                        // The taskbar sits under the open start menu; without
                        // this the menu stays up over the window you just
                        // picked.
                        *so.borrow_mut() = false;
                        if mode_cell.get().parcelled() {
                            // ⚠ Read, release, then mutate — a `RefCell`
                            // double borrow here would panic in a click
                            // handler (D13).
                            //
                            // ⭐ **Four cases, in this order, and the order is
                            // the whole content:**
                            //
                            //   · on this desk      → look at it;
                            //   · an EMPTY SLOT is on screen → **bring it
                            //     here**, wherever it was. ⭐⭐ That is the
                            //     only way to move a window BETWEEN desks, and
                            //     without it `+` made a desk you could not put
                            //     anything on: every click took you away to
                            //     the window instead. It is not a hidden mode
                            //     either — an empty slot is a visible place,
                            //     and *"a window you click fills the empty
                            //     place you are looking at"* is the same rule
                            //     §5.3 already ships for a new window;
                            //   · on ANOTHER desk   → go there (`reveal`, D8),
                            //     because focusing something invisible is the
                            //     held-but-not-drawn defect this repo has
                            //     already paid for;
                            //   · nowhere (parked)  → into the focused slot.
                            enum Act {
                                Look(usize),
                                Reveal,
                                Bring(usize),
                            }
                            let act = {
                                let d = desks.borrow();
                                let here = d.current();
                                match here.slot_of(wid) {
                                    Some(slot) => Act::Look(slot),
                                    None => match here.empty_slot_near(here.focus()) {
                                        Some(slot) => Act::Bring(slot),
                                        None if d.desk_of(wid).is_some() => Act::Reveal,
                                        None => Act::Bring(here.focus()),
                                    },
                                }
                            };
                            match act {
                                Act::Look(slot) => {
                                    desks.borrow_mut().current_mut().set_focus(slot)
                                }
                                Act::Reveal => {
                                    desks.borrow_mut().reveal(wid);
                                }
                                Act::Bring(slot) => {
                                    // ⚠ Across desks this is a MOVE: `place`
                                    // only knows about the desk it is on, so
                                    // the window would be in two slots at once
                                    // until the next `sync` deduplicated it —
                                    // and `sync` keeps the FIRST, which is the
                                    // desk we just took it off. `Desks::bring`
                                    // owns both halves.
                                    desks.borrow_mut().bring(slot, wid);
                                }
                            }
                        } else {
                            // Minimizing is `Backdrop`, NOT "nothing picked" —
                            // that distinction is the whole reason
                            // `SoloFocus` is an enum.
                            let next = {
                                use crate::shell::windowing::windowing_mode::SoloFocus;
                                if *cur.borrow() == SoloFocus::Window(wid) {
                                    SoloFocus::Backdrop
                                } else {
                                    SoloFocus::Window(wid)
                                }
                            };
                            *cur.borrow_mut() = next;
                        }
                        // Don't let this reach the desktop-dismiss listener as
                        // well — it would be harmless today but the two would
                        // be fighting over the same state.
                        ev.stop_propagation();
                        repaint();
                    },
                    &self.taskbar_closures,
                );
            }
            util::append(&list, &btn);
        }
        util::append(&self.taskbar, &list);

        // -- ⭐ The DESK STRIP, in the desks mode only ----------------------
        // `1 2 3 +`, before the arrangement button at the trailing end. Both
        // ends of the bar are pinned and only `.tb-list` scrolls (the operator
        // found what a scrolling BAR costs: enough windows pushed the one
        // control that undoes a layout off the end), so a strip here stays
        // reachable at any window count.
        //
        // ⚠ The buttons carry the desk's **id**, never its position, because
        // the position moves when a disposable desk is swept — §4.4's whole
        // point. The NUMBER on the face is the position, which is what a person
        // counts; the id is what the click acts on.
        if mode.desks_enabled() {
            let strip = util::create_element_with_class("div", "tb-desks"); // i18n-ignore — CSS class name
            for (i, (id, is_current, count)) in roster.iter().enumerate() {
                let b = util::create_element_with_class("button", "tb-desk"); // i18n-ignore — CSS class name
                util::set_text(&b, &(i + 1).to_string());
                util::set_attr(&b, "data-field", "taskbar-desk");
                util::set_attr(&b, "data-desk-id", &id.to_string());
                if *is_current {
                    util::set_attr(&b, "data-current", "1"); // i18n-ignore — attribute value
                }
                // Empty and full read differently, so switching is not a guess.
                if *count == 0 {
                    util::set_attr(&b, "data-vacant", "1"); // i18n-ignore — attribute value
                }
                util::set_attr(
                    &b,
                    "title",
                    &crate::i18n::t(
                        if *count == 0 {
                            "taskbar.desk_title_empty"
                        } else {
                            "taskbar.desk_title"
                        },
                        &[("n", &(i + 1).to_string())],
                    ),
                );
                {
                    let (desks, repaint, id) = (self.desks.clone(), self.repaint.clone(), *id);
                    util::listen(
                        &b,
                        "click",
                        move |ev| {
                            desks.borrow_mut().show_id(id);
                            ev.stop_propagation();
                            repaint();
                        },
                        &self.taskbar_closures,
                    );
                }
                util::append(&strip, &b);
            }
            // `+` — a desk you made, which is `kept` and therefore survives
            // going empty, unlike one overflow created for you (§4.4).
            let add = util::create_element_with_class("button", "tb-desk tb-desk-add"); // i18n-ignore — CSS class names
            util::set_text(&add, "+"); // i18n-ignore — glyph
            util::set_attr(&add, "data-field", "taskbar-desk-add");
            {
                let label = crate::i18n::t("taskbar.desk_add", &[]);
                util::set_attr(&add, "title", &label);
                // One glyph, so `title` is not an accessible name.
                util::set_attr(&add, "aria-label", &label);
            }
            {
                let (desks, repaint) = (self.desks.clone(), self.repaint.clone());
                util::listen(
                    &add,
                    "click",
                    move |ev| {
                        desks.borrow_mut().add();
                        ev.stop_propagation();
                        repaint();
                    },
                    &self.taskbar_closures,
                );
            }
            util::append(&strip, &add);
            util::append(&self.taskbar, &strip);
        }

        // -- The arrangement button, in the slot layouts only ----------------
        // One button that cycles, at the trailing end of the bar. The operator
        // asked for this surface directly — *"maybe we reuse the menu and the
        // taskbar"* — and it is the FancyZones model: the layout is a thing you
        // switch, from the bar, without opening a settings page.
        //
        // In desktop mode there is nothing to arrange (one window fills the
        // surface), so the button is absent rather than disabled.
        //
        // ⭐⭐ **It has ONE state now, and that is B-40's fix on the bar.** It
        // used to be two: the arrangement's name while a hidden `authored` bit
        // was false, and `Reset layout` once it flipped — so the only indicator
        // that the insertion semantics had changed was a button changing its
        // own label, which nobody reads as *opening a window now does something
        // different*. There is no bit to show any more: pressing this APPLIES
        // the next arrangement to the desk in view, every time, and nothing
        // else ever re-lays it.
        if mode.parcelled() {
            let btn = util::create_element_with_class("button", "tb-tile"); // i18n-ignore — CSS class name
            let label = crate::i18n::t(preset.label_key(), &[]);
            util::set_text(&btn, &label);
            util::set_attr(&btn, "data-field", "taskbar-tile-preset");
            util::set_attr(&btn, "data-preset", preset.key());
            util::set_attr(
                &btn,
                "title",
                &crate::i18n::t("taskbar.tile_preset_title", &[("preset", &label)]),
            );
            // The WRITE goes through the app tier (`Action::SetTilePreset`)
            // and not straight to the tree: the arrangement is a persisted
            // setting, and a renderer that wrote settings entities directly
            // would be a second writer for a value Settings already owns. The
            // renderer then sees the preset move and applies it (`last_arranged`),
            // which is the same path Settings takes — one applier, two triggers.
            let (actions_rc, repaint, next) =
                (self.pending_actions.clone(), self.repaint.clone(), preset.next());
            util::listen(
                &btn,
                "click",
                move |ev| {
                    actions_rc.push(Action::SetTilePreset(next));
                    ev.stop_propagation();
                    repaint();
                },
                &self.taskbar_closures,
            );
            util::append(&self.taskbar, &btn);
        }
    }

    /// The "Open Windows" group — focus/close controls for live instances.
    fn append_active_windows(
        &self,
        parent: &Element,
        window_manager: &WindowManager,
        // ⭐ The presentation order (`crate::shell::windowing::window_order`). This list and the
        // column it points at are the two halves of the operator's *"the open
        // windows stack … and the location and the view is actually not
        // matching"* — one sequence now, so clicking the second entry scrolls
        // to the second card.
        shown: &[WindowId],
    ) {
        let open_count = shown.len();
        let details = util::create_element_with_class("details", "palette-group");
        util::set_attr(&details, "open", "");
        let summary = util::create_element("summary");
        util::set_text(
            &summary,
            &crate::i18n::t(
                "windows.open_windows_count",
                &[("n", &open_count.to_string())],
            ),
        );
        util::append(&details, &summary);

        for win in shown.iter().filter_map(|id| window_manager.get(*id)) {
            let entry = util::create_element_with_class("div", "active-entry");
            // ⚠ The window this row stands for, so *"this list and the column
            // are one sequence"* is a claim an instrument can make. Without it
            // the only comparable thing is the truncated title, which is a
            // different string from the one in the window's own header.
            util::set_attr(&entry, "data-instance", &win.id.to_string());
            let title = crate::shell::windowing::window::display_title(win.view.as_ref());
            // Char-safe truncation: titles are static ASCII today, but a future
            // dynamic title (site/page name, app label with emoji) could put a
            // multibyte boundary at byte 27 — byte-slicing there would panic and
            // a panic in the render loop kills the app (D13).
            let short = if title.chars().count() > 30 {
                let head: String = title.chars().take(27).collect();
                format!("{head}...")
            } else {
                title
            };

            let span = util::create_element_with_class("span", "active-title");
            util::set_text(&span, &short);
            {
                let wid = win.id;
                let shadow = self.shadow_root.clone();
                let wo = self.windows_open.clone();
                let so = self.shell_open.clone();
                util::listen(
                    &span,
                    "click",
                    move |_| {
                        if let Ok(Some(el)) =
                            shadow.query_selector(&window_selector(wid))
                        {
                            util::reveal(&el);
                        }
                        // Mobile: collapse the Open Windows panel after focusing
                        // so the chosen window isn't hidden behind it. Update the
                        // shell class directly — focusing changes no palette
                        // signature, so there's no rebuild to apply it.
                        *wo.borrow_mut() = false;
                        if let Ok(Some(shell)) = shadow.query_selector(".palette-shell") {
                            shell.set_class_name(&shell_class(*so.borrow(), false));
                        }
                    },
                    &self.palette_closures,
                );
            }
            util::append(&entry, &span);

            let close_btn = util::create_element_with_class("button", "close-small");
            util::set_text(&close_btn, "\u{00d7}");
            util::set_attr(&close_btn, "title", &crate::i18n::t("tooltip.close_window", &[]));
            {
                let actions_rc = self.pending_actions.clone();
                let rp = self.repaint.clone();
                let wid = win.id;
                util::listen(
                    &close_btn,
                    "click",
                    move |_| {
                        actions_rc.push(Action::CloseWindow(wid));
                        rp();
                    },
                    &self.palette_closures,
                );
            }
            util::append(&entry, &close_btn);
            util::append(&details, &entry);
        }

        util::append(parent, &details);
    }

    /// Update the per-window sections. For each open window, compares
    /// its current `content_hash` against the previous frame's hash;
    /// only rebuilds the section if the hash changed. Windows whose
    /// `content_hash` returns `None` (legacy windows) get the
    /// `legacy_hash` parameter as their hash, which is computed once
    /// per frame from the same signals the old snapshot string
    /// included. Returns `true` if any section was added, removed,
    /// or rebuilt.
    fn update_window_sections(
        &mut self,
        peers: &Peers,
        window_manager: &WindowManager,
        timings_out: &mut Vec<(String, WindowId, f64)>,
        maximized: Option<WindowId>,
        dial_markers: &crate::adapters::connectivity::dial_markers::DialMarkers,
        connect_attempt: &crate::adapters::runtime::connect_attempt::ConnectAttempt,
        offer_attempt: &crate::adapters::runtime::offer_attempt::OfferAttempt,
        pull_attempt: &crate::adapters::runtime::pull_attempt::PullAttempt,
        provisioning_drifted: bool,
    ) -> SectionPass {
        use std::collections::HashSet;

        let mut any_changed = false;
        let mut closed = 0u64;

        // Locale switch: when the global generation advances, force EVERY open
        // window to rebuild this frame so its `t()` strings re-resolve — the
        // per-window dirty flags don't fire because no tree write occurred
        // (i18n P1, DESIGN §3.2 finding 1). Compared + consumed once per frame.
        let locale_gen = crate::i18n::locale_generation();
        let force_all = locale_gen != self.last_locale_generation;
        // The one forced input a mounted app is rebuilt for: a running app learns
        // its locale only at `init`, so a switch re-inits it on purpose.
        let locale_switched = force_all;
        self.last_locale_generation = locale_gen;

        // Same shape, same reason, different input: a reachability verdict is
        // written from inside the establisher's async negotiation, off this
        // loop, so no tree write happens and no per-window flag fires. Without
        // this compare the diagnosis renders only when something unrelated
        // happens to repaint the window — measured on the first `e2e-webrtc-nat`
        // run against the feature, where ~30 failed negotiations per side
        // produced the note on exactly one of the two browsers.
        let reach_gen = crate::adapters::connectivity::reachability::generation();
        let force_all = force_all || reach_gen != self.last_reachability_generation;
        self.last_reachability_generation = reach_gen;

        // And once more for a body a render read as *loading*: it lands in the
        // SDK's copy off this loop (B-161).
        let copy_gen = entity_sdk::body_copy::generation();
        let force_all = force_all || copy_gen != self.last_body_copy_generation;
        self.last_body_copy_generation = copy_gen;

        // And for the connector mirror the reload notice reads: rewritten off this loop since the
        // reconcile reads by dispatch (`B-192`).
        let mirror_gen = crate::adapters::connectivity::connectors::mirror_generation();
        let force_all = force_all || mirror_gen != self.last_mirror_generation;
        self.last_mirror_generation = mirror_gen;

        // And for a reach window opening or closing: *Reconnect* opens one and
        // the clock closes it, neither through the tree, and the row that says
        // *trying* is drawn from it (12-18: Reconnect pressed, nothing moved).
        let reach_window_gen = crate::adapters::connectivity::reach_window::generation();
        let force_all = force_all || reach_window_gen != self.last_reach_window_generation;
        self.last_reach_window_generation = reach_window_gen;

        // Determine which windows are currently open.
        let open_ids: HashSet<WindowId> = window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| w.id)
            .collect();

        // Remove sections for windows that are no longer open.
        // Dropping the WindowSectionState drops its closures, which
        // dereferences the JS-side functions.
        let to_remove: Vec<WindowId> = self
            .window_sections
            .keys()
            .filter(|id| !open_ids.contains(id))
            .copied()
            .collect();
        for id in to_remove {
            if let Some(state) = self.window_sections.remove(&id) {
                state.section_el.remove();
                content_site::retire_window_document(id);
                // …and its QR scanner, whose camera would otherwise stay on.
                peer_connections::retire_window_scanner(id);
                any_changed = true;
                // Counted, because this is the one producer of a rebuild that
                // leaves NO timing entry — an attribution that could not name it
                // would print an empty culprit list for a real frame.
                closed += 1;
            }
        }

        // For each open window, ensure its section exists and is fresh.
        // Each window owns a `WindowWatch` whose dirty flag gates
        // rebuilds. The flag is flipped by L0 subscriptions on the
        // tree paths the window's render reads.
        for win in &window_manager.windows {
            if !win.open {
                continue;
            }

            let watch = win.view.watch();
            // First-render seed: a brand-new section must build even if
            // the watch happened to be clean.
            let first = !self.window_sections.contains_key(&win.id);
            // `take_dirty()` must run every iteration to clear the flag, even
            // when `force_all` or `first` will rebuild anyway.
            let dirty = watch.take_dirty() | self.deferred_rebuild.remove(&win.id);
            // A mounted app is not rebuilt by the every-window pass, a locale switch
            // aside: that pass replaced its iframe and restarted it whenever a read
            // landed — which, past the store's memory cache, is every window opened
            // (`B-247`). Its own flag still rebuilds it.
            let forced = locale_switched || (force_all && !win.view.holds_live_document());
            if !dirty && !first && !forced {
                continue;
            }
            // A rebuild replaces the grip, and a replaced grip ends a drag in
            // progress (`window_size::holding`). Hold it until the release.
            if !first && crate::shell::windowing::window_size::holding(win.id, js_sys::Date::now()) {
                self.deferred_rebuild.insert(win.id);
                continue;
            }
            any_changed = true;
            let section_start = js_sys::Date::now();

            // Get or create the section state. New sections get a
            // fresh section element appended to window_area.
            if first {
                let section_el =
                    util::create_element_with_class("section", "window");
                util::set_attr(&section_el, "data-instance", &win.id.to_string());
                // Focusable by a verb, never by Tab (`-1`): showing a window
                // (`Self::show_window`) puts focus ON it, which is how Alt+]
                // knows where you are on the next press (`crate::shell::keyboard`).
                util::set_attr(&section_el, "tabindex", "-1");
                // The reconcile writes this on every change of height; a window
                // starts natural, so say so rather than leave it unset.
                util::set_attr(&section_el, "data-size", "natural"); // i18n-ignore — attribute value
                // Bound peer-id — lets e2e helpers / DOM consumers
                // disambiguate multiple windows of the same type bound
                // to different peers (e.g., one Shell per backend
                // Worker in the cross-Worker e2e flow).
                let pid = win.view.peer_id();
                if !pid.is_empty() {
                    util::set_attr(&section_el, "data-peer-id", pid);
                }
                // The window's identity key, as on its palette button: a gate
                // finds a window by this, never by its translated title.
                util::set_attr(&section_el, "data-window-type", win.view.type_name());
                // Prepend (not append): newest window shows at the TOP of the
                // stack, so a fresh spawn is immediately visible instead of
                // pushed to the bottom of a scrolled window-area (and the
                // autofocus/scroll-into-view lands at the top, not the bottom).
                util::prepend(&self.window_area, &section_el);
                let scroll_marks: util::ScrollMarks = Default::default();
                let scroll_scope = std::rc::Rc::new(std::cell::RefCell::new(win.view.scroll_scope()));
                let on_scroll = util::listen_for_scroll(&section_el, scroll_marks.clone(), scroll_scope.clone());
                self.window_sections.insert(
                    win.id,
                    WindowSectionState {
                        section_el,
                        // Transient placeholder; the real maximize button is
                        // assigned during the header build below (which runs on
                        // every rebuild, first included) before any reconcile.
                        max_btn: util::create_element("button"),
                        app_el: util::create_element("span"),
                        // A fresh section is a plain column entry; the reconcile
                        // below gives it a tile on the same frame if tiling is
                        // in force.
                        geom: SectionGeom::Column(crate::shell::windowing::window_size::Applied::Natural),
                        closures: crate::shell::windowing::window::new_closure_vec(),
                        drafts: std::rc::Rc::new(std::cell::RefCell::new(
                            std::collections::HashMap::new(),
                        )),
                        choosers: Default::default(),
                        view_state: Default::default(),
                        scroll_marks,
                        scroll_scope,
                        _on_scroll: on_scroll,
                    },
                );
            }

            // Borrow split: we need to access self.pending_actions and
            // self.repaint while also mutating the section state.
            // Pull what we need into locals first.
            let pending_actions = self.pending_actions.clone();
            let repaint = self.repaint.clone();
            // For the header's surface button, which means MINIMIZE in a
            // one-at-a-time mode and MAXIMIZE otherwise. Read from the cell at
            // click time, not captured as a value: a section built in stack
            // mode is not rebuilt when the mode changes, so a captured mode
            // would make the button do the wrong thing for the rest of the
            // window's life.
            let mode_cell = self.mode_cell.clone();
            let desktop_focus = self.solo_focus.clone();
            // Same reason as `mode_cell`: the strip's buttons outlive every
            // parcel change, so they hold the desks and ask at click time.
            let desks = self.desks.clone();

            let state = self.window_sections.get_mut(&win.id).unwrap();

            // What the window shows now: its scroll positions are kept per scope.
            let scope = win.view.scroll_scope();
            let scope_moved = *state.scroll_scope.borrow() != scope;
            *state.scroll_scope.borrow_mut() = scope.clone();
            // What the person opened belongs to the place they opened it in.
            if scope_moved {
                state.view_state.clear();
            }
            // …and the field a person is typing in, with its cursor.
            let held_focus = util::capture_focus(&state.section_el);

            // ⭐ `B-270`: a window that redraws in place renders into a detached
            // element, reconciled into the live section below, and keeps its
            // previous listeners until the new ones are on the kept elements.
            // Every other window is cleared and rebuilt, as before.
            let in_place = win.view.redraws_in_place() && morph_enabled();
            let target: web_sys::Element = if in_place {
                util::create_element("div")
            } else {
                state.section_el.clone()
            };
            let mut previous = Some(std::mem::take(&mut *state.closures.borrow_mut()));
            if !in_place {
                previous = None;
                util::clear_children(&state.section_el);
            }

            // Build header (title + peer badge + close button).
            let header = util::create_element("header");
            let h3 = util::create_element("h3");
            util::set_text(&h3, &win.view.title());
            util::append(&header, &h3);
            let app_el = util::create_element_with_class("span", "win-app"); // i18n-ignore — CSS class name
            util::set_attr(&app_el, "style", crate::shell::dom::theme::WINDOW_APP_LABEL);
            util::set_attr(&app_el, "data-field", "window-running-app");
            match win.view.running_app() {
                Some(app) => util::set_text(&app_el, &app),
                None => util::set_attr(&app_el, "hidden", ""),
            }
            util::append(&header, &app_el);
            state.app_el = app_el;

            let pid = win.view.peer_id();
            if !pid.is_empty() {
                let badge = util::create_element("span");
                let modes = crate::adapters::storage::persistence::peer_modes();
                let (kind, glyph, role) =
                    crate::adapters::desktop::peer_display::resolve_role(peers, pid, &modes);
                let color = match kind {
                    crate::adapters::desktop::peer_display::PeerDisplay::Primary => "var(--peer-primary, #6b8)",
                    crate::adapters::desktop::peer_display::PeerDisplay::Local => "var(--peer-local, #8ab)",
                    crate::adapters::desktop::peer_display::PeerDisplay::Remote => "var(--peer-remote, #b8a)",
                };
                // Glyph (role/type) + alias-or-pid, e.g. "◆⛁ notes-store".
                let name = crate::shell::views::display_name(peers, pid);
                util::set_text(&badge, &format!("{} {}", glyph, name));
                util::set_attr(
                    &badge,
                    "title",
                    &format!(
                        "{} · {} · {}",
                        name,
                        role,
                        crate::shell::views::short_pid(pid),
                    ),
                );
                util::set_attr(
                    &badge,
                    "style",
                    &format!(
                        "font-size: 0.65em; color: {}; border: 1px solid {}; \
                         border-radius: 3px; padding: 1px 5px; margin-inline-start: 8px; \
                         font-family: monospace; vertical-align: middle;",
                        color, color,
                    ),
                );
                util::append(&header, &badge);
            }

            // The tools slot (`B-249`): a view whose controls belong in the title
            // bar fills it (the app player's back and actions), so an app window
            // has ONE bar. Empty otherwise, and fresh at every rebuild.
            let header_tools = util::create_element_with_class("div", "win-tools"); // i18n-ignore — CSS class name
            util::set_attr(&header_tools, "data-field", "window-tools");
            util::append(&header, &header_tools);

            // Right-side control cluster: split + maximize/restore + close.
            let is_max = maximized == Some(win.id);
            let ctls = util::create_element_with_class("div", "winctls");

            // ⊞ and its four arrows. Present in every mode and shown by CSS
            // only under `data-layout="parcel"`, for the same reason the
            // taskbar is built in every mode: a mode switch must never be a
            // structural change to the tree a running app's iframe lives in.
            util::append(
                &ctls,
                &build_split_strip(
                    SplitTarget::Window(win.id),
                    &desks,
                    &repaint,
                    &state.closures,
                ),
            );

            // The surface button. **Maximize ↔ restore in a stacking mode
            // (reframe §4-B); MINIMIZE in a one-at-a-time mode**, where the
            // window already fills the surface and "maximize" means nothing.
            // The glyph is reconciled per frame in `render`, so this initial
            // value only has to be right for the first paint.
            let max_btn = util::create_element_with_class("button", "winctl");
            util::set_attr(&max_btn, "data-field", "window-surface");
            // From the cell rather than a parameter: the reconcile sets it
            // before this runs, and it is the same value the click handler
            // below reads — one source, so the glyph and the behaviour cannot
            // disagree.
            let one_at_a_time = mode_cell.get().one_at_a_time();
            util::set_text(&max_btn, surface_btn_glyph(one_at_a_time, is_max));
            util::set_attr(
                &max_btn,
                "title",
                &crate::i18n::t(surface_btn_tooltip(one_at_a_time, is_max), &[]),
            );
            {
                let actions_rc = pending_actions.clone();
                let rp = repaint.clone();
                let wid = win.id;
                let (mode_cell, focus) = (mode_cell.clone(), desktop_focus.clone());
                util::listen(
                    &max_btn,
                    "click",
                    move |_| {
                        if mode_cell.get().one_at_a_time() {
                            // Minimize: show the desktop. `Backdrop`, not
                            // "unset" — see `SoloFocus`.
                            *focus.borrow_mut() = crate::shell::windowing::windowing_mode::SoloFocus::Backdrop;
                        } else {
                            actions_rc.push(Action::ToggleMaximizeWindow(wid));
                        }
                        rp();
                    },
                    &state.closures,
                );
            }
            util::append(&ctls, &max_btn);
            // Grow (`B-240`), one per axis; the stylesheet shows the one this
            // layout's grip has. ⚠ AFTER the surface button, never before: the
            // first `.winctl` in a header has been the surface button for every
            // gate and probe that predates a name for it (`desktop-probe`,
            // `throttle-probe`, two e2e gates) — Grow first made them press Grow.
            for axis in [GripAxis::Height, GripAxis::Width] {
                util::append(
                    &ctls,
                    &build_grow_button(axis, &state.section_el, win.id, &pending_actions, &repaint, &state.closures),
                );
            }
            // Hold the button so the per-frame reconcile can flip its glyph
            // without rebuilding the section (the toggle no longer marks dirty).
            state.max_btn = max_btn;

            let close_btn = util::create_element_with_class("button", "close");
            util::set_text(&close_btn, "\u{00d7}");
            util::set_attr(&close_btn, "title", &crate::i18n::t("tooltip.close_window", &[]));
            {
                let actions_rc = pending_actions.clone();
                let rp = repaint.clone();
                let wid = win.id;
                util::listen(
                    &close_btn,
                    "click",
                    move |_| {
                        actions_rc.push(Action::CloseWindow(wid));
                        rp();
                    },
                    &state.closures,
                );
            }
            util::append(&ctls, &close_btn);
            util::append(&header, &ctls);
            util::append(&target, &header);

            // Reflect maximized state on the section (the `.maximized` CSS
            // rule promotes it to the full-screen surface). Set during the
            // rebuild; also reconciled every frame below as a safety net.
            state
                .section_el
                .set_class_name(if is_max { "window maximized" } else { "window" }); // i18n-ignore — CSS class names

            // A subscription the substrate refused (`B-186`): say so on the
            // window itself. Drawn here, for every window, because a window
            // that is not told cannot tell anyone — it keeps showing what it
            // read last.
            for refused in watch.refused() {
                let note = crate::shell::dom::components::notice(&crate::i18n::t(
                    "watch.refused",
                    &[("prefix", &refused.prefix), ("reason", &refused.reason)],
                ));
                util::set_attr(&note, "data-field", "watch-refused");
                util::set_attr(&note, "data-prefix", &refused.prefix);
                util::append(&target, &note);
            }

            // Window content — call the view's render_dom with a
            // DomCtx that captures THIS section's closures.
            let content = util::create_element_with_class("div", "window-content");
            // ⛔ The window's own scroller keeps its place across a rebuild, in
            // EVERY window, by default. It was opt-in, and two views opted in, so
            // a click anywhere else (a Settings checkbox) redrew the window at
            // the top whenever it scrolled itself — a slot, solo, maximized.
            util::set_attr(&content, "data-scroll-key", "window-content"); // i18n-ignore — attribute value
            let ctx = util::DomCtx {
                window_id: win.id,
                actions: pending_actions,
                repaint,
                closures: state.closures.clone(),
                drafts: state.drafts.clone(),
                choosers: state.choosers.clone(),
                view_state: state.view_state.clone(),
                dial_markers: dial_markers.clone(),
                connect_attempt: connect_attempt.clone(),
                offer_attempt: offer_attempt.clone(),
                pull_attempt: pull_attempt.clone(),
                provisioning_drifted,
                header_tools: Some(header_tools),
            };

            #[cfg(feature = "measurement")]
            let render_start = js_sys::Date::now();
            #[cfg(feature = "measurement")]
            let counters_before = crate::base::frame_counters::snapshot();

            win.view.render_dom(&content, peers, &ctx);
            // S9: every table's cells know their column, for the narrow layout.
            crate::shell::dom::components::label_table_cells(&content);

            #[cfg(feature = "measurement")]
            {
                let render_elapsed = js_sys::Date::now() - render_start;
                let (d_get, d_list) =
                    crate::base::frame_counters::diff_since(counters_before);
                tracing::info!(
                    window = %win.view.title(),
                    window_id = win.id,
                    render_ms = format!("{:.2}", render_elapsed),
                    get_entity = d_get,
                    tree_listing = d_list,
                    "window render"
                );
            }

            util::append(&target, &content);
            // Both axes, every time: which one is on screen is the layout's
            // answer (`style.rs`'s positive list), and building only the one
            // the current layout wants would make a mode switch a structural
            // change to this section — which is the one thing it must not be.
            for axis in [GripAxis::Height, GripAxis::Width] {
                util::append(
                    &target,
                    &build_size_grip(
                        axis,
                        &state.section_el,
                        win.id,
                        &self.pending_actions,
                        &self.repaint,
                        &state.closures,
                    ),
                );
            }

            // Put every scroller back where the person left it, now that the
            // rebuilt content is attached ([`util::ScrollMarks`]). Focus first:
            // focusing can scroll, and the scroll restore wins.
            if in_place {
                // No keeper: what did not change is the same element.
                morph::morph_children(&state.section_el, &target, win.view.type_name());
                util::retarget_listeners(&state.closures, win.view.type_name());
                drop(previous);
                state.app_el = morph::live(&state.app_el);
                state.max_btn = morph::live(&state.max_btn);
                // …except where the window navigated: the kept scrollers still hold
                // the last place's scroll, so a new place opens at its top, or where
                // the person left it (`WindowView::scroll_scope`).
                if scope_moved {
                    util::reset_scrolls(&state.section_el);
                    util::restore_scroll_marks(&state.section_el, &state.scroll_marks, &scope);
                } else {
                    // A net, not a keeper: only what the morph REPLACED rather than
                    // kept — an unkeyed block that changed shape, a moved row —
                    // lost its scroll or the focus, and only that is put back
                    // (`B-270`, 12-06 review).
                    util::restore_lost_scroll_marks(&state.section_el, &state.scroll_marks, &scope);
                }
                if held_focus.is_some()
                    && util::active_in(&state.section_el).is_none_or(|a| !state.section_el.contains(Some(&a)))
                {
                    util::restore_focus(&state.section_el, held_focus);
                }
            } else {
                util::restore_focus(&state.section_el, held_focus);
                util::restore_scroll_marks(&state.section_el, &state.scroll_marks, &scope);
            }

            timings_out.push((
                win.view.type_name().to_string(),
                win.id,
                js_sys::Date::now() - section_start,
            ));
        }

        SectionPass { any_changed, forced: force_all, closed }
    }
}

/// Whether a window that opts in redraws in place (`B-270`). `?morph=0` turns it
/// off for the session: the escape hatch if a reconcile misbehaves in the field,
/// and the control arm of its e2e gate. Read once.
fn morph_enabled() -> bool {
    thread_local! {
        static ON: bool = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .is_none_or(|s| !s.trim_start_matches('?').split('&').any(|part| part == "morph=0"));
    }
    ON.with(|on| *on)
}

/// Rebuilds per second above which `DOM: HIGH REBUILD RATE` fires.
///
/// 10 in the product. `?rebuildrate=<n>` lowers it, so the branch — and with it
/// the attribution line — is reachable from a scenario a test harness can
/// actually build; churning eleven rebuilds a second on purpose is not. A test
/// affordance, never set by anything shipped, and it can only ever make the
/// warning *more* talkative.
fn rebuild_rate_threshold() -> u64 {
    const DEFAULT: u64 = 10;
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|s| {
            s.trim_start_matches('?')
                .split('&')
                .find_map(|part| part.strip_prefix("rebuildrate=")?.parse::<u64>().ok())
        })
        .unwrap_or(DEFAULT)
}

/// What one pass over the window sections did — the facts
/// [`crate::base::rebuild_attribution`] needs to name a culprit.
///
/// `forced` is carried out rather than inferred at the call site because it is
/// the difference between *one window rebuilding eleven times* and *eleven
/// windows rebuilt once by a moving generation counter*, which produce an
/// identical per-window tally and implicate opposite things.
struct SectionPass {
    any_changed: bool,
    forced: bool,
    closed: u64,
}

/// Which dimension a size grip drags.
///
/// ⭐ **The same control on the other axis, not a second control.** A window
/// has exactly one adjustable dimension and the layout decides which: the
/// scrolling column gives it the surface's width, so the person sets the
/// height; the scrolling row gives it the surface's height, so the person sets
/// the width. One builder, one set of handlers, one visual language
/// (`style.rs`'s shared pill) — because *drag this edge* is one verb.
///
/// ⚠ The keys are the ones [`crate::shell::windowing::parcel::Boundary`]'s handles already use
/// (`x` moves an edge left/right, `y` moves one up/down), so the stylesheet has
/// one axis vocabulary for every handle on the surface rather than two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GripAxis {
    /// The window's **height** — a strip along the bottom edge. `Layout::Scroll`.
    Height,
    /// The window's **width** — a strip down the trailing edge. `Layout::Row`.
    Width,
}

impl GripAxis {
    /// The `data-axis` value, and what the stylesheet selects on.
    fn key(self) -> &'static str {
        match self {
            GripAxis::Height => "y",
            GripAxis::Width => "x",
        }
    }

    /// `aria-orientation` for `role="separator"`: a separator that moves an
    /// edge up and down **is** a horizontal one.
    fn aria_orientation(self) -> &'static str {
        match self {
            GripAxis::Height => "horizontal",
            GripAxis::Width => "vertical",
        }
    }

    fn tooltip_key(self) -> &'static str {
        match self {
            GripAxis::Height => "tooltip.window_size_grip",
            GripAxis::Width => "tooltip.window_width_grip",
        }
    }
}

/// **Grow** (`B-240`): one press makes the window half a screen taller (or, in
/// the row layout, wider), then brings its far edge into view. The grip only
/// gains the pixels left below it, so the last window in the column took many
/// drags, each ending with the grip off-screen.
///
/// The same remembered size the grip's release and its arrow keys write
/// ([`Action::SetWindowSize`] / [`Action::SetWindowWidth`]); the live size bridges
/// the frame before the action lands, as the grip's does. ⚠ **One button per
/// axis, both always built**, shown by the stylesheet in exactly the layouts that
/// show that axis's grip (`.win-grow[data-axis]`) — a mode switch must never be
/// a structural change to the tree a running app's iframe lives in.
fn build_grow_button(
    axis: GripAxis,
    section: &Element,
    wid: WindowId,
    actions: &Inbox<Action>,
    repaint: &crate::shell::windowing::window::RepaintFn,
    closures: &crate::shell::windowing::window::ClosureVec,
) -> Element {
    use crate::shell::windowing::window_size::{clamp_px, clamp_w, set_live, set_live_width, SizePref};
    let btn = util::create_element_with_class("button", "winctl win-grow"); // i18n-ignore — CSS class names
    util::set_attr(&btn, "data-field", "window-grow");
    util::set_attr(&btn, "data-axis", axis.key());
    let (glyph, tip) = match axis {
        GripAxis::Height => ("\u{21d5}", "tooltip.window_grow"),
        GripAxis::Width => ("\u{21d4}", "tooltip.window_grow_wide"),
    };
    util::set_text(&btn, glyph);
    let label = crate::i18n::t(tip, &[]);
    util::set_attr(&btn, "title", &label);
    util::set_attr(&btn, "aria-label", &label);
    let (actions, rp, section) = (actions.clone(), repaint.clone(), section.clone());
    util::listen(
        &btn,
        "click",
        move |_| {
            let Some(el) = section.dyn_ref::<web_sys::HtmlElement>() else { return };
            match axis {
                GripAxis::Height => {
                    let screen = web_sys::window()
                        .and_then(|w| w.inner_height().ok())
                        .and_then(|h| h.as_f64())
                        .unwrap_or(0.0);
                    let px = clamp_px(el.offset_height() as f64 + screen / 2.0);
                    set_live(wid, Some(px));
                    actions.push(Action::SetWindowSize(wid, Some(SizePref::Height(px))));
                }
                GripAxis::Width => {
                    // Half of what the row shows, not of the screen: the row is
                    // the scroller, and the taskbar or a side panel can narrow it.
                    let shown = section.parent_element().map(|a| a.client_width() as f64).unwrap_or(0.0);
                    let px = clamp_w(el.offset_width() as f64 + shown / 2.0);
                    set_live_width(wid, Some(px));
                    actions.push(Action::SetWindowWidth(wid, Some(px)));
                }
            }
            rp();
            util::reveal_far_edge_after_frame(&section, matches!(axis, GripAxis::Width));
        },
        closures,
    );
    btn
}

/// The grip along a window's bottom (or trailing) edge: drag to set the
/// window's height (or width), double-click to forget it, arrow keys for a
/// step, Home to forget.
///
/// **It writes no size itself.** A drag records the size in progress with
/// [`crate::shell::windowing::window_size::set_live`] / `set_live_width` and asks for a frame;
/// the renderer's reconcile is the one applier (see that module for why). On
/// release the size becomes the remembered one through
/// [`Action::SetWindowSize`] / [`Action::SetWindowWidth`].
///
/// Pointer events, captured for the drag, so one handler serves a mouse, a pen
/// and a finger — and a drag that leaves the grip (it always does, the grip is
/// a few pixels thick) keeps reporting to it.
///
/// ⚠ **Both grips are built for every window in every layout**, and the
/// stylesheet shows the one that layout has. Same reason the taskbar and the
/// split strip are: a mode switch must never be a structural change to the tree
/// a running app's iframe lives in.
fn build_size_grip(
    axis: GripAxis,
    section: &Element,
    wid: WindowId,
    actions: &Inbox<Action>,
    repaint: &crate::shell::windowing::window::RepaintFn,
    closures: &crate::shell::windowing::window::ClosureVec,
) -> Element {
    use crate::shell::windowing::window_size::{set_held, SizePref, STEP_PX};
    let grip = util::create_element_with_class("div", "win-grip"); // i18n-ignore — CSS class name
    util::set_attr(&grip, "data-field", "window-size-grip");
    util::set_attr(&grip, "data-axis", axis.key());
    util::set_attr(&grip, "role", "separator");
    util::set_attr(&grip, "aria-orientation", axis.aria_orientation());
    util::set_attr(&grip, "tabindex", "0");
    let label = crate::i18n::t(axis.tooltip_key(), &[]);
    util::set_attr(&grip, "title", &label);
    util::set_attr(&grip, "aria-label", &label);

    // ⚠ One closure per axis-dependent step, resolved HERE rather than branched
    // inside five event handlers: the five have to agree about which dimension
    // they are measuring, clamping and writing, and a `match` in each is five
    // places for them to stop agreeing.
    let clamp: fn(f64) -> u32 = match axis {
        GripAxis::Height => crate::shell::windowing::window_size::clamp_px,
        GripAxis::Width => crate::shell::windowing::window_size::clamp_w,
    };
    let size_of = move |section: &Element| {
        section
            .dyn_ref::<web_sys::HtmlElement>()
            .map(|e| match axis {
                // The window's whole OUTER box, which is what the reconcile
                // writes back (`.window` is `box-sizing: border-box`).
                GripAxis::Height => e.offset_height() as f64,
                GripAxis::Width => e.offset_width() as f64,
            })
            .unwrap_or(0.0)
    };
    let along = move |p: &web_sys::PointerEvent| match axis {
        GripAxis::Height => p.client_y() as f64,
        GripAxis::Width => p.client_x() as f64,
    };
    let set_live = move |wid: WindowId, px: Option<u32>| match axis {
        GripAxis::Height => crate::shell::windowing::window_size::set_live(wid, px),
        GripAxis::Width => crate::shell::windowing::window_size::set_live_width(wid, px),
    };
    let remember = move |wid: WindowId, px: Option<u32>| match axis {
        GripAxis::Height => Action::SetWindowSize(wid, px.map(SizePref::Height)),
        GripAxis::Width => Action::SetWindowWidth(wid, px),
    };
    // The shield's cursor, so a width drag does not show a `ns-resize` arrow
    // over the whole surface. Mirrors the divider shield's `data-drag-axis`.
    let shield_axis = axis.key();

    // (pointer id, start coordinate, start size, last size)
    let drag: Rc<std::cell::Cell<Option<(i32, f64, f64, u32)>>> = Rc::new(std::cell::Cell::new(None));

    {
        let (drag, section) = (drag.clone(), section.clone());
        util::listen(
            &grip,
            "pointerdown",
            move |ev| {
                let Some(p) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
                if p.button() != 0 {
                    return;
                }
                ev.prevent_default();
                // Before capture, and synchronously: Chromium applies pointer
                // capture only at the NEXT pointer event, and a first move that
                // lands on an app's iframe (its own process) is routed to the
                // iframe — the grip never gets capture and never hears the
                // release. Measured 2026-09-15: a quick 150 px drag toward a
                // running VM changed nothing. With the window area's iframes out
                // of hit-testing for the drag, every move lands on this page.
                if let Some(area) = section.parent_element() {
                    let _ = area.class_list().add_1("grip-drag"); // i18n-ignore — CSS class name
                    let _ = area.set_attribute("data-grip-axis", shield_axis);
                }
                set_held(wid, Some(js_sys::Date::now()));
                // The pressed grip, read from the event: in a window redrawn in
                // place the one this was built on is discarded (`B-270`), and
                // capture on a detached element fails.
                if let Some(grip) = ev.current_target().and_then(|t| t.dyn_into::<Element>().ok()) {
                    let _ = grip.set_pointer_capture(p.pointer_id());
                }
                let s = size_of(&section);
                drag.set(Some((p.pointer_id(), along(p), s, clamp(s))));
            },
            closures,
        );
    }
    {
        let (drag, rp, section) = (drag.clone(), repaint.clone(), section.clone());
        util::listen(
            &grip,
            "pointermove",
            move |ev| {
                let (Some(p), Some((pid, a0, s0, _))) = (ev.dyn_ref::<web_sys::PointerEvent>(), drag.get()) else {
                    return;
                };
                if p.pointer_id() != pid {
                    return;
                }
                // No button down means the release happened where we did not
                // hear it: end the drag now, rather than leave the window's
                // rebuilds held back until the stale limit.
                if p.buttons() & 1 == 0 {
                    drag.set(None);
                    set_live(wid, None);
                    set_held(wid, None);
                    if let Some(area) = section.parent_element() {
                        let _ = area.class_list().remove_1("grip-drag"); // i18n-ignore — CSS class name
                    }
                    rp();
                    return;
                }
                set_held(wid, Some(js_sys::Date::now()));
                let px = clamp(s0 + along(p) - a0);
                drag.set(Some((pid, a0, s0, px)));
                set_live(wid, Some(px));
                rp();
            },
            closures,
        );
    }
    // `lostpointercapture` too: capture can end without a release reaching the
    // grip, and a drag left armed would resize the window on the next hover.
    for end in ["pointerup", "pointercancel", "lostpointercapture"] {
        let (drag, actions, rp, section) = (drag.clone(), actions.clone(), repaint.clone(), section.clone());
        util::listen(
            &grip,
            end,
            move |ev| {
                set_held(wid, None);
                if let Some(area) = section.parent_element() {
                    let _ = area.class_list().remove_1("grip-drag"); // i18n-ignore — CSS class name
                }
                let Some((pid, _, s0, px)) = drag.get() else { return };
                if ev.dyn_ref::<web_sys::PointerEvent>().is_some_and(|p| p.pointer_id() != pid) {
                    return;
                }
                drag.set(None);
                // A press that did not move is a click, not a size.
                if px != clamp(s0) {
                    // ⛔ The live size STAYS until the app has applied the
                    // remembered one (`window_size::clear_live`, in the action):
                    // the rebuild the drag held back runs on the next frame, and
                    // if that comes before the action it drew the OLD size — the
                    // window snapped back, then jumped to where it was dropped.
                    actions.push(remember(wid, Some(px)));
                } else {
                    set_live(wid, None);
                }
                rp();
            },
            closures,
        );
    }
    {
        let (actions, rp) = (actions.clone(), repaint.clone());
        util::listen(
            &grip,
            "dblclick",
            move |_| {
                actions.push(remember(wid, None));
                rp();
            },
            closures,
        );
    }
    {
        let (actions, rp, section) = (actions.clone(), repaint.clone(), section.clone());
        util::listen(
            &grip,
            "keydown",
            move |ev| {
                let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
                let s = size_of(&section);
                // ⚠ The keys follow the AXIS: Left/Right narrow and widen, the
                // way Up/Down shorten and lengthen — the same mapping
                // `build_divider` uses, so one handle's keyboard does not
                // contradict the other's.
                let (grow, shrink) = match axis {
                    GripAxis::Height => ("ArrowDown", "ArrowUp"),
                    GripAxis::Width => ("ArrowRight", "ArrowLeft"),
                };
                let px = match k.key().as_str() {
                    key if key == shrink => Some(clamp(s - STEP_PX as f64)),
                    key if key == grow => Some(clamp(s + STEP_PX as f64)),
                    "Home" => None, // i18n-ignore — KeyboardEvent.key value
                    _ => return,
                };
                ev.prevent_default();
                actions.push(remember(wid, px));
                rp();
            },
            closures,
        );
    }
    grip
}

/// The `.palette-shell` class string for the current mobile toggle state. Two
/// independent panels: `menu-open` gates the spawn menu (`.palette-body`),
/// `windows-open` gates the active-windows panel (`.palette-windows`). Desktop
/// CSS ignores both (always shows the sidebar).
/// Which slot a split strip acts on, and **how it finds out.**
///
/// ⚠⚠ The two cases are not interchangeable, and conflating them is a bug this
/// repo has already paid for once (`mode_cell`, in the same header): **a
/// window's section is built once and is NOT rebuilt when the parcel
/// changes.** So a strip on a window cannot capture a slot index — the index
/// moves out from under it on the very next split, and the button would then
/// divide somebody else's tile. It captures the window instead and resolves the
/// slot **at click time**. An empty slot's placeholder *is* rebuilt whenever
/// the geometry moves, so there the index is safe and is the only thing
/// available.
#[derive(Debug, Clone, Copy)]
enum SplitTarget {
    /// A placeholder for an empty slot, rebuilt on every geometry change.
    Slot(usize),
    /// A window, whose slot is looked up when the button is pressed.
    Window(WindowId),
}

impl SplitTarget {
    fn resolve(self, desk: &crate::shell::windowing::desk::Desk) -> Option<usize> {
        match self {
            SplitTarget::Slot(i) => Some(i),
            SplitTarget::Window(id) => desk.slot_of(id),
        }
    }
}

/// `⊞ ← ↑ ↓ →` — the five buttons that author a desk.
///
/// ⭐ **The shape is iPadOS's, and Apple's own experiment is the argument for
/// it** (`DESIGN-2026-10-26-b` §1.6): their three-dot window menu *"was more a
/// way for people to DISCOVER Split View than to arrange windows"* — they
/// removed the whole affordance in iPadOS 26, took the backlash, and restored
/// it in 26.1. So the strip is a disclosure a person finds by poking at the
/// window they are already looking at: not a mode to learn, not a keystroke to
/// memorize, and not a tutorial. Press `⊞`, see four arrows, press one, watch
/// the tile divide. Press `Reset` on the taskbar if you hate it.
///
/// The `⊞` reveal is **CSS only** (`:hover` / `:focus-within` on the strip), so
/// there is no open/closed state anywhere in Rust — nothing to persist, nothing
/// to reconcile, and nothing that can be left stuck open by a rebuild that
/// landed mid-click.
///
/// ⚠⚠ **`:focus-within` is not the keyboard's half, it is everybody's.** Hover
/// alone made this unusable with a mouse (the operator reported the panel could
/// not be clicked): the panel is an overlay beside the toggle, so reaching it
/// means crossing the boundary between two small boxes without touching
/// anything else. The press below focuses the toggle on purpose, which latches
/// the panel open through `:focus-within` — and `style.rs` carries the other
/// half of that fix, which is that there must be no gap to cross.
fn build_split_strip(
    target: SplitTarget,
    desks: &Rc<RefCell<crate::shell::windowing::desks::Desks>>,
    repaint: &RepaintFn,
    closures: &ClosureVec,
) -> Element {
    let strip = util::create_element_with_class("div", "split-strip"); // i18n-ignore — CSS class name
    let toggle = util::create_element_with_class("button", "split-toggle"); // i18n-ignore — CSS class name
    util::set_text(&toggle, "\u{229e}"); // i18n-ignore — glyph
    util::set_attr(&toggle, "data-field", "split-toggle");
    {
        let label = crate::i18n::t("parcel.split.title", &[]);
        util::set_attr(&toggle, "title", &label);
        // Same reason as the arrows below: a one-glyph button needs a name.
        util::set_attr(&toggle, "aria-label", &label);
    }
    {
        // Pressing `⊞` also says *this is the slot I am looking at*, so the
        // next window opens here even if you then close the strip again.
        let (desks, rp, toggle_el) = (desks.clone(), repaint.clone(), toggle.clone());
        util::listen(
            &toggle,
            "click",
            move |ev| {
                // ⭐⭐ **A PRESS LATCHES THE PANEL OPEN, and that is what makes
                // `⊞` a disclosure instead of a dare.** The reveal is
                // `:hover` / `:focus-within` (below); hover alone means the
                // journey from the toggle to an arrow has to stay inside two
                // small boxes, and on a trackpad it does not. With the toggle
                // focused, `:focus-within` holds the panel up until you click
                // somewhere else — the arrows can then be read, aimed at, and
                // pressed more than once.
                //
                // ⚠ **Explicit, because a click does NOT focus a button on
                // every engine.** Safari and Firefox-on-macOS do not focus a
                // `<button>` on mousedown; relying on it would make the latch
                // work on this box and nowhere else, which is the shape of a
                // defect nobody local can reproduce.
                if let Some(html) = toggle_el.dyn_ref::<web_sys::HtmlElement>() {
                    util::focus_in_place(html);
                }
                let slot = target.resolve(desks.borrow().current());
                if let Some(slot) = slot {
                    desks.borrow_mut().current_mut().set_focus(slot);
                }
                ev.stop_propagation();
                rp();
            },
            closures,
        );
    }
    util::append(&strip, &toggle);

    let arrows = util::create_element_with_class("div", "split-arrows"); // i18n-ignore — CSS class name
    for dir in crate::shell::windowing::parcel::Dir::ALL {
        let btn = util::create_element_with_class("button", "split-arrow"); // i18n-ignore — CSS class name
        util::set_text(&btn, dir.glyph());
        util::set_attr(&btn, "data-field", "split");
        util::set_attr(&btn, "data-dir", dir.key());
        let label = crate::i18n::t(dir.label_key(), &[]);
        util::set_attr(&btn, "title", &label);
        // ⚠ The button's whole text is one glyph, so without this it is an
        // UNLABELLED button to assistive tech — four of them in a row, in
        // window chrome. `title` is not a reliable accessible name; the same
        // translated string as the label is.
        util::set_attr(&btn, "aria-label", &label);
        {
            let (desks, rp) = (desks.clone(), repaint.clone());
            util::listen(
                &btn,
                "click",
                move |ev| {
                    // ⚠ Resolve, THEN mutate — two statements and not one, so
                    // the read borrow is released before `borrow_mut`. A
                    // `RefCell` double-borrow here would panic inside a click
                    // handler, and a panic on the frame path takes the app
                    // down (D13).
                    let slot = target.resolve(desks.borrow().current());
                    if let Some(slot) = slot {
                        desks.borrow_mut().current_mut().split(slot, dir);
                    }
                    ev.stop_propagation();
                    rp();
                },
                closures,
            );
        }
        util::append(&arrows, &btn);
    }
    util::append(&strip, &arrows);
    strip
}

/// How wide the grab target for a boundary is, in CSS pixels.
///
/// Wider than [`TILE_GAP_PX`] on purpose: the visible gap between two tiles is
/// 4 px, and a 4 px hit target is a control only a mouse on a desktop can use.
/// 10 px centred on the line overlaps 3 px into each neighbour, which is the
/// smallest thing a finger reliably finds — and the handle is transparent until
/// hovered, so the overlap costs nothing on screen.
const DIVIDER_GRAB_PX: f64 = 10.0;

/// One keyboard press on a handle, as a fraction of its split's area.
///
/// A fraction and not pixels, because that is the unit the parcel is in — and
/// 2% of the divided area is a step you can see on a laptop and still land a
/// precise ratio with.
const DIVIDER_STEP: f64 = 0.02;

/// Place a handle over the line it drags.
///
/// Percentages, from the same fractions the tiles get, for the same reason
/// (`crate::shell::windowing::tiling::tile_css`): the browser re-resolves them against the live
/// containing block, so a handle stays on its boundary across a viewport
/// resize with no measurement in Rust.
fn apply_divider_geom(el: &Element, b: &crate::shell::windowing::parcel::Boundary) {
    let Some(html) = el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let line = b.line();
    let style = html.style();
    // ⚠ A FOCUSABLE `role="separator"` is a splitter, and ARIA requires it to
    // report a value — without one a screen reader announces a separator with
    // no position and the arrow keys have nothing to read back. Written here
    // rather than at build time because it is the one attribute that moves
    // with the handle. (`aria-valuemin`/`-max` are the parent's whole span, set
    // once below: the true range depends on the two neighbours' combined
    // weight, which is not a number this attribute can honestly carry.)
    util::set_attr(el, "aria-valuenow", &format!("{}", (b.pos * 100.0).round() as i32));
    let half = DIVIDER_GRAB_PX / 2.0;
    let row = b.presentation == crate::shell::windowing::parcel::Presentation::Row;
    let _ = style.set_property("position", "absolute"); // i18n-ignore — CSS
    if row {
        // A vertical line: fixed width, the height of its split's area.
        let _ = style.set_property("left", &format!("calc({:.4}% - {half}px)", line.x * 100.0));
        let _ = style.set_property("top", &format!("{:.4}%", line.y * 100.0));
        let _ = style.set_property("width", &format!("{DIVIDER_GRAB_PX}px"));
        let _ = style.set_property("height", &format!("{:.4}%", line.h * 100.0));
    } else {
        let _ = style.set_property("left", &format!("{:.4}%", line.x * 100.0));
        let _ = style.set_property("top", &format!("calc({:.4}% - {half}px)", line.y * 100.0));
        let _ = style.set_property("width", &format!("{:.4}%", line.w * 100.0));
        let _ = style.set_property("height", &format!("{DIVIDER_GRAB_PX}px"));
    }
}

/// A handle on one boundary: **drag to move the line, arrow keys to step it.**
///
/// ⭐ The operator's complaint this answers, twice over: split panels had no
/// way to move their boundaries, only equal shares, and a person must be able
/// to adjust them. `DESIGN-2026-10-26-b` §5.4.
///
/// ⚠ **Each move re-reads the boundary from the live parcel** ([`live_boundary`]).
/// The copy captured here is only the handle's identity. It is NOT the geometry: a handle
/// outlives every drag of an enclosing line, and each of those moves this split's area, so a
/// captured `area` goes stale between gestures (that copy once served the whole life of the handle). The topology
/// cannot change while a pointer is down: [`DomRenderer::sync_dividers`]
/// rebuilds the layer when it does, axis included, which cancels the drag.
fn build_divider(
    b: &crate::shell::windowing::parcel::Boundary,
    desks: &Rc<RefCell<crate::shell::windowing::desks::Desks>>,
    window_area: &Element,
    drag: &Rc<RefCell<Option<(i32, String)>>>,
    repaint: &RepaintFn,
    closures: &ClosureVec,
) -> Element {
    let row = b.presentation == crate::shell::windowing::parcel::Presentation::Row;
    let el = util::create_element_with_class("div", "slot-divider"); // i18n-ignore — CSS class name
    util::set_attr(&el, "data-field", "slot-divider");
    util::set_attr(&el, "data-boundary", &b.key());
    // The axis the line DIVIDES, named by what the handle does: a row's
    // boundary moves left and right. Stable keys — a probe reads these.
    util::set_attr(&el, "data-axis", if row { "x" } else { "y" }); // i18n-ignore — attribute value
    util::set_attr(&el, "role", "separator");
    util::set_attr(&el, "aria-orientation", if row { "vertical" } else { "horizontal" }); // i18n-ignore — ARIA value
    util::set_attr(&el, "aria-valuemin", "0"); // i18n-ignore — ARIA value
    util::set_attr(&el, "aria-valuemax", "100"); // i18n-ignore — ARIA value
    // ⚠ Focusable, or this is a mouse-only control. The same omission on the
    // split arrows shipped for one commit and was a real accessibility defect.
    util::set_attr(&el, "tabindex", "0");
    let label = crate::i18n::t("parcel.divider.title", &[]);
    util::set_attr(&el, "title", &label);
    util::set_attr(&el, "aria-label", &label);

    // `pointerdown` — arm the drag, and take the iframes out of hit-testing.
    {
        let (drag, el2, area, key, axis) =
            (drag.clone(), el.clone(), window_area.clone(), b.key(), if row { "x" } else { "y" });
        util::listen(
            &el,
            "pointerdown",
            move |ev| {
                let Some(p) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
                if p.button() != 0 {
                    return;
                }
                ev.prevent_default();
                // ⚠ Before capture and synchronously, the window grip's
                // measured lesson (2026-09-15, Chromium): capture applies only
                // from the NEXT pointer event, and a first move that lands on
                // an app's iframe is routed into that iframe's process — the
                // handle never hears another event. This class is what puts the
                // area's iframes out of hit-testing for the gesture.
                //
                // ⚠⚠ **Its own class, NOT the grip's `grip-drag`.** `render`
                // strips that one on every frame where no *window grip* is
                // held, and a divider drag repaints on every pointer move — so
                // reusing it would drop the shield on the first move of every
                // drag, which is the opposite of what it is for.
                set_divider_shield(&area, Some(axis));
                let _ = el2.set_pointer_capture(p.pointer_id());
                *drag.borrow_mut() = Some((p.pointer_id(), key.clone()));
            },
            closures,
        );
    }
    // `pointermove` — one `resize` per move, straight into the parcel.
    {
        let (drag, desks, area, rp, key, bound) = (
            drag.clone(),
            desks.clone(),
            window_area.clone(),
            repaint.clone(),
            b.key(),
            b.clone(),
        );
        util::listen(
            &el,
            "pointermove",
            move |ev| {
                let Some(p) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
                let armed = drag.borrow().clone();
                let Some((pid, held)) = armed else { return };
                if pid != p.pointer_id() || held != key {
                    return;
                }
                // No button down means the release happened somewhere we did
                // not hear it. End the gesture rather than keep resizing on
                // hover — the grip's own fast path, and the same bug.
                if p.buttons() & 1 == 0 {
                    *drag.borrow_mut() = None;
                    set_divider_shield(&area, None);
                    rp();
                    return;
                }
                // ⚠ The LIVE boundary, not the one captured when the handle was built: a drag of
                // an enclosing line since then has moved this split's area, and a position read
                // against the old area puts the line somewhere the pointer is not.
                let live = live_boundary(&desks, &bound);
                let Some(bound) = live else { return };
                let Some(along) = pointer_fraction(&area, p, bound.presentation) else { return };
                let Some(pos) = bound.pos_from_surface(along) else { return };
                // ⚠ The borrow is released on its own line, BEFORE `rp()` —
                // the same two-statement shape the split arrows use. A
                // `RefCell` borrow live across the repaint call is one
                // synchronous reentry away from a panic, and a panic on the
                // frame path takes the app down (D13).
                let moved = desks.borrow_mut().current_mut().resize(&bound.path, bound.edge, pos);
                if moved {
                    rp();
                }
            },
            closures,
        );
    }
    // Every way a gesture can end, including the ones that are not a release:
    // capture can be lost without a `pointerup` reaching this element, and a
    // drag left armed resizes on the next hover.
    for end in ["pointerup", "pointercancel", "lostpointercapture"] {
        let (drag, area, rp, key) = (drag.clone(), window_area.clone(), repaint.clone(), b.key());
        util::listen(
            &el,
            end,
            move |ev| {
                let armed = drag.borrow().clone();
                let Some((pid, held)) = armed else { return };
                if held != key {
                    return;
                }
                if ev.dyn_ref::<web_sys::PointerEvent>().is_some_and(|p| p.pointer_id() != pid) {
                    return;
                }
                *drag.borrow_mut() = None;
                set_divider_shield(&area, None);
                rp();
            },
            closures,
        );
    }
    // Arrow keys: the same verb, one step at a time, for a keyboard and for
    // anyone who wants a precise ratio rather than a steady hand.
    {
        let (desks, rp, bound) = (desks.clone(), repaint.clone(), b.clone());
        util::listen(
            &el,
            "keydown",
            move |ev| {
                let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
                let row = bound.presentation == crate::shell::windowing::parcel::Presentation::Row;
                let step = match (k.key().as_str(), row) {
                    ("ArrowLeft", true) | ("ArrowUp", false) => -DIVIDER_STEP,
                    ("ArrowRight", true) | ("ArrowDown", false) => DIVIDER_STEP,
                    _ => return,
                };
                ev.prevent_default();
                // From the LIVE parcel, not from the captured copy: several
                // presses in a row must accumulate, and the captured `pos` is
                // where the line was when the handle was built.
                let live = live_boundary(&desks, &bound).map(|x| x.pos);
                let Some(pos) = live else { return };
                let moved = desks.borrow_mut().current_mut().resize(&bound.path, bound.edge, pos + step);
                if moved {
                    rp();
                }
            },
            closures,
        );
    }
    el
}

/// The line a handle built for `bound` stands for, as the current desk has it now — `None` when
/// that desk no longer has it (the handle is about to be replaced).
fn live_boundary(
    desks: &Rc<RefCell<crate::shell::windowing::desks::Desks>>,
    bound: &crate::shell::windowing::parcel::Boundary,
) -> Option<crate::shell::windowing::parcel::Boundary> {
    desks.borrow().current().parcel().boundaries().into_iter().find(|x| x.same_handle(bound))
}

/// Raise or drop the shield for a divider drag: `Some("x" | "y")` arms it for
/// that axis, `None` takes it down.
///
/// One function so the three places that end a gesture — a release, a move with
/// no button, and [`DomRenderer::render`]'s sweep for a handle replaced before
/// its release ran — cannot disagree about what "down" means. The window grip
/// learned that lesson by leaving a shield up and making every app in the
/// window area unclickable.
fn set_divider_shield(area: &Element, axis: Option<&str>) {
    match axis {
        Some(a) => {
            let _ = area.class_list().add_1("divider-drag"); // i18n-ignore — CSS class name
            util::set_attr(area, "data-drag-axis", a);
        }
        None => {
            let _ = area.class_list().remove_1("divider-drag"); // i18n-ignore — CSS class name
            let _ = area.remove_attribute("data-drag-axis");
        }
    }
}

/// Where a pointer is on the window area's divided axis, as a fraction of the
/// surface — the unit [`crate::shell::windowing::parcel::Boundary::pos_from_surface`] takes.
///
/// ⚠ `getBoundingClientRect` is the **border box**, and the parcel layout's
/// percentages resolve against the **padding box**. They are the same box only
/// because `.window-area[data-layout="parcel"]` sets `padding: 0` and carries
/// no border — stated here because a padding added to that rule later would
/// offset every drag by it, silently and only in this one function.
fn pointer_fraction(
    area: &Element,
    p: &web_sys::PointerEvent,
    presentation: crate::shell::windowing::parcel::Presentation,
) -> Option<f64> {
    let r = area.get_bounding_client_rect();
    match presentation {
        crate::shell::windowing::parcel::Presentation::Row if r.width() > 0.0 => {
            Some((p.client_x() as f64 - r.left()) / r.width())
        }
        crate::shell::windowing::parcel::Presentation::Column if r.height() > 0.0 => {
            Some((p.client_y() as f64 - r.top()) / r.height())
        }
        _ => None,
    }
}

/// The glyph on a window header's surface button.
///
/// One function so the build and the per-frame reconcile cannot disagree —
/// they did, for maximize, until the reconcile was added, and a button whose
/// glyph and behaviour drift apart is worse than either being wrong.
fn surface_btn_glyph(one_at_a_time: bool, is_max: bool) -> &'static str {
    match (one_at_a_time, is_max) {
        // Desktop mode: the window IS the surface, so this minimizes.
        (true, _) => "▁",
        (false, true) => "❐",
        (false, false) => "▢",
    }
}

/// The i18n key for that button's tooltip. Twin of [`surface_btn_glyph`].
fn surface_btn_tooltip(one_at_a_time: bool, is_max: bool) -> &'static str {
    match (one_at_a_time, is_max) {
        (true, _) => "tooltip.minimize_window",
        (false, true) => "tooltip.restore_window",
        (false, false) => "tooltip.maximize_window",
    }
}

fn shell_class(menu_open: bool, windows_open: bool) -> String {
    let mut c = String::from("palette-shell");
    if menu_open {
        c.push_str(" menu-open");
    }
    if windows_open {
        c.push_str(" windows-open");
    }
    c
}

/// A small section header for a collapsible palette panel (`.palette-body` /
/// `.palette-windows`). Hidden on desktop (the sidebar shows both panels with
/// their own structure); on mobile it labels each expanded panel so a user can
/// tell the menu from the open-windows list when both are open.
fn panel_head(label: &str) -> Element {
    let head = util::create_element_with_class("div", "palette-panel-head");
    util::set_text(&head, label);
    head
}

/// Build the empty-window-area hint: a centered, theme-aware welcome that
/// orients a first-time user (or anyone who just closed every window) toward
/// the menu, with a short breakdown of what each menu section offers. Plain
/// text — no fake link/arrow (the menu is a left sidebar on desktop but the
/// `☰ Menu` toggle on mobile, and there's nothing here to click).
///
/// ⭐ **`minimized` is the other state, and it needs its own words (B-36).**
/// When every window is minimized the surface is just as blank, but *"No
/// windows open"* is then false and the menu legend is advice the person does
/// not need — they have windows, they put them away, and what they want is the
/// taskbar. So that variant is a title and one line, and it names the thing
/// that brings a window back.
fn build_empty_state(minimized: bool) -> Element {
    let wrap = util::create_element_with_class("div", "window-empty-state");
    util::set_attr(&wrap, "data-variant", if minimized { "minimized" } else { "none-open" }); // i18n-ignore — attribute value
    util::set_attr(
        &wrap,
        "style",
        "flex:1;display:flex;flex-direction:column;align-items:center;\
         justify-content:center;text-align:center;gap:14px;padding:32px;\
         color:var(--text-dim, #888);font-family:var(--font-ui, system-ui, sans-serif);",
    );

    let title = util::create_element("div");
    util::set_attr(
        &title,
        "style",
        "font-size:18px;font-weight:600;color:var(--text, #e0e0e0);",
    );
    util::set_text(
        &title,
        &crate::i18n::t(
            if minimized { "windows.all_minimized" } else { "windows.none_open" },
            &[],
        ),
    );
    util::append(&wrap, &title);

    let body = util::create_element("div");
    util::set_attr(&body, "style", "font-size:13px;max-width:380px;line-height:1.5;");
    util::set_text(
        &body,
        &crate::i18n::t(
            if minimized { "windows.all_minimized_body" } else { "windows.welcome_body" },
            &[],
        ),
    );
    util::append(&wrap, &body);
    // Everything below orients a FIRST-TIME user. Somebody who just minimized
    // a window is not one, and the legend would be the app explaining itself
    // to a person who already knows.
    if minimized {
        return wrap;
    }

    // A small legend of the menu sections so a first-timer knows what's inside.
    let legend = util::create_element("div");
    util::set_attr(
        &legend,
        "style",
        "display:flex;flex-direction:column;gap:6px;text-align:start;\
         font-size:12.5px;max-width:380px;",
    );
    for cat in crate::shell::windowing::window::WindowCategory::all() {
        let row = util::create_element("div");
        let name = util::create_element_with_class("span", "empty-state-cat");
        util::set_attr(
            &name,
            "style",
            "color:var(--accent, #90d0ff);font-weight:600;",
        );
        util::set_text(&name, &cat.label_i18n());
        util::append(&row, &name);
        let desc = util::create_element("span");
        util::set_text(&desc, &format!(" — {}", cat.description_i18n()));
        util::append(&row, &desc);
        util::append(&legend, &row);
    }
    // The always-present "Open Windows" section (rounds out the menu picture).
    {
        let row = util::create_element("div");
        let name = util::create_element("span");
        util::set_attr(
            &name,
            "style",
            "color:var(--accent, #90d0ff);font-weight:600;",
        );
        util::set_text(&name, &crate::i18n::t("windows.open_windows", &[]));
        util::append(&row, &name);
        let desc = util::create_element("span");
        util::set_text(&desc, &format!(" {}", crate::i18n::t("windows.open_windows_hint", &[])));
        util::append(&row, &desc);
        util::append(&legend, &row);
    }
    util::append(&wrap, &legend);

    // A light closing note on the two "full surface" modes, then an invitation
    // to explore — nothing prescriptive.
    let modes = util::create_element("div");
    util::set_attr(
        &modes,
        "style",
        "font-size:12.5px;max-width:380px;line-height:1.5;margin-top:4px;",
    );
    util::set_text(&modes, &crate::i18n::t("windows.welcome_modes", &[]));
    util::append(&wrap, &modes);

    // Outbound link to the foundation — opens in a new tab (rel=noopener so the
    // new tab can't reach back into this one).
    let learn = util::create_element("div");
    util::set_attr(
        &learn,
        "style",
        "font-size:12.5px;max-width:380px;line-height:1.5;margin-top:8px;",
    );
    let learn_text = util::create_element("span");
    util::set_text(&learn_text, &crate::i18n::t("mod.learn_more", &[]));
    util::append(&learn, &learn_text);
    let link = util::create_element("a");
    util::set_attr(&link, "href", "https://entitychurchfoundation.org");
    util::set_attr(&link, "target", "_blank");
    util::set_attr(&link, "rel", "noopener noreferrer");
    util::set_attr(&link, "style", "color:var(--accent, #90d0ff);font-weight:600;");
    util::set_text(&link, "entitychurchfoundation.org");
    util::append(&learn, &link);
    util::append(&wrap, &learn);

    wrap
}

/// **The window's own element** — `section.window[data-instance=N]`. ⛔ Never
/// bare `[data-instance=N]`: the window list and the taskbar label their rows
/// with the same id, and a bare selector finds the first of them.
fn window_selector(id: WindowId) -> String {
    format!("section.window[data-instance='{id}']")
}
