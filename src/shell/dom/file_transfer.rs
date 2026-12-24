//! File Transfer DOM renderer — pure consumer of
//! [`FileTransferOutput`](crate::shell::views::file_transfer::output::FileTransferOutput).
//!
//! List/Pull both dispatch through the shared `Action::Execute` path
//! (Action → handle_execute → ops::execute → event log), so results land in
//! the results pane below. Remote targets are reached as
//! `entity://{target}/host/filesystem` — the bound peer's connection pool
//! resolves them (never the local peer registry).

use wasm_bindgen::JsCast;

use crate::shell::action::Action;
use crate::shell::dom::components::{self, AuthState};
use crate::shell::dom::event_log;
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::file_transfer::output::{FileRow, FileTransferOutput, TargetAccess};

use web_sys::Element;

pub fn render(container: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    util::clear_children(container);

    let wrapper = util::create_element_with_class("div", "file-transfer");
    wrapper.set_attribute("style", theme::SECTION).ok();

    // Header row: the job (named for the connected device) + the ONE access
    // chip on the right (S4 — the single source of authorization status; no
    // window below restates it).
    let header = util::create_element("div");
    header.set_attribute("style", theme::HEADER_ROW).ok();
    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::TITLE_INLINE).ok();
    util::set_text(&h2, &title_for(output));
    util::append(&header, &h2);
    if output.has_target {
        // TWO chips, not one, because they answer different questions: can we
        // reach this device, and are we allowed to read from it. A target can be
        // authorized and offline, or up and refusing. Reachability first — it is
        // the precondition, so it reads left-to-right as the user's own
        // troubleshooting order.
        //
        // `Unknown` renders no chip (the shared `from_display` contract): a
        // remembered peer nobody has dialed this session has no honest status,
        // and "Offline" would be a claim the kernel never made.
        if let Some(state) = components::ConnState::from_display(output.target_reach) {
            util::append(&header, &components::conn_chip(state));
        }
        util::append(&header, &components::auth_chip(auth_state(&output.access)));
    }
    util::append(&wrapper, &header);

    if !output.has_target {
        render_no_target_hint(&wrapper);
        // ...and then keep going. Offering is NOT addressed to anybody: it
        // publishes on our side, so it works before a peer is remembered, and a
        // person can put the file up first and meet second. Returning here (as
        // this did while "send" meant only "push into their share") would hide
        // the browser↔browser send behind a precondition it does not have.
        render_kept_files(&wrapper, output, ctx);
        render_offer_controls(&wrapper, output, ctx);
        render_results(&wrapper, output);
        util::append(container, &wrapper);
        return;
    }

    // Which device (only surfaced when there's a choice) + the actionable
    // "not authorized" path. The status itself is the header chip.
    let denied = matches!(output.access, TargetAccess::Denied);
    if output.target_options.len() > 1 || denied {
        let peer_group = components::card(&crate::i18n::t("filetransfer.device", &[]));
        // Every card is keyed: they come and go with the target and its access,
        // and an unkeyed card that appears takes over its neighbour's element,
        // scroll and focus included (`B-270`).
        peer_group.set_attribute("data-key", "ft-device").ok();
        if output.target_options.len() > 1 {
            render_target_selector(&peer_group, output, ctx);
        }
        render_access(&peer_group, output);
        util::append(&wrapper, &peer_group);
    }

    // Gate the transfer surfaces behind authorization (progressive disclosure,
    // S5). A denied target can neither browse nor send — showing those cards
    // would only surface the raw 403 as browse_error + a dead upload button.
    // The Device card above already carries the actionable "authorize" path;
    // here we simply withhold the surfaces until access is granted.
    if !denied {
        // Get: browse the share as a tree, then pull a file.
        let get_group = components::card(&crate::i18n::t("filetransfer.shared_files", &[]));
        get_group.set_attribute("data-key", "ft-get").ok();
        render_file_browser(&get_group, output, ctx);
        util::append(&wrapper, &get_group);

        // Send: push a file up — but only into a share that exists. Upload is
        // `host/filesystem:write`, so against a peer that just answered
        // `handler_not_found` it is a card whose button can only reproduce the
        // error the browse half stopped showing. The way to send a file to a
        // browser peer is the Serve card below, which is why withholding this
        // one is not withholding the capability.
        if !output.share_absent {
            let send_group = components::card(&crate::i18n::t("filetransfer.send_file", &[]));
            send_group.set_attribute("data-key", "ft-send").ok();
            render_upload_controls(&send_group, output, ctx);
            util::append(&wrapper, &send_group);
        }
    }

    // Serve: publish a file for the other side to pull. Outside the `denied`
    // gate for the same reason it survives "no target" — it is not a
    // conversation with the selected device.
    render_kept_files(&wrapper, output, ctx);
    render_offer_controls(&wrapper, output, ctx);

    render_results(&wrapper, output);

    util::append(container, &wrapper);
}

