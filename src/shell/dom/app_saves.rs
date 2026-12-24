//! The Saves panel — the Apps window's third view.
//!
//! Grid, player, and this. It is a *view*, not a modal: it replaces the window
//! body and its open/expanded state is persisted like every other structural
//! choice in that window, so a reload puts you back where you were.
//!
//! Built entirely from `components::` atoms and `theme::` tokens — a save is a
//! file, so its list is the file listing (`components::file_list`) that My
//! files draws the same saves with. Nothing here needs a look of its own, and
//! inventing one is how two surfaces that mean the same thing end up looking
//! different.

use web_sys::Element;

use crate::domain::apps::saves::{BackupRow, SaveRow};
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::views::games::{
    SAVES_BACKUP_EVENT, SAVES_DOWNLOAD_EVENT, SAVES_DROP_EVENT, SAVES_FOCUS_EVENT,
    SAVES_IMPORT_EVENT, SAVES_PANEL_EVENT, SAVES_PICKED_EVENT, SAVES_RESTORE_EVENT,
    SAVES_SCAN_EVENT, SAVES_SEND_EVENT, SAVES_TARGET_EVENT,
};

/// Everything the panel renders, resolved by the window.
pub struct SavesView<'a> {
    /// Every live save on this peer, its display name where the catalog still
    /// knows one, and how many backups it has.
    pub saves: Vec<(SaveRow, String, usize)>,
    /// `"{set}/{id}"` whose backups are expanded, `""` for none.
    pub focus: &'a str,
    /// The expanded row's backups, newest first. Empty unless `focus` names one.
    pub backups: Vec<BackupRow>,
    /// `(peer id, label)` for every peer we could send to or ask.
    pub peers: Vec<(String, String)>,
    /// The peer currently chosen.
    pub target: &'a str,
    /// `(offer id, app name, set, id)` for each save that peer is offering.
    pub found: Vec<(String, String, String, String)>,
    /// The last thing an action said, already written for a person.
    pub status: &'a str,
    pub busy: bool,
    /// Heads the back button — the launcher's own title.
    pub back_label: &'a str,
    /// Where a picked save file waits for the window (`SavesUi::picked`).
    pub saves_ui: std::rc::Rc<std::cell::RefCell<crate::shell::views::games::SavesUi>>,
}

/// Render the panel into `container`.
pub fn render(container: &Element, ctx: &DomCtx, view: &SavesView) {
    util::clear_children(container);

    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::PANEL_SURFACE);

    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::ROW_START);
    let back = components::button_value(
        ctx,
        &format!("\u{2190} {}", view.back_label),
        ButtonKind::Small,
        SAVES_PANEL_EVENT,
        "",
    );
    util::append(&head, &back);
    let title = util::create_element("div");
    util::set_attr(&title, "style", theme::PANEL_TITLE);
    util::set_text(&title, &crate::i18n::t("saves.open", &[]));
    util::append(&head, &title);
    util::append(&wrap, &head);

    // The status line sits ABOVE the tables, not beside the button that
    // produced it: every action here reports through one place, so a failure
    // cannot land somewhere the user has already scrolled past.
    if !view.status.is_empty() {
        util::append(&wrap, &components::notice(view.status));
    }
    if view.busy {
        util::append(&wrap, &components::loading(&crate::i18n::t("status.loading", &[])));
    }

    util::append(&wrap, &saves_card(ctx, view));
    util::append(&wrap, &file_card(ctx, view));
    util::append(&wrap, &import_card(ctx, view));
    util::append(container, &wrap);
}

