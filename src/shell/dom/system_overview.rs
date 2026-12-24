//! System Overview DOM renderer — pure consumer of
//! [`SystemOverviewOutput`](crate::shell::views::system_overview::output::SystemOverviewOutput).

use crate::shell::dom::components::{self, ConnState};
use crate::shell::dom::theme;
use crate::shell::dom::util::{self, DomCtx};
use crate::shell::views::system_overview::output::{
    AppServerView, BackendStatusView, NativePeerSwitch, PairScope, SystemOverviewOutput,
};

use web_sys::Element;

/// Render the **Native peer** window (type key *System Overview*): one peer, one question — *is it
/// running, and what does it offer other devices?* (`DESIGN-2026-12-13-k` §3.1).
///
/// ⛔ **Nothing about another peer goes here.** Who is connected and who is asking is Connections';
/// who holds what is Sharing's; the system peers' identities are the Peers window's. This window
/// opened on two cards of those (*System peer*, *System backend*, a posture line) above the only thing
/// a person came for, and the operator called the result a mess (12-13).
pub fn render(
    container: &Element,
    output: &SystemOverviewOutput,
    health: &crate::shell::views::system_overview::output::HealthView,
    ctx: &DomCtx,
) {
    util::clear_children(container);

    let wrapper = util::create_element_with_class("div", "system-backend");
    wrapper.set_attribute("style", theme::SECTION).ok();

    let h2 = util::create_element("h2");
    h2.set_attribute("style", theme::TITLE_INLINE).ok();
    util::set_text(&h2, &crate::i18n::t("window.system_overview", &[]));
    util::append(&wrapper, &h2);

    // --- My Peers (`B-422`): the map you click, then the picked peer's panel, then *Seen before* ---
    render_map(&wrapper, output, health, ctx);
    render_panel_head(&wrapper, output);

    // --- This page's own peer: its panel is Problems (the health checks) ---
    //
    // **Above the `!output.tauri` early return, and that placement is the whole
    // point.** This function returns there in a plain browser, so a section
    // added below it would exist only in the desktop app — and both incidents
    // this answers happened in a browser, one of them on a phone. Quiet when
    // there is nothing wrong: one line. It is *You*'s panel, shown when *You* is
    // clicked (or when a plain browser has nothing else to show); a check that
    // found something is the badge on *You*, never a card that opens by itself
    // (operator 12-21 (c)).
    if output.here.selected {
        // The desktop window's own peer is reached by nobody (B is), so naming it would name nothing seen.
        if !output.here.desktop {
            render_self_name(&wrapper, &output.here, ctx);
        }
        render_health(&wrapper, health, ctx);
        finish(container, &wrapper, output, ctx);
        return;
    }

    // What can be done to the picked peer, under its head (`DESIGN-2026-12-21-b` §3).
    if let Some(acts) = &output.picked_acts {
        render_acts(&wrapper, acts, ctx);
    }

    // A picked peer with nothing to manage here: its head line said why (`render_panel_head`).
    if output.selected_note.is_some() {
        finish(container, &wrapper, output, ctx);
        return;
    }

    if !output.tauri {
        // ⭐ **A browser peer holding the grant gets the settings** (`B-376`): they are B's own
        // record, read and changed over the connection. What stays desktop-only is what only the
        // desktop process has: running B at all, quitting, B's log tail and its share folder.
        if let Some(b) = &output.backend {
            render_services_card(&wrapper, output, b, ctx);
        }
        finish(container, &wrapper, output, ctx);
        return;
    }

    // --- Two cards, each answering ONE question ---
    //
    //   Status                          — is it running, where is it
    //   What it offers other devices    — the switches, each with the string it produces
    //
    // The strings live **under the switch that produces them**: turning a switch
    // on and finding out what it produced were two reading tasks in two boxes
    // once, and the operator named it at once. Do not re-separate them.
    match &output.backend {
        Some(b) => {
            render_status_card(&wrapper, output, b, ctx);
            render_services_card(&wrapper, output, b, ctx);
        }
        None => {
            // Non-content states (S5): still loading vs genuinely absent. One
            // card, because with no native peer there is nothing it offers.
            let status = components::card(&crate::i18n::t("label.status", &[]));
            // A native peer the person switched off is polled but not
            // registered (nothing connects to it): its switch must still show.
            if let Some(n) = &output.native_peer {
                render_native_peer_row(&status, n, ctx);
            } else if output.fetched {
                util::append(&status, &components::empty(&crate::i18n::t("sysoverview.no_backend", &[])));
            } else {
                util::append(&status, &components::loading(&crate::i18n::t("sysoverview.loading_status", &[])));
            }
            util::append(&wrapper, &status);
        }
    }

    render_log(&wrapper, output, ctx);

    finish(container, &wrapper, output, ctx);
}

/// The native peer's log, **folded**: it is what a person opens when something is wrong, not what
/// they read every time. The level selector and *Clear* live inside it, beside what they change.
fn render_log(parent: &Element, output: &SystemOverviewOutput, ctx: &DomCtx) {
    let header = components::collapsible_header(
        ctx,
        &crate::i18n::t("sysoverview.logs", &[]),
        output.log_open,
        crate::shell::views::system_overview::LOG_TOGGLE_EVENT,
    );
    header.set_attribute("data-field", "log-toggle").ok();
    util::append(parent, &header);
    if !output.log_open {
        return;
    }
    let logs = util::create_element("div");
    let controls = util::create_element("div");
    controls.set_attribute("style", theme::BTN_ROW).ok();
    if !output.log_level.is_empty() {
        let lvl_label = util::create_element("span");
        lvl_label.set_attribute("style", "color:var(--text-dim, #888);font-size:12px").ok();
        util::set_text(&lvl_label, &crate::i18n::t("label.level", &[]));
        util::append(&controls, &lvl_label);
        let levels: Vec<(&str, &str)> =
            crate::shell::views::system_overview::model::LEVELS.iter().map(|l| (*l, *l)).collect();
        util::append(&controls, &components::select(ctx, &levels, &output.log_level, "sb_set_level"));
    }
    util::append(
        &controls,
        &components::button(ctx, &crate::i18n::t("sysoverview.clear_logs", &[]), components::ButtonKind::Small, "sb_clear_logs"),
    );
    util::append(&logs, &controls);
    let pre = util::create_element("pre");
    pre.set_attribute("style", theme::PRE_OUTPUT).ok();
    if output.log_lines.is_empty() {
        pre.set_inner_html(&format!(
            "<span style='color:var(--text-dim, #888)'>{}</span>",
            util::escape_html(&crate::i18n::t("sysoverview.no_logs", &[]))
        ));
    } else {
        // The backend keeps ANSI color on its `tracing` output; convert the
        // escapes to colored HTML (crate::base::ansi HTML-escapes the text, so
        // this is injection-safe).
        let mut html = String::new();
        for line in &output.log_lines {
            html.push_str(&crate::base::ansi::ansi_to_html(line));
            html.push('\n');
        }
        pre.set_inner_html(&html);
    }
    util::append(&logs, &pre);
    util::append(parent, &logs);
    // Keep the newest lines in view (a live tail scrolls to the bottom).
    util::schedule_scroll_to_bottom(&pre);
}

