//! Peer Connections DOM renderer — pure consumer of
//! [`PeerConnectionsOutput`](crate::shell::views::peer_connections::output::PeerConnectionsOutput).
//!
//! Structured per REFERENCE-UI-DESIGN: one job per group, bounded cards (S2),
//! repeated records as tables (S7), one authorization vocabulary via the shared
//! `auth_chip` (S4). Organized outbound-first (Direction A): "reach a device"
//! is the primary job; device authorizations (inbound) and pairing follow.

use wasm_bindgen::JsCast;

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ConnState};
use crate::shell::dom::morph;
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::peer_connections::model::generate_qr_svg;
use crate::shell::views::peer_connections::output::{FullAccess, KnownPeer, PeerConnectionsOutput, RequestRow, RowGroup};

use web_sys::Element;

/// Drafts key for the connect-address input (`components::text_input`).
const ADDRESS_FIELD: &str = "address";

/// Drafts keys for the add-a-connector form.
///
/// The address is the only required one. The peer-id used to sit at the top of
/// this form as a mandatory Base58 string; it is
/// [`ConnectorDraft::expect_peer_id`](crate::adapters::connectivity::connectors::ConnectorDraft), an
/// optional pin, and it lives behind Advanced with the rest of what most people
/// never fill in.
const CONNECTOR_ADDR_FIELD: &str = "connector_addr";
const CONNECTOR_LABEL_FIELD: &str = "connector_label";
const CONNECTOR_EXPECT_FIELD: &str = "connector_expect";
const CONNECTOR_ICE_FIELD: &str = "connector_ice";
/// Relay (TURN) URI list + its credentials. Three fields rather than one,
/// because all three must be present together — `parse_relay` refuses a partial
/// set, and naming which half is missing is only possible if they are separate.
const CONNECTOR_RELAY_FIELD: &str = "connector_relay";
const CONNECTOR_RELAY_USER_FIELD: &str = "connector_relay_user";
const CONNECTOR_RELAY_CRED_FIELD: &str = "connector_relay_cred";

/// Drafts keys for the meet-at-a-name form.
const MEET_MODE_FIELD: &str = "meet_mode";
const MEET_INPUT_FIELD: &str = "meet_input";

pub fn render(container: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    util::clear_children(container);

    let wrapper = util::create_element_with_class("div", "peer-connections");
    wrapper.set_attribute("style", theme::SECTION).ok();

    let h2 = util::create_element("h2");
    util::set_text(&h2, &crate::i18n::t("window.peer_connections", &[]));
    util::append(&wrapper, &h2);

    // `REFERENCE-CONNECTIONS-UI` §3: one list of peers, in groups, then the ways
    // to reach someone new, then the setup folded away. The question and the
    // next step go first, because each was asked from a row below.
    // ⭐ S10: these open UNDER the row pressed (`open_panels`). Up here only
    // when that peer has no row drawn — a fallback, never the road.
    if output.name_form.as_ref().is_some_and(|f| !has_row(output, &f.peer)) {
        render_name_form(&wrapper, output, ctx);
    }
    if output.share_next.as_ref().is_some_and(|n| !has_row(output, &n.peer)) {
        render_share_next(&wrapper, output, ctx);
    }
    render_requests(&wrapper, output, ctx);
    render_full_access(&wrapper, output, ctx);
    render_this_device(&wrapper, output, ctx);
    render_group(&wrapper, output, ctx, "peerconn.known_peers", |g| matches!(g, RowGroup::Person(_)));
    render_group(&wrapper, output, ctx, "peerconn.not_named", |g| *g == RowGroup::NotNamed);
    render_earlier(&wrapper, output, ctx);
    render_connect(&wrapper, output, ctx);
    // **Meet before the node list, and that order was asked for twice.** A
    // rendezvous node is plumbing you configure once; meeting somebody is the
    // thing you came here to do.
    render_meet(&wrapper, output, ctx);
    // ⭐ **The nodes are listed outside Setup** (operator 12-19: *"we kind of
    // hide the rendezvous nodes inside setup"*): which node is in use, what it
    // serves, and Use / Check / Edit on its row are read and pressed long after
    // the setting up is done. Setup keeps only the adding.
    if !output.connectors.is_empty() {
        render_connectors(&wrapper, output, ctx);
    }
    render_setup(&wrapper, output, ctx);

    util::append(container, &wrapper);
}

/// ⭐ **Who is this?** — the name asked for before the first share to a peer
/// nobody has named (`REFERENCE-CONNECTIONS-UI` §10 Q7, step 1), and the form
/// behind every row's *Name…*. The name is the person's confirmation of who
/// they are sharing with, so on the way to a share an empty one is refused.
fn render_name_form(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let Some(form) = &output.name_form else { return };
    let card = components::card(&crate::i18n::t("peerconn.name_title", &[]));
    card.set_attribute("data-key", "pc-peerconn.name_title").ok();
    name_form_body(&card, form, output, ctx);
    util::append(parent, &card);
}

/// The name question's fields and buttons, in a card or in a row's panel.
fn name_form_body(card: &Element, form: &crate::shell::views::peer_connections::output::NameForm, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    card.set_attribute("data-field", "name-form").ok();
    let card = card.clone();
    let key = if form.then_share { "peerconn.name_before_share" } else { "peerconn.name_ask" };
    util::append(&card, &components::hint_line(&crate::i18n::t(key, &[("id", &form.short)])));
    if form.refused {
        util::append(&card, &components::error(&crate::i18n::t("peerconn.name_needed", &[])));
    }
    let field_id = format!("name_peer:{}", form.peer);
    let input = components::text_input(ctx, &field_id, &form.current, &crate::i18n::t("peerconn.name_placeholder", &[]));
    input.set_attribute("data-field", "name-input").ok();
    util::append(&card, &components::field(&crate::i18n::t("label.name", &[]), "", &input));
    // Opened by a press, so the field takes focus — in place, never scrolling (`B-237`).
    util::refocus_when_attached(&input);

    let save_label = if form.then_share { "peerconn.name_and_share" } else { "peerconn.name_save" };
    let save = components::button_el(&crate::i18n::t(save_label, &[]), components::ButtonKind::Primary);
    save.set_attribute("data-field", "name-save").ok();
    {
        let (actions, rp, drafts) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.drafts.clone());
        let (wid, peer, initial, field_id) = (output.window_id, form.peer.clone(), form.current.clone(), field_id.clone());
        ctx.listen(&save, "click", move |_| {
            let name = drafts.borrow().get(&field_id).cloned().unwrap_or_else(|| initial.clone());
            actions.push(Action::WindowEvent { window_id: wid, event: "name_save".to_string(), value: format!("{peer}\u{1f}{name}") });
            rp();
        });
    }
    // Enter saves, Escape cancels — the same keys as Files' own row forms.
    {
        let (actions, rp, drafts) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.drafts.clone());
        let (wid, peer, initial) = (output.window_id, form.peer.clone(), form.current.clone());
        ctx.listen(&input, "keydown", move |ev| {
            use wasm_bindgen::JsCast;
            let (event, value) = match ev.dyn_ref::<web_sys::KeyboardEvent>().map(|k| k.key()).as_deref() {
                Some("Enter") => {
                    let name = drafts.borrow().get(&field_id).cloned().unwrap_or_else(|| initial.clone());
                    ("name_save", format!("{peer}\u{1f}{name}"))
                }
                Some("Escape") => ("name_cancel", String::new()),
                _ => return,
            };
            actions.push(Action::WindowEvent { window_id: wid, event: event.to_string(), value });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &save);
    util::append(&row, &components::button(ctx, &crate::i18n::t("btn.cancel", &[]), components::ButtonKind::Secondary, "name_cancel"));
    util::append(&card, &row);
}

/// The step after naming a peer to share with: the share is made on a folder,
/// in Files, and this says so with the button that goes there.
fn render_share_next(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let Some(next) = &output.share_next else { return };
    let card = components::card(&crate::i18n::t("peerconn.share_title", &[("name", &next.name)]));
    card.set_attribute("data-key", "pc-peerconn.share_title").ok();
    share_next_body(&card, next, ctx);
    util::append(parent, &card);
}

/// The share's next step, in a card or in a row's panel.
fn share_next_body(card: &Element, next: &crate::shell::views::peer_connections::output::ShareNext, ctx: &DomCtx) {
    card.set_attribute("data-field", "share-next").ok();
    util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.share_next", &[("name", &next.name)])));
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(
        &row,
        &components::button_action(
            ctx,
            &crate::i18n::t("peerconn.open_files", &[]),
            components::ButtonKind::Primary,
            Action::OpenWindow { type_name: crate::shell::views::files::TYPE_NAME },
        ),
    );
    util::append(&row, &components::button(ctx, &crate::i18n::t("btn.done", &[]), components::ButtonKind::Secondary, "share_next_close"));
    util::append(card, &row);
}

/// Is `pid` drawn as a row — a known peer, a Request, or an unfolded earlier
/// connection? Where a row's panel goes when it is not (`render`).
fn has_row(output: &PeerConnectionsOutput, pid: &str) -> bool {
    let request = |r: &RequestRow| r.remote_pid.as_deref() == Some(pid);
    output.known_peers.iter().any(|k| k.remote_pid == pid)
        || output.requests.iter().any(request)
        || (output.earlier_open && output.earlier.iter().any(request))
}

/// ⭐ **S10: what `pid`'s row opened, under that row.** Appends after `tr`
/// (already in `body`) the name question, the share's next step or *Forget…*'s
/// question, whichever is open on this peer, and marks the row open.
/// `columns` is the table's.
fn open_panels(body: &Element, tr: &Element, pid: &str, columns: usize, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let panel = if let Some(form) = output.name_form.as_ref().filter(|f| f.peer == pid) {
        let (row, panel) = components::row_panel(columns, &crate::i18n::t("peerconn.name_title", &[]));
        name_form_body(&panel, form, output, ctx);
        Some(row)
    } else if let Some(next) = output.share_next.as_ref().filter(|n| n.peer == pid) {
        let (row, panel) = components::row_panel(columns, &crate::i18n::t("peerconn.share_title", &[("name", &next.name)]));
        share_next_body(&panel, next, ctx);
        Some(row)
    } else if let Some(ask) = output.forget_ask.as_ref().filter(|a| a.peer == pid) {
        let (row, panel) = components::row_panel(columns, &crate::i18n::t("peerconn.forget_title", &[("name", &ask.display)]));
        forget_body(&panel, ask, ctx);
        Some(row)
    } else {
        None
    };
    if let Some(row) = panel {
        components::mark_row_open(tr);
        row.set_attribute("data-key", &format!("panel-{pid}")).ok();
        util::append(body, &row);
    }
}

