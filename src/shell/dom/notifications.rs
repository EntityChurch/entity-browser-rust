//! The Notifications window's renderer — a pure consumer of
//! [`NotificationsView`](crate::shell::views::notifications::model::NotificationsView), from `components` atoms.
//!
//! S2: two groups — what to do to the list (one primary: *Mark all as read*), then the list. S7: the records are a
//! table. S4: where each stands is a `state_mark`. S5: the empty state says what will arrive here. Every button is an
//! app-level `Action` (`components::button_action`); the window writes nothing itself.

use web_sys::Element;

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::notifications::model::{NotificationsView, Row, Standing};

pub fn render(container: &Element, view: &NotificationsView, ctx: &DomCtx) {
    util::clear_children(container);
    let wrapper = util::create_element("div");
    wrapper.set_attribute("style", theme::SECTION).ok();
    wrapper.set_attribute("data-notifications", "").ok();

    // The list's own acts.
    let bar = util::create_element("div");
    bar.set_attribute("style", theme::ROW_START).ok();
    let all_read = components::button_action(ctx, &crate::i18n::t("notice.mark_all_read", &[]), ButtonKind::Primary, Action::NoticesAllSeen);
    all_read.set_attribute("data-act", "mark-all-read").ok();
    if !view.any_new {
        components::disable(&all_read);
    }
    util::append(&bar, &all_read);
    let clear = components::button_action(
        ctx,
        &crate::i18n::t("notice.delete_dismissed", &[]),
        ButtonKind::Secondary,
        Action::NoticesDeleteDismissed,
    );
    clear.set_attribute("data-act", "delete-dismissed").ok();
    if !view.any_dismissed {
        components::disable(&clear);
    }
    util::append(&bar, &clear);
    // The administration page for what notifies you (§6 item 5): Settings → Notifications.
    let settings = components::button_action(
        ctx,
        &crate::i18n::t("notice.settings", &[]),
        ButtonKind::Secondary,
        Action::OpenWindow { type_name: "Settings" }, // i18n-ignore — window identity key
    );
    settings.set_attribute("data-act", "notice-settings").ok();
    util::append(&bar, &settings);
    util::append(&wrapper, &bar);

    if view.rows.is_empty() {
        util::append(&wrapper, &components::empty(&crate::i18n::t("notice.empty", &[])));
        util::append(container, &wrapper);
        return;
    }

    let headers = [
        crate::i18n::t("notice.col.when", &[]),
        crate::i18n::t("notice.col.what", &[]),
        crate::i18n::t("notice.col.state", &[]),
        String::new(),
    ];
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let (table, tbody) = components::table(&header_refs);
    for row in &view.rows {
        util::append(&tbody, &tr(row, ctx));
    }
    util::append(&wrapper, &table);
    util::append(container, &wrapper);
}

fn tr(row: &Row, ctx: &DomCtx) -> Element {
    let what = util::create_element("div");
    let title = util::create_element("strong");
    let title_text = if row.count > 1 { format!("{} ({})", row.title, row.count) } else { row.title.clone() };
    util::set_text(&title, &title_text);
    util::append(&what, &title);
    let body = util::create_element("div");
    body.set_attribute("style", theme::HINT).ok();
    util::set_text(&body, &row.body);
    util::append(&what, &body);

    let standing = components::state_mark(&crate::i18n::t(row.standing.label_key(), &[]), row.standing.word());

    let acts = util::create_element("div");
    acts.set_attribute("style", theme::ROW_INLINE).ok();
    let address = || (row.kind.clone(), row.key.clone());
    if row.opens {
        let (kind, key) = address();
        util::append(&acts, &components::button_action(ctx, &crate::i18n::t("notice.open", &[]), ButtonKind::Small, Action::NoticeOpen { kind, key }));
    }
    if row.standing != Standing::Dismissed {
        let (kind, key) = address();
        util::append(&acts, &components::button_action(ctx, &crate::i18n::t("btn.dismiss", &[]), ButtonKind::Small, Action::NoticeDismiss { kind, key }));
    }
    let (kind, key) = address();
    util::append(&acts, &components::button_action(ctx, &crate::i18n::t("btn.delete", &[]), ButtonKind::Small, Action::NoticeDelete { kind, key }));

    let tr = components::tr(vec![
        components::td_text(&util::local_when(row.at_ms)),
        components::td(&what),
        components::td(&standing),
        components::td(&acts),
    ]);
    tr.set_attribute("data-kind", &row.kind).ok();
    tr.set_attribute("data-key", &row.key).ok();
    tr
}
