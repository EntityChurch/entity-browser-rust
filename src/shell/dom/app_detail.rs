//! **One app's detail view — the Apps window's fourth view** (`B-77`(2)).
//!
//! Grid, player, Saves, and this. A *view*, not a modal, for the Saves panel's
//! reason: it replaces the window body and which app it is about is persisted
//! like every other structural choice there, so a reload puts you back.
//!
//! ⚠ **Nothing is decided here.** Every sentence comes from
//! [`crate::domain::apps::detail`], which is native and gated — this file places
//! elements. The one thing it owns is `data-fact`, the diagnostic attribute a
//! browser gate reads, which is the stable word rather than the translated
//! sentence beside it.
//!
//! ⛔ **Read-only, on purpose.** The only two things a person can do from here
//! are *open it* and *go back*; removing, updating and taking an app are
//! `DESIGN-2026-11-05-b` §7's increments 4–7 and every one of them writes
//! durable state. A view that can only tell you things cannot corrupt
//! anything, which is why it ships first.

use web_sys::Element;

use crate::domain::apps::detail::{AppDetail, DetailFact};
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::views::games::{DETAIL_EVENT, SAVES_PANEL_EVENT, SELECT_EVENT};

/// What the window resolved for the view.
pub struct DetailView<'a> {
    pub detail: &'a AppDetail,
    /// Heads the way back — the grid's own title, which says *whose* catalog we
    /// would be returning to (`views::games`'s two heading forms).
    pub back_label: &'a str,
    /// ⭐ We are inside somebody else's catalog: the note says what has **not**
    /// happened, which is the one thing a person cannot see.
    pub browsing: bool,
    /// Offer the way into the Saves panel beside the saved-state fact. ⛔ False
    /// while browsing — the panel is the person's own state and reaching it
    /// from inside a stranger's catalog invites reading the two as one thing
    /// (the same rule the grid's `saves_entry` follows).
    pub offer_saves: bool,
    /// ⭐ **The link that opens this app** (`B-134`, `crate::domain::open_link`) —
    /// operator: *"it's hard to share a direct link to an app"*. `None` when
    /// the page has no address to build it from.
    pub link: Option<String>,
    /// ⭐ Offer *Remove from My apps*: this app is on the person's list only
    /// because they ran it (`B-257`, `views::games::listed_only_as_ran`).
    pub remove_from_list: bool,
    /// ⭐ The app's words (`B-257` U6), each with the filter key it selects —
    /// the card's and the List's words ([`crate::domain::apps::facets::shown_tags`]).
    pub tags: Vec<(String, String)>,
    /// Where the app stands for this person; `None` on their own list.
    pub mark: Option<crate::shell::dom::games::CardMark>,
    /// `labs` / `debug`, marked as on the card.
    pub maturity: crate::domain::apps::facets::Maturity,
    /// ⭐ **Install** (`B-257` I4) — where the app stands and what pressing
    /// does. `None` for an app with no release to install.
    pub install: Option<InstallView>,
}

/// The install section (`B-257` I4, Amendment 4), composed by the window from
/// `domain::apps::install`.
pub struct InstallView {
    /// One sentence: where the app stands for this person.
    pub sentence: String,
    /// The `data-install` word, for a gate.
    pub word: &'static str,
    /// *About 12 MB.* — before installing, when the publisher declared it;
    /// *3.1 MB of 7.4 MB* while it comes; *7.4 MB on this device* once here.
    pub size: Option<String>,
    /// The percent to draw as a bar — downloading or partly held, else `None`.
    pub progress: Option<u8>,
    /// The press (*Install* / *Finish installing* / *Install anyway*) — `None`
    /// when there is nothing to press, or R13 refuses it.
    pub press: Option<String>,
    /// Why the press is absent though there is something to press.
    pub blocked: Option<String>,
    /// Offer *Uninstall*.
    pub uninstall: bool,
    /// The selection key every press carries.
    pub selection: String,
}

