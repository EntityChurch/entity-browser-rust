//! Theme Editor DOM renderer — pure consumer of
//! [`ThemeEditorOutput`](crate::shell::views::theme_editor::model::ThemeEditorOutput).
//!
//! Three panes (12-19 (f)): **Gallery** — every theme as a card, and the one picked shown as the app (a sample
//! window whose tokens are set on it alone) and as a site (a sample page, its own document in a frame with no
//! scripts); **Desktop themes** — the app's tokens, below; **Site themes** — a site's values, with the sample page
//! redrawn from the draft as you type.
//!
//! Edit buffers live HERE, in the DOM (`data-token` inputs), not in the
//! tree — a per-keystroke tree write would rebuild the section and destroy
//! focus. Save/preview read the live values back out of the DOM:
//! - **Live preview**: every `input` event rebuilds `#theme-vars` from the
//!   draft (`theme_tokens::install_preview`) — no registry, no tree, no
//!   rebuild, so focus survives. Revert/save/load re-install the real theme.
//! - **Save** packs `label\x1fscheme\x1ftoken=value…` into one
//!   `save_theme` window event (the multi-field `\x1f` convention).
//!
//! Field ids carry the model's `revision` (`tok-{rev}-{token}`), so a
//! load/revert/save bumps every id and stale drafts stop shadowing the
//! re-initialized values.

use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::base::theme_tokens;
use crate::shell::views::theme_editor::model::{
    EditingTheme, Gallery, GalleryCard, SiteEditing, ThemeEditorOutput, TAB_DESKTOP, TAB_GALLERY, TAB_SITE,
};

const SEP: &str = "\x1f";

pub fn render(container: &Element, output: &ThemeEditorOutput, ctx: &DomCtx) {
    util::clear_children(container);

    let wrapper = util::create_element("div");
    wrapper.set_attribute("style", theme::SECTION).ok();

    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::HEADING).ok();
    util::set_text(&h2, &crate::i18n::t("window.theme_editor", &[]));
    util::append(&wrapper, &h2);

    let (gallery_l, desktop_l, site_l) = (
        crate::i18n::t("theme.tab.gallery", &[]),
        crate::i18n::t("theme.tab.desktop", &[]),
        crate::i18n::t("theme.tab.site", &[]),
    );
    let tabs = [
        components::Tab { label: &gallery_l, value: TAB_GALLERY, selected: output.tab == TAB_GALLERY },
        components::Tab { label: &desktop_l, value: TAB_DESKTOP, selected: output.tab == TAB_DESKTOP },
        components::Tab { label: &site_l, value: TAB_SITE, selected: output.tab == TAB_SITE },
    ];
    util::append(&wrapper, &components::tabs(ctx, "theme-editor-tab", &tabs, "set_tab"));

    match output.tab {
        TAB_DESKTOP => {
            render_picker(&wrapper, output, ctx);
            match &output.editing {
                Some(editing) => render_editor(&wrapper, editing, output, ctx),
                None => util::append(&wrapper, &components::empty(&crate::i18n::t("theme.no_theme", &[]))),
            }
        }
        TAB_SITE => render_site_pane(&wrapper, output, ctx),
        _ => render_gallery(&wrapper, &output.gallery, ctx),
    }

    // Status line (D13): create/save/delete outcomes land here, including
    // refusals with their reason. Stable hook for the e2e.
    if !output.status.is_empty() {
        let status = util::create_element("p");
        status.set_attribute("style", theme::NOTE).ok();
        status.set_attribute("data-field", "theme-editor-status").ok();
        util::set_text(&status, &output.status);
        util::append(&wrapper, &status);
    }

    util::append(container, &wrapper);
}

