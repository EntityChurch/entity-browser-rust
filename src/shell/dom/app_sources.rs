//! **Where your apps come from — the Apps window's fifth view** (`B-77`(3)).
//!
//! The operator asked for it by pointing at the surface that already has it:
//!
//! > *"Just like the site editor, or the site browser has site creator — add
//! > your own sites, my sites, where do these come from? It's the same thing
//! > with the apps."*
//!
//! The site rail answers it with a **My / All / External** filter and a
//! provenance subline per row (`crate::shell::dom::site_directory`). Apps had nothing:
//! *what do I have and how did it get here* was recomputed from the origins
//! registry on every render, so nothing could say **why** a publisher's apps
//! were in somebody's launcher — which is `DESIGN-2026-11-05-b` §2's stage 4,
//! missing.
//!
//! ## ⚠ What this is NOT, and the wording is load-bearing
//!
//! It is **not** a holdings record (§2.5's adoption, `B-81`), and it must not
//! read like one. Every number here is *what this profile HOLDS from that
//! publisher right now*, counted off the launcher read — not what they publish
//! (we cannot know without asking), and not what anybody **took** (§2.5's
//! adoption, still unbuilt).
//!
//! ⭐ **Add and Remove are about the PUBLISHER, not an app** (`B-133`, §2.6's
//! *sources*): an address the person looked up can be added to their list, and
//! one they added can be taken out — `crate::domain::apps::added`'s record, the one
//! thing these two presses write. A publisher the site carries has neither:
//! the deployer decided that, and it is not the person's to undo here.
//!
//! ## The one verb it does carry
//!
//! **Browse** — because browsing writes nothing. It is the same aim the
//! Registry Browser hands over (`views::games::aim`), reachable a second way
//! for the obvious reason: a person who has already got a publisher's address
//! should not have to go back and resolve the name again to look at their apps.

use web_sys::Element;

use crate::domain::apps::sources::SourceRow;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::views::games::{SOURCES_PANEL_EVENT, SUBJECT_EVENT};

/// What the window resolved for this view.
pub struct SourcesView<'a> {
    /// Every publisher this profile has something to say about, already ordered
    /// (`crate::domain::apps::sources::source_rows`): this profile, then the estate,
    /// then the addresses the person went and got.
    pub rows: &'a [SourceRow],
    /// This profile's own peer id — the row that gets the *This profile*
    /// heading rather than a host name.
    pub me: &'a str,
    /// Heads the way back — the launcher's own title.
    pub back_label: &'a str,
}

/// Render the panel into `container`.
pub fn render(container: &Element, ctx: &DomCtx, view: &SourcesView) {
    util::clear_children(container);

    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::PANEL_SURFACE);

    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::ROW_START);
    util::append(
        &head,
        &components::button_value(
            ctx,
            &format!("\u{2190} {}", view.back_label),
            ButtonKind::Small,
            SOURCES_PANEL_EVENT,
            "",
        ),
    );
    util::append(&wrap, &head);

    let title = util::create_element("div");
    util::set_attr(&title, "style", theme::PANEL_TITLE);
    util::set_text(&title, &crate::i18n::t("apps.sources_title", &[]));
    util::append(&wrap, &title);

    // ⭐ The distinction the whole view exists to make, in one sentence: a site
    // that carries publishers, versus an address you looked up yourself.
    util::append(&wrap, &components::hint_line(&crate::i18n::t("apps.sources_hint", &[])));

    let card = components::card("");
    let (table, body) = components::table(&[
        &crate::i18n::t("apps.f_publisher", &[]),
        &crate::i18n::t("apps.f_route", &[]),
        "",
    ]);
    for row in view.rows {
        let tr = source_row(ctx, row, view.me);
        // Keyed: a publisher added or dropped moves the rows below (`B-270`).
        util::set_attr(&tr, "data-key", &format!("source-{}", row.publisher));
        util::append(&body, &tr);
    }
    util::append(&card, &table);
    util::append(&wrap, &card);
    util::append(container, &wrap);
}

/// One publisher: who they are, how they got here, what we hold, and the way to
/// look at their catalog.
fn source_row(ctx: &DomCtx, row: &SourceRow, me: &str) -> Element {
    let is_me = row.publisher == me;
    let heading = if is_me {
        crate::i18n::t("apps.sources_mine", &[])
    } else {
        row.heading.clone()
    };

    let route = components::td_text(&row.route.text());
    // The route's stable word, for a gate — the sentence is translated.
    let _ = route.set_attribute("data-route", row.route.word());

    let actions = util::create_element("div");
    util::set_attr(&actions, "style", theme::MONITOR_ROW_ACTIONS);
    let held = util::create_element("span");
    util::set_attr(&held, "style", theme::FACT_LABEL);
    util::set_text(&held, &crate::i18n::t("apps.sources_held", &[("n", &row.held.to_string())]));
    util::append(&actions, &held);
    // `B-257`: the apps of theirs on the person's list because they opened them.
    if row.ran > 0 {
        let ran = util::create_element("span");
        util::set_attr(&ran, "style", theme::FACT_LABEL);
        util::set_attr(&ran, "data-ran", &row.ran.to_string());
        util::set_text(&ran, &crate::i18n::t("apps.sources_ran", &[("n", &row.ran.to_string())]));
        util::append(&actions, &ran);
    }
    // ⛔ No *Browse* for this profile's own tree: the grid already is that, and
    // a button whose whole effect is to return you where you are is the
    // operator's *"how do I get in and out of the view"* made worse.
    if !is_me {
        util::append(
            &actions,
            &components::button_value(
                ctx,
                &crate::i18n::t("registry.browse_apps", &[]),
                ButtonKind::Small,
                SUBJECT_EVENT,
                &row.publisher,
            ),
        );
    }

    let list_verb = match row.route {
        crate::domain::apps::sources::AppRoute::Added => Some(("apps.remove_source", crate::shell::views::games::REMOVE_SOURCE_EVENT)),
        crate::domain::apps::sources::AppRoute::Person | crate::domain::apps::sources::AppRoute::NoRoute => {
            Some(("apps.add_source", crate::shell::views::games::ADD_SOURCE_EVENT))
        }
        _ => None,
    };
    if let (Some((key, event)), false) = (list_verb, is_me) {
        let b = components::button_value(ctx, &crate::i18n::t(key, &[]), ButtonKind::Small, event, &row.publisher);
        util::set_attr(&b, "data-field", "apps-list-control");
        util::append(&actions, &b);
    }

    components::tr(vec![components::td_text(&heading), route, components::td(&actions)])
}
