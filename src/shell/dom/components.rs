//! Shared UI primitives — the single source for grouping containers, status
//! chips, and empty/loading/error states (REFERENCE-UI-DESIGN §3).
//!
//! Windows consume these so the design standard is the *default* path, not
//! per-window discipline:
//! - [`button`] / [`button_action`] / [`text_input`] / [`select`] / [`field`]
//!   — the form ATOMS (S3/S8): the one way to build the highest-frequency
//!   controls. `text_input` rides `util::tracked_input`, so typed drafts
//!   survive snapshot rebuilds by construction — no view opts out of that
//!   again (the B3/B4 "typed address wiped by repaint" class of bug).
//! - [`card`] — a bounded group container (S2 common region).
//! - [`conn_chip`] / [`auth_chip`] — the ONE status vocabulary (S4): every
//!   window renders connection / authorization status through these, so the
//!   word + color + glyph can never drift between screens.
//! - [`loading`] / [`empty`] / [`error`] — the three non-content states (S5),
//!   so no async/list surface ever ships a blank.

use crate::shell::action::Action;
use crate::shell::dom::theme;
use crate::shell::dom::util;
use web_sys::Element;

// --- Atoms (S3/S8) -----------------------------------------------------------
// The one way to build a button / input / select / form row. A view never
// `create_element("button")`s again — `tools/ui-lint.sh` fails a diff that
// does (outside this file and the theme/style modules).

/// Button emphasis (S3): exactly one `Primary` per group; `Destructive` is
/// never a group's primary.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Small,
    /// [`ButtonKind::Small`], marked as the place the person is in — a section in a row of sections (the User
    /// Guide's top row). Set `aria-current` beside it, so the mark is not only a colour.
    SmallCurrent,
    Destructive,
    /// No chrome of its own — a row, a list entry, a crumb: something a person
    /// presses that reads as text until hovered. Styled by `.btn-plain` in
    /// `dom/style.rs`, so a surface's own class can lay it out.
    Plain,
}

impl ButtonKind {
    fn style(self) -> &'static str {
        match self {
            ButtonKind::Primary => theme::BTN_PRIMARY,
            ButtonKind::Secondary => theme::BTN_SECONDARY,
            ButtonKind::Small => theme::BTN_SMALL,
            ButtonKind::SmallCurrent => theme::BTN_SMALL_CURRENT,
            ButtonKind::Destructive => theme::BTN_DESTRUCTIVE,
            ButtonKind::Plain => "",
        }
    }
}

/// An unwired button in the standard look — for call sites whose click handler
/// needs custom logic (submit-time draft reads, confirms, multi-action
/// pushes): build with this, wire with `ctx.listen`. Prefer [`button`] /
/// [`button_action`] when a static event or action suffices.
pub fn button_el(label: &str, kind: ButtonKind) -> Element {
    let b = util::create_element("button");
    b.set_attribute("type", "button").ok();
    if kind == ButtonKind::Plain {
        b.set_attribute("class", "btn-plain").ok();
    } else {
        b.set_attribute("style", kind.style()).ok();
    }
    util::set_text(&b, label);
    b
}

/// THE button: standard look, dispatches a `WindowEvent` on click.
pub fn button(ctx: &util::DomCtx, label: &str, kind: ButtonKind, event: &str) -> Element {
    let b = button_el(label, kind);
    ctx.on_window_event(&b, "click", event, "");
    b
}

/// [`button`], but carrying a `value` alongside the event name.
///
/// The third sibling of [`button`] / [`button_action`], for the common shape
/// where one event serves several rows and the row identifies itself — a
/// per-item Select/Delete, or a toggle that must say *which* thing and *which
/// direction*. Without it a view reaches for raw `button_el` +
/// `on_window_event` (which several already do), and the UI lint cannot see it.
pub fn button_value(
    ctx: &util::DomCtx,
    label: &str,
    kind: ButtonKind,
    event: &str,
    value: &str,
) -> Element {
    let b = button_el(label, kind);
    ctx.on_window_event(&b, "click", event, value);
    b
}

/// ⭐ **The *More* under a list drawn a page at a time** (`crate::shell::views::paging`): *"More ▾
/// (n)"*, `n` the rows not drawn, so a list cut short never looks whole (`AP83`). `None` when every
/// row is drawn. `value` names the list, for the window's `Pages::more`.
pub fn more(ctx: &util::DomCtx, left: usize, event: &str, value: &str) -> Option<Element> {
    if left == 0 {
        return None;
    }
    let label = crate::i18n::t("contentsite.more", &[("n", &left.to_string())]);
    let b = button_value(ctx, &label, ButtonKind::Secondary, event, value);
    util::set_attr(&b, "data-field", "list-more");
    Some(b)
}

/// [`more`] in a file tree, indented to the rows of the list it continues, as [`fm_tree_node`] is.
pub fn fm_tree_more(ctx: &util::DomCtx, left: usize, depth: usize, event: &str, value: &str) -> Option<Element> {
    let b = more(ctx, left, event, value)?;
    // A holder carries the indent, so the button keeps its own style.
    let row = util::create_element("div");
    row.set_attribute("style", &format!("padding-inline-start:{}px", 6 + depth * 14)).ok();
    util::append(&row, &b);
    Some(row)
}

/// ⭐ **A side panel and its main pane, with a bar between them the person drags** (operator 12-21:
/// *"use the adjustable panel bars that we have all over the place"*). The bar is the tiles' divider
/// look (`.pane-grip`, the same pill); arrow keys step it. The width is held in the window's view
/// state under `key`, so a redraw keeps it. Returns the row; put content in `side` and `main`.
pub fn side_split(ctx: &util::DomCtx, key: &str, side: &Element, main: &Element, default_px: u32) -> Element {
    use wasm_bindgen::JsCast;
    let row = util::create_element_with_class("div", "pane-split");
    let width = ctx.view_state.get(key).and_then(|v| v.parse::<f64>().ok()).unwrap_or(default_px as f64);
    side.set_attribute("style", &format!("width:{width:.0}px")).ok();
    let grip = util::create_element_with_class("div", "pane-grip");
    grip.set_attribute("role", "separator").ok();
    grip.set_attribute("aria-orientation", "vertical").ok();
    grip.set_attribute("tabindex", "0").ok();
    let label = crate::i18n::t("parcel.divider.title", &[]);
    grip.set_attribute("title", &label).ok();
    grip.set_attribute("aria-label", &label).ok();

    // The width a pointer at `x` asks for, kept between a narrow side and most of the row.
    fn put(row: &Element, side: &Element, state: &super::view_state::ViewState, key: &str, w: f64) {
        let full = row.get_bounding_client_rect().width();
        let w = w.clamp(120.0, (full * 0.75).max(120.0));
        side.set_attribute("style", &format!("width:{w:.0}px")).ok();
        state.set(key, Some(format!("{w:.0}")));
    }
    let held = std::rc::Rc::new(std::cell::Cell::new(None::<i32>));
    {
        let (held, grip2) = (held.clone(), grip.clone());
        ctx.listen(&grip, "pointerdown", move |ev| {
            let Some(p) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
            if p.button() != 0 {
                return;
            }
            ev.prevent_default();
            let _ = crate::shell::dom::morph::live(&grip2).set_pointer_capture(p.pointer_id());
            held.set(Some(p.pointer_id()));
        });
    }
    {
        let (held, row2, side2, state, key) = (held.clone(), row.clone(), side.clone(), ctx.view_state.clone(), key.to_string());
        ctx.listen(&grip, "pointermove", move |ev| {
            let Some(p) = ev.dyn_ref::<web_sys::PointerEvent>() else { return };
            if held.get() != Some(p.pointer_id()) {
                return;
            }
            if p.buttons() & 1 == 0 {
                held.set(None);
                return;
            }
            let (row, side) = (crate::shell::dom::morph::live(&row2), crate::shell::dom::morph::live(&side2));
            let left = side.get_bounding_client_rect().left();
            put(&row, &side, &state, &key, p.client_x() as f64 - left);
        });
    }
    for end in ["pointerup", "pointercancel", "lostpointercapture"] {
        let held = held.clone();
        ctx.listen(&grip, end, move |_| held.set(None));
    }
    {
        let (row2, side2, state, key) = (row.clone(), side.clone(), ctx.view_state.clone(), key.to_string());
        ctx.listen(&grip, "keydown", move |ev| {
            let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
            let step = match k.key().as_str() {
                "ArrowLeft" => -16.0,
                "ArrowRight" => 16.0,
                _ => return,
            };
            ev.prevent_default();
            let (row, side) = (crate::shell::dom::morph::live(&row2), crate::shell::dom::morph::live(&side2));
            put(&row, &side, &state, &key, side.get_bounding_client_rect().width() + step);
        });
    }
    util::append(&row, side);
    util::append(&row, &grip);
    util::append(&row, main);
    row
}

