//! Chat window DOM renderer — rooms and people down the side, the conversation picked beside them
//! (its header, scrollable messages, a compose `<input>`, Enter → `ChatSend`). Same all-Rust `<input>`
//! + keydown discipline as the shell prompt (no third-party chat widget).

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlInputElement, KeyboardEvent};

use crate::shell::action::Action;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::chat::output::ChatOutput;

pub fn render(container: &Element, output: &ChatOutput, ctx: &DomCtx) {
    util::clear_children(container);

    // ⭐ The shape every chat app has (operator 12-21 (o): *"where's the left side panel for all the
    // rooms?"*): rooms and people down the side, the one picked filling the rest. Picking a row IS
    // switching. The old window listed rooms and people only while nothing was open, so moving
    // between two chats was *Chat with someone else*, then a pick.
    let wrapper = util::create_element_with_class("div", "chat");
    let side = util::create_element_with_class("aside", "chat-side");
    side.set_attribute("data-field", "chat-side").ok();
    render_rooms(&side, output, ctx);
    render_direct(&side, output, ctx);
    // ⛔ People come from Connections (operator 12-21: *"we always connect to peers through
    // connections"*). Typing a peer id here is for the test rigs only, which have no second peer to
    // connect: `?chat-by-id=1`.
    if by_id_rig() {
        let foot = util::create_element_with_class("div", "chat-side-foot");
        render_start_by_id(&foot, ctx);
        util::append(&side, &foot);
    }

    let main = util::create_element_with_class("div", "chat-main");
    main.set_attribute("data-field", "chat-main").ok();
    if output.group.open || output.group.note.is_some() {
        render_group_form(&main, output, ctx);
    }
    if output.bound {
        render_header(&main, output, ctx);
        if output.taken_back {
            render_taken_back(&main, ctx);
        }
        render_messages(&main, output, ctx);
        render_compose(&main, ctx);
    } else if !output.group.open {
        let pick = util::create_element_with_class("div", "chat-pick");
        pick.set_attribute("data-field", "chat-pick").ok();
        util::set_text(&pick, &crate::i18n::t("chat.pick", &[]));
        util::append(&main, &pick);
    }
    // The bar between them is dragged, the way every panel bar here is (operator 12-21).
    let split = crate::shell::dom::components::side_split(ctx, "chat-side-width", &side, &main, 240);
    util::append(&wrapper, &split);

    util::append(container, &wrapper);
}

/// The test rigs' way to open a 1:1 with a peer id typed in (`?chat-by-id=1`): no person is shown it.
fn by_id_rig() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|q| q.trim_start_matches('?').split('&').any(|kv| kv == "chat-by-id=1"))
}

/// One row down the side: a conversation, marked when it is the one open.
fn side_row(label: &str, current: bool) -> Element {
    let b = crate::shell::dom::components::button_el(label, crate::shell::dom::components::ButtonKind::Plain);
    let _ = b.class_list().add_1("chat-side-row");
    b.set_attribute("title", label).ok();
    if current {
        b.set_attribute("aria-current", "true").ok();
    }
    b
}

/// A heading down the side, with an optional control at its end.
fn side_head(parent: &Element, key: &str, control: Option<Element>) {
    let head = util::create_element_with_class("div", "chat-side-head");
    let text = util::create_element("span");
    util::set_text(&text, &crate::i18n::t(key, &[]));
    util::append(&head, &text);
    if let Some(c) = control {
        util::append(&head, &c);
    }
    util::append(parent, &head);
}

/// The open conversation's name, as the side calls it; the room's own title or who is in it otherwise.
fn title_of(output: &ChatOutput) -> String {
    let id = output.conversation_id.as_str();
    output
        .rooms
        .iter()
        .find(|r| r.conversation_id == id)
        .map(|r| r.label.clone())
        .or_else(|| output.startable.iter().find(|p| p.conversation_id == id).map(|p| p.name.clone()))
        .or_else(|| output.title.clone())
        .unwrap_or_else(|| output.reachability.iter().map(|r| r.label.as_str()).collect::<Vec<_>>().join(", ")) // i18n-ignore — names joined
}

