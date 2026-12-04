//! Hosting local peers (P6, the peer half of `boot/peer_hosting`): creating,
//! starting, stopping and deleting them on every arm, attaching the SDKs that
//! finish spawning, and starting each peer's kernel engines.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6); its state
//! is [`PeerHosting`], one field of `EntityApp` (plan §3b Q2).

#[cfg(target_arch = "wasm32")]
use super::*;

/// Peer hosting's state: what the frame carries for local peers that come and
/// go — the three spawned-task inboxes, the engine sweep's memory, and the
/// cross-Worker transport. One field of [`EntityApp`] (plan §3b Q2). The fields
/// are private to this module except the three other owner groups read:
/// `engine_state` and `pending_backend_peers` (connectivity) and
/// `xworker_broker` (action dispatch).
#[cfg(target_arch = "wasm32")]
pub(super) struct PeerHosting {
    /// Pending backend peer registrations from async Tauri IPC results.
    /// Drained each frame in WASM mode.
    pub(super) pending_backend_peers: crate::base::inbox::Inbox<crate::adapters::desktop::tauri_ipc::BackendPeerInfo>,
    /// Pending Worker-SDK attachments from async `WorkerProxy::spawn`
    /// completions (Stage 2B). Drained each frame and integrated into
    /// `peer_manager` via `attach_worker_sdk` ([`crate::base::inbox`]).
    pending_sdk_attachments: crate::base::inbox::Inbox<super::PendingSdkAttachment>,
    /// Durable `frontend-idb` peers whose async `PeerContext` build has
    /// completed and are waiting to be inserted into the primary Direct SDK.
    /// The build (`Peers::build_idb_ctx`) runs in a `spawn_local` off the frame
    /// loop (can't hold `&mut peer_manager` across `build_async().await`); the
    /// completed ctx lands here and is drained under `&mut self` each frame by
    /// [`drain_pending_idb_peers`]. Same defer idiom as
    /// `pending_sdk_attachments`, main-thread flavour.
    pending_idb_peers: crate::base::inbox::Inbox<super::PendingIdbPeer>,
    /// Local peers whose engine start is **settled**, and how it settled.
    /// Engines and the connection pool are **per-peer**, and local peers come
    /// and go (a durable `frontend-idb` peer lands frames after boot, a backend
    /// peer on IPC completion) — so the start is a per-frame lifecycle sweep
    /// ([`sync_peer_engines`]), not a boot one-off, and this map is what keeps
    /// the settled ones from being re-examined every frame.
    ///
    /// The *outcome* is kept, not just membership: `sync_maintained_peers` may
    /// only EXECUTE `maintain-peer` on a peer that actually got engines
    /// (`Started`) — on a Worker-arm peer (`NotApplicable`) the network handler
    /// is unbound and every call would 500.
    pub(super) engine_state: std::collections::HashMap<String, crate::adapters::entity::peers::EnginesStart>,
    /// Cross-Worker MessagePort transport broker. Owns the main-side
    /// control ports for every backend Worker; routes inbound
    /// `xworker://<peer-id>` `OpenChannel` requests by transferring a
    /// fresh `MessageChannel` port pair between source and target
    /// Workers. Main is in the control path (one round-trip per
    /// connect) but not in the data path. Single instance per app.
    pub(super) xworker_broker: std::rc::Rc<entity_wasm_worker_proxy::MessagePortBroker>,
    /// Main-side end of the boot worker's cross-Worker control port,
    /// kept so dynamically-created Frontend peers (`+ Frontend` button,
    /// `peer create frontend` verb) can be registered with the broker
    /// when their `Request::CreatePeer` round-trip completes. `Some`
    /// only in Worker mode after `new_wasm_worker` succeeds.
    boot_control_port: Option<web_sys::MessagePort>,
}