/// [`button`]'s twin for a direct [`Action`] (no window-event indirection).
pub fn button_action(ctx: &util::DomCtx, label: &str, kind: ButtonKind, action: Action) -> Element {
    let b = button_el(label, kind);
    ctx.on_action(&b, "click", action);
    b
}

/// THE text input: standard look + draft-tracked value (`util::tracked_input`
/// mechanism), so typing survives any snapshot rebuild. Read the live value at
/// submit time from `ctx.drafts.borrow().get(field_id)` (fall back to the
/// render's `initial` when absent — the user never touched the field).
pub fn text_input(ctx: &util::DomCtx, field_id: &str, initial: &str, placeholder: &str) -> Element {
    let input = util::tracked_input_el(ctx, field_id, initial, theme::INPUT);
    if !placeholder.is_empty() {
        input.set_attribute("placeholder", placeholder).ok();
    }
    input
}

/// The command palette's search field (`crate::shell::dom::command_palette`): THE input's look, without draft
/// tracking — the palette lives outside every window (no `DomCtx`) and its own state holds what was typed.
/// `type=text`, not `search`: a search field clears itself on Esc, and Esc is the palette's.
pub fn search_input(placeholder: &str, label: &str) -> web_sys::HtmlInputElement {
    let input = util::create_element("input");
    for (name, value) in [
        ("type", "text"),
        ("style", theme::INPUT),
        ("placeholder", placeholder),
        ("aria-label", label),
        ("autocomplete", "off"),
        ("spellcheck", "false"),
    ] {
        input.set_attribute(name, value).ok();
    }
    wasm_bindgen::JsCast::unchecked_into(input)
}

/// An unwired `<input type=file>`, **visually hidden rather than
/// `display:none`**, tagged `data-field="{field}"`. Open it from a real
/// button through [`util::show_file_picker`], which reports a refused chooser.
///
/// Why hidden this way: a `display:none` input is not rendered at all, and
/// several mobile browsers are documented to decline a chooser for a control
/// that is not rendered. Keeping it laid out at zero size costs nothing.
///
/// **It is NOT what makes Android work, and the record used to imply it was.**
/// Measured 2026-08-24 on Firefox for Android with a nine-row matrix
/// (`tools/picker-probe.html`): a clipped input, a laid-out `opacity:0` input
/// and a plainly visible one tapped directly ALL have their chooser dismissed
/// by the engine in ~200-250ms, while Chrome on the same phone opens it. So
/// the hiding style is not the discriminator; this is cheap insurance for
/// other engines, not a fix. Two consumers (File Transfer, the Apps player's
/// file verbs), which is why it lives here and not twice.
pub fn hidden_file_input(field: &str) -> Element {
    let input = util::create_element("input");
    input.set_attribute("type", "file").ok();
    input
        .set_attribute(
            "style",
            "position:absolute;width:1px;height:1px;padding:0;margin:-1px;\
             overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap;border:0",
        )
        .ok();
    input.set_attribute("data-field", field).ok();
    input
}

/// An unwired native color swatch (`<input type=color>`, standard look) —
/// for token-editor rows beside a text input. Wire behavior (sync-to-text,
/// live preview) with `ctx.listen`; the value must be a 6-digit `#rrggbb`
/// (the platform control accepts nothing else — normalize `#rgb` first).
pub fn color_swatch_el(value: &str) -> Element {
    let input = util::create_element("input");
    input.set_attribute("type", "color").ok();
    input.set_attribute("value", value).ok();
    input.set_attribute("style", theme::COLOR_SWATCH).ok();
    input
}

/// An unwired select in the standard look, showing `selected`. ⛔ **Every redraw
/// shows `selected` again** — a window redrawn in place makes a select show what
/// its render says (`B-270`) — so a pick only the DOM holds is lost to the next
/// redraw, which comes whether the person did anything or not. A pick read at
/// submit time is [`tracked_select`]; a pick the model acts on is [`select`].
pub fn select_el(options: &[(&str, &str)], selected: &str) -> Element {
    let sel = util::create_element("select");
    sel.set_attribute("style", theme::SELECT).ok();
    for (value, label) in options {
        let opt = util::create_element("option");
        opt.set_attribute("value", value).ok();
        if *value == selected {
            opt.set_attribute("selected", "selected").ok();
        }
        util::set_text(&opt, label);
        util::append(&sel, &opt);
    }
    sel
}

/// **A select whose pick is read at submit time** — [`text_input`]'s twin: the
/// pick is held in the window's drafts under `field_id` (also its `data-field`)
/// and rendered back, so a redraw keeps it. `selected` is what it shows before
/// the person picks. Read the pick from the live select, or the draft. Before
/// this, a peer coming online between the pick and the press put the default
/// back (`B-270`, 12-06 review: Peer Management made the wrong kind of peer).
pub fn tracked_select(ctx: &util::DomCtx, field_id: &str, options: &[(&str, &str)], selected: &str) -> Element {
    let picked = ctx.drafts.borrow().get(field_id).cloned();
    let shown = picked.as_deref().filter(|p| options.iter().any(|(v, _)| v == p)).unwrap_or(selected);
    let sel = select_el(options, shown);
    sel.set_attribute("data-field", field_id).ok();
    let (drafts, id) = (ctx.drafts.clone(), field_id.to_string());
    ctx.listen(&sel, "change", move |e| {
        let value = e
            .current_target()
            .and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlSelectElement>(t).ok())
            .map(|s| s.value())
            .unwrap_or_default();
        drafts.borrow_mut().insert(id.clone(), value);
    });
    sel
}

/// THE select: standard look, `(value, label)` options, dispatches `event`
/// with the selected value on change.
pub fn select(ctx: &util::DomCtx, options: &[(&str, &str)], selected: &str, event: &str) -> Element {
    let sel = select_el(options, selected);
    ctx.on_select_change(&sel, event);
    sel
}

/// [`select`] in a window's toolbar: it shares the row and shrinks ([`theme::TOOLBAR_SELECT`]).
pub fn select_toolbar(ctx: &util::DomCtx, options: &[(&str, &str)], selected: &str, event: &str) -> Element {
    let sel = select(ctx, options, selected, event);
    sel.set_attribute("style", theme::TOOLBAR_SELECT).ok();
    sel
}

/// [`select`], sized to its options, for a choice inside a row.
pub fn select_inline(ctx: &util::DomCtx, options: &[(&str, &str)], selected: &str, event: &str) -> Element {
    let sel = select(ctx, options, selected, event);
    sel.set_attribute("style", theme::SELECT_INLINE).ok();
    sel
}

/// THE checkbox row: a `LABEL_CHOICE` label wrapping the box + text, firing
/// `event` on change. `name` doubles as the `data-field` hook (the repo's
/// submit-time-read + e2e convention) — always pass one.
pub fn checkbox(
    ctx: &util::DomCtx,
    name: &str,
    checked: bool,
    event: &str,
    label_text: &str,
) -> Element {
    let label = util::create_element("label");
    label.set_attribute("style", theme::LABEL_CHOICE).ok();
    let cb = util::create_element("input");
    cb.set_attribute("type", "checkbox").ok();
    cb.set_attribute("name", name).ok();
    cb.set_attribute("data-field", name).ok();
    if checked {
        cb.set_attribute("checked", "").ok();
    }
    ctx.on_window_event(&cb, "change", event, "");
    util::append(&label, &cb);
    let span = util::create_element("span");
    util::set_text(&span, label_text);
    util::append(&label, &span);
    label
}

