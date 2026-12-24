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
use crate::shell::dom::morph;
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::base::file_types::Group;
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
            // Every block of the pane that comes and goes is keyed: an unkeyed
            // one that appears takes over the element below it — the list, an
            // open *More*, a field being typed in (`B-270`).
            el.set_attribute("data-key", "files-notice").ok();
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
        bar.set_attribute("data-key", "files-moving").ok();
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
        warn.set_attribute("data-key", "files-unreadable").ok();
        util::append(&main, &warn);
    }

    // ⭐ S10 (`B-414`): the open form goes where its button is. One naming a row (Rename, Delete,
    // Open with, an app's access) under that row; one naming a person under that person; New folder
    // and the upload question at the top of the list, under the toolbar they were pressed from. Below
    // the list only when its row is not drawn (a search hid it).
    let form = b.form.as_ref().map(|f| (form_place(f), render_form(f, b.open_with.as_ref(), &b.access, ctx)));
    let form_input = form.as_ref().and_then(|(_, (_, input))| input.clone());
    let (mut at_row, mut at_person) = (None, None);
    match form {
        Some((FormPlace::Top, (el, _))) => util::append(&main, &el),
        Some((FormPlace::Row(key), (el, _))) => at_row = Some((key, el)),
        Some((FormPlace::Person(pid), (el, _))) => at_person = Some((pid, el)),
        None => {}
    }

    if b.items.is_empty() {
        let searching = !b.search.is_empty() || b.find.is_some();
        let empty = components::empty(&crate::i18n::t(if searching { "files.no_results" } else { "files.empty" }, &[]));
        empty.set_attribute("data-field", "files-empty").ok();
        empty.set_attribute("data-key", "files-empty").ok();
        util::append(&main, &empty);
    } else {
        let list = render_list(output, ctx, &mut at_row);
        list.set_attribute("data-key", "files-list").ok();
        util::append(&main, &list);
    }

    // ⭐⭐ The open folder's own facts — who follows it, who can see it — below
    // the list, as a file manager's *Get info* pane is: they are about the
    // folder, not one of the things in it.
    let sharing_card = output.folder_sharing.as_ref().map(|sharing| {
        let card = render_folder_sharing(sharing, output.kept.as_ref(), &mut at_person, ctx);
        card.set_attribute("data-key", "files-folder-sharing").ok();
        card
    });
    // A form whose row or person is not drawn: under the list, the one place left in sight.
    for (_, el) in at_row.into_iter().chain(at_person) {
        util::append(&main, &el);
    }
    if let Some(card) = sharing_card {
        util::append(&main, &card);
    }
    if let Some(keep_both) = &output.keep_both {
        util::append(&main, &render_keep_both(keep_both, ctx));
    }

    util::append(container, &wrapper);

    // An open form's field takes focus when nobody holds it (the form just
    // opened). The field a person is typing in — this one, or the search box —
    // keeps its focus across the redraw: it is the same element (`B-270`).
    if let Some(input) = form_input {
        util::refocus_when_attached(&input);
    }
}

/// The places: the person's own first, then the stores apps keep for
/// themselves. `data-chip` and `aria-pressed` are the hooks a probe reads.
fn render_sidebar(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let side = components::fm_side(&crate::i18n::t("window.files", &[]));
    side.set_attribute("data-field", "files-places").ok();
    let entry = |label: &str, count: Option<usize>, selected: bool, event: &str, value: &str, group: Option<crate::base::file_types::Group>| {
        components::fm_place(ctx, label, count, selected, event, value, group)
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
    util::append(&side, &components::fm_side_group(&crate::i18n::t("files.app_storage", &[])));
    for p in [Place::AppFiles, Place::Saves, Place::Workspace, Place::Offered] {
        // `B-244`: an app's output now lands in the person's files (App
        // output), so *Kept by apps* only holds what landed before; with
        // nothing there it is not drawn — one place a person cannot explain
        // fewer.
        if p == Place::AppFiles && count_of(p) == 0 && !showing(p) {
            continue;
        }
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
                    .map_err(|e| {
                        let name = js_sys::Reflect::get(&e, &"name".into()).ok().and_then(|v| v.as_string());
                        files::upload::read_refusal(name.as_deref(), &util::describe_js_error(&e))
                    })
            })
        }),
    }
}