/// The *Problems* card.
///
/// **Quiet when there is nothing wrong** — the operator's framing, and the
/// right one: *if there are no problems you do not go to the doctor*, so a
/// healthy profile gets one line rather than a wall of green ticks that trains
/// people to stop reading it.
///
/// But *quiet* is not *silent*. A section that renders nothing when healthy
/// cannot be told from one that never ran or crashed, so the clear state still
/// says it checked. That is the same distinction the model's `ran` flag exists
/// for, carried through to the screen.
///
/// Every string here comes from `doctor::copy` or from the finding itself; this
/// function contributes none of its own, which is what keeps the whole
/// surface's copy in one file for translation.
fn render_health(
    parent: &Element,
    health: &crate::shell::views::system_overview::output::HealthView,
    ctx: &DomCtx,
) {
    use crate::shell::doctor::{copy, Verdict};

    let card = components::card(&copy::title());

    if !health.ran {
        util::append(&card, &components::loading(&copy::checking()));
        util::append(parent, &card);
        return;
    }

    // Only what `warrants_attention` says — a divergence, or a check that tried
    // and could not tell. NOT `!is_clear()`: on an ordinary healthy profile all
    // three come back "nothing to compare"/"not checked yet", and listing those
    // put three paragraphs of non-problems under a heading that says
    // **Problems**. See the note on `Verdict::warrants_attention`.
    let problems: Vec<&crate::shell::doctor::Finding> =
        health.findings.iter().filter(|f| f.verdict.warrants_attention()).collect();

    if problems.is_empty() {
        let line = util::create_element("p");
        line.set_attribute("style", theme::NOTE).ok();
        util::set_text(&line, &copy::all_clear());
        util::append(&card, &line);

        // …but say what "no problems" was based on. A clear line with no count
        // behind it cannot be told from a section that never ran, and a check
        // that found no source has not cleared anything.
        let quiet = health.findings.iter().filter(|f| !f.verdict.is_clear()).count();
        let when = util::create_element("p");
        when.set_attribute("style", theme::HINT).ok();
        util::set_text(
            &when,
            &if quiet == 0 {
                copy::checked(health.findings.len())
            } else {
                copy::checked_with_gaps(health.findings.len(), quiet)
            },
        );
        util::append(&card, &when);
    } else {
        // Worst first. `Verdict` orders by severity, so this needs no second
        // table to stay in step with a new verdict.
        let mut sorted = problems;
        sorted.sort_by_key(|f| f.verdict);

        // One honest banner when anything could not be established, so the
        // absence of a warning is never read as an all-clear.
        if sorted.iter().any(|f| f.verdict == Verdict::Undetermined) {
            util::append(&card, &components::notice(&copy::some_undetermined()));
        }

        for f in sorted {
            util::append(&card, &health_finding(f, ctx));
        }
    }

    // **The roster — every check that ran and what each concluded, including
    // the ones that concluded nothing.** Closed by default.
    //
    // It is deliberately the COMPLETE set, not "the ones not shown above": the
    // thing it promises is completeness, and a roster that silently omitted
    // whatever the branch above happened to render would be the same defect
    // one layer in. A finding appearing twice on a healthy-plus-one-problem
    // card is the cost, and it is the right way round — the problem stays
    // highlighted, and the roster puts it in context.
    //
    // `collapsible_header`, not `components::disclosure`: a `<details>`
    // re-renders closed on every repaint, and this card repaints on the
    // backend poll under Tauri. See `HealthState::checks_open`.
    if health.ran {
        util::append(
            &card,
            &components::collapsible_header(
                ctx,
                &copy::what_was_checked(),
                health.checks_open,
                crate::shell::views::system_overview::HEALTH_TOGGLE_CHECKS_EVENT,
            ),
        );
        if health.checks_open {
            for f in &health.findings {
                util::append(&card, &health_roster_row(f));
            }
        }
    }

    if let Some(msg) = &health.remedy_message {
        util::append(&card, &components::success(msg));
    }

    // **The re-check control says which of its two states it is in.** Pressing
    // it keeps the previous findings on screen — they are still the best answer
    // available — so without this the button changed nothing visible: up to 3 s
    // of nothing on a slow domain (D23's deadline), and forever when the
    // findings come back the same, which is the common case (audit F6).
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    if health.checking {
        util::append(&row, &components::loading(&copy::checking()));
    } else {
        util::append(
            &row,
            &components::button(
                ctx,
                &copy::recheck(),
                components::ButtonKind::Small,
                crate::shell::views::system_overview::HEALTH_RECHECK_EVENT,
            ),
        );
    }
    util::append(&card, &row);

    util::append(parent, &card);
}

/// One row of the *what was checked* roster: the check's name, the word for
/// what it concluded, and the one line saying what that means.
///
/// **Lighter than [`health_finding`] on purpose.** The audit pair
/// (belief / source) and the remedy button belong to a finding that is being
/// put in front of someone because it needs acting on. Repeating them here
/// would make the roster a second copy of the Problems list rather than the
/// answer to *which checks ran*, and would put a repair button under a
/// disclosure — where a person who came looking for reassurance would find it.
///
/// The chip carries its own tone, so a check that established nothing reads as
/// unknown rather than as a tick: three of the six verdicts land on
/// `HealthTone::Unknown`, and that mapping is the reason a roster is safe to
/// show at all.
fn health_roster_row(f: &crate::shell::doctor::Finding) -> Element {
    let block = util::create_element("div");
    block.set_attribute("style", theme::SECTION_GROUP).ok();

    let head = util::create_element("div");
    head.set_attribute("style", theme::ROW_INLINE).ok();
    let name = util::create_element("strong");
    util::set_text(&name, &f.check.title());
    util::append(&head, &name);
    util::append(&head, &components::health_chip(&f.verdict.chip(), f.verdict.tone()));
    util::append(&block, &head);

    let detail = util::create_element("p");
    detail.set_attribute("style", theme::NOTE).ok();
    util::set_text(&detail, &f.detail);
    util::append(&block, &detail);

    block
}

/// One finding: what this machine believes, what it was checked against, what
/// that means, and — where one exists — the repair, with what it would change
/// stated **beside the button rather than after pressing it**.
fn health_finding(f: &crate::shell::doctor::Finding, ctx: &DomCtx) -> Element {
    let block = util::create_element("div");
    // Keyed: findings re-sort worst first, and a remedy button must stay on its own (`B-270`).
    block.set_attribute("data-key", &format!("finding-{:?}", f.check)).ok();
    block.set_attribute("style", theme::SECTION_GROUP).ok();

    let head = util::create_element("div");
    head.set_attribute("style", theme::ROW_INLINE).ok();
    let name = util::create_element("strong");
    util::set_text(&name, &f.check.title());
    util::append(&head, &name);
    util::append(&head, &components::health_chip(&f.verdict.chip(), f.verdict.tone()));
    util::append(&block, &head);

    // The audit pair. A finding that says only "something is wrong" is an
    // opinion; belief + source is what makes it checkable by the person
    // reading it.
    for (label, value) in
        [(crate::shell::doctor::copy::belief(), &f.belief), (crate::shell::doctor::copy::source(), &f.source)]
    {
        let row = util::create_element("p");
        row.set_attribute("style", theme::HINT).ok();
        util::set_text(&row, &format!("{label} {value}"));
        util::append(&block, &row);
    }

    let detail = util::create_element("p");
    detail.set_attribute("style", theme::NOTE).ok();
    util::set_text(&detail, &f.detail);
    util::append(&block, &detail);

    if let Some(remedy) = f.remedy {
        let effect = util::create_element("p");
        effect.set_attribute("style", theme::HINT).ok();
        util::set_text(&effect, &remedy.effect());
        util::append(&block, &effect);

        let row = util::create_element("div");
        row.set_attribute("style", theme::BTN_ROW).ok();
        util::append(
            &row,
            &components::button_value(
                ctx,
                &remedy.label(),
                components::ButtonKind::Primary,
                crate::shell::views::system_overview::HEALTH_REMEDY_EVENT,
                remedy.key(),
            ),
        );
        util::append(&block, &row);
    }

    block
}