/// The window's job, named for the connected device (S6 — human terms). Falls
/// back to a plain title when nothing is connected.
fn title_for(output: &FileTransferOutput) -> String {
    if !output.has_target {
        return crate::i18n::window_title("File Transfer"); // i18n-ignore — lookup key
    }
    match output.target_options.iter().find(|o| o.selected) {
        Some(o) if !o.label.is_empty() => {
            crate::i18n::t("filetransfer.title_files", &[("label", &o.label)])
        }
        _ => crate::i18n::window_title("File Transfer"), // i18n-ignore — lookup key
    }
}

/// Map the target's access to the shared authorization vocabulary (S4). File
/// Transfer is a read-only *reflection* of authorization, never its own words.
fn auth_state(access: &TargetAccess) -> AuthState {
    match access {
        TargetAccess::Authorized(_) => AuthState::Authorized,
        TargetAccess::Denied => AuthState::NotAuthorized,
        TargetAccess::Unknown => AuthState::Unverified,
    }
}

fn render_no_target_hint(parent: &Element) {
    let hint = util::create_element("p");
    hint.set_attribute("style", &format!("color:var(--text-dim, #888);{}", theme::NOTE)).ok();
    hint.set_inner_html(&crate::i18n::t(
        "filetransfer.no_peer_hint",
        &[
            (
                "window",
                &format!(
                    "<strong>{}</strong>",
                    util::escape_html(&crate::i18n::t("window.peer_connections", &[]))
                ),
            ),
            ("scheme", "<code>ws://</code>"),
        ],
    ));
    util::append(parent, &hint);
}

fn render_target_selector(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    let options: Vec<(&str, &str)> = output
        .target_options
        .iter()
        .map(|o| (o.value.as_str(), o.label.as_str()))
        .collect();
    let selected = output
        .target_options
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value.as_str())
        .unwrap_or("");
    let select = components::select(ctx, &options, selected, "select_target");
    // e2e hook (the repo's `data-field` convention): the target picker is where
    // a harness — and a user — chooses which peer is serving.
    select.set_attribute("data-field", "ft-target").ok();
    util::append(
        parent,
        &components::field(&crate::i18n::t("filetransfer.from_peer", &[]), "", &select),
    );
}

/// Access affordance for the effective target (`§2.1`) — honest and
/// evidence-based. Only a **real** refusal (a `403`/`401` from an actual
/// operation, captured as [`TargetAccess::Denied`]) raises the deep-link into
/// **Peer Connections**, the authority surface. An authorized/unknown target
/// shows only a quiet hint — File Transfer never manufactures a "not
/// authorized" claim from an empty local mirror. It is a *consumer* of
/// authorization; it never authors grants inline.
fn render_access(parent: &Element, output: &FileTransferOutput) {
    // The header chip is the single source of authorization *status* (S4). Here
    // we add only the actionable *path* when access is refused — no restatement.
    if matches!(output.access, TargetAccess::Denied) {
        let msg = util::create_element("p");
        msg.set_attribute("style", theme::NOTE).ok();
        util::set_text(&msg, &crate::i18n::t("filetransfer.not_shared", &[]));
        util::append(parent, &msg);
        // ⛔ No *Authorize this device* button: authorizing is retired
        // (`REFERENCE-CONNECTIONS-UI` §5), and it sent people to a window that
        // no longer had the button (§7 rule 6). The act that exists is theirs.
    }
}

