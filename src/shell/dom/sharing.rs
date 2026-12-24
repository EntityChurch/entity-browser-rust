//! Sharing window DOM renderer — pure consumer of
//! [`SharingOutput`](crate::shell::views::sharing::output::SharingOutput).
//!
//! One table: **what · who · they may · taken back how.** The two sentences
//! under it are not decoration — they are the two things a person gets wrong
//! about revocation, and both are facts about this system rather than copy
//! choices (bytes already pulled stay pulled; a peer connected before the share
//! was authored needs a re-handshake).
//!
//! **S5 (every state drawn):** an empty share set is the common and *good*
//! state here — *you have not shared anything* — so it renders as an explicit
//! `empty`, never as a blank table.

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::sharing::output::{AudienceView, ShareKind, ShareRow, SharingOutput};
use crate::shell::views::sharing::TAKE_BACK_EVENT;

use web_sys::Element;

pub fn render(container: &Element, output: &SharingOutput, ctx: &DomCtx) {
    util::clear_children(container);
    let wrapper = util::create_element_with_class("div", "sharing");
    wrapper.set_attribute("style", theme::SECTION).ok();
    wrapper.set_attribute("data-field", "sharing-window").ok();

    let header = util::create_element("div");
    header.set_attribute("style", theme::HEADER_ROW).ok();
    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::TITLE_INLINE).ok();
    util::set_text(&h2, &crate::i18n::t("window.sharing", &[]));
    util::append(&header, &h2);
    util::append(&wrapper, &header);

    let sub = components::hint_line(&crate::i18n::t("sharing.subtitle", &[]));
    sub.set_attribute("data-field", "sharing-subtitle").ok();
    util::append(&wrapper, &sub);

    if let Some(notice) = &output.notice {
        let el = components::success(notice);
        el.set_attribute("data-field", "sharing-notice").ok();
        util::append(&wrapper, &el);
    }

    if output.rows.is_empty() {
        let empty = components::empty(&crate::i18n::t("sharing.empty", &[]));
        empty.set_attribute("data-field", "sharing-empty").ok();
        util::append(&wrapper, &empty);
    } else {
        let (table, tbody) = components::table(&[
            &crate::i18n::t("sharing.col_what", &[]),
            &crate::i18n::t("sharing.col_who", &[]),
            &crate::i18n::t("sharing.col_may", &[]),
            "",
        ]);
        table.set_attribute("data-field", "sharing-table").ok();
        for row in &output.rows {
            util::append(&tbody, &render_row(row, &output.peer_id, ctx));
        }
        util::append(&wrapper, &table);
    }

    // The two revocation facts. Separate lines because they are separate
    // claims, and a person acting on one is not acting on the other. ⛔ No
    // third line pointing elsewhere: what a person can reach is set HERE and
    // nowhere else (`REFERENCE-CONNECTIONS-UI` §5, the profiles retired).
    for (key, field) in [
        ("sharing.caveat_bytes", "sharing-caveat-bytes"),
        ("sharing.caveat_handshake", "sharing-caveat-handshake"),
    ] {
        let line = components::hint_line(&crate::i18n::t(key, &[]));
        line.set_attribute("data-field", field).ok();
        util::append(&wrapper, &line);
    }

    render_full_access(&wrapper, output, ctx);

    util::append(container, &wrapper);
}

/// ⭐ **Full access** (`DESIGN-2026-12-21-b` §4; was Connections' card): every peer a computer you
/// manage says holds it, by the computer's own markers, with *Take back* and what it answered. Hidden
/// when nobody holds it and nothing was just done.
fn render_full_access(parent: &Element, output: &SharingOutput, ctx: &DomCtx) {
    if output.full_access.is_empty() && output.full_access_notice.is_none() {
        return;
    }
    let card = components::card(&crate::i18n::t("peerconn.full_access_held", &[]));
    card.set_attribute("data-field", "full-access").ok();
    card.set_attribute("data-key", "sharing-full-access").ok();
    if let Some((said, failed)) = &output.full_access_notice {
        let el = if *failed { components::error(said) } else { components::success(said) };
        el.set_attribute("data-field", "full-access-notice").ok();
        util::append(&card, &el);
        let close = components::button(ctx, &crate::i18n::t("btn.dismiss", &[]), ButtonKind::Small, crate::shell::views::sharing::FULL_ACCESS_DISMISS_EVENT);
        util::append(&card, &close);
    }
    if !output.full_access.is_empty() {
        util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.full_access_card_hint", &[])));
    }
    for h in &output.full_access {
        let row = util::create_element("div");
        row.set_attribute("style", theme::BTN_ROW).ok();
        row.set_attribute("data-field", "full-access-holder").ok();
        row.set_attribute("data-key", &format!("fa|{}|{}", h.on, h.peer)).ok();
        let label = util::create_element("span");
        util::set_text(&label, &crate::i18n::t("sharing.full_access_on", &[("peer", &h.peer), ("computer", &h.on)]));
        util::append(&row, &label);
        if let Some(value) = &h.take {
            let take = components::button_value(
                ctx,
                &crate::i18n::t("peerconn.full_access_take", &[]),
                ButtonKind::Secondary,
                crate::shell::views::sharing::FULL_ACCESS_TAKE_EVENT,
                value,
            );
            take.set_attribute("data-field", "full-access-take").ok();
            take.set_attribute("title", &crate::i18n::t("peerconn.full_access_take_hint", &[])).ok();
            util::append(&row, &take);
        }
        util::append(&card, &row);
    }
    util::append(parent, &card);
}

