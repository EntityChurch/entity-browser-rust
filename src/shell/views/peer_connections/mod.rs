//! **Connections** (`REFERENCE-CONNECTIONS-UI` §3) — one list of the peers you
//! have met, in groups (Requests · This device · Known peers · Not named yet · Connected to this desktop before), with
//! Connect, Meet and the folded Setup beneath. The type key stays
//! `"Peer Connections"`, because saved layouts name it; the title is the
//! catalog's.

pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use model::{FindPeers, PeerConnectionsModel};

use crate::adapters::entity::window_watch::WindowWatch;

/// The window's identity key — kept from before the rename, because saved
/// layouts name it. Display goes through `window.peer_connections`.
pub const TYPE_NAME: &str = "Peer Connections"; // i18n-ignore — identity key

pub struct PeerConnectionsWindow {
    window_id: WindowId,
    peer_id: String,
    model: PeerConnectionsModel,
    watch: WindowWatch,
    /// The peer rosters' counter at the last repaint (`peer_rosters::generation`): a roster that lands writes no
    /// tree, so the tick repaints on this moving.
    rosters_seen: u64,
}

impl PeerConnectionsWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = PeerConnectionsModel::new(window_id, peer_id.clone());
        Self {
            window_id,
            peer_id,
            model,
            watch: WindowWatch::new(),
            rosters_seen: 0,
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Peer Connections", // i18n-ignore — identity key; display via window.peer_connections
            scope: crate::shell::windowing::window::WindowScope::Peer,
            create: |id, peer_id, pm| {
                let mut window = PeerConnectionsWindow::new(id, peer_id.to_string());
                window.model.initialize(pm);
                let sys_pid = pm.system_peer_id().to_string();
                // Window state on the bound peer.
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::window_state_path(crate::app_paths::APP_ID, &window.peer_id, window.window_id),
                );
                // Tree-backed inputs all live on the system peer.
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
                // `render_output` reads `read_connections`, which joins the
                // sibling `authz` mirror — so watch it too, or an authorize
                // write wouldn't wake this window in the Worker arm (§4,
                // `feedback_worker_cache_get_needs_subscription`).
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::authz_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // (Device authorizations moved to the System Backend window,
                // Direction A — the backend-auth mirror is watched there now.)
                // Wake on roster changes via the tree-backed registry
                // instead of the content-free signal.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::peers_registry_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // The connector registry + its selection, both on the system
                // peer. Without these the Worker-arm cache mirror never carries
                // this prefix and the section renders permanently empty for a
                // registry that is perfectly well populated — the same rule the
                // route/authz watches above exist for.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connectors_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connector_selection_path(crate::app_paths::APP_ID, &sys_pid),
                );
                // The KERNEL liveness surface the known-device rows render from
                // — the authoritative read-model. See the helper for why the
                // subscription is load-bearing and why it is every vantage.
                crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut window.watch);
                // ⛔ D27 — the Requests and the labels read three more prefixes on
                // the system peer: the desktop's mirror of who is connected, the
                // names the person gave, and who they ignored. Unwatched, the
                // Worker arm reads each cold: no requests, short ids for named
                // peers, and an ignored request back on screen.
                for prefix in [
                    crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys_pid),
                    crate::app_paths::peer_names_prefix(crate::app_paths::APP_ID, &sys_pid),
                    crate::app_paths::ignored_peers_prefix(crate::app_paths::APP_ID, &sys_pid),
                ] {
                    pm.watch_prefix(&mut window.watch, &sys_pid, prefix);
                }
                Box::new(window)
            },
        }
    }
}

impl PeerConnectionsWindow {
    /// Publish (or clear) the connector notice and repaint. `None` clears.
    fn set_connector_notice(&self, notice: Option<(String, bool)>) {
        if let Ok(mut slot) = self.model.connector_notice_handle().lock() {
            *slot = notice.map(|(text, is_error)| {
                crate::shell::views::peer_connections::output::ConnectorNotice { text, is_error }
            });
        }
        // A notice that changes no tree state still has to reach the screen —
        // nothing else will dirty this window for it.
        self.watch.mark_dirty();
    }

    /// Publish the Add's outcome, beside the Add form, and repaint.
    fn set_add_notice(&self, text: String, is_error: bool) {
        if let Ok(mut slot) = self.model.add_notice_handle().lock() {
            *slot = Some(crate::shell::views::peer_connections::output::ConnectorNotice { text, is_error });
        }
        self.watch.mark_dirty();
    }

