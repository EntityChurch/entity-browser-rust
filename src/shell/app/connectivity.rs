//! Connectivity (P6): late arming of the §6.5 establisher, the manual connect,
//! handing window-bound conversations to the network extension and releasing
//! them, the system backend's first establish, and adopting a rendezvous node
//! from the URL or the desktop backend.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6); its state
//! is [`Connectivity`], one field of `EntityApp` (plan §3b Q2).

#[cfg(target_arch = "wasm32")]
use super::*;

/// Connectivity's state: the §6.5 slot and what armed it, the system
/// backend's auto-connect, and the app's pacing of `maintain-peer`. Private to
/// this module; the frame reads the applied provisioning through
/// [`Connectivity::applied`], and `new_wasm` fills the slot through
/// [`Connectivity::install_slot`].
#[cfg(target_arch = "wasm32")]
pub(super) struct Connectivity {
    /// **What this session is actually running on** — the provisioning the §6.5
    /// slot was last armed from (or deliberately refused, `?webrtc_enable=0`).
    ///
    /// Starts equal to what the session booted with
    /// (`connectors::capture_booted`) and moves only when
    /// [`EntityApp::arm_webrtc_if_provisioned`] acts, so on a profile with no slot
    /// (the Worker arm, the ephemeral fallback) it never moves and the reload
    /// notice keeps comparing against boot, which is still the truth there.
    ///
    /// The notice used to compare against the boot capture on every arm, so
    /// adding a rendezvous node told the user *"takes effect on reload"* on the
    /// Direct arm, where late arming had already applied it — the reload people
    /// were then told to do was the one this whole mechanism exists to remove.
    ///
    /// **Not cached tree state** (P6 audit 3, 2026-11-23): the provisioning is
    /// re-resolved every frame (selection mirror > URL > build knob) and compared
    /// against this. It is the fact of what the live slot was armed from, and it
    /// cannot move onto `LateEstablisher`: on the Worker arm there is no slot and
    /// this must stay the boot capture.
    webrtc_applied: Option<crate::shell::session_config::WebRtcProvisioning>,
    /// The §6.5 seam slot installed at boot, kept so a rendezvous node chosen
    /// **during** this session can be armed into the running peer.
    ///
    /// This is the field that removes the reload. See `crate::adapters::connectivity::late_establish`.
    late_establisher: Option<std::sync::Arc<crate::adapters::connectivity::late_establish::LateEstablisher>>,
    /// The system seed, kept so [`EntityApp::arm_webrtc_if_provisioned`] can rebuild
    /// the carrier identity. Kept rather than re-read: `system_seed()` mints one
    /// when nothing is persisted, so a second call on an ephemeral profile would
    /// return a different identity.
    webrtc_seed: Option<[u8; 32]>,
    /// Has [`EntityApp::adopt_url_rendezvous`] already acted this session?
    ///
    /// The URL does not change under a running tab, so this is a once-per-load
    /// decision on a per-frame path. It is a flag rather than a re-read because
    /// the *registry* does change: without it, a user who removed the row would
    /// have it written back on the next frame, and `connector rm` would be a
    /// button that does nothing.
    url_rendezvous_adopted: bool,
    /// System backend auto-connect state (Phase 1c). Filled by the boot IPC
    /// (`ensure_system_backend`) from an async context, consumed by
    /// `drain_system_backend_connect` each frame. A shared cell for the
    /// async fill: `Rc<RefCell>`, since every filler is a `spawn_local` on this
    /// thread (`MODEL-BROWSER-WASM-RUNTIME` invariant 12, as for `crate::base::inbox`). `DESIGN-SYSTEM-BACKEND-PEER.md` §10.
    system_backend_connect: std::rc::Rc<std::cell::RefCell<super::SystemBackendConnect>>,
    /// `maintain-peer` state per window-bound `(local_pid, remote_pid)` pair —
    /// see [`EntityApp::sync_maintained_peers`].
    /// Shared with the spawned execute, which completes off the frame loop:
    /// `Rc<RefCell>`, one thread (invariant 12).
    ///
    /// **Not a copy of tree state** (P6 audit 4, 2026-11-23): the extension keeps
    /// its maintained sessions in memory (`extensions/network`'s `Session`, §12.4)
    /// and reports them through its `status` OPERATION, not the tree, so there is
    /// nothing to derive this from. It is the app's pacing of its own requests
    /// (in flight, burst and cooldown, settled on a 200, user told), and it shares
    /// the extension's lifetime: the tab's.
    maintained_peers:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<(String, String), super::MaintainEntry>>>,
}

#[cfg(target_arch = "wasm32")]
impl Connectivity {
    pub(super) fn new(
        webrtc_applied: Option<crate::shell::session_config::WebRtcProvisioning>,
        system_backend_connect: std::rc::Rc<std::cell::RefCell<super::SystemBackendConnect>>,
    ) -> Self {
        Self {
            webrtc_applied,
            late_establisher: None,
            webrtc_seed: None,
            url_rendezvous_adopted: false,
            system_backend_connect,
            maintained_peers: Default::default(),
        }
    }

    /// B's peer id once the boot IPC has ensured it — `None` off the desktop.
    pub(super) fn system_backend_identity(&self) -> Option<String> {
        self.system_backend_connect.borrow().identity.clone()
    }

    /// The Direct arm's §6.5 slot and the seed that can refill it, from
    /// `new_wasm`. Both stay `None` on the Worker arm and the ephemeral fallback.
    pub(super) fn install_slot(
        &mut self,
        slot: Option<std::sync::Arc<crate::adapters::connectivity::late_establish::LateEstablisher>>,
        seed: Option<[u8; 32]>,
    ) {
        self.late_establisher = slot;
        self.webrtc_seed = seed;
    }

    /// What the live slot was last armed from (the boot capture where there is
    /// no slot). The reload notice compares against this.
    pub(super) fn applied(&self) -> Option<&crate::shell::session_config::WebRtcProvisioning> {
        self.webrtc_applied.as_ref()
    }
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// *Auto-connect to known peers on startup* (Settings → Network), applied
    /// once at the first frame. The checkbox was saved and read by nothing until
    /// 12-03 (i). On: every remembered peer gets one two-minute window and the
    /// standing intent that puts this side at each mailbox. Off (the default):
    /// nothing is tried until the person acts (`reach_window`, B-272).
    pub(super) fn auto_connect_on_startup(&mut self) {
        let sys = self.peer_manager.system_peer_id().to_string();
        if !crate::shell::views::settings::model::read_state_for(&self.peer_manager, &sys).auto_connect {
            tracing::info!("reach: auto-connect on startup is off — no peer is tried until you act");
            return;
        }
        let remembered = crate::adapters::connectivity::connections::read_connected(&self.peer_manager);
        for remote in &remembered {
            crate::adapters::connectivity::reach_window::arm(remote);
            crate::adapters::connectivity::reach_keeper::global().want(&sys, remote);
        }
        tracing::info!(peers = remembered.len(), "reach: auto-connect on startup — trying remembered peers for two minutes");
    }