/// THE radio row: one option of a `group`, dispatching `event` with `value`
/// on click. Returns `(row, input)` — the input is exposed so a caller can
/// add its own stable hook attribute (e.g. `data-kind`).
pub fn radio(
    ctx: &util::DomCtx,
    group: &str,
    value: &str,
    checked: bool,
    event: &str,
    label_text: &str,
) -> (Element, Element) {
    let label = util::create_element("label");
    label.set_attribute("style", theme::LABEL_CHOICE).ok();
    let input = util::create_element("input");
    input.set_attribute("type", "radio").ok();
    input.set_attribute("name", group).ok();
    input.set_attribute("value", value).ok();
    if checked {
        input.set_attribute("checked", "").ok();
    }
    ctx.on_window_event(&input, "click", event, value);
    util::append(&label, &input);
    let span = util::create_element("span");
    util::set_text(&span, label_text);
    util::append(&label, &span);
    (label, input)
}

/// Render a button inert: disabled attribute + dimmed look. The one way a
/// primary "waits" (S3: a disabled primary must look disabled) — don't
/// hand-roll opacity styles per window.
pub fn disable(btn: &Element) {
    btn.set_attribute("disabled", "").ok();
    let style = btn.get_attribute("style").unwrap_or_default();
    btn.set_attribute("style", &format!("{style};opacity:0.5;cursor:default"))
        .ok();
}

/// One row of a lazy tree browser (S8) — a caret for directories (an aligning
/// spacer for leaves) plus the node button, in the shared tree look
/// (`theme::TREE_*`). Returns `(row, caret, node)` **unwired**: the caller
/// attaches its own events (toggle on the caret, select/cd/toggle on the node)
/// and appends `row`. Promoted when File Transfer shipped a copy of Site
/// Editor's tree consts — the second bespoke variant; never a third.
pub fn tree_row(
    depth: usize,
    is_dir: bool,
    expanded: bool,
    selected: bool,
    label: &str,
) -> (Element, Option<Element>, Element) {
    let row = util::create_element("div");
    row.set_attribute(
        "style",
        &format!("{};padding-inline-start:{}px", theme::TREE_ROW, depth * 16),
    )
    .ok();

    let caret = if is_dir {
        let c = util::create_element("button");
        c.set_attribute("style", theme::TREE_CARET).ok();
        util::set_text(&c, if expanded { "\u{25be}" } else { "\u{25b8}" }); // ▾ / ▸
        util::append(&row, &c);
        Some(c)
    } else {
        let spacer = util::create_element("span");
        spacer.set_attribute("style", "flex:0 0 22px").ok();
        util::append(&row, &spacer);
        None
    };

    let node = util::create_element("button");
    node.set_attribute(
        "style",
        if selected { theme::TREE_NODE_SELECTED } else { theme::TREE_NODE },
    )
    .ok();
    util::set_text(&node, label);
    util::append(&row, &node);

    (row, caret, node)
}

/// The form row (S8): label + control + optional hint (empty `hint` renders
/// none). Append the returned row to a [`card`] — a form is a card of fields
/// with exactly one primary (S3).
pub fn field(label: &str, hint: &str, control: &Element) -> Element {
    let row = util::create_element("div");
    let l = util::create_element("label");
    l.set_attribute("style", theme::LABEL).ok();
    util::set_text(&l, label);
    util::append(&row, &l);
    util::append(&row, control);
    if !hint.is_empty() {
        let h = util::create_element("p");
        h.set_attribute("style", theme::HINT).ok();
        util::set_text(&h, hint);
        util::append(&row, &h);
    }
    row
}

/// One line of explanatory prose, in the same voice as a [`field`]'s hint.
///
/// Extracted when the windowing-mode card needed a hint with no control to hang
/// it on: `field` could not be reused (it labels a control) and the alternative
/// was a hand-rolled `style` string in a view, which `tools/ui-lint.sh`
/// correctly refused. Same token as the hint, so a standalone help line and a
/// hint under a control cannot drift apart.
pub fn hint_line(text: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute("style", theme::HINT).ok();
    util::set_text(&p, text);
    p
}

/// The description of **one option in a choice group** — the line under a
/// [`radio`] row saying what picking it gets you.
///
/// ⭐ The twin of [`hint_line`] at a choice's indent ([`theme::OPTION_HINT`]),
/// and it exists because a group of radios with descriptions is otherwise six
/// paragraphs at one indent with no way to tell which belongs to which. Use it
/// for a sentence about *an option*; use `hint_line` for one about the group.
pub fn choice_hint(text: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute("style", theme::OPTION_HINT).ok();
    util::set_text(&p, text);
    p
}

// --- Status vocabulary (S4) -------------------------------------------------
// One state model per recurring status; one word, one color, one glyph each.
// Rendered ONLY through the chip helpers below — no window hand-rolls a status
// span again.

/// Connection status — the one connection vocabulary (S4).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    Connected,
    Connecting,
    Offline,
    /// Not connected, nothing trying, nothing known about why — the honest word
    /// where a row used to draw `—` (`REFERENCE-CONNECTIONS-UI` §4, §7.3).
    NotYet,
    /// The last try failed for a reason the row says beside it (§4's *Can't
    /// connect — {reason}*).
    CantConnect,
}

impl ConnState {
    /// Map the app's one connection vocabulary
    /// ([`crate::adapters::connectivity::peer_liveness::ConnDisplay`]) to a chip. `Unknown` has no chip —
    /// the caller renders a quiet dash (paired, no current signal), never a
    /// misleading "connecting".
    ///
    /// `Reconnecting` (kernel `suspect`) currently renders as `Connecting` (calm,
    /// non-red — a correct intermediate). Its distinct §4c "Reconnecting…"
    /// label + amber is Piece C's status-vocabulary work (needs the i18n key
    /// across the catalog); folded in there, not here.
    pub fn from_display(d: crate::adapters::connectivity::peer_liveness::ConnDisplay) -> Option<Self> {
        use crate::adapters::connectivity::peer_liveness::ConnDisplay;
        match d {
            ConnDisplay::Connected => Some(ConnState::Connected),
            ConnDisplay::Dialing | ConnDisplay::Reconnecting => Some(ConnState::Connecting),
            ConnDisplay::Offline => Some(ConnState::Offline),
            ConnDisplay::Unknown => None,
        }
    }
}

/// Authorization status — the one authorization vocabulary (S4).
///
/// Four honest states; each view uses the subset that applies. The backend's
/// inbound-device view uses `Authorized` / `Pending` / `NotAuthorized`; an
/// outbound consumer (File Transfer, checking its own access to a target) uses
/// `Authorized` / `NotAuthorized` / `Unverified`. `Pending` (a device awaiting
/// *your* decision) and `Unverified` (access not yet checked) are genuinely
/// different states — but both render through this one table so the word/color
/// never drifts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AuthState {
    Authorized,
    NotAuthorized,
    Unverified,
}

impl ConnState {
    /// The state's word, as [`conn_chip`] says it — for a surface that draws its own mark (My Peers' map).
    pub fn word(self) -> String {
        crate::i18n::t(self.parts().1, &[])
    }

    /// (glyph, word-key, color) — the single definition of how each state looks.
    /// The middle element is an i18n catalog key resolved by [`chip`].
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            ConnState::Connected => ("\u{25cf}", "chip.connected", "var(--status-ok,#4c4)"), // ●
            ConnState::Connecting => ("\u{25d0}", "chip.connecting", "var(--text-dim,#888)"), // ◐
            ConnState::Offline => ("\u{25cb}", "chip.offline", "var(--text-dim,#888)"),       // ○
            ConnState::NotYet => ("\u{25cb}", "chip.not_connected", "var(--text-dim,#888)"),        // ○
            ConnState::CantConnect => ("\u{26a0}", "chip.cant_connect", "var(--status-warn,#fc9)"), // ⚠
        }
    }
}

impl AuthState {
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            AuthState::Authorized => ("\u{2713}", "chip.authorized", "var(--status-ok,#4c4)"), // ✓
            AuthState::NotAuthorized => ("\u{26d4}", "chip.not_authorized", "var(--status-err,#f66)"), // ⛔
            AuthState::Unverified => ("\u{2022}", "chip.not_verified", "var(--text-dim,#888)"), // •
        }
    }
}

/// The one chip look — a compact pill (glyph + word) in the state's color.
/// Private so every chip in the app is byte-identical in shape. `word_key` is
/// an i18n catalog key, resolved here so every chip localizes in one place.
fn chip(glyph: &str, word_key: &str, color: &str) -> Element {
    let el = util::create_element("span");
    el.set_attribute(
        "style",
        &format!(
            "display:inline-flex;align-items:center;gap:{};font-size:11px;\
             padding:2px 8px;border-radius:10px;white-space:nowrap;\
             color:{color};border:1px solid {color}",
            theme::SP_1
        ),
    )
    .ok();
    util::set_text(&el, &format!("{glyph} {}", crate::i18n::t(word_key, &[])));
    el
}