/// **Status — is the native peer running, and where is it.** The on/off switch and *Quit*, its id
/// (copyable: it is what another device compares), the address it listens on, whether this window
/// is connected to it, and the folder it shares on disk. Nothing here is a string to carry to
/// another device: those sit under the switch that produces them, in the next card.
fn render_status_card(
    parent: &Element,
    output: &SystemOverviewOutput,
    b: &BackendStatusView,
    ctx: &DomCtx,
) {
    let card = components::card(&crate::i18n::t("label.status", &[]));
    if let Some(n) = &output.native_peer {
        render_native_peer_row(&card, n, ctx);
    }
    add_chip_row(&card, &crate::i18n::t("label.peer_id", &[]), components::copy_code(ctx, &b.peer_id, None));
    add_row(
        &card,
        &crate::i18n::t("label.address", &[]),
        &b.ws_addr.clone().unwrap_or_else(|| crate::i18n::t("sysoverview.not_listening", &[])),
        None,
        None,
    );
    // Whether THIS window reaches it — the kernel's liveness, in the shared vocabulary (S4).
    add_chip_row(
        &card,
        &crate::i18n::t("sysoverview.this_window_link", &[]),
        components::conn_chip(link_state(output)),
    );
    if let Some(path) = &output.share_path {
        add_row(&card, &crate::i18n::t("sysoverview.shared_folder", &[]), path, Some(path), None);
    }
    if let Some(current) = &b.own_name {
        render_own_name(&card, &b.peer_id, current, output.name_notice.as_ref(), ctx);
    }
    util::append(parent, &card);
}

/// ⭐ **What this computer calls itself** (`B-441`): asked of it as a setting (`Setting::Name`), which it
/// applies by writing its own feed profile, so every peer that connects shows the name beside its key.
/// Inline, as the other settings are; the picked peer's *Name…* is the person's own name for it, and
/// stays a different act.
fn render_own_name(card: &Element, peer: &str, current: &str, notice: Option<&(String, bool)>, ctx: &DomCtx) {
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "own-name").ok();
    let field_id = format!("own_name:{peer}");
    let input = components::text_input(ctx, &field_id, current, &crate::i18n::t("sysoverview.own_name_placeholder", &[]));
    input.set_attribute("data-field", "own-name-input").ok();
    util::append(
        &wrap,
        &components::field(&crate::i18n::t("sysoverview.own_name", &[]), &crate::i18n::t("sysoverview.own_name_hint", &[]), &input),
    );
    let save = components::button_el(&crate::i18n::t("btn.save", &[]), components::ButtonKind::Secondary);
    save.set_attribute("data-field", "own-name-save").ok();
    {
        let (actions, rp, drafts, wid) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.drafts.clone(), ctx.window_id);
        let (peer, initial) = (peer.to_string(), current.to_string());
        ctx.listen(&save, "click", move |_| {
            let name = drafts.borrow().get(&field_id).cloned().unwrap_or_else(|| initial.clone());
            actions.push(crate::shell::action::Action::WindowEvent {
                window_id: wid,
                event: crate::shell::views::system_overview::OWN_NAME_EVENT.to_string(),
                value: format!("{peer}\u{1f}{}", name.trim()),
            });
            rp();
        });
    }
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    util::append(&row, &save);
    util::append(&wrap, &row);
    if let Some((said, failed)) = notice {
        let el = if *failed { components::error(said) } else { components::success(said) };
        el.set_attribute("data-field", "own-name-notice").ok();
        util::append(&wrap, &el);
    }
    util::append(card, &wrap);
}

/// **Card B — Other devices.** The three switches, each carrying the string it
/// produces.
///
/// Every row is one [`components::service_row`]: name, state chip, the control
/// that changes it, a sentence saying what that state means for other devices,
/// and underneath it whatever a person is meant to carry to the other machine.
///
/// # Which string belongs to which switch
///
/// The composition — which steps exist, whether the URL claims to be the
/// finished flow, whether a pairing line may be printed at all — stays in
/// [`connect_steps`](crate::shell::views::system_overview::output::connect_steps),
/// where native tests read it; this only *distributes* the result. The mapping
/// is not arbitrary: the URL is produced by the app server, the LAN pairing line
/// by the rendezvous (it is that node's own address), and the internet one by
/// the router that forwarded it.
///
/// # Why the app server is first now
///
/// `connect_steps` puts the URL before the command it replaces, because the URL
/// needs nothing typed on the far end — an operator who reads only the first
/// thing must have read the better one. With the strings distributed to their
/// switches, that ordering decision becomes the ROW order, so the row producing
/// the URL leads. The "turn on Rendezvous" pointer in the unprovisioned state
/// points **down** accordingly.
fn render_services_card(
    parent: &Element,
    output: &SystemOverviewOutput,
    b: &BackendStatusView,
    ctx: &DomCtx,
) {
    use crate::shell::views::system_overview::output::{connect_steps, ConnectStep};

    let card = components::card(&crate::i18n::t("sysoverview.card_offers", &[]));
    let steps = connect_steps(b, &output.app_server);
    let pair_line = |want: PairScope| {
        steps.iter().find_map(|s| match s {
            ConnectStep::PasteCommand { scope, command } if *scope == want => Some(command.clone()),
            _ => None,
        })
    };
    let url_step = steps.iter().find_map(|s| match s {
        ConnectStep::OpenUrl { url, provisioned } => Some((url.clone(), *provisioned)),
        _ => None,
    });

    use entity_browser_host_settings::Setting;
    let applying = |f: fn(&Setting) -> Option<bool>| output.applying.as_ref().and_then(f);
    render_app_server_row(
        &card,
        b,
        &output.app_server,
        url_step,
        applying(|s| if let Setting::AppServer(v) = s { Some(*v) } else { None }),
        ctx,
    );
    // Rendezvous: whether browsers on this LAN can meet through this desktop.
    // Two browsers need no STUN and no TURN on one LAN (`e2e-webrtc-lan`) — but
    // they do need somewhere to exchange the offer, and this is the only thing
    // that can be it without anyone running server infrastructure.
    render_rendezvous_row(
        &card,
        b,
        pair_line(PairScope::Lan),
        applying(|s| if let Setting::SignalingNode(v) = s { Some(*v) } else { None }),
        ctx,
    );
    render_port_mapping_row(
        &card,
        b,
        pair_line(PairScope::Internet),
        applying(|s| if let Setting::PortMapping(v) = s { Some(*v) } else { None }),
        ctx,
    );
    render_terminal_row(&card, b, applying(|s| if let Setting::Terminal(v) = s { Some(*v) } else { None }), ctx);
    if let Some(notice) = &output.settings_notice {
        util::append(&card, &components::hint_line(notice));
    }
    util::append(parent, &card);
}

/// ⭐ **Terminal** (`B-375`): may this window open a shell on this computer. Off unless the person
/// turns it on, and the row says what turning it on hands out — a shell is the whole account.
/// The program is the one B's grant names: what the Terminal window starts.
fn render_terminal_row(parent: &Element, b: &BackendStatusView, applying: Option<bool>, ctx: &DomCtx) {
    // A peer offers what it serves: one whose host has no terminal shows no row for it.
    if b.terminal_unavailable {
        return;
    }
    let label = crate::i18n::t("sysoverview.terminal", &[]);
    if let Some(on) = applying {
        util::append(parent, &applying_row(&label, on, true));
        return;
    }
    let (state, text) = match (&b.terminal_program, b.terminal) {
        (Some(program), true) => (
            components::ServiceState::On,
            crate::i18n::t("sysoverview.terminal_on", &[("program", program.as_str())]),
        ),
        _ => (components::ServiceState::Off, crate::i18n::t("sysoverview.terminal_off", &[])),
    };
    let row = components::service_row(&label, state, &text, switch(b, b.terminal, "sb_set_terminal", ctx));
    row.set_attribute("title", &crate::i18n::t("sysoverview.terminal_hint", &[])).ok();
    util::append(&row, &components::hint_line(&crate::i18n::t("sysoverview.terminal_hint", &[])));
    util::append(parent, &row);
}

/// Build a compact `label: value` row. `title` sets a hover tooltip (e.g. the
/// full peer id when the value is truncated); `color` overrides the value color.
fn add_row(parent: &Element, label: &str, value: &str, title: Option<&str>, color: Option<&str>) {
    let row = util::create_element("div");
    row.set_attribute("style", "display:flex;gap:8px;margin:2px 0;font-size:13px")
        .ok();

    let key = util::create_element("span");
    key.set_attribute(
        "style",
        "color:var(--text-dim, #888);min-width:88px;flex:0 0 auto",
    )
    .ok();
    util::set_text(&key, label);
    util::append(&row, &key);

    let val = util::create_element("span");
    let style = match color {
        Some(c) => format!("color:{c};word-break:break-all"),
        None => "color:var(--text, #ddd);word-break:break-all".to_string(),
    };
    val.set_attribute("style", &style).ok();
    if let Some(t) = title {
        val.set_attribute("title", t).ok();
    }
    util::set_text(&val, value);
    util::append(&row, &val);

    util::append(parent, &row);
}