/// The share browsed as a **tree** — a Refresh control, the flattened rows
/// (built from the shared `TreeNode` machinery in the model), and a Pull button
/// for the selected file. Directories lazy-load on expand; nothing here reaches
/// the tree directly — it renders `output.tree_rows`.
fn render_file_browser(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    // The card already titles this group ("Shared files"); here we only offer a
    // Refresh once the share is listed — right-aligned (external changes only;
    // our own writes re-list themselves per S5).
    if output.root_listed {
        let header = util::create_element("div");
        header.set_attribute("style", theme::ROW_END).ok();
        // A re-ask in flight is shown BESIDE the listing, never instead of it.
        // The rows stay put while both halves (the share and what the peer
        // offers) answer again — clearing them was the "Refresh deletes my
        // file" bug, and a spinner with nothing under it is the same lie in a
        // politer font.
        if output.root_loading {
            util::append(&header, &components::loading(""));
        }
        let refresh = components::button(
            ctx,
            &crate::i18n::t("btn.refresh", &[]),
            components::ButtonKind::Small,
            "ft_refresh",
        );
        // The re-ask hook. Refresh re-lists BOTH sources (the share and what the
        // peer offers), which is what makes a withdrawal visible — so a harness
        // needs to be able to press it without matching on button text.
        refresh.set_attribute("data-field", "ft-refresh").ok();
        util::append(&header, &refresh);
        util::append(parent, &header);
    }

    // Error state (S5) — loud, specific. A peer that serves no share never
    // reaches here: that is an answer, not a fault, and it used to render a red
    // protocol error beside a transfer that was working through the offers half.
    if let Some(err) = &output.browse_error {
        util::append(parent, &components::error(err));
    }
    // No answer is not a failure the device reported, and the kernel's string
    // for it ("no transport profile for peer") names a routing fall-through
    // nobody can act on. Say what is true and what will happen; keep the detail
    // for whoever hovers. The window reloads by itself when the device is back.
    if let Some(detail) = &output.browse_unreachable {
        let note = components::empty(&crate::i18n::t("filetransfer.unreachable", &[]));
        note.set_attribute("title", detail).ok();
        note.set_attribute("data-field", "ft-unreachable").ok();
        util::append(parent, &note);
    }
    // The offers half is the whole listing for a peer with no share, so its
    // failure is the reason an empty pane is empty — say so there, and only there.
    if let (Some(detail), true) = (&output.offers_error, output.share_absent && output.tree_rows.is_empty()) {
        let note = components::empty(&crate::i18n::t("filetransfer.offers_failed", &[]));
        note.set_attribute("title", detail).ok();
        note.set_attribute("data-field", "ft-offers-failed").ok();
        util::append(parent, &note);
    }
    // …and the quiet counterpart, shown only when it is the reason the pane is
    // empty. Beside a peer's offered files an absent share needs no sentence.
    if output.share_absent && output.tree_rows.is_empty() {
        util::append(
            parent,
            &components::empty(&crate::i18n::t("filetransfer.no_share", &[])),
        );
    }

    if !output.root_listed {
        if output.root_loading {
            util::append(parent, &components::loading(""));
            // A load in flight can be restarted: a device that went quiet
            // mid-request used to leave a spinner only the 30 s request timeout
            // could end, with no control beside it.
            let again = components::button(
                ctx,
                &crate::i18n::t("btn.refresh", &[]),
                components::ButtonKind::Small,
                "ft_refresh",
            );
            again.set_attribute("data-field", "ft-refresh").ok();
            util::append(parent, &again);
        } else {
            let browse = components::button(
                ctx,
                &crate::i18n::t("filetransfer.browse_shared", &[]),
                components::ButtonKind::Secondary,
                "ft_refresh",
            );
            // Same event, same hook: before the first listing this button IS
            // Refresh, and a harness should not have to know which of the two
            // is on screen.
            browse.set_attribute("data-field", "ft-refresh").ok();
            util::append(parent, &browse);
        }
        return;
    }

    let list = util::create_element("div");
    list.set_attribute("style", theme::SCROLL_LIST).ok();
    list.set_attribute("data-scroll-key", "file-transfer-tree").ok();
    if output.tree_rows.is_empty() {
        // Empty state (S5) — a helpful line, not a void.
        util::append(&list, &components::empty(&crate::i18n::t("filetransfer.share_empty", &[])));
    } else {
        for row in &output.tree_rows {
            render_tree_row(&list, row, ctx);
        }
    }
    util::append(parent, &list);

    render_pull_selected(parent, output, ctx);
}

fn render_tree_row(list: &Element, row: &FileRow, ctx: &DomCtx) {
    let icon = if row.is_dir { "\u{1f4c1}" } else { "\u{1f4c4}" }; // 📁 / 📄
    let mut label = format!("{icon} {}", row.name);
    if row.loading {
        label.push_str(" …");
    } else if let Some(sz) = row.size {
        label.push_str(&format!("  ({})", human_size(sz)));
    }

    let (el, caret, node) =
        components::tree_row(row.depth, row.is_dir, row.expanded, row.selected, &label);
    // e2e hooks. A row carries its own name rather than only its tree key,
    // because an OFFER's key is a content hash — a harness (or a human reading
    // the DOM) must be able to find "report.bin", which is the whole reason the
    // manifest exists.
    el.set_attribute("data-field", "ft-row").ok();
    el.set_attribute("data-row-path", &row.path).ok();
    // Keyed: an expanded folder's listing lands mid-list, and an unkeyed row
    // would put another entry under a focused or half-clicked node (`B-270`).
    el.set_attribute("data-key", &format!("ft-row-{}", row.path)).ok();
    // The NAME goes on the element that actually carries the click handler,
    // not on the row wrapper: a click dispatched at the wrapper does not reach
    // a listener bound to a child (events bubble up, never down), so a harness
    // — or any script — clicking the wrapper would silently select nothing.
    node.set_attribute("data-row-name", &row.name).ok();
    if let Some(caret) = caret {
        ctx.on_window_event(&caret, "click", "ft_toggle", &row.path);
    }
    // Directory rows toggle; file rows select (highlight → Pull).
    let event = if row.is_dir { "ft_toggle" } else { "ft_select" };
    ctx.on_window_event(&node, "click", event, &row.path);

    util::append(list, &el);
}

