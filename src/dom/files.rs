//! Files window DOM renderer — pure consumer of
//! [`FilesOutput`](crate::views::files::output::FilesOutput).
//!
//! Places as filter chips, then the files in the selected place, each row
//! carrying exactly the actions its kind permits (`file_kinds::FileRef::actions`).
//! Every place says, in one line, whether other devices can see what is in it —
//! the private/listed distinction is the thing a person most needs to know
//! before pressing anything.

use crate::action::Action;
use crate::dom::components::{self, ButtonKind};
use crate::dom::theme;
use crate::dom::util::{self, DomCtx};
use crate::file_kinds::{FileAction, FileRef, FileRow, Place};
use crate::user_files::PrivateStore;
use crate::views::files::output::{FilesNotice, FilesOutput};
use crate::views::files::shared::{Load, SharedOutput};
use crate::views::files::{self, AddInbox, Inbox};

use web_sys::Element;

pub(crate) fn place_label(place: Place) -> String {
    crate::i18n::t(
        match place {
            Place::MyFiles => "files.place_my_files",
            Place::AppFiles => "files.place_app_files",
            Place::Saves => "files.place_saves",
            Place::Workspace => "files.place_workspace",
            Place::Offered => "files.place_offered",
        },
        &[],
    )
}

fn place_hint(place: Place) -> String {
    crate::i18n::t(
        match place {
            Place::MyFiles => "files.hint_my_files",
            Place::AppFiles => "files.hint_app_files",
            Place::Saves => "files.hint_saves",
            Place::Workspace => "files.hint_workspace",
            Place::Offered => "files.hint_offered",
        },
        &[],
    )
}

pub fn render(container: &Element, output: &FilesOutput, ctx: &DomCtx, inbox: Inbox, adds: AddInbox) {
    util::clear_children(container);
    let wrapper = util::create_element_with_class("div", "files");
    wrapper.set_attribute("style", theme::SECTION).ok();
    wrapper.set_attribute("data-field", "files-window").ok();

    let header = util::create_element("div");
    header.set_attribute("style", theme::HEADER_ROW).ok();
    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::TITLE_INLINE).ok();
    util::set_text(&h2, &crate::i18n::t("window.files", &[]));
    util::append(&header, &h2);
    util::append(&wrapper, &header);

    let bar = components::filter_bar();
    bar.set_attribute("data-field", "files-places").ok();
    for (place, count) in &output.counts {
        let chip = components::filter_chip(
            ctx,
            &place_label(*place),
            *count,
            output.shared.is_none() && *place == output.place,
            files::PLACE_EVENT,
            place.key(),
        );
        util::append(&bar, &chip);
    }
    // ⭐ *Shared with me* — last, because it is the one chip that is not this
    // device's. ⛔ Its count is drawn only once every peer asked has answered:
    // a `0` while they are still answering is a claim about their folders that
    // nobody has made.
    let label = crate::i18n::t("files.place_shared_with_me", &[]);
    let found = output.shared.as_ref().map(|s| {
        s.owners.iter().map(|(_, _, l)| if let Load::Ready(f) = l { f.len() } else { 0 }).sum::<usize>()
    });
    let chip = components::filter_chip(
        ctx,
        &label,
        found.unwrap_or(0),
        output.shared.is_some(),
        files::shared::SHARED_EVENT,
        "shared-with-me",
    );
    if output.shared.as_ref().map_or(true, |s| s.loading()) {
        util::set_text(&chip, &label);
    }
    util::append(&bar, &chip);
    util::append(&wrapper, &bar);

    if let Some(shared) = &output.shared {
        if let Some(notice) = &output.notice {
            let el = match notice {
                FilesNotice::Info(msg) => components::success(msg),
                FilesNotice::Error(msg) => components::error(msg),
            };
            el.set_attribute("data-field", "files-notice").ok();
            util::append(&wrapper, &el);
        }
        render_shared(&wrapper, shared, ctx);
        util::append(container, &wrapper);
        return;
    }

    let hint_row = util::create_element("div");
    hint_row.set_attribute("style", theme::ROW_INLINE).ok();
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    hint.set_attribute("data-field", "files-place-hint").ok();
    util::set_text(&hint, &place_hint(output.place));
    util::append(&hint_row, &hint);
    // Everything in this place, as one archive a person can open anywhere: a
    // `.zip` first, because it is the one every desktop opens by double-click
    // (Windows 10's Explorer cannot open a `.tar.gz`).
    if !output.rows.is_empty() {
        for (key, field, event) in [
            ("files.export_zip", "files-export-zip", files::EXPORT_ZIP_EVENT),
            ("files.export_tar", "files-export-tar", files::EXPORT_TAR_EVENT),
        ] {
            let b = components::button_el(&crate::i18n::t(key, &[]), ButtonKind::Small);
            b.set_attribute("data-field", field).ok();
            ctx.on_window_event(&b, "click", event, output.place.key());
            util::append(&hint_row, &b);
        }
    }
    util::append(&wrapper, &hint_row);

    if output.place == Place::Saves {
        render_import(&wrapper, ctx, inbox);
    }
    if output.place == Place::MyFiles {
        render_add(&wrapper, ctx, adds.clone(), output);
    }
    // A file dropped anywhere on the window lands in My files, whichever place
    // is showing: dropping is the gesture, and making someone switch places
    // before it works would be a trap.
    wire_drop(&wrapper, ctx, adds);

    crate::dom::file_transfer::render_offer_status(&wrapper, ctx);
    if let Some(notice) = &output.notice {
        let el = match notice {
            FilesNotice::Info(msg) => components::success(msg),
            FilesNotice::Error(msg) => components::error(msg),
        };
        el.set_attribute("data-field", "files-notice").ok();
        util::append(&wrapper, &el);
    }

    // ⭐ `B-83`: where in the place we are. Drawn only when there is somewhere
    // to go back to, so a flat place looks exactly as it did.
    if !output.cwd.is_empty() {
        util::append(&wrapper, &render_crumbs(output, ctx));
    }

    // ⭐⭐ **Who can see this folder** (`B-9`, F-7) — drawn inside one of the
    // person's folders and nowhere else, because a *place* is a lens and has no
    // audience to speak of.
    // ⭐⭐ A folder that follows another peer's says whose, and what its last
    // sync found — above who-can-see-it, because it is the more surprising fact.
    if let Some(kept) = &output.kept {
        util::append(&wrapper, &render_kept(kept, ctx));
    }
    if let Some(sharing) = &output.folder_sharing {
        util::append(&wrapper, &render_folder_sharing(sharing, ctx));
    }

    // ⛔ **F-8** — a row that does not decode costs that row, and the person is
    // told. Drawn above the list, because the claim it corrects is about what
    // the list does *not* show: a person cannot tell an empty folder from a
    // folder whose listing failed.
    if !output.unreadable.is_empty() {
        let names: Vec<&str> = output.unreadable.iter().map(|(path, _)| path.as_str()).collect();
        let warn = components::error(&crate::i18n::t(
            "files.unreadable_rows",
            &[("n", &output.unreadable.len().to_string()), ("names", &names.join(", "))], // i18n-ignore — a separator between file paths
        ));
        warn.set_attribute("data-field", "files-unreadable").ok();
        util::append(&wrapper, &warn);
    }

    if output.rows.is_empty() && output.folder.folders.is_empty() {
        let empty = components::empty(&crate::i18n::t("files.empty", &[]));
        empty.set_attribute("data-field", "files-empty").ok();
        util::append(&wrapper, &empty);
    } else {
        let (table, tbody) = components::table(&[
            &crate::i18n::t("filetransfer.col_file", &[]),
            &crate::i18n::t("filetransfer.col_size", &[]),
            "",
        ]);
        // ⭐ Folders first, then the files directly in this folder — both
        // already sorted by `file_tree`, so a render is a walk and never a sort.
        for sub in &output.folder.folders {
            util::append(&tbody, &render_folder_row(sub, ctx));
        }
        for row in &output.folder.files {
            util::append(&tbody, &render_row(row, output, ctx));
        }
        util::append(&wrapper, &table);
    }

    let note = util::create_element("p");
    note.set_attribute("style", theme::NOTE).ok();
    util::set_text(&note, &crate::i18n::t("files.private_note", &[]));
    util::append(&wrapper, &note);

    util::append(container, &wrapper);
}