/// The **Rendezvous** row: is this desktop acting as a §6.5 signaling node, and
/// a button to change that.
///
/// # Why this row exists at all
///
/// A browser peer has no listener, so two browsers cannot exchange a WebRTC
/// offer without a third party holding it — even on the same Wi-Fi, where
/// `e2e-webrtc-lan` proved the media itself needs neither STUN nor TURN. This
/// desktop already binds a WebSocket a browser can reach, so it can be that
/// third party, and then nobody has to run server infrastructure.
///
/// # What the strings must and must not claim
///
/// When it is **on** the row shows the address a browser types into
/// `connector add`, because a rendezvous nobody can address is not usable and
/// "it's on" is not an actionable answer. When it is **off** the row says so
/// plainly rather than hiding — a person looking for "why can't my two browsers
/// meet" needs to find this, and an absent row answers nothing.
///
/// The button warns that flipping restarts the backend, because it does
/// (`system/signaling` mounts on `PeerBuilder`; there is no live add). That is
/// cheap — a node holds nothing durable (§1.3) — but it drops in-flight
/// connections, and a control that silently hangs up deserves to say so.
fn render_rendezvous_row(
    parent: &Element,
    b: &BackendStatusView,
    pair_lan: Option<String>,
    applying: Option<bool>,
    ctx: &DomCtx,
) {
    if let Some(on) = applying {
        let label = crate::i18n::t("sysoverview.help_meet", &[]);
        util::append(parent, &applying_row(&label, on, true));
        return;
    }
    let (state, text) = if b.signaling_node {
        // The address is the actionable half: "it is on" is not something a
        // user can do anything with, and this is the string the other browser
        // types into `connector add`.
        let addr = b.ws_addr.clone().unwrap_or_default();
        (
            components::ServiceState::On,
            crate::i18n::t("sysoverview.rendezvous_on", &[("addr", addr.as_str())]),
        )
    } else {
        (
            components::ServiceState::Off,
            crate::i18n::t("sysoverview.rendezvous_off", &[]),
        )
    };
    let row = components::service_row(
        &crate::i18n::t("sysoverview.help_meet", &[]),
        state,
        &text,
        switch(b, b.signaling_node, "sb_set_signaling_node", ctx),
    );
    row.set_attribute("title", &crate::i18n::t("sysoverview.rendezvous_hint", &[])).ok();
    // The LAN pairing line belongs to this switch: the address in it is this
    // node's own, and `pairing_commands` refuses to print the line at all when
    // the rendezvous is off — so it can only ever appear under a row that is on.
    if let Some(command) = pair_lan {
        util::append(
            &row,
            &components::carry_line(
                ctx,
                &crate::i18n::t("sysoverview.pair_lan", &[]),
                &command,
                Some(&crate::i18n::t("sysoverview.pair_hint", &[])),
            ),
        );
    }
    util::append(parent, &row);
}

/// ⭐ **A row whose setting is being applied** (operator's desktop, 12-13): *Turning on/off…* at
/// once, and **no button** — a second press of a row that had not moved restarted B a second
/// time. A setting B restarts for says so, because every connection to it drops for seconds.
fn applying_row(label: &str, on: bool, restarts: bool) -> Element {
    let mut text = crate::i18n::t(if on { "sysoverview.applying_on" } else { "sysoverview.applying_off" }, &[]);
    if restarts {
        text = format!("{text} {}", crate::i18n::t("sysoverview.settings_restarting", &[]));
    }
    let row = components::service_row(label, components::ServiceState::Pending, &text, util::create_element("span"));
    row.set_attribute("data-applying", if on { "on" } else { "off" }).ok();
    row
}

/// The **Native peer** row: does this desktop run its native peer. First in
/// card A, because the desktop IS that peer — every other row describes it.
fn render_native_peer_row(parent: &Element, n: &NativePeerSwitch, ctx: &DomCtx) {
    // Asked for and not yet reported: say so, and offer no second press (the settings' rule).
    if let Some(on) = n.applying {
        util::append(parent, &applying_row(&crate::i18n::t("sysoverview.native_peer_switch", &[]), on, false));
        return;
    }
    let (state, key) = match (n.enabled, n.running) {
        (true, true) if n.tray_up => (components::ServiceState::On, "sysoverview.native_peer_on_tray"),
        (true, true) => (components::ServiceState::On, "sysoverview.native_peer_on"),
        (true, false) => (components::ServiceState::Off, "sysoverview.native_peer_stopped"),
        (false, _) => (components::ServiceState::Off, "sysoverview.native_peer_off"),
    };
    let label = if n.enabled {
        crate::i18n::t("label.turn_off", &[])
    } else {
        crate::i18n::t("label.turn_on", &[])
    };
    let control = components::button_value(
        ctx,
        &label,
        components::ButtonKind::Small,
        "sb_set_native_peer",
        &format!("{}\u{1f}{}", if n.enabled { "0" } else { "1" }, n.manager_pid),
    );
    let row = components::service_row(
        &crate::i18n::t("sysoverview.native_peer_switch", &[]),
        state,
        &crate::i18n::t(key, &[]),
        control,
    );
    row.set_attribute("title", &crate::i18n::t("sysoverview.native_peer_hint", &[])).ok();
    // Quit lives here as well as in the tray: a tray can be built and still not
    // be visible (GNOME without the AppIndicator extension), and a desktop that
    // hides on close must always leave a way to stop it.
    util::append(
        &row,
        &components::button_value(
            ctx,
            &crate::i18n::t("sysoverview.quit_desktop", &[]),
            components::ButtonKind::Small,
            "sb_quit",
            "",
        ),
    );
    util::append(parent, &row);
}

/// The on/off control for a service row.
///
/// `\x1f`-packed: WHICH backend and WHICH direction. The row is the only place
/// that knows both, and the handler must not have to re-derive the current
/// state to work out what the click meant — a toggle that reads "the opposite
/// of whatever I last painted" flips the wrong way whenever a poll lands
/// between the render and the click.
fn switch(b: &BackendStatusView, on: bool, event: &str, ctx: &DomCtx) -> Element {
    let label = if on {
        crate::i18n::t("label.turn_off", &[])
    } else {
        crate::i18n::t("label.turn_on", &[])
    };
    components::button_value(
        ctx,
        &label,
        components::ButtonKind::Small,
        event,
        &format!("{}\u{1f}{}", b.peer_id, if on { "0" } else { "1" }),
    )
}

