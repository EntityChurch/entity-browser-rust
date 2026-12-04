//! Files window DOM renderer — pure consumer of
//! [`FilesOutput`](crate::shell::views::files::output::FilesOutput).
//!
//! Places as filter chips, then the files in the selected place, each row
//! carrying exactly the actions its kind permits (`file_kinds::FileRef::actions`).
//! Every place says, in one line, whether other devices can see what is in it —
//! the private/listed distinction is the thing a person most needs to know
//! before pressing anything.

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::domain::files::file_kinds::{FileAction, FileRef, FileRow, Place};
use crate::domain::files::user_files::PrivateStore;
use crate::shell::views::files::output::{FilesNotice, FilesOutput};
use crate::shell::views::files::shared::{Load, SharedOutput};
use crate::shell::views::files::{self, AddInbox, Inbox};

use web_sys::Element;

pub(crate) use crate::shell::views::files::place_label;

fn place_hint(place: Place) -> String {
    crate::i18n::t(
        match place {
            Place::MyFiles => "files.hint_hub",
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
    let wrapper = util::create_element_with_class("div", "files fm-wrap");
    wrapper.set_attribute("style", theme::SECTION).ok();
    wrapper.set_attribute("data-field", "files-window").ok();

    // ⭐ `B-131` — the standard shape: places on the left, one pane on the right.
    let fm = util::create_element_with_class("div", "fm");
    util::append(&wrapper, &fm);
    util::append(&fm, &render_sidebar(output, ctx));
    let main = util::create_element_with_class("div", "fm-main");
    util::append(&fm, &main);

    let notice = |parent: &Element| {
        if let Some(notice) = &output.notice {
            let el = match notice {
                FilesNotice::Info(msg) => components::success(msg),
                FilesNotice::Error(msg) => components::error(msg),
            };
            el.set_attribute("data-field", "files-notice").ok();
            el.set_attribute("role", "status").ok();
            util::append(parent, &el);
        }
    };

    if let Some(shared) = &output.shared {
        notice(&main);
        render_shared(&main, shared, ctx);
        util::append(container, &wrapper);
        return;
    }

    let b = &output.browse;
    render_toolbar(&main, output, ctx, inbox, adds.clone());
    // A file dropped anywhere on the window lands in the folder being shown
    // when that is one of the person's, else at the top of My files.
    wire_drop(&wrapper, ctx, adds);

    let hint = components::hint_line(&place_hint(output.place));
    hint.set_attribute("data-field", "files-place-hint").ok();
    util::append(&main, &hint);

    crate::shell::dom::file_transfer::render_offer_status(&main, ctx);
    if let Some(p) = &b.upload {
        render_upload_progress(&main, p, ctx);
    }
    notice(&main);

    if let Some((_, name)) = &b.moving {
        let bar = util::create_element_with_class("div", "fm-foot");
        bar.set_attribute("data-field", "files-moving").ok();
        let text = util::create_element_with_class("span", "fm-foot-text");
        util::set_text(&text, &crate::i18n::t("files.moving", &[("name", name)]));
        util::append(&bar, &text);
        let here = components::button_el(&crate::i18n::t("files.move_here", &[]), ButtonKind::Primary);
        here.set_attribute("data-field", "files-move-here").ok();
        if b.can_drop_here {
            ctx.on_window_event(&here, "click", files::MOVE_EVENT, "here");
        } else {
            components::disable(&here);
        }
        util::append(&bar, &here);
        let cancel = components::button_el(&crate::i18n::t("btn.cancel", &[]), ButtonKind::Small);
        cancel.set_attribute("data-field", "files-move-cancel").ok();
        ctx.on_window_event(&cancel, "click", files::MOVE_EVENT, "cancel");
        util::append(&bar, &cancel);
        util::append(&main, &bar);
    }

    // ⛔ **F-8** — a row that does not decode costs that row, and the person is
    // told. Drawn above the list: a person cannot tell an empty folder from a
    // folder whose listing failed.
    if !output.unreadable.is_empty() {
        let names: Vec<&str> = output.unreadable.iter().map(|(path, _)| path.as_str()).collect();
        let warn = components::error(&crate::i18n::t(
            "files.unreadable_rows",
            &[("n", &output.unreadable.len().to_string()), ("names", &names.join(", "))], // i18n-ignore — a separator between file paths
        ));
        warn.set_attribute("data-field", "files-unreadable").ok();
        util::append(&main, &warn);
    }

    if b.items.is_empty() {
        let searching = !b.search.is_empty() || b.find.is_some();
        let empty = components::empty(&crate::i18n::t(if searching { "files.no_results" } else { "files.empty" }, &[]));
        empty.set_attribute("data-field", "files-empty").ok();
        util::append(&main, &empty);
    } else {
        util::append(&main, &render_list(output, ctx));
    }

    let mut form_input = None;
    if let Some(form) = &b.form {
        let (el, input) = render_form(form, b.open_with.as_ref(), ctx);
        util::append(&main, &el);
        form_input = input;
    }

    // ⭐⭐ The open folder's own facts — who follows it, who can see it — below
    // the list, as a file manager's *Get info* pane is: they are about the
    // folder, not one of the things in it.
    if let Some(kept) = &output.kept {
        util::append(&main, &render_kept(kept, ctx));
    }
    if let Some(keep_both) = &output.keep_both {
        util::append(&main, &render_keep_both(keep_both, ctx));
    }
    if let Some(sharing) = &output.folder_sharing {
        util::append(&main, &render_folder_sharing(sharing, ctx));
    }

    let note = util::create_element("p");
    note.set_attribute("style", theme::HINT).ok();
    util::set_text(&note, &crate::i18n::t("files.private_note", &[]));
    util::append(&main, &note);

    util::append(container, &wrapper);

    // An open form's field takes focus when nobody holds it (the form just
    // opened). The field a person is typing in — this one, or the search box —
    // keeps its focus across the rebuild through `util::capture_focus`.
    if let Some(input) = form_input {
        util::refocus_when_attached(&input);
    }
}

/// The places: the person's own first, then the stores apps keep for
/// themselves. `data-chip` and `aria-pressed` are the hooks a probe reads.
fn render_sidebar(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let side = util::create_element_with_class("nav", "fm-side");
    side.set_attribute("data-field", "files-places").ok();
    side.set_attribute("aria-label", &crate::i18n::t("window.files", &[])).ok();
    let entry = |label: &str, count: Option<usize>, selected: bool, event: &str, value: &str, group: Option<crate::base::file_types::Group>| {
        let b = components::button_el("", ButtonKind::Plain);
        b.set_attribute("data-chip", value).ok();
        b.set_attribute("aria-pressed", if selected { "true" } else { "false" }).ok();
        if let Some(g) = group {
            util::append(&b, &crate::shell::dom::icons::file_icon(g));
        }
        let text = util::create_element("span");
        util::set_text(&text, label);
        util::append(&b, &text);
        if let Some(n) = count {
            let c = util::create_element_with_class("span", "fm-side-count");
            util::set_text(&c, &n.to_string());
            util::append(&b, &c);
        }
        ctx.on_window_event(&b, "click", event, value);
        b
    };
    let count_of = |p: Place| output.counts.iter().find(|(q, _)| *q == p).map(|(_, n)| *n).unwrap_or(0);
    let showing = |p: Place| output.shared.is_none() && output.place == p;
    util::append(
        &side,
        &entry(&place_label(Place::MyFiles), Some(count_of(Place::MyFiles)), showing(Place::MyFiles), files::PLACE_EVENT, Place::MyFiles.key(), Some(crate::base::file_types::Group::Folder)),
    );
    // ⭐ *Shared with me*. ⛔ Its count is drawn only once every peer asked
    // has answered: a `0` while they are still answering is a claim about
    // their folders that nobody has made.
    let found = output.shared.as_ref().filter(|s| !s.loading()).map(|s| {
        s.owners.iter().map(|(_, _, l)| if let Load::Ready(f) = l { f.len() } else { 0 }).sum::<usize>()
    });
    util::append(
        &side,
        &entry(
            &crate::i18n::t("files.place_shared_with_me", &[]),
            found,
            output.shared.is_some(),
            files::shared::SHARED_EVENT,
            "shared-with-me",
            Some(crate::base::file_types::Group::Folder),
        ),
    );
    let group = util::create_element_with_class("div", "fm-side-group");
    util::set_text(&group, &crate::i18n::t("files.app_storage", &[]));
    util::append(&side, &group);
    for p in [Place::AppFiles, Place::Saves, Place::Workspace, Place::Offered] {
        util::append(&side, &entry(&place_label(p), Some(count_of(p)), showing(p), files::PLACE_EVENT, p.key(), None));
    }
    side
}

/// Up, where we are, search; then what can be done here. Returns the search
/// box, which the caller may hand focus back to.
fn render_toolbar(main: &Element, output: &FilesOutput, ctx: &DomCtx, inbox: Inbox, adds: AddInbox) -> Element {
    let b = &output.browse;
    let bar = util::create_element_with_class("div", "fm-toolbar");
    let up = components::button_el("", ButtonKind::Plain);
    up.set_attribute("data-field", "files-up").ok();
    up.set_attribute("title", &crate::i18n::t("files.up", &[])).ok();
    up.set_attribute("aria-label", &crate::i18n::t("files.up", &[])).ok();
    util::append(&up, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Up));
    if output.cwd.is_empty() {
        components::disable(&up);
    } else {
        let parent = output.cwd.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        ctx.on_window_event(&up, "click", files::FOLDER_EVENT, parent);
    }
    util::append(&bar, &up);
    util::append(&bar, &render_crumbs(output, ctx));
    util::append(&bar, &util::create_element_with_class("span", "fm-spacer"));

    let search = util::create_element_with_class("label", "fm-search");
    util::append(&search, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Search));
    let input = components::text_input(ctx, "files-search", &b.search, &crate::i18n::t("files.search_placeholder", &[]));
    input.set_attribute("type", "search").ok();
    input.set_attribute("aria-label", &crate::i18n::t("files.search_placeholder", &[])).ok();
    {
        use wasm_bindgen::JsCast;
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        ctx.listen(&input, "input", move |ev| {
            let value = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            actions.push(Action::WindowEvent { window_id, event: files::SEARCH_EVENT.into(), value });
            rp();
        });
    }
    util::append(&search, &input);
    util::append(&bar, &search);
    util::append(main, &bar);

    let acts = util::create_element_with_class("div", "fm-toolbar");
    if b.editable {
        let nf = components::button_el("", ButtonKind::Plain);
        nf.set_attribute("data-field", "files-new-folder").ok();
        util::append(&nf, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::NewFolder));
        let t = util::create_element("span");
        util::set_text(&t, &crate::i18n::t("files.new_folder", &[]));
        util::append(&nf, &t);
        ctx.on_window_event(&nf, "click", files::FORM_EVENT, "new-folder");
        util::append(&acts, &nf);
        render_add(&acts, ctx, adds);
    }
    if output.place == Place::Saves {
        render_import(&acts, ctx, inbox);
    }
    if !output.rows.is_empty() {
        for (key, field, event) in [
            ("files.export_zip", "files-export-zip", files::EXPORT_ZIP_EVENT),
            ("files.export_tar", "files-export-tar", files::EXPORT_TAR_EVENT),
        ] {
            let e = components::button_el(&crate::i18n::t(key, &[]), ButtonKind::Plain);
            e.set_attribute("data-field", field).ok();
            ctx.on_window_event(&e, "click", event, output.place.key());
            util::append(&acts, &e);
        }
    }
    util::append(&acts, &util::create_element_with_class("span", "fm-spacer"));
    let kinds = util::create_element_with_class("div", "fm-kinds");
    kinds.set_attribute("data-field", "files-kinds").ok();
    for f in crate::base::file_types::Find::ALL {
        let chip = components::filter_chip(ctx, &crate::i18n::t(f.label_key(), &[]), 0, b.find == Some(f), files::FIND_EVENT, f.key());
        // A filter chip carries its count; a kind filter's count would be a
        // second listing, so it says only its name.
        util::set_text(&chip, &crate::i18n::t(f.label_key(), &[]));
        chip.set_attribute("data-find", f.key()).ok();
        util::append(&kinds, &chip);
    }
    util::append(&acts, &kinds);
    util::append(main, &acts);
    input
}

