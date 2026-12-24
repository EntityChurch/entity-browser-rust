//! Action dispatch (P6): `process_actions`, the one place a frame's `Action`s
//! are carried out, and the query/count/execute verbs it hands off to.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6), so the
//! fields stay private.

#[cfg(target_arch = "wasm32")]
use super::*;

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    pub(super) fn process_actions(&mut self, actions: Vec<Action>) {
        for action in &actions {
            match action {
                Action::SpawnWindow { type_name, peer_id, target } => {
                    let open = self.window_manager.open_count();
                    let pid = peer_id.as_deref()
                        .unwrap_or(self.peer_manager.primary_peer_id());
                    // Single-instance ("immutable") windows: if enabled and a
                    // window of this type is already open for this peer, focus
                    // it instead of spawning a duplicate.
                    //
                    // ⭐⭐ **…and an AIMED spawn reuses one whatever that setting
                    // says, because an aim is a NAVIGATION.** *Open in Feed*
                    // pressed four times left four Feed windows stacked on each
                    // other, every one of them showing a publisher the person
                    // had already moved on from — so the cost of following a
                    // registry walk was closing the windows it opened behind
                    // you. A control carrying an address is asking for
                    // *somewhere to be shown*, and the window that already shows
                    // that kind of thing is where it belongs; `aim` below is
                    // what re-points it, and it is the same call the singleton
                    // arm has made since it existed.
                    //
                    // The condition is `find_open`'s `(type, peer)`, which is
                    // exactly what the operator asked for — *open it if it is
                    // not already open* — and it is why this is not a policy
                    // about window count: two Feed windows bound to two
                    // different peers stay two windows.
                    let is_aimed = target.is_some();
                    // An aimed open never re-points a window running an app: the
                    // aim replaced the app the person had laid out (`B-248`).
                    let reusable = if is_aimed {
                        self.window_manager.find_aimable(type_name, pid)
                    } else if self.singleton_windows_enabled() {
                        self.window_manager.find_open(type_name, pid)
                    } else {
                        None
                    };
                    if let Some(existing) = reusable {
                        tracing::info!(
                            type_name = %type_name,
                            peer_id = %pid,
                            existing,
                            // Which rule reused it. A log that said only
                            // "focusing existing" could not tell a profile
                            // with singleton windows on from an aimed open
                            // — and only one of them owes the window an
                            // address afterwards.
                            reason = if is_aimed { "aimed" } else { "singleton" },
                            "SpawnWindow: focusing existing"
                        );
                        if self.maximized_window.is_some_and(|m| m != existing) {
                            self.maximized_window = None;
                        }
                        if let Some(dom) = self.dom.as_ref() {
                            dom.show_window(existing, false);
                        }
                        // **Focusing is not opening, and a focused window is
                        // still owed the address.** Singleton mode reuses the
                        // open instance, so a second *Open* click at a
                        // different publisher would otherwise focus a window
                        // still showing the first one — the button doing
                        // nothing, which is the defect `open_target` was
                        // built to fix arriving through the other arm.
                        if let (Some(target), Some(win)) =
                            (target.as_ref(), self.window_manager.get_mut(existing))
                        {
                            let outcome = win.view.aim(target, &self.peer_manager);
                            tracing::info!(
                                window_type = %type_name,
                                window_id = existing,
                                subject_peer = %target.peer(),
                                outcome = outcome.label(),
                                "focused window re-aimed at a target"
                            );
                        }
                        continue;
                    }
                    tracing::info!(type_name = %type_name, peer_id = %pid, open_windows = open, "SpawnWindow");
                    // A maximized window covers the whole viewport, so a window
                    // opened behind it is invisible — the person clicked the
                    // menu and nothing happened (VM design §8). Opening one
                    // restores the surface, the same rule `ShowWindow` follows.
                    self.maximized_window = None;
                    self.window_manager.spawn_at(
                        type_name,
                        pid,
                        target.as_ref(),
                        &self.peer_manager,
                    );
                }
                Action::CloseWindow(id) => {
                    tracing::info!(window_id = id, "CloseWindow");
                    // Clean up per-window state from the tree. Routes
                    // through Peers::dispatch_remove so it works in
                    // both Direct and Worker modes.
                    if let Some(win) = self.window_manager.get(*id) {
                        let pid = win.view.peer_id().to_string();
                        self.peer_manager.dispatch_remove(
                            &pid,
                            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, *id),
                        );
                        self.peer_manager.dispatch_remove(
                            &pid,
                            crate::app_paths::window_results_path(crate::app_paths::APP_ID, &pid, *id),
                        );
                        // D9 §2.B: per-panel selection slot is window-scoped;
                        // remove it on close. The app-aggregate slot stays
                        // (other open panels may still hold it).
                        crate::shell::windowing::selection::clear_panel_selection_on_close(
                            &self.peer_manager,
                            &pid,
                            *id,
                        );
                    }
                    // The state above is gone, so the index must stop
                    // advertising the slot. Live windows leave the index by
                    // closing; this covers the other half — an id inherited
                    // from last session and closed without ever being
                    // re-opened is not reachable through `windows` at all.
                    self.window_manager.forget_retained(*id);
                    // Closing the maximized window pops the surface back to
                    // the base (chrome / site).
                    if self.maximized_window == Some(*id) {
                        self.maximized_window = None;
                    }
                    crate::shell::windowing::window_size::forget_window(*id);
                    self.window_manager.close(*id);
                }
                Action::OpenWindow { type_name } => {
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    // Any open one, whichever peer it is bound to: the person
                    // asked for "File Manager", not for a peer's.
                    let open = self.window_manager.find_open(type_name, &pid).or_else(|| {
                        self.window_manager.windows.iter().find(|w| w.open && w.view.type_name() == *type_name).map(|w| w.id)
                    });
                    match open {
                        Some(existing) => {
                            if self.maximized_window.is_some_and(|m| m != existing) {
                                self.maximized_window = None;
                            }
                            tracing::info!(type_name = %type_name, existing, "OpenWindow: showing the open one");
                            // `true`: the window's primary field takes the
                            // cursor — Apps' search, so Alt+A lands you there
                            // on an open Apps as it does on a new one.
                            if let Some(dom) = self.dom.as_ref() {
                                dom.show_window(existing, true);
                            }
                        }
                        None => {
                            tracing::info!(type_name = %type_name, "OpenWindow: spawning");
                            self.maximized_window = None;
                            self.window_manager.spawn(type_name, &pid, &self.peer_manager);
                        }
                    }
                }
                Action::NoticeOpen { kind, key } => {
                    let sys = self.notices.system().to_string();
                    let record = notices::read_one(&self.peer_manager, &sys, kind, key);
                    notices::delete(&self.peer_manager, &sys, vec![(kind.clone(), key.clone())]);
                    tracing::info!(kind = %kind, key = %key, found = record.is_some(), "NoticeOpen");
                    match record.map(|r| r.opens) {
                        Some(notices::Opens::Chat { peer }) => {
                            let id = self.show_or_spawn(crate::shell::views::chat::TYPE_NAME);
                            if let Some(win) = id.and_then(|id| self.window_manager.get_mut(id)) {
                                let bind = Action::ChatStartWith { window_id: win.id, peer_id: peer };
                                win.view.handle_action(&bind, &self.peer_manager);
                            }
                        }
                        Some(notices::Opens::Window(name)) => {
                            let known = crate::shell::windowing::window_registry::standard_window_types()
                                .into_iter()
                                .find(|t| t.name == name)
                                .map(|t| t.name);
                            match known {
                                Some(type_name) => {
                                    self.show_or_spawn(type_name);
                                }
                                None => tracing::warn!(window = %name, "NoticeOpen: no window of that type"),
                            }
                        }
                        // ⭐ A window aimed at an address (a folder shared with me): the same `aim` an aimed open
                        // makes, on the window `show_or_spawn` finds or opens.
                        Some(notices::Opens::WindowAt { window, at }) => {
                            let known = crate::shell::windowing::window_registry::standard_window_types()
                                .into_iter()
                                .find(|t| t.name == window)
                                .map(|t| t.name);
                            match (known, crate::domain::open_target::parse(&at)) {
                                (Some(type_name), Some(target)) => {
                                    let id = self.show_or_spawn(type_name);
                                    if let Some(win) = id.and_then(|id| self.window_manager.get_mut(id)) {
                                        let outcome = win.view.aim(&target, &self.peer_manager);
                                        tracing::info!(window = %window, at = %at, outcome = outcome.label(), "NoticeOpen: aimed");
                                    }
                                }
                                _ => tracing::warn!(window = %window, at = %at, "NoticeOpen: no window of that type, or no address"),
                            }
                        }
                        Some(notices::Opens::Nothing) | None => {}
                    }
                }
                Action::NoticeClear { kind, key } => {
                    notices::delete(&self.peer_manager, self.notices.system(), vec![(kind.clone(), key.clone())]);
                }
                Action::NoticesClearAll => {
                    notices::clear_all(&self.peer_manager, self.notices.system());
                    #[cfg(target_arch = "wasm32")]
                    crate::adapters::browser::notice_centre::clear_events();
                }
                Action::NoticesAllSeen => {
                    self.notices.opened(&self.peer_manager);
                    self.notices.draw(&self.peer_manager);
                }
                Action::SetNoticePopups(on) => {
                    let sys = self.peer_manager.system_peer_id().to_string();
                    crate::shell::views::settings::model::set_notice_popups(&self.peer_manager, &sys, *on);
                    crate::shell::dom::top_bar_prefs::set_popups(*on);
                }
                Action::SetNoticeBell(key) => {
                    let mode = crate::base::notice_record::BellMode::from_key(key);
                    let sys = self.peer_manager.system_peer_id().to_string();
                    crate::shell::views::settings::model::set_notice_bell(&self.peer_manager, &sys, mode);
                    // Shown now; the 1 Hz settings read agrees once the write is kept.
                    crate::shell::dom::top_bar_prefs::set_bell(mode);
                }
                Action::RevealInEntityTree { path } => {
                    let type_name = crate::shell::views::entity_tree::TYPE_NAME;
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let id = match self.window_manager.find_open(type_name, &pid) {
                        Some(existing) => {
                            if let Some(dom) = self.dom.as_ref() {
                                dom.show_window(existing, false);
                            }
                            Some(existing)
                        }
                        None => self.window_manager.spawn(type_name, &pid, &self.peer_manager),
                    };
                    if self.maximized_window.is_some_and(|m| Some(m) != id) {
                        self.maximized_window = None;
                    }
                    tracing::info!(path = %path, window = ?id, "RevealInEntityTree");
                    // The same per-window Navigate a click in the tree raises, so
                    // selection publishing and the hydration witness see an
                    // ordinary move, not a second way to select.
                    if let Some(win) = id.and_then(|id| self.window_manager.get_mut(id)) {
                        win.view.handle_action(&Action::Navigate(win.id, path.clone()), &self.peer_manager);
                    }
                }
                Action::ShowWindow(id) => {
                    // A maximized window covers everything else, so showing a
                    // different one restores it first (a pure CSS reconcile, no
                    // rebuild — see ToggleMaximizeWindow). Showing the maximized
                    // window itself leaves it maximized.
                    if self.maximized_window.is_some_and(|m| m != *id) {
                        self.maximized_window = None;
                    }
                    tracing::info!(window_id = id, "Action::ShowWindow");
                    if let Some(dom) = self.dom.as_ref() {
                        dom.show_window(*id, false);
                    }
                }
                Action::PaletteRun { line } => self.palette_run(line),
                Action::PaletteOpened => self.palette_read_composition(),
                Action::OpenInShell { line } => {
                    if let Some(line) = line {
                        crate::shell::views::shell::model::ShellModel::zero(&self.peer_manager).offer_line(line);
                    }
                    let shown = crate::shell::views::shell::default_session_window()
                        .filter(|id| self.window_manager.windows.iter().any(|w| w.open && w.id == *id));
                    tracing::info!(offered = line.is_some(), shown = ?shown, "OpenInShell");
                    match shown {
                        Some(id) => {
                            if let Some(dom) = self.dom.as_ref() {
                                dom.show_window(id, false);
                            }
                            if self.maximized_window.is_some_and(|m| m != id) {
                                self.maximized_window = None;
                            }
                        }
                        // No Shell shows it: a new one takes it (`ShellWindow::window_type`).
                        None => {
                            let pid = self.peer_manager.primary_peer_id().to_string();
                            self.window_manager.spawn(crate::shell::views::shell::TYPE_NAME, &pid, &self.peer_manager);
                            self.maximized_window = None;
                        }
                    }
                }
                Action::StepWindow { forward } => {
                    let Some(dom) = self.dom.as_ref() else { continue };
                    let from = dom.current_window();
                    let Some(to) = crate::shell::keyboard::step(&dom.step_order(), from, *forward) else {
                        tracing::info!(forward, "StepWindow: no window to step to");
                        continue;
                    };
                    tracing::info!(from = ?from, to, forward, "StepWindow");
                    if self.maximized_window.is_some_and(|m| m != to) {
                        self.maximized_window = None;
                    }
                    if let Some(dom) = self.dom.as_ref() {
                        dom.show_window(to, false);
                    }
                }
                Action::SetWindowSize(id, pref) => {
                    let Some(win) = self.window_manager.get(*id) else {
                        crate::shell::windowing::window_size::clear_live(*id);
                        continue;
                    };
                    let key = crate::shell::windowing::window_size::size_key(
                        win.view.type_name(),
                        win.view.running_app_key().as_deref(),
                    );
                    let map = crate::shell::windowing::window_size::set_pref(&key, *pref);
                    // The grip kept its live size until now, so no frame drew the old one.
                    crate::shell::windowing::window_size::clear_live(*id);
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let path = crate::app_paths::settings_path(
                        crate::app_paths::APP_ID,
                        &pid,
                        crate::shell::windowing::window_size::SIZES_SUFFIX,
                    );
                    self.peer_manager.seed_write(&pid, path, crate::shell::windowing::window_size::encode(&map));
                    tracing::info!(window_id = id, key = %key, pref = ?pref, "window size remembered");
                }
                // The row's axis. ⚠ The same entity and the same path as the
                // height above — one row per size key, two fields — so the two
                // writers cannot disagree about where a window's size lives.
                Action::SetWindowWidth(id, px) => {
                    let Some(win) = self.window_manager.get(*id) else {
                        crate::shell::windowing::window_size::clear_live_width(*id);
                        continue;
                    };
                    let key = crate::shell::windowing::window_size::size_key(
                        win.view.type_name(),
                        win.view.running_app_key().as_deref(),
                    );
                    let map = crate::shell::windowing::window_size::set_width(&key, *px);
                    crate::shell::windowing::window_size::clear_live_width(*id);
                    let pid = self.peer_manager.primary_peer_id().to_string();
                    let path = crate::app_paths::settings_path(
                        crate::app_paths::APP_ID,
                        &pid,
                        crate::shell::windowing::window_size::SIZES_SUFFIX,
                    );
                    self.peer_manager.seed_write(&pid, path, crate::shell::windowing::window_size::encode(&map));
                    tracing::info!(window_id = id, key = %key, width = ?px, "window width remembered");
                }
                Action::SetTilePreset(preset) => {
                    // ⚠ The SYSTEM peer, matching the reader (`tile_preset()`)
                    // and `windowing_mode()`. The settings entity is one per
                    // profile and the system peer is where it lives; writing it
                    // to the primary peer instead would store a value nothing
                    // ever reads back.
                    let sys = self.peer_manager.system_peer_id().to_string();
                    crate::shell::views::settings::model::set_tile_preset(
                        &self.peer_manager,
                        &sys,
                        preset.key(),
                    );
                    tracing::info!(preset = preset.key(), "Action::SetTilePreset");
                }
                Action::ResetWindowLayout => self.reset_window_layout(),
                Action::ToggleMaximizeWindow(id) => {
                    // One-deep (reframe §4-B decision #3): maximizing replaces
                    // any prior maximized window; toggling the current one
                    // restores it. The `.maximized` class AND the header glyph
                    // are reconciled per-frame from `maximized_window` in the
                    // DOM renderer — we deliberately do NOT mark the affected
                    // windows dirty here. A section rebuild tears down live
                    // DOM-side state the tree can't reconstruct (the Games/Apps
                    // sandboxed iframe resets its running app), so the surface
                    // toggle must be a pure CSS/glyph reconcile, not a rebuild.
                    let prev = self.maximized_window;
                    self.maximized_window =
                        if prev == Some(*id) { None } else { Some(*id) };
                    tracing::info!(
                        window_id = id,
                        maximized = ?self.maximized_window,
                        "Action::ToggleMaximizeWindow"
                    );
                }
                Action::Navigate(id, _)
                | Action::NavigateUp(id)
                | Action::EntityTreeToggleExpand(id, _)
                | Action::SetSelectionSource(id, _)
                | Action::ShellClear(id) => {
                    if let Some(win) = self.window_manager.get_mut(*id) {
                        win.view.handle_action(action, &self.peer_manager);
                    }
                }
                Action::ShellSubmit { window_id, .. }
                | Action::ShellTabComplete { window_id, .. }
                | Action::ShellHistoryPrev { window_id, .. }
                | Action::ShellHistoryNext { window_id, .. }
                | Action::ShellTail { window_id, .. }
                | Action::ChatSend { window_id, .. }
                | Action::ChatStartWith { window_id, .. }
                | Action::ChatLeave { window_id, .. }
                | Action::ChatShareAgain { window_id, .. } => {
                    match self.window_manager.get_mut(*window_id) {
                        Some(win) => win.view.handle_action(action, &self.peer_manager),
                        // A dropped action here is a **submitted command that
                        // vanished** — the user pressed Enter, the DOM closure
                        // fired, and nothing happened. Silently, because the
                        // window this action names is gone or was never in the
                        // manager (a closure captures `ctx.window_id` at render
                        // time). That is indistinguishable by eye from a frozen
                        // app, and it cost most of a session's debugging with no
                        // log line to point at it. D13: say it.
                        None => tracing::warn!(
                            window_id = *window_id,
                            action = ?std::mem::discriminant(action),
                            open_windows = self.window_manager.open_count(),
                            "action DROPPED — no such window; a submitted command \
                             was silently discarded"
                        ),
                    }
                }
                Action::WindowEvent { window_id, .. }
                | Action::SiteNavigate { window_id, .. }
                | Action::SiteBack { window_id }
                | Action::SiteOpen { window_id, .. }
                | Action::SiteBookmarkToggle { window_id, .. }
                | Action::SiteKeepToggle { window_id, .. }
                | Action::SiteRailFilter { window_id, .. } => {
                    if let Some(win) = self.window_manager.get_mut(*window_id) {
                        win.view.handle_action(action, &self.peer_manager);
                    }
                }
                Action::ToggleSiteMode => {
                    let pid = self.peer_manager.system_peer_id().to_string();
                    // Honor lockdown: a `locked` deployment (strict-site) has no
                    // chrome↔site toggle, so refuse the exit — the user can't be
                    // stranded in chrome with no way back (BUG-1). The overlay
                    // already hides the "Exit Site" control when locked; this
                    // guards every OTHER dispatch path (status-bar toggle, a
                    // future palette command, a stale `?site=` boot). This is
                    // what makes `locked` actually gate behavior, closing the
                    // §4-C "held seam, no behavior gates on it yet" gap.
                    // `?chrome=1` (the operator escape) unlocks the toggle for
                    // this session, so an escaping operator can also dip back
                    // INTO the site if they want — without it, the lock would
                    // refuse the toggle in both directions.
                    if !self.site.chrome_override()
                        && crate::shell::session_config::read(&self.peer_manager, &pid)
                            .site_mode
                            .locked
                    {
                        tracing::warn!(
                            "Action::ToggleSiteMode ignored — site mode is locked (strict-site)"
                        );
                        continue;
                    }
                    // An explicit toggle (the "Exit Site" button or the
                    // status-bar toggle) RELEASES any ephemeral `?site=`
                    // deep-link override: the override seeds only the INITIAL
                    // surface, and the user's action must win afterward — else
                    // `SiteSurface::apply` keeps ORing it back on and Exit Site
                    // can't exit (the bug after a `?site=` boot).
                    self.site.release_deeplink();
                    // Set `active` to the negation of what's actually VISIBLE
                    // now (the last applied surface), NOT a blind flip of the
                    // persisted flag: the deep-link override (or a just-changed
                    // boot surface) can desync the persisted value from the
                    // visible surface, so a blind toggle would no-op or invert
                    // wrong. `SiteSurface::apply` at frame end reflects it.
                    let visible = self.site.showing_site();
                    let active =
                        crate::shell::session_config::set_active(&self.peer_manager, &pid, !visible);
                    tracing::info!(active, "Action::ToggleSiteMode");
                }
                Action::SiteOverlayNavigate { target } => {
                    // The overlay is a distinct surface (no window_id) —
                    // route to the overlay's model. WASM-only (the overlay
                    // is DOM-side); a no-op elsewhere.
                    #[cfg(target_arch = "wasm32")]
                    if let Some(overlay) = self.site.overlay.as_ref() {
                        overlay.navigate(target, &self.peer_manager);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    let _ = target;
                }
                Action::FollowPageLink { window_id, href } => {
                    self.follow_page_link(*window_id, href);
                }
                Action::SiteOverlayBack => {
                    #[cfg(target_arch = "wasm32")]
                    if let Some(overlay) = self.site.overlay.as_ref() {
                        overlay.back(&self.peer_manager);
                    }
                }
                Action::ConnectPeer { peer_id, addr, expect } => {
                    tracing::info!(peer_id = %peer_id, addr = %addr, expect = ?expect, "Action::ConnectPeer received");
                    self.handle_connect_peer(peer_id.clone(), addr.clone(), expect.clone());
                }
                // Reconnect to a peer with no address — one reached by meeting
                // and WebRTC. Opens its two-minute window (`reach_window`,
                // B-272) and puts this side at the pair's mailbox for it.
                Action::ReachPeer { local, remote, fresh } => {
                    tracing::info!(remote = %remote, fresh, "Action::ReachPeer");
                    if *fresh {
                        // A connected row asked for a NEW link: evict, then reach.
                        crate::adapters::connectivity::reach_window::reach_fresh(&self.peer_manager, local, remote);
                    } else {
                        crate::adapters::connectivity::reach_window::arm(remote);
                    }
                    crate::adapters::connectivity::reach_keeper::global().want(local, remote);
                }
                Action::ForgetConnection { remote_pid } => {
                    tracing::info!(remote_pid = %remote_pid, "Action::ForgetConnection");
                    // Drop the remembered row so a dead backend stops cluttering
                    // the known-devices list; the kernel liveness surface deletes
                    // on its own convergence (the read-model needs no app write).
                    self.writers.connections.remove(remote_pid);
                    // And stop managing it: a computer this page once managed stays on
                    // `managed_peers` (read every few seconds, its failure shown under Requests)
                    // until its observation goes, and nothing else removes it while it is gone
                    // (operator 12-22: a dead desktop's *Couldn't read…* that never went away).
                    self.writers.backend_auth.forget(remote_pid);
                    // Drop the published route too, or Forget doesn't forget:
                    // the registry row goes while a durable transport profile
                    // keeps telling the ladder how to dial the peer the user
                    // just dismissed. Swept across every local peer, since any
                    // of them may have published one.
                    let swept = self.peer_manager.forget_routes_to(remote_pid);
                    tracing::debug!(remote_pid = %remote_pid, local_peers = swept, "forgetting published routes");
                    // And stop *being reachable to* them, which is the half a
                    // route sweep cannot cover. `reach_keeper` intent is this
                    // peer form's substitute for a listening socket, and it
                    // never gives up by design — so without this the user
                    // dismisses a peer and we keep standing at the rendezvous
                    // for it forever, dispatching a probe every ~30s at
                    // somebody they told us to forget. Same rule as the route
                    // above, one direction over: teardown travels with it.
                    let dropped = crate::adapters::connectivity::reach_keeper::global().forget_remote(remote_pid);
                    crate::adapters::connectivity::reach_window::forget(remote_pid);
                    tracing::debug!(remote_pid = %remote_pid, intents = dropped, "withdrawing reach intent");
                    // Drop any in-memory dial transient — a forgotten peer must
                    // not linger as "Connecting…"/Offline in the link chip.
                    self.attempts.dial_markers.clear(remote_pid);
                }
                Action::CreatePeerWithMode { label, mode } => {
                    // Entry marker — the downstream "Created frontend
                    // peer …" / "spawning worker for new peer …" lines
                    // already carry mode + peer_id, so keep this at
                    // debug to cut info-level noise.
                    tracing::debug!(label = ?label, mode = %mode.label(), "Action::CreatePeerWithMode");
                    // 1a+1b gate (MAP §10): refuse on a non-durable / secondary
                    // tab (S-1 vault multi-writer + L-2 silent-loss) or a
                    // capability-disabled deployment (L-3). The hard backstop —
                    // it runs BEFORE any vault write, regardless of which surface
                    // (Peers window, shell verb) issued the action. Silence is
                    // the enemy (D13): a refused create is logged loud, written
                    // to the Event Log, and surfaced as a transient banner.
                    if let Some(reason_key) = self.peer_create_refusal() {
                        // `reason_key` is an i18n key — the log keeps the stable
                        // identifier, the user-facing banner gets the resolved text.
                        tracing::warn!(
                            reason = reason_key,
                            mode = %mode.label(),
                            "CreatePeerWithMode REFUSED — no peer created, no vault write"
                        );
                        let reason = crate::i18n::t(reason_key, &[]);
                        self.writers.event_log
                            .log(crate::i18n::t("peercreate.log", &[("reason", &reason)]));
                        #[cfg(target_arch = "wasm32")]
                        crate::adapters::storage::storage_durability::show_action_refused(&reason);
                    } else {
                        match mode {
                            crate::base::peer_mode::PeerMode::Frontend => {
                                // Hosted on the primary SDK. Direct primary:
                                // synchronous. Worker primary: async round-trip.
                                #[cfg(target_arch = "wasm32")]
                                self.create_frontend_peer(label.clone());
                            }
                            crate::base::peer_mode::PeerMode::FrontendIdb => {
                                // Durable this-tab peer: async IDB build off the
                                // frame loop, then inserted on a later frame.
                                #[cfg(target_arch = "wasm32")]
                                self.create_frontend_idb_peer(label.clone());
                            }
                            crate::base::peer_mode::PeerMode::BackendMemory
                            | crate::base::peer_mode::PeerMode::BackendOpfs => {
                                #[cfg(target_arch = "wasm32")]
                                {
                                    self.handle_create_worker_peer_in_new_sdk(
                                        label.clone(),
                                        *mode,
                                    );
                                }
                            }
                        }
                    }
                }
                Action::CreateBackendPeer { label } => {
                    tracing::info!(label = ?label, "Action::CreateBackendPeer");
                    self.handle_create_backend_peer(label.clone());
                }
                Action::StartBackendPeer(peer_id) => {
                    tracing::info!(peer_id = %peer_id, "Action::StartBackendPeer");
                    self.handle_start_backend_peer(peer_id.clone());
                }
                Action::StopBackendPeer(peer_id) => {
                    tracing::info!(peer_id = %peer_id, "Action::StopBackendPeer");
                    self.handle_stop_backend_peer(peer_id.clone());
                }
                Action::RenamePeer { peer_id, label } => {
                    tracing::info!(peer_id = %peer_id, label = ?label, "Action::RenamePeer");
                    match self.peer_manager.set_peer_label(peer_id, label.clone()) {
                        Ok(()) => {
                            let disp = label.as_deref().unwrap_or("(unlabeled)");
                            self.writers.event_log.log(format!(
                                "Renamed peer {} → \"{}\"",
                                &peer_id[..12.min(peer_id.len())],
                                disp,
                            ));
                            // The label-bearing palette signature includes
                            // metadata; rebuilds will pick up the new
                            // label on the next render (palette rebuilds
                            // when its signature changes).
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "RenamePeer failed");
                            self.writers.event_log
                                .log(format!("RenamePeer failed: {}", e));
                        }
                    }
                }
                Action::DeletePeer(peer_id) => {
                    // Close windows bound to this peer.
                    let to_close: Vec<_> = self.window_manager.windows.iter()
                        .filter(|w| w.open && w.view.peer_id() == peer_id)
                        .map(|w| w.id)
                        .collect();
                    for id in &to_close {
                        // F-BOOT-3: closing the maximized window via the delete
                        // path must also pop the surface back to base — mirror
                        // the CloseWindow guard, else maximized_window dangles to
                        // a torn-down id.
                        if self.maximized_window == Some(*id) {
                            self.maximized_window = None;
                        }
                        self.window_manager.close(*id);
                    }
                    // Check if this is a backend peer — needs Tauri IPC to stop it.
                    let is_backend = crate::adapters::desktop::peer_display::PeerDisplay::classify(
                        &self.peer_manager, peer_id,
                    ) == crate::adapters::desktop::peer_display::PeerDisplay::Remote;
                    if is_backend {
                        self.handle_delete_backend_peer(peer_id.clone());
                    }

                    // Persistence cleanup is **synchronous on delete-
                    // initiation** (restores pre-§4.5 behaviour):
                    //  - OPFS-dir mark: a deferred-to-next-boot cleanup
                    //    queue marker (the dedicated worker still holds
                    //    OPFS sync handles); not transactional state.
                    //  - keypair (`entity_peers`) removal: must be
                    //    synchronous so a reload during the async
                    //    worker-delete window cannot resurrect the peer
                    //    from a stale localStorage entry.
                    // §4.5's "defer keypair to post-confirm" was
                    // premised on a *panic* mid-delete tearing state —
                    // §4.1a removed that panic (uniform delete, no
                    // twin), so deferral is moot AND introduces a
                    // reload-resurrection race. Sub-item withdrawn;
                    // see review §8.6.
                    // Which peers need LOCAL persistence cleanup here?
                    // Every locally-persisted peer: browser frontend
                    // AND browser worker-hosted backend (Memory/OPFS).
                    // Only Tauri-IPC native backend peers skip it —
                    // Tauri owns their on-disk persistence.
                    //
                    // This used to be gated on `!is_backend`, which
                    // *relied on* backend peers being misclassified as
                    // frontend (so they fell here). With classification
                    // fixed, browser backend peers correctly read as
                    // backend and would otherwise route only to the
                    // Tauri-only `handle_delete_backend_peer` (a no-op
                    // in the browser) — losing both the OPFS tombstone
                    // and the keypair removal (a reload-resurrection
                    // bug). Gate on the Tauri-IPC case instead.
                    #[cfg(target_arch = "wasm32")]
                    {
                        let tauri_ipc_backend =
                            is_backend && crate::adapters::desktop::tauri_ipc::is_tauri();
                        if !tauri_ipc_backend {
                            let deleted_mode = crate::adapters::storage::persistence::load_all_peer_entries()
                                .iter()
                                .find(|e| e.persisted.keypair.peer_id().to_string() == *peer_id)
                                .map(|e| e.mode);
                            if deleted_mode == Some(crate::base::peer_mode::PeerMode::BackendOpfs) {
                                crate::adapters::storage::persistence::mark_opfs_for_cleanup(peer_id);
                            }
                            // A durable this-tab (frontend-idb) peer owns its own
                            // entity-peer-{id} IndexedDB database — tombstone it for
                            // boot-time destruction so a deleted peer doesn't orphan
                            // its store (D9: add → paired remove).
                            if deleted_mode == Some(crate::base::peer_mode::PeerMode::FrontendIdb) {
                                crate::adapters::storage::persistence::mark_idb_for_cleanup(peer_id);
                            }
                            crate::adapters::storage::persistence::delete_peer(peer_id);
                            // Roster dual-write (Brick 3): remove from the
                            // authoritative roster on the SYSTEM peer,
                            // synchronously + unconditionally ahead of the async
                            // SDK teardown (model invariant 3), keyed on the same
                            // derived id `delete_peer` matches. Checkpoint-flush
                            // on the IDB arm so the removal survives an immediate
                            // reload (the BUG-A durability contract). Tauri-IPC
                            // backends are never in the roster (not set-A
                            // writers), so this stays inside `!tauri_ipc_backend`.
                            if let Some(h) = self.peer_manager.primary_dispatch_handle() {
                                crate::shell::windowing::roster::remove_entry(
                                    &h,
                                    self.peer_manager.system_peer_id(),
                                    peer_id,
                                );
                                if let Some(keep) = self.peer_manager.keep_unscoped() {
                                    wasm_bindgen_futures::spawn_local(async move {
                                        if let Err(e) = keep.await {
                                            tracing::warn!(error = %e, "roster delete keep failed");
                                        }
                                    });
                                }
                            }
                        }
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if !is_backend {
                            crate::adapters::storage::persistence::delete_peer(peer_id);
                        }
                    }

                    // Reactive self-heal: the startup config can't reference a
                    // peer that no longer exists. If this peer was the boot
                    // target (a `Window` on it, or `home_site` on it), reset
                    // that reference so the next boot is predictable — the
                    // Settings config subscription re-renders the control too.
                    // The boot-time validation in `boot_load` is the backstop;
                    // this keeps the durable state honest (handoff §4).
                    {
                        let system_pid = self.peer_manager.system_peer_id().to_string();
                        if crate::shell::session_config::repair_for_deleted_peer(
                            &self.peer_manager,
                            &system_pid,
                            peer_id,
                        ) {
                            tracing::info!(
                                peer_id = %peer_id,
                                "delete: repaired startup config referencing the deleted peer"
                            );
                        }
                    }

                    // §4.1a: ONE uniform call. No `peer_host_is_worker`
                    // band-aid, no caller-side Direct/Worker arm choice
                    // — `delete_peer` routes per target peer and
                    // returns a detached future (Direct already-ready,
                    // Worker awaits the proxy). Closes the delete-bug
                    // arc; the band-aid is gone.
                    let delete_future = self.peer_manager.delete_peer(peer_id);
                    let event_log = self.writers.event_log.clone();
                    #[cfg(target_arch = "wasm32")]
                    let xworker_broker = self.hosting.xworker_broker.clone();
                    let pid = peer_id.clone();
                    let task = async move {
                        match delete_future.await {
                            Ok(true) => {
                                tracing::info!(peer_id = %pid, "Deleted peer");
                                event_log.log(format!(
                                    "Deleted peer {}",
                                    &pid[..12.min(pid.len())]
                                ));
                                // Drop the broker route for this peer so
                                // `xworker://<pid>` from sibling Workers
                                // resolves to ChannelDenied rather than
                                // dispatching to a dead Worker. If the
                                // Worker hosted only this peer, its
                                // control port is now fully unrooted on
                                // the broker side.
                                #[cfg(target_arch = "wasm32")]
                                {
                                    let _ = xworker_broker.unregister_peer(&pid);
                                }
                            }
                            Ok(false) => {
                                tracing::warn!(peer_id = %pid, "Cannot delete peer (primary or not found)");
                                event_log.log(format!(
                                    "Cannot delete peer {} (primary or unknown)",
                                    &pid[..12.min(pid.len())]
                                ));
                            }
                            Err(e) => {
                                tracing::warn!(peer_id = %pid, error = %e, "delete peer failed");
                                event_log.log(format!("Delete peer failed: {e}"));
                            }
                        }
                    };
                    wasm_bindgen_futures::spawn_local(task);
                }
                Action::ClearEventLog => {
                    self.writers.event_log.clear();
                }
                Action::Execute { peer_id, handler_uri, operation, resource, params } => {
                    tracing::info!(peer = %peer_id, uri = %handler_uri, op = %operation, resource = ?resource, "Action::Execute");
                    self.handle_execute(peer_id.clone(), handler_uri.clone(), operation.clone(), resource.clone(), params.clone());
                }
                Action::PullFile { peer_id, target, plan, keep } => {
                    tracing::info!(peer = %peer_id, target = %target, plan = ?plan, keep, "Action::PullFile");
                    self.handle_pull_file(peer_id.clone(), target.clone(), plan.clone(), *keep);
                }
                Action::UploadFile { peer_id, handler_uri, path, bytes, window_id } => {
                    tracing::info!(peer = %peer_id, uri = %handler_uri, path = %path, len = bytes.len(), "Action::UploadFile");
                    self.handle_upload_file(peer_id.clone(), handler_uri.clone(), path.clone(), bytes.clone(), *window_id);
                }
                Action::OfferFile { peer_id, filename, bytes } => {
                    tracing::info!(peer = %peer_id, file = %filename, len = bytes.len(), "Action::OfferFile");
                    self.handle_offer_file(peer_id.clone(), filename.clone(), bytes.clone());
                }
                Action::WithdrawOffer { peer_id, offer_id, filename } => {
                    tracing::info!(peer = %peer_id, offer = %offer_id, "Action::WithdrawOffer");
                    self.handle_withdraw_offer(peer_id.clone(), offer_id.clone(), filename.clone());
                }
                Action::SaveOwnOffer { peer_id, offer_id, filename } => {
                    tracing::info!(peer = %peer_id, offer = %offer_id, "Action::SaveOwnOffer");
                    self.handle_save_own_offer(peer_id.clone(), offer_id.clone(), filename.clone(), None);
                }
                Action::SaveKeptFile { peer_id, file_id, filename, store } => {
                    tracing::info!(peer = %peer_id, file = %file_id, store = ?store, "Action::SaveKeptFile");
                    self.handle_save_own_offer(peer_id.clone(), file_id.clone(), filename.clone(), Some(store.clone()));
                }
                Action::OfferKeptFile { peer_id, file_id, filename, store } => {
                    tracing::info!(peer = %peer_id, file = %file_id, store = ?store, "Action::OfferKeptFile");
                    self.handle_offer_kept_file(peer_id.clone(), file_id.clone(), filename.clone(), store.clone());
                }
                Action::Query { peer_id, expression } => {
                    tracing::info!(peer = %peer_id, expr_type = %expression.entity_type, "Action::Query");
                    self.handle_query(peer_id.clone(), expression.clone());
                }
                Action::Count { peer_id, expression } => {
                    tracing::info!(peer = %peer_id, expr_type = %expression.entity_type, "Action::Count");
                    self.handle_count(peer_id.clone(), expression.clone());
                }
            }
        }
        self.window_manager.gc_closed();
    }

    /// Run an L1 query via the typed SDK helper and log the result.
    /// Replaces the generic `Action::Execute("system/query", "find", ...)`
    /// path for `find` operations so we get structured matches in the log
    /// instead of opaque envelope text.
    /// Show the open window of `type_name` (any peer's), or open one on the primary peer — the person asked for the
    /// place, not for a peer's (the same rule as `OpenWindow`). The window's id, for an action aimed at it.
    fn show_or_spawn(&mut self, type_name: &'static str) -> Option<crate::shell::windowing::window::WindowId> {
        let pid = self.peer_manager.primary_peer_id().to_string();
        let open = self.window_manager.find_open(type_name, &pid).or_else(|| {
            self.window_manager.windows.iter().find(|w| w.open && w.view.type_name() == type_name).map(|w| w.id)
        });
        let id = match open {
            Some(existing) => {
                if let Some(dom) = self.dom.as_ref() {
                    dom.show_window(existing, false);
                }
                Some(existing)
            }
            None => self.window_manager.spawn(type_name, &pid, &self.peer_manager),
        };
        if self.maximized_window.is_some_and(|m| Some(m) != id) {
            self.maximized_window = None;
        }
        id
    }

    fn handle_query(&self, pid: String, expression: entity_entity::Entity) {
        let log = self.writers.event_log.clone();

        log.log("→ system/query find".to_string());

        let fut = self.peer_manager.query(&pid, expression);
        let task = async move {
            match fut.await {
                Ok(results) => {
                    let cursor_note = if let Some(c) = &results.cursor {
                        format!(" cursor={}", c)
                    } else {
                        String::new()
                    };
                    log.log(format!(
                        "← system/query find → {} match(es), total={}, has_more={}{}", // i18n-ignore — console diagnostic (dev log surface)
                        results.matches.len(),
                        results.total,
                        results.has_more,
                        cursor_note,
                    ));
                    for m in results.matches.iter().take(20) {
                        let included_note = if m.entity.is_some() { " [+entity]" } else { "" };
                        log.log(format!("    {} ({}){}", m.path, m.entity_type, included_note));
                    }
                    if results.matches.len() > 20 {
                        log.log(format!("    ... ({} more)", results.matches.len() - 20));
                    }
                }
                Err(e) => {
                    let msg = format!("✗ system/query find → {}", e); // i18n-ignore — console diagnostic (dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        };

        wasm_bindgen_futures::spawn_local(task);
    }

    /// Run an L1 count via the arm-aware `Peers` method and log it.
    fn handle_count(&self, pid: String, expression: entity_entity::Entity) {
        let log = self.writers.event_log.clone();

        log.log("→ system/query count".to_string());

        let fut = self.peer_manager.count(&pid, expression);
        let task = async move {
            match fut.await {
                Ok(n) => log.log(format!("← system/query count → {}", n)), // i18n-ignore — console diagnostic (dev log surface)
                Err(e) => {
                    let msg = format!("✗ system/query count → {}", e); // i18n-ignore — console diagnostic (dev log surface)
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        };

        wasm_bindgen_futures::spawn_local(task);
    }

    /// Execute a handler operation via the local primary peer.
    /// handler_uri encodes the target: "system/tree" (local) or
    /// "entity://{remote_pid}/system/tree" (remote, routed via connection pool).
    fn handle_execute(&self, pid: String, handler_uri: String, operation: String, resource: Option<String>, custom_params: Option<entity_entity::Entity>) {
        let log = self.writers.event_log.clone();

        log.log(format!(
            "→ {} {} {}",
            handler_uri, operation, resource.as_deref().unwrap_or("")
        ));

        let uri_for_log = handler_uri.clone();
        let op_for_log = operation.clone();
        // `ops::execute` self-heals a remote 403 / dead pooled connection
        // (evict + reconnect + retry once) — every dispatch chokepoints there.
        let fut = crate::adapters::entity::ops::execute(&self.peer_manager, crate::adapters::entity::ops::ExecuteRequest {
            peer_id: pid,
            handler_uri,
            operation,
            params: custom_params,
            resource,
        });
        wasm_bindgen_futures::spawn_local(async move {
            match fut.await {
                Ok(resp) => {
                    let msg = format!("← {} {} → {}", uri_for_log, op_for_log, resp.summary);
                    tracing::info!("{}", msg);
                    log.log(msg);
                }
                Err(e) => {
                    let msg = format!("✗ {} {} → {}", uri_for_log, op_for_log, e);
                    tracing::error!("{}", msg);
                    log.log(msg);
                }
            }
        });
    }
}