/// The header of the open conversation: its name, a way to close it, then who is in it.
fn render_header(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    let head = util::create_element_with_class("div", "chat-head");
    let name = util::create_element_with_class("div", "chat-head-title");
    name.set_attribute("data-field", "chat-title").ok();
    util::set_text(&name, &title_of(output));
    util::append(&head, &name);
    // Closing goes back to *pick one*; the messages stay, and picking it again returns to them.
    let close = crate::shell::dom::components::button_action(
        ctx,
        &crate::i18n::t("btn.close", &[]),
        crate::shell::dom::components::ButtonKind::Small,
        Action::ChatLeave { window_id: ctx.window_id },
    );
    // The hook a harness presses to prove the window can be re-pointed without being reopened.
    close.set_attribute("data-field", "chat-leave").ok();
    util::append(&head, &close);
    util::append(parent, &head);

    // The conversation id: the one thing on screen that provably changes when the window is
    // re-bound, so the leave/re-bind gate reads it.
    let id = util::create_element_with_class("div", "chat-head-id");
    id.set_attribute("data-field", "chat-conversation").ok();
    util::set_text(&id, &crate::i18n::t("chat.conversation", &[("id", &output.conversation_id)]));
    util::append(parent, &id);

    render_reachability(parent, output, ctx);
}

/// ⛔ The person stopped sharing this conversation (in Sharing): what is written
/// here is not readable by the other side. Said, with the one way back —
/// opening the chat does not re-grant it (`B-193` R7).
fn render_taken_back(parent: &Element, ctx: &DomCtx) {
    let line = crate::shell::dom::components::notice(&crate::i18n::t("chat.taken_back", &[]));
    line.set_attribute("data-field", "chat-taken-back").ok();
    let btn = crate::shell::dom::components::button_action(
        ctx,
        &crate::i18n::t("chat.share_again", &[]),
        crate::shell::dom::components::ButtonKind::Small,
        Action::ChatShareAgain { window_id: ctx.window_id },
    );
    btn.set_attribute("data-field", "chat-share-again").ok();
    util::append(&line, &btn);
    util::append(parent, &line);
}

/// ⭐ The rooms this peer holds (`B-415`), the lobby first: one row each, the one open marked. *New
/// group* sits on the heading.
fn render_rooms(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    use crate::shell::dom::components::{self, ButtonKind};
    let toggle = components::button(
        ctx,
        &crate::i18n::t(if output.group.open { "btn.cancel" } else { "chat.new_group" }, &[]),
        ButtonKind::Small,
        crate::shell::views::chat::GROUP_FORM_EVENT,
    );
    toggle.set_attribute("data-field", "chat-new-group").ok();
    side_head(parent, "chat.rooms", Some(toggle));
    let list = util::create_element("div");
    list.set_attribute("data-field", "chat-rooms").ok();
    for room in &output.rooms {
        let row = side_row(&room.label, output.bound && room.conversation_id == output.conversation_id);
        ctx.on_window_event(&row, "click", crate::shell::views::chat::ROOM_OPEN_EVENT, &room.conversation_id);
        row.set_attribute("data-room", &room.conversation_id).ok();
        util::append(&list, &row);
    }
    util::append(parent, &list);
}

/// ⭐ The people this peer can chat with one to one: a row each, the one open marked.
fn render_direct(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    side_head(parent, "chat.direct", None);
    let list = util::create_element("div");
    list.set_attribute("data-field", "chat-direct").ok();
    if output.startable.is_empty() {
        // Nobody to talk to yet: the people here are the ones connected in Connections, so the way
        // to get one is to open it.
        let hint = util::create_element_with_class("div", "chat-side-hint");
        util::set_text(&hint, &crate::i18n::t("chat.start_hint", &[]));
        util::append(&list, &hint);
        let open = crate::shell::dom::components::button_action(
            ctx,
            &crate::i18n::t("chat.open_connections", &[]),
            crate::shell::dom::components::ButtonKind::Small,
            Action::OpenWindow { type_name: crate::shell::views::peer_connections::TYPE_NAME },
        );
        open.set_attribute("data-field", "chat-open-connections").ok();
        util::append(&list, &open);
    }
    for peer in &output.startable {
        let row = side_row(&peer.name, output.bound && peer.conversation_id == output.conversation_id);
        row.set_attribute("data-peer", &peer.peer_id).ok();
        let (actions, rp, window_id, peer_id) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, peer.peer_id.clone());
        ctx.listen(&row, "click", move |_| {
            actions.push(Action::ChatStartWith { window_id, peer_id: peer_id.clone() });
            rp();
        });
        util::append(&list, &row);
    }
    util::append(parent, &list);
}