    /// **Add a rendezvous node from what the form collected.**
    ///
    /// The add is asynchronous now — the node's peer-id comes from dialing it
    /// ([`crate::adapters::connectivity::connectors::add_connector_by_address`]) — so this owes the user
    /// three things it did not before:
    ///
    /// 1. Anything wrong *offline* is reported instantly, from the synchronous
    ///    half. A bad reflector URI must not cost a connection timeout and then
    ///    be reported as if the node were down.
    /// 2. An in-flight state, because a press that goes quiet for the length of
    ///    a dial is indistinguishable from a dead button — the failure this
    ///    window has now fixed for Connect, Check and Meet.
    /// 3. A success line. The old sync add said nothing on success and got away
    ///    with it because the row appeared in the same frame; the row now
    ///    appears seconds later, and silence in between is not an answer.
    fn add_node(&self, peers: &Peers, draft: crate::adapters::connectivity::connectors::ConnectorDraft) {
        let sys = peers.system_peer_id().to_string();
        let addr = draft.node_addr.trim().to_string();
        let fut = match crate::adapters::connectivity::connectors::add_connector_by_address(peers, &sys, &draft) {
            Ok(fut) => fut,
            // A refusal (no address, a malformed reflector, a half-configured
            // relay, an unusable expectation) must be sayable — otherwise Add is
            // a dead button.
            Err(e) => return self.set_add_notice(e, true),
        };
        self.set_add_notice(crate::i18n::t("peerconn.connector_asking", &[("addr", &addr)]), false);
        let slot = self.model.add_notice_handle();
        let dirty = self.watch.flag();
        crate::shell::views::peer_connections::spawn_check(async move {
            let notice = match fut.await {
                // The selection half needs no word of its own: selecting the
                // first node is exactly what makes `connector_reload_pending`
                // fire, so the one thing the user must now do is already on
                // screen in a translated string.
                Ok(_) => crate::shell::views::peer_connections::output::ConnectorNotice {
                    text: crate::i18n::t("peerconn.connector_added", &[("addr", &addr)]),
                    is_error: false,
                },
                Err(e) => crate::shell::views::peer_connections::output::ConnectorNotice {
                    text: e,
                    is_error: true,
                },
            };
            if let Ok(mut s) = slot.lock() {
                *s = Some(notice);
            }
            dirty.mark();
        });
    }

    /// **Find peers here** — dial the address, make it the rendezvous node in
    /// use, and look for anyone else there.
    ///
    /// This is the button the flow was missing. Doing it by hand meant typing
    /// the same address into two different cards, choosing the node, scrolling
    /// back up, picking *Lobby* and pressing Meet — and on each device. Every
    /// step already existed and had its own gate; what was missing was one
    /// press that performs them in order and says where it got to.
    ///
    /// The add goes through [`crate::adapters::connectivity::connectors::add_connector_by_address`] with
    /// `use_now`, so it shares every rule the Add form has (the dial, the
    /// learned reflectors, the row). The meet starts from `tick`, once the node
    /// is actually in force — see [`FindPeers::Switching`].
    fn find_peers(&self, peers: &Peers, addr: &str) {
        let addr = addr.trim().to_string();
        let find = self.model.find_handle();
        let set = |state: Option<FindPeers>| {
            if let Ok(mut f) = find.lock() {
                *f = state;
            }
        };
        let draft = crate::adapters::connectivity::connectors::ConnectorDraft {
            node_addr: addr.clone(),
            use_now: true,
            ..Default::default()
        };
        let sys = peers.system_peer_id().to_string();
        let fut = match crate::adapters::connectivity::connectors::add_connector_by_address(peers, &sys, &draft) {
            Ok(fut) => fut,
            Err(reason) => {
                set(Some(FindPeers::Failed { addr, reason }));
                return self.watch.mark_dirty();
            }
        };
        // A new press replaces whatever the last one was doing, including a
        // meet it started: a second press means "look here instead".
        self.model.stop_meet();
        set(Some(FindPeers::Adding { addr: addr.clone() }));
        self.watch.mark_dirty();
        let dirty = self.watch.flag();
        crate::shell::views::peer_connections::spawn_check(async move {
            let next = match fut.await {
                Ok(outcome) => FindPeers::Switching {
                    addr,
                    node: outcome.node_peer_id,
                    frames_left: crate::shell::views::peer_connections::model::FIND_SWITCH_FRAMES,
                },
                Err(reason) => FindPeers::Failed { addr, reason },
            };
            if let Ok(mut f) = find.lock() {
                *f = Some(next);
            }
            dirty.mark();
        });
    }

