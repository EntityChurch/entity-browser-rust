//! **A live fact at the top of the layout, whatever window is open** — the one
//! banner body the desktop's app-wide watchers share: B gone silent
//! (`backend_silence`, `B-223`). (A device waiting moved to the notification
//! centre, 12-21: `notice_centre::show_needing`.)
//!
//! Present while the fact holds, **gone when it does not**, and replaced in
//! place by id — and **listed in the notification centre for exactly as long**
//! (toolset model §6.4: the banner escalates what the centre holds). ⛔ Not `storage_durability::inject_banner_with_id`: that one is
//! idempotent in the add direction only — a boot-time fact that cannot stop
//! holding, or an event with a *dismiss* (`base::notices::dismissible`). A live
//! fact that comes and goes needs removing when it stops, which is this file.
//!
//! ⚠ **No dismiss, and a way to ACT instead**: the button is what the fact asks
//! of a person. Its closure is returned, OWNED by the caller — the banner lives
//! outside the shadow root, so there is no `DomCtx.closures` to put it in, and
//! `Closure::forget()` leaks permanently (D12 / AP1). Replacing the banner drops
//! the previous one with it.

/// What one banner says and does.
#[cfg(target_arch = "wasm32")]
pub struct TopBanner<'a> {
    /// The element id — one banner per id, replaced in place.
    pub id: &'a str,
    /// `data-field` on the banner, for the e2e suite.
    pub field: &'a str,
    /// Extra `data-*` attributes a gate reads (`("data-pending", "2")`).
    pub data: &'a [(&'a str, String)],
    /// Its one-line title in the notification centre, which lists it too (`notice_centre::show_blocking`).
    pub title: &'a str,
    pub text: &'a str,
    pub button_label: &'a str,
    /// `data-field` on the button.
    pub button_field: &'a str,
}

/// Remove the banner `id`, if it is up.
#[cfg(target_arch = "wasm32")]
pub fn remove(id: &str) {
    if let Some(existing) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(id)) {
        existing.remove();
    }
    crate::adapters::browser::notice_centre::remove_blocking(id);
}

/// Draw `banner`, replacing any banner with its id, at the top of the layout.
/// The button's closure is returned for the caller to hold.
#[cfg(target_arch = "wasm32")]
pub fn show(banner: &TopBanner<'_>, on_click: std::rc::Rc<dyn Fn()>) -> Option<wasm_bindgen::closure::Closure<dyn FnMut()>> {
    remove(banner.id);
    crate::adapters::browser::notice_centre::show_blocking(banner.id, banner.title, banner.text);
    let doc = web_sys::window().and_then(|w| w.document())?;
    let el = doc.create_element("div").ok()?;
    el.set_id(banner.id);
    // A bar across the top: Settings → Appearance can hide every one (`shell::dom::top_bar_prefs`); the centre
    // still lists it.
    let _ = el.set_attribute("data-top-bar", "");
    let _ = el.set_attribute("data-field", banner.field);
    for (k, v) in banner.data {
        let _ = el.set_attribute(k, v);
    }
    let _ = el.set_attribute(
        "style",
        "display:flex;align-items:center;gap:12px;padding:8px 14px;\
         background:var(--surface-header, #1e1e3e);\
         background:color-mix(in srgb, var(--status-warn, #d8b24a) 18%, var(--surface-header, #1e1e3e));\
         color:var(--text, #eee);border-bottom:1px solid var(--status-warn, #d8b24a);\
         font:13px/1.4 system-ui,-apple-system,sans-serif;",
    );
    if let Ok(text) = doc.create_element("span") {
        text.set_text_content(Some(banner.text));
        let _ = text.set_attribute("style", "flex:1;");
        let _ = el.append_child(&text);
    }
    let mut held = None;
    if let Ok(btn) = doc.create_element("button") {
        btn.set_text_content(Some(banner.button_label));
        let _ = btn.set_attribute("data-field", banner.button_field);
        let _ = btn.set_attribute(
            "style",
            "padding:3px 10px;cursor:pointer;background:transparent;color:inherit;\
             border:1px solid currentColor;border-radius:4px;font-size:12px;",
        );
        let closure = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || on_click());
        use wasm_bindgen::JsCast;
        let _ = btn.add_event_listener_with_callback("click", closure.as_ref().unchecked_ref());
        held = Some(closure);
        let _ = el.append_child(&btn);
    }
    if let Some(layout) = doc.get_element_by_id("app-layout") {
        let _ = layout.insert_before(&el, layout.first_child().as_ref());
    } else if let Some(body) = doc.body() {
        let _ = body.insert_before(&el, body.first_child().as_ref());
    }
    held
}
