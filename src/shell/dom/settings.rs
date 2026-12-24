//! Settings window DOM renderer — pure consumer of
//! [`SettingsOutput`](crate::shell::views::settings::output::SettingsOutput).
//!
//! Every group is a bounded card (S2) and every control is a shared atom
//! (S8): `components::select` (wrapped in `field`), `components::checkbox`,
//! `components::radio`. The `name` / `data-kind` attributes are stable DOM
//! hooks the e2e drives — keep them when touching a control.

use crate::shell::dom::components;
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::settings::output::SettingsOutput;

use web_sys::Element;

pub fn render(container: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    util::clear_children(container);

    let wrapper = util::create_element("div");
    wrapper.set_attribute("style", theme::SECTION).ok();

    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::HEADING).ok();
    util::set_text(&h2, &crate::i18n::t("window.settings", &[]));
    util::append(&wrapper, &h2);

    render_appearance(&wrapper, output, ctx);
    render_notifications(&wrapper, output, ctx);
    render_windows(&wrapper, output, ctx);
    render_site_surface(&wrapper, output, ctx);
    render_rendering(&wrapper, output, ctx);
    render_network(&wrapper, output, ctx);
    render_storage(&wrapper, output, ctx);

    let info = util::create_element("p");
    info.set_attribute("style", "color:var(--text-faint, #666);margin-top:12px;font-size:11px").ok();
    util::set_text(&info, &crate::i18n::t("label.state_path", &[("path", &output.state_path)]));
    util::append(&wrapper, &info);

    util::append(container, &wrapper);
}

fn render_appearance(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    // i18n P1 demonstrators: these labels resolve through `t()` (the string
    // seam). Switch the Language dropdown to the `en-XA` pseudo-locale and they
    // visibly bracket/accent — the end-to-end proof of catalog + pseudolocale +
    // the force-rebuild path. The rest of the app is NOT migrated yet (P4).
    let card = components::card(&crate::i18n::t("settings.appearance", &[]));

    // Theme dropdown (registry-driven — one <option> per registered theme).
    let theme_options: Vec<(&str, &str)> =
        output.themes.iter().map(|o| (o.value, o.label)).collect();
    let theme_selected = output
        .themes
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value)
        .unwrap_or("");
    let theme_select = components::select(ctx, &theme_options, theme_selected, "set_theme");
    theme_select
        .set_attribute("name", &format!("theme-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(&crate::i18n::t("settings.theme", &[]), "", &theme_select),
    );

    // Language dropdown (registry-driven — one <option> per locale in the
    // roster). Drives `lang`/`dir`; the pseudo-locale (RTL) surfaces layout
    // bugs before real translations exist.
    let lang_options: Vec<(&str, &str)> =
        output.languages.iter().map(|o| (o.value, o.label)).collect();
    let lang_selected = output
        .languages
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value)
        .unwrap_or("");
    let lang_select = components::select(ctx, &lang_options, lang_selected, "set_language");
    lang_select
        .set_attribute("name", &format!("language-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("settings.language", &[]),
            &crate::i18n::t("settings.language.hint", &[]),
            &lang_select,
        ),
    );

    // Site appearance dropdown — how the Content Site overlay is colored,
    // independent of the chrome theme above (default: the site's own theme).
    let site_options: Vec<(&str, &str)> = output
        .site_appearance
        .iter()
        .map(|o| (o.value.as_str(), o.label.as_str()))
        .collect();
    let site_selected = output
        .site_appearance
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value.as_str())
        .unwrap_or("");
    let site_select =
        components::select(ctx, &site_options, site_selected, "set_site_appearance");
    site_select
        .set_attribute("name", &format!("site-appearance-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("settings.site_appearance", &[]),
            &crate::i18n::t("settings.site_appearance.hint", &[]),
            &site_select,
        ),
    );

    // The top bar (operator 12-18): its warning bars and the command palette, each a setting with today's
    // behaviour as the default, and each with a line saying what off leaves.
    for (field, on, event, label, hint) in [
        ("top_banners", output.top_banners, "toggle_top_banners", "settings.top_banners", "settings.top_banners.hint"),
        (
            "command_palette",
            output.command_palette,
            "toggle_command_palette",
            "settings.command_palette",
            "settings.command_palette.hint",
        ),
    ] {
        util::append(&card, &components::checkbox(ctx, field, on, event, &format!(" {}", crate::i18n::t(label, &[]))));
        util::append(&card, &components::hint_line(&crate::i18n::t(hint, &[])));
    }

    util::append(parent, &card);
}

