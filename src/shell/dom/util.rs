//! DOM helper utilities — reduce web-sys boilerplate.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

pub use crate::shell::windowing::window::ClosureVec;

/// Context for DOM event handlers in window views.
///
/// Bundles the action queue, repaint signal, closure storage, and window ID
/// so view code doesn't carry this boilerplate on every handler.
///
/// Common patterns are one-liners:
/// ```ignore
/// ctx.on_window_event(&btn, "click", "set_mode", "guided");
/// ctx.on_select_change(&select, "select_peer");
/// ctx.on_action(&btn, "click", Action::ClearEventLog);
/// ```
///
/// For complex handlers that need custom logic, use `ctx.listen()`.
/// Per-section in-flight text-input values, keyed by `field_id` and
/// owned by the renderer's `WindowSectionState`. The map's lifetime
/// is tied to the window section: closing the window drops it.
///
/// Used by [`tracked_input`] / [`tracked_textarea`] so user typing
/// survives section rebuilds (exec-completion, scrollback appends,
/// etc.) without each window having to re-implement the per-keystroke
/// model.draft pattern.
pub type DraftsMap = Rc<RefCell<std::collections::HashMap<String, String>>>;

/// A native file chooser that is OPEN, keyed by the picker's `data-field`, and
/// owned by the window section like [`DraftsMap`]: it survives a rebuild and is
/// dropped when the window closes.
///
/// ⛔ **A chooser outlives its render.** The dialog (and Firefox's own *"Upload
/// all N files?"* prompt after it) stays up for seconds, and any dirty mark in
/// that time rebuilds the section — which removed the input and its `change`
/// listener, so the choice landed on a dead element and the first press did
/// nothing. So the input a press opens lives on `<body>` with its listeners
/// here; the next press replaces it, `change`/`cancel` forgets it.
pub type ChooserSlots = Rc<RefCell<std::collections::HashMap<String, Chooser>>>;

/// One open chooser: its input, off the section, and the listeners on it.
/// Dropping it takes both away.
pub struct Chooser {
    pub input: Element,
    pub listeners: ClosureVec,
}

impl Drop for Chooser {
    fn drop(&mut self) {
        self.listeners.borrow_mut().clear();
        self.input.remove();
    }
}

#[derive(Clone)]
pub struct DomCtx {
    pub window_id: crate::shell::windowing::window::WindowId,
    pub actions: crate::base::inbox::Inbox<crate::shell::action::Action>,
    pub repaint: crate::shell::windowing::window::RepaintFn,
    pub closures: ClosureVec,
    /// In-flight input drafts for this window section. New
    /// `tracked_input`/`tracked_textarea` helpers read+write this so
    /// typing isn't clobbered when the section rebuilds (subscription
    /// fires, async result lands). Untouched by traditional manual
    /// inputs; opt-in via the helpers.
    pub drafts: DraftsMap,
    /// Open native file choosers ([`ChooserSlots`]) — same lifetime as `drafts`.
    pub choosers: ChooserSlots,
    /// What the person opened in this window — a menu, a sidebar, more of a
    /// list ([`super::view_state::ViewState`]). The render reads it back, so a
    /// redraw in place does not close what they opened.
    pub view_state: super::view_state::ViewState,
    /// App-owned in-memory dial transients (a dial in flight / a dial that gave
    /// up before ever connecting) — the kernel liveness surface does not model
    /// these, so the display models read them from here at render time rather
    /// than from a tree store (`crate::adapters::connectivity::dial_markers`). A cheap Arc-clone handle:
    /// one owner (the app), read here, never a per-window copy.
    pub dial_markers: crate::adapters::connectivity::dial_markers::DialMarkers,
    /// Outcome of the last manual Connect press (`crate::adapters::runtime::connect_attempt`) —
    /// the surface that stops `Action::ConnectPeer` from completing silently.
    /// Same ownership shape as `dial_markers`: one app-owned handle, read at
    /// render. Distinct from it because a manual connect is keyed by the
    /// *address* typed, which has no peer id until the handshake lands.
    pub connect_attempt: crate::adapters::runtime::connect_attempt::ConnectAttempt,
    /// Outcome of the last file offered (`crate::adapters::runtime::offer_attempt`) — the surface
    /// that stops `Action::OfferFile` from completing silently. Same ownership
    /// shape as the two above: one app-owned handle, read at render.
    ///
    /// Unlike them it is also **written from the DOM**, and deliberately: the
    /// file picker and the `array_buffer()` read both sit between the tap and
    /// the action, so a refusal on size or a failed read has no action to ride
    /// and would otherwise be invisible to the app entirely.
    pub offer_attempt: crate::adapters::runtime::offer_attempt::OfferAttempt,
    /// Outcome of the last Pull (`crate::adapters::runtime::pull_attempt`) — same ownership shape
    /// as `offer_attempt`, written only from the app side.
    pub pull_attempt: crate::adapters::runtime::pull_attempt::PullAttempt,
    /// Would a reload change the §6.5 signaling node this session rendezvous
    /// through? A plain fact rather than a handle, because unlike the two above
    /// it is *derived* per frame (boot-time provisioning vs what a fresh resolve
    /// would return) and there is no state for a view to poke.
    ///
    /// It exists because `InitParams.webrtc` is Init-only upstream: choosing a
    /// connector mid-session cannot reach the running establisher, so the choice
    /// is pending until reload and the UI has to say so.
    pub provisioning_drifted: bool,
    /// The window header's tools slot (`.win-tools`), empty at each rebuild: a
    /// view whose controls belong in the window's own title bar puts them here
    /// rather than drawing a second bar (`B-249`, the app player). `None` on a
    /// surface with no window header.
    pub header_tools: Option<web_sys::Element>,
}

