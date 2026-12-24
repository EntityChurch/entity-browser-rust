//! ⭐⭐ **My Peers** (type key *System Overview*, kept for saved layouts; title `window.system_overview`;
//! `B-422`). It was the *Native peer* window, about ONE native peer (`DESIGN-2026-12-13-k` §2). The
//! operator, 12-21: *"I have 5 computers, I have 3 more on top with browsers. How do I manage all that?"*
//! ⇒ every peer this one knows of, one card each (computers, then browsers), and the picked one's
//! panel below: its status, its settings (its own record, `B-376`), and, for the native peer this
//! desktop runs, run/quit, its folder and its log. ⛔ **Connections is for connecting; this is not it.**
//!
//! ⭐⭐ **A map you click** (`DESIGN-2026-12-21-b`; operator 12-21 (c): *"the whole point is a network
//! view"*): *You → your computers → who is on them*, then the picked peer's panel. *You* is this page's
//! own peer; its panel is the checks (*Problems*, `doctor.rs`) — a badge on its node, never a card that
//! opens by itself, and not System Monitor, which is the task monitor.
//!
//! In a plain browser holding the settings grant it shows the settings; running B, quitting, the
//! log and the folder are the desktop process's (Tauri IPC) and stay there.

pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowType, WindowView};

use crate::shell::windowing::window::WindowId;
use crate::adapters::entity::window_watch::WindowWatch;
use model::SystemOverviewModel;

/// ⭐ **This window's durable spawn/lookup key, as ONE expression.**
///
/// It was the literal `"System Overview"` at three sites — the `WindowType`'s
/// `name`, `type_name()`, and the registry's roster — each with a comment
/// insisting the others match. A fourth caller arrived with `B-107` step 3 (the
/// pending-device banner, which opens this window), and a key spelled per call
/// site is a window that silently cannot be opened the day somebody renames it.
pub const TYPE_NAME: &str = "System Overview"; // i18n-ignore — identity key; display via window.system_overview

/// Show one peer's panel (`B-422`, *My Peers*); `value` is its peer id.
pub const SELECT_PEER_EVENT: &str = "mypeers_select";

/// Re-run the health checks. Raised by the *Problems* card's own button.
pub const HEALTH_RECHECK_EVENT: &str = "health_recheck";
/// Fold or unfold *Seen before* under the map. Display state only.
pub const SEEN_TOGGLE_EVENT: &str = "mypeers_seen_toggle";
/// The picked peer's acts (`DESIGN-2026-12-21-b` §3). `value` is the peer id unless said.
pub const NAME_OPEN_EVENT: &str = "mypeers_name_open";
/// `"{peer}\x1f{name}"`.
pub const NAME_SAVE_EVENT: &str = "mypeers_name_save";
pub const SHARE_OPEN_EVENT: &str = "mypeers_share_open";
pub const FORGET_ASK_EVENT: &str = "mypeers_forget_ask";
/// `"{host}\x1f{peer}\x1f{1|0}"`: give (1) or take back (0).
pub const FULL_ACCESS_EVENT: &str = "mypeers_full_access";
/// Close the open form, or what the last press said.
pub const PANEL_CLOSE_EVENT: &str = "mypeers_panel_close";
/// *Its name* on a computer's Status card (`B-441`): `"{peer}\x1f{name}"`, asked of that computer as
/// `Setting::Name`.
pub const OWN_NAME_EVENT: &str = "sb_set_name";
/// Apply a remedy. `value` is the remedy's stable key
/// ([`crate::shell::doctor::Remedy::key`]) — resolved through `Remedy::from_key`,
/// which returns `None` for anything unrecognised rather than guessing.
pub const HEALTH_REMEDY_EVENT: &str = "health_remedy";
/// Open or fold the native peer's log. Display state only.
pub const LOG_TOGGLE_EVENT: &str = "sb_toggle_log";
/// Open or close the *what was checked* roster. Display state only — it runs
/// nothing and reads nothing, which is why it does not set `needs_health`.
pub const HEALTH_TOGGLE_CHECKS_EVENT: &str = "health_toggle_checks";