/// One word an app is tagged with, pressable: `event` with `value` (`B-257` U5 — a word in the
/// Apps List sets the Tag filter to it). Same look, so a tag reads as a tag
/// whether or not this surface lets you press it (S8).
pub fn tag_button(ctx: &util::DomCtx, word: &str, event: &str, value: &str) -> Element {
    let b = button_value(ctx, word, ButtonKind::Plain, event, value);
    b.set_attribute("style", theme::TAG_PILL_BUTTON).ok();
    b.set_attribute("data-tag", word).ok();
    b
}

/// ⭐ **Where something stands for this person, as a small mark** (`B-257`
/// U4) — *In My apps*, *Available*. One look for a state (S4): `label` is
/// translated, `word` is the stable `data-mark` a gate reads.
pub fn state_mark(label: &str, word: &str) -> Element {
    let el = util::create_element("span");
    el.set_attribute("style", theme::STATE_MARK).ok();
    el.set_attribute("data-mark", word).ok();
    util::set_text(&el, label);
    el
}

/// ⭐ **How far along something is, as a bar** (`B-257` 12-02 (d): an install's
/// percent). A `role="progressbar"` with its value, so a reader hears the
/// number the bar draws; `percent` is clipped to 100.
pub fn progress_bar(percent: u8) -> Element {
    let p = percent.min(100);
    let track = util::create_element("div");
    track.set_attribute("style", theme::PROGRESS_TRACK).ok();
    track.set_attribute("role", "progressbar").ok();
    track.set_attribute("aria-valuemin", "0").ok();
    track.set_attribute("aria-valuemax", "100").ok();
    track.set_attribute("aria-valuenow", &p.to_string()).ok();
    let fill = util::create_element("div");
    fill.set_attribute("style", &format!("{}width:{p}%;", theme::PROGRESS_FILL)).ok();
    util::append(&track, &fill);
    track
}

/// Connection-status chip (S4). Use everywhere a connection state is shown.
pub fn conn_chip(state: ConnState) -> Element {
    let (g, w, c) = state.parts();
    chip(g, w, c)
}

/// Health-verdict chip (S4) — the System Overview *Problems* section.
///
/// A fourth chip family rather than a reuse of [`ServiceState`], because the
/// vocabulary genuinely differs and S4's rule is *one vocabulary per kind of
/// status*, not *one chip for everything*: a service is on or off, and a check
/// can be **unestablished**, which is a state no service chip has a word for.
/// Folding "could not check" into `Pending` or `Off` is precisely the collapse
/// `doctor::Verdict` exists to prevent.
///
/// **Three glyphs, not two, and none of them is a tick.** Colour alone is not a
/// state anyone can read on a bad monitor (the note on [`ServiceState`]), and
/// more importantly the *unknown* band must not borrow either the good or the
/// bad one — a check that could not run is neither.
///
/// The word is passed in rather than looked up, because these strings live with
/// the rest of the section's copy in `doctor::Verdict::chip` — one file to
/// extract when this surface is translated.
pub fn health_chip(word: &str, tone: HealthTone) -> Element {
    let (glyph, color) = match tone {
        HealthTone::Attention => ("\u{26a0}", "var(--status-warn,#fc9)"), // ⚠
        HealthTone::Unknown => ("\u{25cc}", "var(--text-dim,#888)"),      // ◌
        HealthTone::Clear => ("\u{25cf}", "var(--status-ok,#4c4)"),       // ●
    };
    let el = util::create_element("span");
    el.set_attribute(
        "style",
        &format!(
            "display:inline-flex;align-items:center;gap:{};font-size:11px;\
             padding:2px 8px;border-radius:10px;white-space:nowrap;\
             color:{color};border:1px solid {color}",
            theme::SP_1
        ),
    )
    .ok();
    util::set_text(&el, &format!("{glyph} {word}"));
    el
}

/// The three bands a health verdict renders in. Note there are three, not five:
/// the five verdicts differ in *what they mean*, and the chip only has to say
/// how much of the user's attention this deserves. The distinction survives in
/// the words beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthTone {
    /// Something is wrong and the user can see the effects.
    Attention,
    /// Not established — never rendered as either good or bad.
    Unknown,
    /// Checked, and fine.
    Clear,
}

/// Authorization-status chip (S4). Use everywhere an authorization state is
/// shown — the authoritative surface AND read-only reflections (File Transfer).
pub fn auth_chip(state: AuthState) -> Element {
    let (g, w, c) = state.parts();
    chip(g, w, c)
}

/// A filter-chip bar — the wrapping row [`filter_chip`]s sit in.
pub fn filter_bar() -> Element {
    let bar = util::create_element("div");
    bar.set_attribute("style", theme::ROW_START).ok();
    bar
}

/// One filter chip: a two-state toggle carrying the value it selects.
///
/// The look is the app's existing toggle pair (`TOGGLE_ACTIVE` /
/// `TOGGLE_INACTIVE`) rather than a new chip style — a filter chip *is* a
/// toggle, and giving it its own colors is how two surfaces that mean the same
/// thing end up looking different.
///
/// `count` rides in the label deliberately: a chip that says how many things it
/// holds cannot be mistaken for a chip that is broken, which is exactly what a
/// filter row that silently shows nothing looks like.
pub fn filter_chip(
    ctx: &util::DomCtx,
    label: &str,
    count: usize,
    selected: bool,
    event: &str,
    value: &str,
) -> Element {
    toggle_chip(ctx, &format!("{label} {count}"), selected, event, value)
}

/// A two-state toggle carrying the value it picks — [`filter_chip`] without a count (a person picked
/// for a group, `B-415`).
pub fn toggle_chip(ctx: &util::DomCtx, label: &str, selected: bool, event: &str, value: &str) -> Element {
    let b = util::create_element("button");
    b.set_attribute("type", "button").ok();
    b.set_attribute(
        "style",
        if selected {
            theme::TOGGLE_ACTIVE
        } else {
            theme::TOGGLE_INACTIVE
        },
    )
    .ok();
    if selected {
        // Which chip is active must be recoverable without reading colors back
        // out of an inline style — by assistive tech, and by the e2e.
        b.set_attribute("aria-pressed", "true").ok();
    }
    b.set_attribute("data-chip", value).ok();
    util::set_text(&b, label);
    ctx.on_window_event(&b, "click", event, value);
    b
}

// --- Grouping (S2) ----------------------------------------------------------

/// A subheading for a group/section (uppercase, dim) — the group's label.
pub fn subheading(text: &str) -> Element {
    let h = util::create_element("h3");
    h.set_attribute(
        "style",
        &format!(
            "margin:0 0 {} 0;font-size:12px;text-transform:uppercase;\
             letter-spacing:0.05em;color:var(--text-dim,#888)",
            theme::SP_2
        ),
    )
    .ok();
    util::set_text(&h, text);
    h
}

/// A bounded group container (S2 common region): a sunken, bordered card that
/// visually contains one group of related controls. Append the group's controls
/// to the returned element. A non-empty `title` renders a [`subheading`] at the
/// top. This is the single source for "a group of controls" — nothing floats
/// between cards.
pub fn card(title: &str) -> Element {
    let g = util::create_element("div");
    g.set_attribute(
        "style",
        &format!(
            "margin:{} 0;padding:{};border-radius:6px;\
             border:1px solid var(--border,#333);background:var(--surface-sunken,#0a0a1a)",
            theme::SP_3,
            theme::SP_3,
        ),
    )
    .ok();
    if !title.is_empty() {
        util::append(&g, &subheading(title));
    }
    g
}