/// ⭐ ***Forget…*, asked before it is done** (operator 12-19: *"I don't even
/// know if forget really works or what it does"*). What it does, then what it
/// leaves — each line read off `Action::ForgetConnection`'s handler and the
/// records it does not touch: the name is a sibling record, a share is a grant
/// on a folder, and a live link is the kernel's.
fn forget_body(panel: &Element, ask: &crate::shell::views::peer_connections::output::ForgetAsk, ctx: &DomCtx) {
    panel.set_attribute("data-field", "forget-ask").ok();
    util::append(panel, &components::hint_line(&crate::i18n::t("peerconn.forget_does", &[])));
    if ask.named {
        util::append(panel, &components::hint_line(&crate::i18n::t("peerconn.forget_keeps_name", &[])));
    }
    util::append(panel, &components::hint_line(&crate::i18n::t("peerconn.forget_keeps_shares", &[])));
    if ask.connected {
        util::append(panel, &components::notice(&crate::i18n::t("peerconn.forget_connected", &[])));
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    let go = components::button_el(&crate::i18n::t("peerconn.forget_confirm", &[]), components::ButtonKind::Destructive);
    go.set_attribute("data-field", "forget-confirm").ok();
    {
        let (actions, rp, wid, pid) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, ask.peer.clone());
        ctx.listen(&go, "click", move |_| {
            actions.push(Action::ForgetConnection { remote_pid: pid.clone() });
            actions.push(Action::WindowEvent { window_id: wid, event: "panel_close".to_string(), value: String::new() });
            rp();
        });
    }
    util::append(&row, &go);
    let cancel = components::button(ctx, &crate::i18n::t("btn.cancel", &[]), components::ButtonKind::Secondary, "panel_close");
    cancel.set_attribute("data-field", "forget-cancel").ok();
    util::append(&row, &cancel);
    util::append(panel, &row);
}

/// ⭐ **Requests** (`REFERENCE-CONNECTIONS-UI` §5): someone new connected to this
/// desktop and sees nothing. Two acts, and neither is *allow*: **Share…**, which
/// asks for a name first, and **Ignore**. Hidden when there is nobody.
/// ⭐ **Full access** (AUDIT-2026-12-17-a): every peer a managed native peer says it gave full access,
/// by its markers, and *Take back* on each. Hidden when nobody holds it.
fn render_full_access(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    if output.full_access_holders.is_empty() {
        return;
    }
    let card = components::card(&crate::i18n::t("peerconn.full_access_held", &[]));
    card.set_attribute("data-key", "pc-full-access").ok();
    card.set_attribute("data-field", "full-access").ok();
    util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.full_access_card_hint", &[])));
    for h in &output.full_access_holders {
        let row = util::create_element("div");
        row.set_attribute("style", theme::BTN_ROW).ok();
        row.set_attribute("data-field", "full-access-holder").ok();
        row.set_attribute("data-key", &format!("fa|{}|{}", h.host, h.key)).ok();
        let label = util::create_element("span");
        util::set_text(&label, &h.label);
        util::append(&row, &label);
        if let Some(pid) = &h.remote_pid {
            let take = components::button_value(
                ctx,
                &crate::i18n::t("peerconn.full_access_take", &[]),
                components::ButtonKind::Secondary,
                "full_access_take",
                &format!("{}\u{1f}{pid}", h.host),
            );
            take.set_attribute("data-field", "full-access-take").ok();
            take.set_attribute("title", &crate::i18n::t("peerconn.full_access_take_hint", &[])).ok();
            util::append(&row, &take);
        }
        util::append(&card, &row);
    }
    util::append(parent, &card);
}

fn render_requests(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    if output.requests.is_empty() && output.requests_error.is_none() && output.full_access.is_none() {
        return;
    }
    let card = components::card(&crate::i18n::t("peerconn.requests", &[]));
    card.set_attribute("data-key", "pc-peerconn.requests").ok();
    card.set_attribute("data-field", "requests").ok();
    // Said here and not on the row: once given, the peer sees something and leaves the Requests.
    if let Some(f) = &output.full_access {
        let (el, done) = match f {
            FullAccess::Giving(_) => (components::loading(&crate::i18n::t("peerconn.full_access_giving", &[("peer", &output.full_access_name)])), false),
            FullAccess::Given(_) => (components::success(&crate::i18n::t("peerconn.full_access_given", &[("peer", &output.full_access_name)])), true),
            FullAccess::Taking(_) => (components::loading(&crate::i18n::t("peerconn.full_access_taking", &[("peer", &output.full_access_name)])), false),
            FullAccess::Taken(_) => (components::success(&crate::i18n::t("peerconn.full_access_taken", &[("peer", &output.full_access_name)])), true),
            FullAccess::Failed(_, why) => (
                components::error(&crate::i18n::t("peerconn.full_access_failed", &[("peer", &output.full_access_name), ("why", why)])),
                true,
            ),
        };
        el.set_attribute("data-field", "full-access-notice").ok();
        el.set_attribute("data-key", "pc-full-access-notice").ok();
        util::append(&card, &el);
        if done {
            let close = components::button(ctx, &crate::i18n::t("btn.dismiss", &[]), components::ButtonKind::Small, "full_access_close");
            close.set_attribute("data-key", "pc-full-access-close").ok();
            util::append(&card, &close);
        }
    }
    if let Some(err) = &output.requests_error {
        // An unreadable list is not an empty one: said, with the reason dim.
        util::append(&card, &components::error(&crate::i18n::t("sysoverview.devices_error", &[])));
        util::append(&card, &components::hint_line(err));
    }
    if !output.requests.is_empty() {
        util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.requests_hint", &[])));
        request_table(&card, &output.requests, "peerconn.sees_nothing", "request", output, ctx);
    }
    util::append(parent, &card);
}

/// **Connected to this desktop before** (11-30 (i)): connections nobody
/// answered that the desktop is not connected to now. The desktop keeps a record
/// of everyone who ever connected, and listing them as Requests put eight past
/// connections in front of the operator. They are not waiting, so they are folded
/// and not counted; the same three acts reach them.
fn render_earlier(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    if output.earlier.is_empty() {
        return;
    }
    let label = crate::i18n::t("peerconn.earlier", &[("count", &output.earlier.len().to_string())]);
    let header = components::collapsible_header(ctx, &label, output.earlier_open, "earlier_toggle");
    header.set_attribute("data-field", "earlier-toggle").ok();
    header.set_attribute("data-key", "pc-earlier-toggle").ok();
    util::append(parent, &header);
    if !output.earlier_open {
        return;
    }
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "earlier").ok();
    wrap.set_attribute("data-key", "pc-earlier").ok();
    util::append(&wrap, &components::hint_line(&crate::i18n::t("peerconn.earlier_hint", &[])));
    request_table(&wrap, &output.earlier, "peerconn.not_connected", "earlier", output, ctx);
    util::append(parent, &wrap);
}

/// The rows of a list of unanswered connections — Requests, or the earlier ones —
/// with **Share…** (once the desktop has said who it is) and **Ignore**.
fn request_table(parent: &Element, rows: &[RequestRow], status_key: &str, field: &str, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let (tbl, body) = components::table(&[&crate::i18n::t("label.peer", &[]), &crate::i18n::t("label.status", &[]), ""]);
    for r in rows {
        let who = util::create_element("div");
        let name = util::create_element("div");
        util::set_text(&name, &r.label);
        util::append(&who, &name);
        if let Some(pid) = &r.remote_pid {
            util::append(&who, &components::copy_code(ctx, pid, None));
        }
        let acts = util::create_element("div");
        acts.set_attribute("style", theme::BTN_ROW).ok();
        // Share… needs WHO: until the desktop's record is read, there is no
        // peer id to name or share with, and the row says it is checking.
        if let Some(pid) = &r.remote_pid {
            let share = components::button_value(ctx, &crate::i18n::t("peerconn.share", &[]), components::ButtonKind::Primary, "share_open", pid);
            share.set_attribute("data-field", &format!("{field}-share")).ok();
            util::append(&acts, &share);
        }
        // ⭐ The one button (operator 12-15): what this window holds on that native peer, given whole.
        if let Some(pid) = &r.remote_pid {
            let full = components::button_value(
                ctx,
                &crate::i18n::t("peerconn.full_access", &[]),
                components::ButtonKind::Secondary,
                "full_access",
                &format!("{}\u{1f}{pid}", r.host),
            );
            full.set_attribute("data-field", &format!("{field}-full-access")).ok();
            full.set_attribute("title", &crate::i18n::t("peerconn.full_access_hint", &[])).ok();
            util::append(&acts, &full);
        }
        let ignore = components::button_value(ctx, &crate::i18n::t("peerconn.ignore", &[]), components::ButtonKind::Secondary, "ignore", &r.key);
        ignore.set_attribute("data-field", &format!("{field}-ignore")).ok();
        util::append(&acts, &ignore);
        let tr = components::tr(vec![components::td(&who), components::td_text(&crate::i18n::t(status_key, &[])), components::td(&acts)]);
        tr.set_attribute("data-field", &format!("{field}-row")).ok();
        // Keyed: a request answered or ignored above must not hand this row's
        // buttons to the next one (`B-270`).
        tr.set_attribute("data-key", &format!("{field}-{}", r.key)).ok();
        util::append(&body, &tr);
        if let Some(pid) = &r.remote_pid {
            open_panels(&body, &tr, pid, 3, output, ctx);
        }
    }
    util::append(parent, &tbl);
}

/// **This device**: this tab, whose id is the one another screen compares, and
/// inside the desktop, the desktop app's own peer.
fn render_this_device(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("sysoverview.card_device", &[]));
    card.set_attribute("data-key", "pc-sysoverview.card_device").ok();
    let rows: Vec<&KnownPeer> = output.known_peers.iter().filter(|k| k.group == RowGroup::ThisDevice).collect();
    // The FULL id, copyable: it is what a person reads out to the other side
    // when they check who they are about to share with (Q7).
    //
    // ⛔ **Inside the desktop the id to compare is the DESKTOP's** (11-30 (i)).
    // Another device connects to the desktop's own peer, never to this window, so
    // that is the id on the other screen; this window is a peer of its own that
    // only talks to the desktop, and says so second.
    match rows.first() {
        Some(desktop) => {
            util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.this_desktop", &[])));
            util::append(&card, &components::copy_code(ctx, &desktop.remote_pid, None));
            util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.this_window", &[])));
            util::append(&card, &components::copy_code(ctx, &output.bound_peer.peer_id, None));
            rows_table(&card, &rows, output, ctx);
        }
        None => {
            util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.this_tab", &[("kind", &output.bound_peer.kind.display_label())])));
            util::append(&card, &components::copy_code(ctx, &output.bound_peer.peer_id, None));
        }
    }
    util::append(parent, &card);
}