/// The *Problems* section's state, held by the window because it is a
/// point-in-time answer rather than a projection of the tree.
///
/// **Deliberately not persisted.** It is derived entirely from things that are
/// already durable (the session config) or already session-scoped (the refresh
/// ledger, the deployment document), so writing it down would create a second
/// copy of a fact we can re-derive — and a durable record of a remote
/// assertion carries an obligation to re-check it (AP30). Re-deriving costs one
/// bounded read.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct HealthState {
    ran: bool,
    /// **A probe is in flight right now.** Separate from `ran`, and that is the
    /// point: on a re-check `ran` stays true — the previous findings are still
    /// the best answer available and blanking them would flash the card — so
    /// without this flag pressing *Check again* changed nothing on screen at
    /// all. With an unreachable domain the read is bounded at 3 s (D23), so the
    /// button looked dead for that long; with unchanged findings, which is the
    /// common case, it looked dead forever (audit F6).
    checking: bool,
    findings: Vec<crate::shell::doctor::Finding>,
    remedy_message: Option<String>,
    /// **Is the *what was checked* roster open?** Session-only display state,
    /// and it lives in the model rather than in a native `<details>` on
    /// purpose: `components::disclosure` re-renders closed on every repaint,
    /// which is right for a section that costs something to open and wrong for
    /// one somebody is reading — and this card repaints on every backend poll
    /// tick under Tauri (`REFRESH_MS_ACTIVE`/`_IDLE`), which would snap it shut
    /// under them. `collapsible_header` holds `open` here instead, so a
    /// subscription or a poll firing mid-read cannot collapse it.
    ///
    /// Not persisted, for the same reason as everything else in this struct.
    /// Closed on open: the card's job is to be quiet when there is nothing
    /// wrong, and the roster is the answer to a question, not part of the
    /// report (§7.3a).
    checks_open: bool,
}

pub struct SystemOverviewWindow {
    model: SystemOverviewModel,
    watch: WindowWatch,
    peer_id: String,
    /// This instance's id — window-local button events (`Clear`) carry it so
    /// `handle_action` can ignore events meant for other windows.
    window_id: WindowId,
    /// The health checks' latest answer.
    #[cfg(target_arch = "wasm32")]
    health: std::rc::Rc<std::cell::RefCell<HealthState>>,
    /// Set when the checks should be (re-)run on the next render. True at open,
    /// and again on the section's own button. Same one-shot stash-then-mark
    /// shape as `StorageWindow`'s disk-estimate probe — a guard against
    /// re-spawning the probe every frame.
    #[cfg(target_arch = "wasm32")]
    needs_health: std::rc::Rc<std::cell::Cell<bool>>,
    /// The peer rosters' counter at the last repaint (`peer_rosters::generation`): what a peer serves
    /// lands in memory, not the tree, so the tick repaints on it moving (`B-422`).
    rosters_seen: u64,
}

