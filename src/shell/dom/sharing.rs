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
            util::append(&tbody, &render_row(row, ctx));
        }
        util::append(&wrapper, &table);
    }

    // The two revocation facts. Separate lines because they are separate
    // claims, and a person acting on one is not acting on the other.
    for (key, field) in [
        ("sharing.caveat_bytes", "sharing-caveat-bytes"),
        ("sharing.caveat_handshake", "sharing-caveat-handshake"),
        ("sharing.caveat_elsewhere", "sharing-caveat-elsewhere"),
    ] {
        let line = components::hint_line(&crate::i18n::t(key, &[]));
        line.set_attribute("data-field", field).ok();
        util::append(&wrapper, &line);
    }

    util::append(container, &wrapper);
}

fn render_row(row: &ShareRow, ctx: &DomCtx) -> Element {
    // **What**: the kind, the title, and — for anything we have no word for —
    // the path itself. A surface that cannot name what it shares must not hide
    // it.
    let what = util::create_element("div");
    let title = util::create_element("div");
    util::set_text(&title, &row.title);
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
                el.set_attribute("style", theme::ID_CODE).ok();
                el.set_attribute("title", &p.peer_id).ok();
                util::set_text(&el, &p.label);
                util::append(&who, &el);
            }
        }
    }

    // **They may** — read, watch, and (named peers only) notify us. The third
    // is the disclosure of what a standing follow costs today (`K-25`); a
    // person cannot weigh a grant whose third clause is invisible.
    let may = util::create_element("div");
    let mut words = vec![crate::i18n::t("sharing.may_read", &[])];
    if row.may_watch {
        words.push(crate::i18n::t("sharing.may_watch", &[]));
    }
    if row.may_notify {
        words.push(crate::i18n::t("sharing.may_notify", &[]));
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

    components::tr(vec![
        components::td(&what),
        components::td(&who),
        components::td(&may),
        components::td(&take_back),
    ])
}