/// "Themes" card: load an existing user theme + duplicate-a-base creation row.
fn render_picker(parent: &Element, output: &ThemeEditorOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("theme.themes", &[]));

    if !output.user_themes.is_empty() {
        let options: Vec<(&str, &str)> =
            output.user_themes.iter().map(|t| (t.name.as_str(), t.label.as_str())).collect();
        let selected =
            output.user_themes.iter().find(|t| t.selected).map(|t| t.name.as_str()).unwrap_or("");
        let load = components::select(ctx, &options, selected, "load_theme");
        load.set_attribute("name", &format!("theme-editor-load-{}", output.window_id)).ok();
        util::append(
            &card,
            &components::field(&crate::i18n::t("theme.yours_app", &[]), "", &load),
        );
    }

    // New-from row: base select + name input + Create (submit-time reads).
    let base_options: Vec<(&str, &str)> =
        output.base_themes.iter().map(|t| (t.name.as_str(), t.label.as_str())).collect();
    let base_selected =
        output.base_themes.iter().find(|t| t.selected).map(|t| t.name.as_str()).unwrap_or("");
    // The pick is held in drafts per revision, or a redraw put Dark back and
    // Create used it (`B-270`).
    let base = components::tracked_select(ctx, &format!("theme-new-base-{}", output.revision), &base_options, base_selected);
    util::append(
        &card,
        &components::field(&crate::i18n::t("theme.new_from", &[]), "", &base),
    );

    let name_field = format!("theme-new-name-{}", output.revision);
    let name = components::text_input(
        ctx,
        &name_field,
        "",
        &crate::i18n::t("theme.name_placeholder", &[]),
    );
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.name", &[]), "", &name),
    );

    let create = components::button_el(&crate::i18n::t("btn.create", &[]), ButtonKind::Primary);
    create.set_attribute("data-field", "theme-create").ok();
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        let card_ref = card.clone();
        ctx.listen(&create, "click", move |_| {
            // The live card: in a window redrawn in place the one this was built on is discarded.
            let card_ref = crate::shell::dom::morph::live(&card_ref);
            let base = card_ref
                .query_selector("[data-field^='theme-new-base-']")
                .ok()
                .flatten()
                .and_then(|el| el.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_default();
            let name = input_value(&card_ref, &name_field).unwrap_or_default();
            // No empty-name early-out: the model's validation reports
            // "theme name is empty" through the status line (D13 — a
            // click that does nothing is a silent no-op).
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id,
                event: "create_theme".into(),
                value: format!("{base}{SEP}{name}"),
            });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &create);
    util::append(&card, &row);

    util::append(parent, &card);
}