/// Bring a file from this device into My files — privately. The drop hint
/// beside it says the other way in, and ⭐ *New folder* is beside both
/// (`B-106`): making a folder is `APP-CONVENTION-FILES` F-1's person act, and
/// where a picked file lands is *the folder you are looking at*.
fn render_add(parent: &Element, ctx: &DomCtx, adds: AddInbox, output: &FilesOutput) {
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let window_id = ctx.window_id;
    let attempt = ctx.offer_attempt.clone();
    crate::dom::file_transfer::file_picker(
        &row,
        ctx,
        &crate::i18n::t("files.add_file", &[]),
        ButtonKind::Primary,
        "files-add",
        move |name, bytes| {
            attempt.clear();
            adds.borrow_mut().push((name, Ok(bytes)));
            actions.borrow_mut().push(Action::WindowEvent {
                window_id,
                event: files::ADD_EVENT.into(),
                value: String::new(),
            });
            rp();
        },
    );
    // ⭐ New folder. A folder is only ever made at the TOP of `files/` — F-1 has
    // folders, and what is inside one is a directory, which nothing attaches to
    // by identity. So the button is drawn at the root of the place only, rather
    // than offering an act that would have to mean something different one level
    // down.
    if output.cwd.is_empty() {
        let new_folder = components::button_el(&crate::i18n::t("files.new_folder", &[]), ButtonKind::Small);
        new_folder.set_attribute("data-field", "files-new-folder").ok();
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        let ask = crate::i18n::t("files.folder_name", &[]);
        ctx.listen(&new_folder, "click", move |_| {
            // The engine's own prompt, as `files.confirm_remove` uses its
            // confirm: a modal of our own is a window-manager feature, and this
            // act is one line of text.
            let typed = web_sys::window()
                .and_then(|w| w.prompt_with_message(&ask).ok())
                .flatten()
                .unwrap_or_default();
            if typed.trim().is_empty() {
                return;
            }
            actions.borrow_mut().push(Action::WindowEvent {
                window_id,
                event: files::NEW_FOLDER_EVENT.into(),
                value: typed,
            });
            rp();
        });
        util::append(&row, &new_folder);
    }

    let hint = util::create_element("span");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("files.drop_hint", &[]));
    util::append(&row, &hint);
    util::append(parent, &row);
}