/// Pull the currently-selected file — to this device's downloads, or into My
/// files (`crate::domain::files::user_files`), which keeps it privately in this browser. Both
/// inert (dimmed, no handler) when nothing is selected, and while a pull is
/// running (B-13): there is one report slot, so a second press would overwrite
/// the only report of the first.
fn render_pull_selected(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    let pulling = ctx.pull_attempt.in_flight();
    for (keep, label, field) in [
        (false, "filetransfer.pull_selected", "ft-pull"),
        (true, "filetransfer.keep_selected", "ft-keep"),
    ] {
        let kind = if keep { components::ButtonKind::Secondary } else { components::ButtonKind::Primary };
        let text = if keep {
            crate::i18n::t(label, &[("place", &crate::i18n::t("files.place_hub", &[]))])
        } else {
            crate::i18n::t(label, &[])
        };
        let btn = components::button_el(&text, kind);
        btn.set_attribute("data-field", field).ok();
        // The plan comes from the model already decided — a share `read` or an
        // offer's content-closure walk. This layer must never learn which.
        match &output.selected_pull {
            Some(plan) if !pulling => {
                let actions = ctx.actions.clone();
                let rp = ctx.repaint.clone();
                let peer_id = output.peer_id.clone();
                let target = output.selected_target.clone();
                let plan = plan.clone();
                let (owner, wid) = (ctx.pull_attempt.owner.clone(), ctx.window_id);
                ctx.listen(&btn, "click", move |_| {
                    if target.is_empty() {
                        return;
                    }
                    owner.claim(wid);
                    actions.push(Action::PullFile {
                        peer_id: peer_id.clone(),
                        target: target.clone(),
                        plan: plan.clone(),
                        keep,
                    });
                    rp();
                });
            }
            _ => {
                components::disable(&btn);
            }
        }
        util::append(parent, &btn);
    }
    render_pull_status(parent, output, ctx);
}

/// The last Pull's outcome, next to the button that started it (B-13). Only for
/// the device on screen: a pull from a device you switched away from is not
/// news about this one (its line is still in the Results pane).
///
/// **Success renders nothing** — the download, or the new My files row, is the
/// feedback, as on the offer card.
fn render_pull_status(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    use crate::adapters::runtime::pull_attempt::PullOutcome;
    let Some(rec) = ctx.pull_attempt.read() else { return };
    // Another File Transfer window's press is not news here (`B-262`).
    if rec.target != output.selected_target || !ctx.pull_attempt.owner.shown_in(ctx.window_id) {
        return;
    }
    let el = match rec.outcome {
        // Slot + punctuation composition, not prose — the filename, the
        // catalog's own "Loading…", and a chunk count once the blob names one.
        PullOutcome::Pulling { held, total } => {
            let count = if total > 0 { format!(" ({held}/{total})") } else { String::new() }; // i18n-ignore
            components::loading(&format!("{} — {}{count}", rec.filename, crate::i18n::t("state.loading", &[]))) // i18n-ignore
        }
        PullOutcome::Failed(why) => components::error(&format!("{} — {why}", rec.filename)), // i18n-ignore
        PullOutcome::Done => return,
    };
    el.set_attribute("data-field", "ft-pull-status").ok();
    util::append(parent, &el);
}

/// Byte counts read the same here as in the model's own messages — one
/// implementation, in the model, because the first caller was a *refusal*
/// (`crate::base::bytes::MAX_OFFER_BYTES`) and a limit stated by the window must match
/// the limit stated by the error.
fn human_size(n: u64) -> String {
    crate::base::bytes::human_bytes(n)
}

/// A hidden native file picker plus the button that opens it. Calls `on_file`
/// with `(filename, bytes)` once the user has chosen one.
///
/// Shared by the two sends this window has — push a file into a peer's share,
/// and offer one for a peer to pull — which are the same nine lines of picker
/// and differ only in the action they raise. `field` is the `data-field` hook on
/// the visible button; the input itself carries `{field}-input`, because a
/// harness cannot open a native file dialog and drives the input directly
/// instead (assigning `files` and dispatching `change` — the same entry point a
/// real choice takes).
pub(crate) fn file_picker(
    parent: &Element,
    ctx: &DomCtx,
    label: &str,
    kind: components::ButtonKind,
    field: &str,
    on_file: impl Fn(String, Vec<u8>) + 'static,
) {
    file_picker_with(parent, ctx, label, kind, field, Pick::One, on_file)
}

/// What a chooser may hand back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    One,
    /// Several files at once.
    Many,
    /// A whole folder, every file under it named by its path inside the folder
    /// (`webkitRelativePath`, `folder/sub/file.txt`).
    Folder,
}