/// The **serve-the-app** row: can another device on this network load Tori from
/// this desktop, and does it arrive able to connect.
///
/// # Why this is not just a convenience
///
/// Without it the two-machine flow needs two commands and a second release
/// build (`make tauri-run` plus `make pair-serve`), which is one command too
/// many for the most ordinary thing anyone will do with this product. With it,
/// the process already running the rendezvous is the one handing out the app, so
/// it knows its own node peer-id and address and puts them in the URL it
/// redirects to — a browser that loads the bare address is provisioned **before
/// boot**, with nothing typed, nothing scanned and no reload.
///
/// # Three states, and the middle one is the point
///
/// Serving *with* a rendezvous is "type this URL and you are done". Serving
/// *without* one hands over a working app that still cannot reach anybody, and
/// says so, pointing at the Rendezvous row directly above — which is why the two
/// rows sit together. Collapsing them into "on" would promise the first while
/// delivering the second.
///
/// Unlike its two neighbours this toggle **does not restart the backend**: the
/// server is an independent listener, not a handler mounted on `PeerBuilder` nor
/// a lease bound to this run's port. The button says so, because the other two
/// buttons here warn that they *do*, and an unexplained difference between three
/// adjacent controls is read as an oversight.
fn render_app_server_row(
    parent: &Element,
    b: &BackendStatusView,
    s: &AppServerView,
    url_step: Option<(String, bool)>,
    applying: Option<bool>,
    ctx: &DomCtx,
) {
    if let Some(on) = applying {
        util::append(parent, &applying_row(&crate::i18n::t("sysoverview.appserver", &[]), on, false));
        return;
    }
    // The URL is deliberately NOT interpolated into these sentences: it is
    // rendered below as a copyable code row, because it is going to be typed on
    // a different device and a string inside a sentence cannot be copied.
    let (state, text) = match s {
        AppServerView::Serving { .. } => (
            components::ServiceState::On,
            crate::i18n::t("sysoverview.appserver_on", &[]),
        ),
        // Serving and not useful yet: the visitor gets a working app and no way
        // to reach anybody. `Incomplete` is the state that exists for exactly
        // this, and the sentence points at the row that fixes it.
        AppServerView::ServingUnprovisioned { .. } => (
            components::ServiceState::Incomplete,
            crate::i18n::t("sysoverview.appserver_unprovisioned", &[]),
        ),
        AppServerView::Off => (
            components::ServiceState::Off,
            crate::i18n::t("sysoverview.appserver_off", &[]),
        ),
        // **The backend's own sentence, not a translated stand-in.** It names
        // the port and what is likely holding it, and a generic localized
        // "could not start" would throw away the only part a reader can act on.
        // Same call the recovery console makes about a raw status.
        AppServerView::Failed { detail } => {
            (components::ServiceState::Off, detail.clone())
        }
    };
    let row = components::service_row(
        &crate::i18n::t("sysoverview.appserver", &[]),
        state,
        &text,
        switch(b, s.is_serving(), "sb_set_app_server", ctx),
    );
    row.set_attribute("title", &crate::i18n::t("sysoverview.appserver_hint", &[])).ok();
    // The URL this switch produces, right under it — and it carries the copy
    // button for the pairing line's reason: it is going to be typed on a
    // *different* device, and every character retyped by hand is a chance to
    // produce a failure that reads as connectivity.
    if let Some((url, provisioned)) = url_step {
        let hint = if provisioned {
            crate::i18n::t("sysoverview.connect_url_hint", &[])
        } else {
            crate::i18n::t("sysoverview.connect_url_hint_unprovisioned", &[])
        };
        util::append(
            &row,
            &components::carry_line(
                ctx,
                &crate::i18n::t("sysoverview.connect_url", &[]),
                &url,
                Some(&hint),
            ),
        );
    }
    util::append(parent, &row);
}

// (`render_pairing_row` retired — the pairing lines are steps in
// `render_connect_card`, beside the served URL that replaces them in the common
// case. Its reasoning survives where it belongs: *why a command and not two
// facts* is now `pairing_commands`' own doc, and *why two addresses and never
// silently one* is enforced by that function's tests.)

// (`add_command_row` retired — a pairing line is a `components::carry_line`
// under the switch that produced it, not a `label: value` row in a card of its
// own. The hint it carried survives on that atom: it names the RELOAD as well
// as the address, because the node is read once at boot and a paste that stops
// at "added connector" leaves a correct registry doing nothing.)

/// The port-mapping row: whether a router is forwarding this backend from the
/// internet, and the address if so.
///
/// **Four different `None`s, and they must not read as one.** The backend
/// reports `external_addr` alongside `port_mapping` (are we asking at all) and
/// `port_mapping_note` (why not), precisely so this row can tell apart *nobody
/// asked*, *still asking*, *the router refused*, and *your ISP has you behind
/// carrier-grade NAT*. Collapsing them into "not reachable" would be the
/// one-sentence failure the reachability work exists to end, rebuilt on a
/// different surface.
fn render_port_mapping_row(
    parent: &Element,
    b: &BackendStatusView,
    pair_wan: Option<String>,
    applying: Option<bool>,
    ctx: &DomCtx,
) {
    if let Some(on) = applying {
        util::append(parent, &applying_row(&crate::i18n::t("sysoverview.portmap", &[]), on, true));
        return;
    }
    // The four states get four CHIPS as well as four sentences. That is the
    // point of the vocabulary having `Pending` and `Refused` as separate words:
    // "still asking" and "your router said no" are the same absence of an
    // address and completely different things to do next.
    let (state, text) = match (&b.external_addr, b.port_mapping) {
        // A door is open. The address is the actionable half — it is what
        // someone off this network puts into `connector add`.
        (Some(addr), _) => (
            components::ServiceState::On,
            crate::i18n::t("sysoverview.portmap_on", &[("addr", addr.as_str())]),
        ),
        // Asking, no answer yet. Deliberately NOT the note: the backend sends
        // none while probing, and inventing "checking…" as a failure string
        // would report a refusal that has not happened.
        (None, true) => match &b.port_mapping_note {
            Some(note) => (
                components::ServiceState::Refused,
                crate::i18n::t("sysoverview.portmap_none", &[("why", note.as_str())]),
            ),
            None => (
                components::ServiceState::Pending,
                crate::i18n::t("sysoverview.portmap_asking", &[]),
            ),
        },
        (None, false) => (
            components::ServiceState::Off,
            crate::i18n::t("sysoverview.portmap_off", &[]),
        ),
    };
    // This switch's verbs are its own ("Ask my router" / "Stop asking"), not the
    // shared on/off pair: you do not turn a router on, you ask it for something
    // it may refuse — which is exactly what the `Refused` state above reports.
    let label = if b.port_mapping {
        crate::i18n::t("sysoverview.portmap_stop", &[])
    } else {
        crate::i18n::t("sysoverview.portmap_start", &[])
    };
    let control = components::button_value(
        ctx,
        &label,
        components::ButtonKind::Small,
        "sb_set_port_mapping",
        &format!("{}\u{1f}{}", b.peer_id, if b.port_mapping { "0" } else { "1" }),
    );
    let row = components::service_row(
        &crate::i18n::t("sysoverview.portmap", &[]),
        state,
        &text,
        control,
    );
    row.set_attribute("title", &crate::i18n::t("sysoverview.portmap_hint", &[])).ok();
    // The internet pairing line belongs here: `pairing_commands` emits it only
    // when `external_addr` is `Some`, which is exactly *a door is open* and
    // never *asked* or *refused* — so it cannot appear under a row reporting a
    // refusal.
    if let Some(command) = pair_wan {
        util::append(
            &row,
            &components::carry_line(
                ctx,
                &crate::i18n::t("sysoverview.pair_wan", &[]),
                &command,
                Some(&crate::i18n::t("sysoverview.pair_hint", &[])),
            ),
        );
    }
    util::append(parent, &row);
}

/// A `label:` row whose value is an element (e.g. a status chip) rather than
/// text — same left column as [`add_row`].
fn add_chip_row(parent: &Element, label: &str, value: Element) {
    let row = util::create_element("div");
    row.set_attribute("style", "display:flex;gap:8px;margin:2px 0;font-size:13px;align-items:center")
        .ok();
    let key = util::create_element("span");
    key.set_attribute("style", "color:var(--text-dim, #888);min-width:88px;flex:0 0 auto")
        .ok();
    util::set_text(&key, label);
    util::append(&row, &key);
    util::append(&row, &value);
    util::append(parent, &row);
}

/// The honest S↔B **transport** link state, driven by the live connection-health
/// mirror (via `connected`/`dialing`), NOT by the orthogonal backend-auth read:
/// - actively dialing (`liveness == Connecting`) → Connecting
/// - registered and not Unreachable → Connected
/// - otherwise → Offline
///
/// Previously this gated "Connected" on the device-auth read succeeding
/// (`authorizations.checked && no error`), so a genuinely-connected link read
/// "Connecting…" forever whenever that async read was slow, absent, or failing —
/// the "always connecting" bug. The auth-read status is its own concern, shown in
/// the Device authorizations card; it must not mask the transport state.
fn link_state(output: &SystemOverviewOutput) -> ConnState {
    if output.dialing {
        return ConnState::Connecting;
    }
    if output.connected {
        return ConnState::Connected;
    }
    ConnState::Offline
}