/// Files dropped onto the window. Every file is read, size-checked first (a
/// camera-sized file must be refused before it is read into a phone's memory),
/// and queued for the window; the window keeps them.
fn wire_drop(wrapper: &Element, ctx: &DomCtx, adds: AddInbox) {
    use wasm_bindgen::JsCast;
    let over = |el: &Element, on: bool| {
        if on {
            el.set_attribute("data-drop-over", "").ok();
        } else {
            el.remove_attribute("data-drop-over").ok();
        }
    };
    {
        let el = wrapper.clone();
        ctx.listen(wrapper, "dragover", move |ev| {
            ev.prevent_default();
            over(&el, true);
        });
    }
    {
        let el = wrapper.clone();
        ctx.listen(wrapper, "dragleave", move |ev| {
            // Leaving a child is not leaving the window.
            let inside = ev
                .dyn_ref::<web_sys::DragEvent>()
                .and_then(|d| d.related_target())
                .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                .is_some_and(|n| el.contains(Some(&n)));
            if !inside {
                over(&el, false);
            }
        });
    }
    let el = wrapper.clone();
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let window_id = ctx.window_id;
    ctx.listen(wrapper, "drop", move |ev| {
        ev.prevent_default();
        over(&el, false);
        let Some(files) = ev.dyn_ref::<web_sys::DragEvent>().and_then(|d| d.data_transfer()).and_then(|t| t.files()) else {
            return;
        };
        let wake = {
            let actions = actions.clone();
            let rp = rp.clone();
            move || {
                actions.borrow_mut().push(Action::WindowEvent {
                    window_id,
                    event: files::ADD_EVENT.into(),
                    value: String::new(),
                });
                rp();
            }
        };
        for i in 0..files.length() {
            let Some(file) = files.get(i) else { continue };
            let name = file.name();
            let size = file.size() as u64;
            if size > crate::file_offer::MAX_OFFER_BYTES {
                adds.borrow_mut().push((name.clone(), Err(crate::file_offer::too_large_message(&name, size))));
                wake();
                continue;
            }
            let adds = adds.clone();
            let wake = wake.clone();
            // Consume the (fallible) promise: a dropped rejecting promise reloads
            // the app (index.html's unhandledrejection guard).
            wasm_bindgen_futures::spawn_local(async move {
                let got = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
                    .await
                    .map(|buf| js_sys::Uint8Array::new(&buf).to_vec())
                    .map_err(|e| format!("{e:?}"));
                adds.borrow_mut().push((name, got));
                wake();
            });
        }
    });
}

/// The other half of the USB flow: pick a `.entitysave` file from this device.
fn render_import(parent: &Element, ctx: &DomCtx, inbox: Inbox) {
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let window_id = ctx.window_id;
    let attempt = ctx.offer_attempt.clone();
    crate::dom::file_transfer::file_picker(
        &row,
        ctx,
        &crate::i18n::t("files.import_save", &[]),
        ButtonKind::Secondary,
        "files-import-save",
        move |name, bytes| {
            // The picker reports a slow read on the shared offer slot; this is
            // not an offer, so the slot is cleared once the bytes are here and
            // the window's own notice takes over.
            attempt.clear();
            *inbox.borrow_mut() = Some((name, bytes));
            actions.borrow_mut().push(Action::WindowEvent {
                window_id,
                event: files::IMPORT_EVENT.into(),
                value: String::new(),
            });
            rp();
        },
    );
    util::append(parent, &row);
}

/// The glyph that says *this row is a folder*.
///
/// ⚠ **A glyph and not a word, deliberately.** This surface adds **no new
/// i18n key** (`B-83` increment 5): the catalogs are 30 overlays under a parity
/// gate plus an own-script check, and a folder's name, its size and its
/// clickability already carry the meaning. When the folder surface gets a copy
/// pass it can have its own strings, translated by someone who speaks the
/// languages — guessing 13 non-Latin translations is how `" backend מערכת"`
/// shipped.
const FOLDER_GLYPH: &str = "\u{1f4c1}";

/// Where in the place we are, as a row of crumbs — the place itself, then each
/// path segment, each one walking back to that level.
///
/// The place's own label is the root crumb, so no new string is needed and the
/// chip and the crumb say the same word about the same thing.
fn render_crumbs(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    row.set_attribute("data-field", "files-crumbs").ok();

    let root = components::button_el(&place_label(output.place), ButtonKind::Small);
    root.set_attribute("data-field", "files-crumb").ok();
    root.set_attribute("data-crumb-path", "").ok();
    ctx.on_window_event(&root, "click", files::FOLDER_EVENT, "");
    util::append(&row, &root);

    let mut walked = String::new();
    let segments: Vec<&str> = output.cwd.split('/').filter(|s| !s.is_empty()).collect();
    for (i, segment) in segments.iter().enumerate() {
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(segment);

        let sep = util::create_element("span");
        sep.set_attribute("style", theme::HINT).ok();
        util::set_text(&sep, "/"); // i18n-ignore — a path separator, not prose
        util::append(&row, &sep);

        // ⭐ `B-106`: one of the person's folders is addressed by its **id**, so
        // the crumb for it reads the label. Everything else is a path segment
        // and is its own name.
        let shown: &str = output
            .folder_labels
            .iter()
            .find(|(id, _)| id == segment)
            .map(|(_, label)| label.as_str())
            .unwrap_or(segment);

        // The last crumb is where we already are: a label, not a button. A
        // control that does nothing is worse than no control.
        if i + 1 == segments.len() {
            let here = util::create_element("span");
            here.set_attribute("data-field", "files-crumb-here").ok();
            util::set_text(&here, shown);
            util::append(&row, &here);
        } else {
            let b = components::button_el(shown, ButtonKind::Small);
            b.set_attribute("data-field", "files-crumb").ok();
            b.set_attribute("data-crumb-path", &walked).ok();
            ctx.on_window_event(&b, "click", files::FOLDER_EVENT, &walked);
            util::append(&row, &b);
        }
    }
    row
}