/// One group of known rows (Known peers, Not named yet). Hidden when empty. People
/// are sorted by the name given, so one person's peers sit together.
fn render_group(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx, title_key: &str, keep: impl Fn(&RowGroup) -> bool) {
    let mut rows: Vec<&KnownPeer> = output.known_peers.iter().filter(|k| keep(&k.group)).collect();
    if rows.is_empty() {
        return;
    }
    rows.sort_by_key(|k| k.display.to_lowercase());
    let card = components::card(&crate::i18n::t(title_key, &[]));
    card.set_attribute("data-key", &format!("pc-{title_key}")).ok();
    rows_table(&card, &rows, output, ctx);
    util::append(parent, &card);
}

/// **Setup — how other devices reach this one** (§3, §7.7): adding a
/// rendezvous node, and the pairing code. Open until a route works; the open
/// state is the model's, so a repaint never folds it under a form. The node
/// LIST is not in here (it is drawn above, whenever there is one), so folded
/// Setup needs no summary line: the node in use is the row marked *in use*.
fn render_setup(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let header = components::collapsible_header(ctx, &crate::i18n::t("peerconn.setup", &[]), output.setup_open, "setup_toggle");
    header.set_attribute("data-field", "setup-toggle").ok();
    header.set_attribute("data-key", "pc-setup-toggle").ok();
    util::append(parent, &header);
    if !output.setup_open {
        return;
    }
    render_add_node(parent, output, ctx);
    render_pairing_qr(parent, output, ctx);
}

/// What became of the last Connect press — in-flight, failed (with the reason),
/// or connected (naming who answered). Rendered inside the Connect card, next to
/// the button that caused it.
///
/// This is the fix for the reported bug, and the failure it closes was silence
/// in BOTH directions: a failed dial reported only to the Event Log window and
/// a `tracing::error!`, and a *successful* dial reported nowhere the user was
/// looking. Pressing Connect and being told nothing is indistinguishable from a
/// dead button (D13).
fn render_connect_outcome(card: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    use crate::adapters::runtime::connect_attempt::ConnectOutcome;
    let Some((addr, outcome)) = &output.last_attempt else {
        return;
    };
    // Pressed in another Peer Connections window: it reports there (`B-262`).
    if !ctx.connect_attempt.owner.shown_in(ctx.window_id) {
        return;
    }
    // Pressed as a row's Reconnect: that row says it (`render_row_dial`, S10).
    if output.last_attempt_row.is_some() {
        return;
    }
    let line = match outcome {
        ConnectOutcome::Dialing => {
            components::loading(&crate::i18n::t("peerconn.connect_dialing", &[("addr", addr)]))
        }
        // The reason travels verbatim from the connect future — "couldn't
        // connect" without a cause leaves the user exactly as stuck.
        ConnectOutcome::Failed(reason) => components::error(&crate::i18n::t(
            "peerconn.connect_failed",
            &[("addr", addr), ("reason", reason)],
        )),
        ConnectOutcome::Connected(remote) => components::success(&crate::i18n::t(
            "peerconn.connect_ok",
            &[("peer", remote)],
        )),
        ConnectOutcome::SomeoneElse { expected, answered } => someone_else(output, addr, expected, answered),
    };
    util::append(card, &line);
}

/// A Reconnect reached the address and a different peer answered. Said with
/// both peers' labels, never a full key (`REFERENCE-CONNECTIONS-UI` §7.1), and
/// with the one thing to do about it.
fn someone_else(output: &PeerConnectionsOutput, addr: &str, expected: &str, answered: &str) -> Element {
    let label = |pid: &str| {
        output
            .known_peers
            .iter()
            .find(|k| k.remote_pid == pid)
            .map(|k| k.display.clone())
            .unwrap_or_else(|| crate::base::ids::short_pid(pid))
    };
    components::notice(&crate::i18n::t(
        "peerconn.connect_someone_else",
        &[("addr", addr), ("expected", &label(expected)), ("answered", &label(answered))],
    ))
}

/// A row's Reach (`REFERENCE-CONNECTIONS-UI` §4): the chip, and under it what
/// a person needs next — that the other side must be trying too, or why the
/// last try failed — and, while not connected, what that try saw.
/// ⭐ **What the peer is, by what it serves** (`REFERENCE-CONNECTIONS-UI` §3b): a mark for its class, then what
/// it offers. Nothing until its roster has been read: never a guessed class.
fn render_row_capability(wrap: &Element, kp: &KnownPeer) {
    use crate::adapters::connectivity::peer_rosters::{PeerClass, Roster};
    let Some(roster) = &kp.capability else { return };
    let cell = util::create_element("div");
    cell.set_attribute("data-field", "row-capability").ok();
    match roster {
        Roster::Known(c) => {
            let (label, word) = match c.class {
                PeerClass::Native => (crate::i18n::t("peerconn.class_native", &[]), "native"),
                PeerClass::Browser => (crate::i18n::t("peerconn.class_browser", &[]), "browser"),
            };
            util::append(&cell, &components::state_mark(&label, word));
            let offers: Vec<String> = [
                (c.disk, "peerconn.offers_disk"),
                (c.terminal, "peerconn.offers_terminal"),
                (c.builds, "peerconn.offers_builds"),
                (c.meeting_point, "peerconn.offers_meeting_point"),
                (c.keeps_folders, "peerconn.offers_keeps_folders"),
            ]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, key)| crate::i18n::t(key, &[]))
            .collect();
            let line = match c.class {
                PeerClass::Native if offers.is_empty() => crate::i18n::t("peerconn.native_keeps", &[]),
                PeerClass::Native => {
                    crate::i18n::t("peerconn.native_offers", &[("offers", &offers.join(" · "))]) // i18n-ignore — a separator
                }
                PeerClass::Browser => crate::i18n::t("peerconn.browser_comes_and_goes", &[]),
            };
            util::append(&cell, &components::hint_line(&line));
        }
        Roster::NotKnown(_) => {
            util::append(&cell, &components::hint_line(&crate::i18n::t("peerconn.serves_not_known", &[])));
        }
    }
    util::append(wrap, &cell);
}

fn render_row_reach(wrap: &Element, kp: &KnownPeer) {
    use crate::shell::views::peer_connections::output::RowReach;
    match kp.reach {
        RowReach::Live(d) => {
            let state = ConnState::from_display(d).unwrap_or(ConnState::NotYet);
            util::append(wrap, &components::conn_chip(state));
        }
        RowReach::Trying => {
            util::append(wrap, &components::conn_chip(ConnState::Connecting));
            // ⭐ The rule nothing on screen had ever said: a meet needs BOTH
            // sides at the mailbox in the same two minutes (`reach_window`).
            util::append(wrap, &components::hint_line(&crate::i18n::t("peerconn.trying", &[])));
        }
        RowReach::CantConnect(v) => {
            util::append(wrap, &components::conn_chip(ConnState::CantConnect));
            if let Some(key) = v.message_key() {
                util::append(wrap, &components::hint_line(&crate::i18n::t(key, &[])));
            }
        }
        RowReach::NotYet => util::append(wrap, &components::conn_chip(ConnState::NotYet)),
    }
    if let Some(a) = &kp.last_attempt {
        let ours = a.ours_label();
        let theirs = a.theirs_received.map_or_else(|| "?".to_string(), |n| n.to_string()); // i18n-ignore — a count
        let line = match a.answered {
            _ if a.established => crate::i18n::t("peerconn.last_try_connected", &[("ours", &ours)]),
            Some(true) => crate::i18n::t("peerconn.last_try_answered", &[("theirs", &theirs), ("ours", &ours)]),
            Some(false) => crate::i18n::t("peerconn.last_try_unanswered", &[("ours", &ours)]),
            None => crate::i18n::t("peerconn.last_try_unknown", &[("ours", &ours)]),
        };
        // ⭐ With the time it first ended this way, so the line outlasts the
        // flash of a Reconnect and says how long it has been so (12-19).
        let el = components::hint_line(&at_time(a.since_ms, &line));
        el.set_attribute("data-field", "row-last-try").ok();
        util::append(wrap, &el);
    }
}

/// `line`, after the local time `ms` (*14:02 · …*) — or alone with no time.
fn at_time(ms: u64, line: &str) -> String {
    if ms == 0 {
        return line.to_string();
    }
    format!("{} · {line}", util::local_when(ms)) // i18n-ignore — a time and a separator
}

/// ⭐ A *Reconnect* pressed on THIS row by address: what it is doing or did,
/// on the row (S10) and with its time, never only in the Connect card three
/// groups up. A different peer answering is said in the Peer cell
/// ([`someone_else`]).
fn render_row_dial(wrap: &Element, kp: &KnownPeer, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    use crate::adapters::runtime::connect_attempt::ConnectOutcome;
    if output.last_attempt_row.as_deref() != Some(kp.remote_pid.as_str()) || !ctx.connect_attempt.owner.shown_in(ctx.window_id) {
        return;
    }
    let Some((addr, outcome)) = &output.last_attempt else { return };
    let when = output.last_attempt_at;
    let el = match outcome {
        ConnectOutcome::Dialing => components::loading(&at_time(when, &crate::i18n::t("peerconn.connect_dialing", &[("addr", addr)]))),
        ConnectOutcome::Failed(reason) => {
            components::error(&at_time(when, &crate::i18n::t("peerconn.connect_failed", &[("addr", addr), ("reason", reason)])))
        }
        ConnectOutcome::Connected(_) => {
            components::success(&at_time(when, &crate::i18n::t("peerconn.connect_ok", &[("peer", &kp.display)])))
        }
        ConnectOutcome::SomeoneElse { .. } => return,
    };
    el.set_attribute("data-field", "row-dial").ok();
    util::append(wrap, &el);
}