impl DomCtx {
    /// Attach a handler that pushes a WindowEvent with static event name and value.
    /// Covers the most common case — a button/radio/checkbox that sets a field.
    pub fn on_window_event(&self, el: &Element, dom_event: &str, event: &str, value: &str) {
        let actions = self.actions.clone();
        let rp = self.repaint.clone();
        let wid = self.window_id;
        let ev: String = event.into();
        let val: String = value.into();
        listen(el, dom_event, move |_| {
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id: wid,
                event: ev.clone(),
                value: val.clone(),
            });
            rp();
        }, &self.closures);
    }

    /// Attach a change handler on a `<select>` that pushes a WindowEvent
    /// with the selected value.
    pub fn on_select_change(&self, el: &Element, event: &str) {
        let actions = self.actions.clone();
        let rp = self.repaint.clone();
        let wid = self.window_id;
        let ev: String = event.into();
        // Read from the event, never a captured element: in a window redrawn in
        // place the element this was built on is discarded (`B-270`, `morph`).
        listen(el, "change", move |e| {
            let val = e
                .current_target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_default();
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id: wid,
                event: ev.clone(),
                value: val,
            });
            rp();
        }, &self.closures);
    }

    /// Attach a handler that pushes a specific action.
    pub fn on_action(&self, el: &Element, dom_event: &str, action: crate::shell::action::Action) {
        let actions = self.actions.clone();
        let rp = self.repaint.clone();
        listen(el, dom_event, move |_| {
            actions.push(action.clone());
            rp();
        }, &self.closures);
    }

    /// **`trigger` opens and closes `target` by `class`**, held under `key` in
    /// the window's [`super::view_state::ViewState`] — so a redraw in place,
    /// which makes `target` match its render, renders it open (`B-270`). For a
    /// menu, a sidebar, a drawer: anything a click shows and a click hides. The
    /// click does not bubble, so a surface's own click-away does not undo it.
    pub fn toggle_class(&self, trigger: &Element, target: &Element, key: &str, class: &str) {
        if self.view_state.is_open(key) {
            let _ = target.class_list().add_1(class);
        }
        let (state, key, class, target) = (self.view_state.clone(), key.to_string(), class.to_string(), target.clone());
        self.listen(trigger, "click", move |evt| {
            evt.stop_propagation();
            let open = state.flip(&key);
            let _ = super::morph::live(&target).class_list().toggle_with_force(&class, open);
        });
    }

    /// Attach a custom event handler. Use for complex handlers that need
    /// to read DOM state, push multiple actions, or have conditional logic.
    pub fn listen(&self, el: &Element, dom_event: &str, handler: impl Fn(web_sys::Event) + 'static) {
        listen(el, dom_event, handler, &self.closures);
    }
}

/// Register an event listener and keep the closure alive in the given storage.
/// Prefer `DomCtx` methods over calling this directly in view code.
pub fn listen(
    el: &Element,
    event: &str,
    handler: impl Fn(web_sys::Event) + 'static,
    closures: &ClosureVec,
) {
    listen_on(el.as_ref(), event, handler, closures);
}

/// [`listen`] on any target — `window`, for an event the page sends there (`THEME_CHANGE_EVENT`).
pub fn listen_on(
    target: &web_sys::EventTarget,
    event: &str,
    handler: impl Fn(web_sys::Event) + 'static,
    closures: &ClosureVec,
) {
    let closure = Closure::wrap(Box::new(handler) as Box<dyn Fn(web_sys::Event)>);
    target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())
        .ok();
    // Owned, so a section's rebuild frees it (`ClosureVec`, B-148) — and taken
    // off its target first ([`Listener`]).
    closures.borrow_mut().push(Box::new(Listener { target: target.clone(), event: event.to_string(), closure }));
}

/// Move every listener the fresh render attached to an element the morph
/// discarded onto the live element it became (`B-270`). Listeners on elements
/// that were inserted stay where they are.
///
/// A listener left on an element that is neither live nor kept is logged as
/// [`super::morph::DISCARDED_LISTENER`]: it was attached inside a `morph::KEEP`
/// body (whose fresh copy is discarded whole, so its listener never fires), or
/// on an element the render never attached. Either way it is dead.
pub fn retarget_listeners(closures: &ClosureVec, window: &str) {
    for entry in closures.borrow_mut().iter_mut() {
        let Some(l) = entry.downcast_mut::<Listener>() else { continue };
        let Some(live) = super::morph::live_target(&l.target) else {
            if l.target.dyn_ref::<web_sys::Node>().is_some_and(|n| !n.is_connected()) {
                tracing::warn!(
                    window = %window,
                    event = %l.event,
                    "{}: a listener is on an element this redraw discarded or never attached; inside a `morph::KEEP` body, the body must own it (`B-270`)",
                    super::morph::DISCARDED_LISTENER
                );
            }
            continue;
        };
        let f = l.closure.as_ref().unchecked_ref();
        let _ = l.target.remove_event_listener_with_callback(&l.event, f);
        let _ = live.add_event_listener_with_callback(&l.event, f);
        l.target = live;
    }
}

/// ⛔ **A listener whose closure is freed comes off its element first.** A
/// section's rebuild drops its `ClosureVec` and removes its DOM in the same
/// step, which was held to be enough (`memory/peers-arms-and-storage`, the
/// 11-14 entry). It is not: an event already QUEUED as a task — `toggle` on a
/// `<details>`, `load`/`error` on an image — is still dispatched to the removed
/// element, and its listener then throws *closure invoked recursively or after
/// being dropped*. Caught at boot by the hand run's H0 (11-29 (e), 2 boots in
/// 4). The listener list is read at dispatch, so removing it here is the fix
/// whatever the timing.
struct Listener {
    target: web_sys::EventTarget,
    event: String,
    closure: Closure<dyn Fn(web_sys::Event)>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Runs before the fields drop, so the closure is still alive here.
        let _ = self.target.remove_event_listener_with_callback(&self.event, self.closure.as_ref().unchecked_ref());
    }
}