/// "Notifications" — the bell's three modes (toolset model §6b item 1), as radio rows each carrying what it does.
/// The drop-down under the bell has the same three as a switch, over the same field.
fn render_notifications(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("settings.notifications", &[]));
    let label = util::create_element("span");
    label.set_attribute("style", theme::LABEL).ok();
    util::set_text(&label, &crate::i18n::t("settings.notice_bell", &[]));
    util::append(&card, &label);
    let group = format!("notice-bell-{}", output.window_id);
    for mode in crate::base::notice_record::BellMode::ALL {
        let (row, radio) = components::radio(
            ctx,
            &group,
            mode.key(),
            mode == output.notice_bell,
            "set_notice_bell",
            &format!(" {}", crate::i18n::t(mode.label_key(), &[])),
        );
        radio.set_attribute("data-kind", mode.key()).ok();
        util::append(&card, &row);
        util::append(&card, &components::choice_hint(&crate::i18n::t(&format!("{}.hint", mode.label_key()), &[])));
    }
    // ⭐ Pop-ups (12-19 (f)): one switch, off by default; the drop-down under the bell has the same one.
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "notice_popups",
            output.notice_popups,
            "toggle_notice_popups",
            &format!(" {}", crate::i18n::t("settings.notice_popups", &[])),
        ),
    );
    util::append(&card, &components::hint_line(&crate::i18n::t("notice.popups.hint", &[])));
    render_notice_kinds(&card, output, ctx);
    util::append(parent, &card);
}

/// ⭐ **What notifies you** (toolset model §6 item 5) — one row per kind: its name, what it is, and *Show and count
/// on the bell* · *Show without counting* · *Off*. Each radio's value is `{kind}:{choice}`; the window turns it into the SDK's `set_delivery`.
fn render_notice_kinds(card: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let label = util::create_element("span");
    label.set_attribute("style", theme::LABEL).ok();
    util::set_text(&label, &crate::i18n::t("settings.notice_kinds", &[]));
    util::append(card, &label);
    util::append(card, &components::choice_hint(&crate::i18n::t("settings.notice_kinds.hint", &[])));
    for row in &output.notice_kinds {
        let kind_row = util::create_element("div");
        kind_row.set_attribute("data-notice-kind", row.kind).ok();
        let name = util::create_element("strong");
        util::set_text(&name, &crate::i18n::t(row.label_key, &[]));
        util::append(&kind_row, &name);
        util::append(&kind_row, &components::choice_hint(&crate::i18n::t(row.hint_key, &[])));
        let choices = util::create_element("div");
        choices.set_attribute("style", theme::ROW_INLINE).ok();
        let group = format!("notice-kind-{}-{}", row.kind, output.window_id);
        for d in crate::base::notice_record::Delivery::ALL {
            let value = format!("{}:{}", row.kind, d.key());
            let (choice, radio) = components::radio(
                ctx,
                &group,
                &value,
                d == row.chosen,
                "set_notice_delivery",
                &format!(" {}", crate::i18n::t(crate::shell::app::notices::delivery_label_key(d), &[])),
            );
            radio.set_attribute("data-delivery", d.key()).ok();
            util::append(&choices, &choice);
        }
        util::append(&kind_row, &choices);
        util::append(card, &kind_row);
    }
}