/// ⭐⭐ **Who can see this folder, and the two acts that change it** (`B-9`'s
/// rule in product form: the folder is a place, the **grant** is the authority).
///
/// ⛔ **It says what is true, in a person's words, and it never says
/// *private*.** The sentence for an unshared folder is *"only this device can
/// see this folder"* — a claim about *this* device, which is the thing we know.
/// *Private* would be a claim about everybody else, and `§4.2a` forbids a
/// surface making one (`AP81`: a disclosure surface shows what the host
/// granted).
fn render_folder_sharing(
    sharing: &crate::views::files::output::FolderSharing,
    ctx: &DomCtx,
) -> Element {
    // `components::card` — the ONE way this repo draws "a group of related
    // controls" (S2), so this panel cannot float between the other cards with
    // its own border.
    let box_el = components::card("");
    let _ = box_el.set_attribute("data-field", "files-folder-sharing");
    let _ = box_el.set_attribute("data-folder-id", &sharing.folder_id);
    let _ = box_el.set_attribute("data-shared-count", &sharing.shared_with.len().to_string());

    if sharing.shared_with.is_empty() {
        let line = util::create_element("p");
        line.set_attribute("style", theme::HINT).ok();
        let _ = line.set_attribute("data-field", "files-shared-with-nobody");
        util::set_text(&line, &crate::i18n::t("files.shared_with_nobody", &[]));
        util::append(&box_el, &line);
    } else {
        let head = util::create_element("p");
        head.set_attribute("style", theme::HINT).ok();
        util::set_text(&head, &crate::i18n::t("files.shared_with", &[]));
        util::append(&box_el, &head);
        for (pid, name) in &sharing.shared_with {
            let row = util::create_element("div");
            row.set_attribute("style", theme::ROW_INLINE).ok();
            let _ = row.set_attribute("data-field", "files-shared-with-row");
            let _ = row.set_attribute("data-peer", pid);
            let who = util::create_element("span");
            util::set_text(&who, name);
            util::append(&row, &who);
            // *Stop sharing* — the same word the Sharing window uses for the
            // same act on the same record, because they are one act.
            let stop = components::button_el(
                &crate::i18n::t("sharing.stop_sharing", &[]),
                ButtonKind::Destructive,
            );
            let _ = stop.set_attribute("data-field", "files-stop-sharing");
            ctx.on_window_event(&stop, "click", files::SHARE_FOLDER_EVENT, &format!("drop|{pid}"));
            util::append(&row, &stop);
            util::append(&box_el, &row);
        }
    }

    // ⭐ F-12's versions grant: *may they keep it in sync*. One answer for the
    // whole list (it is on the one share record), so it is drawn once, and only
    // once somebody is on the list to be allowed.
    if !sharing.shared_with.is_empty() {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-share-sync");
        let _ = row.set_attribute("data-syncable", if sharing.syncable { "on" } else { "off" });
        let line = util::create_element("span");
        line.set_attribute("style", theme::HINT).ok();
        let (said, press, value) = if sharing.syncable {
            ("files.sync_on_note", "files.sync_toggle_off", "sync|off")
        } else {
            ("files.sync_off_note", "files.sync_toggle_on", "sync|on")
        };
        util::set_text(&line, &crate::i18n::t(said, &[]));
        util::append(&row, &line);
        let toggle = components::button_el(&crate::i18n::t(press, &[]), ButtonKind::Small);
        let _ = toggle.set_attribute("data-field", "files-share-sync-toggle");
        ctx.on_window_event(&toggle, "click", files::SHARE_FOLDER_EVENT, value);
        util::append(&row, &toggle);
        util::append(&box_el, &row);
    }

    // The act. No candidates means nobody to offer it to, and a picker with no
    // options plus a button that cannot work is the dead-control disease.
    if !sharing.candidates.is_empty() {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let options: Vec<(&str, &str)> =
            sharing.candidates.iter().map(|(pid, name)| (pid.as_str(), name.as_str())).collect();
        let picker = components::select(ctx, &options, &sharing.selected, files::SHARE_TARGET_EVENT);
        let _ = picker.set_attribute("data-field", "files-share-target");
        util::append(&row, &components::field(&crate::i18n::t("files.share_with", &[]), "", &picker));
        let share = components::button_el(&crate::i18n::t("files.share_folder", &[]), ButtonKind::Primary);
        let _ = share.set_attribute("data-field", "files-share-folder");
        // ⚠ The value carries the peer the picker is pointing at **as rendered**
        // — so a press acts on what the person is looking at, not on a selection
        // the window might have recomputed since.
        ctx.on_window_event(
            &share,
            "click",
            files::SHARE_FOLDER_EVENT,
            &format!("add|{}", sharing.selected),
        );
        util::append(&row, &share);
        util::append(&box_el, &row);
    }
    box_el
}

