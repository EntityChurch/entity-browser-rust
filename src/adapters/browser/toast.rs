//! **A toast** — an event that answers something the person just did (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES`
//! §6.2: *action refused* is a toast, not a banner). It appears at the bottom corner, says one sentence, and
//! goes: after [`SECONDS`] by a CSS animation whose end removes it, or at once by its dismiss. Both are inline
//! handlers, so there is no Rust closure and no timer to own (D12 / AP1). Idempotent per id.
//!
//! It is announced (`role="status"`), and it never takes the top bar.

/// How long a toast stays, in seconds — long enough to read a sentence about something just pressed.
pub const SECONDS: u32 = 12;

/// The host for toasts, in `index.html`.
pub const HOST_ID: &str = "toasts";

/// Show (or replace) the toast `id` saying `text`.
#[cfg(target_arch = "wasm32")]
pub fn show(id: &str, text: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(host) = doc.get_element_by_id(HOST_ID) else { return };
    if let Some(old) = doc.get_element_by_id(id) {
        old.remove();
    }
    let (Ok(toast), Ok(span), Ok(btn)) =
        (doc.create_element("div"), doc.create_element("span"), doc.create_element("button"))
    else {
        return;
    };
    toast.set_id(id);
    let _ = toast.set_attribute("class", "toast");
    let _ = toast.set_attribute("role", "status");
    let _ = toast.set_attribute("style", &format!("animation-duration:{SECONDS}s"));
    // The fade's end removes it; only the toast's own animation, not a child's.
    let _ = toast.set_attribute("onanimationend", "if (event.target === this) this.remove()");
    span.set_text_content(Some(text));
    let _ = btn.set_attribute("type", "button");
    btn.set_text_content(Some(&crate::i18n::t("btn.dismiss", &[])));
    let _ = btn.set_attribute("onclick", "this.parentNode && this.parentNode.remove()");
    let _ = toast.append_child(&span);
    let _ = toast.append_child(&btn);
    let _ = host.append_child(&toast);
}