/// "Windows" — window-manager behavior toggles.
fn render_windows(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("settings.windows", &[]));

    // Window arrangement (`crate::shell::windowing::windowing_mode`).
    //
    // ⭐⭐ **RADIO ROWS, each carrying its own one-line description** — and this
    // replaced a `<select>` plus a constant *"How slots work"* disclosure that
    // sat under it in every mode. The operator's correction, and it is right
    // twice: *"how slots work is irrelevant if I'm using a scrolling column, so
    // why would we have it there? We really just want it for all the different
    // window types… make it more like each option just has a little description
    // of what it is, not some constant thing."*
    //
    // ⇒ Two consequences, and the second is why the control changed shape:
    //   1. **help that is true of one option lives ON that option** — so the
    //      answer to *"when does a new window fill a slot and when does it
    //      divide one"* is the tiled row's description, read by exactly the
    //      person deciding whether to switch;
    //   2. **a `<select>` has nowhere to put a description.** An `<option>`
    //      renders one line of plain text, so the descriptions could only have
    //      gone back under the control as a block — the thing being removed.
    //
    // The `name` is per-window (like every other radio group here) so two open
    // Settings windows do not share checked state; `data-kind` is the stable
    // hook the probe drives, matching the boot-surface radios below.
    let label = util::create_element("span");
    label.set_attribute("style", theme::LABEL).ok();
    util::set_text(&label, &crate::i18n::t("settings.windowing_mode", &[]));
    util::append(&card, &label);
    let group = format!("windowing-mode-{}", output.window_id);
    for o in &output.windowing_modes {
        let (row, radio) = components::radio(
            ctx,
            &group,
            o.value,
            o.selected,
            "set_windowing_mode",
            &format!(" {}", o.label),
        );
        radio.set_attribute("data-kind", o.value).ok();
        util::append(&card, &row);
        if !o.description.is_empty() {
            util::append(&card, &components::choice_hint(&o.description));
        }
    }
    // ⚠ When the viewport is too narrow the stored mode is NOT in force. Say
    // which one is, or the control shows a selected value that does not match
    // the screen and reads as broken.
    let hint = match output.windowing_mode_overridden {
        Some(live) => crate::i18n::t(
            "settings.windowing_mode.narrow_override",
            &[(
                "mode",
                &crate::i18n::t(
                    crate::shell::windowing::windowing_mode::WindowingMode::from_key(live).label_key(),
                    &[],
                ),
            )],
        ),
        None => crate::i18n::t("settings.windowing_mode.hint", &[]),
    };
    {
        let h = components::hint_line(&hint);
        util::set_attr(&h, "data-field", "windowing-mode-hint");
        util::append(&card, &h);
    }

    // The tiled mode's named arrangement (`crate::shell::windowing::tiling`). Directly under the
    // mode it belongs to, and present whatever the mode is — its hint says
    // whether it is in force, because a control that disappears when you change
    // the row above it reads as a glitch.
    let preset_options: Vec<(&str, &str)> = output
        .tile_presets
        .iter()
        .map(|o| (o.value, o.label.as_str()))
        .collect();
    let preset_selected = output
        .tile_presets
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value)
        .unwrap_or("");
    let preset_select =
        components::select(ctx, &preset_options, preset_selected, "set_tile_preset");
    preset_select
        .set_attribute("name", &format!("tile-preset-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("settings.tile_preset", &[]),
            &crate::i18n::t(
                if output.tile_presets_in_force {
                    "settings.tile_preset.hint"
                } else {
                    "settings.tile_preset.hint_dormant"
                },
                &[],
            ),
            &preset_select,
        ),
    );

    // ⭐ Where a new window appears (`crate::shell::windowing::window_order`). Under the two
    // controls that decide what the surface looks like, because it is the third
    // question about the same surface — and it is one control rather than one
    // per layout for the reason it exists at all: the column, the row, the
    // taskbar, the Open Windows list, the tiles and the automatic fill used to
    // answer it two different ways with nothing on screen saying which
    // (`REFERENCE-WINDOW-PLACEMENT.md` G2).
    //
    // A `<select>` and not radio rows: two options whose labels already name
    // every surface they move, so there is no description to hang on a row.
    let at_options: Vec<(&str, &str)> = output
        .new_window_ats
        .iter()
        .map(|o| (o.value, o.label.as_str()))
        .collect();
    let at_selected = output
        .new_window_ats
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value)
        .unwrap_or("");
    let at_select = components::select(ctx, &at_options, at_selected, "set_new_window_at");
    at_select
        .set_attribute("name", &format!("new-window-at-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("settings.new_window_at", &[]),
            &crate::i18n::t("settings.new_window_at.hint", &[]),
            &at_select,
        ),
    );

    util::append(
        &card,
        &components::checkbox(
            ctx,
            "singleton_windows",
            output.singleton_windows,
            "toggle_singleton_windows",
            &format!(" {}", crate::i18n::t("settings.singleton_windows", &[])),
        ),
    );

    // Restore-on-reload. **Carries a hint and the hint is not decoration:**
    // this is the one control on this card that changes nothing on screen when
    // you flip it, because it is read only on the boot path. Without the line,
    // a toggle that appears to do nothing reads as a toggle that did not save.
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "restore_windows",
            output.restore_windows,
            "toggle_restore_windows",
            &format!(" {}", crate::i18n::t("settings.restore_windows", &[])),
        ),
    );
    util::append(
        &card,
        &components::hint_line(&crate::i18n::t("settings.restore_windows.hint", &[])),
    );

    // Reset window layout (B-44). Here and not only on the taskbar because it
    // must be reachable from EVERY mode — the desks are kept while you are in
    // the scrolling column too, and that is exactly when you cannot see them.
    // Now that a layout survives a reload, a reload is no longer the reset.
    let reset = components::button_action(
        ctx,
        &crate::i18n::t("settings.reset_window_layout", &[]),
        components::ButtonKind::Secondary,
        crate::shell::action::Action::ResetWindowLayout,
    );
    util::set_attr(&reset, "data-field", "reset_window_layout");
    util::append(&card, &reset);
    util::append(
        &card,
        &components::hint_line(&crate::i18n::t("settings.reset_window_layout.hint", &[])),
    );
    util::append(parent, &card);
}

