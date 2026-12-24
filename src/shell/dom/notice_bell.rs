//! ⭐ **The drop-down under the bell: its switch, its records, its way to the window** (toolset model §6b items 1–3).
//!
//! The drop-down itself is light DOM in `index.html` (`#notice-centre`, a native popover the bell opens), and the
//! page's own facts and events are put in it by `adapters::browser::notice_centre`. This file adds what the app
//! owns: the **records** (`base::notice_record`, raised by `shell::app::notices`) drawn among the events, newest
//! first, the newest three shown; the **switch** over the bell's mode and the one over **pop-ups**; **Clear all**;
//! **All notifications**, which opens the window; the **pop-up** itself ([`pop_up`]); and **one** delegated click listener plus one `toggle` listener for all of it, held app-lifetime in the
//! caller's `ClosureVec` (no per-entry closure to own, AP1). Buttons carry `data-act`; the listener turns a press
//! into an [`Action`], so the writes are the app's (`process_actions`), never this file's.

use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::adapters::browser::notice_centre;
use crate::base::ids::RepaintFn;
use crate::base::inbox::Inbox;
use crate::base::notice_record::{BellMode, NoticeRecord};
use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::util;
use crate::shell::windowing::window::ClosureVec;

const CENTRE: &str = "notice-centre";
const MODES: &str = "notice-bell-modes";
const POPUPS: &str = "notice-popups";
const CLEAR_ALL: &str = "notice-centre-clear";
const ALL: &str = "notice-centre-all";
/// Inline, so the drop-down closes in the same press that opens a place (no Rust closure for it).
const CLOSE: &str = "document.getElementById('notice-centre').hidePopover()"; // i18n-ignore — inline JS

/// Label the switch and *All notifications*, and attach the two listeners. Once, at boot.
pub fn wire(inbox: Inbox<Action>, repaint: RepaintFn, closures: &ClosureVec) {
    let Some(centre) = util::get_element_by_id(CENTRE) else { return };
    if let Some(modes) = util::get_element_by_id(MODES) {
        util::clear_children(&modes);
        util::set_attr(&modes, "aria-label", &crate::i18n::t("settings.notice_bell", &[]));
        for mode in BellMode::ALL {
            // `Plain`: no chrome of its own — `index.html`'s `#notice-bell-modes button` styles it in the light DOM.
            let b = components::button_el(&crate::i18n::t(mode.label_key(), &[]), ButtonKind::Plain);
            util::set_attr(&b, "data-act", "mode");
            util::set_attr(&b, "data-mode", mode.key());
            util::set_attr(&b, "aria-pressed", if mode == BellMode::default() { "true" } else { "false" });
            util::set_attr(&b, "title", &crate::i18n::t(&format!("{}.hint", mode.label_key()), &[]));
            util::append(&modes, &b);
        }
    }
    if let Some(popups) = util::get_element_by_id(POPUPS) {
        util::clear_children(&popups);
        let label = util::create_element("span");
        util::set_text(&label, &crate::i18n::t("notice.popups", &[]));
        util::append(&popups, &label);
        util::set_attr(&popups, "aria-label", &crate::i18n::t("notice.popups", &[]));
        util::set_attr(&popups, "title", &crate::i18n::t("notice.popups.hint", &[]));
        for (on, key) in [(false, "notice.popups.off"), (true, "notice.popups.on")] {
            let b = components::button_el(&crate::i18n::t(key, &[]), ButtonKind::Plain);
            util::set_attr(&b, "data-act", "popups");
            util::set_attr(&b, "data-on", if on { "true" } else { "false" });
            util::set_attr(&b, "aria-pressed", if on { "false" } else { "true" });
            util::append(&popups, &b);
        }
    }
    if let Some(clear) = util::get_element_by_id(CLEAR_ALL) {
        util::set_attr(&clear, "data-act", "clear-all");
        util::set_text(&clear, &crate::i18n::t("notice.clear_all", &[]));
    }
    if let Some(all) = util::get_element_by_id(ALL) {
        util::set_attr(&all, "data-act", "all");
        util::set_text(&all, &crate::i18n::t("notice.all", &[]));
    }
    let (sink, rp) = (inbox.clone(), repaint.clone());
    util::listen(
        &centre,
        "click",
        move |e| {
            let Some(button) = e
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .and_then(|el| el.closest("[data-act]").ok().flatten())
            else {
                return;
            };
            let entry = button.closest("li").ok().flatten();
            let address = || {
                let e = entry.as_ref()?;
                Some((e.get_attribute("data-kind")?, e.get_attribute("data-key")?))
            };
            let action = match button.get_attribute("data-act").as_deref() {
                Some("mode") => button.get_attribute("data-mode").map(Action::SetNoticeBell),
                Some("popups") => Some(Action::SetNoticePopups(button.get_attribute("data-on").as_deref() == Some("true"))),
                Some("clear-all") => Some(Action::NoticesClearAll),
                Some("all") => Some(Action::OpenWindow { type_name: crate::shell::views::notifications::TYPE_NAME }),
                Some("open") => address().map(|(kind, key)| Action::NoticeOpen { kind, key }),
                Some("clear") => address().map(|(kind, key)| Action::NoticeClear { kind, key }),
                _ => None,
            };
            if let Some(a) = action {
                sink.push(a);
                rp();
            }
        },
        closures,
    );
    // Opening the drop-down is *seen* (§6b item 2), in the tree; `index.html`'s own `ontoggle` clears the marks on
    // the page in the same instant.
    let target = centre.clone();
    util::listen(
        &centre,
        "toggle",
        move |_| {
            if target.matches(":popover-open").unwrap_or(false) {
                inbox.push(Action::NoticesAllSeen);
                repaint();
            }
        },
        closures,
    );
}