/// The chooser's input and button, with the refusal and auto-dismiss reporting
/// both choosers share. `on_change` reads a chosen input.
///
/// ⛔ **The input a press opens is not the one in the section.** A press makes
/// a fresh one on `<body>` and parks it in `ctx.choosers`
/// ([`util::ChooserSlots`]), because a section rebuild while the dialog is up
/// detached the section's input and its listener — Firefox, *Upload folder* →
/// its *"Upload all N files?"* prompt → nothing, and the second try worked.
/// The section's `{field}-input` stays, as the harness's seam.
#[allow(clippy::too_many_arguments)]
fn picker_shell(
    parent: &Element,
    ctx: &DomCtx,
    label: &str,
    kind: components::ButtonKind,
    field: &str,
    pick: Pick,
    attempt: crate::adapters::runtime::offer_attempt::OfferAttempt,
    wake: std::rc::Rc<dyn Fn()>,
    on_change: std::rc::Rc<dyn Fn(&web_sys::HtmlInputElement)>,
) {
    // Visually hidden, not `display:none` — the why (and the measured limit of
    // the why) is on `components::hidden_file_input`.
    let chooser_input = move |data_field: &str| {
        let input = components::hidden_file_input(data_field);
        if pick != Pick::One {
            input.set_attribute("multiple", "").ok();
        }
        if pick == Pick::Folder {
            input.set_attribute("webkitdirectory", "").ok();
        }
        input
    };
    let input = chooser_input(&format!("{field}-input"));
    util::append(parent, &input);
    {
        let on_change = on_change.clone();
        // The changed input from the event: in a window redrawn in place the one
        // this was built on is discarded, and holds no files (`B-270`).
        ctx.listen(&input, "change", move |e| {
            if let Some(inp) = e.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                on_change(&inp);
            }
        });
    }

    let btn = components::button_el(label, kind);
    btn.set_attribute("data-field", field).ok();
    util::append(parent, &btn);

    // **The button opens the chooser through `show_file_picker`, which reports.**
    // This used to be a bare `el.click()` on the hidden input — fire-and-forget,
    // so an engine that declines to open a chooser produced no dialog, no
    // `change`, no exception and nothing in the console. Reported from
    // Android/Firefox as a button that does nothing at all, on a build where the
    // same button works on desktop. A refusal reaches the status line through
    // `wake`: an error with nowhere to go is the silence this is replacing.
    //
    // Weak, so a closed window's slots are not kept by a listener it left.
    let slots = std::rc::Rc::downgrade(&ctx.choosers);
    let field = field.to_string();
    let wid = ctx.window_id;
    ctx.listen(&btn, "click", move |_| {
        // This window pressed: the offer it starts reports here (`B-262`).
        attempt.owner.claim(wid);
        let Some(slots_rc) = slots.upgrade() else { return };
        let Some(body) = util::document().body() else { return };
        let input = chooser_input(&format!("{field}-chooser"));
        util::append(&body, &input);
        let listeners = crate::shell::windowing::window::new_closure_vec();
        // When we asked. The `cancel` listener needs the interval to tell a
        // human dismissal from an engine that never showed anything.
        let asked_at = js_sys::Date::now();
        // Forget this chooser once it has answered — on the next microtask,
        // because dropping a listener from inside its own call is the
        // *invoked after being dropped* throw. Only if it is still this one.
        let forget = {
            let (slots, field, input) = (slots.clone(), field.clone(), input.clone());
            move || {
                let (slots, field, input) = (slots.clone(), field.clone(), input.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    let Some(slots) = slots.upgrade() else { return };
                    let mut slots = slots.borrow_mut();
                    if slots.get(&field).is_some_and(|c| c.input.is_same_node(Some(&input))) {
                        slots.remove(&field);
                    }
                });
            }
        };
        {
            let (on_change, forget, input_ref) = (on_change.clone(), forget.clone(), input.clone());
            util::listen(&input, "change", move |_| {
                if let Some(inp) = input_ref.dyn_ref::<web_sys::HtmlInputElement>() {
                    on_change(inp);
                }
                forget();
            }, &listeners);
        }

        // **`cancel` was the missing half, and it is why this button was silent.**
        // A chooser ends in `change` (a file) or `cancel` (none) — and the app
        // listened only for `change`. So an engine that accepts `showPicker()` and
        // then dismisses the chooser itself produced no dialog, no exception, no
        // console entry and no status: nothing anywhere. Reported from Android as
        // a button that does nothing, and it survived a `showPicker()` fix because
        // nothing was ever *refused*; it was accepted and instantly withdrawn.
        //
        // A *slow* cancel is a person changing their mind and is deliberately
        // silent — announcing it would put an error on the screen of everyone who
        // ever backs out of a file dialog, which is the cry-wolf failure this repo
        // keeps recording. The interval is the only discriminator the platform
        // offers; nothing in the event says whether a chooser was painted.
        {
            let (attempt, wake, forget) = (attempt.clone(), wake.clone(), forget.clone());
            util::listen(&input, "cancel", move |_| {
                let elapsed = js_sys::Date::now() - asked_at;
                if elapsed < crate::domain::files::file_offer::PICKER_AUTO_DISMISS_MS {
                    let why = crate::domain::files::file_offer::picker_auto_dismissed_message(elapsed);
                    web_sys::console::error_1(&format!("file picker auto-dismissed: {why}").into());
                    attempt.set_failed("", &why);
                    wake();
                }
                forget();
            }, &listeners);
        }
        // Replaces (and so drops) the last press's chooser if it never answered.
        slots_rc.borrow_mut().insert(field.clone(), util::Chooser { input: input.clone(), listeners });

        let Ok(el) = input.dyn_into::<web_sys::HtmlElement>() else { return };
        if let Err(reason) = util::show_file_picker(&el) {
            // Nothing opened, so nothing will answer: forget it now.
            slots_rc.borrow_mut().remove(&field);
            // No filename yet — nothing was chosen. The slot renders the
            // reason, which is the entire improvement over silence.
            attempt.set_failed("", &reason);
            web_sys::console::error_1(&format!("file picker refused: {reason}").into());
            wake();
        }
    });
}

