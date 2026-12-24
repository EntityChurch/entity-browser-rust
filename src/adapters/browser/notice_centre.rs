//! **The notification centre's entries** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §6). The centre is
//! a drop-down under the top bar's bell (`#notice-centre`, light DOM in `index.html`); this file puts a
//! standing fact into it. The operator, 12-17 (o): *the top bar holds the bell; info goes in the
//! notification panel, not as labels on the bar.*
//!
//! ⭐ **The centre is the whole list** (12-17 (o) remark): a fact on the top bar is listed here too
//! ([`show_blocking`]), so a person who reads only the centre — or, later, turns the banners off — misses nothing.
//!
//! A **standing fact** (`crate::base::notices::Placement::Standing`) is listed while it holds, **counted by
//! nothing and never dismissed** — the bell's count is for what needs the person (§6.5), and a fact that
//! blocks no work does not. First arrival stays quiet (§6.2): nothing opens on its own.
//!
//! An **event** ([`show_event`]) happened once — a newer build, a stalled page. It is listed above the
//! facts, **unseen** until the centre is next opened, and the bell counts the unseen ones (§6.5: both ask
//! the person to reload, so both need the person). It carries its own action and a dismiss (§6.1: an event
//! is acknowledged in the centre). ⚠ Seen and dismissed live in the page, not the tree: both events are
//! about THIS page (its build, its frame loop), so a second device has nothing to agree with (§6.7 is for
//! events about the person's data).
//!
//! The centre is a native `popover`: the bell is its `popovertarget`, so the browser opens it, closes it on
//! a click outside or Escape, and puts it above everything. Opening it clears *unseen* (its `ontoggle` in
//! `index.html`), and a button is an inline handler — no Rust closure to own (D12 / AP1). Idempotent per
//! id: a second call replaces the first in place.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

/// The list inside the centre, in `index.html`.
pub const LIST_ID: &str = "notice-centre-list";
/// The top bar's bell, in `index.html`.
pub const BELL_ID: &str = "notice-bell";

/// List (or replace) the standing fact `id`: `title` as its heading, `body` its sentence.
#[cfg(target_arch = "wasm32")]
pub fn show(id: &str, title: &str, body: &str) {
    add(id, id, title, body, Rank::Quiet);
}

/// ⭐ **A fact that also stands on the top bar is listed here too** (§6.4: a banner is an escalation of what the
/// centre holds, never instead of it). The operator, 12-17 (o), in a second tab: the banner said *already open in
/// another tab* and the centre said nothing — *"we still want the notification centre to show this stuff"*, and
/// a setting to turn the banners off needs the centre to hold all of it. `banner_id` is the banner's; the entry's
/// own id is derived ([`entry_id`]) so the two never collide. Listed after the pin, above every event.
#[cfg(target_arch = "wasm32")]
pub fn show_blocking(banner_id: &str, title: &str, body: &str) {
    add(&entry_id(banner_id), banner_id, title, body, Rank::Blocking);
}

/// The banner `banner_id` stopped holding: its entry goes with it.
#[cfg(target_arch = "wasm32")]
pub fn remove_blocking(banner_id: &str) {
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(&entry_id(banner_id))) {
        el.remove();
    }
}

/// The centre entry's id for the top banner `banner_id`.
#[cfg(target_arch = "wasm32")]
fn entry_id(banner_id: &str) -> String {
    format!("{banner_id}-in-centre")
}

/// Where a fact sits: the pin first, then what blocks work, then the events, then the quiet facts.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rank {
    Pinned,
    Blocking,
    Quiet,
}

/// A fact is **one line until opened** (12-17 (o) remark: *"you don't want to necessarily see them every time …
/// at least this long chunk of text"*): a native `<details>`, its title the summary, its sentence inside. Never
/// dismissed — folded. Every open of the centre starts folded (nothing is remembered: it is a reading aid).
#[cfg(target_arch = "wasm32")]
fn add(id: &str, notice: &str, title: &str, body: &str, rank: Rank) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(list) = doc.get_element_by_id(LIST_ID) else { return };
    if let Some(old) = doc.get_element_by_id(id) {
        old.remove();
    }
    let (Ok(entry), Ok(fold), Ok(head), Ok(text)) = (
        doc.create_element("li"),
        doc.create_element("details"),
        doc.create_element("summary"),
        doc.create_element("div"),
    ) else {
        return;
    };
    entry.set_id(id);
    let _ = entry.set_attribute("class", "notice-entry");
    let _ = entry.set_attribute("data-notice", notice);
    let _ = entry.set_attribute("data-class", "fact");
    match rank {
        Rank::Pinned => {
            let _ = entry.set_attribute("data-pinned", "");
        }
        Rank::Blocking => {
            let _ = entry.set_attribute("data-blocking", "");
        }
        Rank::Quiet => {}
    }
    let _ = head.set_attribute("class", "notice-entry-title");
    head.set_text_content(Some(title));
    let _ = text.set_attribute("class", "notice-entry-body");
    text.set_text_content(Some(body));
    let _ = fold.append_child(&head);
    let _ = fold.append_child(&text);
    let _ = entry.append_child(&fold);
    match rank {
        Rank::Pinned => {
            let _ = list.insert_before(&entry, list.first_child().as_ref());
        }
        Rank::Blocking => {
            let _ = list.insert_before(&entry, after_the_head(&list).as_ref());
        }
        Rank::Quiet => {
            let _ = list.append_child(&entry);
        }
    }
}