    /// `Check` — ask the node what it actually serves (`advertise()`).
    ///
    /// Async, so the result lands off-frame into the shared notice slot and
    /// marks the window dirty; there is no tree write to wake it otherwise.
    fn check_connector(&self, peers: &Peers, node_peer_id: &str) {
        let sys = peers.system_peer_id().to_string();
        // Dial first when nothing has: a connector the user just added has no
        // route at all, and the EXECUTE would fail with "no transport profile"
        // — which reads as "the node is down" when we simply never called it
        // (`connectors::reach_node`). The address is in the row, which is why
        // this resolves the node rather than trusting the id alone.
        //
        // **`resolve_node`, not `read_connectors`.** The node in force is a
        // listed row now, and on a URL-provisioned session it is not in the
        // registry — a registry-only lookup answered "no connector with peer-id
        // …" about the node the same window had just labelled *in use*. That is
        // what the operator hit.
        let Some(resolved) = crate::adapters::connectivity::connectors::resolve_node(peers, &sys, node_peer_id) else {
            self.set_connector_notice(Some((
                format!("no connector with peer-id {node_peer_id}"), // i18n-ignore — unreachable via the UI (the button rides a row)
                true,
            )));
            return;
        };
        let row = resolved.node().clone();
        // Only a durable row can carry what the node advertised. A synthesized
        // one has nowhere to put it, and writing it anyway would materialize a
        // connector the user never added.
        let writable_row = resolved.row().cloned();
        let reach = crate::adapters::connectivity::connectors::reach_node(peers, &sys, &row);
        let fut = crate::adapters::connectivity::connectors::advertise(peers, &sys, node_peer_id);
        let slot = self.model.connector_notice_handle();
        let dirty = self.watch.flag();
        let short = crate::shell::views::short_pid(node_peer_id);
        // §4.5.1's automatic half: a `Check` is exactly the round trip that
        // learns the node's own reflectors, so record them while we have them.
        let writer = peers.primary_dispatch_handle();
        let sys_for_write = sys.clone();
        crate::shell::views::peer_connections::spawn_check(async move {
            let outcome = match reach.await {
                Ok(()) => fut.await,
                Err(e) => Err(e),
            };
            if let (Ok(ad), Some(w), Some(row)) =
                (&outcome, writer.as_ref(), writable_row.as_ref())
            {
                crate::adapters::connectivity::connectors::record_advertised_reflectors(
                    w,
                    &sys_for_write,
                    row,
                    &ad.reflection_endpoints,
                );
            }
            let notice = match outcome {
                Ok(ad) => crate::shell::views::peer_connections::output::ConnectorNotice {
                    text: crate::i18n::t(
                        "peerconn.connector_serves",
                        &[
                            ("node", &short),
                            ("endpoint", &ad.endpoint),
                            ("lobby", crate::adapters::connectivity::connectors::lobby_constant_for(&ad)),
                        ],
                    ),
                    is_error: false,
                },
                Err(e) => crate::shell::views::peer_connections::output::ConnectorNotice {
                    text: e,
                    is_error: true,
                },
            };
            if let Ok(mut s) = slot.lock() {
                *s = Some(notice);
            }
            dirty.mark();
        });
    }
}

/// Spawn the `Check` round-trip on whichever runtime we are on.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_check<F: std::future::Future<Output = ()> + Send + 'static>(f: F) {
    tokio::spawn(f);
}

#[cfg(target_arch = "wasm32")]
fn spawn_check<F: std::future::Future<Output = ()> + 'static>(f: F) {
    wasm_bindgen_futures::spawn_local(f);
}