/// Where the last *Find peers here* press has got to, beside the button.
fn render_find_outcome(card: &Element, output: &PeerConnectionsOutput) {
    use crate::shell::views::peer_connections::model::FindPeers;
    let Some(find) = &output.find else {
        return;
    };
    let line = match find {
        FindPeers::Adding { addr } => {
            components::loading(&crate::i18n::t("peerconn.connect_dialing", &[("addr", addr)]))
        }
        FindPeers::Switching { addr, .. } => {
            components::loading(&crate::i18n::t("peerconn.find_switching", &[("addr", addr)]))
        }
        FindPeers::Meeting { addr, .. } => {
            components::success(&crate::i18n::t("peerconn.find_meeting", &[("addr", addr)]))
        }
        FindPeers::Failed { addr, reason } => components::error(&crate::i18n::t(
            "peerconn.find_failed",
            &[("addr", addr), ("reason", reason)],
        )),
        // Over, and nothing more to do: one line, the end and the standing fact.
        FindPeers::Ended { addr } => components::success(&format!(
            "{} {}",
            crate::i18n::t("peerconn.find_ended", &[]),
            crate::i18n::t("peerconn.find_ready", &[("addr", addr)]),
        )),
        FindPeers::Ready { addr } => {
            components::hint_line(&crate::i18n::t("peerconn.find_ready", &[("addr", addr)]))
        }
    };
    line.set_attribute("data-field", "find-status").ok();
    util::append(card, &line);
    // ⭐ And what that node serves, once it is a row (operator 12-19: Find peers
    // here should *"attempt to see what's available there"* — the asking is
    // automatic since `B-411`; this is the showing).
    let addr = match find {
        FindPeers::Switching { addr, .. } | FindPeers::Meeting { addr, .. } | FindPeers::Ended { addr } | FindPeers::Ready { addr } => addr,
        FindPeers::Adding { .. } | FindPeers::Failed { .. } => return,
    };
    if let Some(node) = output.connectors.iter().find(|c| &c.node_addr == addr) {
        let serves = node_serves_cell(&node.serves);
        serves.set_attribute("data-field", "find-serves").ok();
        util::append(card, &serves);
    }
}

/// The rows of one group, as a table (S7): Peer · Status · Address · acts.
/// Status is Reach's chip from the kernel's read-model (S4), with §5's
/// *sees nothing yet* beneath it when that is true.
fn rows_table(card: &Element, rows: &[&KnownPeer], output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let (tbl, body) = components::table(&[
        &crate::i18n::t("label.peer", &[]),
        &crate::i18n::t("label.status", &[]),
        &crate::i18n::t("label.address", &[]),
        "",
    ]);

    for kp in rows.iter().copied() {
        // Live status chip (S4), from the one §4c vocabulary. Unknown → a quiet
        // dash (we've paired but have no current signal), not a misleading
        // "connecting".
        let status_cell = {
            let wrap = util::create_element("div");
            wrap.set_attribute("data-field", "row-reach").ok();
            render_row_reach(&wrap, kp);
            render_row_dial(&wrap, kp, output, ctx);
            // §5's words for a peer connected to this desktop with nothing
            // shared with it — the same words the Requests use.
            if kp.sees_nothing {
                util::append(&wrap, &components::hint_line(&crate::i18n::t("peerconn.sees_nothing_yet", &[])));
            }
            if kp.by_address_only {
                util::append(&wrap, &components::hint_line(&crate::i18n::t("peerconn.by_address_only", &[])));
            }
            components::td(&wrap)
        };

        let addr_cell = if kp.addr.is_empty() {
            components::td_text("—")
        } else {
            components::td_text(&kp.addr)
        };

        // **The device's peer id, copyable.** The Device column showed only a
        // friendly name ("system-backend"), so the table listing *the peers you
        // can send a file to* could not answer "which peer is this" or "get it
        // onto the other machine" — on the surface that raises both questions.
        // A peer id is the one string every pairing, meet and offer is keyed
        // on, and it was on screen nowhere you could select it.
        let device_cell = {
            let wrap = util::create_element("div");
            let name = util::create_element("div");
            util::set_text(&name, &kp.display);
            util::append(&wrap, &name);
            render_row_capability(&wrap, kp);
            util::append(&wrap, &components::copy_code(ctx, &kp.remote_pid, None));
            // A Reconnect pressed on this row that reached someone else says so
            // HERE, where it was pressed; the row stays (`DialPlan`).
            if let Some((addr, crate::adapters::runtime::connect_attempt::ConnectOutcome::SomeoneElse {
                expected,
                answered,
            })) = &output.last_attempt
            {
                if expected == &kp.remote_pid && ctx.connect_attempt.owner.shown_in(ctx.window_id) {
                    util::append(&wrap, &someone_else(output, addr, expected, answered));
                }
            }
            components::td(&wrap)
        };

        // Actions: Reconnect on EVERY row with a way to reach it, connected
        // too — a fresh link is what a person asks for when a live one looks
        // wrong, and hiding it there left no way to (operator 12-19: *"there's
        // no reconnect button when they're connected"*). By address it evicts
        // this peer's pooled link and dials (`DialPlan`); met over WebRTC it
        // evicts (`fresh`) and opens two minutes of trying.
        let action_cell = {
            let wrap = util::create_element("div");
            wrap.set_attribute("style", "display:flex;gap:6px").ok();
            let connected = kp.reach.is_connected();
            if !kp.addr.is_empty() {
                let btn = components::button_action(
                    ctx,
                    &crate::i18n::t("peers.reconnect", &[]),
                    components::ButtonKind::Secondary,
                    Action::ConnectPeer {
                        peer_id: output.bound_peer.peer_id.clone(),
                        addr: kp.addr.clone(),
                        expect: Some(kp.remote_pid.clone()),
                    },
                );
                // This window pressed: the dial reports here (`B-262`).
                let (owner, wid) = (ctx.connect_attempt.owner.clone(), ctx.window_id);
                ctx.listen(&btn, "click", move |_| owner.claim(wid));
                btn.set_attribute("data-field", "row-reconnect").ok();
                util::append(&wrap, &btn);
            } else {
                // No address to dial — a peer met and reached over WebRTC.
                // Nothing tries it in the background any more (`reach_window`,
                // B-272), so this is how a person asks: two minutes of trying.
                let btn = components::button_action(
                    ctx,
                    &crate::i18n::t("peers.reconnect", &[]),
                    components::ButtonKind::Secondary,
                    Action::ReachPeer {
                        local: output.bound_peer.peer_id.clone(),
                        remote: kp.remote_pid.clone(),
                        fresh: connected,
                    },
                );
                btn.set_attribute("data-field", "row-reconnect").ok();
                util::append(&wrap, &btn);
            }
            // Forget on every REMEMBERED row — a remembered link can read a
            // stale "Connected" (no liveness probe for arbitrary peers), so the
            // operator must be able to clear those too. Forget only drops the
            // remembered entry; it doesn't sever a live transport.
            //
            // Omitted on a metadata-derived row (the auto-provisioned system
            // backend): there is no registry entry to drop, so the click would
            // remove nothing and the row would stay — a visible no-op, which is
            // the same disease as the silent Connect this window just fixed.
            // Name… and Share… on every row but this device's own: a name is
            // how a peer becomes a person (§2), and Share… asks for one first
            // when there is none (Q7).
            if kp.group != RowGroup::ThisDevice {
                let name = components::button_value(ctx, &crate::i18n::t("peerconn.name", &[]), components::ButtonKind::Secondary, "name_open", &kp.remote_pid);
                name.set_attribute("data-field", "row-name").ok();
                util::append(&wrap, &name);
                let share = components::button_value(ctx, &crate::i18n::t("peerconn.share", &[]), components::ButtonKind::Secondary, "share_open", &kp.remote_pid);
                share.set_attribute("data-field", "row-share").ok();
                util::append(&wrap, &share);
            }
            // ⭐ The same one button a Request carries, on any row whose peer has connected to a
            // native peer this app manages (operator 12-15 (b)).
            // ⭐ Once B says it gave full access (its marker), the row says so — B's word, never this
            // window's memory of the press (AUDIT-2026-12-17-a).
            if let Some(host) = &kp.full_access_host {
                let value = format!("{host}\u{1f}{}", kp.remote_pid);
                if kp.full_access_held {
                    let held = components::state_mark(&crate::i18n::t("peerconn.full_access_held", &[]), "full-access");
                    held.set_attribute("data-field", "row-full-access-held").ok();
                    util::append(&wrap, &held);
                    // Taken back from the Full access card, the one list of who holds it.
                } else {
                    let full = components::button_value(
                        ctx,
                        &crate::i18n::t("peerconn.full_access", &[]),
                        components::ButtonKind::Secondary,
                        "full_access",
                        &value,
                    );
                    full.set_attribute("data-field", "row-full-access").ok();
                    let hint = if kp.full_access_terminal { "peerconn.full_access_hint" } else { "peerconn.full_access_hint_no_terminal" };
                    full.set_attribute("title", &crate::i18n::t(hint, &[])).ok();
                    util::append(&wrap, &full);
                }
            }
            // *Forget…* asks under the row first, saying what it drops and what
            // it keeps (`forget_body`); the drop is that question's button.
            if kp.forgettable {
                let btn = components::button_value(
                    ctx,
                    &crate::i18n::t("peerconn.forget_open", &[]),
                    components::ButtonKind::Secondary,
                    "forget_ask",
                    &kp.remote_pid,
                );
                btn.set_attribute("data-field", "row-forget").ok();
                util::append(&wrap, &btn);
            }
            components::td(&wrap)
        };

        let tr = components::tr(vec![device_cell, status_cell, addr_cell, action_cell]);
        // Keyed: the rows sort by name, and a peer named or forgotten above must
        // not hand this row's Forget to the next one (`B-270`). The address too,
        // for a row known by its address alone.
        tr.set_attribute("data-key", &format!("peer-{}|{}", kp.remote_pid, kp.addr)).ok();
        util::append(&body, &tr);
        open_panels(&body, &tr, &kp.remote_pid, 4, output, ctx);
    }
    util::append(card, &tbl);
}