/// Render the detail view into `container`.
pub fn render(container: &Element, ctx: &DomCtx, view: &DetailView) {
    let d = view.detail;
    util::clear_children(container);

    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::PANEL_SURFACE);

    // The way out comes first, above the name — the same order (and the same
    // reason) as the browse grid's: the heading says what you are looking at,
    // so the control that leaves has to be adjacent to it.
    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::ROW_START);
    util::append(
        &head,
        &components::button_value(
            ctx,
            &format!("\u{2190} {}", view.back_label),
            ButtonKind::Small,
            DETAIL_EVENT,
            // The empty detail — back to whichever grid we came from.
            "",
        ),
    );
    util::append(&wrap, &head);

    let title = util::create_element("div");
    util::set_attr(&title, "style", theme::PANEL_TITLE);
    util::set_text(&title, &d.name);
    util::append(&wrap, &title);

    // `{set}/{id} · publisher {fp}` — the identity, R1's *two publishers' apps
    // of the same id are different apps*, made visible.
    let subtitle = util::create_element("div");
    util::set_attr(&subtitle, "style", theme::DETAIL_SUBTITLE);
    util::set_text(&subtitle, &d.subtitle);
    util::append(&wrap, &subtitle);

    // ⭐ The words and the state (`B-257` U6). A word goes back to the list
    // filtered by it: the same event the List's words send, which also
    // leaves this view (the filter is the grid's).
    if !view.tags.is_empty() || view.mark.is_some() || view.maturity.marker_key().is_some() {
        let row = util::create_element("div");
        util::set_attr(&row, "style", theme::DETAIL_LABELS);
        for (word, key) in &view.tags {
            util::append(&row, &components::tag_button(ctx, word, crate::shell::views::games::DETAIL_TAG_EVENT, key));
        }
        if let Some(mark) = view.mark {
            util::append(&row, &components::state_mark(&crate::i18n::t(mark.label_key(), &[]), mark.word()));
        }
        if let Some(key) = view.maturity.marker_key() {
            let m = util::create_element("span");
            util::set_attr(&m, "style", theme::APP_CARD_MATURITY);
            util::set_attr(&m, "data-maturity", view.maturity.word());
            util::set_text(&m, &crate::i18n::t(key, &[]));
            util::append(&row, &m);
        }
        util::append(&wrap, &row);
    }

    if view.browsing {
        // True and calm, not a warning (`B-257` U2): a hint.
        util::append(&wrap, &components::hint_line(&crate::i18n::t("apps.browse_note", &[])));
    }

    if !d.description.is_empty() {
        let blurb = util::create_element("p");
        util::set_attr(&blurb, "style", theme::DETAIL_BLURB);
        util::set_text(&blurb, &d.description);
        util::append(&wrap, &blurb);
    }

    // ⭐ **Open is a selection, exactly as a card press is** — the same event,
    // the same value, so the player cannot be reached two ways that drift. Its
    // refusals (R4, R2, R1, APP-12) are the player's own surface.
    let actions = util::create_element("div");
    util::set_attr(&actions, "style", theme::ROW_START);
    util::append(
        &actions,
        &components::button_value(
            ctx,
            &crate::i18n::t("apps.open", &[]),
            ButtonKind::Primary,
            SELECT_EVENT,
            &d.selection,
        ),
    );
    util::append(&wrap, &actions);

    if let Some(install) = &view.install {
        util::append(&wrap, &install_section(ctx, install));
    }

    // ⭐ `B-257`: an app on the list only because the person ran it can leave
    // it. The record only — the publisher still has it, and saves stay.
    if view.remove_from_list {
        let row = util::create_element("div");
        util::set_attr(&row, "style", theme::ROW_START);
        let b = components::button_value(
            ctx,
            &crate::i18n::t("apps.remove_from_list", &[]),
            ButtonKind::Secondary,
            crate::shell::views::games::REMOVE_RAN_EVENT,
            &d.selection,
        );
        util::set_attr(&b, "data-control", "remove-from-list");
        util::append(&row, &b);
        util::append(&wrap, &row);
        let hint = util::create_element("div");
        util::set_attr(&hint, "style", theme::HINT);
        util::set_text(&hint, &crate::i18n::t("apps.remove_from_list_hint", &[]));
        util::append(&wrap, &hint);
    }

    if let Some(link) = &view.link {
        let row = util::create_element("div");
        util::set_attr(&row, "style", theme::FACT_ROW);
        util::set_attr(&row, "data-field", "apps-app-link");
        let label = util::create_element("span");
        util::set_attr(&label, "style", theme::FACT_LABEL);
        util::set_text(&label, &crate::i18n::t("apps.link_to_app", &[]));
        util::append(&row, &label);
        // Selectable as well as copyable: on an http origin the clipboard
        // refuses, and the text is the fallback (`copy_code`'s own note).
        util::append(&row, &components::copy_code(ctx, link, None));
        util::append(&wrap, &row);
    }

    util::append(&wrap, &group(ctx, "apps.d_what", &d.what, view.offer_saves));
    util::append(&wrap, &group(ctx, "apps.d_whence", &d.whence, false));
    util::append(&wrap, &group(ctx, "apps.d_asked", &d.asked, false));

    util::append(container, &wrap);
}