/// *Uploading 120 of 1,300 — 40 MB of 2.1 GB*, the file now, and *Stop*.
fn render_upload_progress(parent: &Element, p: &files::upload::Progress, ctx: &DomCtx) {
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    row.set_attribute("data-field", "files-upload-progress").ok();
    row.set_attribute("data-key", "files-upload-progress").ok();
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

/// Where an open form is drawn (S10): under the row or the person it names, or at the top of the
/// list for one that names neither.
enum FormPlace {
    Top,
    /// The row whose `Entry::encode()` this is.
    Row(String),
    /// The person row of this peer, in the folder's sharing pane.
    Person(String),
}

fn form_place(form: &crate::shell::views::files::output::Form) -> FormPlace {
    use crate::shell::views::files::output::Form;
    match form {
        Form::NewFolder | Form::ConfirmUpload { .. } => FormPlace::Top,
        Form::Rename { entry, .. } | Form::Delete { entry, .. } | Form::OpenWith { entry, .. } | Form::AppAccess { entry, .. } => {
            FormPlace::Row(entry.encode())
        }
        Form::NamePeer { peer, .. } => FormPlace::Person(peer.clone()),
    }
}

/// The foot's inline form: a name to make or rename with, or the delete
/// question — never the engine's `prompt()` / `confirm()`. Enter submits,
/// Escape closes.
fn render_form(
    form: &crate::shell::views::files::output::Form,
    open_with: Option<&crate::shell::views::files::output::OpenWith>,
    access: &[crate::shell::views::files::output::AccessRow],
    ctx: &DomCtx,
) -> (Element, Option<Element>) {
    use crate::shell::views::files::output::Form;
    let focus: std::cell::RefCell<Option<Element>> = std::cell::RefCell::new(None);
    let foot = util::create_element_with_class("div", "fm-foot");
    foot.set_attribute("data-field", "files-form").ok();
    foot.set_attribute("data-key", "files-form").ok();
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
        Form::NamePeer { peer, shown } => named(
            &format!("files-name-peer-{peer}"),
            &crate::i18n::t("files.name_person_ask", &[("name", shown)]),
            "",
            &crate::i18n::t("btn.save", &[]),
            "files-name-peer-save",
            files::NAME_PEER_EVENT,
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
            let ow = open_with.cloned().unwrap_or(crate::shell::views::files::output::OpenWith { ext: None, choices: Vec::new(), others: Vec::new(), pending: 0 });
            // The declared openers, then (`B-243`) every other app that takes
            // files under its own heading — the escape hatch, view only.
            // ⭐ `B-251`: the escape hatch is BEHIND *Try another app…* while any
            // app is known to open the file (operator: *"it would typically only
            // show the apps that are known"*); open from the start when none is.
            // A DOM toggle, no rebuild: the form is a draft-free footer.
            let others_box = util::create_element_with_class("span", "fm-open-with-others"); // i18n-ignore — CSS class name
            others_box.set_attribute("data-field", "files-open-with-others").ok();
            // *Try another app…* pressed is the person's, held per file in the
            // window's view state, or a redraw folds the list away again (`B-270`).
            let others_key = format!("files-open-with-others:{name}"); // i18n-ignore — a view-state key
            let collapsed = ow.others_collapsed() && !ctx.view_state.is_open(&others_key);
            if collapsed {
                others_box.set_attribute("hidden", "").ok();
            }
            let lists = [(&ow.choices, "files-open-with-app"), (&ow.others, "files-open-with-other")];
            for (list, field) in lists {
                let into = if field == "files-open-with-other" { &others_box } else { &foot };
                if field == "files-open-with-other" && !list.is_empty() {
                    if collapsed {
                        let more = components::button_el(&crate::i18n::t("files.open_with_more", &[]), ButtonKind::Secondary);
                        more.set_attribute("data-field", "files-open-with-more").ok();
                        let (box_, state, key) = (others_box.clone(), ctx.view_state.clone(), others_key.clone());
                        ctx.listen(&more, "click", move |evt| {
                            state.set_open(&key, true);
                            // Live elements: in a window redrawn in place the ones this
                            // was built on are discarded (`B-270`).
                            let _ = morph::live(&box_).remove_attribute("hidden");
                            if let Some(me) = evt.current_target().and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(t).ok()) {
                                me.remove();
                            }
                        });
                        util::append(&foot, &more);
                    }
                    let h = util::create_element_with_class("span", "fm-foot-text");
                    h.set_attribute("data-field", "files-open-with-others-heading").ok();
                    util::set_text(&h, &crate::i18n::t("files.open_with_other_apps", &[]));
                    util::append(into, &h);
                }
                for c in list {
                    let label = if c.edit { c.name.clone() } else { crate::i18n::t("files.open_with_view", &[("app", &c.name)]) };
                    let b = components::button_el(&label, ButtonKind::Secondary);
                    b.set_attribute("data-field", field).ok();
                    b.set_attribute("data-app", &c.selection).ok();
                    ctx.on_window_event(&b, "click", files::OPEN_WITH_EVENT, &c.selection);
                    if let Some(target) = &c.launch {
                        ctx.on_action(
                            &b,
                            "click",
                            Action::SpawnWindow { type_name: crate::shell::views::games::TYPE_NAME, peer_id: None, target: Some(target.clone()) },
                        );
                    }
                    util::append(into, &b);
                }
            }
            util::append(&foot, &others_box);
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
        // ⭐ `B-128` item 2 (HOST-FILES §3): who can open it, and *Remove*.
        Form::AppAccess { name, .. } => {
            foot.set_attribute("data-form", "app-access").ok();
            let text = util::create_element_with_class("span", "fm-foot-text");
            let title = if access.is_empty() { "files.access_none" } else { "files.access_title" };
            util::set_text(&text, &crate::i18n::t(title, &[("name", name)]));
            util::append(&foot, &text);
            for row in access {
                let what = util::create_element_with_class("span", "fm-foot-text");
                what.set_attribute("data-field", "files-access-app").ok();
                let says = if row.edit { "files.access_can_edit" } else { "files.access_can_view" };
                util::set_text(&what, &crate::i18n::t(says, &[("app", &row.app)]));
                util::append(&foot, &what);
                let b = components::button_el(&crate::i18n::t("files.access_remove", &[]), ButtonKind::Secondary);
                b.set_attribute("data-field", "files-access-remove").ok();
                b.set_attribute("title", &crate::i18n::t("files.access_remove_hint", &[("app", &row.app), ("name", name)])).ok();
                ctx.on_window_event(&b, "click", files::TAKE_BACK_EVENT, &row.key);
                util::append(&foot, &b);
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
            // The live wrapper: in a window redrawn in place this one is discarded (`B-270`).
            over(&morph::live(&el), true);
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
                .is_some_and(|n| morph::live(&el).contains(Some(&n)));
            if !inside {
                over(&morph::live(&el), false);
            }
        });
    }
    let el = wrapper.clone();
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let window_id = ctx.window_id;
    ctx.listen(wrapper, "drop", move |ev| {
        ev.prevent_default();
        over(&morph::live(&el), false);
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

/// Where in the place we are: the place, then each folder, each walking back to
/// that level; the last is where we are, a label rather than a control.
fn render_crumbs(output: &FilesOutput, ctx: &DomCtx) -> Element {
    let steps: Vec<(&str, &str, &str)> =
        output.browse.crumbs.iter().map(|(path, shown)| (shown.as_str(), files::FOLDER_EVENT, path.as_str())).collect();
    let (row, links) = components::file_crumbs(ctx, &steps);
    row.set_attribute("data-field", "files-crumbs").ok();
    for (b, (_, _, path)) in links.iter().zip(&steps) {
        b.set_attribute("data-field", "files-crumb").ok();
        b.set_attribute("data-crumb-path", path).ok();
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
    kept: Option<&crate::shell::views::files::output::KeptView>,
    at_person: &mut Option<(String, Element)>,
    ctx: &DomCtx,
) -> Element {
    // `components::card` — the ONE way this repo draws "a group of related
    // controls" (S2), so this panel cannot float between the other cards with
    // its own border.
    // ⭐⭐ **It names what it shares** (11-30): the operator shared their whole
    // Files Hub from a panel that never said which folder it was about.
    let count = crate::i18n::t_plural("files.items", sharing.files as i64, &[("n", &sharing.files.to_string())]);
    let box_el = components::card(&crate::i18n::t("files.sharing_title", &[("folder", &sharing.label), ("count", &count)]));
    let _ = box_el.set_attribute("data-field", "files-folder-sharing");
    let _ = box_el.set_attribute("data-folder-id", &sharing.folder_id);
    let _ = box_el.set_attribute("data-shared-count", &sharing.shared_with.len().to_string());
    let _ = box_el.set_attribute("data-root", if sharing.is_root { "true" } else { "false" });
    // Below the folder's top: what it is shared with, and the way to the top,
    // where the acts are. No act here — a directory is shared only with its
    // whole folder (F-1).
    let manage = sharing.within.is_empty();
    if !manage {
        let dir = sharing.within.rsplit('/').next().unwrap_or(&sharing.within);
        let line = components::hint_line(&crate::i18n::t("files.sharing_inside", &[("dir", dir), ("folder", &sharing.label)]));
        let _ = line.set_attribute("data-field", "files-sharing-inside");
        util::append(&box_el, &line);
        let top = if sharing.is_root { "" } else { sharing.folder_id.as_str() };
        let go = components::button_el(&crate::i18n::t("files.sharing_manage", &[("folder", &sharing.label)]), ButtonKind::Small);
        let _ = go.set_attribute("data-field", "files-sharing-manage");
        ctx.on_window_event(&go, "click", files::FOLDER_EVENT, top);
        util::append(&box_el, &go);
    }

    if let Some(kept) = kept {
        util::append(&box_el, &render_sync_head(kept, ctx));
    }

    // ⭐⭐ **One row per person** (`B-232` item 5): who they are to this
    // folder, how syncing with them stands, and the one act — the sharing
    // panel's rows and the old sync card's lines were the same people twice.
    let people = crate::shell::views::files::output::people(sharing, kept);
    if people.is_empty() {
        // ⛔ Never *private*: a claim about this device, the thing we know.
        let line = util::create_element("p");
        line.set_attribute("style", theme::HINT).ok();
        let _ = line.set_attribute("data-field", "files-shared-with-nobody");
        util::set_text(&line, &crate::i18n::t("files.shared_with_nobody", &[]));
        util::append(&box_el, &line);
    } else {
        let head = util::create_element("p");
        head.set_attribute("style", theme::HINT).ok();
        util::set_text(&head, &crate::i18n::t("files.people", &[]));
        util::append(&box_el, &head);
        for person in &people {
            util::append(&box_el, &render_person(person, sharing, kept, manage, ctx));
            // *Name…*'s question under the person it names (S10).
            if let Some((_, el)) = at_person.take_if(|(pid, _)| *pid == person.peer) {
                util::append(&box_el, &el);
            }
        }
    }
    if let Some(kept) = kept {
        render_conflicts(&box_el, kept, ctx);
    }

    if !manage {
        return box_el;
    }
    // What the two roles mean, said once, where the roles are chosen.
    let roles = util::create_element("p");
    roles.set_attribute("style", theme::HINT).ok();
    let _ = roles.set_attribute("data-field", "files-share-roles-note");
    util::set_text(&roles, &crate::i18n::t("files.roles_note", &[]));
    util::append(&box_el, &roles);

    // ⭐⭐ Sharing the whole Files Hub is asked first, saying what it hands
    // over and how to share less (11-30).
    if let Some((name, edit)) = &sharing.confirm {
        let ask = components::notice(&crate::i18n::t(
            "files.share_hub_confirm",
            &[("folder", &sharing.label), ("count", &count), ("name", name)],
        ));
        let _ = ask.set_attribute("data-field", "files-share-hub-confirm");
        let _ = ask.set_attribute("data-role", if *edit { "edit" } else { "view" });
        util::append(&box_el, &ask);
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let yes = components::button_el(&crate::i18n::t("files.share_hub_yes", &[("folder", &sharing.label)]), ButtonKind::Primary);
        let _ = yes.set_attribute("data-field", "files-share-hub-yes");
        ctx.on_window_event(&yes, "click", files::SHARE_FOLDER_EVENT, "confirm");
        util::append(&row, &yes);
        let no = components::button_el(&crate::i18n::t("btn.cancel", &[]), ButtonKind::Small);
        let _ = no.set_attribute("data-field", "files-share-hub-cancel");
        ctx.on_window_event(&no, "click", files::SHARE_FOLDER_EVENT, "cancel");
        util::append(&row, &no);
        util::append(&box_el, &row);
        return box_el;
    }
    // The act. No candidates means nobody to offer it to, and a picker with no
    // options plus a button that cannot work is the dead-control disease.
    if !sharing.candidates.is_empty() {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-key", "files-share-row");
        let options: Vec<(&str, &str)> =
            sharing.candidates.iter().map(|(pid, name)| (pid.as_str(), name.as_str())).collect();
        let picker = components::select(ctx, &options, &sharing.selected, files::SHARE_TARGET_EVENT);
        let _ = picker.set_attribute("data-field", "files-share-target");
        util::append(&row, &components::field(&crate::i18n::t("files.share_with", &[]), "", &picker));
        // ⭐ The invitation carries its role (11-29 (b)) — *Can view* unless picked.
        let (view_t, edit_t) = (crate::i18n::t("files.role_view", &[]), crate::i18n::t("files.role_edit", &[]));
        let role = components::select(
            ctx,
            &[("view", view_t.as_str()), ("edit", edit_t.as_str())],
            if sharing.invite_edit { "edit" } else { "view" },
            files::SHARE_ROLE_EVENT,
        );
        let _ = role.set_attribute("data-field", "files-share-invite-role");
        util::append(&row, &role);
        let share = components::button_el(&crate::i18n::t("files.share_folder", &[]), ButtonKind::Primary);
        let _ = share.set_attribute("data-field", "files-share-folder");
        // ⚠ The value carries the peer the picker is pointing at **as rendered**
        // — so a press acts on what the person is looking at, not on a selection
        // the window might have recomputed since.
        ctx.on_window_event(
            &share,
            "click",
            files::SHARE_FOLDER_EVENT,
            &format!("{}|{}", if sharing.invite_edit { "add-edit" } else { "add" }, sharing.selected),
        );
        util::append(&row, &share);
        util::append(&box_el, &row);
    }
    box_el
}

/// One person's row: their name, who they are to this folder, their sync
/// line, and the one act (`B-232` item 5).
///
/// The row's `data-field` says what they are to the folder, so a probe asks
/// for the row it means: `files-shared-by`, `files-shared-with-row` (with
/// `data-role`), or `files-member-row`.
fn render_person(
    person: &crate::shell::views::files::output::Person,
    sharing: &crate::shell::views::files::output::FolderSharing,
    kept: Option<&crate::shell::views::files::output::KeptView>,
    manage: bool,
    ctx: &DomCtx,
) -> Element {
    use crate::shell::views::files::output::Relation;
    let t = crate::i18n::t;
    let pid = &person.peer;
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let field = match person.relation {
        Relation::SharedBy => "files-shared-by",
        Relation::SharedWith { .. } => "files-shared-with-row",
        Relation::Member => "files-member-row",
    };
    let _ = row.set_attribute("data-field", field);
    let _ = row.set_attribute("data-peer", pid);
    // Keyed: a member reported or a share stopped changes who is above, and an
    // unkeyed row would put this person's role picker on another (`B-270`).
    let _ = row.set_attribute("data-key", &format!("person-{pid}"));
    let who = util::create_element("span");
    util::set_text(&who, &person.name);
    util::append(&row, &who);
    // ⭐ `B-232` item 7: somebody who reads as a short id asks to be named —
    // the person's own name for them, kept on this device.
    if !person.named {
        let name = components::button_el(&t("files.name_person", &[]), ButtonKind::Small);
        let _ = name.set_attribute("data-field", "files-name-person");
        ctx.on_window_event(&name, "click", files::FORM_EVENT, &format!("name|{pid}"));
        util::append(&row, &name);
    }

    match person.relation {
        Relation::SharedBy => {
            let rel = util::create_element("span");
            rel.set_attribute("style", theme::HINT).ok();
            util::set_text(&rel, &t("files.shared_with_you", &[]));
            util::append(&row, &rel);
        }
        Relation::SharedWith { can_edit } => {
            let _ = row.set_attribute("data-role", if can_edit { "edit" } else { "view" });
            if manage {
                // ⭐⭐ **Their role, on their row** (11-29 (b)): one person's *Can
                // edit* is F-12's versions grant to them and nobody else. The
                // option value carries the verb and the peer, so the change acts
                // on the row it is in.
                let (view, edit) = (format!("view|{pid}"), format!("edit|{pid}"));
                let (view_t, edit_t) = (t("files.role_view", &[]), t("files.role_edit", &[]));
                let role = components::select_inline(
                    ctx,
                    &[(view.as_str(), view_t.as_str()), (edit.as_str(), edit_t.as_str())],
                    if can_edit { &edit } else { &view },
                    files::SHARE_FOLDER_EVENT,
                );
                let _ = role.set_attribute("data-field", "files-share-role");
                util::append(&row, &role);
            } else {
                let role = util::create_element("span");
                util::set_text(&role, &t(if can_edit { "files.role_edit" } else { "files.role_view" }, &[]));
                util::append(&row, &role);
            }
        }
        Relation::Member => {}
    }

    if let Some(m) = &person.sync {
        let line = util::create_element("span");
        line.set_attribute("style", theme::HINT).ok();
        line.set_attribute("data-field", "files-kept-status").ok();
        line.set_attribute("data-member", &m.peer_id).ok();
        line.set_attribute("data-kept-state", m.state()).ok();
        util::set_text(&line, &m.sentence(&util::local_when));
        // The engine's own reason, for whoever asks — `F3` without putting a
        // transport error in the sentence a person reads.
        if let Some(why) = m.status.as_ref().and_then(|s| s.why.as_deref()) {
            line.set_attribute("title", why).ok();
        }
        util::append(&row, &line);
    }

    // The one act. *Leave* is the folder somebody shared with you, and the
    // files stay; *Stop sharing* is the same word the Sharing window uses for
    // the same act on the same record, because they are one act.
    match person.relation {
        Relation::SharedBy if kept.is_some() => {
            let leave = components::button_el(&t("files.leave", &[]), ButtonKind::Small);
            let _ = leave.set_attribute("data-field", "files-stop-keeping");
            ctx.on_window_event(&leave, "click", files::shared::STOP_KEEP_EVENT, &sharing.folder_id);
            util::append(&row, &leave);
        }
        Relation::SharedWith { .. } if manage => {
            let stop = components::button_el(&t("sharing.stop_sharing", &[]), ButtonKind::Destructive);
            let _ = stop.set_attribute("data-field", "files-stop-sharing");
            ctx.on_window_event(&stop, "click", files::SHARE_FOLDER_EVENT, &format!("drop|{pid}"));
            util::append(&row, &stop);
        }
        _ => {}
    }
    row
}

/// ⭐⭐ **A synced folder's own line** (`B-122`): what is on this peer, *Sync
/// now*, and — for a folder made here — ending every member's access at once.
/// The per-person lines are on the people's rows.
///
/// ⛔ *Every file is on this peer* only off the byte pass
/// ([`crate::domain::files::folder_sync::Status::kept`]); a pull that ran is never enough.
fn render_sync_head(kept: &crate::shell::views::files::output::KeptView, ctx: &DomCtx) -> Element {
    let t = crate::i18n::t;
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    let _ = row.set_attribute("data-field", "files-kept");
    let _ = row.set_attribute("data-folder-id", &kept.folder_id);
    let _ = row.set_attribute("data-kept-state", kept.state());
    let _ = row.set_attribute("data-conflicts", &kept.conflicts.len().to_string());
    if let Some(said) = kept.folder_line() {
        let line = util::create_element("span");
        line.set_attribute("style", theme::HINT).ok();
        line.set_attribute("data-field", "files-kept-folder-line").ok();
        util::set_text(&line, &said);
        util::append(&row, &line);
    }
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
    // A folder made here: stopping ends everyone's access, viewers too (11-29),
    // and it says so. The files stay.
    if kept.made_here {
        let stop = components::button_el(&t("files.stop_sharing_everyone", &[]), ButtonKind::Small);
        let _ = stop.set_attribute("data-field", "files-stop-keeping");
        ctx.on_window_event(&stop, "click", files::shared::STOP_KEEP_EVENT, &kept.folder_id);
        util::append(&row, &stop);
    }
    row
}

/// Files changed on both peers, each with its choices, and the escape from a
/// member holding us (`B-136` §5).
fn render_conflicts(card: &Element, kept: &crate::shell::views::files::output::KeptView, ctx: &DomCtx) {
    let t = crate::i18n::t;
    // ⭐ B-136 §5: the hold is unbounded while they are online and do not act,
    // so the person waiting gets an escape — one sync past the mark.
    if kept.state() == "waiting" {
        let take = components::button_el(&t("files.take_anyway", &[("name", &kept.from_name)]), ButtonKind::Small);
        let _ = take.set_attribute("data-field", "files-take-anyway");
        if kept.syncing {
            let _ = take.set_attribute("disabled", "");
        }
        ctx.on_window_event(&take, "click", files::shared::TAKE_ANYWAY_EVENT, &kept.folder_id);
        util::append(card, &take);
    }
    // ⭐ …and the person with the conflict is told someone is waiting on it.
    if !kept.conflicts.is_empty() {
        let holds = components::hint_line(&t("files.conflict_holds_them", &[("name", &kept.from_name)]));
        holds.set_attribute("data-field", "files-conflict-holds").ok();
        util::append(card, &holds);
    }

    for c in &kept.conflicts {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-conflict");
        let _ = row.set_attribute("data-file-name", &c.path);
        // Keyed: a conflict settles on sync, and its row's buttons must not pass
        // to the next one under a focused key press (`B-270`).
        let _ = row.set_attribute("data-key", &format!("conflict-{}", c.path));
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
        util::append(card, &row);
        if let Some(view) = comparing {
            util::append(card, &render_compare(view, &kept.from_name, None));
        }
    }
}

/// ⭐ **A synced folder's *keep both* rule** (`B-136` §2, F-13): what happens
/// when a file is changed on two devices, the switch, and every pair it made —
/// with *Compare* and *keep this one* on each.
fn render_keep_both(view: &crate::shell::views::files::output::KeepBothView, ctx: &DomCtx) -> Element {
    let t = crate::i18n::t;
    let card = components::card("");
    let _ = card.set_attribute("data-field", "files-keep-both");
    let _ = card.set_attribute("data-key", "files-keep-both");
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
    // R-4: a changed rule decides only once a merge base holds it (`B-362`).
    let when = util::create_element("div");
    when.set_attribute("style", theme::HINT).ok();
    let _ = when.set_attribute("data-field", "files-keep-both-applies");
    util::set_text(&when, &t("files.keep_both_applies", &[]));
    util::append(&card, &when);

    for (original, copy) in &view.pairs {
        let row = util::create_element("div");
        row.set_attribute("style", theme::ROW_INLINE).ok();
        let _ = row.set_attribute("data-field", "files-keep-both-pair");
        let _ = row.set_attribute("data-file-name", original);
        let _ = row.set_attribute("data-key", &format!("pair-{copy}"));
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
/// The listing, with `at_row`'s form (taken when its row is drawn) in a panel under that row.
fn render_list(output: &FilesOutput, ctx: &DomCtx, at_row: &mut Option<(String, Element)>) -> Element {
    let (table, tbody) = components::file_list(
        &crate::i18n::t("files.col_name", &[]),
        &[(&crate::i18n::t("files.col_kind", &[]), false), (&crate::i18n::t("filetransfer.col_size", &[]), true)],
    );
    for item in &output.browse.items {
        let tr = render_item(item, output, ctx);
        util::append(&tbody, &tr);
        let here = item.entry.as_ref().map(|e| e.encode());
        if let Some((key, el)) = at_row.take_if(|(key, _)| here.as_deref() == Some(key.as_str())) {
            let (panel_row, panel) = components::row_panel(4, "");
            panel_row.set_attribute("data-key", &format!("files-form-row|{key}")).ok();
            components::mark_row_open(&tr);
            util::append(&panel, &el);
            util::append(&tbody, &panel_row);
        }
    }
    table
}

fn render_item(item: &crate::shell::views::files::output::Item, output: &FilesOutput, ctx: &DomCtx) -> Element {
    if let Some(target) = &item.link {
        let row = link_row(ctx, &item.name, item.detail.as_deref(), target);
        row.set_attribute("data-field", "files-link-row").ok();
        row.set_attribute("data-key", &format!("l|{}", item.name)).ok();
        return row;
    }
    let size = match (item.count, item.row.as_ref().map(|r| r.size)) {
        (Some(n), _) => crate::i18n::t_plural("files.items", n as i64, &[("n", &n.to_string())]),
        // A file-bundle entry whose blob has not arrived carries no size (FILES
        // A14-1): say so, never `0 B`.
        (None, Some(None)) => crate::i18n::t("apps.v_not_held", &[]),
        _ => crate::base::bytes::human_bytes(item.size),
    };
    let row = components::file_row(
        ctx,
        components::FileRow {
            group: item.group,
            name: &item.name,
            detail: item.detail.as_deref(),
            cells: vec![
                components::FileCell::Text { text: crate::i18n::t(item.group.label_key(), &[]), numeric: false },
                components::FileCell::Text { text: size, numeric: true },
            ],
            open: item.open_path.as_deref().map(|path| (files::FOLDER_EVENT, path)),
            actions: Some(render_actions(item, output, ctx)),
        },
    );
    let tr = row.tr;
    match (&item.open_path, &row.open) {
        (Some(path), Some(open)) => {
            open.set_attribute("data-field", "files-folder").ok();
            open.set_attribute("data-folder-path", path).ok();
            tr.set_attribute("data-field", "files-folder-row").ok();
            tr.set_attribute("data-folder-path", path).ok();
            tr.set_attribute("data-key", &format!("d|{path}")).ok();
        }
        _ => {
            tr.set_attribute("data-field", "files-row").ok();
            tr.set_attribute("data-file-name", &item.name).ok();
            let key = match &item.row {
                Some(r) => {
                    let file = r.file.encode();
                    tr.set_attribute("data-file-ref", &file).ok();
                    format!("f|{file}")
                }
                None => format!("n|{}", item.name),
            };
            tr.set_attribute("data-key", &key).ok();
        }
    }
    // ⬆ Keyed: an upload landing, a search keystroke or a rename re-sorts the
    // rows, and an unkeyed row matched by position would carry an open *More*
    // onto another file's actions (`B-270`).
    tr
}

/// ⭐ A link's row (FILES A14-1, `B-328` step 1b): its name and *link →
/// target*. ⛔ **No open, no download, no size** — a link is never followed,
/// and it has no bytes of its own to count.
fn link_row(ctx: &DomCtx, name: &str, detail: Option<&str>, target: &str) -> Element {
    let row = components::file_row(
        ctx,
        components::FileRow {
            group: crate::base::file_types::Group::Other,
            name,
            detail,
            cells: vec![
                components::FileCell::Text { text: String::new(), numeric: false },
                components::FileCell::Text { text: String::new(), numeric: true },
            ],
            open: None,
            actions: None,
        },
    );
    row.tr.set_attribute("data-link-target", target).ok();
    row.tr
}

/// A row's acts: the common ones in sight (Download, Rename, Move, Delete),
/// the rest under *More*.
fn render_actions(item: &crate::shell::views::files::output::Item, output: &FilesOutput, ctx: &DomCtx) -> Element {
    let acts = components::file_actions();
    let (more, more_body) = components::disclosure(&crate::i18n::t("files.more", &[]));
    more.set_attribute("data-field", "files-more").ok();
    // A menu in a row, laid out by `.fm-actions details` — not the stacked
    // disclosure's own margins.
    more.remove_attribute("style").ok();
    more_body.remove_attribute("style").ok();
    if let Some(summary) = more.first_element_child() {
        summary.remove_attribute("style").ok();
    }
    // A choice closes the menu. A window that tears down closed it on the redraw
    // the choice caused; one redrawn in place keeps the person's `open` (`B-270`).
    ctx.listen(&more_body, "click", |ev| {
        use wasm_bindgen::JsCast;
        let chose = ev.target().and_then(|t| t.dyn_into::<Element>().ok()).is_some_and(|t| t.closest("button").ok().flatten().is_some());
        let details = ev.current_target().and_then(|t| t.dyn_into::<Element>().ok()).and_then(|b| b.parent_element());
        if let (true, Some(details)) = (chose, details) {
            details.remove_attribute("open").ok();
        }
    });
    // ⭐ `B-372`: the file's open conflict, first and in sight — the row says why it is not as the
    // person left it, and the press goes to the choice (operator, 12-12 (b)).
    if let (true, Some(crate::shell::views::files::output::Entry::File(FileRef::InFolder { folder, rel }))) =
        (item.conflict, &item.entry)
    {
        let b = components::button_el(&crate::i18n::t("files.row_conflict", &[]), ButtonKind::Plain);
        b.set_attribute("data-field", "files-row-conflict").ok();
        ctx.on_window_event(&b, "click", files::shared::ROW_CONFLICT_EVENT, &format!("{folder}|{rel}"));
        util::append(&acts, &b);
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
        // ⭐ `B-128` item 2: only on what an app was given — no empty list.
        if item.apps > 0 {
            let b = components::button_el(&crate::i18n::t("files.access", &[("n", &item.apps.to_string())]), ButtonKind::Plain);
            b.set_attribute("data-field", "files-access").ok();
            ctx.on_window_event(&b, "click", files::FORM_EVENT, &format!("access|{encoded}"));
            util::append(&acts, &b);
        }
        if output.browse.editable && entry.movable() {
            let b = components::button_el(&crate::i18n::t("btn.move", &[]), ButtonKind::Plain);
            b.set_attribute("data-field", "files-move").ok();
            ctx.on_window_event(&b, "click", files::MOVE_EVENT, &format!("start|{encoded}"));
            util::append(&acts, &b);
        }
        // ⭐ `B-232` item 8: a directory at the Files Hub's own top can become a
        // folder of its own, so it can be shared by itself. Under *More*: it is
        // a one-time tidy, not an everyday act.
        let at_hub_top = output.folder_sharing.as_ref().is_some_and(|s| s.is_root && s.within.is_empty());
        if output.browse.editable && at_hub_top {
            if let crate::shell::views::files::output::Entry::Dir { rel, .. } = entry {
                if !rel.contains('/') {
                    let b = components::button_el(&crate::i18n::t("files.lift_dir", &[]), ButtonKind::Plain);
                    b.set_attribute("class", "btn-plain").ok();
                    b.set_attribute("data-field", "files-lift-dir").ok();
                    b.set_attribute("data-file-name", &item.name).ok();
                    ctx.on_window_event(&b, "click", files::LIFT_EVENT, &encoded);
                    util::append(&more_body, &b);
                    has_more = true;
                }
            }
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
        (FileAction::SaveToDevice, FileRef::Offer { blob_hex }) => {
            // This window pressed: the save reports here (`B-262`).
            let (owner, wid) = (ctx.offer_attempt.owner.clone(), ctx.window_id);
            ctx.listen(&b, "click", move |_| owner.claim(wid));
            ctx.on_action(&b, "click", Action::SaveOwnOffer { peer_id, offer_id: blob_hex.clone(), filename: name })
        }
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
        let (table, tbody) = components::file_list(
            &crate::i18n::t("files.col_folder", &[]),
            &[(&crate::i18n::t("files.col_from", &[]), false), (&crate::i18n::t("files.col_access", &[]), false)],
        );
        for (owner_name, f) in folders {
            let value = format!("{}|{}", f.owner, f.folder_id);
            let role = crate::i18n::t(if f.versions { "files.role_edit" } else { "files.role_view" }, &[]);
            let row = components::file_row(
                ctx,
                components::FileRow {
                    group: Group::Folder,
                    name: &f.label,
                    detail: None,
                    cells: vec![
                        components::FileCell::Text { text: owner_name.to_string(), numeric: false },
                        components::FileCell::Text { text: role, numeric: false },
                    ],
                    open: Some((files::shared::SHARED_OPEN_EVENT, &value)),
                    actions: None,
                },
            );
            if let Some(open) = &row.open {
                open.set_attribute("data-field", "files-shared-folder").ok();
                open.set_attribute("data-shared-folder", &value).ok();
            }
            row.tr.set_attribute("data-field", "files-shared-row").ok();
            // Keyed: rows land as each device answers (`B-270`).
            row.tr.set_attribute("data-key", &format!("shared-{value}")).ok();
            row.tr.set_attribute("data-role", if f.versions { "edit" } else { "view" }).ok();
            util::append(&tbody, &row.tr);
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

/// One open shared folder: where in it, the role's act, then one page of one
/// level — folders first, each opening the next level (`B-226`).
fn render_shared_folder(
    section: &Element,
    (open, owner_name): &(files::shared::OpenShared, String),
    kept_as: Option<&str>,
    ctx: &DomCtx,
) {
    let folder = &open.folder;
    // Shared with me › Holiday, from Ana › trip › 2024 — the same trail, and
    // the same Up, as a folder of your own.
    let place = crate::i18n::t("files.place_shared_with_me", &[]);
    let top = crate::i18n::t("files.shared_folder_from", &[("folder", &folder.label), ("name", owner_name)]);
    let segments: Vec<&str> = open.dir.split('/').filter(|s| !s.is_empty()).collect();
    let dirs: Vec<String> = (0..segments.len()).map(|n| segments[..=n].join("/")).collect();
    let mut steps: Vec<(&str, &str, &str)> =
        vec![(&place, files::shared::SHARED_OPEN_EVENT, ""), (&top, files::shared::SHARED_DIR_EVENT, "")];
    for (seg, dir) in segments.iter().zip(&dirs) {
        steps.push((seg, files::shared::SHARED_DIR_EVENT, dir));
    }
    let bar = util::create_element_with_class("div", "fm-toolbar");
    let up = components::button_el("", ButtonKind::Plain);
    up.set_attribute("data-field", "files-shared-up").ok();
    up.set_attribute("title", &crate::i18n::t("files.up", &[])).ok();
    up.set_attribute("aria-label", &crate::i18n::t("files.up", &[])).ok();
    util::append(&up, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Up));
    // One step back along the trail: the step before here.
    let (_, up_event, up_value) = steps[steps.len() - 2];
    ctx.on_window_event(&up, "click", up_event, up_value);
    util::append(&bar, &up);
    let (crumbs, links) = components::file_crumbs(ctx, &steps);
    crumbs.set_attribute("data-field", "files-crumbs").ok();
    for (n, b) in links.iter().enumerate() {
        if n == 0 {
            b.set_attribute("data-field", "files-shared-back").ok();
        } else {
            b.set_attribute("data-field", "files-shared-crumb").ok();
            b.set_attribute("data-folder-path", steps[n].2).ok();
        }
    }
    util::append(&bar, &crumbs);
    util::append(section, &bar);

    let note = components::hint_line(&crate::i18n::t("files.shared_live_note", &[("name", owner_name)]));
    note.set_attribute("data-field", "files-shared-live-note").ok();
    util::append(section, &note);

    // ⭐ The role's act: *Can edit* adds it to my files (or already has);
    // *Can view* saves a frozen copy.
    let value = format!("{}|{}", folder.owner, folder.folder_id);
    if kept_as.is_some() {
        let el = components::hint_line(&crate::i18n::t("files.added_here", &[("place", &crate::i18n::t("files.place_hub", &[]))]));
        el.set_attribute("data-field", "files-shared-kept").ok();
        util::append(section, &el);
    } else if folder.versions {
        let add = components::button_el(&crate::i18n::t("files.add_to_my_files", &[("place", &crate::i18n::t("files.place_hub", &[]))]), ButtonKind::Primary);
        add.set_attribute("data-field", "files-shared-keep").ok();
        ctx.on_window_event(&add, "click", files::shared::KEEP_EVENT, &value);
        util::append(section, &add);
    } else {
        let copy = components::button_el(&crate::i18n::t("files.save_copy", &[("place", &crate::i18n::t("files.place_hub", &[]))]), ButtonKind::Primary);
        copy.set_attribute("data-field", "files-shared-save-copy").ok();
        ctx.on_window_event(&copy, "click", files::shared::SAVE_COPY_EVENT, &value);
        util::append(section, &copy);
        let el = components::hint_line(&crate::i18n::t("files.save_copy_note", &[("name", owner_name)]));
        el.set_attribute("data-field", "files-shared-live-only").ok();
        util::append(section, &el);
    }

    let level = match &open.level {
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
    if !level.unreadable.is_empty() {
        let el = components::error(&crate::i18n::t(
            "files.unreadable_rows",
            &[("n", &level.unreadable.len().to_string()), ("names", &level.unreadable.join(", "))], // i18n-ignore — a separator between file paths
        ));
        el.set_attribute("data-field", "files-unreadable").ok();
        util::append(section, &el);
    }
    if level.dirs.is_empty() && level.files.is_empty() && level.links.is_empty() {
        let el = components::empty(&crate::i18n::t("files.empty", &[]));
        el.set_attribute("data-field", "files-empty").ok();
        util::append(section, &el);
        return;
    }
    let leaf = |rel: &str| rel.rsplit('/').next().unwrap_or(rel).to_string();
    let (table, tbody) = components::file_list(
        &crate::i18n::t("files.col_name", &[]),
        &[(&crate::i18n::t("files.col_kind", &[]), false), (&crate::i18n::t("filetransfer.col_size", &[]), true)],
    );
    for dir in &level.dirs {
        let row = components::file_row(
            ctx,
            components::FileRow {
                group: Group::Folder,
                name: &leaf(dir),
                detail: None,
                cells: vec![
                    components::FileCell::Text { text: crate::i18n::t(Group::Folder.label_key(), &[]), numeric: false },
                    components::FileCell::Text { text: String::new(), numeric: true },
                ],
                open: Some((files::shared::SHARED_DIR_EVENT, dir)),
                actions: None,
            },
        );
        if let Some(open) = &row.open {
            open.set_attribute("data-field", "files-shared-dir").ok();
            open.set_attribute("data-folder-path", dir).ok();
        }
        row.tr.set_attribute("data-field", "files-shared-dir-row").ok();
        row.tr.set_attribute("data-folder-path", dir).ok();
        util::append(&tbody, &row.tr);
    }
    for file in &level.files {
        let name = leaf(&file.rel);
        let group = crate::base::file_types::group_of(&name);
        let acts = components::file_actions();
        let save = components::file_action(&crate::i18n::t("filetransfer.save_to_device", &[]));
        save.set_attribute("data-field", "files-shared-save").ok();
        save.set_attribute("data-file-name", &file.rel).ok();
        ctx.on_window_event(&save, "click", files::shared::SHARED_SAVE_EVENT, &file.rel);
        util::append(&acts, &save);
        let row = components::file_row(
            ctx,
            components::FileRow {
                group,
                name: &name,
                detail: None,
                cells: vec![
                    components::FileCell::Text { text: crate::i18n::t(group.label_key(), &[]), numeric: false },
                    components::FileCell::Text {
                        text: file
                            .record
                            .size
                            .map(crate::base::bytes::human_bytes)
                            .unwrap_or_else(|| crate::i18n::t("apps.v_not_held", &[])),
                        numeric: true,
                    },
                ],
                open: None,
                actions: Some(acts),
            },
        );
        row.tr.set_attribute("data-field", "files-shared-file").ok();
        row.tr.set_attribute("data-file-name", &file.rel).ok();
        util::append(&tbody, &row.tr);
    }
    // ⭐ `B-328` step 1b: a link in their folder, as one in ours.
    for (rel, target) in &level.links {
        let target = String::from_utf8_lossy(target);
        let detail = crate::i18n::t("files.link_to", &[("target", &target)]);
        let row = link_row(ctx, &leaf(rel), Some(&detail), &target);
        row.set_attribute("data-field", "files-shared-link").ok();
        row.set_attribute("data-file-name", rel).ok();
        util::append(&tbody, &row);
    }
    util::append(section, &table);

    if level.pages > 1 {
        let pager = util::create_element("div");
        pager.set_attribute("style", theme::ROW_INLINE).ok();
        pager.set_attribute("data-field", "files-shared-pager").ok();
        if level.page > 0 {
            let prev = components::button_el(&crate::i18n::t("files.page_prev", &[]), ButtonKind::Small);
            prev.set_attribute("data-field", "files-shared-prev").ok();
            ctx.on_window_event(&prev, "click", files::shared::SHARED_PAGE_EVENT, &(level.page - 1).to_string());
            util::append(&pager, &prev);
        }
        let at = util::create_element("span");
        at.set_attribute("data-field", "files-shared-page").ok();
        util::set_text(
            &at,
            &crate::i18n::t(
                "files.page_of",
                &[("page", &(level.page + 1).to_string()), ("pages", &level.pages.to_string()), ("n", &level.total.to_string())],
            ),
        );
        util::append(&pager, &at);
        if level.page + 1 < level.pages {
            let next = components::button_el(&crate::i18n::t("files.page_next", &[]), ButtonKind::Small);
            next.set_attribute("data-field", "files-shared-next").ok();
            ctx.on_window_event(&next, "click", files::shared::SHARED_PAGE_EVENT, &(level.page + 1).to_string());
            util::append(&pager, &next);
        }
        util::append(section, &pager);
    }
}