/// Is a key press landing in something a person types into — a text input,
/// a textarea, an editable element? Read from the event's COMPOSED path,
/// because at the document a press inside a window is retargeted to the
/// shadow host and `event.target` says nothing about the field.
pub fn typing_target(ev: &web_sys::Event) -> bool {
    let Ok(el) = ev.composed_path().get(0).dyn_into::<web_sys::HtmlElement>() else {
        return false;
    };
    if el.is_content_editable() || el.dyn_ref::<web_sys::HtmlTextAreaElement>().is_some() {
        return true;
    }
    match el.dyn_ref::<web_sys::HtmlInputElement>() {
        Some(i) => !matches!(
            i.type_().as_str(),
            "checkbox" | "radio" | "button" | "submit" | "reset" | "range" | "color" | "file" | "image" // i18n-ignore — input types
        ),
        None => false,
    }
}

/// Does this platform's Option key TYPE characters (macOS, iOS: Option+A is
/// `å`)? Where it does, Alt is called Option and a binding leaves a typed
/// character to its field (`crate::shell::keyboard`).
pub fn option_key_types() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().platform().ok())
        .is_some_and(|p| p.starts_with("Mac") || p.starts_with("iP")) // i18n-ignore — platform names
}

pub fn document() -> Document {
    web_sys::window().unwrap().document().unwrap()
}

// --- Fullscreen API ---------------------------------------------------------
//
// Reached through `Reflect` rather than `web_sys`, and the reason is not style:
// `Element::request_fullscreen` is typed `-> Result<(), JsValue>` in web-sys
// 0.3, so it **calls the method and drops the Promise the method returns**. That
// Promise REJECTS whenever the request is refused — no transient activation, an
// element the engine will not promote, a WebView built with fullscreen off — and
// a dropped rejecting Promise is the standing footgun in this repo (`index.html`
// warns on a post-start `unhandledrejection`, and reloads the whole app on a
// pre-start one). Calling through `Reflect` hands us the return value so we can
// consume it. The same applies to `Document::exit_fullscreen`, typed `-> ()`.
//
// The prefixed names are asked for second because WebKitGTK — the Tauri Linux
// WebView — shipped the unprefixed API only recently, and the cost of a second
// `Reflect::get` on a path that runs once per button press is nothing.

/// Invoke the first of `names` that exists on `target`, consuming a returned
/// Promise so a refusal never surfaces as an unhandled rejection. Returns
/// whether a method was found and called (NOT whether the transition happened —
/// that is asynchronous, and the only honest observer of it is
/// `fullscreenchange`).
fn call_consuming_promise(target: &wasm_bindgen::JsValue, names: &[&str]) -> bool {
    for name in names {
        let Ok(prop) = js_sys::Reflect::get(target, &wasm_bindgen::JsValue::from_str(name)) else {
            continue;
        };
        let Ok(f) = prop.dyn_into::<js_sys::Function>() else {
            continue;
        };
        let Ok(ret) = f.call0(target) else {
            return false;
        };
        if let Ok(promise) = ret.dyn_into::<js_sys::Promise>() {
            wasm_bindgen_futures::spawn_local(async move {
                let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
            });
        }
        return true;
    }
    false
}

/// Open a file input's chooser, preferring `showPicker()` **because it
/// reports**. `Ok(())` means the engine accepted the request; `Err(reason)` is
/// a refusal with the engine's own words.
///
/// **The whole point is the return type.** `HTMLElement::click()` on a hidden
/// file input is fire-and-forget: if the engine declines to open a chooser
/// there is no dialog, no `change` event, no exception and no console entry —
/// which is exactly how this was reported from Android/Firefox: a button that
/// did nothing there and works on desktop. `showPicker()` throws instead
/// (`NotAllowedError` without transient activation, `InvalidStateError`,
/// `SecurityError`), so the same failure arrives as a sentence we can put on
/// screen. It is also the API specified for programmatic opening, where
/// `.click()` is a workaround that predates it.
///
/// `.click()` remains the fallback for engines older than `showPicker`
/// (Firefox 101+, Chrome 99+, Safari 16+), so nothing that works today stops
/// working. **A caller must surface the `Err`** — swallowing it rebuilds the
/// exact silence this exists to remove.
pub fn show_file_picker(el: &web_sys::HtmlElement) -> Result<(), String> {
    let target: wasm_bindgen::JsValue = el.clone().into();
    if let Ok(prop) = js_sys::Reflect::get(&target, &wasm_bindgen::JsValue::from_str("showPicker"))
    {
        if let Ok(f) = prop.dyn_into::<js_sys::Function>() {
            return match f.call0(&target) {
                Ok(_) => Ok(()),
                // `showPicker` throws synchronously; there is no promise to
                // consume, so this cannot become an unhandled rejection.
                Err(e) => Err(describe_js_error(&e)),
            };
        }
    }
    el.click();
    Ok(())
}

/// A thrown JS value as something a person can read. A `DOMException` carries a
/// `name` and a `message`; anything else falls back to its debug form, which is
/// still better than nothing on screen.
pub fn describe_js_error(e: &wasm_bindgen::JsValue) -> String {
    let get = |k: &str| {
        js_sys::Reflect::get(e, &wasm_bindgen::JsValue::from_str(k))
            .ok()
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty())
    };
    match (get("name"), get("message")) {
        (Some(n), Some(m)) => format!("{n}: {m}"),
        (Some(n), None) => n,
        (None, Some(m)) => m,
        _ => format!("{e:?}"),
    }
}

/// Can this document take an element fullscreen at all? A WebView embedder may
/// compile the API out or switch it off; a button that cannot work must not be
/// rendered rather than press silently.
pub fn fullscreen_supported() -> bool {
    let doc: wasm_bindgen::JsValue = document().into();
    for name in ["fullscreenEnabled", "webkitFullscreenEnabled"] {
        if let Ok(v) = js_sys::Reflect::get(&doc, &wasm_bindgen::JsValue::from_str(name)) {
            if v.as_bool() == Some(true) {
                return true;
            }
        }
    }
    false
}