/// Show which of the switch's three is on (from `top_bar_prefs::set_bell`).
pub fn press(mode: BellMode) {
    let Some(modes) = util::get_element_by_id(MODES) else { return };
    let Ok(all) = modes.query_selector_all("button[data-mode]") else { return };
    for i in 0..all.length() {
        let Some(b) = all.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let on = b.get_attribute("data-mode").as_deref() == Some(mode.key());
        util::set_attr(&b, "aria-pressed", if on { "true" } else { "false" });
    }
}

/// Show which of *pop-ups off / on* is chosen (from `top_bar_prefs::set_popups`).
pub fn press_popups(on: bool) {
    let Some(popups) = util::get_element_by_id(POPUPS) else { return };
    let Ok(all) = popups.query_selector_all("button[data-on]") else { return };
    for i in 0..all.length() {
        let Some(b) = all.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let this = b.get_attribute("data-on").as_deref() == Some("true");
        util::set_attr(&b, "aria-pressed", if this == on { "true" } else { "false" });
    }
}

/// ⭐ **The window the person is looking at** (operator 12-19 (f): a message to a Chat window that is open but
/// behind another one never reached the bell). The page must be visible and have focus, and the window is the one
/// holding focus — a window's section is focusable (`tabindex=-1`), so a click anywhere in it puts focus there.
/// `None` when the tab is hidden, the browser is in the background, or focus is on no window: then nothing is
/// *on screen*, and every notification reaches the bell.
pub fn looking_at() -> Option<crate::base::ids::WindowId> {
    let doc = web_sys::window()?.document()?;
    if doc.hidden() || !doc.has_focus().unwrap_or(false) {
        return None;
    }
    let root = doc.get_element_by_id("dom-layer")?.shadow_root()?;
    let first: web_sys::Node = root.first_child()?;
    let active = util::active_in(&first)?;
    let section = active.closest("section.window").ok()??;
    section.get_attribute("data-instance")?.parse().ok()
}