/// The editor card for the loaded theme: label/scheme + grouped token rows
/// (S7 — repeated records are tables) + Save/Revert/Delete.
fn render_editor(parent: &Element, editing: &EditingTheme, output: &ThemeEditorOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("theme.edit_title", &[("label", &editing.label)]));
    let rev = output.revision;

    // The live preview repaints the WHOLE app from the draft — say so up
    // front, or the first keystroke reads as "my theme changed?!".
    let preview_hint = util::create_element("p");
    preview_hint.set_attribute("style", theme::HINT).ok();
    util::set_text(
        &preview_hint,
        &crate::i18n::t("theme.preview_hint", &[]),
    );
    util::append(&card, &preview_hint);
    util::append(&card, &components::hint_line(&crate::i18n::t("theme.kept_at", &[("path", &editing.kept_at)])));

    let label_field = format!("theme-label-{rev}");
    let label = components::text_input(
        ctx,
        &label_field,
        &editing.label,
        &crate::i18n::t("theme.label_placeholder", &[]),
    );
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.label", &[]), "", &label),
    );

    // Held in drafts per revision, or a redraw put the saved scheme back while
    // the preview kept the picked one, and Save stored the old (`B-270`).
    let scheme = components::tracked_select(
        ctx,
        &format!("theme-scheme-{rev}"),
        &[
            ("dark", &crate::i18n::t("theme.scheme_dark", &[])),
            ("light", &crate::i18n::t("theme.scheme_light", &[])),
        ],
        &editing.scheme,
    );
    {
        let card_ref = card.clone();
        ctx.listen(&scheme, "change", move |_| preview_from_dom(&crate::shell::dom::morph::live(&card_ref)));
    }
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("theme.scheme", &[]),
            &crate::i18n::t("theme.scheme_hint", &[]),
            &scheme,
        ),
    );

    for group in &editing.groups {
        util::append(&card, &components::subheading(&crate::i18n::t(group.title, &[])));
        let (table, tbody) = components::table(&[&crate::i18n::t("theme.col_token", &[]), &crate::i18n::t("theme.col_value", &[])]);
        for (token, value) in &group.rows {
            let cell = util::create_element("div");
            cell.set_attribute("style", theme::TREE_ROW).ok();

            let field_id = format!("tok-{rev}-{token}");
            let text = components::text_input(ctx, &field_id, value, "");
            text.set_attribute("data-token", token).ok();
            {
                let card_ref = card.clone();
                ctx.listen(&text, "input", move |_| preview_from_dom(&crate::shell::dom::morph::live(&card_ref)));
            }

            // Hex-parseable values get a native picker synced INTO the text
            // input (the text input stays authoritative — non-hex edits just
            // leave the swatch behind).
            if let Some(hex) = hex6(value) {
                // Shows the draft when it is a colour: the swatch renders its
                // value, and a redraw put the saved one back (`B-270`).
                let shown = ctx.drafts.borrow().get(&field_id).and_then(|d| hex6(d)).unwrap_or(hex);
                let swatch = components::color_swatch_el(&shown);
                let card_ref = card.clone();
                let text_ref = text.clone();
                let drafts = ctx.drafts.clone();
                let field_for_draft = field_id.clone();
                ctx.listen(&swatch, "input", move |ev| {
                    let (card_ref, text_ref) = (crate::shell::dom::morph::live(&card_ref), crate::shell::dom::morph::live(&text_ref));
                    let Some(picked) = ev
                        .target()
                        .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                        .map(|i| i.value())
                    else {
                        return;
                    };
                    if let Some(input) = text_ref.dyn_ref::<web_sys::HtmlInputElement>() {
                        input.set_value(&picked);
                    }
                    // A programmatic set_value fires no `input` event — keep
                    // the draft map in step by hand, or a rebuild would
                    // resurrect the pre-pick text.
                    drafts.borrow_mut().insert(field_for_draft.clone(), picked);
                    preview_from_dom(&card_ref);
                });
                util::append(&cell, &swatch);
            }

            util::append(&cell, &text);
            let row = components::tr(vec![components::td_text(token), components::td(&cell)]);
            util::append(&tbody, &row);
        }
        util::append(&card, &table);
    }

    let buttons = util::create_element("div");
    buttons.set_attribute("style", theme::BTN_ROW).ok();

    let save = components::button_el(&crate::i18n::t("btn.save", &[]), ButtonKind::Primary);
    save.set_attribute("data-field", "theme-save").ok();
    {
        let actions = ctx.actions.clone();
        let rp = ctx.repaint.clone();
        let window_id = ctx.window_id;
        let card_ref = card.clone();
        let label_field = label_field.clone();
        ctx.listen(&save, "click", move |_| {
            let card_ref = crate::shell::dom::morph::live(&card_ref);
            let label = input_value(&card_ref, &label_field).unwrap_or_default();
            let scheme = card_ref
                .query_selector("[data-field^='theme-scheme-']")
                .ok()
                .flatten()
                .and_then(|el| el.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_else(|| "dark".to_string());
            let mut parts = vec![label, scheme];
            for (token, value) in token_values(&card_ref) {
                parts.push(format!("{token}={value}"));
            }
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id,
                event: "save_theme".into(),
                value: parts.join(SEP),
            });
            rp();
        });
    }
    util::append(&buttons, &save);

    util::append(
        &buttons,
        &components::button(ctx, &crate::i18n::t("btn.revert", &[]), ButtonKind::Secondary, "revert_theme"),
    );

    let delete = components::button(ctx, &crate::i18n::t("btn.delete", &[]), ButtonKind::Destructive, "delete_theme");
    delete.set_attribute("data-field", "theme-delete").ok();
    if editing.in_use {
        components::disable(&delete);
    }
    util::append(&buttons, &delete);
    util::append(&card, &buttons);

    if editing.in_use {
        let hint = util::create_element("p");
        hint.set_attribute("style", theme::HINT).ok();
        util::set_text(
            &hint,
            &crate::i18n::t("theme.in_use", &[]),
        );
        util::append(&card, &hint);
    }

    util::append(parent, &card);
}