    /// Install the §6.5 establisher if a rendezvous node is now resolvable and
    /// the slot is not already pointed at it.
    ///
    /// **This is the call that removes the reload.** The seam is a constructor
    /// argument, so before `crate::adapters::connectivity::late_establish` a node chosen after boot could
    /// not reach the running peer: the session found peers and could never be
    /// connected back to, which is what made a fresh profile look like broken
    /// chat. Now the slot is always installed and this fills it.
    ///
    /// Runs **every frame** and is therefore built to be silent and cheap in the
    /// steady state — `decide_late_arm` short-circuits to `AlreadyArmed` on a
    /// string compare, and only a transition writes or logs (AP43: an idempotent
    /// operation reported as an event is a bug one layer up).
    ///
    /// `resolved_with_source` is this frame's `resolve_provisioning_quietly`,
    /// taken once by the caller and shared with the reload notice (`B-193` item
    /// 3: the frame resolved it twice). It is the one
    /// expression of selection mirror > URL > build knob, the same one boot uses
    /// — so this and `connectors::node_in_force` (what `meet` dials) can never
    /// name two different nodes. They did, until 2026-09-16, and the session it
    /// broke was the commonest one there is: a device on a desktop-served page
    /// that added a connector.
    ///
    /// **This is the path that makes a connector chosen mid-session take
    /// effect**, which is why the selection is above the URL rather than below
    /// it: a `?webrtc_node=` the app server put in the address bar would
    /// otherwise outrank every later choice for the life of the tab.
    pub(super) fn arm_webrtc_if_provisioned(
        &mut self,
        resolved_with_source: Option<(crate::base::webrtc::WebRtcProvisioning, &'static str)>,
    ) -> LateArm {
        let resolved = resolved_with_source.clone().map(|(p, _)| p);
        let outcome = decide_late_arm(
            self.connectivity.late_establisher.is_some() && self.connectivity.webrtc_seed.is_some(),
            self.connectivity.webrtc_applied.as_ref(),
            resolved.as_ref(),
        );
        let LateArm::Armed { ref node, .. } = outcome else {
            return outcome;
        };
        let (Some(slot), Some(seed)) = (self.connectivity.late_establisher.clone(), self.connectivity.webrtc_seed) else {
            return LateArm::NoSlot;
        };
        // Whatever happens next, this session has now acted on `resolved`: it is
        // armed from it, or it refused it on purpose. Recording that is what
        // stops the next frame deciding the same thing again, and what the
        // reload notice compares against.
        self.connectivity.webrtc_applied = resolved.clone();
        crate::adapters::connectivity::connectors::record_applied(resolved_with_source.clone());
        let primary = self.peer_manager.primary_peer_id().to_string();
        // Rebuild through the SAME builder boot uses, so there is one expression
        // of what an establisher is made of (carrier, ICE, policy, observer).
        // A second construction site here is exactly how the two would drift.
        let Some((built_node, inner)) = build_direct_webrtc_establisher(seed, &primary) else {
            // The resolver said yes and the builder said no — `?webrtc_enable=0`
            // is the one way that happens, and it is a deliberate refusal, not a
            // failure. Report it as "nothing provisioned"; `webrtc_applied`
            // above keeps it from being retried on every frame.
            return LateArm::NoProvisioning;
        };
        debug_assert_eq!(&built_node, node, "the builder and the resolver disagreed on the node");
        // Reachability follows the arm — this is what un-silences the meet
        // surfaces, and what makes `peer_has_webrtc` true without a reload.
        //
        // `install`, not `arm`: the decision above already established that
        // something changed, and that includes the same node with different
        // reflectors — a node's §4.5.1 advertisement lands a moment after it is
        // added, and `arm` would keep the establisher built without them.
        let armed = slot.install(&built_node, inner);
        self.peer_manager.set_webrtc_peer(&primary, true);
        // **Report from the ARM, never from the decision.** Logging at the call
        // site off the returned outcome looked equivalent and is not: it states
        // what we resolved to do rather than what happened, so a defect between
        // the two would print "armed" over a session that armed nothing. Caught
        // by a neuter that returned `Armed` without arming — the gate still red,
        // at message delivery, but its *first* assertion passed and would have
        // named the wrong layer. Silent in the steady state, because
        // `Arm::Unchanged` is where every frame after the first lands (AP43).
        match &armed {
            crate::adapters::connectivity::late_establish::Arm::Armed => tracing::info!(
                node_peer_id = %built_node,
                "webrtc: armed the §6.5 establisher from a node chosen after \
                 boot — this session is now reachable, no reload needed"
            ),
            crate::adapters::connectivity::late_establish::Arm::Rearmed { from } if from == &built_node => tracing::info!(
                node_peer_id = %built_node,
                "webrtc: rebuilt the §6.5 establisher for the same rendezvous node — \
                 its reflectors or relay changed; no reload needed"
            ),
            crate::adapters::connectivity::late_establish::Arm::Rearmed { from } => tracing::info!(
                node_peer_id = %built_node,
                previous = %from,
                "webrtc: re-pointed the §6.5 establisher at a different rendezvous \
                 node — no reload needed"
            ),
            crate::adapters::connectivity::late_establish::Arm::Unchanged => {}
        }
        outcome
    }

    /// Connect to a remote peer (async, spawned on runtime).
    ///
    /// Direct: replicates peer.connect_to() inline — connect transport,
    /// handshake, pool the connection for subsequent execute() calls.
    /// Worker (Parity-D-narrow, PROTOCOL_VERSION=5): routes through
    /// `Peers::connect_peer` → `proxy.connect_peer` → host
    /// `Peer::connect_to`. Pooling happens inside the worker; subsequent
    /// `entity://{remote_pid}/...` execute calls flow through Parity-A's
    /// proxy.execute arm and find the pooled connection there. §4.1b
    /// unified `Peers::connect_peer` so the connect step has no
    /// caller-facing arm choice; post-connect type-fetch is still
    /// arm-specific because the worker uses the wire-shape proxy
    /// directly (avoids re-encoding through `entity_handler`).
    pub(super) fn handle_connect_peer(&self, peer_id: String, addr: String, expect: Option<String>) {
        // C7/AP2: connect FROM the window's bound peer, not the primary.
        // A Peer-scoped Peer Connections window can be bound to a
        // non-primary peer; routing through the primary was a reachable
        // peer-scoping bug (D15).
        let pid = peer_id;
        let log = self.writers.event_log.clone();
        let connections = self.writers.connections.clone();
        // The window-visible outcome of THIS press. Previously the only report
        // was the Event Log line below plus a `tracing::error!` on failure —
        // neither of which the Peer Connections window shows, so pressing
        // Connect cleared the box and said nothing whether it failed OR
        // succeeded (D13). Armed before the dial so the in-flight state is
        // visible too.
        let attempt = self.attempts.connect.clone();
        // Waking the window is NOT optional here. Rebuilds are subscription-
        // driven (`WindowWatch`), and this outcome lives in memory precisely so
        // it never becomes a tree entity — so no write fires, no subscription
        // fires, and the window would keep rendering the pre-press view with
        // the result sitting unread in the slot. The e2e caught exactly that:
        // the address survived the failed dial (that fix worked) while the
        // error line never appeared.
        //
        // Flags are taken from the *currently open* Peer Connections windows
        // before the dial and marked as the outcome changes. A window opened
        // later needs no flag — it renders from scratch and reads the slot.
        let watchers: Vec<crate::adapters::entity::window_watch::DirtyFlag> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open && w.view.type_name() == "Peer Connections") // i18n-ignore — stable type identifier, not UI text
            .map(|w| w.view.watch().flag())
            .collect();
        let wake = move |flags: &[crate::adapters::entity::window_watch::DirtyFlag]| {
            for f in flags {
                f.mark();
            }
        };
        attempt.set_dialing(&addr, expect.as_deref());
        wake(&watchers);

        log.log(format!("Connecting to {}...", addr));

        // Remembered identities already recorded at THIS address, and what the
        // dial does about them: a typed Connect evicts them all and replaces
        // the dead ones (a re-provisioned backend, the "four dead peers" bug);
        // a Reconnect evicts only the row pressed and removes nothing (the
        // operator's "the row disappears on one click", 11-30 (f)). The
        // decision is `DialPlan`, pure and tested natively.
        #[cfg(target_arch = "wasm32")]
        let plan = crate::adapters::runtime::connect_attempt::DialPlan::new(
            expect.as_deref(),
            crate::adapters::connectivity::connections::read_connections(&self.peer_manager)
                .into_iter()
                .filter(|c| c.addr == addr)
                .map(|c| c.remote_pid)
                .collect(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        let _ = expect;

        // Evict BEFORE reconnecting. `connect_peer` ends in an insert-if-absent
        // pool insert, so without this a repeat Connect silently keeps the
        // existing (often dead) connection — the "shows connected, but I must
        // reconnect, and even that's inconsistent" bug (`BUGLOG-2026-07-14`
        // B3/B4/B5). A fresh connect (no remembered pid here) evicts nothing.
        #[cfg(target_arch = "wasm32")]
        let evictions: Vec<_> = plan
            .evict
            .iter()
            .map(|stale| self.peer_manager.disconnect_peer(&pid, stale))
            .collect();

        let connect_future = self.peer_manager.connect_peer(&pid, addr.clone());

        #[cfg(target_arch = "wasm32")]
        let dispatch = self.peer_manager.dispatch_handle(&pid);
        #[cfg(target_arch = "wasm32")]
        let local_pid = pid.clone();

        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            // Drop stale pooled connections first (idempotent; absent = no-op),
            // so the connect below actually re-handshakes instead of no-opping
            // on insert-if-absent. Must complete before the dial.
            for ev in evictions {
                let _ = ev.await;
            }
            let remote_pid = match connect_future.await {
                Ok(p) => p,
                Err(msg) => {
                    tracing::error!("{}", msg);
                    // Surface it where the user pressed the button, carrying the
                    // reason verbatim — the Event Log line alone left the Peer
                    // Connections window showing nothing at all.
                    attempt.set_failed(&addr, &msg);
                    wake(&watchers);
                    log.log(msg);
                    return;
                }
            };
            // Record the address that just worked so this backend is
            // remembered + one-tap reconnectable (§13.2). `addr` was moved
            // in for exactly this.
            connections.add(&remote_pid);
            // Drop the identities that did not answer, if this was a typed
            // Connect; a Reconnect drops nothing (`DialPlan::prune`).
            for old in plan.prune(&remote_pid) {
                connections.remove(&old);
            }
            // Reactive liveness is the kernel's now: `connect_and_pool` wrote
            // `system/peer/status = connected` for this handshake, which the
            // subscribed read-model surfaces — no app-side mirror write.
            log.log(format!("Connected to {}", remote_pid));
            // Report the success in the window too. This is the case that read
            // as "the button did nothing": the connect worked, and the row it
            // produced was filtered out of Known devices as infrastructure. The
            // filter is gone, but a connect must still name who answered — an
            // address can resolve to a peer whose row the user isn't watching.
            attempt.set_outcome(&addr, plan.outcome(&remote_pid));
            wake(&watchers);

            let uri = format!("entity://{}/system/tree", remote_pid);
            log.log(format!("Fetching types from {}...", remote_pid));
            let params = entity_entity::Entity::new(
                "system/empty",
                entity_ecf::to_ecf(&entity_ecf::Value::Null),
            )
            .unwrap();

            // Dispatched through the peer's `DispatchHandle`, which answers both
            // arms as the local peer itself. (The Direct arm used to hand-roll
            // `make_execute_fn` over the kernel's shared state with no author, an
            // anonymous dispatch at root; the Worker arm went through the proxy's
            // wire surface. One road now.)
            let opts = entity_handler::ExecuteOptions {
                resource: Some(entity_capability::ResourceTarget {
                    targets: vec!["system/type/".into()],
                    exclude: vec![],
                }),
                ..Default::default()
            };
            let Some(dispatch) = dispatch else {
                log.log(format!("Type fetch failed: no dispatch handle for {}", local_pid));
                return;
            };
            match dispatch.execute(uri, "get".into(), params, opts).await {
                Ok(result) => log.log(format!(
                    "Remote types: {}",
                    entity_shell_port::format::handler_result(&result)
                )),
                Err(e) => log.log(format!("Type fetch failed: {}", e)),
            }
        });
    }

