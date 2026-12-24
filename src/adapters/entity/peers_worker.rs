//! `WorkerPeerStore` — the Worker arm of the `Peers` facade.
//!
//! Wraps `entity_wasm_worker_proxy::WorkerProxy<WebTransport>` plus the
//! cached subscription state needed to make synchronous-read methods on
//! `Peers` work against the proxy's per-prefix mirror.
//!
//! Only compiles when the `worker` cargo feature is on AND the target is
//! wasm32 (the proxy crate itself is `#![cfg(target_arch = "wasm32")]`).
//!
//! Lifecycle:
//! 1. `main.rs` bootstrap branch spawns the worker via
//!    `WorkerProxy::spawn("/entity-worker.js", init_params).await`.
//! 2. Wraps the resulting proxy in
//!    `WorkerPeerStore::new(proxy, primary_peer_id)`.
//! 3. Stored as `Peers::Worker(...)` and threaded through the app the
//!    same way `Peers::Direct(PeerManager)` is.
//!
//! Each window that wants to render against a prefix calls
//! `peers.watch_prefix(&mut window_watch, pid, prefix)` at spawn time;
//! that translates to `proxy.observe(prefix)` and starts mirroring.
//! Then subsequent `peers.get_entity(pid, path)` calls within the
//! window's render hit the mirror synchronously.

#![cfg(target_arch = "wasm32")]

use std::rc::Rc;

use entity_entity::Entity;
use entity_hash::Hash;
use entity_sdk::PeerMetadata;
use entity_store::LocationEntry;
use entity_wasm_worker_protocol::WirePeerMetadata;
use entity_wasm_worker_proxy::{WebTransport, WorkerProxy};

use crate::adapters::entity::window_watch::WindowWatch;

/// Per-peer info mirrored on the main thread for synchronous palette /
/// peer-selector reads. Populated from `InitParams` at boot; extended
/// by [`WorkerPeerStore::upsert_backend_peer`] (`Request::RegisterBackendPeer`).
#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub peer_id: String,
    pub metadata: PeerMetadata,
    /// True if this peer was loaded via `InitParams` (primary or
    /// additional). Backend peers registered after init are local=false.
    pub local: bool,
}

pub struct WorkerPeerStore {
    /// Shared with bridging tasks spawned by `watch_prefix` and
    /// `dispatch_write`. The proxy itself is not Send/Sync (it holds
    /// `Rc`s); we stay on the main thread.
    proxy: Rc<WorkerProxy<WebTransport>>,
    primary_peer_id: String,
    /// Main-thread mirror of peer-list info that the app reads
    /// synchronously each frame (palette, peer selector, etc.).
    /// Worker side is authoritative; we replicate at boot so we don't
    /// have to round-trip on every render. `Rc<RefCell<...>>` so async
    /// create/delete futures can clone the handle and update the
    /// mirror on completion (Parity-B) without borrowing
    /// `&self` for their full lifetime.
    peers: Rc<std::cell::RefCell<Vec<PeerInfo>>>,
    /// Prefixes this store has been asked to mirror (via `watch_prefix` /
    /// `observe_with_events`). Recorded synchronously at call time —
    /// before the async `observe` resolves — so it reflects subscription
    /// *intent*. Read only by the `audit-worker-reads` lamp to make the
    /// "Worker read of an unsubscribed prefix returns silently empty" leak
    /// loud — the cache mirror only holds subscribed prefixes, so an
    /// uncovered read is the `list_child_pages`/site-mode-toggle bug class
    /// (`feedback_worker_cache_get_needs_subscription`, bitten twice).
    subscribed_prefixes: Rc<std::cell::RefCell<Vec<String>>>,
    /// De-dupe so an uncovered read in a render loop warns once per path,
    /// not every frame (audit lamp only).
    #[cfg_attr(not(feature = "audit-worker-reads"), allow(dead_code))]
    unsubscribed_warned: Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
}

impl WorkerPeerStore {
    pub fn new(
        proxy: WorkerProxy<WebTransport>,
        primary_peer_id: String,
        peers: Vec<PeerInfo>,
    ) -> Self {
        Self {
            proxy: Rc::new(proxy),
            primary_peer_id,
            peers: Rc::new(std::cell::RefCell::new(peers)),
            subscribed_prefixes: Rc::new(std::cell::RefCell::new(Vec::new())),
            unsubscribed_warned: Rc::new(std::cell::RefCell::new(std::collections::HashSet::new())),
        }
    }