/// Rebuild `#theme-vars` from the DRAFT currently in the DOM — the live
/// preview. Reads every `data-token` input + the scheme select under `root`.
fn preview_from_dom(root: &Element) {
    let scheme = root
        .query_selector("[data-field^='theme-scheme-']")
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<web_sys::HtmlSelectElement>().ok())
        .map(|s| s.value())
        .unwrap_or_else(|| "dark".to_string());
    theme_tokens::install_preview(&scheme, &token_values(root));
}

/// Collect `(token, live value)` from every `data-token` input under `root`,
/// in DOM order (= theme order).
fn token_values(root: &Element) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    let Ok(list) = root.query_selector_all("[data-token]") else {
        return vars;
    };
    for i in 0..list.length() {
        let Some(el) = list.get(i).and_then(|n| n.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            continue;
        };
        let Some(token) = el.get_attribute("data-token") else {
            continue;
        };
        vars.push((token, el.value()));
    }
    vars
}

/// The live value of the tracked input with `data-field == field` under
/// `root` (the submit-time read; the DOM value IS the draft).
fn input_value(root: &Element, field: &str) -> Option<String> {
    root.query_selector(&format!("[data-field='{field}']"))
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|i| i.value())
}

/// Normalize a CSS hex color to the 6-digit `#rrggbb` the native color input
/// requires. `None` for anything else (fonts, percentages, 4/8-digit alpha
/// forms — those rows render without a swatch).
fn hex6(value: &str) -> Option<String> {
    let digits = value.strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 => {
            let mut out = String::from("#");
            for c in digits.chars() {
                out.push(c);
                out.push(c);
            }
            Some(out.to_ascii_lowercase())
        }
        6 => Some(value.to_ascii_lowercase()),
        _ => None,
    }
}

/// ⭐ **The gallery**: the theme shown, as the app and as a site, with what to do with it; then every theme.
fn render_gallery(parent: &Element, g: &Gallery, ctx: &DomCtx) {
    let card = components::card(&g.label);
    card.set_attribute("data-gallery-shown", &g.name).ok();
    util::append(&card, &components::hint_line(&crate::i18n::t("theme.gallery.hint", &[])));
    let acts = util::create_element("div");
    acts.set_attribute("style", theme::BTN_ROW).ok();
    for (label, kind, event, field) in [
        ("theme.use", ButtonKind::Primary, "use_theme", "theme-use"),
        ("theme.try", ButtonKind::Secondary, "try_theme", "theme-try"),
        ("theme.untry", ButtonKind::Secondary, "untry_theme", "theme-untry"),
        ("theme.copy_desktop", ButtonKind::Secondary, "copy_as_desktop", "theme-copy-desktop"),
        ("theme.copy_site", ButtonKind::Secondary, "copy_as_site", "theme-copy-site"),
    ] {
        let b = components::button_value(ctx, &crate::i18n::t(label, &[]), kind, event, &g.name);
        b.set_attribute("data-field", field).ok();
        util::append(&acts, &b);
    }
    util::append(&card, &acts);
    let note = if g.has_sheet { "theme.site.with_sheet" } else { "theme.site.values_only" };
    util::append(&card, &samples(&g.desktop_style, &g.site_document, &crate::i18n::t(note, &[]), ctx));
    util::append(parent, &card);

    for (title, cards) in [("theme.gallery.yours", &g.yours), ("theme.gallery.builtin", &g.builtin), ("theme.gallery.styles", &g.styles)] {
        if cards.is_empty() {
            continue;
        }
        util::append(parent, &components::subheading(&crate::i18n::t(title, &[])));
        let grid = util::create_element("div");
        grid.set_attribute("style", theme::THEME_GALLERY_GRID).ok();
        for c in cards {
            util::append(&grid, &gallery_card(c, ctx));
        }
        util::append(parent, &grid);
    }
}