/// ⭐⭐ **A kept folder** (`B-122`): whose it follows, what the last sync found,
/// *Sync now*, and every file changed on both peers with its two choices.
///
/// ⛔ The status line says *on this peer* only off the byte pass
/// ([`crate::folder_sync::Status::kept`]); a pull that ran is never enough.
fn render_kept(kept: &crate::views::files::output::KeptView, ctx: &DomCtx) -> Element {
    let t = crate::i18n::t;
    let card = components::card("");
    let _ = card.set_attribute("data-field", "files-kept");
    let _ = card.set_attribute("data-folder-id", &kept.folder_id);
    let state = match &kept.status {
        None => "none",
        Some(s) if !s.kept => "missing",
        Some(s) if !s.current => "away",
        Some(_) => "current",
    };
    let _ = card.set_attribute("data-kept-state", state);
    let _ = card.set_attribute("data-conflicts", &kept.conflicts.len().to_string());

    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let head = util::create_element("span");
    util::set_text(&head, &t("files.kept_from", &[("name", &kept.from_name)]));
    util::append(&row, &head);
    let now = components::button_el(
        &t(if kept.syncing { "files.syncing" } else { "files.sync_now" }, &[]),
        ButtonKind::Small,
    );
    let _ = now.set_attribute("data-field", "files-sync-now");
    if kept.syncing {
        let _ = now.set_attribute("disabled", "");
    }
    ctx.on_window_event(&now, "click", files::shared::SYNC_NOW_EVENT, &kept.folder_id);
    util::append(&row, &now);
    let stop = components::button_el(&t("files.stop_keeping", &[]), ButtonKind::Small);
    let _ = stop.set_attribute("data-field", "files-stop-keeping");
    ctx.on_window_event(&stop, "click", files::shared::STOP_KEEP_EVENT, &kept.folder_id);
    util::append(&row, &stop);
    util::append(&card, &row);

    let status = match &kept.status {
        None => t("files.kept_status_none", &[]),
        Some(s) if !s.kept => t(
            "files.kept_status_missing",
            &[
                ("held", &s.held.to_string()),
                ("files", &s.files.to_string()),
                ("names", &s.missing.join(", ")), // i18n-ignore — a separator between file paths
            ],
        ),
        Some(s) if !s.current => t("files.kept_status_away", &[("name", &kept.from_name)]),
        Some(_) => t("files.kept_status_current", &[("name", &kept.from_name)]),
    };
    let line = components::hint_line(&status);
    line.set_attribute("data-field", "files-kept-status").ok();
    // The engine's own reason, for whoever asks — `F3` without putting a
    // transport error in the sentence a person reads.
    if let Some(why) = kept.status.as_ref().and_then(|s| s.why.as_deref()) {
        line.set_attribute("title", why).ok();
    }
    util::append(&card, &line);

    for c in &kept.conflicts {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-conflict");
        let _ = row.set_attribute("data-file-name", &c.path);
        let what = util::create_element("span");
        util::set_text(&what, &t("files.conflict_row", &[("name", &c.path)]));
        util::append(&row, &what);
        for (side, label, field) in [
            ("ours", t("files.conflict_keep_ours", &[]), "files-conflict-ours"),
            ("theirs", t("files.conflict_keep_theirs", &[("name", &kept.from_name)]), "files-conflict-theirs"),
        ] {
            let b = components::button_el(&label, ButtonKind::Small);
            let _ = b.set_attribute("data-field", field);
            ctx.on_window_event(
                &b,
                "click",
                files::shared::RESOLVE_EVENT,
                &format!("{side}|{}|{}", kept.folder_id, c.path),
            );
            util::append(&row, &b);
        }
        util::append(&card, &row);
    }
    card
}

/// A sub-folder, as a row in the same table as the files — one list, so a
/// person's eye does not have to cross two.
fn render_folder_row(folder: &crate::file_tree::Folder, ctx: &DomCtx) -> Element {
    let name_cell = util::create_element("div");
    // ⭐ `{glyph} {name} {count}` — the exact form `components::filter_chip`
    // uses two rows above ("`count` rides in the label deliberately: a chip
    // that says how many things it holds cannot be mistaken for a chip that is
    // broken"). Same question, same answer, no new word: this window already
    // tells a person how many things are somewhere by putting the number after
    // the name, so a folder doing it differently would be two ways to say one
    // thing (S-series).
    // ⭐ `shown()` and not `name`: one of the person's folders is keyed by its
    // opaque id and read by its label (`B-106`, `file_tree::Folder::label`).
    let label = format!("{FOLDER_GLYPH} {} {}", folder.shown(), folder.file_count()); // i18n-ignore — a glyph, a folder's own name and a count, in the `filter_chip` form
    let open = components::button_el(&label, ButtonKind::Small);
    open.set_attribute("data-field", "files-folder").ok();
    open.set_attribute("data-folder-path", &folder.path).ok();
    ctx.on_window_event(&open, "click", files::FOLDER_EVENT, &folder.path);
    util::append(&name_cell, &open);

    let tr = components::tr(vec![
        components::td(&name_cell),
        components::td_text(&crate::file_offer::human_bytes(folder.total_size())),
        components::td(&util::create_element("div")),
    ]);
    tr.set_attribute("data-field", "files-folder-row").ok();
    tr.set_attribute("data-folder-path", &folder.path).ok();
    tr
}