/// Upload from this device into the folder being shown: several files, or a
/// whole folder with its structure. ⭐ `B-148`: what is queued is each file's
/// **handle**; nothing is read until its turn ([`files::upload::run`]).
fn render_add(parent: &Element, ctx: &DomCtx, adds: AddInbox) {
    use crate::shell::dom::file_transfer::Pick;
    for (key, field, pick) in [("files.upload", "files-add", Pick::Many), ("files.upload_folder", "files-add-folder", Pick::Folder)] {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        let adds = adds.clone();
        crate::shell::dom::file_transfer::file_picker_handles(
            parent,
            ctx,
            &crate::i18n::t(key, &[]),
            ButtonKind::Plain,
            field,
            pick,
            move |picked| {
                adds.borrow_mut().extend(picked.into_iter().map(|(name, file)| lazy(name, file)));
                actions.push(Action::WindowEvent {
                    window_id,
                    event: files::ADD_EVENT.into(),
                    value: String::new(),
                });
                rp();
            },
        );
    }
}

/// A picked file as a [`files::upload::Pending`] read on its turn.
fn lazy(name: String, file: web_sys::File) -> files::upload::Pending {
    let size = file.size() as u64;
    files::upload::Pending {
        name,
        size,
        // A slice of the file at a time (`B-153` P3): `slice` costs nothing, and
        // only the piece asked for is read out of it.
        read: Box::new(move |start, end| {
            let piece = file.slice_with_f64_and_f64(start as f64, end as f64);
            Box::pin(async move {
                let piece = piece.map_err(|e| format!("{e:?}"))?;
                // Consume the (fallible) promise: a dropped rejecting promise
                // reloads the app (index.html's unhandledrejection guard).
                wasm_bindgen_futures::JsFuture::from(piece.array_buffer())
                    .await
                    .map(|buf| js_sys::Uint8Array::new(&buf).to_vec())
                    .map_err(|e| format!("{e:?}"))
            })
        }),
    }
}

