//! `keyboard_viewport` — **on a phone, the text box being typed in stays in view
//! when the on-screen keyboard opens.**
//!
//! The shell is a full-height page that never scrolls (`html, body { overflow:
//! hidden }`), and its windows fill it. When the keyboard opens, nothing in that
//! layout changes size by default — Android shrinks only the *visual* viewport,
//! and iOS ignores the viewport tag's `interactive-widget` entirely — so the
//! browser's own *scroll the focused field into view* finds nothing to scroll,
//! and an app in its frame is never told it has less room (operator, 12-03 (j)).
//!
//! Three parts:
//! - `index.html`'s viewport tag asks for `interactive-widget=resizes-content`
//!   (Android: the page itself shrinks).
//! - This module follows `window.visualViewport` and, **only while the keyboard
//!   is up**, writes its height to the root as `--vvh`, which sizes `html, body`
//!   — the same shrink on iOS.
//! - While the keyboard is up the root and the shadow host carry `kb-open`: the
//!   focused field (or an app's window) is scrolled into view, an app's stage is
//!   clamped to the visible height (so its frame resizes and the app gets its
//!   `viewport` message), and the player does not file that height as the app's
//!   fit (`games.rs`, `refit`).
//!
//! *The keyboard is up* is inferred: a touch screen (`pointer: coarse` — a
//! desktop window made shorter is not a keyboard), something that raises one has
//! focus, the page is visible, and the visible height fell more than [`KEYBOARD_MIN_PX`]
//! below the tallest seen at this width.
//!
//! ⛔ **`--vvh` sizes the WHOLE PAGE, so a stale one is a page cut in half
//! (`B-276`).** On Firefox Android a phone back from idle left `--vvh` at a
//! keyboard-sized height with no `resize` to correct it: the bottom ~55% blank
//! and dead, and — once the chrome had been scrolled — no status bar or menu
//! either. So the state is **re-derived, never kept**: re-read on every signal
//! that could have changed it (resize, focus, visibility, `pageshow`, two late
//! re-reads after a return), dropped while hidden, and `--vvh` removed the
//! moment the keyboard is not inferred open. And the chrome is never left
//! scrolled ([`unstrand`]).

use std::cell::{Cell, RefCell};

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// A visible height this much below the tallest seen is the keyboard, not a
/// browser toolbar sliding away (those are ~50–80 px).
const KEYBOARD_MIN_PX: f64 = 120.0;

/// After a return from the background, re-read this long after: a phone's
/// viewport settles in steps after an unlock, and the last step may come with
/// no `resize` at all (`B-276`).
const RETURN_REREAD_MS: [i32; 2] = [400, 1500];

thread_local! {
    /// Held so the listeners live for the session (D12).
    static HELD: RefCell<Vec<Closure<dyn FnMut()>>> = const { RefCell::new(Vec::new()) };
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// The tallest visible height at the current width — reset by a rotation,
    /// and dropped while the page is hidden so a return measures afresh.
    static TALLEST: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
}

/// Whether the on-screen keyboard is up, as last inferred.
pub fn keyboard_open() -> bool {
    OPEN.with(|c| c.get())
}

fn num(target: &JsValue, key: &str) -> Option<f64> {
    js_sys::Reflect::get(target, &JsValue::from_str(key)).ok().and_then(|v| v.as_f64())
}

fn visual_viewport(win: &web_sys::Window) -> Option<JsValue> {
    let vv = js_sys::Reflect::get(win, &JsValue::from_str("visualViewport")).ok()?;
    (!vv.is_undefined() && !vv.is_null()).then_some(vv)
}

