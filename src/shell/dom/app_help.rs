//! **How apps work — the Apps window's explainer** (`B-257` U7).
//!
//! The operator, 12-02 (c): *"maybe put a little info panel in the apps too to just explain it all … the registry
//! and publishing … but also just the local offline stuff … if I'm offline … which apps are going to be there …
//! unknown network calls for your apps would possibly be concerning if you didn't know they were going to happen."*
//!
//! ⚠ **Every sentence is a claim the code keeps**, so each one names the part it rests on, in the key's comment in
//! `base::i18n`: *Installed* is Amendment 4's *adopted and held* (`domain::apps::install`); *none* on the Network
//! row is the frame's policy (`domain::apps::app_reach`); saves outlive an app (R8). A sentence that promised more
//! than that would be the surface lying, which is the one thing an explainer must not do.
//!
//! A view, like Saves and *Where these come from*: it replaces the window body, and a reload keeps it.

use web_sys::Element;

use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::views::games::HELP_PANEL_EVENT;

/// The sections, in order: what a person needs first comes first.
const SECTIONS: &[(&str, &str)] = &[
    ("apps.help.whence_title", "apps.help.whence"),
    ("apps.help.offline_title", "apps.help.offline"),
    ("apps.help.network_title", "apps.help.network"),
    ("apps.help.saves_title", "apps.help.saves"),
    ("apps.help.publishing_title", "apps.help.publishing"),
];

/// Render the explainer into `container`. `back_label` heads the way back.
pub fn render(container: &Element, ctx: &DomCtx, back_label: &str) {
    util::clear_children(container);
    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::PANEL_SURFACE);
    util::set_attr(&wrap, "data-view", "help");

    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::ROW_START);
    util::append(
        &head,
        &components::button_value(ctx, &format!("\u{2190} {back_label}"), ButtonKind::Small, HELP_PANEL_EVENT, ""),
    );
    util::append(&wrap, &head);

    let title = util::create_element("div");
    util::set_attr(&title, "style", theme::PANEL_TITLE);
    util::set_text(&title, &crate::i18n::t("apps.help.title", &[]));
    util::append(&wrap, &title);

    for (head_key, body_key) in SECTIONS {
        let card = components::card(&crate::i18n::t(head_key, &[]));
        let p = util::create_element("p");
        util::set_attr(&p, "style", theme::DETAIL_BLURB);
        util::set_text(&p, &crate::i18n::t(body_key, &[]));
        util::append(&card, &p);
        util::append(&wrap, &card);
    }
    util::append(container, &wrap);
}