/// ⭐ *New group* (`B-415`): a button that shows the form — a name, the connected people to put in it,
/// *Create*. What *Create* or an invitation's *Open* is doing, or why it did not, is said under it.
fn render_group_form(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    use crate::shell::dom::components::{self, ButtonKind};
    use crate::shell::views::chat::{GROUP_CREATE_EVENT, GROUP_PICK_EVENT, GROUP_TITLE_FIELD};
    let form = &output.group;
    let box_ = util::create_element("div");
    box_.set_attribute("data-field", "chat-group").ok();

    if form.open {
        util::append(&box_, &components::subheading(&crate::i18n::t("chat.new_group", &[])));
        let title = components::text_input(ctx, GROUP_TITLE_FIELD, "", &crate::i18n::t("chat.group_title_placeholder", &[]));
        title.set_attribute("data-field", GROUP_TITLE_FIELD).ok();
        util::append(&box_, &components::field(&crate::i18n::t("chat.group_title", &[]), "", &title));

        let who = components::filter_bar();
        if output.startable.is_empty() {
            util::append(&who, &components::hint_line(&crate::i18n::t("chat.start_hint", &[])));
        }
        for peer in &output.startable {
            let chip = components::toggle_chip(
                ctx,
                &peer.name,
                form.picked.contains(&peer.peer_id),
                GROUP_PICK_EVENT,
                &peer.peer_id,
            );
            util::append(&who, &chip);
        }
        util::append(&box_, &components::field(&crate::i18n::t("chat.group_members", &[]), "", &who));

        let create = components::button_el(&crate::i18n::t("chat.group_create", &[]), ButtonKind::Primary);
        create.set_attribute("data-field", "chat-group-create").ok();
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let drafts = ctx.drafts.clone();
        let window_id = ctx.window_id;
        ctx.listen(&create, "click", move |_| {
            let typed = drafts.borrow().get(GROUP_TITLE_FIELD).cloned().unwrap_or_default();
            drafts.borrow_mut().remove(GROUP_TITLE_FIELD);
            actions.push(Action::WindowEvent { window_id, event: GROUP_CREATE_EVENT.to_string(), value: typed });
            rp();
        });
        util::append(&box_, &create);
    }
    if let Some(key) = form.note {
        let note = components::notice(&crate::i18n::t(key, &[]));
        note.set_attribute("data-field", "chat-group-note").ok();
        note.set_attribute("data-note", key).ok();
        util::append(&box_, &note);
    }
    util::append(parent, &box_);
}