/// Ask for `el` to fill the screen. Must be called from a user gesture.
pub fn request_fullscreen(el: &Element) {
    let target: wasm_bindgen::JsValue = el.clone().into();
    call_consuming_promise(&target, &["requestFullscreen", "webkitRequestFullscreen"]);
}

/// Leave fullscreen, whichever element is in it.
pub fn exit_fullscreen() {
    let target: wasm_bindgen::JsValue = document().into();
    call_consuming_promise(&target, &["exitFullscreen", "webkitExitFullscreen"]);
}

/// Is `el` the element currently filling the screen?
///
/// Asked as `el.matches(":fullscreen")`, **not** by comparing against
/// `document.fullscreenElement`: our windows render inside a shadow root, and
/// that property retargets to the shadow *host*, so the comparison is false for
/// every element we would ever ask about.
pub fn is_fullscreen(el: &Element) -> bool {
    for sel in [":fullscreen", ":-webkit-full-screen"] {
        // `matches` throws on a selector the engine does not know, which is the
        // signal to try the other spelling rather than an error.
        if let Ok(true) = el.matches(sel) {
            return true;
        }
    }
    false
}

pub fn create_element(tag: &str) -> Element {
    document().create_element(tag).unwrap()
}

pub fn create_element_with_class(tag: &str, class: &str) -> Element {
    let el = create_element(tag);
    el.set_class_name(class);
    el
}

pub fn set_text(el: &Element, text: &str) {
    el.set_text_content(Some(text));
}

/// Escape a string for safe interpolation into an HTML string passed
/// to `set_inner_html`. Use this for **every** data value spliced into
/// an innerHTML template — peer ids, labels, addresses, payloads, log
/// messages — even when the value looks hash-like today (the moment a
/// field carries user/remote text it becomes an injection vector).
/// Do NOT use it on intentional markup (e.g. generated SVG).
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn set_attr(el: &Element, name: &str, value: &str) {
    el.set_attribute(name, value).unwrap();
}

pub fn append(parent: &Element, child: &Element) {
    parent.append_child(child).unwrap();
}

/// Insert `child` as the FIRST child of `parent` (so it renders at the top of
/// the stack). Used for new window sections so the newest window shows above
/// the rest instead of pushed to the bottom of a scrolled container.
pub fn prepend(parent: &Element, child: &Element) {
    let _ = parent.insert_before(child, parent.first_child().as_ref());
}

pub fn clear_children(el: &Element) {
    el.set_inner_html("");
}

/// Create an `<input type="text">` whose value survives section
/// rebuilds. The element's value is sourced from the section's
/// drafts map (`ctx.drafts`) when `field_id` is present there;
/// otherwise it falls back to `initial`. Each keystroke fires an
/// `input` event that writes the live value into the drafts map —
/// without going through the action queue, so no rebuild is
/// triggered and other windows aren't perturbed.
///
/// Use this in place of manually-constructed `<input>` elements
/// anywhere the user types more than a one-shot value (URI fields,
/// query filters, path inputs). The shell's prompt input uses the
/// same pattern but with its own model.draft because it also
/// participates in arrow-key history walking — that loop wants the
/// value reflected in model state, not just the renderer.
///
/// Reading the latest value at submit time: read from
/// `ctx.drafts.borrow().get(field_id)` (falling back to the form's
/// initial when absent).
pub fn tracked_input(
    parent: &Element,
    ctx: &DomCtx,
    field_id: &str,
    initial: &str,
    style: &str,
) -> Element {
    let input = tracked_input_el(ctx, field_id, initial, style);
    append(parent, &input);
    input
}

/// Detached [`tracked_input`]: builds the draft-tracked `<input>` without
/// appending it, so composers (`components::text_input`, `components::field`)
/// decide where it lands. Same mechanism, same drafts contract.
pub fn tracked_input_el(
    ctx: &DomCtx,
    field_id: &str,
    initial: &str,
    style: &str,
) -> Element {
    let value = ctx
        .drafts
        .borrow()
        .get(field_id)
        .cloned()
        .unwrap_or_else(|| initial.to_string());
    let input = create_element("input");
    input.set_attribute("type", "text").ok();
    input.set_attribute("value", &value).ok();
    input.set_attribute("data-field", field_id).ok();
    input.set_attribute("style", style).ok();

    // Track every keystroke directly into the drafts map. No action
    // dispatch, no save_state — just an in-memory write that
    // subsequent rebuilds read back. Without this, rebuilds clobber
    // the user's typing.
    let drafts = ctx.drafts.clone();
    let id = field_id.to_string();
    listen(
        &input,
        "input",
        move |evt: web_sys::Event| {
            let Some(target) =
                evt.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
            else {
                return;
            };
            drafts.borrow_mut().insert(id.clone(), target.value());
        },
        &ctx.closures,
    );

    input
}

/// Same as [`tracked_input`] but for multi-line text. The `<textarea>`'s
/// `value` is set via `set_text_content` (textareas hold content in
/// text rather than the `value` attribute).
pub fn tracked_textarea(
    parent: &Element,
    ctx: &DomCtx,
    field_id: &str,
    initial: &str,
    style: &str,
) -> Element {
    let value = ctx
        .drafts
        .borrow()
        .get(field_id)
        .cloned()
        .unwrap_or_else(|| initial.to_string());
    let area = create_element("textarea");
    area.set_attribute("data-field", field_id).ok();
    area.set_attribute("style", style).ok();
    area.set_text_content(Some(&value));

    let drafts = ctx.drafts.clone();
    let id = field_id.to_string();
    listen(
        &area,
        "input",
        move |evt: web_sys::Event| {
            let Some(target) = evt
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
            else {
                return;
            };
            drafts.borrow_mut().insert(id.clone(), target.value());
        },
        &ctx.closures,
    );

    append(parent, &area);
    area
}