/// *Uploading 120 of 1,300 — 40 MB of 2.1 GB*, the file now, and *Stop*.
fn render_upload_progress(parent: &Element, p: &files::upload::Progress, ctx: &DomCtx) {
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    row.set_attribute("data-field", "files-upload-progress").ok();
    row.set_attribute("role", "status").ok();
    let text = util::create_element("span");
    util::set_text(
        &text,
        &crate::i18n::t(
            "files.upload_progress",
            &[
                ("done", &(p.done + p.failed).to_string()),
                ("total", &p.total.to_string()),
                ("size_done", &crate::base::bytes::human_bytes(p.bytes_done)),
                ("size_total", &crate::base::bytes::human_bytes(p.bytes_total)),
            ],
        ),
    );
    util::append(&row, &text);
    if let Some(name) = &p.current {
        let now = util::create_element("span");
        now.set_attribute("style", theme::HINT).ok();
        util::set_text(&now, name);
        util::append(&row, &now);
    }
    let stop = components::button_el(&crate::i18n::t("files.upload_stop", &[]), ButtonKind::Small);
    stop.set_attribute("data-field", "files-upload-stop").ok();
    ctx.on_window_event(&stop, "click", files::UPLOAD_EVENT, "stop");
    util::append(&row, &stop);
    util::append(parent, &row);
}