/// ⭐ **A pop-up** (operator 12-19 (f): *"make it a setting"*) — a counted notification, shown in the corner for a
/// few seconds when *Pop-ups* is on. The toast's own host and lifetime (`adapters::browser::toast`); a click on it
/// opens the drop-down under the bell, where the notification already is (inline: no closure, AP1).
pub fn pop_up(r: &NoticeRecord) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let id = format!("notice-popup-{}-{}", r.kind, r.key); // i18n-ignore — DOM id
    crate::adapters::browser::toast::show(&id, "");
    let Some(toast) = doc.get_element_by_id(&id) else { return };
    util::set_attr(&toast, "data-popup", "");
    let Ok(Some(span)) = toast.query_selector("span") else { return };
    util::clear_children(&span);
    let title = util::create_element("strong");
    let head = if r.count > 1 { format!("{} ({})", r.title, r.count) } else { r.title.clone() };
    util::set_text(&title, &head);
    util::append(&span, &title);
    let body = util::create_element("span");
    util::set_text(&body, &r.body);
    util::append(&span, &body);
    util::set_attr(
        &span,
        "onclick",
        "document.getElementById('notice-centre').showPopover(); this.parentNode && this.parentNode.remove()",
    );
    if let Ok(Some(btn)) = toast.query_selector("button") {
        util::set_text(&btn, &crate::i18n::t("btn.close", &[]));
    }
}

/// ⭐ **Draw the records** among the drop-down's events: every one not cleared, newest first, unseen ones marked
/// (and counted by the bell), the newest three shown. Replaces what it drew last time; the page's own events stay.
pub fn draw(records: &[NoticeRecord]) {
    let Some(list) = util::get_element_by_id(notice_centre::LIST_ID) else { return };
    if let Ok(old) = list.query_selector_all(":scope > [data-record]") {
        for i in 0..old.length() {
            if let Some(e) = old.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                e.remove();
            }
        }
    }
    for r in records.iter().filter(|r| !r.dismissed) {
        let entry = entry(r);
        notice_centre::insert_event(&list, &entry, r.at_ms);
    }
    notice_centre::cap_events();
    notice_centre::recount();
}

fn entry(r: &NoticeRecord) -> Element {
    let li = util::create_element_with_class("li", "notice-entry");
    util::set_attr(&li, "data-class", "event");
    util::set_attr(&li, "data-record", "");
    util::set_attr(&li, "data-notice", &format!("{}-record", r.kind)); // i18n-ignore — DOM hook
    util::set_attr(&li, "data-kind", &r.kind);
    util::set_attr(&li, "data-key", &r.key);
    if r.is_new() {
        util::set_attr(&li, "data-unseen", "");
    }
    let title = util::create_element_with_class("div", "notice-entry-title");
    util::set_text(&title, &r.title);
    if r.count > 1 {
        let n = util::create_element_with_class("span", "notice-count");
        util::set_text(&n, &r.count.to_string());
        util::append(&title, &n);
    }
    util::append(&li, &title);
    let text = util::create_element_with_class("div", "notice-entry-text");
    util::set_text(&text, &r.body);
    util::append(&li, &text);
    let when = util::create_element_with_class("div", "notice-entry-when");
    util::set_text(&when, &util::local_when(r.at_ms));
    util::append(&li, &when);
    let row = util::create_element_with_class("div", "notice-entry-actions");
    if r.opens != crate::base::notice_record::Opens::Nothing {
        util::append(&row, &act_button("open", &crate::i18n::t("notice.open", &[]), true));
    }
    util::append(&row, &act_button("clear", &crate::i18n::t("btn.clear", &[]), false));
    util::append(&li, &row);
    li
}

/// An entry's button: the unwired atom (`components::button_el`, `Plain` — `index.html`'s `.notice-entry-actions
/// button` styles it in the light DOM), acted on by the delegated listener above; the drop-down has no window's
/// `DomCtx` to wire one with.
fn act_button(act: &str, label: &str, closes: bool) -> Element {
    let b = components::button_el(label, ButtonKind::Plain);
    util::set_attr(&b, "data-act", act);
    if closes {
        util::set_attr(&b, "onclick", CLOSE);
    }
    b
}