/// One theme as a card: its name over its four colours. Pressing it shows it above.
fn gallery_card(c: &GalleryCard, ctx: &DomCtx) -> Element {
    let b = components::button_value(ctx, &c.label, ButtonKind::Plain, "look_at", &c.name);
    b.set_attribute("style", if c.selected { theme::THEME_GALLERY_CARD_SELECTED } else { theme::THEME_GALLERY_CARD }).ok();
    b.set_attribute("data-theme", &c.name).ok();
    b.set_attribute("aria-pressed", if c.selected { "true" } else { "false" }).ok();
    util::clear_children(&b);
    let name = util::create_element("span");
    util::set_text(&name, &c.label);
    util::append(&b, &name);
    let row = util::create_element("span");
    row.set_attribute("style", theme::THEME_SWATCH_ROW).ok();
    for colour in &c.swatches {
        let sw = util::create_element("span");
        sw.set_attribute("style", theme::THEME_SWATCH).ok();
        // The colour is the theme's data, not a style of ours.
        if let Some(h) = sw.dyn_ref::<web_sys::HtmlElement>() {
            h.style().set_property("background", colour).ok();
        }
        util::append(&row, &sw);
    }
    util::append(&b, &row);
    b
}

/// The two samples: a window of the app in `desktop_vars`, and the page `site_document` in its frame.
fn samples(desktop_vars: &str, site_document: &str, site_note: &str, ctx: &DomCtx) -> Element {
    let grid = util::create_element("div");
    grid.set_attribute("style", theme::THEME_SAMPLES).ok();

    let left = util::create_element("div");
    let cap = util::create_element("p");
    cap.set_attribute("style", theme::THEME_SAMPLE_CAPTION).ok();
    util::set_text(&cap, &crate::i18n::t("theme.as_app", &[]));
    util::append(&left, &cap);
    util::append(&left, &desktop_sample(desktop_vars, ctx));
    util::append(&grid, &left);

    let right = util::create_element("div");
    let cap = util::create_element("p");
    cap.set_attribute("style", theme::THEME_SAMPLE_CAPTION).ok();
    util::set_text(&cap, &crate::i18n::t("theme.as_site", &[]));
    util::append(&right, &cap);
    util::append(&right, &site_frame(site_document));
    util::append(&right, &components::hint_line(site_note));
    util::append(&grid, &right);
    grid
}

/// A window of the app, drawn from the real atoms, with the theme's tokens set on its container only.
fn desktop_sample(vars: &str, ctx: &DomCtx) -> Element {
    let desk = util::create_element("div");
    desk.set_attribute("data-sample", "desktop").ok();
    if let Some(h) = desk.dyn_ref::<web_sys::HtmlElement>() {
        // The theme's tokens are data; the sample's own look is a theme constant.
        h.style().set_css_text(&format!("{};{vars}", theme::THEME_SAMPLE_DESK));
    }
    let win = util::create_element("div");
    win.set_attribute("style", theme::THEME_SAMPLE_WINDOW).ok();
    let head = util::create_element("div");
    head.set_attribute("style", theme::THEME_SAMPLE_HEADER).ok();
    util::set_text(&head, &crate::i18n::t("theme.sample.title", &[]));
    util::append(&win, &head);
    let body = util::create_element("div");
    body.set_attribute("style", theme::THEME_SAMPLE_BODY).ok();
    let text = util::create_element("div");
    util::set_text(&text, &crate::i18n::t("theme.sample.text", &[]));
    util::append(&body, &text);
    let muted = util::create_element("div");
    muted.set_attribute("style", theme::THEME_SAMPLE_MUTED).ok();
    util::set_text(&muted, &crate::i18n::t("theme.sample.muted", &[]));
    util::append(&body, &muted);
    let link = util::create_element("span");
    link.set_attribute("style", theme::THEME_SAMPLE_LINK).ok();
    util::set_text(&link, &crate::i18n::t("theme.sample.link", &[]));
    util::append(&body, &link);
    util::append(&body, &components::text_input(ctx, "theme-sample-input", "", &crate::i18n::t("theme.sample.input", &[])));
    let row = util::create_element("div");
    row.set_attribute("style", theme::ROW_INLINE).ok();
    util::append(&row, &components::button_el(&crate::i18n::t("btn.save", &[]), ButtonKind::Primary));
    util::append(&row, &components::button_el(&crate::i18n::t("btn.cancel", &[]), ButtonKind::Secondary));
    util::append(&row, &components::button_el(&crate::i18n::t("btn.delete", &[]), ButtonKind::Destructive));
    util::append(&body, &row);
    let states = util::create_element("div");
    states.set_attribute("style", theme::ROW_INLINE).ok();
    for (style, key) in [
        (theme::THEME_SAMPLE_OK, "theme.sample.ok"),
        (theme::THEME_SAMPLE_WARN, "theme.sample.warn"),
        (theme::THEME_SAMPLE_ERR, "theme.sample.err"),
    ] {
        let w = util::create_element("span");
        w.set_attribute("style", style).ok();
        util::set_text(&w, &crate::i18n::t(key, &[]));
        util::append(&states, &w);
    }
    util::append(&body, &states);
    util::append(&win, &body);
    util::append(&desk, &win);
    desk
}