fn render_row(row: &FileRow, output: &FilesOutput, ctx: &DomCtx) -> Element {
    let name_cell = util::create_element("div");
    let name_el = util::create_element("div");
    util::set_text(&name_el, &row.name);
    util::append(&name_cell, &name_el);
    let mut detail = Vec::new();
    if !row.owner.is_empty() {
        detail.push(row.owner.clone());
    }
    if let Some(ms) = row.when_ms {
        detail.push(crate::dom::app_saves::stamp_label(ms));
    }
    if matches!(row.file, FileRef::Backup { .. }) {
        detail.push(crate::i18n::t("files.backup", &[]));
    }
    if !detail.is_empty() {
        let d = util::create_element("div");
        d.set_attribute("style", theme::HINT).ok();
        util::set_text(&d, &detail.join(" · ")); // i18n-ignore — separator between localized parts
        util::append(&name_cell, &d);
    }

    let buttons = util::create_element("div");
    buttons.set_attribute("style", theme::ROW_INLINE).ok();
    for action in row.file.actions() {
        if let Some(b) = action_button(action, row, output, ctx) {
            util::append(&buttons, &b);
        }
    }
    // Every file here is an entity at a path; say which, and open the tree on
    // it. A file you cannot find in the Entity Tree is not in the system.
    let tree_path = row.file.tree_path(&output.peer_id);
    let reveal = components::button_el(&crate::i18n::t("files.show_in_tree", &[]), ButtonKind::Small);
    reveal.set_attribute("data-field", "files-show-in-tree").ok();
    reveal.set_attribute("title", &tree_path).ok();
    ctx.on_action(&reveal, "click", Action::RevealInEntityTree { path: tree_path });
    util::append(&buttons, &reveal);

    let tr = components::tr(vec![
        components::td(&name_cell),
        components::td_text(&crate::file_offer::human_bytes(row.size)),
        components::td(&buttons),
    ]);
    tr.set_attribute("data-field", "files-row").ok();
    tr.set_attribute("data-file-name", &row.name).ok();
    tr.set_attribute("data-file-ref", &row.file.encode()).ok();
    tr
}

fn action_button(action: FileAction, row: &FileRow, output: &FilesOutput, ctx: &DomCtx) -> Option<Element> {
    let peer_id = output.peer_id.clone();
    let name = row.name.clone();
    let (label, field) = match action {
        FileAction::SaveToDevice => ("filetransfer.save_to_device", "files-save"),
        FileAction::DownloadSaveFile => ("files.download_save", "files-download-save"),
        FileAction::OfferToPeers => ("filetransfer.offer_to_peers", "files-offer"),
        FileAction::StopOffering => ("files.stop_offering", "files-stop-offering"),
        FileAction::Remove => ("files.remove", "files-remove"),
    };
    let kind = if action == FileAction::Remove { ButtonKind::Destructive } else { ButtonKind::Small };
    let b = components::button_el(&crate::i18n::t(label, &[]), kind);
    b.set_attribute("data-field", field).ok();
    b.set_attribute("data-file-name", &name).ok();

    match (action, &row.file) {
        (FileAction::SaveToDevice, FileRef::Kept { blob_hex, .. }) => ctx.on_action(
            &b,
            "click",
            Action::SaveKeptFile { peer_id, file_id: blob_hex.clone(), filename: name, store: PrivateStore::AppFiles },
        ),
        (FileAction::SaveToDevice, FileRef::Mine { blob_hex }) => ctx.on_action(
            &b,
            "click",
            Action::SaveKeptFile { peer_id, file_id: blob_hex.clone(), filename: name, store: PrivateStore::MyFiles },
        ),
        // ⭐ `B-106` — a file in one of the person's folders, with **no new
        // action**: its bytes are in the same `system/content` namespace
        // `PrivateStore::MyFiles` already reads (`person_files::NAMESPACE` IS
        // `user_files::NAMESPACE`), so the two existing verbs reach it. The
        // pointer rides the row rather than the ref, because this file is keyed
        // by its name (F-2) and not by its blob.
        (FileAction::SaveToDevice, FileRef::InFolder { .. }) => ctx.on_action(
            &b,
            "click",
            Action::SaveKeptFile {
                peer_id,
                file_id: row.blob_hex.clone()?,
                filename: name,
                store: PrivateStore::MyFiles,
            },
        ),
        (FileAction::OfferToPeers, FileRef::InFolder { .. }) => ctx.on_action(
            &b,
            "click",
            Action::OfferKeptFile {
                peer_id,
                file_id: row.blob_hex.clone()?,
                filename: name,
                store: PrivateStore::MyFiles,
            },
        ),
        (FileAction::SaveToDevice, FileRef::Offer { blob_hex }) => ctx.on_action(
            &b,
            "click",
            Action::SaveOwnOffer { peer_id, offer_id: blob_hex.clone(), filename: name },
        ),
        (FileAction::SaveToDevice, FileRef::Work { .. }) => {
            ctx.on_window_event(&b, "click", files::DOWNLOAD_WORK_EVENT, &row.file.encode())
        }
        (FileAction::DownloadSaveFile, _) => {
            ctx.on_window_event(&b, "click", files::DOWNLOAD_SAVE_EVENT, &row.file.encode())
        }
        (FileAction::OfferToPeers, FileRef::Kept { blob_hex, .. }) => ctx.on_action(
            &b,
            "click",
            Action::OfferKeptFile { peer_id, file_id: blob_hex.clone(), filename: name, store: PrivateStore::AppFiles },
        ),
        (FileAction::OfferToPeers, FileRef::Mine { blob_hex }) => ctx.on_action(
            &b,
            "click",
            Action::OfferKeptFile { peer_id, file_id: blob_hex.clone(), filename: name, store: PrivateStore::MyFiles },
        ),
        (FileAction::StopOffering, FileRef::Offer { blob_hex }) => ctx.on_action(
            &b,
            "click",
            Action::WithdrawOffer { peer_id, offer_id: blob_hex.clone(), filename: name },
        ),
        (FileAction::Remove, _) => {
            // Removing is the one action here that loses something; ask first,
            // naming the file.
            let actions = ctx.actions.clone();
            let rp = ctx.repaint.clone();
            let window_id = ctx.window_id;
            let value = row.file.encode();
            let question = crate::i18n::t("files.confirm_remove", &[("name", &row.name)]);
            ctx.listen(&b, "click", move |_| {
                let yes = web_sys::window()
                    .and_then(|w| w.confirm_with_message(&question).ok())
                    .unwrap_or(false);
                if yes {
                    actions.borrow_mut().push(Action::WindowEvent {
                        window_id,
                        event: files::REMOVE_EVENT.into(),
                        value: value.clone(),
                    });
                    rp();
                }
            });
        }
        // A kind/ref pairing the table does not produce: no button rather than
        // a button that does nothing.
        _ => return None,
    }
    Some(b)
}