/// The by-id start affordance: a draft-tracked peer-id input whose Enter binds a
/// 1:1 with that peer (`ChatStartWith`). Same all-Rust `<input>` + keydown
/// discipline as the compose box.
fn render_start_by_id(parent: &Element, ctx: &DomCtx) {
    let field_id = "chat-start-peer";
    let placeholder = crate::i18n::t("chat.start_by_id_placeholder", &[]);
    let input = crate::shell::dom::components::text_input(ctx, field_id, "", &placeholder);
    input
        .set_attribute("data-field", "chat-start-peer")
        .ok();

    // Validation feedback: a malformed peer id would otherwise bind a
    // conversation that can never deliver and fail silently (empty list, no
    // error). The error span is populated by the handler and cleared on a valid
    // bind. Styled via the `.chat-start-error` class (dom/style.rs), not an
    // inline style, to keep the ui-lint atom/style ratchet flat.
    let error = util::create_element_with_class("span", "chat-start-error");
    error.set_attribute("data-field", "chat-start-error").ok();
    // Held in the window's view state, or a redraw empties it (`B-270`).
    const ERROR_KEY: &str = "chat-start-error"; // i18n-ignore — a view-state key
    if ctx.view_state.is_open(ERROR_KEY) {
        util::set_text(&error, &crate::i18n::t("chat.invalid_peer_id", &[]));
    }

    let window_id = ctx.window_id;
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let drafts = ctx.drafts.clone();
    let error_el = error.clone();
    let state = ctx.view_state.clone();

    ctx.listen(&input, "keydown", move |evt: web_sys::Event| {
        // The live line: in a window redrawn in place the one this was built on is discarded.
        let error_el = crate::shell::dom::morph::live(&error_el);
        let Ok(kev) = evt.dyn_into::<KeyboardEvent>() else {
            return;
        };
        if kev.key() != "Enter" {
            return;
        }
        let Some(target) = kev
            .target()
            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
        else {
            return;
        };
        kev.prevent_default();
        let peer_id = target.value().trim().to_string();
        if peer_id.is_empty() {
            return;
        }
        // Reject a malformed id with visible feedback rather than binding a dead
        // conversation. Same Base58/46-char rule the write path enforces
        // (`content_site::resolver` uses it too).
        if !entity_entity::EntityUri::is_peer_id(&peer_id) {
            util::set_text(&error_el, &crate::i18n::t("chat.invalid_peer_id", &[]));
            state.set_open(ERROR_KEY, true);
            return;
        }
        util::set_text(&error_el, "");
        state.set_open(ERROR_KEY, false);
        target.set_value("");
        drafts.borrow_mut().remove(field_id);
        actions.push(Action::ChatStartWith { window_id, peer_id });
        rp();
    });

    util::append(parent, &input);
    util::append(parent, &error);
}

/// Who is in this conversation and whether we can actually reach them — one
/// chip per other participant, in the app's single connection vocabulary (S4).
///
/// Nothing is painted for an unbound window: the self-conversation has no
/// remote, so a chip there would be a status about nobody.
fn render_reachability(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    if output.reachability.is_empty() && !output.no_establisher {
        return;
    }

    let row = util::create_element_with_class("div", "chat-reach");
    row.set_attribute("data-field", "chat-reachability").ok();

    for who in &output.reachability {
        let cell = util::create_element_with_class("span", "chat-reach-cell");

        let name = util::create_element_with_class("span", "chat-reach-name");
        util::set_text(&name, &who.label);
        util::append(&cell, &name);

        // `Unknown` — paired, but no current signal. *Not connected* is the
        // honest word: "Connecting" would be a guess and "Offline" a claim the
        // kernel never made. It was a dash, and a dash read as *broken* (12-18).
        match crate::shell::dom::components::ConnState::from_display(who.status) {
            Some(state) => {
                util::append(&cell, &crate::shell::dom::components::conn_chip(state));
            }
            None => util::append(
                &cell,
                &crate::shell::dom::components::conn_chip(crate::shell::dom::components::ConnState::NotYet),
            ),
        }
        // Not connected: nothing tries in the background any more
        // (`reach_window`, B-272) — this is how the person asks. Two minutes.
        if who.status != crate::adapters::connectivity::peer_liveness::ConnDisplay::Connected {
            util::append(
                &cell,
                &crate::shell::dom::components::button_action(
                    ctx,
                    &crate::i18n::t("peers.reconnect", &[]),
                    crate::shell::dom::components::ButtonKind::Secondary,
                    Action::ReachPeer { local: output.local_peer.clone(), remote: who.peer_id.clone(), fresh: false },
                ),
            );
        }

        util::append(&row, &cell);
    }

    // The reason, when we have one. Deliberately a note and not a refusal: the
    // conversation is legitimate and messages still queue — it is the silence
    // about *why* nothing arrives that was the defect.
    if output.no_establisher {
        util::append(
            &row,
            &crate::shell::dom::components::notice(&crate::i18n::t(output.no_establisher_key, &[])),
        );
    }

    // *Why* the network could not carry it, when our own ICE agent can say.
    // Subordinate to the chips above, never a replacement: they say whether,
    // this says why, and the point of the whole classifier is that "this network
    // needs a relay" and "your friend is offline" stop arriving as one sentence.
    if let Some(advice) = output.reachability_advice {
        if let Some(key) = reachability_message_key(advice) {
            util::append(&row, &crate::shell::dom::components::notice(&crate::i18n::t(key, &[])));
        }
    }

    util::append(parent, &row);
}