    /// Hand every window-bound conversation to the EXTENSION-NETWORK driver, so
    /// a peer the user deliberately bound survives a drop the same way the
    /// system backend does (Piece C step 2).
    ///
    /// For each open window's `(local peer, remote peer)` pair
    /// ([`WindowView::maintained_remotes`]) this EXECUTEs `maintain-peer` on the
    /// **local peer's own** `/{local}/system/network` — not S's. The pool is
    /// per-peer, so maintaining S→R would do nothing for a conversation running
    /// on P→R. That handler 500s "not bound" until the local peer's engines are
    /// running, which [`sync_peer_engines`](Self::sync_peer_engines) guarantees
    /// on the Direct arm.
    ///
    /// One EXECUTE per pair: on 200 the pair is settled and the extension owns
    /// connect-on-drop for it. `maintain-peer` connects if needed, so binding a
    /// chat to a remembered-but-currently-offline peer now also *establishes*
    /// the connection rather than sitting inert.
    ///
    /// **Released on unbind** by the release pass below ([`Self::release_unbound_peers`]):
    /// closing the last window that binds a pair EXECUTEs the extension's
    /// `release-peer` with reason `idle` — never a bare pool eviction (AGENTS.md
    /// "evict ≠ release"), and never `shutdown`, which would hang up a peer the
    /// user may still be using elsewhere. Proven end to end by
    /// `releasing_a_conversation_stops_the_retries_but_leaves_the_connection_up`
    /// (peers.rs): after the release the connection still carries traffic, and a
    /// subsequent drop draws no dials at all.
    pub(super) fn sync_maintained_peers(&mut self) {
        // A burst of ~1s-spaced tries (covers a peer that is up but momentarily
        // busy), then a slow retry — never a per-frame execute, and never a
        // permanent stop (see the burst-exhausted branch for why).
        const BURST_ATTEMPTS: u32 = 5;
        const BACKOFF_FRAMES: u32 = 60;
        const RETRY_COOLDOWN: u32 = 900; // ~15s between bursts

        // Collect the raw bindings — `windows` is borrowed here, and the execute
        // below needs `&self.peer_manager`. Windows with no remote binding (the
        // overwhelming majority, always) drop out immediately.
        let bindings: Vec<(String, Vec<String>)> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| (w.view.peer_id().to_string(), w.view.maintained_remotes()))
            .filter(|(_, remotes)| !remotes.is_empty())
            .collect();

        // --- Release pass: relationships whose window is gone ---------------
        //
        // Runs BEFORE the no-bindings early return, because closing the *last*
        // chat window is precisely when this must fire. Built from the raw
        // bindings, not the engine-gated ones, so a pair is only ever released
        // when genuinely no window binds it.
        let bound_now: std::collections::HashSet<(String, String)> = bindings
            .iter()
            .flat_map(|(l, rs)| rs.iter().map(move |r| (l.clone(), r.clone())))
            .collect();
        self.release_unbound_peers(&bound_now);

        if bindings.is_empty() {
            return;
        }
        let eligible = maintain_candidates(&bindings, &self.hosting.engine_state);
        if eligible.is_empty() {
            return;
        }

        // Pass 1 — tick the per-pair state and pick out what is ready to fire
        // THIS frame. Done entirely under the lock, touching nothing else.
        //
        // This gate is load-bearing: `read_connections` in pass 2 is a tree
        // listing plus an entity read per row, and this method runs EVERY FRAME
        // (~60/s). A settled pair, a pair mid-flight, and a pair in its backoff
        // must all cost nothing but this bookkeeping — otherwise one bound
        // conversation would put a registry scan on every frame, forever.
        let mut ready: Vec<(String, String)> = Vec::new();
        let mut exhausted: Vec<(String, String)> = Vec::new();
        {
            let mut m = self.connectivity.maintained_peers.borrow_mut();
            for (local, remote) in &eligible {
                let entry = m.entry((local.clone(), remote.clone())).or_default();
                if entry.done || entry.in_flight {
                    continue;
                }
                if entry.cooldown > 0 {
                    entry.cooldown -= 1;
                    continue;
                }
                if entry.attempts >= BURST_ATTEMPTS {
                    // Burst exhausted — slow-retry rather than give up. A FIRST
                    // maintain-peer against an unreachable peer is a 502 that
                    // drops the session (the 200-with-retry-armed contract only
                    // covers re-entry from the backoff continuation), so if we
                    // stopped here a conversation bound while its peer was
                    // offline would never become maintained — not even once the
                    // peer came back. Keep trying, slowly, until one lands.
                    entry.attempts = 0;
                    entry.cooldown = RETRY_COOLDOWN;
                    if !entry.warned {
                        entry.warned = true;
                        exhausted.push((local.clone(), remote.clone()));
                    }
                    continue;
                }
                ready.push((local.clone(), remote.clone()));
            }
        }