/// The sample page, its own document in a frame that runs nothing (`sandbox=""`; the document's own policy
/// fetches nothing either).
fn site_frame(document: &str) -> Element {
    let frame = util::create_element("iframe");
    frame.set_attribute("sandbox", "").ok();
    frame.set_attribute("data-sample", "site").ok();
    frame.set_attribute("title", &crate::i18n::t("theme.as_site", &[])).ok();
    frame.set_attribute("style", theme::THEME_SAMPLE_FRAME).ok();
    frame.set_attribute("srcdoc", document).ok();
    frame
}

/// ⭐ **Site themes**: the kept ones, a way to start one, and the one loaded — its values, its page, its export.
fn render_site_pane(parent: &Element, output: &ThemeEditorOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("theme.tab.site", &[]));
    util::append(&card, &components::hint_line(&crate::i18n::t("theme.site.hint", &[])));
    let site = &output.site;
    if !site.kept.is_empty() {
        let options: Vec<(&str, &str)> = site.kept.iter().map(|t| (t.name.as_str(), t.label.as_str())).collect();
        let selected = site.kept.iter().find(|t| t.selected).map(|t| t.name.as_str()).unwrap_or("");
        let load = components::select(ctx, &options, selected, "load_site");
        load.set_attribute("data-field", "site-theme-load").ok();
        util::append(&card, &components::field(&crate::i18n::t("theme.yours_site", &[]), "", &load));
    }
    // Start one from any theme: a papers style keeps its decoration.
    // Your own site themes first (operator 12-20: one you made could not be the start of another).
    let base_options: Vec<(&str, &str)> = site.bases.iter().map(|t| (t.name.as_str(), t.label.as_str())).collect();
    let base_selected = site.bases.iter().find(|t| t.selected).map(|t| t.name.as_str()).unwrap_or("");
    let base = components::tracked_select(ctx, &format!("site-new-base-{}", output.revision), &base_options, base_selected);
    util::append(&card, &components::field(&crate::i18n::t("theme.new_from", &[]), "", &base));
    let name_field = format!("site-new-name-{}", output.revision);
    let name = components::text_input(ctx, &name_field, "", &crate::i18n::t("theme.name_placeholder", &[]));
    util::append(&card, &components::field(&crate::i18n::t("label.name", &[]), "", &name));
    let create = components::button_el(&crate::i18n::t("btn.create", &[]), ButtonKind::Primary);
    create.set_attribute("data-field", "site-theme-create").ok();
    {
        let (actions, rp, window_id, card_ref) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, card.clone());
        ctx.listen(&create, "click", move |_| {
            let card_ref = crate::shell::dom::morph::live(&card_ref);
            let base = card_ref
                .query_selector("[data-field^='site-new-base-']")
                .ok()
                .flatten()
                .and_then(|el| el.dyn_into::<web_sys::HtmlSelectElement>().ok())
                .map(|s| s.value())
                .unwrap_or_default();
            let name = input_value(&card_ref, &name_field).unwrap_or_default();
            actions.push(crate::shell::action::Action::WindowEvent { window_id, event: "create_site".into(), value: format!("{base}{SEP}{name}") });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &create);
    util::append(&card, &row);
    util::append(parent, &card);

    match &site.editing {
        Some(editing) => render_site_editor(parent, editing, output.revision, ctx),
        None => util::append(parent, &components::empty(&crate::i18n::t("theme.site.none", &[]))),
    }
}