/// The catalog key for one advisory verdict, or `None` for the verdicts that
/// must stay silent.
///
/// The `None` arms are the enforcement of §3.2's rule, one layer out from the
/// classifier: `Unknown` and `Connected` have nothing to add to a state the
/// kernel already published, and a surface that invented a sentence for them
/// would be crying wolf during ordinary establishment.
fn reachability_message_key(v: crate::adapters::connectivity::reachability::Reachability) -> Option<&'static str> {
    v.message_key()
}

fn render_messages(parent: &Element, output: &ChatOutput, ctx: &DomCtx) {
    // ⭐ The older messages not drawn, counted, above the page that is (12-21).
    let earlier = crate::shell::views::chat::EARLIER_EVENT;
    if let Some(more) = crate::shell::dom::components::more(ctx, output.earlier, earlier, &output.conversation_id) {
        more.set_attribute("data-field", "chat-earlier").ok();
        util::append(parent, &more);
    }
    let list = util::create_element_with_class("div", "chat-messages");
    list.set_attribute("data-field", "chat-messages").ok();

    if output.messages.is_empty() {
        list.set_inner_html(&format!(
            "<span style='color:var(--text-faint, #666);font-size:12px'>{}</span>",
            util::escape_html(&crate::i18n::t("chat.empty", &[]))
        ));
    } else {
        // ⭐ Bubbles, the shape every chat app has (12-21 (o)): who wrote it above what they wrote,
        // the person's own at the end in the accent, a run by one author named once.
        let mut html = String::new();
        let mut last: Option<&str> = None;
        for m in &output.messages {
            let side = if m.mine { "chat-msg chat-msg-mine" } else { "chat-msg" };
            let who = if last == Some(m.author.as_str()) {
                String::new()
            } else {
                format!("<div class='chat-msg-who'>{}</div>", util::escape_html(&m.author_label))
            };
            last = Some(m.author.as_str());
            html.push_str(&format!(
                "<div class='{side}'>{who}<div class='chat-msg-body'>{body}</div></div>",
                body = util::escape_html(&m.body),
            ));
        }
        list.set_inner_html(&html);
    }

    util::append(parent, &list);
    util::schedule_scroll_to_bottom(&list);
}

fn render_compose(parent: &Element, ctx: &DomCtx) {
    let row = util::create_element("div");
    row.set_attribute(
        "style",
        "display:flex;align-items:center;gap:4px;margin-top:6px;flex-shrink:0",
    )
    .ok();

    // The shared draft-tracked atom: typing survives a subscription re-render
    // (an arriving message) via `ctx.drafts`, with no per-keystroke tree write.
    // `initial` is empty because `drafts` restores the in-progress value across
    // rebuilds.
    let field_id = "chat-input";
    let placeholder = crate::i18n::t("chat.placeholder", &[]);
    let input = crate::shell::dom::components::text_input(ctx, field_id, "", &placeholder);
    input.set_attribute("data-field", "chat-compose").ok();

    let window_id = ctx.window_id;
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let drafts = ctx.drafts.clone();

    ctx.listen(&input, "keydown", move |evt: web_sys::Event| {
        let Ok(kev) = evt.dyn_into::<KeyboardEvent>() else {
            return;
        };
        if kev.key() != "Enter" {
            return;
        }
        let Some(target) = kev
            .target()
            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
        else {
            return;
        };
        kev.prevent_default();
        let body = target.value();
        // Clear both the live input AND its tracked draft, or the next rebuild
        // (triggered by the message we just sent landing) would repopulate the
        // box with the text we already sent.
        target.set_value("");
        drafts.borrow_mut().remove(field_id);
        actions.push(Action::ChatSend { window_id, body });
        rp();
    });

    util::append(&row, &input);
    util::append(parent, &row);
}