/// ⭐ **Whose panel this is** (operator 12-21 (c): the panel said *What it offers other devices* and never
/// whose): the picked node's name, what it is, its link, and in one or two lines what it offers and what
/// you may do there — the words the old rows carried, now only for the one you picked.
fn render_panel_head(parent: &Element, output: &SystemOverviewOutput) {
    use crate::shell::views::system_overview::output::{MyAccess, NodeKind, PeerKind};
    let Some(node) = output.map.nodes.iter().find(|n| n.selected) else {
        // Picked from *Seen before*: not a node, still a card.
        if let Some(c) = output.my_peers.iter().find(|c| c.selected) {
            head_line(parent, &c.name, &[crate::i18n::t("mypeers.kind_not_known", &[])], None);
            if let Some(key) = output.selected_note {
                util::append(parent, &components::hint_line(&crate::i18n::t(key, &[])));
            }
        }
        return;
    };
    let card = output.my_peers.iter().find(|c| c.peer_id == node.id);
    let mut marks = vec![match node.kind {
        NodeKind::You => crate::i18n::t("mypeers.you_are_here", &[]),
        NodeKind::Computer => crate::i18n::t("mypeers.kind_computer", &[]),
        NodeKind::Browser => crate::i18n::t("mypeers.kind_browser", &[]),
        NodeKind::NotKnown => crate::i18n::t("mypeers.kind_not_known", &[]),
    }];
    if node.manage {
        marks.push(crate::i18n::t("mypeers.you_manage", &[]));
    }
    // No link chip here: the Reach line under it says it, with why (`render_acts`).
    head_line(parent, &node.name, &marks, None);
    let Some(c) = card else { return };
    if let Some(note) = &c.name_note {
        util::append(parent, &components::hint_line(note));
    }
    let what = match c.kind {
        PeerKind::Computer => crate::shell::views::system_overview::model::offers_line_of(&c.serves),
        PeerKind::Browser => crate::i18n::t("mypeers.browser_comes_and_goes", &[]),
        PeerKind::NotKnown => crate::i18n::t("mypeers.not_asked", &[]),
    };
    util::append(parent, &components::hint_line(&what));
    // Only the note that adds to the line above (no access given); the browser and not-asked notes repeat it.
    match (output.selected_note.filter(|k| *k == "mypeers.note_not_managed"), c.access) {
        (Some(key), _) => util::append(parent, &components::hint_line(&crate::i18n::t(key, &[]))),
        (None, MyAccess::Manage) => {}
        (None, a) => {
            let key = if a == MyAccess::SharesOnly { "mypeers.access_shares_only" } else { "mypeers.access_none" };
            util::append(parent, &components::hint_line(&crate::i18n::t(key, &[])));
        }
    }
}

/// ⭐ **What this peer calls itself** (`B-441`): its name as the peers that can read it see it, beside its
/// key, and *Name…*, which writes its profile. The form is Connections' (`name_form_body`) in its own words.
fn render_self_name(parent: &Element, here: &crate::shell::views::system_overview::output::HereCard, ctx: &DomCtx) {
    use crate::shell::dom::peer_connections as pc;
    use crate::shell::views::system_overview as so;
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "self-name").ok();
    let short = crate::shell::views::short_pid(&here.peer_id);
    let line = match &here.self_name {
        Some(name) => crate::i18n::t("mypeers.self_named", &[("name", name), ("id", &short)]),
        None => crate::i18n::t("mypeers.self_unnamed", &[("id", &short)]),
    };
    util::append(&wrap, &components::hint_line(&line));
    if let Some((said, failed)) = &here.notice {
        let el = if *failed { components::error(said) } else { components::success(said) };
        el.set_attribute("data-field", "self-name-notice").ok();
        util::append(&wrap, &el);
    }
    if let Some(form) = &here.name_form {
        let panel = components::card(&crate::i18n::t("mypeers.self_name_title", &[]));
        pc::name_form_body(&panel, form, ctx.window_id, ctx, so::NAME_SAVE_EVENT, so::PANEL_CLOSE_EVENT);
        util::append(&wrap, &panel);
    } else {
        let b = components::button_value(ctx, &crate::i18n::t("peerconn.name", &[]), components::ButtonKind::Secondary, so::NAME_OPEN_EVENT, &here.peer_id);
        b.set_attribute("data-field", "self-name-open").ok();
        util::append(&wrap, &b);
    }
    util::append(parent, &wrap);
}

/// ⭐ **The picked peer's acts** (`DESIGN-2026-12-21-b` §3): how it is reached, then *Reconnect* ·
/// *Name…* · *Share…* · *Give / Take back full access* · *Forget…*. Each is the operation Connections'
/// rows ran; *Name…*, *Share…* and *Forget…* open here, under the buttons (`AP104`), drawn by the same
/// code Connections draws them with.
fn render_acts(parent: &Element, acts: &crate::shell::views::system_overview::output::PickedActs, ctx: &DomCtx) {
    use crate::shell::action::Action;
    use crate::shell::dom::peer_connections as pc;
    use crate::shell::views::system_overview as so;
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "my-peers-acts").ok();
    wrap.set_attribute("data-key", &format!("acts|{}", acts.peer_id)).ok();
    pc::reach_lines(&wrap, &acts.reach, acts.last_attempt.as_ref());

    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    if !acts.this_desktop {
        let reconnect = components::button_action(
            ctx,
            &crate::i18n::t("peers.reconnect", &[]),
            components::ButtonKind::Secondary,
            Action::ReachPeer { local: acts.local.clone(), remote: acts.peer_id.clone(), fresh: acts.connected },
        );
        reconnect.set_attribute("data-field", "act-reconnect").ok();
        util::append(&row, &reconnect);
    }
    for (key, event, field) in [
        ("peerconn.name", so::NAME_OPEN_EVENT, "act-name"),
        ("peerconn.share", so::SHARE_OPEN_EVENT, "act-share"),
    ] {
        let b = components::button_value(ctx, &crate::i18n::t(key, &[]), components::ButtonKind::Secondary, event, &acts.peer_id);
        b.set_attribute("data-field", field).ok();
        util::append(&row, &b);
    }
    if let Some((value, held)) = &acts.full_access {
        let (key, flag) = if *held { ("peerconn.full_access_take", "0") } else { ("peerconn.full_access", "1") };
        let b = components::button_value(
            ctx,
            &crate::i18n::t(key, &[]),
            components::ButtonKind::Secondary,
            so::FULL_ACCESS_EVENT,
            &format!("{value}\u{1f}{flag}"),
        );
        b.set_attribute("data-field", "act-full-access").ok();
        let hint = if *held { "peerconn.full_access_take_hint" } else { "peerconn.full_access_hint" };
        b.set_attribute("title", &crate::i18n::t(hint, &[])).ok();
        util::append(&row, &b);
    }
    if !acts.this_desktop {
        let b = components::button_value(ctx, &crate::i18n::t("peerconn.forget_open", &[]), components::ButtonKind::Secondary, so::FORGET_ASK_EVENT, &acts.peer_id);
        b.set_attribute("data-field", "act-forget").ok();
        util::append(&row, &b);
    }
    util::append(&wrap, &row);

    if let Some((said, failed)) = &acts.notice {
        let el = if *failed { components::error(said) } else { components::success(said) };
        el.set_attribute("data-field", "act-notice").ok();
        util::append(&wrap, &el);
    }
    if let Some(form) = &acts.name_form {
        let panel = components::card(&crate::i18n::t("peerconn.name_title", &[]));
        pc::name_form_body(&panel, form, ctx.window_id, ctx, so::NAME_SAVE_EVENT, so::PANEL_CLOSE_EVENT);
        util::append(&wrap, &panel);
    } else if let Some(next) = &acts.share_next {
        let panel = components::card(&crate::i18n::t("peerconn.share_title", &[("name", &next.name)]));
        pc::share_next_body(&panel, next, ctx, so::PANEL_CLOSE_EVENT);
        util::append(&wrap, &panel);
    } else if let Some(ask) = &acts.forget_ask {
        let panel = components::card(&crate::i18n::t("peerconn.forget_title", &[("name", &ask.display)]));
        pc::forget_body(&panel, ask, ctx, so::PANEL_CLOSE_EVENT);
        util::append(&wrap, &panel);
    }
    util::append(parent, &wrap);
}