/// The site theme loaded: its title and values (a colour with its swatch), its sheet, the sample page redrawn from
/// the draft as you type, *Save* / *Delete* — and the whole record as CBOR diagnostic notation, editable, with
/// *Save the text*.
fn render_site_editor(parent: &Element, editing: &SiteEditing, rev: u64, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("theme.edit_title", &[("label", &editing.title)]));
    card.set_attribute("data-site-theme", &editing.name).ok();
    let from = crate::i18n::t("theme.site.based_on", &[("theme", &editing.based_on_label)]);
    let note = if editing.has_sheet { "theme.site.with_sheet" } else { "theme.site.values_only" };
    util::append(&card, &components::hint_line(&format!("{from} {}", crate::i18n::t(note, &[])))); // i18n-ignore — joins two translated sentences
    util::append(&card, &components::hint_line(&crate::i18n::t("theme.kept_at", &[("path", &editing.kept_at)])));

    let frame = site_frame(&editing.document);
    let title_field = format!("site-title-{rev}");
    let title = components::text_input(ctx, &title_field, &editing.title, "");
    util::append(&card, &components::field(&crate::i18n::t("label.label", &[]), "", &title));
    let sheet_field = format!("site-sheet-{rev}");

    // The sample page from the draft — every value input and the sheet, over the theme as kept, as Save would keep it.
    let redraw = {
        let (card_ref, frame_ref, spec, sheet_field) = (card.clone(), frame.clone(), editing.spec.clone(), sheet_field.clone());
        move || {
            let (card_ref, frame_ref) = (crate::shell::dom::morph::live(&card_ref), crate::shell::dom::morph::live(&frame_ref));
            let draft = crate::shell::user_site_themes::SiteThemeSpec {
                values: site_values(&card_ref),
                sheet: textarea_value(&card_ref, &sheet_field).or(spec.sheet.clone()),
                ..spec.clone()
            };
            let (theme, sheet) = crate::shell::user_site_themes::to_theme(&draft);
            let doc = crate::shell::views::theme_editor::preview::site_document(&theme, sheet.as_deref());
            frame_ref.set_attribute("srcdoc", &doc).ok();
        }
    };
    let redraw = std::rc::Rc::new(redraw);

    let (table, tbody) = components::table(&[&crate::i18n::t("label.name", &[]), &crate::i18n::t("theme.col_value", &[])]);
    for (name, value) in &editing.values {
        let cell = util::create_element("div");
        cell.set_attribute("style", theme::TREE_ROW).ok();
        let field_id = format!("site-{rev}-{name}");
        let text = components::text_input(ctx, &field_id, value, "");
        text.set_attribute("data-site-value", name).ok();
        {
            let redraw = redraw.clone();
            ctx.listen(&text, "input", move |_| redraw());
        }
        if let Some(hex) = hex6(value) {
            let shown = ctx.drafts.borrow().get(&field_id).and_then(|d| hex6(d)).unwrap_or(hex);
            let swatch = components::color_swatch_el(&shown);
            let (text_ref, drafts, field_for_draft, redraw) = (text.clone(), ctx.drafts.clone(), field_id.clone(), redraw.clone());
            ctx.listen(&swatch, "input", move |ev| {
                let text_ref = crate::shell::dom::morph::live(&text_ref);
                let Some(picked) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()).map(|i| i.value()) else {
                    return;
                };
                if let Some(input) = text_ref.dyn_ref::<web_sys::HtmlInputElement>() {
                    input.set_value(&picked);
                }
                drafts.borrow_mut().insert(field_for_draft.clone(), picked);
                redraw();
            });
            util::append(&cell, &swatch);
        }
        util::append(&cell, &text);
        util::append(&tbody, &components::tr(vec![components::td_text(name), components::td(&cell)]));
    }

    let samples_box = util::create_element("div");
    samples_box.set_attribute("style", theme::THEME_SAMPLES).ok();
    let left = util::create_element("div");
    util::append(&left, &table);
    // The sheet: the style's own text (its `@import` of the shared base sheet as written), or theirs.
    util::append(&left, &components::subheading(&crate::i18n::t("theme.site.sheet", &[])));
    util::append(&left, &components::hint_line(&crate::i18n::t("theme.site.sheet_hint", &[])));
    let sheet = util::tracked_textarea(&left, ctx, &sheet_field, &editing.sheet, theme::THEME_TEXT);
    sheet.set_attribute("spellcheck", "false").ok();
    {
        let redraw = redraw.clone();
        ctx.listen(&sheet, "input", move |_| redraw());
    }
    util::append(&samples_box, &left);
    let right = util::create_element("div");
    right.set_attribute("style", theme::THEME_SAMPLE_STICKY).ok();
    util::append(&right, &frame);
    util::append(&samples_box, &right);
    util::append(&card, &samples_box);

    let buttons = util::create_element("div");
    buttons.set_attribute("style", theme::BTN_ROW).ok();
    let save = components::button_el(&crate::i18n::t("btn.save", &[]), ButtonKind::Primary);
    save.set_attribute("data-field", "site-theme-save").ok();
    {
        let (actions, rp, window_id, card_ref) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, card.clone());
        let sheet_field = sheet_field.clone();
        let kept_sheet = editing.sheet.clone();
        ctx.listen(&save, "click", move |_| {
            let card_ref = crate::shell::dom::morph::live(&card_ref);
            let mut parts = vec![
                input_value(&card_ref, &title_field).unwrap_or_default(),
                textarea_value(&card_ref, &sheet_field).unwrap_or_else(|| kept_sheet.clone()),
            ];
            for (k, v) in site_values(&card_ref) {
                parts.push(format!("{k}={v}"));
            }
            actions.push(crate::shell::action::Action::WindowEvent { window_id, event: "save_site".into(), value: parts.join(SEP) });
            rp();
        });
    }
    util::append(&buttons, &save);
    let delete = components::button(ctx, &crate::i18n::t("btn.delete", &[]), ButtonKind::Destructive, "delete_site");
    delete.set_attribute("data-field", "site-theme-delete").ok();
    util::append(&buttons, &delete);
    util::append(&card, &buttons);

    // ⭐ The whole record, as the CBOR it is kept in, in diagnostic notation (operator 12-20: not JSON).
    util::append(&card, &components::subheading(&crate::i18n::t("theme.site.text", &[])));
    util::append(&card, &components::hint_line(&crate::i18n::t("theme.site.text_hint", &[])));
    let text_field = format!("site-text-{rev}");
    let text = util::tracked_textarea(&card, ctx, &text_field, &editing.text, theme::THEME_TEXT);
    text.set_attribute("spellcheck", "false").ok();
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    let save_text = components::button_el(&crate::i18n::t("theme.site.save_text", &[]), ButtonKind::Secondary);
    save_text.set_attribute("data-field", "site-theme-save-text").ok();
    {
        let (actions, rp, window_id, card_ref) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, card.clone());
        ctx.listen(&save_text, "click", move |_| {
            let card_ref = crate::shell::dom::morph::live(&card_ref);
            let value = textarea_value(&card_ref, &text_field).unwrap_or_default();
            actions.push(crate::shell::action::Action::WindowEvent { window_id, event: "save_site_text".into(), value });
            rp();
        });
    }
    util::append(&row, &save_text);
    util::append(&card, &row);
    util::append(parent, &card);
}

/// The live text of the textarea with `data-field == field` under `root`.
fn textarea_value(root: &Element, field: &str) -> Option<String> {
    root.query_selector(&format!("[data-field='{field}']"))
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
        .map(|t| t.value())
}

/// `(value name, live value)` from every `data-site-value` input under `root`, in order.
fn site_values(root: &Element) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok(list) = root.query_selector_all("[data-site-value]") else { return out };
    for i in 0..list.length() {
        let Some(el) = list.get(i).and_then(|n| n.dyn_into::<web_sys::HtmlInputElement>().ok()) else { continue };
        if let Some(name) = el.get_attribute("data-site-value") {
            out.push((name, el.value()));
        }
    }
    out
}