#[cfg(target_arch = "wasm32")]
impl PeerHosting {
    pub(super) fn new(
        pending_backend_peers: crate::base::inbox::Inbox<crate::adapters::desktop::tauri_ipc::BackendPeerInfo>,
        pending_sdk_attachments: crate::base::inbox::Inbox<super::PendingSdkAttachment>,
        xworker_broker: std::rc::Rc<entity_wasm_worker_proxy::MessagePortBroker>,
        boot_control_port: Option<web_sys::MessagePort>,
    ) -> Self {
        Self {
            pending_backend_peers,
            pending_sdk_attachments,
            pending_idb_peers: crate::base::inbox::Inbox::new(),
            engine_state: std::collections::HashMap::new(),
            xworker_broker,
            boot_control_port,
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Create a backend peer via Tauri IPC (WASM only — Tauri IPC is
    /// JS-based). `EntityApp` is wasm-only; there is no native build.
    pub(super) fn handle_create_backend_peer(&mut self, label: Option<String>) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::adapters::desktop::tauri_ipc::is_tauri() {
                tracing::warn!("CreateBackendPeer: not running in Tauri");
                self.writers.event_log
                    .log("Backend peers require Tauri desktop app");
                return;
            }

            let log = self.writers.event_log.clone();
            log.log("Creating backend peer...");

            // We can't mutate peer_manager from inside the async block,
            // so the IPC result is queued and picked up on the next frame
            // via a pending registration queue.
            let pending = self.hosting.pending_backend_peers.clone();

            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::create_backend_peer(label).await {
                    Ok(info) => {
                        tracing::info!(
                            peer_id = %info.peer_id,
                            ws_addr = ?info.ws_addr,
                            "Backend peer created"
                        );
                        log.log(format!(
                            "Backend peer created: {}",
                            &info.peer_id[..12.min(info.peer_id.len())]
                        ));
                        pending.push(info);
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "Failed to create backend peer");
                        log.log(format!("Backend peer creation failed: {}", e));
                    }
                }
            });
        }

    }

    /// Start a backend peer via Tauri IPC.
    pub(super) fn handle_start_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::adapters::desktop::tauri_ipc::is_tauri() { return; }
            let log = self.writers.event_log.clone();
            let pending = self.hosting.pending_backend_peers.clone();
            // Designate this system peer (S) as the backend's manager so B can
            // self-seed S's manager grant (increment 3, step 1).
            let manager_pid = self.peer_manager.system_peer_id().to_string();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::start_backend_peer(&peer_id, &manager_pid).await {
                    Ok(info) => {
                        log.log(format!(
                            "Backend peer started: {}",
                            info.ws_addr.as_deref().unwrap_or("?")
                        ));
                        pending.push(info);
                    }
                    Err(e) => {
                        log.log(format!("Start failed: {}", e));
                    }
                }
            });
        }
    }

    /// Stop a backend peer via Tauri IPC.
    pub(super) fn handle_stop_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::adapters::desktop::tauri_ipc::is_tauri() { return; }
            let log = self.writers.event_log.clone();
            let pending = self.hosting.pending_backend_peers.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::adapters::desktop::tauri_ipc::stop_backend_peer(&peer_id).await {
                    Ok(info) => {
                        log.log("Backend peer stopped");
                        pending.push(info);
                    }
                    Err(e) => {
                        log.log(format!("Stop failed: {}", e));
                    }
                }
            });
        }
    }

    /// Delete a backend peer via Tauri IPC.
    pub(super) fn handle_delete_backend_peer(&self, peer_id: String) {
        #[cfg(target_arch = "wasm32")]
        {
            if !crate::adapters::desktop::tauri_ipc::is_tauri() { return; }
            let log = self.writers.event_log.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = crate::adapters::desktop::tauri_ipc::delete_backend_peer(&peer_id).await {
                    log.log(format!("Delete failed: {}", e));
                }
            });
        }
    }

    /// Integrate Worker SDKs that finished spawning since last frame.
    /// Each attachment becomes a new `Sdk::Worker` in `Peers.sdks`;
    /// the peer it was spawned for is routed via `peer_routes`. Logs
    /// + bumps the peer-registry signal so peer-list views refresh.
    pub(super) fn drain_pending_sdk_attachments(&mut self) {
        let pending: Vec<PendingSdkAttachment> =
            self.hosting.pending_sdk_attachments.drain();
        for p in pending {
            let pid = p.primary_in_sdk.clone();
            let control_port = p.control_port_main_side;
            // Snapshot the full peer-id list BEFORE `peer_mirror`
            // moves into `WorkerPeerStore::new`. Each peer hosted in
            // this Worker becomes independently reachable via
            // `xworker://` (per the upstream multi-peer
            // reachability fix).
            let all_pids_in_worker: Vec<String> = p
                .peer_mirror
                .iter()
                .map(|pi| pi.peer_id.clone())
                .collect();
            let store = crate::adapters::entity::peers_worker::WorkerPeerStore::new(
                p.proxy,
                p.primary_in_sdk,
                p.peer_mirror,
            );
            let idx = self.peer_manager.attach_worker_sdk(store);
            // Register EVERY peer hosted in this Worker against the
            // cross-Worker broker, all pointing at the same control
            // port (clone is cheap — JsValue handle to the same JS
            // MessagePort). Backends spawned via the manual
            // `Worker::new` + `with_control_port` path supply the
            // port; legacy paths leave it None (those Workers stay
            // reachable only via WS).
            //
            // The JS `MessagePort.onmessage` slot is single-valued, so
            // the broker's last `register_peer` call overwrites the
            // prior onmessage handler — harmless because every
            // closure routes via the same `workers` map lookup. See
            // `MessagePortBroker::register_peer` docstring.
            if let Some(port) = control_port {
                for reg_pid in &all_pids_in_worker {
                    self.hosting.xworker_broker.register_peer(reg_pid.clone(), port.clone());
                }
                tracing::info!(
                    primary_pid = %pid,
                    peer_count = all_pids_in_worker.len(),
                    "registered worker peers with xworker broker"
                );
            }
            tracing::info!(
                sdk_idx = idx,
                peer_id = %pid,
                mode = %p.mode.label(),
                "attached worker SDK"
            );
            // No manual per-window dirty-mark: the end-of-frame
            // `peer_registry.sync()` writes the newly-attached peer's
            // registry entity, and every peer-aware window subscribes
            // to that prefix — so they rebuild through the ordinary
            // subscription path, same one-frame latency as the old
            // signal bump.
            self.writers.event_log.log(format!(
                "Attached {} peer {} (SDK #{})",
                p.mode.label(),
                &pid[..12.min(pid.len())],
                idx,
            ));
            let _ = p.label;
        }
    }

    /// The 1a+1b peer-creation gate (MAP §10): why a `CreatePeerWithMode`
    /// must be refused right now, or `None` when it's allowed. Composes this
    /// tab's runtime durability ([`can_persist`](Self::can_persist) — 1a) with
    /// the deployment capability flag read from the session config
    /// (`peer_creation_enabled` — 1b). Both the action handler (hard backstop,
    /// prevents the vault write) and any caller use this single decision so the
    /// guard and the hidden UI never disagree (CR-5).
    pub(super) fn peer_create_refusal(&self) -> Option<&'static str> {
        let enabled = crate::shell::session_config::read(
            &self.peer_manager,
            self.peer_manager.system_peer_id(),
        )
        .peer_creation_enabled;
        crate::shell::session_config::peer_create_refusal_reason(self.can_persist, enabled)
    }

    /// Create a "Frontend" peer — one hosted on the primary SDK.
    ///
    /// Direct primary: create synchronously, persist the seed, set
    /// metadata, spawn the event bridge while we still hold `&mut self`.
    /// Worker primary: spawn the async round-trip; persist when it
    /// lands (the worker host installs its own event bridge).
    ///
    /// The roster is reconciled into the tree registry by the
    /// end-of-frame `peer_registry.sync()` — no signal bump here.
    /// (Backend* modes go through `handle_create_worker_peer_in_new_sdk`.)
    pub(super) fn create_frontend_peer(&mut self, label: Option<String>) {
        // §4.1b: unified `Peers::create_new_peer` — Direct's future
        // resolves synchronously (already-ready) with metadata
        // installed and the event-bridge already spawned; Worker
        // awaits the host round-trip. The caller is uniform across
        // arms.
        let create_future = self.peer_manager.create_new_peer(label.clone());
        let event_log = self.writers.event_log.clone();
        let label_for_persist = label.clone();
        // Worker mode only: hand the spawned future a clone of the
        // boot port + broker Rc so the new Frontend peer can be
        // registered with the xworker broker on success. Without
        // this, runtime-added Frontends are silently unreachable via
        // `xworker://` even though the boot worker's host binds a
        // listener for them (the multi-peer reachability fix).
        // Direct mode leaves both None — nothing to register.
        let xworker_broker = self.hosting.xworker_broker.clone();
        let boot_port = self.hosting.boot_control_port.clone();
        // Roster dual-write (Brick 3): capture the system-peer writer handle +
        // id + the keep BEFORE the spawn (the future can't borrow self).
        // The roster lives on the SYSTEM peer, so writer_handle() (system-bound)
        // is correct here — NOT the per-peer writer_handle_for. The keep is
        // Some only on the Direct arm; awaiting it makes the create durable
        // across an immediate reload.
        let roster_handle = self.peer_manager.writer_handle();
        let roster_sys = self.peer_manager.system_peer_id().to_string();
        let roster_keep = self.peer_manager.keep_unscoped();
        wasm_bindgen_futures::spawn_local(async move {
            match create_future.await {
                Ok((new_pid, seed, _metadata)) => {
                    tracing::info!(peer_id = %new_pid, "Created frontend peer");
                    let keypair = entity_crypto::Keypair::from_seed(seed);
                    crate::adapters::storage::persistence::save_peer(
                        &new_pid,
                        &keypair,
                        label_for_persist.as_deref(),
                    );
                    // Shadow the spawn-list (set A) into the authoritative
                    // roster, keyed on the seed-derived `new_pid` (BUG-A
                    // invariant: identity is always re-derived).
                    if let Some(h) = roster_handle.as_ref() {
                        crate::shell::windowing::roster::put_entry(
                            h,
                            &roster_sys,
                            &crate::shell::windowing::roster::RosterEntry {
                                peer_id: new_pid.clone(),
                                mode: crate::base::peer_mode::PeerMode::Frontend,
                                label: label_for_persist.clone(),
                            },
                        );
                        if let Some(keep) = roster_keep {
                            if let Err(e) = keep.await {
                                tracing::warn!(error = %e, "roster create keep failed (frontend)");
                            }
                        }
                    }
                    if let Some(port) = boot_port {
                        xworker_broker.register_peer(new_pid.clone(), port);
                        tracing::info!(
                            peer_id = %new_pid,
                            "registered runtime-added Frontend with xworker broker"
                        );
                    }
                    event_log.log(format!(
                        "Created peer {}",
                        &new_pid[..12.min(new_pid.len())]
                    ));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "frontend create failed");
                    event_log.log(format!("Create peer failed: {e}"));
                }
            }
        });
    }

    /// Create a durable **this-tab (`frontend-idb`)** peer. The IDB
    /// `PeerContext` build is async (`Peers::build_idb_ctx`), so it runs in a
    /// `spawn_local` off the frame loop; the built ctx lands in
    /// `pending_idb_peers` and is inserted + persisted on a later frame by
    /// [`drain_pending_idb_peers`]. Direct posture only — refused loudly on a
    /// Worker primary (the UI also gates the option to Direct).
    pub(super) fn create_frontend_idb_peer(&self, label: Option<String>) {
        if self.peer_manager.primary_as_direct().is_none() {
            let reason = "persistent this-tab peers require the Direct arm"; // i18n-ignore — internal arm invariant, dev log detail
            tracing::warn!(reason, "frontend-idb create refused");
            self.writers.event_log
                .log(format!("Cannot create peer: {reason}"));
            return;
        }
        let keypair = entity_crypto::Keypair::generate();
        let seed = keypair.secret_key_bytes();
        let new_pid = keypair.peer_id().to_string();
        let queue = self.hosting.pending_idb_peers.clone();
        let event_log = self.writers.event_log.clone();
        // ⛔ B-162: the key is in the vault, and the vault is KEPT (a strict
        // commit), before the build creates `entity-peer-{id}`. Otherwise a
        // crash can keep the database and lose the only key that opens it.
        // The drain saves it again with the same values; a failed build takes
        // it back out.
        crate::adapters::storage::persistence::save_peer_with_mode(
            &new_pid,
            &keypair,
            label.as_deref(),
            crate::base::peer_mode::PeerMode::FrontendIdb,
        );
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = crate::adapters::storage::persistence::keep_peer_vault().await {
                tracing::warn!(error = %e, "durable this-tab peer: the key could not be kept before the build");
            }
            match crate::adapters::entity::peers::Peers::build_idb_ctx(keypair).await {
                Ok(ctx) => {
                    queue.push(PendingIdbPeer { ctx, seed, label });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "durable this-tab peer build failed");
                    crate::adapters::storage::persistence::delete_peer(&new_pid);
                    event_log.log(format!("Create peer failed: {e}"));
                }
            }
        });
    }

    /// Start the kernel extension engines for every local peer that lacks them —
    /// the subscription **delivery** loop and the EXTENSION-NETWORK `PeerLink`
    /// bind (Piece C). Runs once per peer, tracked by `engines_started`.
    ///
    /// **Why a per-frame sweep and not a boot call.** Engines and the connection
    /// pool are both **per-peer** (`PeerShared::remote`) — S→R is a different
    /// connection from P→R — so every local peer that must answer `maintain-peer`
    /// on its own `/{peer}/system/network`, or deliver its tree changes to a
    /// remote subscriber, needs its own start. And local peers arrive *after*
    /// boot: a durable `frontend-idb` peer lands frames later
    /// ([`drain_pending_idb_peers`]), a backend peer on IPC completion. Sweeping
    /// the roster is the one wiring point that cannot miss a creation site —
    /// per-site calls are how half the peers silently end up without engines.
    ///
    /// Cheap: once a peer is settled it costs one `HashSet` hit per frame. Both
    /// *settled* outcomes are recorded — a Worker-arm peer is settled too (its
    /// engines belong in the worker), because leaving it unrecorded would re-run
    /// the router lookup for every Worker peer on every frame, forever. Only
    /// `Unknown` — a peer that may simply not be registered *yet* — is retried.
    pub(super) fn sync_peer_engines(&mut self) {
        use crate::adapters::entity::peers::EnginesStart;
        // S is not guaranteed to appear in `peer_ids()` (same reason
        // `system_overview` unions it in explicitly), and it is the one peer the
        // backend auto-connect drain depends on — so name it rather than assume.
        let mut candidates = self.peer_manager.peer_ids();
        candidates.push(self.peer_manager.system_peer_id().to_string());
        for pid in candidates {
            if self.hosting.engine_state.contains_key(&pid) {
                continue;
            }
            match self.peer_manager.start_engines(&pid) {
                EnginesStart::Started => {
                    self.hosting.engine_state.insert(pid.clone(), EnginesStart::Started);
                    tracing::info!(peer = %pid, "started kernel extension engines");
                }
                EnginesStart::NotApplicable => {
                    self.hosting.engine_state
                        .insert(pid.clone(), EnginesStart::NotApplicable);
                }
                EnginesStart::Unknown => {}
            }
        }
    }

    /// Drain durable `frontend-idb` peers whose async build finished: insert
    /// each into the primary Direct SDK, persist it app-side (vault + roster,
    /// mode `FrontendIdb`), and checkpoint both the roster write and the new
    /// peer's own store so the create survives an immediate reload.
    pub(super) fn drain_pending_idb_peers(&mut self) {
        let drained: Vec<PendingIdbPeer> =
            self.hosting.pending_idb_peers.drain();
        for PendingIdbPeer { ctx, seed, label } in drained {
            let new_pid = match self.peer_manager.insert_built_idb_peer(ctx, label.clone())
            {
                Ok(pid) => pid,
                Err(e) => {
                    tracing::warn!(error = %e, "durable this-tab peer insert failed");
                    self.writers.event_log.log(format!("Create peer failed: {e}"));
                    continue;
                }
            };
            tracing::info!(peer_id = %new_pid, "Created durable this-tab (idb) peer");
            let keypair = entity_crypto::Keypair::from_seed(seed);
            crate::adapters::storage::persistence::save_peer_with_mode(
                &new_pid,
                &keypair,
                label.as_deref(),
                crate::base::peer_mode::PeerMode::FrontendIdb,
            );
            // Roster dual-write (Brick 3) on the SYSTEM peer, keyed on the
            // seed-derived id, mode = FrontendIdb. Checkpoint makes it durable.
            if let Some(h) = self.peer_manager.writer_handle() {
                crate::shell::windowing::roster::put_entry(
                    &h,
                    self.peer_manager.system_peer_id(),
                    &crate::shell::windowing::roster::RosterEntry {
                        peer_id: new_pid.clone(),
                        mode: crate::base::peer_mode::PeerMode::FrontendIdb,
                        label: label.clone(),
                    },
                );
            }
            // Keep the roster write and the NEW peer's own store (its build's
            // writes), so both survive an immediate reload. One wait covers
            // both: `keep` waits on every store this tab holds.
            if let Some(keep) = self.peer_manager.keep_unscoped() {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = keep.await {
                        tracing::warn!(error = %e, "durable this-tab peer: create keep failed");
                    }
                });
            }
            self.writers.event_log.log(format!(
                "Created peer {}",
                &new_pid[..12.min(new_pid.len())]
            ));
        }
    }

    /// Spawn a new Worker SDK that hosts a fresh peer in the requested
    /// backend mode. Generates a keypair on the main thread, persists
    /// it immediately (orphans on spawn failure are benign — user can
    /// delete), then dispatches the worker spawn through
    /// [`spawn_worker_sdk_for_peer_into`].
    pub(super) fn handle_create_worker_peer_in_new_sdk(
        &self,
        label: Option<String>,
        mode: crate::base::peer_mode::PeerMode,
    ) {
        let keypair = entity_crypto::Keypair::generate();
        let peer_id = keypair.peer_id().to_string();
        crate::adapters::storage::persistence::save_peer_with_mode(
            &peer_id,
            &keypair,
            label.as_deref(),
            mode,
        );
        // Roster dual-write (Brick 3): shadow set A into the authoritative
        // roster on the SYSTEM peer. `peer_id` is already the seed-derived id
        // (keypair.peer_id()). Sync fn → spawn the checkpoint await.
        if let Some(h) = self.peer_manager.writer_handle() {
            crate::shell::windowing::roster::put_entry(
                &h,
                self.peer_manager.system_peer_id(),
                &crate::shell::windowing::roster::RosterEntry {
                    peer_id: peer_id.clone(),
                    mode,
                    label: label.clone(),
                },
            );
            if let Some(keep) = self.peer_manager.keep_unscoped() {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = keep.await {
                        tracing::warn!(error = %e, "roster create keep failed (backend)");
                    }
                });
            }
        }
        spawn_worker_sdk_for_peer_into(
            self.hosting.pending_sdk_attachments.clone(),
            Some(self.writers.event_log.clone()),
            peer_id,
            keypair.secret_key_bytes().to_vec(),
            label,
            mode,
            // v11: a newly-created backend peer does not opt into WebRTC — that
            // is a later, explicit UI decision, never inferred here.
            false,
        );
    }

    /// Drain pending backend peer updates from async IPC results.
    /// Handles both new registrations and updates (start/stop changing addresses).
    pub(super) fn drain_pending_backend_peers(&mut self) {
        let pending: Vec<crate::adapters::desktop::tauri_ipc::BackendPeerInfo> = self.hosting.pending_backend_peers.drain();
        for info in pending {
            if self.peer_manager.sdk_primary().peer_metadata(&info.peer_id).is_some() {
                // Existing peer — update metadata (addresses changed on start/stop).
                self.peer_manager.sdk_mut_primary().set_metadata(&info.peer_id, entity_sdk::sdk::PeerMetadata {
                    label: info.label.clone(),
                    persisted: true,
                    listen_addresses: info.listen_addresses(),
                });
            } else {
                // New peer — register it.
                self.peer_manager.register_backend_peer_primary(
                    info.peer_id.clone(),
                    info.label.clone(),
                    info.listen_addresses(),
                );
            }
            self.adopt_backend_rendezvous(&info);
        }
        // No signal bump: the end-of-frame `peer_registry.sync()`
        // reconciles these registered/updated backend peers into the
        // tree registry, which every peer-aware window subscribes to.
    }
}