/// The list of this peer's saves, each with its actions and (when expanded) its
/// backups.
fn saves_card(ctx: &DomCtx, view: &SavesView) -> Element {
    let card = components::card(&crate::i18n::t("saves.open", &[]));
    if view.saves.is_empty() {
        util::append(&card, &components::empty(&crate::i18n::t("saves.empty", &[])));
        return card;
    }

    let (table, body) = components::file_list(
        &crate::i18n::t("label.name", &[]),
        &[(&crate::i18n::t("saves.col_size", &[]), true), ("", false)],
    );
    for (row, name, backup_count) in &view.saves {
        // R12's state key (`S-1`) — what every event on this row names.
        let key = row.key.clone();
        let expanded = view.focus == key;

        let actions = components::file_actions();
        util::append(
            &actions,
            &components::button_value(ctx, &crate::i18n::t("saves.backup", &[]), ButtonKind::Plain, SAVES_BACKUP_EVENT, &key),
        );
        util::append(&actions, &download_button(ctx, &key, ButtonKind::Plain));
        util::append(
            &actions,
            &components::button_value(ctx, &crate::i18n::t("saves.send", &[]), ButtonKind::Plain, SAVES_SEND_EVENT, &key),
        );
        // Expanding is a toggle: pressing the open row's own button collapses
        // it, so the list cannot get stuck open on a row you are done with. It
        // carries the row's count, so it stays in sight rather than with the
        // acts that show on hover.
        let backups = components::button_value(
            ctx,
            // This row's own count. It used to read `view.backups`, which
            // holds only the EXPANDED row's backups, so every other row
            // showed that row's number (found by the Saves panel e2e).
            &crate::i18n::t("saves.backups", &[("n", &backup_count.to_string())]),
            ButtonKind::Plain,
            SAVES_FOCUS_EVENT,
            if expanded { "" } else { &key },
        );

        let tr = components::file_row(
            ctx,
            components::FileRow {
                group: crate::base::file_types::Group::Archive,
                name,
                detail: None,
                cells: vec![
                    components::FileCell::Text { text: crate::base::bytes::human_bytes(row.bytes as u64), numeric: true },
                    components::FileCell::El(backups),
                ],
                open: None,
                actions: Some(actions),
            },
        )
        .tr;
        // Keyed: a save added above must not hand this row's Backup to another
        // (`B-270`).
        util::set_attr(&tr, "data-key", &format!("save-{key}"));
        util::append(&body, &tr);

        if expanded {
            let backups = components::tr(vec![backups_cell(ctx, view, &key)]);
            util::set_attr(&backups, "data-key", &format!("save-backups-{key}"));
            util::append(&body, &backups);
        }
    }
    util::append(&card, &table);
    card
}

/// The expanded row's backups, as a nested cell spanning the row.
fn backups_cell(ctx: &DomCtx, view: &SavesView, key: &str) -> Element {
    let cell = util::create_element("td");
    util::set_attr(&cell, "colspan", "4");
    util::set_attr(&cell, "style", theme::TD_NESTED);
    if view.backups.is_empty() {
        util::append(
            &cell,
            &components::empty(&crate::i18n::t("saves.no_backups", &[])),
        );
        return cell;
    }
    for b in &view.backups {
        let row = util::create_element("div");
        util::set_attr(&row, "style", theme::ROW_INLINE);
        let when = util::create_element("span");
        util::set_attr(&when, "style", theme::HINT);
        util::set_text(
            &when,
            &format!(
                "{}  ·  {}",
                stamp_label(b.stamp_ms),
                crate::base::bytes::human_bytes(b.bytes as u64)
            ),
        );
        util::append(&row, &when);
        let reference = format!("{key}/{}", b.stamp_ms);
        util::append(
            &row,
            &components::button_value(
                ctx,
                &crate::i18n::t("saves.restore", &[]),
                ButtonKind::Small,
                SAVES_RESTORE_EVENT,
                &reference,
            ),
        );
        util::append(&row, &download_button(ctx, &reference, ButtonKind::Small));
        util::append(
            &row,
            &components::button_value(
                ctx,
                &crate::i18n::t("btn.delete", &[]),
                ButtonKind::Destructive,
                SAVES_DROP_EVENT,
                &reference,
            ),
        );
        util::append(&cell, &row);
    }
    cell
}