fn render_row(row: &ShareRow, owner: &str, ctx: &DomCtx) -> Element {
    // **What**: the kind, the title, and — for anything we have no word for —
    // the path itself. A surface that cannot name what it shares must not hide
    // it.
    let what = util::create_element("div");
    // ⭐ A folder's title opens it in the File Manager (`B-232` item 6), where
    // each person's own acts are; the window opened is aimed, so pressing it
    // twice re-points one window rather than stacking two.
    let title = match &row.folder {
        Some(folder) => {
            let link = components::button_el(&row.title, ButtonKind::Plain);
            link.set_attribute("data-field", "sharing-open-folder").ok();
            link.set_attribute("data-folder-id", folder).ok();
            ctx.on_action(
                &link,
                "click",
                Action::SpawnWindow {
                    type_name: crate::shell::views::files::TYPE_NAME,
                    peer_id: Some(owner.to_string()),
                    target: Some(crate::shell::views::files::folder_target(owner, folder)),
                },
            );
            link
        }
        None => {
            let el = util::create_element("div");
            util::set_text(&el, &row.title);
            el
        }
    };
    util::append(&what, &title);
    let kind_line = util::create_element("div");
    kind_line.set_attribute("style", theme::HINT).ok();
    let kind_label = crate::i18n::t(row.kind.label_key(), &[]);
    util::set_text(
        &kind_line,
        &if row.kind == ShareKind::Subtree {
            format!("{kind_label} · {}", row.target)
        } else {
            kind_label
        },
    );
    util::append(&what, &kind_line);

    // **Who**, and `NobodyYet` is its own sentence — never folded into
    // *anyone* (`SHARE-7`).
    let who = util::create_element("div");
    match &row.audience {
        AudienceView::Anyone => {
            let el = util::create_element("div");
            util::set_text(&el, &crate::i18n::t("sharing.who_anyone", &[]));
            util::append(&who, &el);
        }
        AudienceView::NobodyYet => {
            let el = util::create_element("div");
            el.set_attribute("style", theme::HINT).ok();
            util::set_text(&el, &crate::i18n::t("sharing.who_nobody", &[]));
            util::append(&who, &el);
        }
        AudienceView::Peers(peers) => {
            for p in peers {
                let el = util::create_element("div");
                el.set_attribute("data-field", "sharing-person").ok();
                el.set_attribute("data-peer", &p.peer_id).ok();
                // The id is for comparing, on hover; the row reads a name.
                el.set_attribute("title", &p.peer_id).ok();
                match p.can_edit {
                    // The same two words the Files window chooses them with.
                    Some(edit) => {
                        let role = crate::i18n::t(if edit { "files.role_edit" } else { "files.role_view" }, &[]);
                        el.set_attribute("data-role", if edit { "edit" } else { "view" }).ok();
                        util::set_text(&el, &crate::i18n::t("sharing.who_with_role", &[("name", &p.label), ("role", &role)]));
                    }
                    None => util::set_text(&el, &p.label),
                }
                util::append(&who, &el);
                // Their sync line, the same words as their row in the File
                // Manager (`B-232` item 6).
                if let Some(m) = &p.sync {
                    let line = util::create_element("div");
                    line.set_attribute("style", theme::HINT).ok();
                    line.set_attribute("data-field", "sharing-person-sync").ok();
                    line.set_attribute("data-member", &m.peer_id).ok();
                    line.set_attribute("data-kept-state", m.state()).ok();
                    util::set_text(&line, &m.sentence(&util::local_when));
                    util::append(&who, &line);
                }
            }
        }
    }

    // **They may** — read, and watch.
    let may = util::create_element("div");
    let mut words = vec![crate::i18n::t("sharing.may_read", &[])];
    if row.may_watch {
        words.push(crate::i18n::t("sharing.may_watch", &[]));
    }
    util::set_text(&may, &words.join(" · "));

    let take_back = components::button_value(
        ctx,
        &crate::i18n::t(row.kind.take_back_key(), &[]),
        ButtonKind::Destructive,
        TAKE_BACK_EVENT,
        &row.id,
    );
    take_back
        .set_attribute("data-field", &format!("sharing-take-back-{}", row.id))
        .ok();

    let tr = components::tr(vec![
        components::td(&what),
        components::td(&who),
        components::td(&may),
        components::td(&take_back),
    ]);
    // Keyed: a take-back removes a row mid-list (`B-270`).
    tr.set_attribute("data-key", &format!("share-{}", row.id)).ok();
    tr
}