/// Schedule an autoscroll-to-bottom of `el` after the current render
/// task finishes. The `setTimeout(0)` runs once the section has been
/// attached and the browser has computed dimensions, so `scrollTop =
/// scrollHeight` actually pins to the latest content. Use this on any
/// `<pre>`-style scrolling region that gets fresh content appended
/// (event log, query results, exec results, shell scrollback).
///
/// One-shot via `Closure::once_into_js`; no manual lifetime
/// management needed.
pub fn schedule_scroll_to_bottom(el: &Element) {
    use wasm_bindgen::closure::Closure;
    let el_for_scroll = el.clone();
    let cb = Closure::once_into_js(move || {
        // After the pass: in a window redrawn in place `el` may be the discarded copy.
        if let Ok(p) = super::morph::live(&el_for_scroll).dyn_into::<web_sys::HtmlElement>() {
            p.set_scroll_top(p.scroll_height());
        }
    });
    if let Some(win) = web_sys::window() {
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.unchecked_ref(),
            0,
        );
    }
}

/// ⛔ **What has focus, as seen from `node`'s root** — the shadow root the windows
/// render in, else the document. `document.activeElement` is only the shadow
/// HOST (`#dom-layer`) whenever anything in a window has focus, so a check that
/// reads it is dead: it shipped three times (11-16's focus restore, `B-275`,
/// `B-270`'s morph). Gate: `tools/focus-read-lint.py`.
pub fn active_in(node: &web_sys::Node) -> Option<Element> {
    match node.get_root_node().dyn_into::<web_sys::ShadowRoot>() {
        Ok(root) => root.active_element(),
        Err(_) => document().active_element(),
    }
}

/// The text field a person was typing in when a section was torn down: which
/// one (`data-field`) and where the cursor was. See [`capture_focus`].
pub struct HeldFocus {
    field: String,
    start: Option<u32>,
    end: Option<u32>,
}

/// ⭐ **A rebuild never takes the field a person is typing in** (2026-11-16,
/// the operator: *"every time you use a key it breaks the focus"*). A window
/// rebuild replaces every element in its section, so the focused `<input>` is
/// detached and focus falls to nothing. Read here, before the teardown —
/// **the root's** `activeElement`, because the windows live in a shadow root
/// and the document's is only ever the host — and put back by
/// [`restore_focus`] once the new content is attached.
///
/// Only a draft-tracked field (`data-field`, `components::text_input` /
/// `tracked_textarea`) is followed; the new render finds its twin by that id.
/// ⛔ Why not in the view: `focus()` inside `render_dom` does nothing (the
/// content is attached after it returns), and a view's *was this rebuild a
/// keystroke* flag also fires on later rebuilds the keystroke did not cause,
/// taking focus back after the person has left.
pub fn capture_focus(section: &Element) -> Option<HeldFocus> {
    let active = active_in(section)?;
    if !section.contains(Some(&active)) {
        return None;
    }
    let field = active.get_attribute("data-field")?;
    if let Some(i) = active.dyn_ref::<web_sys::HtmlInputElement>() {
        return Some(HeldFocus {
            field,
            start: i.selection_start().ok().flatten(),
            end: i.selection_end().ok().flatten(),
        });
    }
    if let Some(t) = active.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        return Some(HeldFocus {
            field,
            start: t.selection_start().ok().flatten(),
            end: t.selection_end().ok().flatten(),
        });
    }
    None
}

/// Take focus **without scrolling** (`preventScroll`). A plain `focus()` scrolls
/// every ancestor until the element shows, and the window area is one: a
/// rebuild that put focus back in a search box the person had scrolled away from
/// pulled the whole column back to it (operator, 2026-12-01, `B-237`). Moving
/// the page is [`reveal`]'s job, and only for something the person asked for.
pub fn focus_in_place(el: &web_sys::HtmlElement) {
    let opts = web_sys::FocusOptions::new();
    opts.set_prevent_scroll(true);
    let _ = el.focus_with_options(&opts);
}

/// Bring a window (or any element) into view the way a person can follow:
/// **not at all** when it is already wholly visible in its scroller, otherwise a
/// smooth scroll to its top edge — instant under `prefers-reduced-motion`.
/// Never call it for something the person did not ask for: activity in another
/// window must not move the page (`B-237`).
pub fn reveal(el: &Element) {
    let r = el.get_bounding_client_rect();
    let (top, bottom) = match scroll_parent_rect(el) {
        Some(p) => (p.top(), p.bottom()),
        None => (0.0, web_sys::window().and_then(|w| w.inner_height().ok()).and_then(|h| h.as_f64()).unwrap_or(0.0)),
    };
    if r.top() >= top - 1.0 && r.bottom() <= bottom + 1.0 {
        return;
    }
    let reduce = web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches());
    let opts = web_sys::ScrollIntoViewOptions::new();
    opts.set_behavior(if reduce { web_sys::ScrollBehavior::Instant } else { web_sys::ScrollBehavior::Smooth });
    opts.set_block(web_sys::ScrollLogicalPosition::Start);
    opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
    el.scroll_into_view_with_scroll_into_view_options(&opts);
}

/// After the next frame has applied a new size, bring `el`'s FAR edge into view
/// (its bottom, or its trailing edge when `horizontal`) — smoothly, instant under
/// `prefers-reduced-motion`. For a control the person pressed to make `el`
/// bigger (`B-240`), never for anything else (`B-237`).
///
/// ⚠ Two frames, not one: the press asks for a frame and the reconcile applies
/// the size in it; a callback registered now could run *before* that one in the
/// same frame and measure the old box.
pub fn reveal_far_edge_after_frame(el: &Element, horizontal: bool) {
    let Some(win) = web_sys::window() else { return };
    let el = el.clone();
    let outer = Closure::once_into_js(move || {
        let inner = Closure::once_into_js(move || {
            let el = super::morph::live(&el);
            if !el.is_connected() {
                return;
            }
            let reduce = web_sys::window()
                .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
                .is_some_and(|m| m.matches());
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_behavior(if reduce { web_sys::ScrollBehavior::Instant } else { web_sys::ScrollBehavior::Smooth });
            let (block, inline) = if horizontal {
                (web_sys::ScrollLogicalPosition::Nearest, web_sys::ScrollLogicalPosition::End)
            } else {
                (web_sys::ScrollLogicalPosition::End, web_sys::ScrollLogicalPosition::Nearest)
            };
            opts.set_block(block);
            opts.set_inline(inline);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        });
        if let Some(w) = web_sys::window() {
            let _ = w.request_animation_frame(inner.unchecked_ref());
        }
    });
    let _ = win.request_animation_frame(outer.unchecked_ref());
}

