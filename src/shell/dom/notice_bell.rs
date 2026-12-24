//! ⭐ **The drop-down under the bell: its switch, its records, its way to the window** (toolset model §6b items 1–3).
//!
//! The drop-down itself is light DOM in `index.html` (`#notice-centre`, a native popover the bell opens), and the
//! page's own facts and events are put in it by `adapters::browser::notice_centre`. This file adds what the app
//! owns: the **records** (`base::notice_record`, raised by `shell::app::notices`) drawn among the events, newest
//! first, the newest three shown; the **switch** over the bell's mode; **All notifications**, which opens the
//! window; and **one** delegated click listener plus one `toggle` listener for all of it, held app-lifetime in the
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
                Some("all") => Some(Action::OpenWindow { type_name: crate::shell::views::notifications::TYPE_NAME }),
                Some("open") => address().map(|(kind, key)| Action::NoticeOpen { kind, key }),
                Some("dismiss") => address().map(|(kind, key)| Action::NoticeDismiss { kind, key }),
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

/// ⭐ **Draw the records** among the drop-down's events: every one not dismissed, newest first, unseen ones marked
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
    util::append(&row, &act_button("dismiss", &crate::i18n::t("btn.dismiss", &[]), false));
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