/// The panel's first line: the name, then its marks, then its link chip.
fn head_line(parent: &Element, name: &str, marks: &[String], link: Option<ConnState>) {
    let head = util::create_element("div");
    head.set_attribute("style", theme::ROW_INLINE).ok();
    head.set_attribute("data-field", "my-peers-picked").ok();
    let h = util::create_element("h3");
    h.set_attribute("style", theme::TITLE_INLINE).ok();
    util::set_text(&h, name);
    util::append(&head, &h);
    for m in marks {
        util::append(&head, &components::state_mark(m, "picked"));
    }
    if let Some(state) = link {
        util::append(&head, &components::conn_chip(state));
    }
    util::append(parent, &head);
}

/// The window's last step on every road: *Seen before* goes UNDER the panel, so opening it never pushes
/// the picked peer's panel away from the map (operator 12-21 (c): nothing in between).
fn finish(container: &Element, wrapper: &Element, output: &SystemOverviewOutput, ctx: &DomCtx) {
    render_seen_before(wrapper, output, ctx);
    util::append(container, wrapper);
}

const SVG_NS: &str = "http://www.w3.org/2000/svg";

fn svg_el(name: &str) -> Element {
    util::document().create_element_ns(Some(SVG_NS), name).expect("svg element") // i18n-ignore — a panic message for a browser without SVG
}

/// ⭐⭐ **The map** (`DESIGN-2026-12-21-b` §2; operator 12-21 (c): *"the whole point is a network view"*).
/// The geometry is the model's (`model::peer_map`, `model::tree_layout`); this only draws it: links under,
/// peers over, the picked one outlined, *You* filled, its checks as a badge. Click or Enter on a peer picks
/// it. Drawn twice, as columns and as a tree; the stylesheet shows the tree on a phone (`.mp-map-*`).
fn render_map(
    parent: &Element,
    output: &SystemOverviewOutput,
    health: &crate::shell::views::system_overview::output::HealthView,
    ctx: &DomCtx,
) {
    let attention = if health.ran { health.findings.iter().filter(|f| f.verdict.warrants_attention()).count() } else { 0 };
    draw_map(parent, &output.map, "my-peers-map", "mp-map-wide", attention, ctx);
    draw_map(parent, &output.map_narrow, "my-peers-map-narrow", "mp-map-narrow", attention, ctx);
    util::append(parent, &components::hint_line(&crate::i18n::t("mypeers.map_hint", &[])));
}

/// One drawing of the map. `field` names it for the redraw and the tests; `class` is which screen shows it.
fn draw_map(
    parent: &Element,
    map: &crate::shell::views::system_overview::output::PeerMap,
    field: &str,
    class: &str,
    attention: usize,
    ctx: &DomCtx,
) {
    use crate::adapters::connectivity::peer_liveness::ConnDisplay;
    use crate::shell::views::system_overview::output::{NodeKind, NODE_H, NODE_W};
    let svg = svg_el("svg");
    svg.set_attribute("viewBox", &format!("0 0 {} {}", map.width, map.height)).ok(); // i18n-ignore — SVG geometry
    svg.set_attribute("class", class).ok();
    svg.set_attribute("style", if map.tree { theme::MAP_SVG_TREE } else { theme::MAP_SVG }).ok();
    svg.set_attribute("data-field", field).ok();
    svg.set_attribute("data-key", field).ok();
    svg.set_attribute("role", "group").ok();
    svg.set_attribute("aria-label", &crate::i18n::t("mypeers.list_title", &[])).ok();

    let at = |id: &str| map.nodes.iter().find(|n| n.id == id);
    for e in &map.edges {
        let (Some(a), Some(b)) = (at(&e.from), at(&e.to)) else { continue };
        let d = if map.tree && (a.x - b.x).abs() >= 1.0 {
            // An elbow: down from the shallower node's left edge, then across into the deeper one.
            let (p, c) = if a.x < b.x { (a, b) } else { (b, a) };
            let (x, y1, y2) = (p.x + 12.0, if p.y < c.y { p.y + NODE_H } else { p.y }, c.y + NODE_H / 2.0);
            format!("M{x},{y1} V{y2} H{}", c.x) // i18n-ignore — SVG path
        } else if (a.x - b.x).abs() < 1.0 {
            // Same column (a browser linked to you AND on a computer): a bow on the right.
            let (x, y1, y2) = (a.x + NODE_W, a.y + NODE_H / 2.0, b.y + NODE_H / 2.0);
            format!("M{x},{y1} C{},{y1} {},{y2} {x},{y2}", x + 40.0, x + 40.0) // i18n-ignore — SVG path
        } else {
            let (l, r) = if a.x < b.x { (a, b) } else { (b, a) };
            let (x1, y1, x2, y2) = (l.x + NODE_W, l.y + NODE_H / 2.0, r.x, r.y + NODE_H / 2.0);
            let mx = (x1 + x2) / 2.0;
            format!("M{x1},{y1} C{mx},{y1} {mx},{y2} {x2},{y2}") // i18n-ignore — SVG path
        };
        let path = svg_el("path");
        path.set_attribute("d", &d).ok();
        path.set_attribute("style", if e.up { theme::MAP_EDGE_UP } else { theme::MAP_EDGE_DIALING }).ok();
        path.set_attribute("data-key", &format!("{field}|edge|{}|{}", e.from, e.to)).ok();
        path.set_attribute("data-edge", if e.up { "up" } else { "dialing" }).ok();
        util::append(&svg, &path);
    }

    for n in &map.nodes {
        let g = svg_el("g");
        g.set_attribute("data-peer", &n.id).ok();
        g.set_attribute("data-key", &format!("{field}|node|{}", n.id)).ok();
        g.set_attribute("tabindex", "0").ok();
        g.set_attribute("role", "button").ok();
        if n.selected {
            g.set_attribute("aria-pressed", "true").ok();
        }
        let reached = matches!(n.link, ConnDisplay::Connected | ConnDisplay::Dialing);
        if n.kind != NodeKind::You && !reached {
            g.set_attribute("style", theme::MAP_GROUP_DOWN).ok();
        }
        // What a hover says: the whole name, what it is, and its link.
        let kind_word = match n.kind {
            NodeKind::You => crate::i18n::t("mypeers.you_are_here", &[]),
            NodeKind::Computer => crate::i18n::t("mypeers.kind_computer", &[]),
            NodeKind::Browser => crate::i18n::t("mypeers.kind_browser", &[]),
            NodeKind::NotKnown => crate::i18n::t("mypeers.kind_not_known", &[]),
        };
        let state = components::ConnState::from_display(n.link).map(|s| s.word()).unwrap_or_default();
        let tip = [n.name.as_str(), kind_word.as_str(), state.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty() && !(n.kind == NodeKind::You && *s == state))
            .collect::<Vec<_>>()
            .join(" · "); // i18n-ignore — a separator
        g.set_attribute("aria-label", &tip).ok();
        let title = svg_el("title");
        util::set_text(&title, &tip);
        util::append(&g, &title);

        let rect = svg_el("rect");
        for (k, v) in [("x", n.x), ("y", n.y), ("width", NODE_W), ("height", NODE_H)] {
            rect.set_attribute(k, &v.to_string()).ok();
        }
        let rx = match n.kind {
            NodeKind::Computer => 4.0,
            NodeKind::You => 8.0,
            NodeKind::Browser | NodeKind::NotKnown => NODE_H / 2.0,
        };
        rect.set_attribute("rx", &rx.to_string()).ok();
        let style = match (n.kind, n.selected) {
            (NodeKind::You, false) => theme::MAP_NODE_YOU,
            (NodeKind::You, true) => theme::MAP_NODE_YOU_PICKED,
            (_, true) => theme::MAP_NODE_PICKED,
            (NodeKind::NotKnown, false) => theme::MAP_NODE_UNKNOWN,
            _ => theme::MAP_NODE,
        };
        rect.set_attribute("style", style).ok();
        util::append(&g, &rect);

        let mid = n.y + NODE_H / 2.0;
        if n.kind != NodeKind::You {
            let dot = svg_el("circle");
            for (k, v) in [("cx", n.x + 14.0), ("cy", mid), ("r", 5.0)] {
                dot.set_attribute(k, &v.to_string()).ok();
            }
            let dot_style = match n.link {
                ConnDisplay::Connected => theme::MAP_DOT_UP,
                ConnDisplay::Dialing => theme::MAP_DOT_DIALING,
                _ => theme::MAP_DOT_DOWN,
            };
            dot.set_attribute("style", dot_style).ok();
            util::append(&g, &dot);
        }
        if n.kind != NodeKind::You {
            kind_icon(&g, n.kind, n.x + 24.0, mid - 7.0);
        }
        let text = svg_el("text");
        text.set_attribute("x", &(n.x + if n.kind == NodeKind::You { 12.0 } else { 44.0 }).to_string()).ok();
        text.set_attribute("y", &(mid + 4.5).to_string()).ok();
        text.set_attribute("style", if n.kind == NodeKind::You { theme::MAP_TEXT_YOU } else { theme::MAP_TEXT }).ok();
        let room = match (n.kind, n.manage) {
            (NodeKind::You, _) => 20,
            (_, true) => 15,
            (_, false) => 17,
        };
        util::set_text(&text, &fit(&n.name, room));
        util::append(&g, &text);
        if n.manage {
            let mark = svg_el("text");
            mark.set_attribute("x", &(n.x + NODE_W - 18.0).to_string()).ok();
            mark.set_attribute("y", &(mid + 4.5).to_string()).ok();
            mark.set_attribute("style", theme::MAP_MARK).ok();
            util::set_text(&mark, "\u{2699}"); // ⚙ — you manage it
            util::append(&g, &mark);
        }
        if n.kind == NodeKind::You && attention > 0 {
            let (cx, cy) = (n.x + NODE_W - 6.0, n.y + 4.0);
            let badge = svg_el("circle");
            for (k, v) in [("cx", cx), ("cy", cy), ("r", 10.0)] {
                badge.set_attribute(k, &v.to_string()).ok();
            }
            badge.set_attribute("style", theme::MAP_BADGE).ok();
            badge.set_attribute("data-field", "checks-badge").ok();
            util::append(&g, &badge);
            let count = svg_el("text");
            count.set_attribute("x", &cx.to_string()).ok();
            count.set_attribute("y", &(cy + 4.0).to_string()).ok();
            count.set_attribute("text-anchor", "middle").ok();
            count.set_attribute("style", theme::MAP_BADGE_TEXT).ok();
            util::set_text(&count, &attention.to_string());
            util::append(&g, &count);
        }

        ctx.on_window_event(&g, "click", crate::shell::views::system_overview::SELECT_PEER_EVENT, &n.id);
        {
            let (actions, rp, wid, id) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id, n.id.clone());
            ctx.listen(&g, "keydown", move |ev| {
                use wasm_bindgen::JsCast;
                let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
                if k.key() == "Enter" || k.key() == " " {
                    ev.prevent_default();
                    actions.push(crate::shell::action::Action::WindowEvent {
                        window_id: wid,
                        event: crate::shell::views::system_overview::SELECT_PEER_EVENT.to_string(),
                        value: id.clone(),
                    });
                    rp();
                }
            });
        }
        util::append(&svg, &g);
    }
    util::append(parent, &svg);
}