/// The nearest ancestor that scrolls (crossing a shadow root to its host), as
/// a viewport rect — the box [`reveal`] judges *already visible* against.
fn scroll_parent_rect(el: &Element) -> Option<web_sys::DomRect> {
    let win = web_sys::window()?;
    let mut cur = el.parent_element().or_else(|| {
        el.get_root_node().dyn_into::<web_sys::ShadowRoot>().ok().map(|r| r.host())
    });
    while let Some(p) = cur {
        if let Ok(Some(cs)) = win.get_computed_style(&p) {
            let oy = cs.get_property_value("overflow-y").unwrap_or_default();
            if (oy == "auto" || oy == "scroll") && p.scroll_height() > p.client_height() {
                return Some(p.get_bounding_client_rect());
            }
        }
        cur = p.parent_element().or_else(|| {
            p.get_root_node().dyn_into::<web_sys::ShadowRoot>().ok().map(|r| r.host())
        });
    }
    None
}

/// [`capture_focus`]'s other half: focus the rebuilt twin and put the cursor
/// back (clamped to what the field now holds). Call it after the content is
/// attached. A field the new render no longer draws is simply not found.
pub fn restore_focus(section: &Element, held: Option<HeldFocus>) {
    let Some(held) = held else { return };
    if held.field.contains(['"', '\\']) {
        return;
    }
    let Ok(Some(el)) = section.query_selector(&format!("[data-field=\"{}\"]", held.field)) else {
        return;
    };
    let clamp = |len: usize, v: Option<u32>| v.map(|v| v.min(len as u32));
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        focus_in_place(i);
        let len = i.value().encode_utf16().count();
        if let (Some(a), Some(b)) = (clamp(len, held.start), clamp(len, held.end)) {
            let _ = i.set_selection_range(a, b);
        }
    } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        focus_in_place(t);
        let len = t.value().encode_utf16().count();
        if let (Some(a), Some(b)) = (clamp(len, held.start), clamp(len, held.end)) {
            let _ = t.set_selection_range(a, b);
        }
    }
}

/// Focus `el` once it is on the page, cursor at the end — for a field that
/// should take focus when it first **appears** (an opened form, the shell's
/// prompt). Following focus across a rebuild is [`capture_focus`]'s job, not
/// this one's.
///
/// ⛔ `focus()` inside `render_dom` does nothing (the content is attached
/// after it returns), so this waits for a microtask. It takes focus only when
/// nobody holds it — judged at **the shadow root**, where the windows live:
/// the document's `activeElement` is the host whenever anything in any window
/// is focused, and reading that as *nobody* took focus from other windows.
pub fn refocus_when_attached(el: &Element) {
    take_focus_when_attached(el, false);
}

/// [`refocus_when_attached`] **once per window**: the first time the field
/// appears in its window, never on a later rebuild. For a field that is drawn
/// on every render (the Shell's prompt): the field a person is typing in keeps
/// focus through [`capture_focus`], so a later *nobody holds focus* means the
/// person clicked elsewhere — and taking it back then scrolled the column to
/// the Shell whenever anything rebuilt it (`B-237`).
pub fn focus_once_per_window(el: &Element) {
    take_focus_when_attached(el, true);
}

/// Marks a window's `<section>` (which outlives its rebuilds) once
/// [`focus_once_per_window`] has offered focus in it.
const FOCUS_OFFERED_ATTR: &str = "data-focus-offered"; // i18n-ignore — attribute name

fn take_focus_when_attached(el: &Element, once: bool) {
    let el = el.clone();
    let cb = Closure::once_into_js(move || {
        // After the pass: in a window redrawn in place `el` may be the discarded copy.
        let el = super::morph::live(&el);
        if !el.is_connected() {
            return;
        }
        if once {
            match el.closest("section.window") {
                Ok(Some(section)) => {
                    if section.has_attribute(FOCUS_OFFERED_ATTR) {
                        return;
                    }
                    let _ = section.set_attribute(FOCUS_OFFERED_ATTR, "");
                }
                _ => return,
            }
        }
        let active = active_in(&el);
        // ⚠ A focused WINDOW is nobody too. Sections take focus since the
        // keyboard slice (`DomRenderer::show_window`, and a click on a window's
        // blank space), and reading that as *someone holds focus* stopped a new
        // Apps window's search taking the cursor after Alt+] had landed on
        // another window.
        let orphaned = match active {
            None => true,
            Some(a) => {
                let tag = a.tag_name().to_uppercase();
                tag == "BODY" || tag == "HTML" || a.matches("section.window").unwrap_or(false)
            }
        };
        if !orphaned {
            return;
        }
        if let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() {
            focus_in_place(&input);
            let end = input.value().encode_utf16().count() as u32;
            let _ = input.set_selection_range(end, end);
        }
    });
    // One-shot: `once_into_js` frees the closure when it runs.
    if let Some(win) = web_sys::window() {
        win.queue_microtask(cb.unchecked_ref());
    }
}

pub fn get_element_by_id(id: &str) -> Option<Element> {
    document().get_element_by_id(id)
}