        // Tell the user once per unreachable relationship — outside the lock,
        // since the event log writes through the tree.
        for (local, remote) in exhausted {
            tracing::warn!(local = %local, remote = %remote, "maintain-peer: bound conversation unreachable — slow-retrying");
            self.writers.event_log
                .log(format!("Can't reach {remote} yet — still trying"));
        }

        if ready.is_empty() {
            return;
        }

        // Pass 2 — resolve addresses and fire. The address comes from the
        // KERNEL's route entity, resolved inside `read_connections`; the app
        // row itself carries no address any more (`MODEL-REMOTE-PEER-FACTS`
        // §1). Reached only when `ready` is non-empty, so the extra per-row
        // read costs nothing in the steady state where every pair is `done`.
        let addressed: std::collections::HashMap<String, String> =
            crate::adapters::connectivity::connections::read_connections(&self.peer_manager)
                .into_iter()
                .filter(|r| !r.addr.is_empty())
                .map(|r| (r.remote_pid, r.addr))
                .collect();

        for (local, remote) in ready {
            let key = (local.clone(), remote.clone());
            let Some(addr) = addressed.get(&remote).cloned() else {
                // Never paired with this peer, so there is nothing to dial.
                // Charge an attempt anyway: the pair stays eligible (the user
                // may pair it at any moment) and without this it would re-read
                // the registry on every single frame.
                {
                    let mut m = self.connectivity.maintained_peers.borrow_mut();
                    let entry = m.entry(key).or_default();
                    entry.attempts += 1;
                    entry.cooldown = BACKOFF_FRAMES;
                }
                continue;
            };

            let fut = self.peer_manager.maintain_peer(&local, &remote, &addr);

            {
                let mut m = self.connectivity.maintained_peers.borrow_mut();
                let entry = m.entry(key).or_default();
                entry.in_flight = true;
                entry.attempts += 1;
                entry.cooldown = BACKOFF_FRAMES;
            }
            tracing::debug!(local = %local, remote = %remote, "maintain-peer: offering a bound conversation to the network extension");

            let state = self.connectivity.maintained_peers.clone();
            let (l, r) = (local.clone(), remote.clone());
            wasm_bindgen_futures::spawn_local(async move {
                // 200 ⇒ connected AND the reconnect graph is installed; the
                // extension owns this pair from here, so settle it.
                let ok = matches!(fut.await, Ok(res) if res.status == 200);
                {
                    let mut m = state.borrow_mut();
                    let entry = m.entry((l.clone(), r.clone())).or_default();
                    entry.in_flight = false;
                    if ok {
                        entry.done = true;
                        entry.warned = false;
                        tracing::info!(local = %l, remote = %r, "maintain-peer: the network extension now keeps this conversation connected");
                    }
                }
            });
        }
    }

    /// Stop maintaining relationships whose window is gone — the teardown half
    /// of [`sync_maintained_peers`].
    ///
    /// **Why `reason = "idle"` and not `"shutdown"`.** The two are different
    /// operations in the extension (§4.2): `shutdown` drops the session AND
    /// evicts the connection AND writes the terminal `released` status;
    /// anything else drops the maintain machinery but **leaves the connection
    /// up for resumption**. Closing a chat window means "stop auto-reconnecting
    /// this forever", not "hang up on a peer the user may still be using from
    /// Peer Connections or File Transfer" — so `idle` is the honest one. It
    /// also cannot strand the read-model: the connection really is still up, so
    /// `connected` remains true rather than stale.
    ///
    /// **The backend is refused.** The extension keys sessions by *remote* peer
    /// id, so on the shipped single-local-peer desktop a chat bound to B shares
    /// B's session with `drain_system_backend_connect`. Releasing that pair
    /// would tear down the backend's reconnect graph while everything still
    /// looked connected — Piece C undone, invisibly. Hence
    /// `SystemBackendConnect::identity`, which outlives the drain's own disarm.
    ///
    /// Anything that ever wants a true hang-up (a "Disconnect" affordance) must
    /// use `shutdown`, never a bare pool eviction — AGENTS.md "evict ≠ release".
    fn release_unbound_peers(&mut self, bound_now: &std::collections::HashSet<(String, String)>) {
        let backend = self
            .connectivity
            .system_backend_connect
            .borrow()
            .identity
            .clone();

        let to_release = {
            let m = self.connectivity.maintained_peers.borrow();
            if m.is_empty() {
                return; // the common case — nothing has ever been maintained
            }
            release_candidates(
                m.iter().map(|(k, e)| (k.clone(), e.done, e.in_flight)),
                bound_now,
                backend.as_deref(),
            )
        };

        for (local, remote) in to_release {
            // Drop the bookkeeping first: this is a fire-and-forget teardown, and
            // leaving the entry would re-release it every frame.
            {
                let mut m = self.connectivity.maintained_peers.borrow_mut();
                m.remove(&(local.clone(), remote.clone()));
            }
            let params = release_request_entity(&remote, "idle");
            let fut = self.peer_manager.execute(
                &local,
                format!("/{local}/system/network"),
                "release-peer".to_string(),
                params,
                entity_handler::ExecuteOptions::default(),
            );
            tracing::info!(local = %local, remote = %remote, "release-peer: no window binds this conversation any more — stopping maintain (connection left up)");
            wasm_bindgen_futures::spawn_local(async move {
                if !matches!(fut.await, Ok(r) if r.status == 200) {
                    // Not fatal: the worst case is we keep maintaining a
                    // relationship nobody asked for, which is what we did before
                    // this existed. Worth seeing, not worth retrying forever.
                    tracing::warn!("release-peer did not return 200 — the relationship stays maintained");
                }
            });
        }
    }

    /// Establish + hand off the auto-provisioned system backend (Phase 1c,
    /// `DESIGN-SYSTEM-BACKEND-PEER.md` §10.2/§10.3). EXECUTEs `maintain-peer`
    /// from S against B: the EXTENSION-NETWORK driver connects if needed AND
    /// installs the §4.1 reconnect continuation graph, so **once the first call
    /// returns 200 the extension owns reconnect-on-drop** (with its own backoff
    /// + the `system/peer/status` writes the read-model subscribes) and the app
    /// disarms — it never re-dials. All this loop does is land that first
    /// establish through the boot provision→listener-bind readiness race
    /// (a first-call failure returns 502 with no graph, so the app must retry).
    /// Requires the kernel engines running on S — the network handler's link
    /// binds there, or `maintain-peer` 500s "not bound". [`sync_peer_engines`]
    /// runs first in the frame to guarantee that.
    /// Replaces the old hand-rolled dial-and-re-dial loop (task #3 / Piece C).
    pub(super) fn drain_system_backend_connect(&mut self) {
        // ~1s between tries at 60fps; a burst, then a slow retry.
        const MAX_ATTEMPTS: u32 = 8;
        const BACKOFF_FRAMES: u32 = 60;
        const RETRY_COOLDOWN: u32 = 600; // ~10s slow-retry after a failed burst

        let target = {
            let mut c = self.connectivity.system_backend_connect.borrow_mut();
            // Disarmed ⇒ the first maintain-peer already succeeded; the
            // extension maintains from here, nothing for us to do.
            let Some(info) = c.target.clone() else {
                return;
            };
            // A maintain-peer execute is still in flight — don't fire another.
            if c.establishing {
                return;
            }
            if c.cooldown > 0 {
                c.cooldown -= 1;
                return;
            }
            if c.attempts >= MAX_ATTEMPTS {
                // Can't reach the backend yet — back off and keep retrying so a
                // backend that comes up later still gets maintained without a
                // reload. Honest per D13/S6: the kernel wrote no status (we never
                // handshook), so this app-owned "gave up" fact is the in-memory
                // dial marker (→ the link chip reads Offline, not a fake
                // "Connecting…"), not a tree write.
                c.attempts = 0;
                c.cooldown = RETRY_COOLDOWN;
                drop(c);
                self.attempts.dial_markers.set_failed(&info.peer_id);
                tracing::warn!("system backend maintain-peer failed after {MAX_ATTEMPTS} tries — backing off, will retry");
                return;
            }
            info
        };

        let Some(ws_addr) = target.ws_addr.clone() else {
            // No address to reach — clear so we don't spin.
            {
                let mut c = self.connectivity.system_backend_connect.borrow_mut();
                c.target = None;
            }
            return;
        };

        // First establish in progress — surface "Connecting…" via the in-memory
        // dial marker while the boot provision→handshake latency plays out. The
        // kernel models no dialing state (ruling D); once maintain-peer lands the
        // read-model's real `connected` supersedes this and the success path
        // clears it.
        self.attempts.dial_markers.set_dialing(&target.peer_id);

        // EXECUTE `maintain-peer` from S (the frontend system peer) against B.
        // `reconnect`/`resubscribe` default true, so the request carries only
        // peer_id + address. A local execute on S's own `system/network` handler
        // — no connection pool, no self-heal.
        let system_pid = self.peer_manager.system_peer_id().to_string();
        let fut = self
            .peer_manager
            .maintain_peer(&system_pid, &target.peer_id, &ws_addr);

        {
            let mut c = self.connectivity.system_backend_connect.borrow_mut();
            c.establishing = true;
            c.attempts += 1;
            c.cooldown = BACKOFF_FRAMES;
        }

        let state = self.connectivity.system_backend_connect.clone();
        let markers = self.attempts.dial_markers.clone();
        let peer_id = target.peer_id.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // 200 ⇒ established + reconnect graph installed. Anything else (a 502
            // boot-readiness race, a transport error) ⇒ leave `target` armed for
            // the next backoff retry.
            let established = matches!(fut.await, Ok(r) if r.status == 200);
            {
                let mut c = state.borrow_mut();
                c.establishing = false;
                if established {
                    // Hand off to the extension: disarm so we never fire again.
                    c.target = None;
                    c.attempts = 0;
                    c.cooldown = 0;
                }
            }
            if established {
                markers.clear(&peer_id);
            }
        });
    }

    /// **The silence banner's Retry** (`B-223`). Asks the desktop to ensure B
    /// again — the call boot makes, idempotent on its side — and re-arms the
    /// first-establish drain with a fresh burst, so the next frames run
    /// `maintain-peer` against whatever B answers. If the drain is still armed
    /// (B never answered), it only skips the slow-retry wait.
    pub(super) fn system_backend_retry(&self) -> std::rc::Rc<dyn Fn()> {
        let connect = self.connectivity.system_backend_connect.clone();
        let manager_pid = self.peer_manager.system_peer_id().to_string();
        std::rc::Rc::new(move || {
            {
                let mut c = connect.borrow_mut();
                if c.target.is_some() {
                    c.attempts = 0;
                    c.cooldown = 0;
                    return;
                }
            }
            let (connect, manager_pid) = (connect.clone(), manager_pid.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::ensure_system_backend(&manager_pid).await {
                    Ok(info) => {
                        tracing::info!(peer_id = %info.peer_id, "retry: system backend ensured — re-establishing");
                        let mut c = connect.borrow_mut();
                        c.identity = Some(info.peer_id.clone());
                        c.attempts = 0;
                        c.cooldown = 0;
                        c.target = Some(info);
                    }
                    Err(e) => tracing::warn!(error = %e, "retry: the system backend did not answer"),
                }
            });
        })
    }

    /// **The node that served this page becomes a row the user can see.**
    ///
    /// # Why this exists
    ///
    /// `src-tauri`'s app server redirects `/` → `/?webrtc_node_peer=…&webrtc_node=…`,
    /// so every device that walks over and types the desktop's address is
    /// provisioned by a URL — with an **empty connector registry**. That node was
    /// therefore invisible: it appeared in no list, `connector rm` could not
    /// remove it, and nothing on screen could name it. A fourth source of the
    /// same fact that no surface could show, which is exactly what
    /// [`Self::adopt_backend_rendezvous`]'s doc argues against for the desktop's
    /// own backend. *The principle was written down and applied to one source.*
    ///
    /// It is also what makes the precedence flip safe. With the user's selection
    /// now above the URL (`connectors::resolve_provisioning_quietly`), a
    /// returning profile that already has a selection would otherwise have **no
    /// way to reach the node this page is offering** — it would lose silently and
    /// be unlistable. As a row it loses *visibly*, and is one click away.
    ///
    /// # The rules, and each is load-bearing
    ///
    /// - **Once per load.** The URL cannot change under a running tab, and
    ///   re-deciding per frame would rewrite a row the user had just deleted —
    ///   `connector rm` would be a button that does nothing.
    /// - **Selects only when nothing is selected**, which is `plan_write`'s
    ///   existing rule and the whole of *chosen beats seeded*. A fresh profile
    ///   gets the zero-config path exactly as before; a profile with a choice
    ///   keeps it.
    /// - **Keep the label, take the address** (`plan_self_adoption`, shared with
    ///   the backend adoption). A served node's identity is durable and its port
    ///   is not — the 4041 bind falls back to an ephemeral port when something
    ///   else holds it — so a row keeping yesterday's port would rendezvous at a
    ///   process that has moved.
    /// - **The reflectors ride along.** `?webrtc_ice=` is part of the same
    ///   provisioning; dropping it would make the row resolve to a host-only
    ///   session the moment the selection sourced from it — a NAT regression
    ///   introduced by a row we wrote ourselves.
    /// - **A disagreement is reported, never resolved silently.** If this page
    ///   was served by one node and the user has chosen another, that is a fact
    ///   they need. Picking one without saying so is how the split this repairs
    ///   started.
    pub(super) fn adopt_url_rendezvous(&mut self) {
        if self.connectivity.url_rendezvous_adopted {
            return;
        }
        // ⛔ B-161: not until the registry is read. The adoption compares
        // against the existing row and may take the selection, and a row or a
        // selection still on disk read as absent was overwritten. Runs every
        // frame, so waiting costs one frame per pass, not the adoption.
        if crate::adapters::connectivity::connectors::add_context(&self.peer_manager, self.peer_manager.system_peer_id()).is_err() {
            return;
        }
        self.connectivity.url_rendezvous_adopted = true;
        let Some(p) = crate::shell::session_config::webrtc_provisioning_from_query(&webrtc_url_query())
        else {
            return;
        };
        let sys = self.peer_manager.system_peer_id().to_string();
        let existing = crate::adapters::connectivity::connectors::read_connectors(&self.peer_manager, &sys)
            .into_iter()
            .find(|c| c.node_peer_id == p.node_peer_id);
        let default_label = crate::i18n::t("connector.served_this_page", &[]);
        match crate::adapters::connectivity::connectors::plan_self_adoption(
            existing.as_ref().map(|c| (c.node_addr.as_str(), c.label.as_str())),
            &p.node_addr,
            &default_label,
        ) {
            // Unchanged still asks what the node serves: a row written before
            // B ran a reflector (every row before 12-19) has learned none, and
            // this is the only road a page served by B takes (`B-411`).
            crate::adapters::connectivity::connectors::AdoptPlan::Unchanged => {
                if let Some(row) = &existing {
                    crate::adapters::connectivity::connectors::learn_node_reflectors(&self.peer_manager, &sys, row);
                }
            }
            crate::adapters::connectivity::connectors::AdoptPlan::Write { label } => {
                let row = crate::adapters::connectivity::connectors::Connector {
                    node_peer_id: p.node_peer_id.clone(),
                    node_addr: p.node_addr.clone(),
                    label,
                    ice: p
                        .ice_servers
                        .iter()
                        .filter(|s| !s.is_relay())
                        .flat_map(|s| s.urls.iter().cloned())
                        .collect::<Vec<_>>()
                        .join(" "),
                    // `plan_write` preserves whatever the node advertised; the
                    // caller's value is ignored by construction.
                    ice_advertised: String::new(),
                    relay: String::new(),
                    relay_username: String::new(),
                    relay_credential: String::new(),
                };
                match crate::adapters::connectivity::connectors::add_connector(&self.peer_manager, &sys, &row) {
                    Ok(outcome) => {
                        tracing::info!(
                            node = %p.node_peer_id, addr = %p.node_addr,
                            selected = outcome.selected, repointed = existing.is_some(),
                            "adopted the rendezvous node this page was served by"
                        );
                        // §4.5.1's automatic half: the node's own reflector, so
                        // a browser on another machine has an address that does
                        // not depend on a `.local` lookup (`B-411`).
                        crate::adapters::connectivity::connectors::learn_node_reflectors(&self.peer_manager, &sys, &row);
                    }
                    // Never fatal: the URL still provisions this session through
                    // the precedence. What is lost is the row — the ability to
                    // name the node and to manage it.
                    Err(e) => tracing::warn!(
                        node = %p.node_peer_id, error = %e,
                        "could not write a connector row for the node that served this \
                         page — it still provisions this session, but it will not appear \
                         in the connector list"
                    ),
                }
            }
        }
        // The disagreement, said out loud. A selection pointing elsewhere is
        // legitimate and we keep it — but a person who loaded this page
        // expecting its node is owed the reason it is not the one in force.
        if let Some(sel) = crate::adapters::connectivity::connectors::selected_connector(&self.peer_manager, &sys) {
            if sel.node_peer_id != p.node_peer_id {
                tracing::info!(
                    served_by = %p.node_peer_id,
                    in_force = %sel.node_peer_id,
                    "this page was served by one rendezvous node and a different one is \
                     selected — keeping your choice; the page's node is in the connector list"
                );
            }
        }
    }

    /// **If this desktop's own backend is serving a rendezvous, use it.**
    ///
    /// # The bug this closes
    ///
    /// The Tauri WebView loads `frontendDist` over Tauri's custom protocol —
    /// not over HTTP — so it never sees the SPA server's
    /// `?webrtc_node_peer=…` redirect, and unless the user typed a connector by
    /// hand it booted with **no provisioning at all**. The result, reported from
    /// the outside and reproduced: a browser on another device loads the URL this
    /// desktop is serving and meets a peer fine, while **the desktop's own UI**
    /// answers *"no signaling node"* — the one client of the rendezvous that
    /// could not find it was the process running it.
    ///
    /// # Why a connector row rather than a special case
    ///
    /// A row is the durable, user-visible, user-removable form: it shows up in
    /// Peer Connections, `connector ls` lists it, and `connector rm` gets rid of
    /// it. A hidden "and also check the backend" branch inside provisioning
    /// would be a fourth source of the same fact that no surface could show and
    /// nobody could turn off.
    ///
    /// `add_connector` **auto-selects when there is no selection and never
    /// overrides one**, so this seeds a desktop that has never been configured
    /// and stays out of the way of a user who chose a different node.
    ///
    /// # The reload, stated rather than discovered [AP22]
    ///
    /// Provisioning is consumed at boot, so the row written here installs no
    /// establisher until the next load.
    ///
    /// ⚠ **Both halves of that paragraph have since moved and the correction is
    /// the useful part.** It used to read *"`meet` works immediately anyway
    /// (`connectors::node_in_force` reads the registry at call time), but a peer
    /// met before the reload has no way to connect back"* — which described a
    /// **split**, not a workaround: meeting at a node you are not armed at is
    /// the failure, not the consolation. `node_in_force` answers from the arm
    /// now, and `arm_webrtc_if_provisioned` applies a row chosen mid-session
    /// without a reload, so the row written here takes effect on the frame after
    /// it lands and `meet` follows it. See `connectors::node_in_force`.
    pub(super) fn adopt_backend_rendezvous(&mut self, info: &crate::adapters::desktop::tauri_ipc::BackendPeerInfo) {
        if !info.signaling_node {
            return;
        }
        let Some(addr) = info.ws_addr.as_deref().filter(|a| !a.is_empty()) else {
            // Serving with no address is not a state the backend reports; if it
            // ever did, a connector row with no address is unusable.
            return;
        };
        let sys = self.peer_manager.system_peer_id().to_string();
        // ⛔ B-161: not until the registry is read (the label kept below and
        // the selection the add may take are read from it). Back on the queue,
        // so the next frame's drain tries again; re-registering is idempotent.
        if crate::adapters::connectivity::connectors::add_context(&self.peer_manager, &sys).is_err() {
            self.hosting.pending_backend_peers.push(info.clone());
            return;
        }
        // **A label is the user's; an address is the backend's.**
        //
        // This used to skip outright when a row with this peer-id existed, to
        // protect an edited label. That was half right and it produced a real
        // failure: the backend **identity is durable** (`~/.entity/backend-peers/
        // {peer_id}` survives every restart) while its **port is not** — the
        // 4041 bind falls back to an ephemeral port whenever 4041 is taken,
        // which is exactly what an earlier Tori still running does. So the row
        // kept the port from a previous run and the desktop rendezvoused at a
        // bucket belonging to a process that had moved, while browsers reaching
        // the live node met each other perfectly. Measured on this box: a row
        // reading `:33697` (a 20-hour-old process) against a live backend on
        // `:40805`, same peer-id, `Check` disagreeing with the table.
        //
        // So: keep the label if there is one, take the address every time.
        //
        // The decision itself is `connectors::plan_self_adoption`, where a
        // native test can read it — this method is wasm-only.
        let existing = crate::adapters::connectivity::connectors::read_connectors(&self.peer_manager, &sys)
            .into_iter()
            .find(|c| c.node_peer_id == info.peer_id);
        let default_label = crate::i18n::t("connector.this_desktop", &[]);
        let label = match crate::adapters::connectivity::connectors::plan_self_adoption(
            existing.as_ref().map(|c| (c.node_addr.as_str(), c.label.as_str())),
            addr,
            &default_label,
        ) {
            // Unchanged still asks what the node serves — see `adopt_url_rendezvous`.
            crate::adapters::connectivity::connectors::AdoptPlan::Unchanged => {
                if let Some(row) = &existing {
                    crate::adapters::connectivity::connectors::learn_node_reflectors(&self.peer_manager, &sys, row);
                }
                return;
            }
            crate::adapters::connectivity::connectors::AdoptPlan::Write { label } => label,
        };
        if let Some(prev) = &existing {
            tracing::info!(
                node = %info.peer_id, was = %prev.node_addr, now = %addr,
                "this desktop's rendezvous moved — repointing its connector row"
            );
        }
        let row = crate::adapters::connectivity::connectors::Connector {
            node_peer_id: info.peer_id.clone(),
            node_addr: addr.to_string(),
            label,
            // Nothing typed: inventing a reflector here would enrol a third
            // party the user never chose. B's OWN reflector is learned from its
            // `advertise` below (`learn_node_reflectors` → `ice_advertised`).
            // ⛔ This comment once said a desktop serving its LAN needs no
            // reflector; real Wi-Fi formed a pair one negotiation in eight
            // without one (`B-411`), and nothing here asked until 12-19.
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };
        match crate::adapters::connectivity::connectors::add_connector(&self.peer_manager, &sys, &row) {
            Ok(outcome) => {
                tracing::info!(
                    node = %info.peer_id, %addr, selected = outcome.selected,
                    repointed = existing.is_some(),
                    "adopted this desktop's own rendezvous"
                );
                crate::adapters::connectivity::connectors::learn_node_reflectors(&self.peer_manager, &sys, &row);
                // Only worth a line when it became the one in force; a row added
                // beside a node the user already chose changes nothing they need
                // to know about.
                if outcome.selected {
                    self.writers.event_log
                        .log(crate::i18n::t("connector.adopted_backend", &[("addr", addr)]));
                }
            }
            Err(e) => tracing::warn!(error = %e, "could not adopt the backend's rendezvous"),
        }
    }
}