fn document_hidden(doc: &web_sys::Document) -> bool {
    js_sys::Reflect::get(doc, &JsValue::from_str("hidden")).ok().and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Install once at boot. A browser with no `visualViewport` keeps the old
/// behavior and nothing else changes.
pub fn install() {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let Some(vv) = visual_viewport(&win) else { return };
    let Ok(vv) = vv.dyn_into::<web_sys::EventTarget>() else { return };

    let listen = |target: &web_sys::EventTarget, event: &str, capture: bool, f: fn()| {
        let cb = Closure::wrap(Box::new(f) as Box<dyn FnMut()>);
        let ok = target
            .add_event_listener_with_callback_and_bool(event, cb.as_ref().unchecked_ref(), capture)
            .is_ok();
        if ok {
            HELD.with(|h| h.borrow_mut().push(cb));
        }
    };
    listen(&vv, "resize", false, update);
    listen(&win, "resize", false, update);
    listen(&doc, "focusin", false, update);
    // After `focusout` the next field's `focusin` has not run yet: settle first,
    // so moving between two fields is not a close and a reopen.
    listen(&doc, "focusout", false, || after_ms(0, update));
    listen(&doc, "visibilitychange", false, on_return);
    listen(&win, "pageshow", false, on_return);
    listen(&win, "focus", false, on_return);
    // `scroll` does not bubble: capture, to hear the root and the light-DOM chrome.
    listen(&doc, "scroll", true, || {
        if !keyboard_open() {
            unstrand();
        }
    });
}

fn after_ms(ms: i32, f: fn()) {
    let Some(win) = web_sys::window() else { return };
    let cb = Closure::once_into_js(f);
    let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
}

/// Hidden: nothing is being typed and the next reading is a new start. Shown
/// again: read now, and again once the phone has settled.
fn on_return() {
    let hidden = web_sys::window().and_then(|w| w.document()).is_some_and(|d| document_hidden(&d));
    if hidden {
        TALLEST.with(|c| c.set((0.0, 0.0)));
    }
    update();
    if !hidden {
        for ms in RETURN_REREAD_MS {
            after_ms(ms, update);
        }
    }
}

/// The element that really has focus — through the shadow root the windows
/// render in (`document.activeElement` is only its host, `#dom-layer`).
fn focused(doc: &web_sys::Document) -> Option<web_sys::Element> {
    let mut el = doc.active_element()?;
    while let Some(inner) = el.shadow_root().and_then(|r| r.active_element()) {
        el = inner;
    }
    Some(el)
}

/// Would focusing this raise an on-screen keyboard? An app's frame counts: the
/// shell cannot see what has focus inside it.
fn raises_keyboard(el: &web_sys::Element) -> bool {
    let tag = el.tag_name().to_ascii_lowercase();
    match tag.as_str() {
        "textarea" | "iframe" => true,
        "input" => {
            let ty = el.get_attribute("type").unwrap_or_default().to_ascii_lowercase();
            !matches!(
                ty.as_str(),
                "button" | "checkbox" | "color" | "file" | "hidden" | "image" | "radio" | "range" | "reset" | "submit"
            )
        }
        _ => el.dyn_ref::<web_sys::HtmlElement>().is_some_and(|e| e.is_content_editable()),
    }
}

fn update() {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let Some(root) = doc.document_element() else { return };
    let Some(vv) = visual_viewport(&win) else { return };
    let (Some(h), Some(w)) = (num(&vv, "height"), num(&vv, "width")) else { return };
    // A pinch zoom shrinks the visual viewport too; in unzoomed px it does not.
    let scale = num(&vv, "scale").filter(|s| *s > 0.0).unwrap_or(1.0);
    let (h, w) = (h * scale, w * scale);
    let hidden = document_hidden(&doc);
    let tallest = if hidden {
        0.0
    } else {
        TALLEST.with(|c| {
            let (width, tallest) = c.get();
            let t = if (width - w).abs() > 1.0 { h } else { tallest.max(h) };
            c.set((w, t));
            t
        })
    };
    let target = focused(&doc).filter(raises_keyboard);
    let touch = win.match_media("(pointer: coarse)").ok().flatten().is_some_and(|m| m.matches());
    let open = touch && !hidden && target.is_some() && tallest - h > KEYBOARD_MIN_PX;
    let was = OPEN.with(|c| c.replace(open));

    if let Some(el) = root.dyn_ref::<web_sys::HtmlElement>() {
        let style = el.style();
        if open {
            let _ = style.set_property("--vvh", &format!("{h}px"));
        } else {
            let _ = style.remove_property("--vvh");
        }
    }
    let _ = root.class_list().toggle_with_force("kb-open", open);
    // Shadow-tree rules see the host, never `:root` — `:host(.kb-open)`.
    if let Some(host) = doc.get_element_by_id("dom-layer") {
        let _ = host.class_list().toggle_with_force("kb-open", open);
    }
    match target {
        Some(el) if open => reveal_focus(&el, !was, h),
        _ => unstrand(),
    }
}

/// Put what is being typed into back in view: the field itself in a shell
/// window, or — when focus is inside an app's frame, which the shell cannot see
/// into — that window's top, so the clamped stage sits in the visible area.
///
/// A field already wholly inside the `visible` height stays where it is: a
/// rebuild re-focuses it (`B-237`), and that `focusin` must not move the page.
fn reveal_focus(active: &web_sys::Element, just_opened: bool, visible: f64) {
    let opts = web_sys::ScrollIntoViewOptions::new();
    opts.set_behavior(web_sys::ScrollBehavior::Instant);
    opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
    if active.tag_name().eq_ignore_ascii_case("iframe") {
        if !just_opened {
            return; // the window is already placed; the app scrolls its own field
        }
        if let Ok(Some(section)) = active.closest("section.window") {
            opts.set_block(web_sys::ScrollLogicalPosition::Start);
            section.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    } else {
        let r = active.get_bounding_client_rect();
        if r.top() >= 0.0 && r.bottom() <= visible {
            return;
        }
        opts.set_block(web_sys::ScrollLogicalPosition::Center);
        active.scroll_into_view_with_scroll_into_view_options(&opts);
    }
    // `scrollIntoView` scrolls EVERY ancestor, the clipped chrome included.
    unstrand_chrome();
}

/// The page's own boxes never scroll — only `.window-area` and what is inside a
/// window do. A scroll offset on one of them is the status bar or the menu
/// pushed out of reach with no way back (`B-276`), so put it back. The CSS
/// makes most of them `overflow: clip` (not scrollable at all); this is for
/// the document itself and for an engine without `clip`.
fn unstrand() {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let zoomed = visual_viewport(&win)
        .and_then(|vv| num(&vv, "scale"))
        .is_some_and(|s| (s - 1.0).abs() > 0.01);
    if !zoomed {
        if let Some(se) = doc.scrolling_element() {
            if se.scroll_top() != 0 || se.scroll_left() != 0 {
                win.scroll_to_with_x_and_y(0.0, 0.0);
            }
        }
    }
    unstrand_chrome();
}

fn unstrand_chrome() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let reset = |el: &web_sys::Element| {
        if el.scroll_top() != 0 {
            el.set_scroll_top(0);
        }
        if el.scroll_left() != 0 {
            el.set_scroll_left(0);
        }
    };
    if let Some(body) = doc.body() {
        reset(&body);
    }
    for id in ["app-layout", "app-container", "dom-layer"] {
        if let Some(el) = doc.get_element_by_id(id) {
            reset(&el);
        }
    }
    let wm = doc
        .get_element_by_id("dom-layer")
        .and_then(|h| h.shadow_root())
        .and_then(|r| r.query_selector(".window-manager").ok().flatten());
    if let Some(wm) = wm {
        reset(&wm);
    }
}