/// ⭐ **A big card that is one press** — the User Guide's ways in and its topics (toolset model §5: *big icon
/// cards*). A real `<button>`, so a keyboard and a screen reader reach it; `icon` on top, `title`, then `about` in
/// one or two lines. A press is the window event `event` with `value`. Lay several out in [`theme::GUIDE_GRID`].
pub fn card_button(ctx: &util::DomCtx, icon: Element, title: &str, about: &str, event: &str, value: &str) -> Element {
    let b = util::create_element("button");
    b.set_attribute("type", "button").ok();
    b.set_attribute("class", "card-button").ok();
    b.set_attribute("style", theme::GUIDE_CARD).ok();
    util::append(&b, &icon);
    let head = util::create_element("span");
    head.set_attribute("style", theme::GUIDE_CARD_TITLE).ok();
    util::set_text(&head, title);
    util::append(&b, &head);
    if !about.is_empty() {
        let line = util::create_element("span");
        line.set_attribute("style", theme::GUIDE_CARD_ABOUT).ok();
        util::set_text(&line, about);
        util::append(&b, &line);
    }
    ctx.on_window_event(&b, "click", event, value);
    b
}

// --- Collapsible disclosure (S8) -------------------------------------------
// The ONE way to reveal an on-demand section (a "New/Add {noun}" create form, a
// foldable list). One look, one behaviour, so no window hand-rolls its own
// reveal (Site Creator's expander, a bespoke `<details>`, …) ever again.

/// A collapsible section header: a full-width toggle button, "▾/▸ {label}",
/// that dispatches `event` (a window event) so the window flips the section's
/// **model-held** `open` bool. The caller owns that bool and renders the body
/// only when `open`.
///
/// Model-held open state is the point (S8): it survives a snapshot rebuild, so a
/// subscription firing mid-entry can't collapse the form under you — the failure
/// mode of a native `<details>`, which re-renders closed on every repaint.
pub fn collapsible_header(ctx: &util::DomCtx, label: &str, open: bool, event: &str) -> Element {
    let h = util::create_element("button");
    h.set_attribute("style", theme::COLLAPSIBLE_HEADER).ok();
    util::set_text(&h, &format!("{} {label}", if open { "\u{25be}" } else { "\u{25b8}" }));
    ctx.on_window_event(&h, "click", event, "");
    h
}

// --- Tabs (S2/S8) ----------------------------------------------------------

/// One pane in a [`tabs`] strip.
pub struct Tab<'a> {
    /// What a person reads. A catalog lookup at the call site, never a literal.
    pub label: &'a str,
    /// The value dispatched when it is pressed, and the `data-tab` a gate reads.
    /// **Stable and machine-shaped** — never the label, which is translated.
    pub value: &'a str,
    pub selected: bool,
}

/// ⭐ **A tab strip — the one way a window offers several panes.**
///
/// Use it when a window has two or more surfaces that are *alternatives*: you
/// are reading somebody's feed, **or** writing your own, **or** administering
/// the list. [`collapsible_header`] is the wrong atom for that and the
/// difference is not cosmetic — a disclosure stacks, so opening the third
/// section puts it below the first two, and a section below a hundred rows is
/// a section nobody reaches. That is exactly how the Feed window ended up with
/// *Your feed* a screen and a half under a publisher's archive. Collapse a
/// section when it is **extra**; tab it when it is **instead**.
///
/// The selected pane is the caller's (model-held) state, like `collapsible_header`'s
/// `open` — so a repaint cannot move somebody to a different pane, and a text
/// box inside one survives a rebuild.
///
/// `field` is the `data-field` every button carries, so a gate clicks a pane by
/// **`data-tab` value** rather than by its translated caption — the anchor
/// lesson this repo has now paid for three times on one window.
pub fn tabs(ctx: &util::DomCtx, field: &str, items: &[Tab<'_>], event: &str) -> Element {
    let strip = util::create_element("nav");
    strip.set_attribute("style", theme::TAB_STRIP).ok();
    strip.set_attribute("role", "tablist").ok();
    for item in items {
        let b = util::create_element("button");
        b.set_attribute("type", "button").ok();
        b.set_attribute(
            "style",
            if item.selected { theme::TAB_ACTIVE } else { theme::TAB_INACTIVE },
        )
        .ok();
        b.set_attribute("role", "tab").ok();
        // Which pane is open must be recoverable without reading a colour back
        // out of an inline style — by assistive tech, and by the e2e.
        b.set_attribute("aria-selected", if item.selected { "true" } else { "false" }).ok();
        b.set_attribute("data-field", field).ok();
        b.set_attribute("data-tab", item.value).ok();
        util::set_text(&b, item.label);
        ctx.on_window_event(&b, "click", event, item.value);
        util::append(&strip, &b);
    }
    strip
}

/// A native `<details>` disclosure with the app's summary look — returns
/// `(details, body)`. Append the section's content to `body`, then `details` to
/// your card. Closed on first render.
///
/// **Not a replacement for [`collapsible_header`], and the difference decides
/// which to use.** That one holds `open` in the model, so a subscription firing
/// mid-entry cannot collapse the section under you — which is what you need for
/// a form somebody is *typing into*. A `<details>` is the person's: in a window
/// that redraws in place (`B-270`) it stays as they left it across a repaint,
/// and in one that tears down it re-renders closed. ⛔ So its body must be
/// rendered with it: a body filled lazily on `toggle` is emptied by the next
/// redraw in place while the disclosure stays open.
///
/// It exists as an atom because three surfaces had hand-rolled the same
/// `<details>` + inline-styled `<summary>` (the QR scanner, the QR display, the
/// connector form's advanced fields), which is how the same affordance ends up
/// three slightly different shades of blue.
pub fn disclosure(label: &str) -> (Element, Element) {
    let details = util::create_element("details");
    details
        .set_attribute("style", &format!("margin-top:{}", theme::SP_2))
        .ok();

    let summary = util::create_element("summary");
    summary
        .set_attribute(
            "style",
            &format!(
                "cursor:pointer;font-size:12px;padding:{} 0;color:var(--accent-2,#c0c0e0)",
                theme::SP_1
            ),
        )
        .ok();
    util::set_text(&summary, label);
    util::append(&details, &summary);

    let body = util::create_element("div");
    body.set_attribute("style", &format!("margin-top:{}", theme::SP_2)).ok();
    util::append(&details, &body);
    (details, body)
}

// --- Services this device offers (S4, third vocabulary) ---------------------

/// Whether a service this device offers is doing anything for other devices.
///
/// The third §S4 vocabulary beside [`ConnState`] and [`AuthState`], and a
/// genuinely different axis: those describe a *peer*, this describes a *switch
/// on this machine*. Five states, not two, because collapsing them rebuilds the
/// one-sentence failure the reachability work exists to end — a person who is
/// told "not reachable" cannot tell whether to wait, to flip another switch, to
/// reconfigure a router, or to give up:
///
/// - [`On`](Self::On) — asked for, and working.
/// - [`Incomplete`](Self::Incomplete) — on, but something *else* is missing
///   before it does the job you wanted (the app server serving without a
///   rendezvous: a visitor gets a working app and still cannot reach anybody).
/// - [`Pending`](Self::Pending) — asked, no answer yet. Never a failure string:
///   inventing one reports a refusal that has not happened.
/// - [`Refused`](Self::Refused) — asked, and told no. Someone said no; the
///   reason belongs in the row's detail line.
/// - [`Off`](Self::Off) — not asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    On,
    Incomplete,
    Pending,
    Refused,
    Off,
}

impl ServiceState {
    fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            // Distinct GLYPHS as well as colors: color alone is not a state
            // anyone can read on a bad monitor, and these five sit in one column.
            ServiceState::On => ("\u{25cf}", "chip.service_on", "var(--status-ok,#4c4)"), // ●
            ServiceState::Incomplete => {
                ("\u{25d0}", "chip.service_incomplete", "var(--status-warn,#fc9)")
            } // ◐
            ServiceState::Pending => ("\u{25cc}", "chip.service_pending", "var(--text-dim,#888)"), // ◌
            ServiceState::Refused => ("\u{26a0}", "chip.service_refused", "var(--status-warn,#fc9)"), // ⚠
            ServiceState::Off => ("\u{25cb}", "chip.service_off", "var(--text-dim,#888)"), // ○
        }
    }
}

/// Service-state chip (S4). Use everywhere a switch on this device is shown.
pub fn service_chip(state: ServiceState) -> Element {
    let (g, w, c) = state.parts();
    chip(g, w, c)
}