/// **Which `arm_webrtc_if_provisioned` call did something.**
///
/// Four outcomes rather than a `bool`, for the reason everything else in this
/// area has them: *nothing to do because we are already pointed there* and
/// *nothing to do because there is nothing to point at* are different facts, and
/// only one of them means the user still has to act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LateArm {
    /// No §6.5 slot on this profile at all — the ephemeral in-memory fallback
    /// (IDB unavailable), or the Worker arm, where the establisher is installed
    /// by the worker host from `InitParams`.
    NoSlot,
    /// A slot, and still nothing resolving. The user has not chosen a node.
    NoProvisioning,
    /// Already armed for exactly this node. **The steady state**, hit on every
    /// frame after the first, and deliberately silent.
    AlreadyArmed,
    /// Installed now — either the first arm of the session or a re-point onto a
    /// different node.
    Armed { node: String, replaced: Option<String> },
}

/// Decide what a late-arm pass should do, given the slot's current node and
/// what a resolve offers.
///
/// Pure, and split out for the reason `decide_home` and `ladder_step` are: the
/// only caller is behind `cfg(wasm32)` and reads the URL and localStorage, so
/// without this the branch could not be gated by `make test` on either arm.
///
/// **Compares the whole provisioning, not just the node.** A connector's
/// reflectors arrive from the node's own §4.5.1 advertisement a moment *after*
/// it is added, so a node-only comparison armed the first frame without them
/// and then answered `AlreadyArmed` forever — the one case left where a reload
/// still changed something. `replaced` names the node it replaces, which is the
/// same node in that case.
pub fn decide_late_arm(
    has_slot: bool,
    applied: Option<&crate::shell::session_config::WebRtcProvisioning>,
    resolved: Option<&crate::shell::session_config::WebRtcProvisioning>,
) -> LateArm {
    if !has_slot {
        return LateArm::NoSlot;
    }
    let Some(resolved) = resolved else {
        return LateArm::NoProvisioning;
    };
    match applied {
        Some(current) if current == resolved => LateArm::AlreadyArmed,
        Some(current) => LateArm::Armed {
            node: resolved.node_peer_id.clone(),
            replaced: Some(current.node_peer_id.clone()),
        },
        None => LateArm::Armed { node: resolved.node_peer_id.clone(), replaced: None },
    }
}