/// One card of facts.
fn group(ctx: &DomCtx, title_key: &str, facts: &[DetailFact], offer_saves: bool) -> Element {
    let card = components::card(&crate::i18n::t(title_key, &[]));
    for fact in facts {
        util::append(&card, &fact_row(ctx, fact, offer_saves));
    }
    card
}

/// `label: value`, plus — for the one fact that is about the **person's** bytes
/// rather than the publisher's — the way to the panel that manages them.
fn fact_row(ctx: &DomCtx, fact: &DetailFact, offer_saves: bool) -> Element {
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::FACT_ROW);
    // The stable word, for a gate. ⚠ Never the sentence: that is translated in
    // thirty locales and the word is not.
    let _ = row.set_attribute("data-fact", fact.word);

    let label = util::create_element("span");
    util::set_attr(&label, "style", theme::FACT_LABEL);
    util::set_text(&label, &crate::i18n::t(fact.label, &[]));
    util::append(&row, &label);

    let value = util::create_element("span");
    util::set_attr(&value, "style", theme::FACT_VALUE);
    util::set_text(&value, &fact.value);
    util::append(&row, &value);

    // ⭐ R8's line, on screen: an app's own bytes can be fetched again and a
    // person's cannot, so the one row that is theirs carries a way to act on
    // it. Offered only where the save could be this profile's own.
    if offer_saves && fact.word == "saves-yes" {
        util::append(
            &row,
            &components::button_value(
                ctx,
                &crate::i18n::t("saves.open", &[]),
                ButtonKind::Small,
                SAVES_PANEL_EVENT,
                // NOT "" — that is the CLOSE side of this event.
                "1",
            ),
        );
    }

    row
}

/// ⭐ **The install section** (`B-257` I4): the sentence, the size, the press,
/// and *Uninstall* with what it keeps (R8).
fn install_section(ctx: &DomCtx, v: &InstallView) -> Element {
    let section = util::create_element("div");
    util::set_attr(&section, "style", theme::DETAIL_SECTION);
    util::set_attr(&section, "data-field", "apps-install");
    util::set_attr(&section, "data-install", v.word);
    let line = util::create_element("div");
    util::set_attr(&line, "style", theme::FACT_ROW);
    util::set_text(&line, &v.sentence);
    util::append(&section, &line);
    if let Some(p) = v.progress {
        util::append(&section, &components::progress_bar(p));
    }
    if let Some(size) = &v.size {
        util::append(&section, &components::hint_line(size));
    }
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::ROW_START);
    if let Some(label) = &v.press {
        // Secondary: *Open* is the screen's one primary (S3), and installing is
        // the second thing a person might do with an app, not the first.
        let b = components::button_value(ctx, label, ButtonKind::Secondary, crate::shell::views::games::INSTALL_EVENT, &v.selection);
        util::set_attr(&b, "data-control", "install");
        util::append(&row, &b);
    }
    if v.uninstall {
        let b = components::button_value(
            ctx,
            &crate::i18n::t("apps.uninstall", &[]),
            ButtonKind::Secondary,
            crate::shell::views::games::UNINSTALL_EVENT,
            &v.selection,
        );
        util::set_attr(&b, "data-control", "uninstall");
        util::append(&row, &b);
    }
    util::append(&section, &row);
    if let Some(why) = &v.blocked {
        util::append(&section, &components::hint_line(why));
    }
    if v.uninstall {
        util::append(&section, &components::hint_line(&crate::i18n::t("apps.install_state.uninstall_keeps", &[])));
    }
    section
}