impl SystemOverviewWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            model: SystemOverviewModel::new(),
            watch: WindowWatch::new(),
            peer_id,
            window_id,
            #[cfg(target_arch = "wasm32")]
            health: std::rc::Rc::new(std::cell::RefCell::new(HealthState::default())),
            #[cfg(target_arch = "wasm32")]
            needs_health: std::rc::Rc::new(std::cell::Cell::new(true)),
            rosters_seen: 0,
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            // `name` is the durable spawn/lookup key. Renamed from the legacy
            // "System Backend" to match the title; any old persisted boot-surface
            // reference still resolves via `window::canonical_window_type` (the
            // back-compat alias). Per-window state keys on the numeric id, not
            // this, so no state was stranded. See TERMINOLOGY-AND-WINDOWS.md.
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, _peer_id, pm| {
                let sys_pid = pm.system_peer_id().to_string();
                let mut window = SystemOverviewWindow::new(id, sys_pid.clone());
                // Watch the connections registry so the S↔B status repaints the
                // instant S connects to B (independent of the log poll cadence).
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // `read_connections` resolves each peer's address from the
                // KERNEL's route entity — the single durable home of an address
                // (`MODEL-REMOTE-PEER-FACTS` §1). On the Worker arm a tree read
                // hits a cache mirror populated only for subscribed prefixes, so
                // without this watch every address reads empty for peers that
                // are perfectly reachable.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::adapters::connectivity::transport_profiles::routes_prefix(&sys_pid),
                );
                // The KERNEL liveness surface behind the S↔B link chip — the
                // authoritative `connected/suspect/disconnected` (subscribe,
                // don't poll). See the helper for why it is every vantage.
                crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut window.watch);
                // The app-owned `Dialing` transient (a dial in flight, before the
                // kernel writes any status) is an in-memory marker now
                // (`crate::adapters::connectivity::dial_markers`), not a tree entity — nothing to watch.
                // Watch the backend-auth mirror so the device-authorizations
                // surface repaints when a Check/Refresh read lands — and (Worker
                // arm) so the synchronous `get_entity` read is seeded for this
                // prefix. `authz` mirrors our own grant decisions (a sibling
                // read on authorize); watch it too.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::authz_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // The managed peers' settings records (`B-376`), mirrored by the same refresh.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::backend_settings_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // The peer registry: which peer is this desktop's native peer
                // (`render_output`'s `native`), and its listen address. On the
                // Worker arm the watch also seeds the sync read.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::peers_registry_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // ⭐ `D27` for the map's names and *Name…* (`DESIGN-2026-12-21-b`): a rename repaints it.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::peer_names_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // Kick the background poll loop (status + log tail). No-op in a
                // browser (guards on `is_tauri`); ends when the window closes.
                #[cfg(target_arch = "wasm32")]
                window.model.start_polling(window.watch.flag());
                Box::new(window)
            },
        }
    }
}

impl SystemOverviewWindow {
    /// Ask `host` for one setting change, and show it being applied until B's record shows it in
    /// effect. The record, not the answer, is what the rows show: the verb reads it until it agrees
    /// and mirrors what it read, so the row moves when B has done it — seconds, not the next
    /// refresh (operator's desktop, 12-13: B applied a *Turn off* the row never showed).
    fn change_setting(&self, peers: &Peers, host: String, setting: entity_browser_host_settings::Setting) {
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else { return };
        let writer = crate::adapters::desktop::backend_auth::BackendAuthWriter::new(peers);
        let (model, dirty) = (self.model.clone(), self.watch.flag());
        // The name is a field, not a switch: no row reads *turning on/off*, so it says *Saving…* itself.
        let naming = matches!(setting, entity_browser_host_settings::Setting::Name(_));
        self.model.set_settings_notice(None);
        self.model.set_name_notice(naming.then(|| (crate::i18n::t("save.saving", &[]), false)));
        self.model.set_applying(Some(setting.clone()));
        self.watch.mark_dirty();
        #[cfg(target_arch = "wasm32")]
        let pause = || crate::shell::dom::programs::sleep_ms(1_000);
        #[cfg(not(target_arch = "wasm32"))]
        let pause = || std::future::ready(());
        let mirrored = host.clone();
        // ⭐ `B-441`: a computer just renamed is read back at once, so its label says the new name.
        let keep = crate::adapters::connectivity::self_names::own_writer(peers);
        // ~30 reads: a restart is a few seconds, and the reconnect after it up to ~10.
        crate::shell::windowing::act::act(
            async move { entity_browser_host_settings::set_and_confirm_keeping(&dispatch, keep, &host, &setting, 30, pause).await },
            move |done: Result<entity_browser_host_settings::Confirmation, String>| {
                let host = mirrored;
                // Applied: the row keeps *turning on/off* until the mirror written here repaints it
                // in effect (`render_output` lets go then); anything else lets go now and says why.
                let applied = matches!(&done, Ok(c) if c.applied);
                if !applied {
                    model.set_applying(None);
                }
                if naming {
                    model.set_name_notice(Some(match &done {
                        Ok(c) if c.applied => (crate::i18n::t("statusbar.saved", &[]), false),
                        Ok(_) => (crate::i18n::t("sysoverview.settings_unconfirmed", &[]), false),
                        Err(why) => (crate::i18n::t("sysoverview.settings_refused", &[("why", why)]), true),
                    }));
                }
                let notice = match done {
                    Ok(confirmation) => {
                        if let Some(entity) = confirmation.record.as_ref().and_then(|r| r.to_entity().ok()) {
                            writer.record_settings(&host, Some(entity));
                        }
                        (!confirmation.applied).then(|| crate::i18n::t("sysoverview.settings_unconfirmed", &[]))
                    }
                    Err(why) => Some(crate::i18n::t("sysoverview.settings_refused", &[("why", &why)])),
                };
                // A name's answer is said beside its field, once.
                model.set_settings_notice(notice.filter(|_| !naming));
                dirty.mark();
            },
        );
    }
}