/// The `(local, remote)` pairs worth considering for `maintain-peer` — the
/// **cheap** gates, applied before any tree I/O. Pure, so the rules are testable
/// without a DOM, a frame loop, or a wasm target; each is a way to turn a
/// working app into a broken one:
///
/// 1. **The local peer's engines must be running.** `maintain-peer` executes on
///    that peer's *own* `/{local}/system/network`; unbound, it 500s. A Worker-arm
///    peer (engines live in the worker, unwired) is dropped **silently** — not
///    backed off — because its chat still delivers over the poll, and burning a
///    retry burst to tell the user a working conversation is "unreachable" would
///    be a lie.
/// 2. **Never self-maintain.** The handler rejects it, and an unbound chat
///    window's conversation is with itself.
///
/// Duplicates are collapsed: two windows bound to the same peer are one
/// relationship, not two.
///
/// The remaining gate — *do we know an address to dial?* — is deliberately NOT
/// here: answering it costs a registry read, so it belongs in the caller's
/// second pass, where a miss can charge a backoff instead of re-asking every
/// frame.
fn maintain_candidates(
    bindings: &[(String, Vec<String>)],
    engines: &std::collections::HashMap<String, crate::adapters::entity::peers::EnginesStart>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (local, remotes) in bindings {
        if local.is_empty() {
            continue;
        }
        if engines.get(local) != Some(&crate::adapters::entity::peers::EnginesStart::Started) {
            continue;
        }
        for remote in remotes {
            if remote == local || remote.is_empty() {
                continue;
            }
            let pair = (local.clone(), remote.clone());
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// Which maintained pairs should stop being maintained. Pure, because every
/// rule here is a way to break something that currently works:
///
/// 1. **Only pairs we actually established** (`done`). A pair still mid-flight
///    is not ours to tear down yet.
/// 2. **Only when no window binds it.** A second window on the same
///    conversation keeps it alive — this is why the caller passes the *raw*
///    window bindings rather than the engine-gated ones.
/// 3. **Never the system backend.** The extension keys sessions by remote peer
///    id, so on a single-local-peer desktop a chat bound to B shares B's
///    session with the backend drain; releasing it would kill the backend's
///    reconnect graph while everything still looked connected.
fn release_candidates(
    maintained: impl Iterator<Item = ((String, String), bool, bool)>,
    bound_now: &std::collections::HashSet<(String, String)>,
    system_backend: Option<&str>,
) -> Vec<(String, String)> {
    maintained
        .filter(|(_, done, in_flight)| *done && !*in_flight)
        .map(|(pair, _, _)| pair)
        .filter(|pair| !bound_now.contains(pair))
        .filter(|(_, remote)| Some(remote.as_str()) != system_backend)
        .collect()
}

/// Build the `release-peer` request entity (EXTENSION-NETWORK §4.2). `reason`
/// is load-bearing, not a label: `"shutdown"` evicts the connection and writes
/// the terminal status, anything else keeps the connection for resumption.
#[cfg(target_arch = "wasm32")]
fn release_request_entity(peer_id: &str, reason: &str) -> entity_entity::Entity {
    let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
        (entity_ecf::text("peer_id"), entity_ecf::text(peer_id)),
        (entity_ecf::text("reason"), entity_ecf::text(reason)),
    ]));
    entity_entity::Entity::new(entity_network::TYPE_RELEASE_REQUEST, data)
        .expect("release-request entity construction is infallible")
}