/// The node after the pin and the blocking facts — where a blocking fact or a new event goes.
#[cfg(target_arch = "wasm32")]
fn after_the_head(list: &web_sys::Element) -> Option<web_sys::Node> {
    let head = list.query_selector_all(":scope > [data-pinned], :scope > [data-blocking]").ok()?;
    match head.length() {
        0 => list.first_child(),
        n => head.item(n - 1)?.next_sibling(),
    }
}

/// List (or replace) the event `id`, unseen: `body` its sentence, `action` an optional `(label, inline JS)`
/// button before its dismiss. Above the facts, below the pinned entry, newest first; the bell recounts.
#[cfg(target_arch = "wasm32")]
pub fn show_event(id: &str, body: &str, action: Option<(&str, &str)>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(list) = doc.get_element_by_id(LIST_ID) else { return };
    if let Some(old) = doc.get_element_by_id(id) {
        old.remove();
    }
    let (Ok(entry), Ok(text), Ok(row)) =
        (doc.create_element("li"), doc.create_element("div"), doc.create_element("div"))
    else {
        return;
    };
    entry.set_id(id);
    let _ = entry.set_attribute("class", "notice-entry");
    let _ = entry.set_attribute("data-notice", id);
    let _ = entry.set_attribute("data-class", "event");
    let _ = entry.set_attribute("data-unseen", "");
    let _ = text.set_attribute("class", "notice-entry-text");
    text.set_text_content(Some(body));
    let _ = entry.append_child(&text);
    let _ = row.set_attribute("class", "notice-entry-actions");
    let clear = crate::i18n::t("btn.clear", &[]);
    let mut buttons: Vec<(&str, &str)> = action.into_iter().collect();
    // *Clear*: the entry goes, as every notification's does (12-19 (f)); the bell's count was cleared when the
    // centre opened. (Inline: no closure, AP1.)
    buttons.push((&clear, "this.closest('li').remove()"));
    for (label, js) in buttons {
        if let Ok(btn) = doc.create_element("button") {
            let _ = btn.set_attribute("type", "button");
            btn.set_text_content(Some(label));
            let _ = btn.set_attribute("onclick", js);
            let _ = row.append_child(&btn);
        }
    }
    let _ = entry.append_child(&row);
    // After the pin and the blocking facts, so the newest event is the first thing under them.
    insert_event(&list, &entry, js_sys::Date::now() as u64);
    cap_events();
    recount();
}

/// ⭐ Put the event `entry` among the events, **newest first** by `at_ms` (`data-at`): the page's own events and the
/// records the app draws (`shell::dom::notice_bell`) are one list in the drop-down (toolset model §6b item 2).
#[cfg(target_arch = "wasm32")]
pub fn insert_event(list: &web_sys::Element, entry: &web_sys::Element, at_ms: u64) {
    let _ = entry.set_attribute("data-at", &at_ms.to_string());
    let older = list.query_selector_all(":scope > [data-class=\"event\"]").ok().and_then(|all| {
        (0..all.length()).filter_map(|i| all.item(i)).find(|n| {
            n.dyn_ref::<web_sys::Element>()
                .and_then(|e| e.get_attribute("data-at"))
                .and_then(|a| a.parse::<u64>().ok())
                .is_some_and(|a| a < at_ms)
        })
    });
    let before = older.or_else(|| after_the_head(list));
    let _ = list.insert_before(entry, before.as_ref());
}

/// ⭐ **The drop-down shows the newest three events** (toolset model §6b item 2, *"the most recent three"*): the
/// rest are marked `data-overflow` and kept out of sight — still in the list, so the bell still counts them, and all
/// of them are in the Notifications window.
#[cfg(target_arch = "wasm32")]
pub fn cap_events() {
    let Some(list) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(LIST_ID)) else {
        return;
    };
    let Ok(all) = list.query_selector_all(":scope > [data-class=\"event\"]") else { return };
    for i in 0..all.length() {
        let Some(e) = all.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
        let over = i as usize >= crate::base::notice_record::DROP_DOWN_EVENTS;
        if over != e.has_attribute("data-overflow") {
            let _ = if over { e.set_attribute("data-overflow", "") } else { e.remove_attribute("data-overflow") };
        }
    }
}

/// *Clear all*: every event goes from the drop-down — the page's own and the drawn records (whose tree records the
/// app deletes in the same act). Facts stay: they hold while true and are never cleared.
#[cfg(target_arch = "wasm32")]
pub fn clear_events() {
    let Some(list) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(LIST_ID)) else {
        return;
    };
    if let Ok(all) = list.query_selector_all(":scope > [data-class=\"event\"]") {
        for i in 0..all.length() {
            if let Some(e) = all.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                e.remove();
            }
        }
    }
    recount();
}

/// The bell's count: the unseen events. `data-count` on `#notice-bell` (drawn by CSS), absent at zero.
#[cfg(target_arch = "wasm32")]
pub fn recount() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(bell) = doc.get_element_by_id(BELL_ID) else { return };
    let n = doc
        .get_element_by_id(LIST_ID)
        .and_then(|l| l.query_selector_all(":scope > [data-unseen]").ok())
        .map_or(0, |all| all.length());
    if n == 0 {
        let _ = bell.remove_attribute("data-count");
    } else {
        let _ = bell.set_attribute("data-count", &n.to_string());
    }
}

/// The pinned *experimental research software* entry (§6.3, ruled 12-17 (i)): always present, first.
#[cfg(target_arch = "wasm32")]
pub fn show_research() {
    add(
        "research-fact",
        "research-fact",
        &crate::i18n::t("notice.research_label", &[]),
        &crate::i18n::t("notice.research", &[]),
        Rank::Pinned,
    );
}