/// **Where a person has scrolled, in one window** — `"{scope}\u{1f}{address}"`
/// → `(top, left)`. Written by the window's own `scroll` listener
/// ([`listen_for_scroll`]) as the person scrolls, and put back after every
/// rebuild ([`restore_scroll_marks`]).
///
/// ⛔ **Every scroller in every window, with nothing to opt into.** A rebuild
/// tears the whole section down and draws it again, so a position nobody kept
/// is the top. This was opt-in (`data-scroll-key`), two views had opted in, and
/// every other window jumped to its top on any click (the operator, 12-03 (g):
/// a Settings checkbox). Recorded at scroll time, not read at rebuild time:
/// reading `scrollTop` across a section before tearing it down forces a layout
/// per window rebuilt, and a frame can rebuild every window.
pub type ScrollMarks = Rc<RefCell<std::collections::HashMap<String, (i32, i32)>>>;

const SCOPE_SEP: char = '\u{1f}';

/// The address of `el` under `root`: its nearest ancestor-or-self carrying
/// `data-scroll-key` (or the root, as `""`), then the child indices down to it.
/// Stable across a rebuild that draws the same structure; a view whose
/// preceding siblings come and go names its scroller with `data-scroll-key`.
pub fn scroll_address(root: &Element, el: &Element) -> Option<String> {
    let mut path: Vec<u32> = Vec::new();
    let mut cur = el.clone();
    loop {
        if let Some(key) = cur.get_attribute("data-scroll-key") {
            return Some(format!("{key}>{}", join_path(&path)));
        }
        if &cur == root {
            return Some(format!(">{}", join_path(&path)));
        }
        let parent = cur.parent_element()?;
        let mut index = 0u32;
        let mut prev = cur.previous_element_sibling();
        while let Some(p) = prev {
            index += 1;
            prev = p.previous_element_sibling();
        }
        path.push(index);
        cur = parent;
    }
}

fn join_path(path: &[u32]) -> String {
    path.iter().rev().map(u32::to_string).collect::<Vec<_>>().join(".")
}

/// The element at `address` under `root`, if the rebuild drew one there.
pub fn find_by_scroll_address(root: &Element, address: &str) -> Option<Element> {
    let (key, path) = address.split_once('>')?;
    let mut cur = if key.is_empty() {
        root.clone()
    } else {
        root.query_selector(&format!("[data-scroll-key=\"{key}\"]")).ok()??
    };
    for step in path.split('.').filter(|s| !s.is_empty()) {
        let n: u32 = step.parse().ok()?;
        let mut child = cur.first_element_child()?;
        for _ in 0..n {
            child = child.next_element_sibling()?;
        }
        cur = child;
    }
    Some(cur)
}

/// Record every scroll inside `root` into `marks`, under the scope the window
/// is showing now. `scroll` does not bubble, so this listens in the capture
/// phase. The closure is the caller's to hold for the section's life.
pub fn listen_for_scroll(root: &Element, marks: ScrollMarks, scope: Rc<RefCell<String>>) -> Closure<dyn FnMut(web_sys::Event)> {
    let root_for_cb = root.clone();
    let cb = Closure::wrap(Box::new(move |e: web_sys::Event| {
        let Some(el) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
        let Some(address) = scroll_address(&root_for_cb, &el) else { return };
        let key = format!("{}{SCOPE_SEP}{address}", scope.borrow());
        let (top, left) = (el.scroll_top(), el.scroll_left());
        let mut marks = marks.borrow_mut();
        if top == 0 && left == 0 {
            marks.remove(&key);
        } else {
            marks.insert(key, (top, left));
        }
    }) as Box<dyn FnMut(web_sys::Event)>);
    root.add_event_listener_with_callback_and_bool("scroll", cb.as_ref().unchecked_ref(), true).ok();
    cb
}

/// Put back what [`listen_for_scroll`] recorded under `scope`, after a rebuild
/// is attached. Only writes; a mark whose element was not drawn this time is
/// kept for the rebuild that draws it. Past the end of shorter content, the
/// browser clamps.
pub fn restore_scroll_marks(root: &Element, marks: &ScrollMarks, scope: &str) {
    put_back_scroll_marks(root, marks, scope, false);
}

/// [`restore_scroll_marks`] for a window redrawn in place: only a scroller
/// that LOST its place — at its start with a mark that says otherwise, because
/// the morph replaced it rather than kept it. One that was kept is not written:
/// setting `scrollTop` on a scroller in motion stops a touch fling dead.
pub fn restore_lost_scroll_marks(root: &Element, marks: &ScrollMarks, scope: &str) {
    put_back_scroll_marks(root, marks, scope, true);
}

fn put_back_scroll_marks(root: &Element, marks: &ScrollMarks, scope: &str, only_lost: bool) {
    let marks = marks.borrow().clone();
    for (key, (top, left)) in marks {
        let Some((s, address)) = key.split_once(SCOPE_SEP) else { continue };
        if s != scope {
            continue;
        }
        if let Some(el) = find_by_scroll_address(root, address) {
            if only_lost && (el.scroll_top() != 0 || el.scroll_left() != 0) {
                continue;
            }
            el.set_scroll_top(top);
            el.set_scroll_left(left);
        }
    }
}

/// Scroll every scroller inside `root` back to its start. A window redrawn in
/// place keeps its elements, and with them the scroll of the place it was
/// showing: when it navigates ([`crate::shell::windowing::window::WindowView::scroll_scope`]
/// moves), this is what a rebuild's fresh elements would have been, before
/// [`restore_scroll_marks`] puts back what the new place had (`B-270`).
pub fn reset_scrolls(root: &Element) {
    let Ok(all) = root.query_selector_all("*") else { return };
    for i in 0..all.length() {
        let Some(el) = all.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        if el.scroll_top() != 0 || el.scroll_left() != 0 {
            el.set_scroll_top(0);
            el.set_scroll_left(0);
        }
    }
}

pub fn set_mode_class(mode_class: &str, mode_label: &str) {
    if let Some(container) = get_element_by_id("app-container") {
        container.set_class_name(mode_class);
    }
    if let Some(display) = get_element_by_id("mode-display") {
        set_text(&display, mode_label);
    }
}