/// Outbound primary: dial a device by address, or scan its QR to fill the
/// address in. One bounded card (S2) — this is what the old free-floating
/// "Connect to Address" + scanner become.
fn render_connect(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("peers.connect_device", &[]));
    card.set_attribute("data-key", "pc-peers.connect_device").ok();

    // Draft-tracked atom (S8): typing lands in `ctx.drafts`, so an unrelated
    // repaint (e.g. a connection-health change) rebuilds the field with the
    // typed value intact — the mechanism the fresh-connect "typed it, hit
    // Connect, nothing" bug demanded (`BUGLOG-2026-07-14` B3/B4), now via the
    // one shared input instead of a bespoke per-keystroke listener.
    let input = components::text_input(
        ctx,
        ADDRESS_FIELD,
        &output.address_input_initial,
        "ws://192.168.1.10:4041",
    );
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.address", &[]), "", &input),
    );

    let btn = components::button_el(&crate::i18n::t("btn.connect", &[]), components::ButtonKind::Primary);
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        // (No `window_id` needed any more — the press no longer fires a
        // `clear_address` WindowEvent; see the click handler.)
        let drafts = ctx.drafts.clone();
        let initial = output.address_input_initial.clone();
        let from_pid = output.bound_peer.peer_id.clone();
        let (owner, wid) = (ctx.connect_attempt.owner.clone(), ctx.window_id);
        ctx.listen(&btn, "click", move |_| {
            // Submit-time read: the draft when the user typed (or scanned),
            // else the render's initial (the untouched suggestion).
            let addr = drafts
                .borrow()
                .get(ADDRESS_FIELD)
                .cloned()
                .unwrap_or_else(|| initial.clone());
            if !addr.is_empty() {
                // The address STAYS in the box. It used to be consumed here, in
                // the click handler — i.e. before the dial had produced any
                // result — so a failed connect silently ate what the user had
                // typed and left them retyping an address they could no longer
                // see. The outcome line below reports what happened to it; the
                // user clears the field when they're done with it, not us.
                owner.claim(wid);
                actions.push(Action::ConnectPeer { peer_id: from_pid.clone(), addr, expect: None });
                rp();
            }
        });
    }

    // **Find peers here** — the same address, used as a meeting point. What
    // used to be five steps across three cards (connect, add the address again
    // as a rendezvous node, choose it, scroll to Meet, pick Lobby, press Meet).
    let find = components::button_el(
        &crate::i18n::t("peerconn.find_peers", &[]),
        components::ButtonKind::Secondary,
    );
    find.set_attribute("data-field", "find-peers").ok();
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let drafts = ctx.drafts.clone();
        let initial = output.address_input_initial.clone();
        let wid = output.window_id;
        ctx.listen(&find, "click", move |_| {
            let addr = drafts
                .borrow()
                .get(ADDRESS_FIELD)
                .cloned()
                .unwrap_or_else(|| initial.clone());
            // Dispatched even when empty: the add refuses an empty address with
            // a sentence, and a silently ignored press is a dead button.
            actions.push(Action::WindowEvent {
                window_id: wid,
                event: "find_peers".to_string(),
                value: addr,
            });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &btn);
    util::append(&row, &find);
    util::append(&card, &row);

    // What the second button does, said once where it is pressed — including
    // that the other side sees this device, because a lobby is public to
    // anyone at that node.
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("peerconn.find_hint", &[]));
    util::append(&card, &hint);

    // What happened to the last press. Without this the action was silent in
    // both directions — a failure showed nothing, and a success whose row the
    // user wasn't watching also showed nothing (D13, the reported bug).
    render_connect_outcome(&card, output, ctx);
    render_find_outcome(&card, output);

    // Scan a device's QR to populate the address (outbound: I scan them).
    render_scan_qr(&card, ctx);

    util::append(parent, &card);
}

/// The QR *scanner* — a lazy-on-open disclosure that fills the address input in
/// the same card when it decodes a code. (Advertising *our* QR is the inbound
/// job — [`render_pairing_qr`].)
///
/// ⭐ **The scanner outlives the render (`B-270`).** Its body is a kept container
/// (`morph::KEEP`): a redraw in place leaves the scanner, its log and a live
/// camera exactly as they are. The [`Scanner`] is held per window in [`SCANNERS`],
/// not in the section's closures (freed on every redraw), and dropping it stops
/// the camera: on closing the disclosure, on closing the window, and when a
/// teardown took its container away.
fn render_scan_qr(card: &Element, ctx: &DomCtx) {
    let (scan_details, scan_container) =
        components::disclosure(&crate::i18n::t("peers.scan_qr", &[]));
    scan_details.set_attribute("data-key", "qr-scan").ok();
    scan_container.set_attribute("data-key", "qr-scan-body").ok();
    scan_container.set_attribute("data-field", "qr-scan-body").ok();
    scan_container.set_attribute(morph::KEEP, "").ok();

    // A teardown (`?morph=0`) cleared the section before this render: the
    // scanner's container is gone, so is the scanner.
    let wid = ctx.window_id;
    let orphaned = SCANNERS.with(|s| s.borrow().get(&wid).is_some_and(|(c, _)| !c.is_connected()));
    if orphaned {
        retire_window_scanner(wid);
    }

    // Our QR payload is `{ws_addr}|{peer_id}`; take the address (before the
    // first '|') and drop it into the connect input in this card. Write the
    // draft too — the input's value is rebuilt FROM `ctx.drafts` and Connect
    // submits from it, so a DOM-only fill would vanish on the next repaint.
    let on_scan: std::rc::Rc<dyn Fn(String)> = {
        let root = card.clone();
        let drafts = ctx.drafts.clone();
        std::rc::Rc::new(move |scanned: String| {
            let addr = scanned.split('|').next().unwrap_or(&scanned).trim();
            if addr.is_empty() {
                return;
            }
            drafts
                .borrow_mut()
                .insert(ADDRESS_FIELD.to_string(), addr.to_string());
            // The live card: the scanner outlives the render that built this one.
            if let Ok(Some(el)) = morph::live(&root).query_selector("[data-field='address']") {
                if let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() {
                    input.set_value(addr);
                }
            }
        })
    };
    ctx.listen(&scan_details, "toggle", move |e| {
        let Some(details) = e.current_target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
        let Ok(Some(container)) = details.query_selector("[data-field='qr-scan-body']") else { return };
        if !details.has_attribute("open") {
            // Closed: the camera goes off, and the next open starts clean.
            retire_window_scanner(wid);
            util::clear_children(&container);
            return;
        }
        let held = SCANNERS.with(|s| s.borrow().get(&wid).is_some_and(|(c, _)| *c == container));
        if !held {
            let scanner = crate::shell::dom::scanner::create_scanner(&container, on_scan.clone());
            let replaced = SCANNERS.with(|s| s.borrow_mut().insert(wid, (container, scanner)));
            drop(replaced);
        }
    });
    util::append(card, &scan_details);
}

thread_local! {
    /// Each window's QR scanner, with the container it was built in.
    static SCANNERS: std::cell::RefCell<std::collections::HashMap<crate::shell::windowing::window::WindowId, (Element, crate::shell::dom::scanner::Scanner)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A window closed, or its scanner was put away: drop the scanner, which
/// stops its camera. Called where the renderer drops a closed window's section.
pub fn retire_window_scanner(id: crate::shell::windowing::window::WindowId) {
    let gone = SCANNERS.with(|s| s.borrow_mut().remove(&id));
    drop(gone);
}

/// Inbound: advertise *this* backend's pairing target so another device can
/// scan it. Lazy-generated on open (QR build is the window's dominant cost) and
/// only shown when there's a listener here to advertise.
fn render_pairing_qr(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let Some(payload) = output.qr_payload.clone() else {
        return;
    };
    let card = components::card(&crate::i18n::t("peers.pair_qr", &[]));
    card.set_attribute("data-key", "pc-peers.pair_qr").ok();

    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("peers.scan_hint", &[]));
    util::append(&card, &hint);

    let (qr_details, qr_content) = components::disclosure(&crate::i18n::t("peers.show_qr", &[]));
    // Built on open and KEPT (`morph::KEEP`, `B-270`): a redraw in place leaves
    // the code on screen. The payload is in the key, so a new address replaces
    // the disclosure rather than leaving the old code showing.
    qr_details.set_attribute("data-key", &format!("pair-qr-{payload}")).ok();
    qr_content.set_attribute("data-key", "pair-qr-body").ok();
    qr_content.set_attribute("data-field", "pair-qr-body").ok();
    qr_content.set_attribute(morph::KEEP, "").ok();
    {
        ctx.listen(&qr_details, "toggle", move |e| {
            // The live disclosure from the event; filled once, and the fill is kept.
            let Some(details) = e.current_target().and_then(|t| t.dyn_into::<Element>().ok()) else { return };
            let Ok(Some(content)) = details.query_selector("[data-field='pair-qr-body']") else { return };
            if content.first_child().is_some() {
                return;
            }
            let svg = generate_qr_svg(&payload);
            content.set_inner_html(&format!(
                "<div style='background:white;display:inline-block;max-width:100%;box-sizing:border-box;\
                 padding:12px;border-radius:4px'>{}</div>\
                 <p style='margin-top:4px;max-width:100%'>\
                 <code style='font-size:11px;word-break:break-all'>{}</code></p>",
                svg,
                util::escape_html(&payload)
            ));
        });
    }
    util::append(&card, &qr_details);

    util::append(parent, &card);
}

/// The localized word for a running meet's mode, plus its input when there is
/// one to show. The mode arrives as the protocol's English tag (`tag` /
/// `secret` / `lobby`) precisely so this can be a locale's own word instead.
fn meet_mode_label(status: &crate::shell::views::peer_connections::output::MeetStatusRow) -> String {
    let key = match status.mode_name.as_str() {
        "secret" => "peerconn.meet_mode_secret",
        "lobby" => "peerconn.meet_mode_lobby",
        _ => "peerconn.meet_mode_tag",
    };
    let word = crate::i18n::t(key, &[]);
    if status.mode_input.is_empty() {
        word
    } else {
        format!("{word} \u{201c}{}\u{201d}", status.mode_input)
    }
}

/// How long the search has left, in the locale's own words.
///
/// The bucketing is [`TimeLeft`]'s and is already done — this places a string
/// and nothing else. **`NotSearching` renders empty rather than "0"**: the
/// caller only reaches here while searching, and a zero is a countdown to
/// nothing, which is the shape this whole line exists to remove.
fn meet_time_left(left: crate::shell::views::peer_connections::output::TimeLeft) -> String {
    use crate::shell::views::peer_connections::output::TimeLeft;
    match left {
        TimeLeft::Minutes(n) => crate::i18n::t("peerconn.meet_time_minutes", &[("n", &n.to_string())]),
        TimeLeft::UnderAMinute => crate::i18n::t("peerconn.meet_time_under_minute", &[]),
        TimeLeft::NotSearching => String::new(),
    }
}