/// "Site & Surface" — the UI onto the session config spine (§5). The **startup
/// surface** directly: a (peer, kind, target) triple. One declarative row —
/// pick the peer, the kind (Chrome / Site / Window), and the target; it's
/// stored and boot honors it. (This replaced the old opaque profile-preset
/// selector — the surface IS the setting.) No entity-editing (reframe §7.4).
fn render_site_surface(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let s = &output.session;
    let card = components::card(&crate::i18n::t("settings.site_surface", &[]));

    // -- Startup surface: kind radios --
    let kind_label = util::create_element("span");
    kind_label.set_attribute("style", theme::LABEL).ok();
    util::set_text(&kind_label, &crate::i18n::t("settings.boot_into", &[]));
    util::append(&card, &kind_label);
    let kind_row = util::create_element("div");
    kind_row.set_attribute("style", "display:flex;gap:12px;margin:2px 0 8px").ok();
    for (value, key) in [
        ("chrome", "settings.boot_chrome"),
        ("site", "settings.boot_site"),
        ("window", "settings.boot_window"),
    ] {
        let (row, radio) = components::radio(
            ctx,
            &format!("boot_kind-{}", output.window_id),
            value,
            s.boot_kind == value,
            "set_boot_kind",
            &format!(" {}", crate::i18n::t(key, &[])),
        );
        // Stable hook so e2e can target a specific kind regardless of window id.
        radio.set_attribute("data-kind", value).ok();
        util::append(&kind_row, &row);
    }
    util::append(&card, &kind_row);

    // Clarify this is a STARTUP setting — it changes where the next launch
    // lands, not the current view (so enabling "Site" here doesn't abruptly
    // jump you into the overlay mid-edit). Use the status-bar toggle to enter
    // Site Mode now.
    let kind_hint = util::create_element("div");
    kind_hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&kind_hint, &crate::i18n::t("settings.boot_hint", &[]));
    util::append(&card, &kind_hint);

    // -- Peer dropdown (the target peer; disabled for Chrome) --
    let peer_options: Vec<(&str, &str)> =
        s.peers.iter().map(|p| (p.id.as_str(), p.label.as_str())).collect();
    let peer_selected = s
        .peers
        .iter()
        .find(|p| p.selected)
        .map(|p| p.id.as_str())
        .unwrap_or("");
    let peer_select = components::select(ctx, &peer_options, peer_selected, "set_boot_peer");
    peer_select.set_attribute("name", "boot_peer").ok();
    if s.target_disabled {
        peer_select.set_attribute("disabled", "").ok();
    }
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.peer", &[]), "", &peer_select),
    );

    // -- Target dropdown (site id or window type; disabled for Chrome) --
    let target_options: Vec<(&str, &str)> = s
        .targets
        .iter()
        .map(|t| (t.value.as_str(), t.label.as_str()))
        .collect();
    let target_selected = s
        .targets
        .iter()
        .find(|t| t.selected)
        .map(|t| t.value.as_str())
        .unwrap_or("");
    let target_select =
        components::select(ctx, &target_options, target_selected, "set_boot_target");
    target_select.set_attribute("name", "boot_target").ok();
    if s.target_disabled {
        target_select.set_attribute("disabled", "").ok();
    }
    if s.targets.is_empty() && !s.target_disabled {
        // Empty target list → nothing to arm (e.g. no sites on the peer).
        let opt = util::create_element("option");
        opt.set_attribute("disabled", "").ok();
        util::set_text(&opt, &crate::i18n::t("settings.no_targets", &[]));
        util::append(&target_select, &opt);
    }
    util::append(
        &card,
        &components::field(&crate::i18n::t("label.target", &[]), "", &target_select),
    );

    // Show the chrome ↔ site toggle in the status bar.
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "show_toggle",
            s.show_toggle,
            "toggle_show_toggle",
            &format!(" {}", crate::i18n::t("settings.show_toggle", &[])),
        ),
    );

    // Fast-paint checkbox intentionally NOT rendered: the feature is a held
    // seam — gated off (`boot_fast_paint::DISABLED_FOR_CONSOLIDATION`) pending
    // sole ownership of #site-layer by the live overlay, so the toggle would
    // have no observable effect today (D13: don't show a lever that does
    // nothing). The wiring (config field, model toggle, boot reader) is
    // preserved so it can be re-surfaced when the seam reopens; until then
    // nothing reads `s.fast_paint`, which carries an item-level allow saying so.

    // Lockdown is surfaced read-only so it's visible — it's set by the
    // per-domain deployment config (`site_mode.locked`), not a control here. A
    // user-facing locked toggle waits on the locked-surface SAFETY work (a
    // deliberate, confirmed action with documented recovery), so a tester can't
    // strand themselves with a quiet checkbox.
    if s.locked {
        let note = util::create_element("p");
        note.set_attribute("style", theme::HINT).ok();
        util::set_text(&note, &crate::i18n::t("settings.lockdown_active", &[]));
        util::append(&card, &note);
    }

    util::append(parent, &card);
}