/// The foot's inline form: a name to make or rename with, or the delete
/// question — never the engine's `prompt()` / `confirm()`. Enter submits,
/// Escape closes.
fn render_form(
    form: &crate::shell::views::files::output::Form,
    open_with: Option<&crate::shell::views::files::output::OpenWith>,
    ctx: &DomCtx,
) -> (Element, Option<Element>) {
    use crate::shell::views::files::output::Form;
    let focus: std::cell::RefCell<Option<Element>> = std::cell::RefCell::new(None);
    let foot = util::create_element_with_class("div", "fm-foot");
    foot.set_attribute("data-field", "files-form").ok();
    let cancel = components::button_el(&crate::i18n::t("btn.cancel", &[]), ButtonKind::Small);
    cancel.set_attribute("data-field", "files-form-cancel").ok();
    ctx.on_window_event(&cancel, "click", files::FORM_EVENT, "");
    let named = |field: &str, label: &str, initial: &str, press: &str, press_field: &str, event: &'static str| {
        foot.set_attribute("data-form", field).ok();
        let text = util::create_element_with_class("span", "fm-foot-text");
        util::set_text(&text, label);
        util::append(&foot, &text);
        // A fresh field each time the form opens: the draft is keyed by the
        // thing being named, so a half-typed rename of one file never
        // pre-fills another's.
        let input = components::text_input(ctx, field, initial, "");
        input.set_attribute("aria-label", label).ok();
        util::append(&foot, &input);
        let go = components::button_el(press, ButtonKind::Primary);
        go.set_attribute("data-field", press_field).ok();
        util::append(&foot, &go);
        let submit = {
            let drafts = ctx.drafts.clone();
            let actions = ctx.actions.clone();
            let rp = ctx.repaint.clone();
            let window_id = ctx.window_id;
            let field = field.to_string();
            let initial = initial.to_string();
            move || {
                let value = drafts.borrow_mut().remove(&field).unwrap_or_else(|| initial.clone());
                actions.push(Action::WindowEvent { window_id, event: event.into(), value });
                rp();
            }
        };
        let s1 = submit.clone();
        ctx.listen(&go, "click", move |_| s1());
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        ctx.listen(&input, "keydown", move |ev| {
            use wasm_bindgen::JsCast;
            match ev.dyn_ref::<web_sys::KeyboardEvent>().map(|k| k.key()).as_deref() {
                Some("Enter") => submit(),
                Some("Escape") => {
                    actions.push(Action::WindowEvent { window_id, event: files::FORM_EVENT.into(), value: String::new() });
                    rp();
                }
                _ => {}
            }
        });
        *focus.borrow_mut() = Some(input);
    };
    match form {
        Form::NewFolder => named(
            "files-new-folder-name",
            &crate::i18n::t("files.new_folder_here", &[]),
            "",
            &crate::i18n::t("btn.create", &[]),
            "files-new-folder-create",
            files::NEW_FOLDER_EVENT,
        ),
        Form::Rename { entry, name } => named(
            &format!("files-rename-{}", entry.encode()),
            &crate::i18n::t("files.rename_to", &[("name", name)]),
            name,
            &crate::i18n::t("files.rename", &[]),
            "files-rename-confirm",
            files::RENAME_EVENT,
        ),
        // ⭐ HOST-FILES §8: every app that says it opens this ending, the
        // remembered one first. One press grants the file (the window's event)
        // and opens the app (the launch action) — or, if it is running, hands
        // it the file and opens nothing new.
        Form::OpenWith { name, .. } => {
            foot.set_attribute("data-form", "open-with").ok();
            let text = util::create_element_with_class("span", "fm-foot-text");
            util::set_text(&text, &crate::i18n::t("files.open_with_title", &[("name", name)]));
            util::append(&foot, &text);
            let ow = open_with.cloned().unwrap_or(crate::shell::views::files::output::OpenWith { ext: None, choices: Vec::new(), pending: 0 });
            for c in &ow.choices {
                let label = if c.edit { c.name.clone() } else { crate::i18n::t("files.open_with_view", &[("app", &c.name)]) };
                let b = components::button_el(&label, ButtonKind::Secondary);
                b.set_attribute("data-field", "files-open-with-app").ok();
                b.set_attribute("data-app", &c.selection).ok();
                ctx.on_window_event(&b, "click", files::OPEN_WITH_EVENT, &c.selection);
                if let Some(target) = &c.launch {
                    ctx.on_action(
                        &b,
                        "click",
                        Action::SpawnWindow { type_name: crate::shell::views::games::TYPE_NAME, peer_id: None, target: Some(target.clone()) },
                    );
                }
                util::append(&foot, &b);
            }
            let note = match (&ow.ext, ow.choices.is_empty(), ow.pending) {
                (_, _, n) if n > 0 => Some(crate::i18n::t("files.open_with_pending", &[("n", &n.to_string())])),
                (None, _, _) => Some(crate::i18n::t("files.open_with_no_ext", &[("name", name)])),
                (Some(ext), true, _) => Some(crate::i18n::t("files.open_with_none", &[("ext", ext)])),
                _ => None,
            };
            if let Some(note) = note {
                let el = util::create_element_with_class("span", "fm-foot-text");
                el.set_attribute("data-field", "files-open-with-note").ok();
                util::set_text(&el, &note);
                util::append(&foot, &el);
            }
        }
        // ⭐ `B-148`: a big upload is asked about, never refused.
        Form::ConfirmUpload { files: n, bytes } => {
            foot.set_attribute("data-form", "upload-confirm").ok();
            let text = util::create_element_with_class("span", "fm-foot-text");
            util::set_text(
                &text,
                &crate::i18n::t(
                    "files.upload_confirm",
                    &[("n", &n.to_string()), ("size", &crate::base::bytes::human_bytes(*bytes))],
                ),
            );
            util::append(&foot, &text);
            let go = components::button_el(&crate::i18n::t("files.upload_go", &[]), ButtonKind::Primary);
            go.set_attribute("data-field", "files-upload-go").ok();
            ctx.on_window_event(&go, "click", files::UPLOAD_EVENT, "go");
            util::append(&foot, &go);
        }
        Form::Delete { entry, name } => {
            foot.set_attribute("data-form", "delete").ok();
            let key = if matches!(entry, crate::shell::views::files::output::Entry::Folder { .. }) {
                "files.delete_folder_confirm"
            } else {
                "files.delete_confirm"
            };
            let text = util::create_element_with_class("span", "fm-foot-text");
            util::set_text(&text, &crate::i18n::t(key, &[("name", name)]));
            util::append(&foot, &text);
            let go = components::button_el(&crate::i18n::t("btn.delete", &[]), ButtonKind::Destructive);
            go.set_attribute("data-field", "files-delete-confirm").ok();
            ctx.on_window_event(&go, "click", files::DELETE_EVENT, &entry.encode());
            util::append(&foot, &go);
        }
    }
    util::append(&foot, &cancel);
    let input = focus.into_inner();
    (foot, input)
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
                actions.push(Action::WindowEvent {
                    window_id,
                    event: files::ADD_EVENT.into(),
                    value: String::new(),
                });
                rp();
            }
        };
        // ⭐ `B-148`: handles, not bytes. Nothing is read here.
        let picked: Vec<_> = (0..files.length()).filter_map(|i| files.get(i)).map(|f| lazy(f.name(), f)).collect();
        if picked.is_empty() {
            return;
        }
        adds.borrow_mut().extend(picked);
        wake();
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
    crate::shell::dom::file_transfer::file_picker(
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
            actions.push(Action::WindowEvent {
                window_id,
                event: files::IMPORT_EVENT.into(),
                value: String::new(),
            });
            rp();
        },
    );
    util::append(parent, &row);
}