/// "Download save file" for a save (its state key) or a backup
/// (`{key}/{stamp}`) — the same words the Files window uses for the same act.
fn download_button(ctx: &DomCtx, reference: &str, kind: ButtonKind) -> Element {
    let b = components::button_value(
        ctx,
        &crate::i18n::t("files.download_save", &[]),
        kind,
        SAVES_DOWNLOAD_EVENT,
        reference,
    );
    b.set_attribute("data-field", "saves-download").ok();
    b.set_attribute("data-save-ref", reference).ok();
    b
}

/// The device half: bring a `.entitysave` file in from this device — a save
/// someone handed over on a USB stick, or one this profile downloaded before.
fn file_card(ctx: &DomCtx, view: &SavesView) -> Element {
    let card = components::card(&crate::i18n::t("saves.file_heading", &[]));
    let hint = util::create_element("p");
    util::set_attr(&hint, "style", theme::HINT);
    util::set_text(&hint, &crate::i18n::t("saves.file_hint", &[]));
    util::append(&card, &hint);
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::ROW_INLINE);
    let actions = ctx.actions.clone();
    let rp = ctx.repaint.clone();
    let window_id = ctx.window_id;
    let attempt = ctx.offer_attempt.clone();
    let ui = view.saves_ui.clone();
    crate::shell::dom::file_transfer::file_picker(
        &row,
        ctx,
        &crate::i18n::t("files.import_save", &[]),
        ButtonKind::Secondary,
        "saves-import-file",
        move |name, bytes| {
            // Not an offer: clear the shared slot the picker reports a slow read
            // on, and let the panel's own status line take over.
            attempt.clear();
            ui.borrow_mut().picked = Some((name, bytes));
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id,
                event: SAVES_PICKED_EVENT.into(),
                value: String::new(),
            });
            rp();
        },
    );
    util::append(&card, &row);
    card
}

/// The cross-peer half: choose a peer, ask what it offers, take one.
fn import_card(ctx: &DomCtx, view: &SavesView) -> Element {
    let card = components::card(&crate::i18n::t("saves.import_heading", &[]));

    if view.peers.is_empty() {
        util::append(
            &card,
            &components::empty(&crate::i18n::t("saves.err_no_peer", &[])),
        );
        return card;
    }

    let options: Vec<(&str, &str)> = view
        .peers
        .iter()
        .map(|(id, label)| (id.as_str(), label.as_str()))
        .collect();
    let picker = components::select(ctx, &options, view.target, SAVES_TARGET_EVENT);
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.peer", &[]), "", &picker),
    );
    util::append(
        &card,
        &components::button(
            ctx,
            &crate::i18n::t("saves.scan", &[]),
            ButtonKind::Secondary,
            SAVES_SCAN_EVENT,
        ),
    );

    if view.found.is_empty() {
        return card;
    }
    let (table, body) = components::table(&[&crate::i18n::t("label.name", &[]), ""]);
    for (offer_id, app_name, files_by, _id) in &view.found {
        // What the bundle files by (its R12 key, or a pre-`S-1` bundle's id)
        // rides in the row's tooltip rather than a column: it must be
        // inspectable, but it is a slug and does not deserve a column.
        let name = components::td_text(app_name);
        util::set_attr(&name, "title", files_by);
        util::append(
            &body,
            &components::tr(vec![
                name,
                components::td(&components::button_value(
                    ctx,
                    &crate::i18n::t("saves.import", &[]),
                    ButtonKind::Primary,
                    SAVES_IMPORT_EVENT,
                    offer_id,
                )),
            ]),
        );
    }
    util::append(&card, &table);
    card
}

/// A backup's timestamp as a local date-time.
///
/// **One expression, in [`util::local_datetime`]** — the Feed window needed the
/// same answer for a post's `created_at`, and two surfaces formatting a time
/// two ways is C15 with a person reading both on one screen.
pub(crate) fn stamp_label(stamp_ms: u64) -> String {
    util::local_datetime(stamp_ms)
}