/// **Meet at a name** — the `lobby` / `tag` / `secret` modes
/// (`crate::adapters::connectivity::rendezvous`), the localized surface over the `meet` shell verb.
///
/// One bounded card (S2), the results a table (S7), shared atoms (S8). The
/// section reports its own state throughout — searching, the reason it stopped,
/// and an honest "nobody was there" — because a search whose state you cannot
/// see is a spinner, and a meet writes nothing to the tree that would otherwise
/// show for it.
///
/// The two mode helpers below it are shared by the initial render and the
/// change handler — one mapping each, because two copies drift and the drift is
/// invisible until someone picks a mode and reads a sentence about another one.
fn render_meet(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("peerconn.meet", &[]));
    card.set_attribute("data-key", "pc-peerconn.meet").ok();

    // What a meet is and what it is not, said where the user types a name:
    // rendezvous introduces and never authorizes, a tag is public by design, and
    // a memorable "secret" is a tag in disguise. That is not decoration — it is
    // the difference between a discovery convenience and a gate someone leans on.
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("peerconn.meet_hint", &[]));
    util::append(&card, &hint);

    if !output.meet.has_connector {
        util::append(
            &card,
            &components::empty(&crate::i18n::t("peerconn.meet_needs_connector", &[])),
        );
        util::append(parent, &card);
        return;
    }

    // --- the form ---------------------------------------------------------
    // Unwired select + draft-tracked input: both are read at Meet-click time, so
    // a change can't trigger a rebuild that resets the pick or the typing.
    // **The pick survives a rebuild, the same way typing does.** The selected
    // value was hardcoded to `tag`, so any repaint put the picker back to "A
    // word we agreed on" — and this card repaints constantly, because a running
    // meet marks it dirty on every status change. Choosing Lobby and watching
    // the form quietly revert is the same class of lie as the rest of this
    // arc; drafts is the mechanism `text_input` already uses for exactly it.
    //
    // **`secret` is deliberately not offered here, because it is `tag`.** Both
    // derive the same way from the same input — `derive(mode, input)`, a
    // SHA-256 over a domain string, the mode tag and the bytes you typed — so
    // the node sees 33 opaque bytes either way and *neither* word ever leaves
    // this device. The only difference is which domain the hash lands in, which
    // is invisible to the person choosing. What it is not invisible about is the
    // failure it causes: two people typing the same word under different modes
    // derive different keys, meet nobody, and are told "nobody else was there".
    // The operator read the two options, said they are the same thing, and was
    // right. The Shell keeps `meet secret <phrase>` for anyone talking to a
    // client that uses it; entropy, not the mode, is what makes a name private.
    let offered = [
        ("tag", crate::i18n::t("peerconn.meet_mode_tag", &[])),
        ("lobby", crate::i18n::t("peerconn.meet_mode_lobby", &[])),
    ];
    let chosen_mode = ctx
        .drafts
        .borrow()
        .get(MEET_MODE_FIELD)
        .filter(|m| offered.iter().any(|(v, _)| v == m))
        .cloned()
        .unwrap_or_else(|| "tag".to_string());
    let mode = components::select_el(
        &offered.iter().map(|(v, l)| (*v, l.as_str())).collect::<Vec<_>>(),
        &chosen_mode,
    );
    mode.set_attribute("data-field", MEET_MODE_FIELD).ok();
    util::append(
        &card,
        &components::field(&crate::i18n::t("peerconn.meet_mode", &[]), "", &mode),
    );

    // **What the chosen mode actually does**, updated as the pick changes.
    // Three names in a dropdown are not self-explanatory — "Label (public)" and
    // "Lobby (anyone here)" were reported as indistinguishable, which they are
    // if nothing says that one meets at a word you agree out loud and the other
    // meets at whatever the node itself publishes.
    let mode_note = util::create_element("p");
    mode_note.set_attribute("style", theme::HINT).ok();
    util::set_text(&mode_note, &crate::i18n::t(meet_mode_note_key(&chosen_mode), &[]));
    util::append(&card, &mode_note);

    // The name field, which **Lobby must not show**. Lobby takes no input by
    // construction (its input is the node's own constant), so rendering a box
    // for it invites a value the mode will then refuse — which is exactly what
    // happened: selecting Lobby with a word still in the box answered "lobby
    // takes no input", and the refusal read as the option being broken. You
    // cannot type into a field that is not there, so nothing is silently
    // dropped and `Mode::parse`'s refusal stays as the backstop it is.
    let name = components::text_input(ctx, MEET_INPUT_FIELD, "", "");
    let name_field = components::field(&crate::i18n::t("label.name", &[]), "", &name);
    name_field.set_attribute("style", name_field_style(&chosen_mode)).ok();
    util::append(&card, &name_field);

    {
        // Direct DOM edits on change rather than a repaint: the select is
        // deliberately unwired so that picking a mode cannot rebuild the card
        // and lose what the user has typed. The pick itself is recorded in
        // drafts so it survives the repaints that happen anyway.
        //
        // The select from the event and the note and field through `morph::live`:
        // in a window redrawn in place the ones built here are discarded, and a
        // discarded select reads `""` (`B-270`).
        let note = mode_note.clone();
        let field = name_field.clone();
        let drafts = ctx.drafts.clone();
        ctx.listen(&mode, "change", move |e| {
            let chosen = e
                .current_target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_else(|| "tag".to_string());
            util::set_text(&morph::live(&note), &crate::i18n::t(meet_mode_note_key(&chosen), &[]));
            morph::live(&field).set_attribute("style", name_field_style(&chosen)).ok();
            drafts.borrow_mut().insert(MEET_MODE_FIELD.to_string(), chosen);
        });
    }

    let actions = util::create_element("div");
    actions.set_attribute("style", theme::BTN_ROW).ok();
    let go = components::button_el(
        &crate::i18n::t("peerconn.meet_start", &[]),
        components::ButtonKind::Primary,
    );
    // A probe finds the press by id, never by its (translated) words.
    go.set_attribute("data-field", "meet-start").ok();
    {
        let queue = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let drafts = ctx.drafts.clone();
        let wid = output.window_id;
        let mode_ref = mode.clone();
        ctx.listen(&go, "click", move |_| {
            // The live select: the one built here is discarded by a redraw in
            // place, and a running meet redraws constantly (`B-270`).
            let chosen = morph::live(&mode_ref)
                .dyn_into::<web_sys::HtmlSelectElement>()
                .map(|s| s.value())
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "tag".to_string());
            // Lobby's field is hidden, so whatever is left in its draft is not
            // the user's intent — a word typed before switching modes. Sending
            // it would refuse the press ("lobby takes no input") over a box
            // nobody can see, which is how this read as a broken option.
            let input = if chosen == "lobby" {
                String::new()
            } else {
                drafts.borrow().get(MEET_INPUT_FIELD).cloned().unwrap_or_default()
            };
            // Dispatch even when the input is empty: `Mode::parse` reports what
            // is wrong (a tag with nothing to meet at, a lobby with a stray
            // input) and the notice shows it — a silently ignored press is the
            // dead-button disease.
            queue.push(Action::WindowEvent {
                window_id: wid,
                event: "meet_start".to_string(),
                value: format!("{chosen}\u{1f}{input}"),
            });
            rp();
        });
    }
    util::append(&actions, &go);

    if output.meet.status.as_ref().is_some_and(|s| s.searching) {
        let stop = components::button_el(
            &crate::i18n::t("peerconn.meet_stop", &[]),
            components::ButtonKind::Secondary,
        );
        ctx.on_window_event(&stop, "click", "meet_stop", "");
        util::append(&actions, &stop);
    }
    util::append(&card, &actions);

    // A refused press reports here, next to the button that caused it.
    if let Some(notice) = &output.meet.notice {
        let el = if notice.is_error {
            components::error(&notice.text)
        } else {
            components::success(&notice.text)
        };
        util::append(&card, &el);
    }

    // --- what the search is doing ----------------------------------------
    let Some(status) = &output.meet.status else {
        util::append(parent, &card);
        return;
    };

    if let Some(error) = &status.error {
        util::append(&card, &components::error(error));
    } else if status.searching {
        let line = util::create_element("p");
        line.set_attribute("style", theme::HINT).ok();
        util::set_text(
            &line,
            &crate::i18n::t(
                "peerconn.meet_searching",
                &[
                    ("mode", &meet_mode_label(status)),
                    ("node", &output.meet.node_short),
                    ("left", &meet_time_left(status.time_left)),
                ],
            ),
        );
        util::append(&card, &line);
    }

    if status.found.is_empty() {
        if !status.searching && status.error.is_none() {
            util::append(&card, &components::empty(&crate::i18n::t("peerconn.meet_none", &[])));
        }
        util::append(parent, &card);
        return;
    }

    let (table, tbody) = components::table(&[
        &crate::i18n::t("peerconn.meet_found_col", &[]),
        "",
    ]);
    // Tagged so a gate reads WHO was found, not any peer id the window happens
    // to show (its own, the node's).
    table.set_attribute("data-field", "meet-found").ok();
    for found in &status.found {
        // A short id, and the full one behind Copy: this is the value the user
        // hands to another device, and a truncated id is not one. Never the
        // full key as text (`REFERENCE-CONNECTIONS-UI` §7.1).
        //
        // No *unverified claim* column any more (operator, 11-30 (f): it meant
        // nothing to a person, and nothing could be done about it). The id is
        // checked at the handshake whichever way it arrived; that is the code's
        // concern, not a word on the screen (§8).
        let id_cell = {
            let wrap = util::create_element("div");
            let name = util::create_element("div");
            util::set_text(&name, &found.short_pid);
            util::append(&wrap, &name);
            util::append(&wrap, &components::copy_code(ctx, &found.peer_id, None));
            components::td(&wrap)
        };
        let action = if found.remembered {
            components::td_text(&crate::i18n::t("peerconn.meet_remembered", &[]))
        } else {
            let btn = components::button_el(
                &crate::i18n::t("peerconn.meet_remember", &[]),
                components::ButtonKind::Secondary,
            );
            ctx.on_window_event(&btn, "click", "meet_remember", &found.peer_id);
            components::td(&btn)
        };
        let tr = components::tr(vec![id_cell, action]);
        // Keyed: a running meet adds rows as it finds people (`B-270`).
        tr.set_attribute("data-key", &format!("found-{}", found.peer_id)).ok();
        util::append(&tbody, &tr);
    }
    util::append(&card, &table);
    // The one thing a person must know about this table: finding is not
    // connecting, and where the next step is.
    util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.meet_found_hint", &[])));

    util::append(parent, &card);
}