#[cfg(test)]
mod maintain_candidates_tests {
    use super::maintain_candidates;
    use crate::adapters::entity::peers::EnginesStart;
    use std::collections::HashMap;

    fn engines(pairs: &[(&str, EnginesStart)]) -> HashMap<String, EnginesStart> {
        pairs.iter().map(|(p, s)| (p.to_string(), *s)).collect()
    }

    #[test]
    fn a_bound_conversation_on_an_engined_peer_is_maintained() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out, vec![("local".to_string(), "remote".to_string())]);
    }

    /// The Worker arm runs its peers' engines inside the worker, which is not
    /// wired — `maintain-peer` there 500s "network handler not bound". Firing
    /// anyway would burn a retry burst and tell the user a conversation that is
    /// delivering fine over the poll is unreachable.
    #[test]
    fn a_worker_arm_peer_is_skipped_not_attempted() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &engines(&[("local", EnginesStart::NotApplicable)]),
        );
        assert!(
            out.is_empty(),
            "no maintain without the local peer's engines"
        );
    }

    /// A peer still being built has no entry at all — also not eligible yet.
    #[test]
    fn a_peer_without_settled_engines_is_skipped() {
        let out = maintain_candidates(
            &[("local".into(), vec!["remote".into()])],
            &HashMap::new(),
        );
        assert!(out.is_empty());
    }

    #[test]
    fn self_maintain_is_never_offered() {
        let out = maintain_candidates(
            &[("local".into(), vec!["local".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert!(out.is_empty(), "the handler rejects maintaining self");
    }

    /// Two windows bound to the same peer are ONE relationship. Without the
    /// dedupe each would run its own burst against the same target.
    #[test]
    fn two_windows_on_the_same_pair_collapse_to_one() {
        let out = maintain_candidates(
            &[
                ("local".into(), vec!["remote".into()]),
                ("local".into(), vec!["remote".into()]),
            ],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out.len(), 1);
    }

    /// A group conversation must maintain every participant — maintaining only
    /// the first would leave the rest of the room to drop silently.
    #[test]
    fn every_participant_of_a_group_is_maintained() {
        let out = maintain_candidates(
            &[("local".into(), vec!["r1".into(), "r2".into(), "r3".into()])],
            &engines(&[("local", EnginesStart::Started)]),
        );
        assert_eq!(out.len(), 3);
    }

    /// Two different local peers may each hold their own relationship with the
    /// SAME remote — the pool is per-peer, so those are two distinct
    /// connections and both need maintaining.
    #[test]
    fn the_same_remote_under_two_local_peers_is_two_relationships() {
        let out = maintain_candidates(
            &[
                ("localA".into(), vec!["remote".into()]),
                ("localB".into(), vec!["remote".into()]),
            ],
            &engines(&[
                ("localA", EnginesStart::Started),
                ("localB", EnginesStart::Started),
            ]),
        );
        assert_eq!(out.len(), 2, "per-peer pool ⇒ per-peer maintain");
    }
}

#[cfg(test)]
mod release_candidates_tests {
    use super::release_candidates;
    use std::collections::HashSet;

    fn pair(l: &str, r: &str) -> (String, String) {
        (l.to_string(), r.to_string())
    }

    fn bound(pairs: &[(&str, &str)]) -> HashSet<(String, String)> {
        pairs.iter().map(|(l, r)| pair(l, r)).collect()
    }

    #[test]
    fn a_maintained_pair_with_no_window_left_is_released() {
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[]),
            None,
        );
        assert_eq!(out, vec![pair("local", "remote")]);
    }

    #[test]
    fn a_pair_a_window_still_binds_is_kept() {
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[("local", "remote")]),
            None,
        );
        assert!(out.is_empty(), "a bound conversation must stay maintained");
    }

    /// A second window on the same conversation keeps it alive — closing one of
    /// two chats with the same peer must not stop maintaining it.
    #[test]
    fn one_of_two_windows_closing_keeps_the_relationship() {
        // Both windows collapse to the same pair, so the pair is still bound.
        let out = release_candidates(
            [(pair("local", "remote"), true, false)].into_iter(),
            &bound(&[("local", "remote")]),
            None,
        );
        assert!(out.is_empty());
    }

    /// THE TRAP: the extension keys sessions by remote peer id, so on the
    /// shipped single-local-peer desktop a chat bound to the backend shares the
    /// backend's session. Releasing it would tear down the backend's reconnect
    /// graph while everything still looked connected — Piece C undone.
    #[test]
    fn the_system_backend_is_never_released() {
        let out = release_candidates(
            [(pair("local", "backend"), true, false)].into_iter(),
            &bound(&[]),
            Some("backend"),
        );
        assert!(
            out.is_empty(),
            "releasing B would kill the backend's reconnect graph"
        );
    }

    /// Not established yet, or an execute still in flight — not ours to tear
    /// down on this frame.
    #[test]
    fn unestablished_or_in_flight_pairs_are_left_alone() {
        let out = release_candidates(
            [
                (pair("local", "pending"), false, false),
                (pair("local", "inflight"), true, true),
            ]
            .into_iter(),
            &bound(&[]),
            None,
        );
        assert!(out.is_empty());
    }
}