/// **One service this device offers**, as a block rather than a `label: value`
/// line: its name and state, the control that changes it, what that state means
/// for other devices, and room underneath for the string it produces.
///
/// Append the carry-strings (a [`copy_code`]) to the returned element — that
/// placement is the point. These rows used to be an undifferentiated stack of
/// dim `label: value` text, with the strings a person came here for collected in
/// a separate card further down; so "turn this on" and "here is what to type on
/// the other machine" were two unconnected reading tasks. Attaching the string
/// to the switch that produced it makes flipping a switch visibly *yield* the
/// thing you carry.
pub fn service_row(name: &str, state: ServiceState, detail: &str, control: Element) -> Element {
    let row = util::create_element("div");
    row.set_attribute(
        "style",
        &format!(
            "padding:{} 0;border-top:1px solid var(--border,#333)",
            theme::SP_3
        ),
    )
    .ok();

    // Name + chip on the left, the control hard right — so the switches line up
    // as a column you can run an eye down, whatever the detail text does.
    let head = util::create_element("div");
    head.set_attribute("style", theme::HEADER_ROW).ok();
    let left = util::create_element("div");
    left.set_attribute("style", theme::ROW_INLINE).ok();
    let title = util::create_element("span");
    title
        .set_attribute("style", "font-size:13px;font-weight:600")
        .ok();
    util::set_text(&title, name);
    util::append(&left, &title);
    util::append(&left, &service_chip(state));
    util::append(&head, &left);
    util::append(&head, &control);
    util::append(&row, &head);

    if !detail.is_empty() {
        let p = util::create_element("p");
        p.set_attribute(
            "style",
            &format!("font-size:12px;color:var(--text-muted,#c0c0c0);margin:{} 0 0 0", theme::SP_1),
        )
        .ok();
        util::set_text(&p, detail);
        util::append(&row, &p);
    }
    row
}

/// A labelled string to carry to another device, sitting under the
/// [`service_row`] that produced it. The arrow marks it as an *output* of the
/// switch above rather than another fact about it.
pub fn carry_line(ctx: &util::DomCtx, label: &str, value: &str, hint: Option<&str>) -> Element {
    let wrap = util::create_element("div");
    wrap.set_attribute("style", &format!("margin-top:{}", theme::SP_2)).ok();
    let cap = util::create_element("div");
    cap.set_attribute("style", theme::HINT).ok();
    util::set_text(&cap, &format!("\u{2192} {label}"));
    util::append(&wrap, &cap);
    util::append(&wrap, &copy_code(ctx, value, hint));
    wrap
}

// --- Tables (S7) ------------------------------------------------------------
// Repeated records render as an aligned, header-labelled table so a list is
// scannable (read down a column) instead of a wall of free-form rows. Build
// with `table(headers)`, then append `tr(vec![...])` rows to the returned body.

/// A themed table with a header row. Returns `(table, tbody)` — append rows
/// (built with [`tr`]) to `tbody`, then append `table` to your card.
///
/// **The first element is a scroll box holding the table, not the table.** A
/// peer id (44 characters) or a `ws://host:port` is one unbreakable token, so
/// on a phone a bare table's minimum width exceeded its card and the rows ran
/// past the card's background (field report 2026-09-15). Cells wrap anywhere,
/// which fits nearly every row; the box scrolls sideways for what still cannot
/// fit (a chip, a nowrap button). Callers only append the element or put a
/// `data-field` on it, and every selector in the gates reaches rows by
/// descendant, so neither notices the wrapper.
pub fn table(headers: &[&str]) -> (Element, Element) {
    // ⭐ S9 (`B-239`): the wrapper is the size container, so a window narrower
    // than `windowing_mode::NARROW_CONTENT_PX` stacks the rows as cards (`style.rs`
    // `.eb-table`), each cell labelled by its header ([`label_table_cells`]).
    // ⛔ No `overflow-wrap:anywhere` on the table: it dropped every cell's
    // minimum width to one character, so the table never overflowed, never
    // scrolled, and a phone showed single-letter columns.
    let wrap = util::create_element_with_class("div", "eb-table-wrap");
    wrap.set_attribute("style", "max-width:100%;overflow-x:auto").ok();
    let t = util::create_element_with_class("table", "eb-table");
    t.set_attribute("style", "width:100%;border-collapse:collapse;font-size:12px").ok();

    let thead = util::create_element("thead");
    let hrow = util::create_element("tr");
    for h in headers {
        let th = util::create_element("th");
        th.set_attribute(
            "style",
            &format!(
                "text-align:start;padding:{} {};font-size:11px;font-weight:600;\
                 text-transform:uppercase;letter-spacing:0.05em;overflow-wrap:normal;\
                 color:var(--text-dim,#888);border-bottom:1px solid var(--border,#333)",
                theme::SP_1, theme::SP_2
            ),
        )
        .ok();
        util::set_text(&th, h);
        util::append(&hrow, &th);
    }
    util::append(&thead, &hrow);
    util::append(&t, &thead);

    let tbody = util::create_element("tbody");
    util::append(&t, &tbody);
    util::append(&wrap, &t);
    (wrap, tbody)
}

/// A table row (`<tr>`) from a set of cell contents. Each element is wrapped in
/// a `<td>` (pass a text cell via [`td_text`], or any element — a button, a
/// chip — via [`td`]).
pub fn tr(cells: Vec<Element>) -> Element {
    let row = util::create_element("tr");
    for c in cells {
        util::append(&row, &c);
    }
    row
}

/// ⭐ **S10 — what a row's button opens, opens AT that row.** A `<tr>` spanning
/// the table's `columns`, which the caller appends **directly after** the row
/// whose button opened it, and marks that row with [`mark_row_open`]. Returns
/// the row and the box to fill (a title, then the form or the question, then
/// one primary and a Cancel).
///
/// The operator, 12-19, on *Name…* opening a card at the top of Connections:
/// *"you click a button that has an entry, it goes next to where you clicked —
/// not some other side of the screen where you can't see it."* A form drawn
/// anywhere else is AP104. Key the row with `data-key` so a redraw in place
/// keeps it, and its drafts, under its row. Under the narrow token it stacks
/// like every other row, and a spanning cell takes no column label
/// ([`label_table_cells`]).
pub fn row_panel(columns: usize, title: &str) -> (Element, Element) {
    let tr = util::create_element_with_class("tr", "eb-row-panel");
    let td = util::create_element("td");
    td.set_attribute("colspan", &columns.to_string()).ok();
    td.set_attribute("style", theme::TD_ROW_PANEL).ok();
    let body = util::create_element("div");
    body.set_attribute("style", theme::ROW_PANEL).ok();
    body.set_attribute("role", "group").ok();
    if !title.is_empty() {
        body.set_attribute("aria-label", title).ok();
        util::append(&body, &subheading(title));
    }
    util::append(&td, &body);
    util::append(&tr, &td);
    (tr, body)
}

/// The row a [`row_panel`] belongs to: drawn as the open one, and said so to a
/// screen reader.
pub fn mark_row_open(row: &Element) {
    let class = row.get_attribute("class").unwrap_or_default();
    row.set_attribute("class", format!("{class} eb-row-open").trim()).ok();
    row.set_attribute("aria-expanded", "true").ok();
}

/// A `<td>` holding an id or an address — monospace, and the ONE cell that may
/// break anywhere (S9): a 44-character peer id must not widen a table past its
/// window, and no other cell may break a word a character at a time.
pub fn td_mono(text: &str) -> Element {
    let cell = td_text(text);
    let style = cell.get_attribute("style").unwrap_or_default();
    cell.set_attribute("style", &format!("{style};font-family:var(--font-mono,monospace);overflow-wrap:anywhere")).ok();
    cell
}

/// A text `<td>`.
pub fn td_text(text: &str) -> Element {
    let cell = util::create_element("td");
    cell.set_attribute(
        "style",
        &format!(
            "padding:{} {};border-bottom:1px solid var(--border,#333);\
             color:var(--text,#e0e0e0);vertical-align:middle",
            theme::SP_1, theme::SP_2
        ),
    )
    .ok();
    util::set_text(&cell, text);
    cell
}

/// A `<td>` wrapping an element (a button, a status chip, a mono id…).
pub fn td(child: &Element) -> Element {
    let cell = util::create_element("td");
    cell.set_attribute(
        "style",
        &format!(
            "padding:{} {};border-bottom:1px solid var(--border,#333);vertical-align:middle",
            theme::SP_1, theme::SP_2
        ),
    )
    .ok();
    util::append(&cell, child);
    cell
}