    /// Record subscription intent for `prefix` (idempotent). Called
    /// synchronously by `watch_prefix` / `observe_with_events`. Always
    /// recorded (cheap) so the `audit-worker-reads` lamp has ground truth
    /// whenever it is switched on.
    fn record_subscription(&self, prefix: &str) {
        let mut subs = self.subscribed_prefixes.borrow_mut();
        if !subs.iter().any(|p| p == prefix) {
            subs.push(prefix.to_string());
        }
    }

    /// The undo of [`record_subscription`](Self::record_subscription), for a
    /// subscribe the host refused (`B-186`). Without it the lamp counts a
    /// refused prefix as covered, and the one read it exists to catch — a read
    /// of a prefix nothing is mirroring — reads as safe. Prefixes are fully
    /// qualified, and a refusal is a property of the prefix on that peer, so
    /// no other window can hold a live subscription on the same one.
    fn unrecord_subscription(
        subs: &std::cell::RefCell<Vec<String>>,
        prefix: &str,
    ) {
        subs.borrow_mut().retain(|p| p != prefix);
    }

    /// True if any recorded subscription prefix covers `path`. A read of
    /// an uncovered path hits an empty slot in the cache mirror.
    #[cfg(feature = "audit-worker-reads")]
    fn covered_by_subscription(&self, path: &str) -> bool {
        self.subscribed_prefixes
            .borrow()
            .iter()
            .any(|p| path.starts_with(p.as_str()))
    }

    /// Break-glass audit lamp for the unsubscribed-Worker-read leak.
    /// Compiled out unless the `audit-worker-reads` feature is on (the
    /// covering scan is per-render, and some unsubscribed reads are
    /// benign — default-is-correct or write-seeds-cache — so it is an
    /// opt-in hunting tool, not an always-on guard). Warns once per
    /// uncovered path.
    #[cfg(feature = "audit-worker-reads")]
    fn warn_if_unsubscribed(&self, what: &str, path_or_prefix: &str) {
        if self.covered_by_subscription(path_or_prefix) {
            return;
        }
        if self
            .unsubscribed_warned
            .borrow_mut()
            .insert(path_or_prefix.to_string())
        {
            tracing::warn!(
                target = %path_or_prefix,
                op = %what,
                "BREAK-GLASS: Worker-arm {what} on a prefix with no active \
                 subscription — the cache mirror holds only subscribed prefixes, \
                 so this read is silently empty. Register a WindowWatch \
                 (peers.watch_prefix) for this path before reading it.",
            );
        }
    }
    #[cfg(not(feature = "audit-worker-reads"))]
    #[inline]
    fn warn_if_unsubscribed(&self, _what: &str, _path_or_prefix: &str) {}

    pub fn primary_peer_id(&self) -> &str {
        &self.primary_peer_id
    }

    pub fn peer_ids(&self) -> Vec<String> {
        self.peers.borrow().iter().map(|p| p.peer_id.clone()).collect()
    }

    pub fn peer_metadata(&self, peer_id: &str) -> Option<PeerMetadata> {
        self.peers
            .borrow()
            .iter()
            .find(|p| p.peer_id == peer_id)
            .map(|p| p.metadata.clone())
    }

    pub fn has_local_peer(&self, peer_id: &str) -> bool {
        self.peers
            .borrow()
            .iter()
            .any(|p| p.peer_id == peer_id && p.local)
    }

    /// Synchronous read from the cache mirror. Returns `None` if the
    /// path isn't mirrored (no `observe` covers it) or if the cached
    /// `WireEntity` fails to convert back to `Entity` (which would
    /// indicate a protocol-version skew the version handshake should
    /// have caught at boot).
    pub fn cache_get(&self, path: &str) -> Option<Entity> {
        self.warn_if_unsubscribed("cache_get", path);
        let wire = self.proxy.cache_get(path)?;
        match Entity::try_from(wire) {
            Ok(e) => Some(e),
            Err(err) => {
                tracing::warn!(path = %path, error = %err, "cache_get: WireEntity→Entity conversion failed");
                None
            }
        }
    }