/// ⭐ **What a peer is, at a glance** (operator 12-21 (f): *"I have to click on each peer to know what it is … a
/// little computer icon … or a browser icon"*): a screen for a peer that serves a `host/` handler, a globe for one
/// that serves none, a question mark for one not asked yet. The same [`NodeKind`] the hover and the panel name in
/// words, read from what the peer offers (`B-428`), drawn in a 14-unit box at `(x, y)`.
fn kind_icon(g: &Element, kind: crate::shell::views::system_overview::output::NodeKind, x: f32, y: f32) {
    use crate::shell::views::system_overview::output::NodeKind;
    let icon = svg_el("g");
    icon.set_attribute("style", theme::MAP_ICON).ok();
    icon.set_attribute("data-icon", match kind {
        NodeKind::Computer => "computer",
        NodeKind::Browser => "browser",
        NodeKind::NotKnown | NodeKind::You => "not-known",
    })
    .ok();
    let shape = |name: &str, attrs: &[(&str, f32)]| {
        let el = svg_el(name);
        for (k, v) in attrs {
            el.set_attribute(k, &v.to_string()).ok();
        }
        util::append(&icon, &el);
        el
    };
    match kind {
        NodeKind::Computer => {
            // A screen on a stand.
            shape("rect", &[("x", x + 0.5), ("y", y + 1.0), ("width", 13.0), ("height", 9.0), ("rx", 1.5)]);
            shape("path", &[]).set_attribute("d", &format!("M{},{} V{} M{},{} H{}", x + 7.0, y + 10.0, y + 13.0, x + 4.0, y + 13.0, x + 10.0)).ok(); // i18n-ignore — SVG path
        }
        NodeKind::Browser => {
            // A globe: its rim, a meridian and the equator.
            shape("circle", &[("cx", x + 7.0), ("cy", y + 7.0), ("r", 6.5)]);
            shape("ellipse", &[("cx", x + 7.0), ("cy", y + 7.0), ("rx", 2.8), ("ry", 6.5)]);
            shape("path", &[]).set_attribute("d", &format!("M{},{} H{}", x + 0.5, y + 7.0, x + 13.5)).ok(); // i18n-ignore — SVG path
        }
        NodeKind::NotKnown | NodeKind::You => {
            let q = shape("text", &[("x", x + 7.0), ("y", y + 11.5)]);
            q.set_attribute("text-anchor", "middle").ok();
            q.set_attribute("style", theme::MAP_ICON_TEXT).ok();
            util::set_text(&q, "?"); // i18n-ignore — a glyph, not a word
        }
    }
    util::append(g, &icon);
}

/// A name that fits its box: cut with an ellipsis past `max` characters (the whole name is the hover).
fn fit(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        name.to_string()
    } else {
        format!("{}\u{2026}", name.chars().take(max - 1).collect::<String>())
    }
}

/// ⭐ **Seen before (N)** — every peer this app has a record of that is not live, not named by you and
/// not managed (`DESIGN-2026-12-21-b` §2). Folded; a name picks it, and its panel offers what can be done.
fn render_seen_before(parent: &Element, output: &SystemOverviewOutput, ctx: &DomCtx) {
    if output.seen_before.is_empty() {
        return;
    }
    let label = crate::i18n::t("mypeers.seen_before", &[("count", &output.seen_before.len().to_string())]);
    let header = components::collapsible_header(ctx, &label, output.seen_open, crate::shell::views::system_overview::SEEN_TOGGLE_EVENT);
    header.set_attribute("data-field", "seen-before-toggle").ok();
    header.set_attribute("data-key", "seen-before-toggle").ok();
    util::append(parent, &header);
    if !output.seen_open {
        return;
    }
    let wrap = util::create_element("div");
    wrap.set_attribute("data-field", "seen-before").ok();
    wrap.set_attribute("data-key", "seen-before").ok();
    util::append(&wrap, &components::hint_line(&crate::i18n::t("mypeers.seen_before_hint", &[])));
    let row = util::create_element("div");
    row.set_attribute("style", theme::BTN_ROW).ok();
    for r in &output.seen_before {
        let b = components::button_value(
            ctx,
            &r.name,
            components::ButtonKind::Secondary,
            crate::shell::views::system_overview::SELECT_PEER_EVENT,
            &r.peer_id,
        );
        b.set_attribute("data-peer", &r.peer_id).ok();
        util::append(&row, &b);
    }
    util::append(&wrap, &row);
    util::append(parent, &wrap);
}