/// **Rendezvous nodes** — the nodes this peer may meet through, and which one
/// is in force.
///
/// Same four operations as the `connector` shell verb (add / use / rm / check),
/// driving the same [`crate::adapters::connectivity::connectors`] functions: one model, two surfaces.
/// The rows are a table (S7 — repeated records), the whole thing one bounded
/// card (S2), and the actions are the shared button atoms (S8).
///
/// # "Connector" is the code's word, not the screen's
///
/// The module, the shell verb, the tree path and the entity type all still say
/// *connector*, and renaming those is a data migration for no gain. What the
/// operator sees is *rendezvous node*, which is the same word System Overview
/// already uses for the switch on the other side of the same relationship: a
/// desktop **offers** rendezvous, a browser **picks** one. "Connector" named
/// neither end of that and was reported, correctly, as meaning nothing.
fn render_connectors(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("peerconn.connectors", &[]));
    card.set_attribute("data-key", "pc-peerconn.connectors").ok();
    // Drawn only when there is a row (`render`): an empty list is Setup's
    // business, where the adding is.
    {
        let (table, tbody) = components::table(&[
            &crate::i18n::t("label.peer_id", &[]),
            &crate::i18n::t("label.address", &[]),
            &crate::i18n::t("label.label", &[]),
            &crate::i18n::t("peerconn.node_serves", &[]),
            "",
        ]);
        for c in &output.connectors {
            use crate::shell::views::peer_connections::output::ConnectorSource;
            // Not a stored row: from a link, or a deleted row this session still uses.
            let from_link = c.source != ConnectorSource::Registry;

            // `●` marks the selection — the same glyph `connector ls` prints,
            // so the two surfaces read identically. The text label rides
            // alongside it rather than relying on the glyph alone.
            let id_cell = if c.selected {
                components::td_text(&format!(
                    "\u{25cf} {}  ({})",
                    c.short_pid,
                    crate::i18n::t("peerconn.connector_in_use", &[])
                ))
            } else {
                components::td_text(&c.short_pid)
            };

            // A session row's "label" is where it came from, because it has no
            // label — nobody named it, and leaving the cell blank next to a row
            // marked *in use* invites the question this answers.
            let label_cell = if c.source == ConnectorSource::Deleted {
                components::td_text(&crate::i18n::t("peerconn.connector_deleted_in_use", &[]))
            } else if from_link {
                components::td_text(&crate::i18n::t("peerconn.connector_from_link", &[]))
            } else {
                components::td_text(&c.label)
            };

            let actions = util::create_element("div");
            actions.set_attribute("style", theme::BTN_ROW).ok();
            // Use / Delete are **omitted on a session row**, not disabled:
            // there is no stored row to reselect or remove, so both would be
            // visible no-ops — the dead-button disease this window has now
            // fixed twice. `Check` stays, because asking a node what it serves
            // is a question about the node and not about the row.
            if !c.selected && !from_link {
                let use_btn = components::button_el(
                    &crate::i18n::t("peerconn.connector_use", &[]),
                    components::ButtonKind::Primary,
                );
                ctx.on_window_event(&use_btn, "click", "connector_use", &c.node_peer_id);
                util::append(&actions, &use_btn);
            }
            // `Check` asks the node what it actually serves — the lobby constant
            // especially, which a peer must not assume (a node may override it,
            // and deriving from the default then meets nobody, silently).
            let check_btn = components::button_el(
                &crate::i18n::t("peerconn.connector_check", &[]),
                components::ButtonKind::Secondary,
            );
            ctx.on_window_event(&check_btn, "click", "connector_check", &c.node_peer_id);
            util::append(&actions, &check_btn);

            // ⭐ Edit, under the row (S10): the typed half — address, label,
            // reflectors, relay. Omitted on a session row like Delete: there is
            // no stored row to save over.
            if !from_link {
                let edit_btn = components::button_el(&crate::i18n::t("btn.edit", &[]), components::ButtonKind::Secondary);
                edit_btn.set_attribute("data-field", "node-edit").ok();
                ctx.on_window_event(&edit_btn, "click", "node_edit_open", &c.node_peer_id);
                util::append(&actions, &edit_btn);
                let rm_btn = components::button_el(
                    &crate::i18n::t("btn.delete", &[]),
                    components::ButtonKind::Destructive,
                );
                ctx.on_window_event(&rm_btn, "click", "connector_rm", &c.node_peer_id);
                util::append(&actions, &rm_btn);
            }

            let tr = components::tr(vec![
                id_cell,
                components::td_text(&c.node_addr),
                label_cell,
                components::td(&node_serves_cell(&c.serves)),
                components::td(&actions),
            ]);
            tr.set_attribute("data-key", &format!("node-{}|{}", c.node_peer_id, c.node_addr)).ok();
            util::append(&tbody, &tr);
            if let Some(edit) = output.node_edit.as_ref().filter(|e| e.node_peer_id == c.node_peer_id && !from_link) {
                let title = crate::i18n::t("peerconn.node_edit_title", &[("node", if c.label.is_empty() { &c.short_pid } else { &c.label })]);
                let (row, panel) = components::row_panel(5, &title);
                node_edit_body(&panel, c, edit, output, ctx);
                components::mark_row_open(&tr);
                row.set_attribute("data-key", &format!("node-panel-{}", c.node_peer_id)).ok();
                util::append(&tbody, &row);
            }
        }
        util::append(&card, &table);
    }

    // The outcome of the last Check (or a refused Add/Use). Without it, asking a
    // node what it serves and showing nothing is the dead-button disease Phase
    // 14.5 exists to catch.
    // The selection is durable the moment it is clicked, but the establisher
    // reads it only at Init (`InitParams.webrtc` is Init-only upstream), so the
    // choice is real and not yet in effect. Saying nothing here is what made
    // "I selected it and meet still fails" the expected first experience.
    if output.connector_reload_pending {
        util::append(
            &card,
            &components::notice(&crate::i18n::t("peerconn.connector_reload_pending", &[])),
        );
        // **The notice asks for a reload, so it hands you one.** Everything else
        // in this card acts on the press; this one told the user to go and do
        // something to the browser itself, which is the only instruction in the
        // window that the window would not carry out. It also removes the one
        // way this state is usually left unresolved — the person reads the line,
        // means to reload, and keeps working on a session that is still
        // rendezvousing somewhere else.
        let reload = components::button_el(
            &crate::i18n::t("btn.reload", &[]),
            components::ButtonKind::Secondary,
        );
        ctx.listen(&reload, "click", move |_| {
            // No `let _ = promise` here to worry about: `reload()` returns a
            // Result, not a Promise, so there is no rejecting future to drop
            // (the `unhandledrejection` guard would reload the app anyway,
            // which would be a comedy rather than a bug).
            if let Some(w) = web_sys::window() {
                let _ = w.location().reload();
            }
        });
        util::append(&card, &reload);
    }

    if let Some(notice) = &output.connector_notice {
        let el = if notice.is_error {
            components::error(&notice.text)
        } else {
            components::success(&notice.text)
        };
        util::append(&card, &el);
    }

    util::append(parent, &card);
}

/// **Add a rendezvous node** — Setup's card: what a node is, said where one is
/// picked; the form; and what became of the last Add, under its button.
fn render_add_node(parent: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("peerconn.connector_add", &[]));
    card.set_attribute("data-key", "pc-peerconn.connector-add").ok();
    // What a connector *is*, said where the user picks one: it introduces peers
    // and then gets out of the way. That property is what makes running a
    // community node safe to offer, so it belongs next to the choice rather
    // than in a doc nobody opens.
    util::append(&card, &components::hint_line(&crate::i18n::t("peerconn.connectors_hint", &[])));
    if output.connectors.is_empty() {
        util::append(&card, &components::empty(&crate::i18n::t("peerconn.connector_none", &[])));
    }
    render_add_node_form(&card, output, ctx);
    // An Add's outcome under Add (S10): the list it lands in may not be drawn
    // yet, and Setup is the other side of the screen from it.
    if let Some(notice) = &output.add_notice {
        let el = if notice.is_error { components::error(&notice.text) } else { components::success(&notice.text) };
        util::append(&card, &el);
    }
    util::append(parent, &card);
}

/// ⭐ **What a node serves**, one line each (`connectors::NodeServes`, the same
/// derivation `connector ls` prints): a rendezvous always; each reflector with
/// whose it is — the node's own (learned) or one you typed; a relay you typed,
/// or that there is none. Said because the operator could not tell (12-19).
fn node_serves_cell(serves: &crate::adapters::connectivity::connectors::NodeServes) -> Element {
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "node-serves").ok();
    let line = |text: String| util::append(&wrap, &components::hint_line(&text));
    line(crate::i18n::t("peerconn.serves_rendezvous", &[]));
    for u in &serves.reflectors_learned {
        line(crate::i18n::t("peerconn.serves_reflector_node", &[("uri", u)]));
    }
    for u in &serves.reflectors_typed {
        line(crate::i18n::t("peerconn.serves_reflector_typed", &[("uri", u)]));
    }
    if serves.no_reflector() {
        line(crate::i18n::t("peerconn.serves_no_reflector", &[]));
    }
    for u in &serves.relay {
        line(crate::i18n::t("peerconn.serves_relay", &[("uri", u)]));
    }
    if serves.relay.is_empty() {
        line(crate::i18n::t("peerconn.serves_no_relay", &[]));
    }
    wrap
}