/// Waking the window is a **dirty mark, not a repaint**. Sections rebuild
/// only when their `WindowWatch` says so, and `offer_attempt` lives in
/// memory precisely so it never becomes a tree entity — so no write fires
/// and no subscription fires. A bare `repaint()` schedules a frame that then
/// rebuilds nothing, which is the same silence one layer in. The window's
/// action handler marks itself dirty for any event it receives, so this
/// rides that; the app-side half of the same slot pokes the `DirtyFlag`
/// directly, which the DOM has no handle on.
fn picker_wake(ctx: &DomCtx) -> std::rc::Rc<dyn Fn()> {
    let rp = ctx.repaint.clone();
    let actions = ctx.actions.clone();
    let window_id = ctx.window_id;
    std::rc::Rc::new(move || {
        actions.push(Action::WindowEvent {
            window_id,
            event: "ft_wake".into(),
            value: String::new(),
        });
        rp();
    })
}

/// ⭐ `B-148` — choose several files or a whole folder and get their **handles**,
/// never their bytes: `on_files` gets `(name or folder path, File)` for the whole
/// choice at once, and whoever takes them reads each on its turn. Reading every
/// file of a folder here is what crashed a 1,300-file upload.
pub(crate) fn file_picker_handles(
    parent: &Element,
    ctx: &DomCtx,
    label: &str,
    kind: components::ButtonKind,
    field: &str,
    pick: Pick,
    on_files: impl Fn(Vec<(String, web_sys::File)>) + 'static,
) {
    let on_change = move |inp: &web_sys::HtmlInputElement| {
        let Some(files) = inp.files() else { return };
        let picked: Vec<(String, web_sys::File)> = (0..files.length())
            .filter_map(|i| files.get(i))
            .map(|file| {
                let name = if pick == Pick::Folder {
                    js_sys::Reflect::get(&file, &wasm_bindgen::JsValue::from_str("webkitRelativePath"))
                        .ok()
                        .and_then(|v| v.as_string())
                        .filter(|p| !p.is_empty())
                        .unwrap_or_else(|| file.name())
                } else {
                    file.name()
                };
                (name, file)
            })
            .collect();
        // The same files chosen again must fire `change` again.
        inp.set_value("");
        if !picked.is_empty() {
            on_files(picked);
        }
    };
    let (attempt, wake) = (ctx.offer_attempt.clone(), picker_wake(ctx));
    picker_shell(parent, ctx, label, kind, field, pick, attempt, wake, std::rc::Rc::new(on_change));
}

/// [`file_picker`], choosing several files or a whole folder. `on_file` is
/// called once per file, with its name — or, for [`Pick::Folder`], its path.
pub(crate) fn file_picker_with(
    parent: &Element,
    ctx: &DomCtx,
    label: &str,
    kind: components::ButtonKind,
    field: &str,
    pick: Pick,
    on_file: impl Fn(String, Vec<u8>) + 'static,
) {
    let (attempt, wake) = (ctx.offer_attempt.clone(), picker_wake(ctx));
    let on_file = std::rc::Rc::new(on_file);
    let on_change = {
        let (attempt, wake) = (attempt.clone(), wake.clone());
        move |inp: &web_sys::HtmlInputElement| {
        let Some(files) = inp.files() else { return };
        let count = if pick == Pick::One { files.length().min(1) } else { files.length() };
        for i in 0..count {
        let Some(file) = files.get(i) else { continue };
        let filename = if pick == Pick::Folder {
            js_sys::Reflect::get(&file, &wasm_bindgen::JsValue::from_str("webkitRelativePath"))
                .ok()
                .and_then(|v| v.as_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| file.name())
        } else {
            file.name()
        };

        // Refuse on size BEFORE reading. `offer_file` refuses too and is the
        // authority, but it can only do so once the bytes are already in wasm
        // memory — and a camera-sized file is exactly where a phone's tab dies
        // partway through, which is indistinguishable from the button doing
        // nothing. `File.size` is free and needs no read.
        let size = file.size() as u64;
        if size > crate::base::bytes::MAX_OFFER_BYTES {
            attempt.set_failed(&filename, &crate::domain::files::file_offer::too_large_message(&filename, size));
            wake();
            continue;
        }

        // Say that something is happening the moment a file is chosen. On a
        // phone this read is the slow step, and the silence across it is most of
        // what "the button doesn't work" meant.
        attempt.set_reading(&filename);
        wake();

        let on_file = on_file.clone();
        let attempt = attempt.clone();
        let wake = wake.clone();
        // Consume the (fallible) array_buffer promise via JsFuture — a
        // dropped rejecting promise would reload the whole app (index.html
        // unhandledrejection guard).
        wasm_bindgen_futures::spawn_local(async move {
            match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buf) => on_file(filename, js_sys::Uint8Array::new(&buf).to_vec()),
                Err(e) => {
                    // A read that fails has no action to ride, so without this
                    // it reached the user through the console and nowhere else.
                    let why = format!("{e:?}");
                    web_sys::console::error_1(
                        &format!("file read failed for {}: {:?}", filename, e).into(),
                    );
                    attempt.set_failed(&filename, &why);
                    wake();
                }
            }
        });
        }
        // The same files chosen again must fire `change` again.
        inp.set_value("");
        }
    };
    picker_shell(parent, ctx, label, kind, field, pick, attempt, wake, std::rc::Rc::new(on_change));
}