impl WindowView for SystemOverviewWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        // Durable key — ONE expression, shared with `window_type().name`.
        TYPE_NAME
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else {
            return;
        };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            SELECT_PEER_EVENT => {
                self.model.select(value);
                self.watch.mark_dirty();
            }
            LOG_TOGGLE_EVENT => {
                self.model.toggle_log();
                self.watch.mark_dirty();
            }
            "sb_clear_logs" => {
                self.model.clear_logs();
                // Synchronous mutation — nothing else would repaint, so force the
                // rebuild that shows the cleared pane.
                self.watch.mark_dirty();
            }
            // ⭐ **B's settings are asked of B, by grant** (`B-376`): the level, the rendezvous,
            // the app server and port mapping are one call, `app/host-settings` `set`, on the peer
            // whose settings the window shows, from the WebView peer or a browser peer alike.
            // ⭐ `B-441`: what the computer calls itself — asked of it, written by it.
            OWN_NAME_EVENT => {
                if let Some((pid, name)) = value.split_once('\u{1f}') {
                    self.change_setting(peers, pid.to_string(), entity_browser_host_settings::Setting::Name(name.to_string()));
                }
            }
            "sb_set_level" => {
                if let Some(host) = self.model.settings_host() {
                    self.change_setting(peers, host, entity_browser_host_settings::Setting::LogLevel(value.clone()));
                }
            }
            // Serve (or stop serving) §6.5 rendezvous for browsers that can
            // reach this desktop. `value` carries the backend peer-id and the
            // desired state, because the row that raises this is the only place
            // that knows which backend it is describing.
            "sb_set_signaling_node" | "sb_set_app_server" | "sb_set_port_mapping" | "sb_set_terminal" => {
                if let Some((pid, want)) = value.split_once('\u{1f}') {
                    let on = want == "1";
                    let setting = match event.as_str() {
                        "sb_set_signaling_node" => entity_browser_host_settings::Setting::SignalingNode(on),
                        "sb_set_app_server" => entity_browser_host_settings::Setting::AppServer(on),
                        "sb_set_terminal" => entity_browser_host_settings::Setting::Terminal(on),
                        _ => entity_browser_host_settings::Setting::PortMapping(on),
                    };
                    self.change_setting(peers, pid.to_string(), setting);
                }
            }
            // Serve (or stop serving) the SPA over HTTP, so another device on
            // this network can load it. Same `\x1f`-packed shape as its two
            // neighbours and for the same reason — the row is the only place
            // that knows both which backend and which direction.
            // Run (or stop running) the desktop's native peer. `value` is the
            // desired state and this window's system peer, `\x1f`-packed.
            "sb_set_native_peer" => {
                #[cfg(target_arch = "wasm32")]
                {
                    if let Some((want, manager)) = value.split_once('\u{1f}') {
                        self.model.set_native_peer(want == "1", manager, self.watch.flag());
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = value;
            }
            "sb_quit" => {
                #[cfg(target_arch = "wasm32")]
                self.model.quit();
            }
            SEEN_TOGGLE_EVENT => {
                self.model.toggle_seen();
                self.watch.mark_dirty();
            }
            NAME_OPEN_EVENT => {
                self.model.open_name(value);
                self.watch.mark_dirty();
            }
            NAME_SAVE_EVENT => {
                self.model.save_name(peers, value, self.watch.flag());
                self.watch.mark_dirty();
            }
            SHARE_OPEN_EVENT => {
                self.model.share(peers, value);
                self.watch.mark_dirty();
            }
            FORGET_ASK_EVENT => {
                self.model.ask_forget(value);
                self.watch.mark_dirty();
            }
            FULL_ACCESS_EVENT => {
                self.model.full_access(peers, value, self.watch.flag());
                self.watch.mark_dirty();
            }
            PANEL_CLOSE_EVENT => {
                self.model.close_panel();
                self.watch.mark_dirty();
            }
            HEALTH_RECHECK_EVENT => {
                #[cfg(target_arch = "wasm32")]
                {
                    // Clear the previous remedy note: it described the last
                    // action, and leaving it above a fresh set of findings
                    // would read as a report on *these* results.
                    {
                        let mut h = self.health.borrow_mut();
                        h.remedy_message = None;
                        // Say so before the probe starts, not after it lands: a
                        // control whose only feedback arrives with the result
                        // is a control the user presses again.
                        h.checking = true;
                    }
                    self.needs_health.set(true);
                    self.watch.mark_dirty();
                }
            }
            HEALTH_TOGGLE_CHECKS_EVENT => {
                #[cfg(target_arch = "wasm32")]
                {
                    // Display state, so it marks the window dirty itself and
                    // re-runs nothing. AP43's rule the other way round: the
                    // card must not wait on a store event it never causes.
                    let mut h = self.health.borrow_mut();
                    h.checks_open = !h.checks_open;
                    drop(h);
                    self.watch.mark_dirty();
                }
            }
            HEALTH_REMEDY_EVENT => {
                #[cfg(target_arch = "wasm32")]
                {
                    // `from_key` returns `None` for anything unrecognised. A
                    // surface that fell back to "the only remedy we have" would
                    // run a repair nobody asked for the day there are two.
                    match crate::shell::doctor::Remedy::from_key(value) {
                        Some(remedy) => {
                            let outcome = remedy.apply();
                            let mut h = self.health.borrow_mut();
                            h.remedy_message = Some(outcome.message().to_string());
                            // Do NOT re-run the checks here. The retry is
                            // asynchronous — re-reading the ledger this instant
                            // would report the state *before* the repair had a
                            // chance, i.e. "still broken", which is both wrong
                            // and the most discouraging thing to show someone
                            // who has just pressed a fix. The section repaints
                            // when the retry lands, and the user can press
                            // "Check again".
                        }
                        None => {
                            tracing::warn!(
                                requested = %value,
                                "health: ignoring an unknown remedy key"
                            );
                        }
                    }
                    self.watch.mark_dirty();
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = value;
            }
            _ => {}
        }
    }

    /// What a peer serves lands in memory, not the tree: repaint when the rosters' counter moves (`B-422`).
    fn tick(&mut self, _peers: &Peers) {
        let rosters = crate::adapters::connectivity::peer_rosters::global().generation();
        if rosters != self.rosters_seen {
            self.rosters_seen = rosters;
            self.watch.mark_dirty();
        }
    }

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        let output = self.model.render_output(peers, &ctx.dial_markers);

        // ⛔⛔ **THE DEVICE-AUTHORIZATION RE-READ IS NO LONGER FIRED FROM HERE —
        // `B-107` step 3, 2026-11-10.** It was: a throttled
        // `Action::RefreshBackendAuth` pushed from this render, on
        // `due_for_auth_refresh`'s adaptive cadence.
        //
        // **That made the poll correct only while somebody was looking at this
        // window** — and the cold boot does not open it (*Apps / Entity Native
        // Apps / Apps*). With `B-107`'s enforced default, a device that connects
        // is refused and the person was never told. A surface that drives the
        // poll it reads from cannot answer *is anybody waiting* when it is
        // closed, which is the whole question.
        //
        // ⇒ [`crate::adapters::desktop::device_authorizations::PendingDevices`] owns the cadence
        // now and the app's update pass calls it every frame. This window still
        // repaints on the mirror write, through the `backend_auth` prefix watch
        // its factory installs — the subscription, not the render, is what makes
        // the card live.

        // Run the health checks if one is pending (window-open, or the section's
        // own button). One-shot: the flag is cleared before the spawn, so a
        // repaint while the probe is in flight cannot start a second one.
        //
        // **The config is read with `get_entity_async`, not the sync
        // `get_entity`** (AP41): the sync read answers from the per-prefix cache
        // mirror, which is empty on the Worker arm and races the store on the
        // Direct one. A health check that read a stale or absent config would
        // compare the *build default* against the domain and announce a
        // divergence that does not exist — the diagnostic manufacturing the
        // fault it is looking for.
        if self.needs_health.replace(false) {
            let cfg_fut = peers.get_entity_async(
                &self.peer_id,
                &crate::shell::session_config::state_path(&self.peer_id),
            );
            let slot = self.health.clone();
            let flag = self.watch.flag();
            // Captured before the spawn — nothing here may borrow `Peers`
            // across an await.
            let system_pid = peers.system_peer_id().to_string();
            wasm_bindgen_futures::spawn_local(async move {
                // The WHOLE config, not just the home peer: check 1 needs the
                // provenance too, and reconstructing "did the user choose this"
                // from the peer id alone is what the check used to do wrong.
                //
                // An errored or absent read yields `None`, which check 1
                // reports as "nothing to check" — never as agreement (AP30
                // corollary: an errored round-trip is not an answer).
                let cfg = match cfg_fut.await {
                    Ok(Some(e)) => Some(crate::shell::session_config::SessionConfig::from_entity(&e)),
                    _ => None,
                };
                let believed = cfg
                    .as_ref()
                    .map(|c| c.home_site.peer_id.clone())
                    .filter(|p| !p.is_empty());
                // What the domain says. Bounded by D23 — this is the same
                // reader boot uses, deadline and all, so a black-holing origin
                // cannot wedge the window that is supposed to explain it.
                let doc = crate::shell::deployment_config::read_document().await;
                let ledger = crate::adapters::runtime::refresh_ledger::snapshot();

                // **The decision boot makes, not a second opinion.** Same
                // function, same inputs — so the surface reports what the boot
                // path did rather than re-deriving whether it should have.
                // Without a config there is nothing to decide, and `Unchanged`
                // is the arm that claims nothing.
                let home = match &cfg {
                    Some(c) => {
                        let declared = doc
                            .config()
                            .and_then(|d| d.home_site.as_ref().map(|h| h.peer_id.as_str()))
                            .filter(|p| !p.is_empty());
                        crate::shell::session_config::decide_home(c, &system_pid, declared)
                    }
                    None => crate::shell::session_config::HomeDecision::Unchanged,
                };

                let findings =
                    crate::shell::doctor::run_checks(believed.as_deref(), home, &doc, &ledger);
                let mut h = slot.borrow_mut();
                h.findings = findings;
                h.ran = true;
                h.checking = false;
                drop(h);
                flag.mark();
            });
        }

        let health = {
            let h = self.health.borrow();
            crate::shell::views::system_overview::output::HealthView {
                ran: h.ran,
                checking: h.checking,
                findings: h.findings.clone(),
                remedy_message: h.remedy_message.clone(),
                checks_open: h.checks_open,
            }
        };

        crate::shell::dom::system_overview::render(container, &output, &health, ctx);
    }
}