    /// ⛔ **The mirror's answer for `path`, with its five cases apart**
    /// (`B-177`, [`crate::adapters::entity::peers::classify_mirror`]). [`Self::cache_get`] folds
    /// *absent*, *not seeded yet* and *not covered* into one `None`; this is
    /// what a read-modify-write and a render must ask instead.
    pub fn cache_read(&self, path: &str) -> crate::adapters::entity::peers::MirrorRead<Entity> {
        let mut unconvertible = false;
        let slots = self.proxy.cache_slots(path).into_iter().map(|slot| {
            let held = slot.held.and_then(|wire| match Entity::try_from(wire) {
                Ok(e) => Some(e),
                Err(err) => {
                    tracing::warn!(path = %path, error = %err, "cache_read: WireEntity→Entity conversion failed");
                    unconvertible = true;
                    None
                }
            });
            (slot.seeded, held)
        });
        let read = crate::adapters::entity::peers::classify_mirror(slots.collect::<Vec<_>>());
        match read {
            crate::adapters::entity::peers::MirrorRead::Here(_) => read,
            _ if unconvertible => crate::adapters::entity::peers::MirrorRead::Unreadable,
            _ => read,
        }
    }

    /// Synchronous prefix-scan over the cache mirror. Conversion errors
    /// drop the offending entry with a warning (same rationale as
    /// `cache_get`).
    pub fn cache_list(&self, prefix: &str) -> Vec<LocationEntry> {
        self.warn_if_unsubscribed("cache_list", prefix);
        self.proxy
            .cache_list(prefix)
            .into_iter()
            .filter_map(|(path, wire_entity)| {
                let hash = match Hash::try_from(&wire_entity.content_hash) {
                    Ok(h) => h,
                    Err(err) => {
                        tracing::warn!(path = %path, error = %err, "cache_list: WireHash→Hash conversion failed");
                        return None;
                    }
                };
                Some(LocationEntry { path, hash })
            })
            .collect()
    }

    /// Cache-derived count of entities under the peer's qualified
    /// prefix. Accurate only insofar as the consumer has subscribed to
    /// the entire peer prefix; partial subscriptions return partial
    /// counts. Phase 3.3 can add a proper L1 `entity_count` round-trip
    /// if a UI needs the authoritative number.
    pub fn entity_count_estimate(&self, peer_id: &str) -> usize {
        let prefix = format!("/{}/", peer_id);
        self.proxy.cache_list(&prefix).len()
    }

    /// Same shape as `entity_count_estimate`; identical for cache-backed
    /// reads since the cache stores one entry per path.
    pub fn path_count_estimate(&self, peer_id: &str) -> usize {
        self.entity_count_estimate(peer_id)
    }

    /// Return a clone of the inner `Rc<WorkerProxy>` for components
    /// that need to dispatch writes / RPCs directly (e.g.
    /// `event_log_writer`'s fire-and-forget appends). Cheap — just an
    /// `Rc::clone`.
    pub fn proxy_handle(&self) -> Rc<WorkerProxy<WebTransport>> {
        self.proxy.clone()
    }