fn render_upload_controls(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let peer_id = output.peer_id.clone();
    let target = output.selected_target.clone();
    let prefix = output.share_prefix.clone();
    let window_id = ctx.window_id;
    file_picker(
        parent,
        ctx,
        &crate::i18n::t("filetransfer.upload_file", &[]),
        components::ButtonKind::Secondary,
        "ft-upload",
        move |filename, bytes| {
            if target.is_empty() {
                return;
            }
            actions.push(Action::UploadFile {
                peer_id: peer_id.clone(),
                handler_uri: crate::domain::files::local_files::handler_uri(&target),
                path: format!("{}{}", prefix, filename),
                bytes,
                window_id,
            });
            rp();
        },
    );
}

/// **Offer a file** — the serving half, and the only send that works between
/// two browsers (neither mounts a `host/filesystem` share for the other to write
/// into). Publishing is untargeted: the file goes up on *our* side and any peer
/// we are willing to be read by can pull it, which is why this card renders with
/// no target selected and outside the authorization gate.
///
/// The list below the button is not decoration — it is the only place a person
/// can see **what strangers can read from them**, and the only place to take it
/// back down.
fn render_offer_controls(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("filetransfer.offering", &[]));
    card.set_attribute("data-key", "ft-offer").ok();

    // State the ceiling before the picker, not after a refusal (D13): the
    // model's limit, formatted here, so the two can never disagree.
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::NOTE).ok();
    util::set_text(
        &hint,
        &crate::i18n::t(
            "filetransfer.offer_hint",
            &[("limit", &human_size(output.offer_limit))],
        ),
    );
    util::append(&card, &hint);

    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let peer_id = output.peer_id.clone();
        file_picker(
            &card,
            ctx,
            &crate::i18n::t("filetransfer.offer_file", &[]),
            components::ButtonKind::Primary,
            "ft-offer",
            move |filename, bytes| {
                actions.push(Action::OfferFile {
                    peer_id: peer_id.clone(),
                    filename,
                    bytes,
                });
                rp();
            },
        );
    }
    // A file already in this entity system — an app's output, a save — is
    // offered from File Manager, where those files live.
    util::append(&card, &open_files_button(ctx, "filetransfer.offer_from_files", "ft-offer-from-files"));

    render_offer_status(&card, ctx);

    if output.own_offers.is_empty() {
        util::append(&card, &components::empty(&crate::i18n::t("filetransfer.offer_none", &[])));
    } else {
        let (table, tbody) = components::file_list(
            &crate::i18n::t("filetransfer.col_file", &[]),
            &[(&crate::i18n::t("filetransfer.col_size", &[]), true)],
        );
        for offer in &output.own_offers {
            // Download: how a file an app handed the host leaves a
            // phone. Same hook convention as the stop button below.
            let save = components::file_action(&crate::i18n::t("filetransfer.save_to_device", &[]));
            save.set_attribute("data-field", "ft-save-offer").ok();
            save.set_attribute("data-offer-name", &offer.name).ok();
            {
                let actions = ctx.actions.clone();
                let rp = ctx.repaint.clone();
                let peer_id = output.peer_id.clone();
                let offer_id = offer.id.clone();
                let filename = offer.name.clone();
                let (owner, wid) = (ctx.offer_attempt.owner.clone(), ctx.window_id);
                ctx.listen(&save, "click", move |_| {
                    owner.claim(wid);
                    actions.push(Action::SaveOwnOffer {
                        peer_id: peer_id.clone(),
                        offer_id: offer_id.clone(),
                        filename: filename.clone(),
                    });
                    rp();
                });
            }
            let stop = components::file_action(&crate::i18n::t("filetransfer.stop_offering", &[]));
            // The hook goes on the button that carries the handler, and it
            // carries the FILE's name: an offer's id is a content hash, so the
            // name is the only handle a person (or a harness) has.
            stop.set_attribute("data-field", "ft-stop-offer").ok();
            stop.set_attribute("data-offer-name", &offer.name).ok();
            let actions = ctx.actions.clone();
            let rp = ctx.repaint.clone();
            let peer_id = output.peer_id.clone();
            let offer_id = offer.id.clone();
            let filename = offer.name.clone();
            ctx.listen(&stop, "click", move |_| {
                actions.push(Action::WithdrawOffer {
                    peer_id: peer_id.clone(),
                    offer_id: offer_id.clone(),
                    filename: filename.clone(),
                });
                rp();
            });

            // The file's name, and under it the app it came from when an app
            // handed it over — so app output does not read as something the
            // person offered by hand.
            let from = offer.source.as_ref().map(|app| crate::i18n::t("filetransfer.from_app", &[("app", app)]));
            let buttons = components::file_actions();
            util::append(&buttons, &save);
            util::append(&buttons, &stop);
            let row = components::file_row(
                ctx,
                components::FileRow {
                    group: crate::base::file_types::group_of(&offer.name),
                    name: &offer.name,
                    detail: from.as_deref(),
                    cells: vec![components::FileCell::Text { text: human_size(offer.size), numeric: true }],
                    open: None,
                    actions: Some(buttons),
                },
            )
            .tr;
            // Row-level hook too: a harness asserting "this file is offered"
            // should not have to find the button to see the row.
            row.set_attribute("data-field", "ft-offer-row").ok();
            row.set_attribute("data-offer-name", &offer.name).ok();
            // Keyed: Stop on one offer must not leave focus on the next one's.
            row.set_attribute("data-key", &format!("ft-offer-{}", offer.id)).ok();
            util::append(&tbody, &row);
        }
        util::append(&card, &table);
    }

    util::append(parent, &card);
}