// --- The file listing ---------------------------------------------------------
// ⭐⭐ **Every surface that lists files or folders draws them through these** —
// My files and an app's place, Shared with me, saves, the files you offer. They
// used to be four tables built four ways, and a person saw it: a hover and an
// icon in one, a glyph and a bare row in the next (operator, 2026-11-30). One
// shape: the kind's icon and the name (a folder's name opens it), the columns
// the surface needs, then the row's acts, shown on the row pointed at.

/// One column after the name: a short fact ([`FileCell::Text`], muted and
/// unwrapped; `numeric` aligns it to the end) or a control ([`FileCell::El`]).
pub enum FileCell {
    Text { text: String, numeric: bool },
    El(Element),
}

/// One row of a [`file_list`].
pub struct FileRow<'a> {
    pub group: crate::base::file_types::Group,
    pub name: &'a str,
    /// The second line under the name: where it came from, whose app it is.
    pub detail: Option<&'a str>,
    /// One per header between the name and the acts.
    pub cells: Vec<FileCell>,
    /// `(event, value)` the name raises when pressed — a folder opening.
    pub open: Option<(&'a str, &'a str)>,
    /// The acts, from [`file_actions`].
    pub actions: Option<Element>,
}

/// What a caller hangs its `data-*` hooks on.
pub struct FileRowEls {
    pub tr: Element,
    /// The name's button, when the row opens.
    pub open: Option<Element>,
}

/// The listing: the name's header, then one `(header, numeric)` per
/// [`FileCell`]; the acts' column is added. Returns `(table, tbody)` for
/// [`file_row`]s.
pub fn file_list(name: &str, columns: &[(&str, bool)]) -> (Element, Element) {
    // The wrapper is the size container (S9): a file list in any window — not
    // only inside Files' `.fm-wrap` — answers its own width.
    let wrap = util::create_element_with_class("div", "fm-list-wrap");
    let table = util::create_element_with_class("table", "fm-list");
    let thead = util::create_element("thead");
    let htr = util::create_element("tr");
    let th = util::create_element("th");
    util::set_text(&th, name);
    util::append(&htr, &th);
    for (h, numeric) in columns {
        let th = util::create_element_with_class("th", if *numeric { "fm-num" } else { "fm-kind" });
        util::set_text(&th, h);
        util::append(&htr, &th);
    }
    util::append(&htr, &util::create_element("th"));
    util::append(&thead, &htr);
    util::append(&table, &thead);
    let tbody = util::create_element("tbody");
    util::append(&table, &tbody);
    util::append(&wrap, &table);
    (wrap, tbody)
}

/// ⭐ S9: give every body cell of every [`table`] under `root` its column's
/// header as `data-label`, which the narrow layout shows above the value.
/// Run once per window rebuild by the shell (`dom::mod`), so no window has to
/// remember it. A cell that already carries a label keeps it; a column whose
/// header is empty (actions) gets none.
pub fn label_table_cells(root: &Element) {
    use wasm_bindgen::JsCast;
    let Ok(tables) = root.query_selector_all("table.eb-table") else { return };
    for i in 0..tables.length() {
        let Some(table) = tables.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let heads: Vec<String> = match table.query_selector_all("thead th") {
            Ok(ths) => (0..ths.length())
                .map(|j| ths.item(j).and_then(|n| n.text_content()).unwrap_or_default().trim().to_string())
                .collect(),
            Err(_) => continue,
        };
        let Ok(rows) = table.query_selector_all("tbody > tr") else { continue };
        for r in 0..rows.length() {
            let Some(row) = rows.item(r).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
            let Ok(cells) = row.query_selector_all(":scope > td") else { continue };
            for c in 0..cells.length() {
                let Some(cell) = cells.item(c).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
                // A spanning cell is a group label, not a column's value.
                if cell.has_attribute("colspan") {
                    continue;
                }
                match heads.get(c as usize) {
                    Some(h) if !h.is_empty() && !cell.has_attribute("data-label") => {
                        cell.set_attribute("data-label", h).ok();
                    }
                    _ => {}
                }
            }
        }
    }
}

/// The box a row's acts go in — plain buttons, revealed on the row pointed at
/// or tabbed into (a touch screen has no hover, so there they stay).
pub fn file_actions() -> Element {
    util::create_element_with_class("div", "fm-actions")
}

/// A plain act for a [`file_actions`] box.
pub fn file_action(label: &str) -> Element {
    button_el(label, ButtonKind::Plain)
}

pub fn file_row(ctx: &util::DomCtx, row: FileRow<'_>) -> FileRowEls {
    let tr = util::create_element("tr");
    let name_td = util::create_element("td");
    let name = util::create_element_with_class("div", "fm-name");
    let text = util::create_element_with_class("span", "fm-name-text");
    let title = util::create_element("span");
    util::set_text(&title, row.name);
    util::append(&text, &title);
    if let Some(d) = row.detail {
        let el = util::create_element_with_class("span", "fm-detail");
        util::set_text(&el, d);
        util::append(&text, &el);
    }
    let icon = crate::shell::dom::icons::file_icon(row.group);
    let open = row.open.map(|(event, value)| {
        let b = button_el("", ButtonKind::Plain);
        util::append(&b, &icon);
        util::append(&b, &text);
        ctx.on_window_event(&b, "click", event, value);
        util::append(&name, &b);
        b
    });
    if open.is_none() {
        util::append(&name, &icon);
        util::append(&name, &text);
    }
    util::append(&name_td, &name);
    util::append(&tr, &name_td);
    for cell in row.cells {
        match cell {
            FileCell::Text { text, numeric } => {
                let td = util::create_element_with_class("td", if numeric { "fm-num" } else { "fm-kind" });
                util::set_text(&td, &text);
                util::append(&tr, &td);
            }
            FileCell::El(el) => {
                let td = util::create_element_with_class("td", "fm-kind");
                util::append(&td, &el);
                util::append(&tr, &td);
            }
        }
    }
    let acts_td = util::create_element("td");
    if let Some(a) = row.actions {
        util::append(&acts_td, &a);
    }
    util::append(&tr, &acts_td);
    FileRowEls { tr, open }
}

/// The file manager's sidebar (`.fm-side`): what goes in it is [`fm_place`]s, and a group's heading.
pub fn fm_side(label: &str) -> Element {
    let side = util::create_element_with_class("nav", "fm-side");
    side.set_attribute("aria-label", label).ok();
    side
}

/// A heading between a sidebar's groups of places.
pub fn fm_side_group(label: &str) -> Element {
    let group = util::create_element_with_class("div", "fm-side-group");
    util::set_text(&group, label);
    group
}

/// ⭐ **One place in a file manager's sidebar** — Files' places, a peer's repositories: its icon,
/// its name, how many things it holds, and pressed while it is the one shown. Raises `(event,
/// value)`. `data-chip` and `aria-pressed` are the hooks a probe reads.
pub fn fm_place(
    ctx: &util::DomCtx,
    label: &str,
    count: Option<usize>,
    selected: bool,
    event: &str,
    value: &str,
    group: Option<crate::base::file_types::Group>,
) -> Element {
    let b = button_el("", ButtonKind::Plain);
    b.set_attribute("data-chip", value).ok();
    b.set_attribute("aria-pressed", if selected { "true" } else { "false" }).ok();
    if let Some(g) = group {
        util::append(&b, &crate::shell::dom::icons::file_icon(g));
    }
    let text = util::create_element("span");
    util::set_text(&text, label);
    util::append(&b, &text);
    if let Some(n) = count {
        let c = util::create_element_with_class("span", "fm-side-count");
        util::set_text(&c, &n.to_string());
        util::append(&b, &c);
    }
    ctx.on_window_event(&b, "click", event, value);
    b
}