/// How many character cells the status bar's segment area has room for.
///
/// **The one place the bar is measured**, and it measures the segment host
/// rather than the bar, because `#mode-display` is `flex: 1; min-width: 0` and
/// therefore already *is* the space left over after the product name and the
/// site toggle. Subtracting "furniture" from the bar's width instead would be a
/// feedback loop: an empty host measures narrow, so fewer segments render, so
/// it stays narrow.
///
/// A bar that has not laid out yet reports 0, which renders no segments for one
/// frame and corrects on the next — preferable to guessing a width and painting
/// a tier the bar cannot hold.
pub fn status_bar_cells() -> usize {
    let Some(host) = get_element_by_id("mode-display") else { return 0 };
    crate::shell::status_bar::cells_available(host.client_width() as f64)
}

/// Set only the `#app-container` mode class (`mode-dom` chrome /
/// `mode-site` overlay) without touching the mode-display label. The
/// Site Mode toggle calls this when the active surface changes.
pub fn set_container_mode(mode_class: &str) {
    if let Some(container) = get_element_by_id("app-container") {
        container.set_class_name(mode_class);
    }
}

/// Show/hide the always-on status bar. Hidden in Site Mode so the
/// overlay fills the whole page (a real full-screen site) — the "back to
/// chrome" control then lives in the site's own nav bar, not here.
pub fn set_status_bar_visible(visible: bool) {
    if let Some(bar) = get_element_by_id("status-bar") {
        if let Some(html) = bar.dyn_ref::<web_sys::HtmlElement>() {
            let _ = html
                .style()
                .set_property("display", if visible { "flex" } else { "none" });
        }
    }
}

/// Update the status-bar site toggle: visibility (`show` = the deployment
/// exposes the toggle *and* a site is available — no site ⇒ inert, the button
/// vanishes) + a **symbol** label (no words, so wording never drifts). A
/// strict content-site deployment / a no-site deployment passes `show = false`
/// and the button is gone. `active` only affects the title/glyph; in practice
/// the status bar is hidden while the overlay is active, so the visible state
/// is the "enter" one.
pub fn set_site_toggle(show: bool, active: bool) {
    if let Some(btn) = get_element_by_id("site-toggle") {
        if let Some(html) = btn.dyn_ref::<web_sys::HtmlElement>() {
            let _ = html
                .style()
                .set_property("display", if show { "inline-block" } else { "none" });
        }
        // Symbol-only: ⛶ = enter the full-screen site surface; the way back
        // lives in the site's own nav bar ("Exit Site") while active.
        set_text(&btn, "\u{26f6}"); // ⛶ SQUARE FOUR CORNERS (full-screen)
        set_attr(&btn, "title", if active { "Exit site" } else { "View site" });
    }
}

/// Wire the always-on status-bar toggle (light DOM, outside the shadow
/// root) to push [`Action::ToggleSiteMode`](crate::shell::action::Action) into
/// the shared action sink (drained each frame). The closure is kept
/// alive in `closures` (owned by the app for the page lifetime) per the
/// two-heap discipline (D12) — never `forget()`.
pub fn wire_site_toggle(
    sink: crate::base::inbox::Inbox<crate::shell::action::Action>,
    repaint: crate::shell::windowing::window::RepaintFn,
    closures: &ClosureVec,
) {
    let Some(btn) = get_element_by_id("site-toggle") else {
        return;
    };
    listen(
        &btn,
        "click",
        move |_| {
            sink.push(crate::shell::action::Action::ToggleSiteMode);
            repaint();
        },
        closures,
    );
}


/// ⭐ **A wall-clock millisecond as the person's own local date and time.**
///
/// Formatted by the **platform**, in their locale and time zone —
/// `toLocaleString` rather than a hand-rolled `YYYY-MM-DD`, which would be one
/// more place this app decides what a date looks like for someone whose
/// convention it does not know.
///
/// ⛔ **It renders whatever it is given, including `0`.** A feed entry's
/// `created_at` is the author's own claim and `FEED-R8` is explicit that a
/// reader **MUST NOT** reject an entry for an implausible timestamp — so a
/// surface that special-cased the epoch into *"no date"* would be judging one,
/// which is the same refusal wearing a formatter's clothes. What a caller may
/// legitimately do is not call this at all when it has no timestamp to show.
///
/// The fallback is the raw number: a locale implementation that answers with an
/// empty string leaves the value on screen rather than a blank where a date was
/// promised.
/// ⭐ [`local_datetime`], short: the time alone today (*14:02*), and the day
/// with it otherwise (*28 Nov, 14:02*) — for a status line, where a full date
/// and seconds bury the sentence. The platform formats it, in the person's
/// locale and zone, by the same rule as [`local_datetime`].
pub fn local_when(stamp_ms: u64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(stamp_ms as f64));
    let today = js_sys::Date::new_0();
    let same_day = d.get_full_year() == today.get_full_year()
        && d.get_month() == today.get_month()
        && d.get_date() == today.get_date();
    let options = js_sys::Object::new();
    let set = |k: &str, v: &str| {
        let _ = js_sys::Reflect::set(&options, &k.into(), &v.into());
    };
    set("hour", "numeric"); // i18n-ignore — an Intl option, not copy
    set("minute", "2-digit"); // i18n-ignore — an Intl option, not copy
    if !same_day {
        set("month", "short"); // i18n-ignore — an Intl option, not copy
        set("day", "numeric"); // i18n-ignore — an Intl option, not copy
    }
    let s: String = d.to_locale_string("default", &options).into();
    if s.is_empty() {
        local_datetime(stamp_ms)
    } else {
        s
    }
}

pub fn local_datetime(stamp_ms: u64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(stamp_ms as f64));
    let s: String = d.to_locale_string("default", &js_sys::Object::new()).into();
    if s.is_empty() {
        stamp_ms.to_string()
    } else {
        s
    }
}