    /// On-demand L1 `list` through the worker — the authoritative prefix
    /// enumeration that does NOT depend on a watch-primed mirror (unlike
    /// [`Self::cache_list`], which returns silently-empty for an
    /// unsubscribed prefix). Issues a `List` round-trip so callers can
    /// enumerate a prefix they never subscribed to (boot-time roster read /
    /// reconcile). Returns a `'static` future for `spawn_local`.
    ///
    /// Bound children only: the probe's raw scan (`Sdk::tree_scan_async`) is its
    /// one caller. Product reads take [`Self::children_async`].
    #[cfg(any(test, feature = "probes"))]
    pub fn list_async(
        &self,
        peer_id: String,
        prefix: String,
    ) -> impl std::future::Future<Output = Result<Vec<LocationEntry>, String>> + 'static {
        let proxy = self.proxy.clone();
        async move {
            let wire = proxy
                .list(peer_id, prefix)
                .await
                .map_err(|e| format!("proxy.list: {e:?}"))?;
            Ok(wire
                .into_iter()
                .filter_map(|w| {
                    // A directory-shaped child (v19) binds nothing, so it is not
                    // a `LocationEntry`. `children_async` is the read that keeps it.
                    let h = w.content_hash.as_ref()?;
                    match Hash::try_from(h) {
                        Ok(hash) => Some(LocationEntry { path: w.path, hash }),
                        Err(err) => {
                            tracing::warn!(path = %w.path, error = %err, "list_async: WireHash→Hash conversion failed");
                            None
                        }
                    }
                })
                .collect())
        }
    }

    /// Create a new peer inside the worker. Awaits the proxy round
    /// trip, then registers the new peer in the main-thread mirror
    /// so palette / peer-selector reads pick it up immediately.
    /// Returns `(peer_id, keypair_seed, metadata)` so the caller can
    /// persist the seed (localStorage) — the host does NOT retain it.
    ///
    /// Protocol-version ladder (this repo's fail-fast map; entry accepted from
    /// entity-core-rust's provisioning-payload co-design):
    ///
    /// > **v11:** `InitParams.webrtc: Option<WireWebRtcConfig>` and per-peer
    /// > `webrtc_enabled: bool`. Provisions the §6.5 WebRTC establisher at the
    /// > §10.3 seam: signaling-node target, ICE servers, negotiation tunables.
    /// > Absent = unchanged v10 behaviour (no establisher installed). Enable is
    /// > per-peer and defaults to false — never inferred from config presence,
    /// > per the v6 lesson. v10 proxies fail fast via the `PROTOCOL_VERSION`
    /// > handshake.
    /// >
    /// > **v12:** the install is *reported back*, per peer — `WireCaps.webrtc_peers`
    /// > on `Response::Ready` (surfaced via `WorkerProxy::capabilities()`) and
    /// > `CreatePeerOk.webrtc_enabled` here. A list/flag *derived from the install
    /// > sites*, not recomputed from the request, so the report can be diffed
    /// > against what was asked and cannot agree by construction. The consumer
    /// > checks it (D13): an enabled peer absent from the report got no establisher.
    ///
    /// A peer created here passes `webrtc_enabled: false`: opting a
    /// runtime-created peer into the mesh is a later, explicit UI decision, and
    /// the wire ladder forbids inferring it from the capability being present.
    pub fn create_peer(
        &self,
        label: Option<String>,
    ) -> impl std::future::Future<Output = Result<(String, [u8; 32], PeerMetadata), String>> + 'static
    {
        let proxy = self.proxy.clone();
        let peers_mirror = self.peers.clone();
        async move {
            let ok = proxy
                .create_peer(label.clone(), false)
                .await
                .map_err(|e| format!("proxy.create_peer: {e:?}"))?;
            // v12: we requested `false`, so the per-peer install report must be
            // false. A `true` here would mean the worker installed an establisher
            // we never asked for — surface it (D13) rather than swallow it.
            if ok.webrtc_active {
                tracing::warn!(
                    peer = %ok.peer_id,
                    "webrtc: create_peer reported an establisher we did not request"
                );
            }
            let seed: [u8; 32] = ok.keypair_seed.as_slice().try_into().map_err(|_| {
                format!(
                    "proxy.create_peer: keypair_seed length {} != 32",
                    ok.keypair_seed.len()
                )
            })?;
            let metadata = PeerMetadata {
                label: ok.metadata.label.clone(),
                persisted: ok.metadata.persisted,
                listen_addresses: ok.metadata.listen_addresses.clone(),
            };
            peers_mirror.borrow_mut().push(PeerInfo {
                peer_id: ok.peer_id.clone(),
                metadata: metadata.clone(),
                local: true,
            });
            Ok((ok.peer_id, seed, metadata))
        }
    }

    /// Delete a peer inside the worker. On success, drops the peer
    /// from the main-thread mirror so palette / peer-selector reads
    /// stop returning it. Returns `true` on success; `false` if the
    /// worker refused (e.g. trying to delete the primary peer).
    pub fn delete_peer(
        &self,
        peer_id: String,
    ) -> impl std::future::Future<Output = Result<bool, String>> + 'static {
        let proxy = self.proxy.clone();
        let peers_mirror = self.peers.clone();
        async move {
            match proxy.delete_peer(peer_id.clone()).await {
                Ok(()) => {
                    peers_mirror.borrow_mut().retain(|p| p.peer_id != peer_id);
                    Ok(true)
                }
                Err(e) => {
                    tracing::warn!(peer_id = %peer_id, error = ?e, "proxy.delete_peer failed");
                    Ok(false)
                }
            }
        }
    }

    /// Update peer metadata (label, persisted flag, listen addresses)
    /// inside the worker. Parity-C, PROTOCOL_VERSION=5. On success,
    /// updates the main-thread mirror so palette / peer-selector reads
    /// pick up the new label immediately.
    ///
    /// The create-peer flow already folds metadata into
    /// `CreatePeerOk` (worker calls `sdk.set_metadata` internally),
    /// so this method exists for future rename / label-edit UI
    /// surfaces, not for any current consumer call site.
    pub fn set_metadata(
        &self,
        peer_id: String,
        metadata: PeerMetadata,
    ) -> impl std::future::Future<Output = Result<(), String>> + 'static {
        let proxy = self.proxy.clone();
        let peers_mirror = self.peers.clone();
        async move {
            let wire = WirePeerMetadata {
                label: metadata.label.clone(),
                persisted: metadata.persisted,
                listen_addresses: metadata.listen_addresses.clone(),
            };
            proxy
                .set_metadata(peer_id.clone(), wire)
                .await
                .map_err(|e| format!("proxy.set_metadata: {e:?}"))?;
            // Mirror update: replace metadata for this peer if present.
            // No-op if peer isn't local-known (worker is authoritative
            // anyway — the call would have errored out there).
            if let Some(info) = peers_mirror
                .borrow_mut()
                .iter_mut()
                .find(|p| p.peer_id == peer_id)
            {
                info.metadata = metadata;
            }
            Ok(())
        }
    }

    /// ⛔ **A Tauri backend peer on the Worker primary**: register it, or update
    /// its metadata if the worker already knows it (`B-193`, the Worker arm of
    /// `drain_pending_backend_peers`, which used to panic here). Register first,
    /// then fall back to `set_metadata`: the inbox can hold the same peer twice
    /// before the first register answers (`list_backend_peers` and
    /// `ensure_system_backend` both push), so the mirror alone cannot say
    /// which call the worker needs. The mirror gains the peer as `local: false`.
    pub fn upsert_backend_peer(
        &self,
        peer_id: String,
        label: Option<String>,
        listen_addresses: Vec<String>,
    ) -> impl std::future::Future<Output = Result<(), String>> + 'static {
        let proxy = self.proxy.clone();
        let peers_mirror = self.peers.clone();
        async move {
            // As the Direct arm: a register records `persisted: false`
            // (`PeerManager::register_backend_peer`), and an update `true`.
            let mut metadata = PeerMetadata {
                label: label.clone(),
                persisted: false,
                listen_addresses: listen_addresses.clone(),
            };
            let registered = proxy
                .register_backend_peer(peer_id.clone(), label, listen_addresses)
                .await;
            if let Err(register_err) = registered {
                metadata.persisted = true;
                let wire = WirePeerMetadata {
                    label: metadata.label.clone(),
                    persisted: metadata.persisted,
                    listen_addresses: metadata.listen_addresses.clone(),
                };
                proxy.set_metadata(peer_id.clone(), wire).await.map_err(|e| {
                    format!("proxy.register_backend_peer: {register_err:?}; then proxy.set_metadata: {e:?}")
                })?;
            }
            let mut mirror = peers_mirror.borrow_mut();
            match mirror.iter_mut().find(|p| p.peer_id == peer_id) {
                Some(info) => info.metadata = metadata,
                None => mirror.push(PeerInfo { peer_id, metadata, local: false }),
            }
            Ok(())
        }
    }

    /// Establish a subscription on `prefix` and bridge its
    /// `NotifyChannel` into the window's dirty flag.
    ///
    /// `proxy.observe(prefix)` returns `(SubHandle, NotifyChannel)`.
    /// The `SubHandle` keeps the subscription alive — dropping it
    /// cancels the worker-side subscription and closes the channel.
    /// We stash it on `WindowWatch.worker_subs` so its lifetime matches
    /// the window.
    ///
    /// The `NotifyChannel` is polled by a spawn_local task that flips
    /// the dirty flag on each notification. When the SubHandle drops
    /// (window close), `NotifyChannel.next().await` returns `None` and
    /// the task exits.
    ///
    /// The **dirty-marking** is conditional on `gate`. The `observe` subscription is registered either
    /// way, so the cache mirror keeps filling for this prefix even while the
    /// gate is closed — which is the whole point (see
    /// [`crate::adapters::entity::window_watch::RebuildGate`]).
    pub fn watch_prefix_gated(
        &self,
        watch: &mut WindowWatch,
        peer_id: String,
        prefix: String,
        gate: Option<crate::adapters::entity::window_watch::RebuildGate>,
    ) {
        self.record_subscription(&prefix);
        let proxy = self.proxy.clone();
        let dirty = watch.flag_gated(gate);
        let watch_handle = watch.worker_subs_slot();
        let refusal = watch.refusal_slot();
        let subs = self.subscribed_prefixes.clone();

        wasm_bindgen_futures::spawn_local(async move {
            // peer_id targets which peer's L1 dispatch the host registers
            // the subscription callback against (PROTOCOL_VERSION=6,
            // §3.8 in the living doc). Without this, the host hardcoded
            // primary's dispatch and non-primary peer subscriptions
            // silently dropped Change events.
            let (sub_handle, mut notify) = match proxy.observe(peer_id.clone(), prefix.clone()).await {
                Ok(pair) => pair,
                Err(err) => {
                    tracing::warn!(peer_id = %peer_id, prefix = %prefix, error = ?err, "observe: subscribe failed");
                    Self::unrecord_subscription(&subs, &prefix);
                    refusal.refuse(&prefix, &err.to_string());
                    return;
                }
            };

            // Stash the handle on the WindowWatch so it lives as long as
            // the window does. If the WindowWatch was dropped between
            // the await above and now, push() is a no-op (slot dropped).
            watch_handle.attach(sub_handle);

            // Bridge notifications to the dirty flag until the
            // subscription closes.
            while notify.next().await.is_some() {
                dirty.mark();
            }
        });
    }

    /// Worker-arm form of [`crate::adapters::entity::peers::Peers::observe_with_events`].
    /// Drives the proxy's `EventChannel` and normalizes per-event
    /// payloads into [`crate::adapters::entity::peers::ChangeOp`] for the consumer
    /// callback. Each delivered event also marks the window's dirty
    /// flag so the DOM rebuild path picks it up.
    pub fn observe_with_events(
        &self,
        watch: &mut WindowWatch,
        peer_id: String,
        prefix: String,
        on_event: std::sync::Arc<dyn Fn(crate::adapters::entity::peers::ChangeOp) + Send + Sync + 'static>,
    ) {
        self.record_subscription(&prefix);
        let proxy = self.proxy.clone();
        let dirty = watch.flag();
        let watch_handle = watch.worker_subs_slot();
        let refusal = watch.refusal_slot();
        let subs = self.subscribed_prefixes.clone();

        wasm_bindgen_futures::spawn_local(async move {
            let (sub_handle, _notify, mut events) =
                match proxy.observe_with_events(peer_id.clone(), prefix.clone()).await {
                    Ok(triple) => triple,
                    Err(err) => {
                        tracing::warn!(
                            peer_id = %peer_id,
                            prefix = %prefix,
                            error = ?err,
                            "observe_with_events: subscribe failed"
                        );
                        Self::unrecord_subscription(&subs, &prefix);
                        refusal.refuse(&prefix, &err.to_string());
                        return;
                    }
                };

            watch_handle.attach(sub_handle);

            while let Some(event) = events.next().await {
                use entity_wasm_worker_proxy::ChangeEvent;
                let op = match event {
                    ChangeEvent::Created { path, .. }
                    | ChangeEvent::Updated { path, .. } => {
                        crate::adapters::entity::peers::ChangeOp::Put { path }
                    }
                    ChangeEvent::Removed { path, .. } => {
                        crate::adapters::entity::peers::ChangeOp::Remove { path }
                    }
                    ChangeEvent::Lagged { count } => {
                        tracing::warn!(
                            peer_id = %peer_id,
                            prefix = %prefix,
                            count = count,
                            "observe_with_events: lagged — consumer resyncing"
                        );
                        crate::adapters::entity::peers::ChangeOp::Resync
                    }
                };
                on_event(op);
                dirty.mark();
            }
        });
    }
}