/// ⭐ **One row of a file tree** (`.fm-tree`): a folder (`open` is `Some`) opens and closes in place
/// with its disclosure, a file (`None`) opens; `depth` indents it. `event` and `value` are the press.
#[allow(clippy::too_many_arguments)]
pub fn fm_tree_node(
    ctx: &util::DomCtx,
    label: &str,
    depth: usize,
    group: crate::base::file_types::Group,
    open: Option<bool>,
    selected: bool,
    event: &str,
    value: &str,
) -> Element {
    let b = button_el("", ButtonKind::Plain);
    b.set_attribute("aria-pressed", if selected { "true" } else { "false" }).ok();
    if let Some(open) = open {
        b.set_attribute("aria-expanded", if open { "true" } else { "false" }).ok();
    }
    // The indent is data, not a style choice: one step per level.
    b.set_attribute("style", &format!("padding-inline-start:{}px", 6 + depth * 14)).ok();
    let mark = util::create_element_with_class("span", "fm-tree-mark");
    util::set_text(&mark, match open {
        Some(true) => "▾",
        Some(false) => "▸",
        None => "",
    }); // i18n-ignore — a disclosure glyph
    util::append(&b, &mark);
    util::append(&b, &crate::shell::dom::icons::file_icon(group));
    let text = util::create_element_with_class("span", "fm-tree-name");
    util::set_text(&text, label);
    util::append(&b, &text);
    b.set_attribute("title", label).ok();
    ctx.on_window_event(&b, "click", event, value);
    b
}

/// Where in a listing you are: each step but the last goes back to it, the
/// last is here. A step is `(label, event, value)`. Returns the trail and the
/// steps' buttons, in order, for their hooks.
pub fn file_crumbs(ctx: &util::DomCtx, steps: &[(&str, &str, &str)]) -> (Element, Vec<Element>) {
    let row = util::create_element_with_class("nav", "fm-crumbs");
    let mut links = Vec::new();
    for (i, (label, event, value)) in steps.iter().enumerate() {
        if i > 0 {
            let sep = util::create_element_with_class("span", "fm-crumb-sep");
            sep.set_attribute("aria-hidden", "true").ok();
            util::set_text(&sep, "\u{203a}"); // i18n-ignore — a path separator, not prose
            util::append(&row, &sep);
        }
        if i + 1 == steps.len() {
            let here = util::create_element_with_class("span", "fm-crumb-here");
            here.set_attribute("data-field", "files-crumb-here").ok();
            here.set_attribute("aria-current", "location").ok();
            util::set_text(&here, label);
            util::append(&row, &here);
        } else {
            let b = button_el(label, ButtonKind::Plain);
            ctx.on_window_event(&b, "click", event, value);
            util::append(&row, &b);
            links.push(b);
        }
    }
    (row, links)
}

// --- Non-content states (S5) ------------------------------------------------

/// Loading placeholder — never a blank while an async op is in flight.
pub fn loading(msg: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute("style", theme::HINT).ok();
    // The empty-arg default is a real on-screen string, so it resolves through
    // the catalog like any other. `components.rs` is ALLOW-listed in the prose
    // scan (atoms hold the default labels they emit), which means a hardcoded
    // default here is invisible to the gate by construction — the one place
    // where "the atom owns it" has to mean "the atom localizes it".
    let fallback;
    let text = if msg.is_empty() {
        fallback = crate::i18n::t("state.loading", &[]);
        fallback.as_str()
    } else {
        msg
    };
    util::set_text(&p, text);
    p
}

/// Empty state — a helpful line, not a void. Keep it actionable where possible
/// (append a next-action button to the returned element's parent, or pass the
/// suggestion in `msg`).
pub fn empty(msg: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute("style", theme::HINT).ok();
    util::set_text(&p, msg);
    p
}

/// A `<pre>` output pane holding a single dim message — the empty state of the
/// scrollback-style dev tools (Event Log, Execute Console, Shell, Path Tap,
/// Wire Recorder, Content Stream), which render their body as innerHTML.
pub fn pre_notice(msg: &str) -> Element {
    let pre = util::create_element("pre");
    pre.set_attribute("style", theme::PRE_OUTPUT).ok();
    pre.set_inner_html(&format!(
        "<span style='color:var(--text-dim, #888)'>{}</span>",
        util::escape_html(msg)
    ));
    pre
}

/// The "inspect routing failed to attach" warning pane — a loud first line and
/// a dim line telling the developer where to look. Identical in Path Tap, Wire
/// Recorder and Content Stream, which is why it lives here rather than being
/// written out three times.
pub fn inspect_attach_warning() -> Element {
    let pre = util::create_element("pre");
    pre.set_attribute("style", theme::PRE_OUTPUT).ok();
    pre.set_inner_html(&format!(
        "<span style='color:var(--status-err, #f66)'>{}</span>\n\
         <span style='color:var(--text-dim, #888)'>{}</span>",
        util::escape_html(&crate::i18n::t("inspect.attach_failed", &[])),
        util::escape_html(&crate::i18n::t("inspect.attach_failed_detail", &[])),
    ));
    pre
}

/// Success state — the mirror of [`error`], for an action that reported back
/// well. Same shape and weight so a result line doesn't move or resize when it
/// flips between the two. Exists because a *silent success* is its own bug: the
/// Peer Connections connect had no success surface, so a working connect whose
/// device row the user wasn't watching was indistinguishable from a no-op.
pub fn success(msg: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute(
        "style",
        &format!(
            "color:var(--status-ok,#6c6);font-size:12px;margin:{} 0",
            theme::SP_1
        ),
    )
    .ok();
    util::set_text(&p, &format!("\u{2713} {msg}")); // ✓
    p
}

/// Error state — loud, specific, actionable. Renders in the error color.
/// An **advisory** line — something the user should know and can act on, which
/// is neither a completed action ([`success`]) nor a failure ([`error`]).
///
/// The third tone exists because both of its first consumers had invented it
/// privately: Chat's "this peer can't be reached back" note and the connector
/// reload notice are the same thing — true, unalarming, and actionable — and
/// were on their way to two different colors. S4 is one vocabulary per status;
/// that has to include the tones, or every window drifts its own amber.
pub fn notice(msg: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute(
        "style",
        &format!(
            "color:var(--status-warn,#fc9);font-size:12px;margin:{} 0",
            theme::SP_1
        ),
    )
    .ok();
    util::set_text(&p, &format!("\u{26a0} {msg}")); // ⚠
    p
}

pub fn error(msg: &str) -> Element {
    let p = util::create_element("p");
    p.set_attribute(
        "style",
        &format!(
            "color:var(--status-err,#f66);font-size:12px;margin:{} 0",
            theme::SP_1
        ),
    )
    .ok();
    util::set_text(&p, &format!("\u{2717} {msg}")); // ✗
    p
}

/// **A long string plus a Copy button** — the shared affordance for getting an
/// identifier onto another device.
///
/// This exists because the two surfaces whose whole job is that (System
/// Overview's pairing rows, Peer Connections' devices) had one copy button
/// between them, and the table that lists *the peers you can transfer files to*
/// rendered only a friendly name — so "which peer is this" and "let me send it
/// to the other machine" had no answer on the screen that raised the question.
///
/// `title` is the hover hint; pass `None` when the surrounding label already
/// says what the string is.
pub fn copy_code(ctx: &crate::shell::dom::util::DomCtx, text: &str, title: Option<&str>) -> Element {
    let holder = crate::shell::dom::util::create_element("span");
    holder.set_attribute("style", crate::shell::dom::theme::ID_ROW).ok();

    let code = crate::shell::dom::util::create_element("code");
    code.set_attribute("style", crate::shell::dom::theme::ID_CODE).ok();
    if let Some(t) = title {
        code.set_attribute("title", t).ok();
    }
    crate::shell::dom::util::set_text(&code, text);
    crate::shell::dom::util::append(&holder, &code);

    let copy = button_el(&crate::i18n::t("btn.copy", &[]), ButtonKind::Secondary);
    {
        use wasm_bindgen::JsCast;
        let value = text.to_string();
        ctx.listen(&copy, "click", move |e| {
            if let Some(win) = web_sys::window() {
                let promise = win.navigator().clipboard().write_text(&value);
                // MUST consume the promise: a dropped *rejecting* promise hits
                // index.html's `unhandledrejection` guard, which reloads the
                // whole app. Clipboard writes reject on denied permission, no
                // focus, or an insecure context — and an insecure context is
                // exactly where someone pairing two machines will be.
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                });
            }
            // Acknowledge regardless: the write may be denied, and a button
            // that never responds reads as broken. The text stays selectable,
            // which is the fallback.
            // The pressed button, read from the event: a window redrawn in place
            // discards the element this was built on (`B-270`).
            if let Some(el) = e.current_target().and_then(|t| t.dyn_into::<Element>().ok()) {
                el.set_text_content(Some(&crate::i18n::t("status.copied", &[])));
            }
        });
    }
    crate::shell::dom::util::append(&holder, &copy);
    holder
}