impl WindowView for PeerConnectionsWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Peer Connections") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "Peer Connections" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// `B-270`: audited 12-05 (d). Meet reads its mode from the event or the
    /// live select; the cards and rows are keyed; the QR scanner and the pairing
    /// code live in kept containers (`morph::KEEP`), so a redraw leaves a running
    /// camera and a shown code alone.
    fn redraws_in_place(&self) -> bool {
        true
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// AP41 — correct `initialize`'s cold synchronous read with an
    /// authoritative one. Called by `WindowManager::spawn` for every window;
    /// do not add a call to this window's factory.
    ///
    /// Assign — `PeerConnectionsState` is fully persisted.
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        self.model.spawn_hydrate_durable(_peers);
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let state_changed = match action {
            Action::WindowEvent { window_id, event, value } if *window_id == self.window_id => {
                let _ = value;
                match event.as_str() {
                    // The in-progress address is a renderer-side DRAFT
                    // (`ctx.drafts` via `components::text_input`), not model
                    // state — typing survives unrelated repaints without any
                    // per-keystroke event (`BUGLOG-2026-07-14` B3/B4). The model
                    // only hears about the one-shot transitions: a successful
                    // Connect clears the persisted suggestion so the field
                    // doesn't re-offer the just-dialed address.
                    "clear_address" => {
                        self.model.clear_address();
                        true
                    }
                    // Connector registry — the same four operations the
                    // `connector` shell verb exposes (add / use / rm / check),
                    // driving the same `crate::adapters::connectivity::connectors` functions. One
                    // model, two surfaces.
                    //
                    // These write the SYSTEM peer's registry, not this window's
                    // bound peer: a connector is deployment infrastructure, and
                    // provisioning reads it from the system peer.
                    "connector_add" => {
                        // Packed
                        // "{addr}\x1f{label}\x1f{expect}\x1f{ice}\x1f{relay}\x1f{user}\x1f{cred}"
                        // — the app's multi-field convention, so one event
                        // carries the form. Address FIRST, because it is the
                        // only required field now. `splitn(7, ..)` so a
                        // credential containing the separator would be preserved
                        // whole rather than truncated (it cannot contain `\x1f`
                        // from a text input, but the last field is the right
                        // place for the remainder either way).
                        let mut parts = value.splitn(7, '\x1f');
                        let mut next = || parts.next().unwrap_or("").to_string();
                        let draft = crate::adapters::connectivity::connectors::ConnectorDraft {
                            node_addr: next(),
                            label: next(),
                            expect_peer_id: next(),
                            ice: next(),
                            relay: next(),
                            relay_username: next(),
                            relay_credential: next(),
                            use_now: false,
                        };
                        self.add_node(peers, draft);
                        false
                    }
                    "connector_use" => {
                        let sys = peers.system_peer_id().to_string();
                        self.set_connector_notice(
                            match crate::adapters::connectivity::connectors::select_connector(peers, &sys, value) {
                                Ok(()) => None,
                                Err(e) => Some((e, true)),
                            },
                        );
                        false
                    }
                    "connector_rm" => {
                        let sys = peers.system_peer_id().to_string();
                        crate::adapters::connectivity::connectors::remove_connector(peers, &sys, value);
                        self.model.node_removed(value);
                        self.set_connector_notice(None);
                        false
                    }
                    "connector_check" => {
                        self.check_connector(peers, value);
                        false
                    }
                    "find_peers" => {
                        self.find_peers(peers, value);
                        false
                    }
                    // Meet at a name (`crate::adapters::connectivity::rendezvous`) — the same three
                    // modes the `meet` shell verb takes, over the same session
                    // type. Packed "{mode}\x1f{input}", the app's multi-field
                    // convention, so one event carries the form.
                    "meet_start" => {
                        let (mode, input) = value.split_once('\u{1f}').unwrap_or((value, ""));
                        let notice = match crate::adapters::connectivity::rendezvous::Mode::parse(mode, input)
                            .and_then(|m| self.model.start_meet(peers, m))
                        {
                            // Started — but a meet hands strangers THIS peer's
                            // id, and without a §6.5 establisher discovery
                            // succeeds while the connect back can never be
                            // attempted, so the counterpart is left holding an
                            // unreachable id. Warn rather than refuse: the meet
                            // itself is legitimate, and the user may be
                            // introducing two other peers.
                            //
                            // **Which of the three reasons, though.** This used
                            // to state one cause for all of them — *"switch this
                            // window to your main peer"* — which is right for a
                            // second local peer and misdirecting for the case
                            // that actually reaches people: a fresh profile has
                            // no rendezvous node at boot, so it is on its main
                            // peer already and was told to move to it. See
                            // `MeetReach`. ⭐ Derived at render while the meet
                            // runs (`render_output`), never kept here: kept, it
                            // outlived the arm that made it false (12-18).
                            Ok(()) => None,
                            // A refusal (no connector selected, a mode with
                            // nothing to meet at) must be sayable, or Meet is a
                            // dead button. It lands in the meet card's own slot,
                            // beside the button that caused it.
                            Err(e) => Some((e, true)),
                        };
                        self.model.set_meet_notice(notice);
                        self.watch.mark_dirty();
                        false
                    }
                    "meet_stop" => {
                        self.model.stop_meet();
                        self.watch.mark_dirty();
                        false
                    }
                    // Keep a peer we met. Deliberately a **user action**: a
                    // public `tag` bucket is guessable by design, so anyone
                    // posting in one would otherwise write rows into this
                    // registry. Discovery reports; the user decides who to keep.
                    // ⭐ The list's own acts (`REFERENCE-CONNECTIONS-UI` §3, §5,
                    // Q7). None of them grants anything: a name is the person's
                    // word for a peer, Ignore hides a request, and Share… only
                    // leads to the one place a share is made.
                    "name_open" => {
                        self.model.ask_name(value, false);
                        self.watch.mark_dirty();
                        false
                    }
                    "share_open" => {
                        self.model.share(peers, value);
                        self.watch.mark_dirty();
                        false
                    }
                    "name_save" => {
                        self.model.save_name(peers, value);
                        self.watch.mark_dirty();
                        false
                    }
                    "name_cancel" => {
                        self.model.close_name();
                        self.watch.mark_dirty();
                        false
                    }
                    // S10: the panels a row opens under itself. Forget asks
                    // first (what it does is said before it is done); Edit is
                    // the same op as Add (`save_node_edit`).
                    "forget_ask" => {
                        self.model.ask_forget(value);
                        self.watch.mark_dirty();
                        false
                    }
                    "node_edit_open" => {
                        self.model.open_node_edit(value);
                        self.watch.mark_dirty();
                        false
                    }
                    "node_edit_save" => {
                        self.model.save_node_edit(peers, value);
                        self.set_connector_notice(None);
                        self.watch.mark_dirty();
                        false
                    }
                    "panel_close" => {
                        self.model.close_panel();
                        self.watch.mark_dirty();
                        false
                    }
                    "setup_toggle" => {
                        self.model.toggle_setup(peers);
                        self.watch.mark_dirty();
                        false
                    }
                    "earlier_toggle" => {
                        self.model.toggle_earlier(peers);
                        self.watch.mark_dirty();
                        false
                    }
                    "share_next_close" => {
                        self.model.close_share_next();
                        self.watch.mark_dirty();
                        false
                    }
                    "full_access" => {
                        self.model.full_access(peers, value, false, self.watch.flag());
                        self.watch.mark_dirty();
                        false
                    }
                    "full_access_take" => {
                        self.model.full_access(peers, value, true, self.watch.flag());
                        self.watch.mark_dirty();
                        false
                    }
                    "full_access_close" => {
                        self.model.close_full_access();
                        self.watch.mark_dirty();
                        false
                    }
                    "ignore" => {
                        crate::adapters::connectivity::connections::ConnectionsWriter::new(peers).ignore(value);
                        self.watch.mark_dirty();
                        false
                    }
                    "meet_remember" => {
                        crate::adapters::connectivity::connections::ConnectionsWriter::new(peers).add(value);
                        self.watch.mark_dirty();
                        false
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if state_changed {
            self.model.save_state(peers);
        }
    }

    /// Drive a running meet. A meet writes nothing to the tree, so nothing else
    /// would ever repaint this window for it — the pump reports whether the
    /// visible status moved and we mark dirty on that. Free when idle.
    fn tick(&mut self, peers: &Peers) {
        if self.model.pump_find(peers) {
            self.watch.mark_dirty();
        }
        if self.model.pump_meet(peers) {
            self.watch.mark_dirty();
        }
        let rosters = crate::adapters::connectivity::peer_rosters::global().generation();
        if rosters != self.rosters_seen {
            self.rosters_seen = rosters;
            self.watch.mark_dirty();
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        let output = self.model.render_output(
            peers,
            &ctx.dial_markers,
            &ctx.connect_attempt,
            ctx.provisioning_drifted,
        );
        crate::shell::dom::peer_connections::render(container, &output, ctx);
    }
}