/// ⭐ **Shared with me** — the folders other devices have shared with this one,
/// or one of them opened. Everything here is read from the owner, live.
fn render_shared(parent: &Element, shared: &SharedOutput, ctx: &DomCtx) {
    let section = util::create_element("div");
    section.set_attribute("data-field", "files-shared").ok();
    match &shared.open {
        Some(open) => render_shared_folder(&section, open, shared.open_kept_as.as_deref(), ctx),
        None => render_shared_list(&section, shared, ctx),
    }
    util::append(parent, &section);
}

/// One sentence per refusal outcome, so a permission never reads as an outage.
fn refusal(kind: &str, who: &str, why: &str) -> String {
    match kind {
        "not-shared" => crate::i18n::t("files.shared_not_shared", &[("name", who)]),
        "unreachable" => crate::i18n::t("files.shared_unreachable", &[("name", who)]),
        _ => crate::i18n::t("files.shared_faulted", &[("name", who), ("why", why)]),
    }
}

fn render_shared_list(section: &Element, shared: &SharedOutput, ctx: &DomCtx) {
    let hint_row = util::create_element("div");
    hint_row.set_attribute("style", theme::ROW_INLINE).ok();
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    hint.set_attribute("data-field", "files-place-hint").ok();
    util::set_text(&hint, &crate::i18n::t("files.hint_shared_with_me", &[]));
    util::append(&hint_row, &hint);
    let again = components::button_el(&crate::i18n::t("files.shared_refresh", &[]), ButtonKind::Small);
    again.set_attribute("data-field", "files-shared-refresh").ok();
    ctx.on_window_event(&again, "click", files::shared::SHARED_EVENT, "");
    util::append(&hint_row, &again);
    util::append(section, &hint_row);

    if shared.owners.is_empty() {
        let empty = components::empty(&crate::i18n::t("files.shared_no_devices", &[]));
        empty.set_attribute("data-field", "files-shared-no-devices").ok();
        util::append(section, &empty);
        return;
    }

    let folders: Vec<(&str, &crate::person_files::SharedFolder)> = shared
        .owners
        .iter()
        .filter_map(|(_, name, l)| match l {
            Load::Ready(fs) => Some(fs.iter().map(move |f| (name.as_str(), f))),
            _ => None,
        })
        .flatten()
        .collect();
    if !folders.is_empty() {
        let (table, tbody) = components::table(&[
            &crate::i18n::t("files.col_folder", &[]),
            &crate::i18n::t("files.col_from", &[]),
        ]);
        for (owner_name, f) in folders {
            let open = components::button_el(&format!("{FOLDER_GLYPH} {}", f.label), ButtonKind::Small); // i18n-ignore — a glyph and the folder's own name
            open.set_attribute("data-field", "files-shared-folder").ok();
            let value = format!("{}|{}", f.owner, f.folder_id);
            open.set_attribute("data-shared-folder", &value).ok();
            ctx.on_window_event(&open, "click", files::shared::SHARED_OPEN_EVENT, &value);
            let tr = components::tr(vec![components::td(&open), components::td_text(owner_name)]);
            tr.set_attribute("data-field", "files-shared-row").ok();
            util::append(&tbody, &tr);
        }
        util::append(section, &table);
    }

    let waiting = shared.owners.iter().filter(|(_, _, l)| matches!(l, Load::Loading)).count();
    if waiting > 0 {
        let el = components::loading(&crate::i18n::t("files.shared_asking", &[("n", &waiting.to_string())]));
        el.set_attribute("data-field", "files-shared-asking").ok();
        util::append(section, &el);
    }

    // ⚠ *Nothing from these devices* is ONE line, not a row per device: it is
    // the common answer, and it carries the one thing a person can do about it
    // (`B-104` — a share made after the connection reaches them on reconnect).
    let names = |pick: &dyn Fn(&Load<Vec<crate::person_files::SharedFolder>>) -> bool| -> Vec<&str> {
        shared.owners.iter().filter(|(_, _, l)| pick(l)).map(|(_, n, _)| n.as_str()).collect()
    };
    let nothing = names(&|l| match l {
        Load::Ready(fs) => fs.is_empty(),
        Load::Failed { kind, .. } => *kind == "not-shared",
        Load::Loading => false,
    });
    if !nothing.is_empty() {
        let el = components::hint_line(&crate::i18n::t(
            "files.shared_nothing_from",
            &[("names", &nothing.join(", "))], // i18n-ignore — a separator between device names
        ));
        el.set_attribute("data-field", "files-shared-nothing").ok();
        util::append(section, &el);
    }
    let away = names(&|l| matches!(l, Load::Failed { kind: "unreachable", .. }));
    if !away.is_empty() {
        let el = components::hint_line(&crate::i18n::t(
            "files.shared_away",
            &[("names", &away.join(", "))], // i18n-ignore — a separator between device names
        ));
        el.set_attribute("data-field", "files-shared-away").ok();
        util::append(section, &el);
    }
    for (_, name, l) in &shared.owners {
        if let Load::Failed { kind: "faulted", why } = l {
            let el = components::error(&refusal("faulted", name, why));
            el.set_attribute("data-field", "files-shared-faulted").ok();
            util::append(section, &el);
        }
    }
}