/// Files apps kept **privately** (`crate::domain::files::kept_files`) live in File Manager now,
/// one home for this device's own files; this card only says how many there are
/// and opens it. Nothing renders when there are none.
fn render_kept_files(parent: &Element, output: &FileTransferOutput, ctx: &DomCtx) {
    if output.kept_files.is_empty() {
        return;
    }
    let card = components::card(&crate::i18n::t("filetransfer.kept_title", &[]));
    card.set_attribute("data-field", "ft-kept-pointer").ok();
    card.set_attribute("data-key", "ft-kept").ok();
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::NOTE).ok();
    util::set_text(&hint, &crate::i18n::t("filetransfer.kept_moved", &[("n", &output.kept_files.len().to_string())]));
    util::append(&card, &hint);
    util::append(&card, &open_files_button(ctx, "filetransfer.open_files", "ft-open-files"));
    util::append(parent, &card);
}

/// Opens File Manager, or shows the one already open.
fn open_files_button(ctx: &DomCtx, label_key: &str, field: &str) -> Element {
    let b = components::button_el(&crate::i18n::t(label_key, &[]), components::ButtonKind::Secondary);
    b.set_attribute("data-field", field).ok();
    ctx.on_action(&b, "click", Action::OpenWindow { type_name: crate::shell::views::files::TYPE_NAME });
    b
}

/// What became of the last file offered, **beside the button that offered it**.
///
/// Every failure this button has — a file over the ceiling, an unrouted local
/// peer, a refused ingest, a read the browser could not complete — used to
/// arrive only as a line in the Results pane at the bottom of the window, and
/// on a phone that is not where anyone is looking. It was reported as *"I hit
/// the button, it doesn't work, doesn't give an error, doesn't show anything"*,
/// which is a correct report about the feedback whatever the cause turns out to
/// be.
///
/// **Success renders nothing.** The offer appears as a row in the table
/// immediately below, which is the authority on what is being served — a
/// success line above a list containing the same file is noise, and worse, it
/// would survive a withdrawal and contradict the list it sits on.
pub(crate) fn render_offer_status(parent: &Element, ctx: &DomCtx) {
    use crate::adapters::runtime::offer_attempt::OfferOutcome;
    let Some((filename, outcome)) = ctx.offer_attempt.read() else { return };
    // Pressed in another window: its outcome shows there (`B-262`).
    if !ctx.offer_attempt.owner.shown_in(ctx.window_id) {
        return;
    }
    let el = match outcome {
        // The catalog's own "Loading…" plus the file, because on a slow read
        // the *name* is what tells the user the right file was picked.
        OfferOutcome::Reading | OfferOutcome::Preparing | OfferOutcome::Saving => {
            // Slot + punctuation composition, not prose — both halves are
            // already a catalog string and a filename.
            components::loading(&format!("{filename} — {}", crate::i18n::t("state.loading", &[]))) // i18n-ignore
        }
        // The reason is model English inside a localized frame, the same known
        // shape as the port-mapping row's `{why}`. A translated "it failed" with
        // the reason dropped would be worse.
        OfferOutcome::Failed(why) | OfferOutcome::SaveFailed(why) => components::error(&why),
        OfferOutcome::Offered(_) | OfferOutcome::Saved(_) => return,
    };
    el.set_attribute("data-field", "ft-offer-status").ok();
    el.set_attribute("data-key", "ft-offer-status").ok();
    util::append(parent, &el);
}

fn render_results(parent: &Element, output: &FileTransferOutput) {
    // A bounded group like its siblings (S2) — the results pane is the
    // window's feedback surface, not a floating tail.
    let card = components::card(&crate::i18n::t("filetransfer.results", &[]));
    card.set_attribute("data-key", "ft-results").ok();

    let pre = util::create_element("pre");
    pre.set_attribute("style", theme::PRE_OUTPUT).ok();
    // The window's feedback surface — where "✓ saved …" lands, and what a gate
    // reads to know a pull finished rather than merely started.
    pre.set_attribute("data-field", "ft-results").ok();
    if output.events.is_empty() {
        pre.set_inner_html(&format!(
            "<span style='color:var(--text-dim, #888)'>{}</span>",
            util::escape_html(&crate::i18n::t("filetransfer.no_results", &[]))
        ));
    } else {
        let mut html = String::new();
        for entry in &output.events {
            let color = event_log::color_for(entry.category);
            let escaped = util::escape_html(&entry.message);
            html.push_str(&format!("<span style='color:{}'>{}</span>\n", color, escaped));
        }
        pre.set_inner_html(&html);
    }
    util::append(&card, &pre);
    util::append(parent, &card);
    util::schedule_scroll_to_bottom(&pre);
}