/// A node's **Edit**, under its row (S10): the typed half, starting from what
/// is stored, saved through the same op as Add (`save_node_edit`). What the node
/// advertised is shown, not edited — it is the node's, refreshed on every ask.
fn node_edit_body(
    panel: &Element,
    c: &crate::shell::views::peer_connections::output::ConnectorRow,
    edit: &crate::shell::views::peer_connections::output::NodeEdit,
    output: &PeerConnectionsOutput,
    ctx: &DomCtx,
) {
    panel.set_attribute("data-field", "node-edit-form").ok();
    if let Some(why) = &edit.refused {
        util::append(panel, &components::error(why));
    }
    // Draft ids per node, so a half-typed edit of one node never fills another's.
    let id = |k: &str| format!("node_edit_{k}:{}", c.node_peer_id); // i18n-ignore — a draft key
    // ⭐ **One reflector box, holding what is used** (operator 12-19 (d): two
    // fields, one read-only, *"seems confusing"*): the node's own, then the
    // typed. Saving stores only what is beyond the node's own
    // (`connectors::typed_beyond`), so the node's keep following the node.
    let in_use = c.serves.reflectors_learned.iter().chain(&c.serves.reflectors_typed).cloned().collect::<Vec<_>>().join(" ");
    let ice_help = if c.serves.reflectors_learned.is_empty() {
        crate::i18n::t("peerconn.node_edit_ice_help_none", &[])
    } else {
        crate::i18n::t("peerconn.node_edit_ice_help", &[("own", &c.serves.reflectors_learned.join(" "))])
    };
    let fields: [(String, &str, String, &str); 6] = [
        (id("addr"), "label.address", c.node_addr.clone(), "peerconn.node_addr_help"),
        (id("label"), "label.label", c.label.clone(), ""),
        (id("ice"), "label.ice_servers", in_use, "peerconn.node_edit_ice_help"),
        (id("relay"), "label.relay", c.relay.clone(), "peerconn.relay_help"),
        (id("relay_user"), "label.relay_username", c.relay_username.clone(), ""),
        (id("relay_cred"), "label.relay_credential", c.relay_credential.clone(), "peerconn.relay_secret_help"),
    ];
    for (i, (field, label, initial, help)) in fields.iter().enumerate() {
        let input = components::text_input(ctx, field, initial, "");
        if i == 0 {
            util::refocus_when_attached(&input);
        }
        if field.contains("relay_cred") {
            input.set_attribute("type", "password").ok();
        }
        let help = if *help == "peerconn.node_edit_ice_help" {
            ice_help.clone()
        } else if help.is_empty() {
            String::new()
        } else {
            crate::i18n::t(help, &[])
        };
        util::append(panel, &components::field(&crate::i18n::t(label, &[]), &help, &input));
    }
    let save = components::button_el(&crate::i18n::t("btn.save", &[]), components::ButtonKind::Primary);
    save.set_attribute("data-field", "node-edit-save").ok();
    {
        let (actions, rp, drafts, wid, node) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.drafts.clone(), output.window_id, c.node_peer_id.clone());
        let fields: Vec<(String, String)> = fields.iter().map(|(f, _, initial, _)| (f.clone(), initial.clone())).collect();
        ctx.listen(&save, "click", move |_| {
            // Read, not taken: a refused save keeps what was typed beside its
            // reason; a saved one leaves drafts equal to what was stored.
            let mut parts = vec![node.clone()];
            parts.extend(fields.iter().map(|(f, initial)| drafts.borrow().get(f).cloned().unwrap_or_else(|| initial.clone())));
            actions.push(Action::WindowEvent { window_id: wid, event: "node_edit_save".to_string(), value: parts.join("\u{1f}") });
            rp();
        });
    }
    let cancel = components::button_el(&crate::i18n::t("btn.cancel", &[]), components::ButtonKind::Secondary);
    {
        // Cancel drops the half-typed edit, so the next Edit starts from the row.
        let (actions, rp, drafts, wid) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.drafts.clone(), output.window_id);
        let fields: Vec<String> = fields.iter().map(|(f, ..)| f.clone()).collect();
        ctx.listen(&cancel, "click", move |_| {
            for f in &fields {
                drafts.borrow_mut().remove(f);
            }
            actions.push(Action::WindowEvent { window_id: wid, event: "panel_close".to_string(), value: String::new() });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &save);
    util::append(&row, &cancel);
    util::append(panel, &row);
}

/// The add-a-node form: **two visible fields, and everything else folded away.**
///
/// # What this used to ask for
///
/// Seven fields, all at once, the first of them a mandatory Base58 peer-id. Six
/// of the seven are things a person adding their friend's desktop has no
/// business thinking about, and the mandatory one was the worst: it had to be
/// read off another machine's screen and retyped, which is the transcription
/// error that presents as a *connectivity* failure — and it was being demanded
/// for a value the node hands over the moment we dial it.
///
/// So: **Address**, and a **Label** if you want one. The peer-id moved behind
/// Advanced and changed meaning (see
/// [`ConnectorDraft`](crate::adapters::connectivity::connectors::ConnectorDraft)) — it is now an
/// expectation checked against the dial, which is a thing worth having and a
/// thing the old required field never did.
///
/// Advanced is a `<details>`, not a model-held
/// [`collapsible_header`](components::collapsible_header), and that is the
/// right call here for the reason the atom's own doc gives: this section is
/// closed by default and nobody types into it mid-repaint. The fields inside
/// are draft-tracked all the same, so anything typed there survives a rebuild
/// whether the section is open or not.
fn render_add_node_form(card: &Element, output: &PeerConnectionsOutput, ctx: &DomCtx) {
    // Draft-tracked atoms (S8): typing survives an unrelated repaint, and the
    // values are read at SUBMIT time, so no per-keystroke event churns the tree.
    let addr_input =
        components::text_input(ctx, CONNECTOR_ADDR_FIELD, "", "wss://node.example:9000");
    util::append(
        card,
        &components::field(
            &crate::i18n::t("label.address", &[]),
            &crate::i18n::t("peerconn.node_addr_help", &[]),
            &addr_input,
        ),
    );
    let label_input = components::text_input(ctx, CONNECTOR_LABEL_FIELD, "", "");
    util::append(
        card,
        &components::field(&crate::i18n::t("label.label", &[]), "", &label_input),
    );

    let (advanced, body) = components::disclosure(&crate::i18n::t("peerconn.node_advanced", &[]));
    // The expectation. Optional, and the help says exactly what filling it in
    // buys — "pin this node" is a real thing to want and an empty field is not
    // a degraded version of it.
    let expect_input = components::text_input(ctx, CONNECTOR_EXPECT_FIELD, "", "2K…");
    util::append(
        &body,
        &components::field(
            &crate::i18n::t("label.expected_peer_id", &[]),
            &crate::i18n::t("peerconn.expect_help", &[]),
            &expect_input,
        ),
    );
    // Reflectors. Optional, and the help text says what leaving it empty means —
    // "host candidates only" is a real deployment (a LAN), not a broken one, and
    // the user should not have to guess which they are running.
    let ice_input =
        components::text_input(ctx, CONNECTOR_ICE_FIELD, "", "stun:stun.example.org:3478");
    util::append(
        &body,
        &components::field(
            &crate::i18n::t("label.ice_servers", &[]),
            &crate::i18n::t("peerconn.ice_help", &[]),
            &ice_input,
        ),
    );
    // Relay. Optional, and separate from the reflectors above because the two
    // are different kinds of thing: a reflector is a commodity that takes no
    // credentials (§9.3) and that a node may advertise for you; a relay is
    // rented, credentialed, and can never be advertised (§3b has no credential
    // channel). The help text says when a person needs one — which is exactly
    // what the reachability diagnosis now tells them.
    let relay_input =
        components::text_input(ctx, CONNECTOR_RELAY_FIELD, "", "turn:relay.example.org:3478");
    util::append(
        &body,
        &components::field(
            &crate::i18n::t("label.relay", &[]),
            &crate::i18n::t("peerconn.relay_help", &[]),
            &relay_input,
        ),
    );
    let relay_user_input = components::text_input(ctx, CONNECTOR_RELAY_USER_FIELD, "", "");
    util::append(
        &body,
        &components::field(&crate::i18n::t("label.relay_username", &[]), "", &relay_user_input),
    );
    let relay_cred_input = components::text_input(ctx, CONNECTOR_RELAY_CRED_FIELD, "", "");
    util::append(
        &body,
        &components::field(
            &crate::i18n::t("label.relay_credential", &[]),
            &crate::i18n::t("peerconn.relay_secret_help", &[]),
            &relay_cred_input,
        ),
    );
    util::append(card, &advanced);

    let add_btn = components::button_el(
        &crate::i18n::t("peerconn.connector_add", &[]),
        components::ButtonKind::Primary,
    );
    // **Tagged because four gates used to click this button by its LABEL**, and
    // a label is copy: renaming "Add connector" to match the card it sits in
    // broke all four at once, at runtime, with nothing in `make lint` able to
    // see it. A control a test must PRESS is the one case where selecting by
    // attribute beats selecting by text — the opposite of reading a card, where
    // the text is the subject and a hook would measure the hook.
    add_btn.set_attribute("data-field", "connector-add").ok();
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let drafts = ctx.drafts.clone();
        let wid = output.window_id;
        ctx.listen(&add_btn, "click", move |_| {
            let read = |k: &str| drafts.borrow().get(k).cloned().unwrap_or_default();
            // **Address first, because it is the one required field now.** The
            // packing order follows the form; the handler splits on the same
            // count. An empty submit still dispatches — the refusal comes back
            // as a notice, because a press that does nothing at all is the
            // dead-button disease.
            actions.push(Action::WindowEvent {
                window_id: wid,
                event: "connector_add".to_string(),
                value: [
                    CONNECTOR_ADDR_FIELD,
                    CONNECTOR_LABEL_FIELD,
                    CONNECTOR_EXPECT_FIELD,
                    CONNECTOR_ICE_FIELD,
                    CONNECTOR_RELAY_FIELD,
                    CONNECTOR_RELAY_USER_FIELD,
                    CONNECTOR_RELAY_CRED_FIELD,
                ]
                .map(read)
                .join("\u{1f}"),
            });
            rp();
        });
    }
    util::append(card, &add_btn);
}

/// The catalog key explaining what a meet mode does.
///
/// `secret` has no note of its own any more: it is not offered in the picker
/// (see `render_meet`), and the note it used to carry claimed it was *"not shown
/// to the rendezvous"* — which was false about the distinction it was drawing,
/// because a `tag` is not shown to the rendezvous either. Both are hashed
/// locally. A shell-started `secret` meet falls through to the `tag` note, which
/// is true of it.
fn meet_mode_note_key(mode: &str) -> &'static str {
    match mode {
        "lobby" => "peerconn.meet_mode_note_lobby",
        _ => "peerconn.meet_mode_note_tag",
    }
}

/// Whether the Name field is shown for `mode`. **Lobby takes no input by
/// construction** (its input is the node's own published constant), so a box
/// for it invites a value the mode will then refuse.
fn name_field_style(mode: &str) -> &'static str {
    if mode == "lobby" {
        "display:none"
    } else {
        ""
    }
}