fn render_shared_folder(
    section: &Element,
    (folder, owner_name, listing): &(crate::person_files::SharedFolder, String, Load<crate::person_files::PeerFolderListing>),
    kept_as: Option<&str>,
    ctx: &DomCtx,
) {
    let crumbs = util::create_element("div");
    crumbs.set_attribute("style", theme::ROW_INLINE).ok();
    crumbs.set_attribute("data-field", "files-crumbs").ok();
    let back = components::button_el(&crate::i18n::t("files.place_shared_with_me", &[]), ButtonKind::Small);
    back.set_attribute("data-field", "files-shared-back").ok();
    ctx.on_window_event(&back, "click", files::shared::SHARED_OPEN_EVENT, "");
    util::append(&crumbs, &back);
    let here = util::create_element("span");
    here.set_attribute("data-field", "files-crumb-here").ok();
    util::set_text(&here, &crate::i18n::t("files.shared_folder_from", &[("folder", &folder.label), ("name", owner_name)]));
    util::append(&crumbs, &here);
    util::append(section, &crumbs);

    let note = components::hint_line(&crate::i18n::t("files.shared_live_note", &[("name", owner_name)]));
    note.set_attribute("data-field", "files-shared-live-note").ok();
    util::append(section, &note);

    // ⭐ *Keep on this peer* — or why it cannot be, or that it already is.
    if kept_as.is_some() {
        let el = components::hint_line(&crate::i18n::t("files.kept_here", &[]));
        el.set_attribute("data-field", "files-shared-kept").ok();
        util::append(section, &el);
    } else if folder.versions {
        let keep = components::button_el(&crate::i18n::t("files.keep_here", &[]), ButtonKind::Primary);
        keep.set_attribute("data-field", "files-shared-keep").ok();
        ctx.on_window_event(
            &keep,
            "click",
            files::shared::KEEP_EVENT,
            &format!("{}|{}", folder.owner, folder.folder_id),
        );
        util::append(section, &keep);
    } else {
        let el = components::hint_line(&crate::i18n::t("files.keep_live_only", &[("name", owner_name)]));
        el.set_attribute("data-field", "files-shared-live-only").ok();
        util::append(section, &el);
    }

    let listing = match listing {
        Load::Loading => {
            let el = components::loading(&crate::i18n::t("files.shared_opening", &[("name", owner_name)]));
            el.set_attribute("data-field", "files-shared-opening").ok();
            util::append(section, &el);
            return;
        }
        Load::Failed { kind, why } => {
            let el = components::error(&refusal(kind, owner_name, why));
            el.set_attribute("data-field", "files-shared-refused").ok();
            el.set_attribute("data-kind", kind).ok();
            util::append(section, &el);
            return;
        }
        Load::Ready(l) => l,
    };
    // ⛔ A capped walk is a SHORT listing, and it says so.
    if listing.truncated {
        let el = components::error(&crate::i18n::t("files.shared_truncated", &[]));
        el.set_attribute("data-field", "files-shared-truncated").ok();
        util::append(section, &el);
    }
    if !listing.unreadable.is_empty() {
        let el = components::error(&crate::i18n::t(
            "files.unreadable_rows",
            &[("n", &listing.unreadable.len().to_string()), ("names", &listing.unreadable.join(", "))], // i18n-ignore — a separator between file paths
        ));
        el.set_attribute("data-field", "files-unreadable").ok();
        util::append(section, &el);
    }
    if listing.files.is_empty() {
        let el = components::empty(&crate::i18n::t("files.empty", &[]));
        el.set_attribute("data-field", "files-empty").ok();
        util::append(section, &el);
        return;
    }
    let (table, tbody) = components::table(&[
        &crate::i18n::t("filetransfer.col_file", &[]),
        &crate::i18n::t("filetransfer.col_size", &[]),
        "",
    ]);
    for file in &listing.files {
        let save = components::button_el(&crate::i18n::t("filetransfer.save_to_device", &[]), ButtonKind::Small);
        save.set_attribute("data-field", "files-shared-save").ok();
        save.set_attribute("data-file-name", &file.rel).ok();
        ctx.on_window_event(&save, "click", files::shared::SHARED_SAVE_EVENT, &file.rel);
        let tr = components::tr(vec![
            components::td_text(&file.rel),
            components::td_text(&crate::file_offer::human_bytes(file.record.size)),
            components::td(&save),
        ]);
        tr.set_attribute("data-field", "files-shared-file").ok();
        tr.set_attribute("data-file-name", &file.rel).ok();
        util::append(&tbody, &tr);
    }
    util::append(section, &table);
}