/// The glyph the Shared-with-me list still uses for a folder.
const FOLDER_GLYPH: &str = "\u{1f4c1}";

/// Where in the place we are: the place, then each folder, each walking back to
/// that level; the last is where we are, a label rather than a control.
fn render_crumbs(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let row = util::create_element_with_class("nav", "fm-crumbs");
    row.set_attribute("data-field", "files-crumbs").ok();
    let crumbs = &output.browse.crumbs;
    for (i, (path, shown)) in crumbs.iter().enumerate() {
        if i > 0 {
            let sep = util::create_element_with_class("span", "fm-crumb-sep");
            sep.set_attribute("aria-hidden", "true").ok();
            util::set_text(&sep, "\u{203a}"); // i18n-ignore — a path separator, not prose
            util::append(&row, &sep);
        }
        if i + 1 == crumbs.len() {
            let here = util::create_element_with_class("span", "fm-crumb-here");
            here.set_attribute("data-field", "files-crumb-here").ok();
            here.set_attribute("aria-current", "location").ok();
            util::set_text(&here, shown);
            util::append(&row, &here);
        } else {
            let b = components::button_el(shown, ButtonKind::Plain);
            b.set_attribute("data-field", "files-crumb").ok();
            b.set_attribute("data-crumb-path", path).ok();
            ctx.on_window_event(&b, "click", files::FOLDER_EVENT, path);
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
    sharing: &crate::shell::views::files::output::FolderSharing,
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
/// ([`crate::domain::files::folder_sync::Status::kept`]); a pull that ran is never enough.
fn render_kept(kept: &crate::shell::views::files::output::KeptView, ctx: &DomCtx) -> Element {
    let t = crate::i18n::t;
    let card = components::card("");
    let _ = card.set_attribute("data-field", "files-kept");
    let _ = card.set_attribute("data-folder-id", &kept.folder_id);
    let state = kept.state();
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

    // ⭐ A line per member (`B-216` item 2), each naming its own; a sentence two
    // members would both say (the bytes not here) is said once.
    let mut said: Vec<String> = Vec::new();
    for m in &kept.members {
        let status = match &m.status {
            None => t("files.kept_status_none", &[]),
            Some(_) if m.state() == "waiting" => t("files.kept_status_waiting", &[("name", &m.name)]),
            Some(s) if m.state() == "missing" => t(
                "files.kept_status_missing",
                &[
                    ("held", &s.held.to_string()),
                    ("files", &s.files.to_string()),
                    ("names", &s.missing.join(", ")), // i18n-ignore — a separator between file paths
                ],
            ),
            Some(_) if m.state() == "unversioned" => t("files.kept_status_unversioned", &[("name", &m.name)]),
            Some(_) if m.state() == "away" => t("files.kept_status_away", &[("name", &m.name)]),
            Some(_) => t("files.kept_status_current", &[("name", &m.name)]),
        };
        if said.contains(&status) {
            continue;
        }
        let line = components::hint_line(&status);
        line.set_attribute("data-field", "files-kept-status").ok();
        line.set_attribute("data-member", &m.peer_id).ok();
        line.set_attribute("data-kept-state", m.state()).ok();
        // The engine's own reason, for whoever asks — `F3` without putting a
        // transport error in the sentence a person reads.
        if let Some(why) = m.status.as_ref().and_then(|s| s.why.as_deref()) {
            line.set_attribute("title", why).ok();
        }
        util::append(&card, &line);
        said.push(status);
    }
    // ⭐ B-136 §5: the hold is unbounded while they are online and do not act,
    // so the person waiting gets an escape — one sync past the mark.
    if state == "waiting" {
        let take = components::button_el(&t("files.take_anyway", &[("name", &kept.from_name)]), ButtonKind::Small);
        let _ = take.set_attribute("data-field", "files-take-anyway");
        if kept.syncing {
            let _ = take.set_attribute("disabled", "");
        }
        ctx.on_window_event(&take, "click", files::shared::TAKE_ANYWAY_EVENT, &kept.folder_id);
        util::append(&card, &take);
    }
    // ⭐ …and the person with the conflict is told someone is waiting on it.
    if !kept.conflicts.is_empty() {
        let holds = components::hint_line(&t("files.conflict_holds_them", &[("name", &kept.from_name)]));
        holds.set_attribute("data-field", "files-conflict-holds").ok();
        util::append(&card, &holds);
    }

    for c in &kept.conflicts {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-conflict");
        let _ = row.set_attribute("data-file-name", &c.path);
        let what = util::create_element("span");
        util::set_text(&what, &t("files.conflict_row", &[("name", &c.path)]));
        util::append(&row, &what);
        let comparing = kept.compare.as_ref().filter(|v| v.path == c.path);
        let cmp = components::button_el(
            &t(if comparing.is_some() { "btn.close" } else { "files.conflict_compare" }, &[]),
            ButtonKind::Small,
        );
        let _ = cmp.set_attribute("data-field", "files-conflict-compare");
        let cmp_value = if comparing.is_some() { String::new() } else { format!("{}|{}", kept.folder_id, c.path) };
        ctx.on_window_event(&cmp, "click", files::shared::COMPARE_EVENT, &cmp_value);
        util::append(&row, &cmp);
        for (side, label, field) in [
            ("ours", t("files.conflict_keep_ours", &[]), "files-conflict-ours"),
            ("theirs", t("files.conflict_keep_theirs", &[("name", &kept.from_name)]), "files-conflict-theirs"),
            ("both", t("files.conflict_keep_both", &[]), "files-conflict-both"),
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
        if let Some(view) = comparing {
            util::append(&card, &render_compare(view, &kept.from_name, None));
        }
    }
    card
}

/// ⭐ **A synced folder's *keep both* rule** (`B-136` §2, F-13): what happens
/// when a file is changed on two devices, the switch, and every pair it made —
/// with *Compare* and *keep this one* on each.
fn render_keep_both(view: &crate::shell::views::files::output::KeepBothView, ctx: &DomCtx) -> Element {
    let t = crate::i18n::t;
    let card = components::card("");
    let _ = card.set_attribute("data-field", "files-keep-both");
    let _ = card.set_attribute("data-keep-both", if view.on { "on" } else { "off" });
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let line = util::create_element("span");
    line.set_attribute("style", theme::HINT).ok();
    let (said, press, value) = if view.on {
        ("files.keep_both_on_note", "files.keep_both_turn_off", "off")
    } else {
        ("files.keep_both_off_note", "files.keep_both_turn_on", "on")
    };
    util::set_text(&line, &t(said, &[]));
    util::append(&row, &line);
    let toggle = components::button_el(&t(press, &[]), ButtonKind::Small);
    let _ = toggle.set_attribute("data-field", "files-keep-both-toggle");
    ctx.on_window_event(&toggle, "click", files::shared::KEEP_BOTH_RULE_EVENT, &format!("{value}|{}", view.folder_id));
    util::append(&row, &toggle);
    util::append(&card, &row);

    for (original, copy) in &view.pairs {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-keep-both-pair");
        let _ = row.set_attribute("data-file-name", original);
        let what = util::create_element("span");
        util::set_text(&what, &t("files.keep_both_pair", &[("name", original), ("copy", copy)]));
        util::append(&row, &what);
        let comparing = view.compare.as_ref().filter(|v| v.path == *copy);
        let cmp = components::button_el(
            &t(if comparing.is_some() { "btn.close" } else { "files.conflict_compare" }, &[]),
            ButtonKind::Small,
        );
        let _ = cmp.set_attribute("data-field", "files-keep-both-compare");
        let cmp_value = if comparing.is_some() { String::new() } else { format!("{}|{copy}", view.folder_id) };
        ctx.on_window_event(&cmp, "click", files::shared::COMPARE_COPY_EVENT, &cmp_value);
        util::append(&row, &cmp);
        for (which, name, field) in [("original", original, "files-keep-both-original"), ("copy", copy, "files-keep-both-copy")] {
            let b = components::button_el(&t("files.keep_both_keep", &[("name", name)]), ButtonKind::Small);
            let _ = b.set_attribute("data-field", field);
            ctx.on_window_event(&b, "click", files::shared::KEEP_COPY_EVENT, &format!("{which}|{}|{copy}", view.folder_id));
            util::append(&row, &b);
        }
        util::append(&card, &row);
        if let Some(v) = comparing {
            util::append(&card, &render_compare(v, "", Some((original.as_str(), copy.as_str()))));
        }
    }
    card
}

/// ⭐ Both versions of one conflict, for the person to choose between
/// (`B-136`). Lines only in this peer's version carry ◀, lines only in theirs
/// ▶, and the legend repeats the glyphs, so colour is never the only signal.
/// `sides`: what to call the two sides when they are two FILES (a keep-both
/// pair) rather than two peers' versions of one.
fn render_compare(view: &files::output::CompareView, from_name: &str, sides: Option<(&str, &str)>) -> Element {
    use crate::i18n::t;
    use crate::base::line_diff::{Line, Row};
    use files::output::CompareLoad;
    let panel = util::create_element("div");
    let _ = panel.set_attribute("data-field", "files-compare");
    let _ = panel.set_attribute("data-file-name", &view.path);
    let c = match &view.load {
        CompareLoad::Loading => {
            util::append(&panel, &components::hint_line(&t("files.compare_loading", &[])));
            return panel;
        }
        CompareLoad::Failed(why) => {
            util::append(&panel, &components::hint_line(&t("files.compare_failed", &[("why", why)])));
            return panel;
        }
        CompareLoad::Ready(c) => c,
    };
    let size = |v: &crate::domain::files::folder_sync::Version| crate::base::bytes::human_bytes(v.size);
    let (mine, theirs) = match (sides, &c.mine, &c.theirs) {
        (Some((a, b)), Some(x), Some(y)) => (
            t("files.compare_file", &[("name", a), ("size", &size(x))]),
            t("files.compare_file", &[("name", b), ("size", &size(y))]),
        ),
        _ => (
            match &c.mine {
                Some(v) => t("files.compare_mine", &[("size", &size(v))]),
                None => t("files.compare_mine_deleted", &[]),
            },
            match &c.theirs {
                Some(v) => t("files.compare_theirs", &[("name", from_name), ("size", &size(v))]),
                None => t("files.compare_theirs_deleted", &[("name", from_name)]),
            },
        ),
    };
    for (glyph, style, text, field) in [
        ("◀", theme::DIFF_MINE, mine, "files-compare-mine"), // i18n-ignore — a marker glyph
        ("▶", theme::DIFF_THEIRS, theirs, "files-compare-theirs"), // i18n-ignore — a marker glyph
    ] {
        let line = util::create_element("div");
        line.set_attribute("style", style).ok();
        let _ = line.set_attribute("data-field", field);
        util::set_text(&line, &format!("{glyph} {text}"));
        util::append(&panel, &line);
    }
    let Some(rows) = &c.diff else {
        let both_text = c.mine.as_ref().is_some_and(|v| v.text.is_some()) && c.theirs.as_ref().is_some_and(|v| v.text.is_some());
        let key = if both_text { "files.compare_too_many" } else { "files.compare_not_text" };
        if c.mine.is_some() && c.theirs.is_some() {
            util::append(&panel, &components::hint_line(&t(key, &[])));
        }
        return panel;
    };
    let body = util::create_element("div");
    body.set_attribute("style", theme::DIFF_PANEL).ok();
    let _ = body.set_attribute("data-field", "files-compare-diff");
    for row in rows {
        let line = util::create_element("div");
        let (style, text) = match row {
            Row::Line(Line::Same(x)) => (theme::DIFF_LINE, format!("  {x}")),
            Row::Line(Line::Mine(x)) => (theme::DIFF_MINE, format!("◀ {x}")), // i18n-ignore — a marker glyph
            Row::Line(Line::Theirs(x)) => (theme::DIFF_THEIRS, format!("▶ {x}")), // i18n-ignore — a marker glyph
            Row::Skipped(n) => (theme::DIFF_SKIPPED, format!("  ⋯ {n} ⋯")), // i18n-ignore — a count between marker glyphs
        };
        line.set_attribute("style", style).ok();
        util::set_text(&line, &text);
        util::append(&body, &line);
    }
    util::append(&panel, &body);
    panel
}

/// The list: Name · Kind · Size · actions, folders first. Folder rows and file
/// rows keep the hooks the gates read (`files-folder-row`, `files-row`).
fn render_list(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let table = util::create_element_with_class("table", "fm-list");
    let thead = util::create_element("thead");
    let htr = util::create_element("tr");
    for (key, class) in [("files.col_name", ""), ("files.col_kind", "fm-kind"), ("filetransfer.col_size", "fm-num"), ("", "")] {
        let th = util::create_element("th");
        if !class.is_empty() {
            th.set_attribute("class", class).ok();
        }
        if !key.is_empty() {
            util::set_text(&th, &crate::i18n::t(key, &[]));
        }
        util::append(&htr, &th);
    }
    util::append(&thead, &htr);
    util::append(&table, &thead);
    let tbody = util::create_element("tbody");
    for item in &output.browse.items {
        util::append(&tbody, &render_item(item, output, ctx));
    }
    util::append(&table, &tbody);
    table
}

fn render_item(item: &crate::shell::views::files::output::Item, output: &FilesOutput, ctx: &DomCtx) -> Element {
    let tr = util::create_element("tr");
    let name_td = util::create_element("td");
    let name = util::create_element_with_class("div", "fm-name");
    let text = util::create_element_with_class("span", "fm-name-text");
    let title = util::create_element("span");
    util::set_text(&title, &item.name);
    util::append(&text, &title);
    if let Some(d) = &item.detail {
        let el = util::create_element_with_class("span", "fm-detail");
        util::set_text(&el, d);
        util::append(&text, &el);
    }
    match &item.open_path {
        Some(path) => {
            let open = components::button_el("", ButtonKind::Plain);
            open.set_attribute("data-field", "files-folder").ok();
            open.set_attribute("data-folder-path", path).ok();
            util::append(&open, &crate::shell::dom::icons::file_icon(item.group));
            util::append(&open, &text);
            ctx.on_window_event(&open, "click", files::FOLDER_EVENT, path);
            util::append(&name, &open);
            tr.set_attribute("data-field", "files-folder-row").ok();
            tr.set_attribute("data-folder-path", path).ok();
        }
        None => {
            util::append(&name, &crate::shell::dom::icons::file_icon(item.group));
            util::append(&name, &text);
            tr.set_attribute("data-field", "files-row").ok();
            tr.set_attribute("data-file-name", &item.name).ok();
            if let Some(row) = &item.row {
                tr.set_attribute("data-file-ref", &row.file.encode()).ok();
            }
        }
    }
    util::append(&name_td, &name);
    util::append(&tr, &name_td);

    let kind = util::create_element_with_class("td", "fm-kind");
    util::set_text(&kind, &crate::i18n::t(item.group.label_key(), &[]));
    util::append(&tr, &kind);
    let size = util::create_element_with_class("td", "fm-num");
    let size_text = match item.count {
        Some(n) => crate::i18n::t("files.items", &[("n", &n.to_string())]),
        None => crate::base::bytes::human_bytes(item.size),
    };
    util::set_text(&size, &size_text);
    util::append(&tr, &size);

    let acts_td = util::create_element("td");
    util::append(&acts_td, &render_actions(item, output, ctx));
    util::append(&tr, &acts_td);
    tr
}

/// A row's acts: the common ones in sight (Download, Rename, Move, Delete),
/// the rest under *More*.
fn render_actions(item: &crate::shell::views::files::output::Item, output: &FilesOutput, ctx: &DomCtx) -> Element {
    let acts = util::create_element_with_class("div", "fm-actions");
    let (more, more_body) = components::disclosure(&crate::i18n::t("files.more", &[]));
    more.set_attribute("data-field", "files-more").ok();
    // A menu in a row, laid out by `.fm-actions details` — not the stacked
    // disclosure's own margins.
    more.remove_attribute("style").ok();
    more_body.remove_attribute("style").ok();
    if let Some(summary) = more.first_element_child() {
        summary.remove_attribute("style").ok();
    }
    let mut has_more = false;
    if let Some(row) = &item.row {
        for action in row.file.actions() {
            if action == FileAction::Remove {
                continue; // through the delete form, below
            }
            if let Some(b) = action_button(action, row, output, ctx) {
                b.set_attribute("class", "btn-plain").ok();
                b.remove_attribute("style").ok();
                match action {
                    FileAction::SaveToDevice | FileAction::DownloadSaveFile => util::append(&acts, &b),
                    _ => {
                        util::append(&more_body, &b);
                        has_more = true;
                    }
                }
            }
        }
    }
    // A folder downloads as one `.zip` of everything in it.
    if let Some(path) = &item.open_path {
        let b = components::button_el(&crate::i18n::t("files.export_zip", &[]), ButtonKind::Plain);
        b.set_attribute("data-field", "files-folder-zip").ok();
        ctx.on_window_event(&b, "click", files::EXPORT_FOLDER_EVENT, path);
        util::append(&acts, &b);
    }
    if let Some(entry) = item.entry.as_ref().filter(|_| output.browse.editable || matches!(item.entry, Some(crate::shell::views::files::output::Entry::File(_)))) {
        let encoded = entry.encode();
        if matches!(entry, crate::shell::views::files::output::Entry::File(FileRef::InFolder { .. })) {
            let b = components::button_el(&crate::i18n::t("files.open_with", &[]), ButtonKind::Plain);
            b.set_attribute("data-field", "files-open-with").ok();
            ctx.on_window_event(&b, "click", files::FORM_EVENT, &format!("openwith|{encoded}"));
            util::append(&acts, &b);
        }
        if output.browse.editable && entry.renamable() {
            let b = components::button_el(&crate::i18n::t("files.rename", &[]), ButtonKind::Plain);
            b.set_attribute("data-field", "files-rename").ok();
            ctx.on_window_event(&b, "click", files::FORM_EVENT, &format!("rename|{encoded}"));
            util::append(&acts, &b);
        }
        if output.browse.editable && entry.movable() {
            let b = components::button_el(&crate::i18n::t("btn.move", &[]), ButtonKind::Plain);
            b.set_attribute("data-field", "files-move").ok();
            ctx.on_window_event(&b, "click", files::MOVE_EVENT, &format!("start|{encoded}"));
            util::append(&acts, &b);
        }
        if entry.removable() {
            let b = components::button_el(&crate::i18n::t("btn.delete", &[]), ButtonKind::Plain);
            b.set_attribute("class", "btn-plain fm-danger").ok();
            b.set_attribute("data-field", "files-remove").ok();
            b.set_attribute("data-file-name", &item.name).ok();
            ctx.on_window_event(&b, "click", files::FORM_EVENT, &format!("delete|{encoded}"));
            util::append(&acts, &b);
        }
    }
    // Every file here is an entity at a path; say which, and open the tree on
    // it — under *More*, because it is a developer's question, not a person's.
    if let Some(row) = &item.row {
        let tree_path = row.file.tree_path(&output.peer_id);
        let reveal = components::button_el(&crate::i18n::t("files.show_in_tree", &[]), ButtonKind::Plain);
        reveal.set_attribute("data-field", "files-show-in-tree").ok();
        reveal.set_attribute("title", &tree_path).ok();
        ctx.on_action(&reveal, "click", Action::RevealInEntityTree { path: tree_path });
        util::append(&more_body, &reveal);
        has_more = true;
    }
    if has_more {
        util::append(&acts, &more);
    }
    acts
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
        // ⭐ `B-106` — a file in one of the person's folders, through the two
        // existing verbs. Its bytes are in **its folder's** namespace (`B-187`),
        // so the store names the folder. The pointer rides the row rather than
        // the ref, because this file is keyed by its name (F-2), not its blob.
        (FileAction::SaveToDevice, FileRef::InFolder { folder, .. }) => ctx.on_action(
            &b,
            "click",
            Action::SaveKeptFile {
                peer_id,
                file_id: row.blob_hex.clone()?,
                filename: name,
                store: PrivateStore::Folder(folder.clone()),
            },
        ),
        (FileAction::OfferToPeers, FileRef::InFolder { folder, .. }) => ctx.on_action(
            &b,
            "click",
            Action::OfferKeptFile {
                peer_id,
                file_id: row.blob_hex.clone()?,
                filename: name,
                store: PrivateStore::Folder(folder.clone()),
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
                    actions.push(Action::WindowEvent {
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

    let folders: Vec<(&str, &crate::domain::files::person_files::SharedFolder)> = shared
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
    let names = |pick: &dyn Fn(&Load<Vec<crate::domain::files::person_files::SharedFolder>>) -> bool| -> Vec<&str> {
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
    (folder, owner_name, listing): &(crate::domain::files::person_files::SharedFolder, String, Load<crate::domain::files::person_files::PeerFolderListing>),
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
        let el = components::hint_line(&crate::i18n::t("files.kept_here", &[("place", &crate::i18n::t("files.place_hub", &[]))]));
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
            components::td_text(&crate::base::bytes::human_bytes(file.record.size)),
            components::td(&save),
        ]);
        tr.set_attribute("data-field", "files-shared-file").ok();
        tr.set_attribute("data-file-name", &file.rel).ok();
        util::append(&tbody, &tr);
    }
    util::append(section, &table);
}