fn render_rendering(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("settings.rendering", &[]));
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "show_inspector",
            output.show_inspector,
            "toggle_inspector",
            &format!(" {}", crate::i18n::t("settings.show_inspector", &[])),
        ),
    );
    // The status bar's gauges. In "Rendering" rather than "Appearance" because
    // off is not a cosmetic choice: it stops the sampling, which is the whole
    // reason this switch is honest (`SettingsState::status_gauges`).
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "status_gauges",
            output.status_gauges,
            "toggle_status_gauges",
            &format!(" {}", crate::i18n::t("settings.status_gauges", &[])),
        ),
    );
    let hint = util::create_element("p");
    hint.set_attribute("style", theme::HINT).ok();
    util::set_text(&hint, &crate::i18n::t("settings.status_gauges.hint", &[]));
    util::append(&card, &hint);
    util::append(parent, &card);
}

/// "Storage" — the device's bound on memory waiting for the disk. Off by
/// default; the hint says what it does and that it applies after a reload,
/// and the line under it says what is in force now (`persistence::unsaved_limit`).
fn render_storage(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("settings.storage", &[]));
    let options: Vec<(&str, &str)> = output
        .unsaved_limit
        .iter()
        .map(|o| (o.value.as_str(), o.label.as_str()))
        .collect();
    let selected = output
        .unsaved_limit
        .iter()
        .find(|o| o.selected)
        .map(|o| o.value.as_str())
        .unwrap_or("0");
    let select = components::select(ctx, &options, selected, "set_unsaved_limit");
    select
        .set_attribute("name", &format!("unsaved-limit-{}", output.window_id))
        .ok();
    util::append(
        &card,
        &components::field(
            &crate::i18n::t("settings.unsaved_limit", &[]),
            &crate::i18n::t("settings.unsaved_limit.hint", &[]),
            &select,
        ),
    );
    util::append(
        &card,
        &components::hint_line(&crate::i18n::t(
            "settings.unsaved_limit.counts",
            &[(
                "ceiling",
                &crate::adapters::storage::persistence::unsaved_limit::size_label(
                    crate::shell::monitor::alloc::MAX_MEMORY_BYTES as u64 >> 20,
                ),
            )],
        )),
    );
    if let Some(now) = &output.unsaved_limit_in_force {
        util::append(
            &card,
            &components::hint_line(&crate::i18n::t(
                "settings.unsaved_limit.in_force",
                &[("limit", now)],
            )),
        );
    }
    util::append(parent, &card);
}

fn render_network(parent: &Element, output: &SettingsOutput, ctx: &DomCtx) {
    let card = components::card(&crate::i18n::t("settings.network", &[]));
    util::append(
        &card,
        &components::checkbox(
            ctx,
            "auto_connect",
            output.auto_connect,
            "toggle_autoconnect",
            &format!(" {}", crate::i18n::t("settings.auto_connect", &[])),
        ),
    );
    util::append(parent, &card);
}