/// **The late §6.5 arm — the decision that removes the reload.**
///
/// Native because `decide_late_arm` is pure; the wiring that consumes it is
/// behind `cfg(wasm32)` and reads the URL and localStorage, which is exactly why
/// the decision was split out. `crate::adapters::connectivity::late_establish` gates the slot itself.
#[cfg(test)]
mod late_arm_tests {
    use super::*;
    use crate::base::webrtc::{IceServer, WebRtcProvisioning};

    fn prov(node: &str) -> WebRtcProvisioning {
        WebRtcProvisioning {
            node_peer_id: node.to_string(),
            node_addr: format!("ws://{node}.lan:4041"),
            ice_servers: Vec::new(),
            poll_interval_ms: None,
            max_deadline_ms: None,
        }
    }

    /// Tests below were written against node strings; `p` keeps them readable.
    fn p(node: &str) -> Option<WebRtcProvisioning> {
        Some(prov(node))
    }

    /// **The regression, stated as a test.** A fresh profile boots with nothing
    /// resolving, the user adds a rendezvous node, and the very next frame must
    /// arm — no reload. Before this, the seam was a constructor argument and the
    /// whole first session was unreachable: peers met and no message moved.
    #[test]
    fn a_node_chosen_after_boot_arms_without_a_reload() {
        assert_eq!(
            decide_late_arm(true, None, p("2KNodeA").as_ref()),
            LateArm::Armed { node: "2KNodeA".to_string(), replaced: None },
            "a node chosen after boot must arm the running peer, not wait for a reload"
        );
    }

    /// The steady state, hit on every frame after the first. It must be
    /// distinguishable from "nothing to do because nothing is configured", or a
    /// per-frame caller writes and logs forever (AP43).
    #[test]
    fn an_already_armed_slot_is_not_re_armed_every_frame() {
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeA").as_ref()),
            LateArm::AlreadyArmed
        );
        assert_ne!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeA").as_ref()),
            LateArm::NoProvisioning,
            "already armed and nothing configured are different facts — only one \
             of them means the user still has to act"
        );
    }

    /// Switching connectors mid-session re-points the live establisher and names
    /// what it left, so the log can state the transition rather than a bare
    /// "armed" that reads as a first install.
    #[test]
    fn switching_connectors_re_points_the_live_establisher() {
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), p("2KNodeB").as_ref()),
            LateArm::Armed {
                node: "2KNodeB".to_string(),
                replaced: Some("2KNodeA".to_string())
            }
        );
    }

    /// Nothing configured stays nothing configured — this must never invent an
    /// arm, or a profile with no node would report itself reachable and the meet
    /// warning would go silent for the case it exists to cover.
    #[test]
    fn no_provisioning_never_arms() {
        assert_eq!(decide_late_arm(true, None, None), LateArm::NoProvisioning);
        assert_eq!(
            decide_late_arm(true, p("2KNodeA").as_ref(), None),
            LateArm::NoProvisioning,
            "a resolve that stops answering does not disarm what is already \
             working — this session keeps the establisher it has"
        );
    }

    /// **No slot outranks everything**, and it is its own outcome rather than
    /// folded into `NoProvisioning`: the ephemeral in-memory fallback and the
    /// Worker arm have nowhere to install, so a node resolving changes nothing
    /// and the difference is what stops a caller retrying forever.
    #[test]
    fn a_profile_with_no_slot_reports_that_rather_than_a_missing_node() {
        assert_eq!(decide_late_arm(false, None, p("2KNodeA").as_ref()), LateArm::NoSlot);
        assert_eq!(decide_late_arm(false, None, None), LateArm::NoSlot);
        assert_ne!(
            decide_late_arm(false, None, p("2KNodeA").as_ref()),
            LateArm::NoProvisioning,
            "nowhere to install and nothing to install are different problems"
        );
    }

    /// **The same node with new reflectors re-arms.** A connector's §4.5.1
    /// reflectors land a moment after it is added; a decision keyed on the node
    /// alone armed without them and never looked again, which left a reload as
    /// the only way to pick them up.
    #[test]
    fn the_same_node_with_learned_reflectors_re_arms() {
        let bare = prov("2KNodeA");
        let mut learned = prov("2KNodeA");
        learned.ice_servers.push(IceServer {
            urls: vec!["stun:192.168.1.10:3478".to_string()],
            username: None,
            credential: None,
        });
        assert_eq!(
            decide_late_arm(true, Some(&bare), Some(&learned)),
            LateArm::Armed { node: "2KNodeA".to_string(), replaced: Some("2KNodeA".to_string()) },
            "reflectors learned after the add must reach the running establisher"
        );
        assert_eq!(
            decide_late_arm(true, Some(&learned), Some(&learned)),
            LateArm::AlreadyArmed,
            "and once applied, the next frame must be quiet again (AP43)"
        );
    }

    /// Four outcomes, all reachable, none merged — the count asserted so a fifth
    /// cannot quietly reuse one of these.
    #[test]
    fn every_late_arm_outcome_is_reachable_and_distinct() {
        let outcomes = [
            decide_late_arm(false, None, None),
            decide_late_arm(true, None, None),
            decide_late_arm(true, p("n").as_ref(), p("n").as_ref()),
            decide_late_arm(true, None, p("n").as_ref()),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for o in &outcomes {
            assert!(
                seen.insert(format!("{o:?}").split(' ').next().unwrap().to_string()),
                "two inputs collapsed onto the same outcome: {outcomes:?}"
            );
        }
        assert_eq!(seen.len(), 4);
    }
}
