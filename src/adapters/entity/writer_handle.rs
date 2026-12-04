//! Cloneable, arm-agnostic write handle for app-tier modules that
//! publish to the system peer's tree.
//!
//! Use this whenever a writer needs to be moved into a spawned future
//! (event log appends, peer-registry bumps, connection records, etc.).
//! The handle owns the underlying transport — `Arc<PeerContext>` for
//! Direct mode or `Rc<WorkerProxy>` for Worker mode — so the call
//! site doesn't need to branch on `Peers` arm or hold a `&Peers`
//! across `.await`.
//!
//! Construct via [`Peers::writer_handle`](crate::adapters::entity::peers::Peers::writer_handle).
//! Both `put` and `remove` are fire-and-forget; failures log via
//! `tracing::warn!` but don't surface to the caller. Consumers that
//! need read-after-write should use `Peers::put_and_wait` instead.
//!
//! ## Why this exists
//!
//! Before this module, each app-tier writer
//! (`event_log_writer`, the since-removed peer-registry signal,
//! `connections`) carried its own dual-arm boilerplate: an
//! `Option<Arc<PeerShared>>` field for Direct, an
//! `Option<Rc<WorkerProxy>>` field for Worker, plus matching cfg
//! gates and a per-call branch. The Worker arm was easy to
//! forget, and a stub-only ("trace stub") Worker arm compiled
//! cleanly while silently no-op'ing — which bit us three times in
//! one session (event_log_writer, the peer-registry signal,
//! connections) before the abstraction landed.
//! See WORKER-MODE-LIVING-DOC §3.7 for the history.

use std::sync::Arc;

use entity_entity::Entity;

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use entity_wasm_worker_proxy::{WebTransport, WorkerProxy};

#[derive(Clone)]
pub enum WriterHandle {
    /// Direct mode: the peer's own `PeerContext`. Tree writes are its
    /// dispatched `system/tree:put` (`B-178` step 5, `B-165`'s one road), so a
    /// write is **kept before it is seen**: on IndexedDB it is readable once
    /// its answer is back, never in the pass that made it
    /// (`same_pass_probe`). A caller that reads its own write back awaits
    /// [`Self::put_wait`]. Errors are logged.
    Direct(Arc<entity_sdk::PeerContext>),
    /// Worker mode: writes spawn a `WorkerProxy::put` (or `::remove`)
    /// fire-and-forget task. The peer_id targets which peer's tree the
    /// write lands in; for app-tier writers this is always the system
    /// peer (captured at handle-construction time).
    #[cfg(target_arch = "wasm32")]
    Worker {
        proxy: Rc<WorkerProxy<WebTransport>>,
        peer_id: String,
    },
}

/// [`WriterHandle::put_over`]'s future: `Send` off wasm, so a native flow
/// spawned on a multi-thread runtime can await it.
#[cfg(not(target_arch = "wasm32"))]
pub type OverFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Over, String>> + Send>>;
#[cfg(target_arch = "wasm32")]
pub type OverFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Over, String>>>>;

/// [`WriterHandle::put_over`]'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// It landed over what was read.
    Bound,
    /// ⛔ The path is no longer what was read. Nothing was written.
    Moved,
}

impl WriterHandle {
    /// Fire-and-forget write at `path`. Direct: the dispatched put, spawned;
    /// its refusal or halt is logged. Worker: spawns `proxy.put` on the local
    /// runtime; the consumer-side `tree` reflects the value once the worker
    /// round-trips a Change event back through any covering subscription
    /// (~10–20 ms). ⛔ On wasm neither arm's write is visible to the code
    /// right after this call: a caller that needs the value read back first
    /// awaits [`Self::put_wait`].
    pub fn put(&self, path: String, entity: Entity) {
        match self {
            WriterHandle::Direct(ctx) => {
                let (fut, id) = (ctx.put(path.clone(), entity), fence::begin());
                run_local(async move {
                    let kept = match fut.await {
                        Ok((_, entity_store::WriteOutcome::Committed)) => true,
                        Ok((_, halted)) => {
                            tracing::warn!(?halted, path = %path, "writer: direct put landed, a consumer halted");
                            true
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, path = %path, "writer: direct put refused");
                            false
                        }
                    };
                    fence::end(id, kept);
                });
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let wire = match entity_wasm_worker_protocol::WireEntity::try_from(entity) {
                    Ok(w) => w,
                    Err(err) => {
                        tracing::warn!(error = %err, path = %path, "writer: WireEntity conversion failed");
                        return;
                    }
                };
                let proxy_clone = proxy.clone();
                let pid = peer_id.clone();
                let path_for_log = path.clone();
                let id = fence::begin();
                wasm_bindgen_futures::spawn_local(async move {
                    let result = proxy_clone.put(pid, path, wire).await;
                    if let Err(err) = &result {
                        tracing::warn!(error = ?err, path = %path_for_log, "writer: worker put failed");
                    }
                    fence::end(id, result.is_ok());
                });
            }
        }
    }

    /// Store a **content-addressed entity with no tree binding** — a
    /// `system/content/blob` or `system/content/chunk` behind a site asset's
    /// `pointer` payload (content-site §4's `[MUST]`, EMBED §3's union).
    ///
    /// **Why there is no path.** A pointer names a blob by hash and nothing
    /// else; giving it a tree key would invent a second address for a thing
    /// that already has one, and a projection that then enumerated the tree
    /// would publish it twice. The content store is where the content
    /// extension's own entities live, and `ContentStore::put` is
    /// content-addressed, so this is idempotent — the same figure across two
    /// sites lands once.
    ///
    /// **Answered**: `Ok` once the store holds it — the one content write; there is no fire-and-forget
    /// twin, so nothing can bind a path to bytes not yet kept (`B-165`).
    /// Direct: `put_content_async`, scoped and kept before it answers. Worker: the proxy's `content_put`,
    /// which the host answers after the put is kept (K-55).
    pub async fn content_put_kept(&self, entity: Entity) -> Result<(), String> {
        match self {
            // Scoped, and answered once kept (`StoreAccess::put_content_async`, K-55).
            WriterHandle::Direct(ctx) => ctx.store().put_content_async(entity).await.map(|_| ()).map_err(|e| e.to_string()),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let wire = entity_wasm_worker_protocol::WireEntity::try_from(entity)
                    .map_err(|e| format!("the entity did not encode for the worker: {e}"))?;
                proxy
                    .content_put(peer_id.clone(), wire)
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("the worker did not keep it: {e}"))
            }
        }
    }

    /// **Whether this arm can hold content-addressed bytes at all** — the
    /// single predicate for the bound [`Self::content_put_kept`] and
    /// [`Self::content_get`] both document.
    ///
    /// ⛔ It exists because a caller that only sees `content_get() == None`
    /// cannot tell *"not fetched yet"* from *"this arm will never hold it"*,
    /// and those two owe a person completely different sentences — one is a
    /// wait, the other is *change your storage mode* (`AP40`). `B-62`
    /// increment 6b made the difference load-bearing: §2.1 puts an app's own
    /// document in **content** (R3), so on the Worker arm a release's payload
    /// falls into exactly this gap and the app cannot be opened at all.
    ///
    /// ✅ **True on both arms since `B-72`**: the Worker arm holds content in
    /// the worker's store and reaches it through the proxy's v13 verbs. There
    /// it is held *after an await* — the synchronous reads below cannot see
    /// it ([`Self::answers_content_sync`]).
    pub fn holds_content(&self) -> bool {
        true
    }

    /// Whether the synchronous content reads ([`Self::content_get`],
    /// [`Self::content_has`], [`Self::closure_held`]'s first answer) can see
    /// what this arm holds. Direct: yes. Worker: no, the store is in the
    /// worker; ask with an await ([`Self::content_load`],
    /// [`Self::content_held`]) and never read their `None` / `false` as absent.
    pub fn answers_content_sync(&self) -> bool {
        match self {
            WriterHandle::Direct(_) => true,
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => false,
        }
    }

    /// Read a content-addressed entity back by hash — the paired half of
    /// [`Self::content_put_kept`], and what a site asset's `pointer` payload is
    /// resolved through.
    ///
    /// `None` on the Worker arm, which cannot answer synchronously
    /// ([`Self::answers_content_sync`]), and `None` on Direct
    /// when the blob simply is not held yet — or is held and still being read,
    /// through the SDK's copy (B-161, K-57). **Those are the same value and
    /// different facts**; the distinction is drawn one layer up, by
    /// `asset_store::ResolveError`, which is where a caller has something to
    /// say about it.
    pub fn content_get(&self, hash: &entity_hash::Hash) -> Option<Entity> {
        match self {
            WriterHandle::Direct(ctx) => ctx.store().get_by_hash(hash),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => None,
        }
    }

    /// [`Self::content_get`] for a caller that can await: reads a held large
    /// body the store keeps on disk, where `content_get` answers `None`
    /// (`DESIGN-2026-11-15-b`). Worker: the proxy's `content_get`, which the
    /// host answers with an awaited load (`B-72`).
    /// ⛔ `Err` is *held and could not be read* (quarantined, a failed read, or
    /// on Worker no answer) — never treat it as absent, which invites a write
    /// over it.
    pub async fn content_load(&self, hash: &entity_hash::Hash) -> entity_store::LoadResult {
        match self {
            WriterHandle::Direct(ctx) => ctx.store().load_by_hash(hash).await,
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                match proxy.content_get(peer_id.clone(), (*hash).into()).await {
                    Ok(Some(wire)) => Entity::try_from(wire)
                        .map(Some)
                        .map_err(|e| entity_store::StoreError::Internal(format!("the worker's entity did not decode: {e}"))),
                    Ok(None) => Ok(None),
                    Err(e) => Err(entity_store::StoreError::Internal(format!("the worker did not answer: {e}"))),
                }
            }
        }
    }

    /// [`Self::content_has`] for a caller that can await, and the only form
    /// the Worker arm answers (the proxy's `content_has`). `Err` = no answer:
    /// never read it as *not held*.
    pub async fn content_held(&self, hash: &entity_hash::Hash) -> Result<bool, String> {
        match self {
            WriterHandle::Direct(_) => Ok(self.content_has(hash)),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => proxy
                .content_has(peer_id.clone(), (*hash).into())
                .await
                .map_err(|e| format!("the worker did not answer: {e}")),
        }
    }

    /// The entity at `path`, read with an await wherever its body may be on disk
    /// — **the arm-agnostic read for a caller that can await** (an action, a
    /// spawned flow). Direct: the binding, then `ContentStore::load`, so a large
    /// body the store keeps on disk is read rather than answered `None` (`B-153`).
    /// Worker: the worker's own tree `get` (OPFS reads a large body in place).
    /// `Ok(None)` = nothing bound at `path`. ⛔ `Err` = bound, and it could not
    /// be read (Direct: quarantined or a failed read; Worker: the request
    /// failed) — say *could not be read*, never *absent*.
    pub async fn load_at(&self, path: &str) -> entity_store::LoadResult {
        match self {
            // The index's waiting read, then the body's (`StoreAccess::load`).
            WriterHandle::Direct(ctx) => ctx.store().load(path).await,
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                match proxy.get(peer_id.clone(), path.to_string()).await {
                    Ok(Some(wire)) => Entity::try_from(wire)
                        .map(Some)
                        .map_err(|e| entity_store::StoreError::Internal(format!("the worker's entity did not decode: {e}"))),
                    Ok(None) => Ok(None),
                    Err(e) => Err(entity_store::StoreError::Internal(format!("the worker did not answer: {e}"))),
                }
            }
        }
    }

    /// ⭐ **Every binding under `prefix`, at any depth, read awaited** — the deep
    /// listing a flow that must not miss a descendant makes (`B-193` R6: a
    /// site's pages, for its nav and its delete). Walked over the L1 `list` on
    /// both arms, one level at a time: a child with a hash is a binding, and a
    /// child with `has_children` is listed in turn, so a section with no page of
    /// its own is walked through rather than missed. On Worker that needs
    /// PROTOCOL_VERSION=19 (`B-93`(1)); before it the wire dropped such a child.
    ///
    /// Not a mirror read: a binding another tab made is here once the store has
    /// it. `(path, hash)`, sorted by path. `Err` = a level could not be listed,
    /// and the caller says so rather than acting on part of the set.
    pub async fn bound_paths_under(&self, prefix: &str) -> Result<Vec<(String, entity_hash::Hash)>, String> {
        let mut out = Vec::new();
        let mut levels = vec![if prefix.ends_with('/') { prefix.to_string() } else { format!("{prefix}/") }];
        while let Some(level) = levels.pop() {
            for (path, hash, has_children) in self.children_at(&level).await? {
                if let Some(h) = hash {
                    out.push((path.clone(), h));
                }
                if has_children {
                    levels.push(format!("{path}/"));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// One level of [`Self::bound_paths_under`]: the L1 `list`, rooted paths.
    async fn children_at(&self, level: &str) -> Result<Vec<(String, Option<entity_hash::Hash>, bool)>, String> {
        match self {
            WriterHandle::Direct(ctx) => Ok(ctx
                .list(level)
                .await
                .map_err(|e| format!("list {level}: {e}"))?
                .into_iter()
                .map(|e| (format!("{level}{}", e.name), e.hash, e.has_children))
                .collect()),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => proxy
                .list(peer_id.clone(), level.to_string())
                .await
                .map_err(|e| format!("list {level}: {e:?}"))?
                .into_iter()
                .map(|w| {
                    let hash = match &w.content_hash {
                        Some(h) => Some(entity_hash::Hash::try_from(h).map_err(|e| format!("{}: {e}", w.path))?),
                        None => None,
                    };
                    Ok((w.path, hash, w.has_children))
                })
                .collect(),
        }
    }

    /// A blob and every chunk of it this peer holds, read with
    /// [`Self::content_load`] — **the async step before a synchronous
    /// reassembly.** Hand the result to a `lookup` closure
    /// (`|h| closure.iter().find(..)`) and the pure resolvers
    /// (`assets::resolve_entry`, `release::resolve_payload`, `asset_store::resolve`)
    /// run unchanged over bytes that were cold. What is not held is simply
    /// absent, so the resolver reports it missing exactly as before.
    /// A blob that could not be read is an empty closure (the caller held it,
    /// so empty is *unreadable*); a chunk that could not be read is left out,
    /// and the resolver names it.
    pub async fn load_closure(&self, blob: &entity_hash::Hash) -> Vec<Entity> {
        match self.load_closure_outcome(blob).await {
            ClosureLoad::Ready(c) => c,
            ClosureLoad::Absent | ClosureLoad::Unreadable => Vec::new(),
        }
    }

    /// [`Self::load_closure`] with *not held* kept apart from *could not be
    /// read*: on the Worker arm a caller cannot ask first (`B-72`), so the load
    /// is the question.
    pub async fn load_closure_outcome(&self, blob: &entity_hash::Hash) -> ClosureLoad {
        let blob_entity = match self.content_load(blob).await {
            Ok(Some(e)) => e,
            Ok(None) => return ClosureLoad::Absent,
            Err(e) => {
                tracing::warn!(blob = %blob.to_hex(), error = %e, "load_closure: the blob could not be read");
                return ClosureLoad::Unreadable;
            }
        };
        let chunks = crate::adapters::storage::blob::chunk_hashes_of(&blob_entity).unwrap_or_default();
        let mut out = Vec::with_capacity(chunks.len() + 1);
        out.push(blob_entity);
        for ch in &chunks {
            match self.content_load(ch).await {
                Ok(Some(e)) => out.push(e),
                Ok(None) => {}
                Err(e) => tracing::warn!(chunk = %ch.to_hex(), error = %e, "load_closure: a chunk could not be read"),
            }
        }
        ClosureLoad::Ready(out)
    }

    /// Whether this peer holds `blob` **and every chunk of it**, without reading
    /// a chunk: the question *can this be read with an await*, as opposed to
    /// *must it be fetched*. The blob entity is read when it is in memory, for
    /// its chunk list.
    ///
    /// ⛔ **Held and not in memory is HELD.** Since core step 5 (e) every body is
    /// on disk after a boot, the blob entity too, and its first synchronous read
    /// answers *loading*. Read as *not held*, that skipped the warm that reads it,
    /// and a site's figure or an app's payload was missing on the first render
    /// after a reload. The chunks are then not checked here: the warm loads the
    /// closure, and a resolver names a chunk it lacks.
    ///
    /// Worker: **true** — this arm cannot answer synchronously, so the caller
    /// warms, and the warm says whether it was held ([`WarmClosures::absent`]).
    pub fn closure_held(&self, blob: &entity_hash::Hash) -> bool {
        if !self.answers_content_sync() {
            return true;
        }
        if !self.content_has(blob) {
            return false;
        }
        match self.content_get(blob) {
            Some(blob_entity) => crate::adapters::storage::blob::chunk_hashes_of(&blob_entity)
                .is_ok_and(|chunks| chunks.iter().all(|h| self.content_has(h))),
            None => true,
        }
    }

    /// [`Self::closure_held`] for a caller that can await, answered on both
    /// arms: on the Worker arm the blob and each chunk are asked through the
    /// proxy (`B-72`), where the synchronous form can only say *warm it*.
    /// No answer reads as *not held yet*; a held blob that cannot be read is
    /// held.
    pub async fn closure_held_awaited(&self, blob: &entity_hash::Hash) -> bool {
        if self.answers_content_sync() {
            return self.closure_held(blob);
        }
        if !self.content_held(blob).await.unwrap_or(false) {
            return false;
        }
        let Ok(Some(blob_entity)) = self.content_load(blob).await else {
            return true;
        };
        let Ok(chunks) = crate::adapters::storage::blob::chunk_hashes_of(&blob_entity) else {
            return true;
        };
        for ch in &chunks {
            if !self.content_held(ch).await.unwrap_or(false) {
                return false;
            }
        }
        true
    }

    /// Whether this peer holds `hash`, without reading the body. Ask this,
    /// never `content_get(..).is_none()`: a held large body need not be in
    /// memory (`DESIGN-2026-11-15-b`), and *not in memory* read as *not held*
    /// is a fetch from the network for bytes we already have. `false` on the
    /// Worker arm, which cannot answer synchronously: there ask
    /// [`Self::content_held`] ([`Self::answers_content_sync`]).
    pub fn content_has(&self, hash: &entity_hash::Hash) -> bool {
        match self {
            WriterHandle::Direct(ctx) => ctx.store().has_content(hash),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => false,
        }
    }

    /// Binding-safe content-store reclaim: drop the blob `hash` **iff** no
    /// live path still binds it (`entity_sdk::content_remove_if_unbound` —
    /// GUIDE-GC pitfall #1). Fire-and-forget; used by app-level retention
    /// policies (bounded save-state) to reclaim the superseded blobs the
    /// append-only content store would otherwise keep forever. A live set it
    /// cannot read (a cold body that fails to load, an index that cannot be
    /// scanned) keeps the blob (`K-57`, `B-167`).
    ///
    /// Direct (IDB) arm only — that's where games run, and where the
    /// content store reclaims a real per-record delete. The Worker/OPFS
    /// arm is a no-op here (its remove would be a soft delete pending log
    /// compaction, and the proxy has no content-remove verb yet); growth
    /// there is bounded later by kernel GC, not this handle.
    pub fn content_remove(&self, hash: entity_hash::Hash) {
        match self {
            WriterHandle::Direct(ctx) => {
                // The SDK's own reclaim (`PeerContext::content_remove`): no `PeerShared` here (`B-165`).
                let ctx = ctx.clone();
                run_local(async move {
                    let outcome = ctx.content_remove(&hash).await;
                    tracing::trace!(?outcome, hash = %hash.to_hex(), "writer: content_remove");
                });
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => {
                tracing::debug!(
                    hash = %hash.to_hex(),
                    "writer: content_remove skipped on Worker arm (no proxy verb; \
                     OPFS reclaim is kernel-GC's job)"
                );
            }
        }
    }

    /// Awaitable write at `path` — resolves once the write has been
    /// applied by the owning store (Direct: once the dispatched put has kept
    /// it; Worker: after the worker round-trips the put), so a
    /// dispatch created *after* awaiting this observes the value.
    ///
    /// This is the ordering primitive the compute-program tick
    /// pipeline needs (`program_host`): the step's state write must be
    /// visible before the display projection evals `lookup/tree` reads
    /// it. Plain [`WriterHandle::put`] can't promise that on the
    /// Worker arm (it spawns the proxy put fire-and-forget). Errors
    /// surface to the caller instead of only logging.
    pub fn put_wait(
        &self,
        path: String,
        entity: Entity,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>> {
        match self {
            WriterHandle::Direct(ctx) => {
                let fut = ctx.put(path.clone(), entity);
                Box::pin(async move { fut.await.map(|_| ()).map_err(|e| format!("direct put {path}: {e}")) })
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let proxy = proxy.clone();
                let pid = peer_id.clone();
                Box::pin(async move {
                    let wire = entity_wasm_worker_protocol::WireEntity::try_from(entity)
                        .map_err(|e| format!("WireEntity conversion {path}: {e}"))?;
                    proxy
                        .put(pid, path.clone(), wire)
                        .await
                        .map(|_| ())
                        .map_err(|e| format!("worker put {path}: {e:?}"))
                })
            }
        }
    }

    /// **A write bound to what was read** (`B-178`): it lands only if `path`
    /// is still bound to `expected`, or is still unbound when `expected` is
    /// `None` (CAS-create). Anything else answers [`Over::Moved`] and writes
    /// nothing. Use [`crate::adapters::entity::peers::Peers::rewrite`], which re-reads and
    /// re-applies, rather than calling this directly.
    ///
    /// Direct: the dispatched `ctx.put_cas`, whose `expected_hash` the tree
    /// handler checks under the write (`409` = [`Over::Moved`]). Kept before it
    /// is seen, as [`Self::put`]. Worker: `proxy.put_cas`.
    pub fn put_over(
        &self,
        path: String,
        entity: Entity,
        expected: Option<entity_hash::Hash>,
    ) -> OverFuture {
        match self {
            WriterHandle::Direct(ctx) => {
                let fut = ctx.put_cas(path.clone(), entity, expected);
                Box::pin(async move {
                    match fut.await {
                        Ok((_, entity_store::WriteOutcome::Committed)) => Ok(Over::Bound),
                        Ok((_, halted)) => {
                            tracing::warn!(?halted, path = %path, "writer: bound put landed, a consumer halted");
                            Ok(Over::Bound)
                        }
                        Err(entity_sdk::SdkError::Conflict { .. }) => Ok(Over::Moved),
                        Err(e) => Err(format!("direct put {path}: {e}")),
                    }
                })
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let (proxy, pid) = (proxy.clone(), peer_id.clone());
                Box::pin(async move {
                    let wire = entity_wasm_worker_protocol::WireEntity::try_from(entity)
                        .map_err(|e| format!("WireEntity conversion {path}: {e}"))?;
                    let expected = entity_wasm_worker_protocol::WireHash::from(expected.unwrap_or_else(entity_hash::Hash::zero));
                    match proxy.put_cas(pid, path.clone(), wire, expected).await {
                        Ok(Ok(_)) => Ok(Over::Bound),
                        Ok(Err(_moved)) => Ok(Over::Moved),
                        Err(e) => Err(format!("worker put {path}: {e:?}")),
                    }
                })
            }
        }
    }

    /// **A remove bound to what was read** (`B-184`): it lands only while
    /// `path` is still bound to `expected`; bound to anything else, or to
    /// nothing, it answers [`Over::Moved`] and removes nothing. Use
    /// [`crate::adapters::entity::peers::Peers::remove_if`], which re-reads and
    /// asks again, rather than calling this directly.
    ///
    /// Direct: the dispatched `ctx.remove_cas` (`409` = [`Over::Moved`]).
    /// Worker: `proxy.remove_cas`.
    pub fn remove_over(&self, path: String, expected: entity_hash::Hash) -> OverFuture {
        match self {
            WriterHandle::Direct(ctx) => {
                let fut = ctx.remove_cas(&path, expected);
                Box::pin(async move {
                    match fut.await {
                        Ok(()) => Ok(Over::Bound),
                        Err(entity_sdk::SdkError::Conflict { .. }) => Ok(Over::Moved),
                        Err(e) => Err(format!("direct remove {path}: {e}")),
                    }
                })
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let (proxy, pid) = (proxy.clone(), peer_id.clone());
                Box::pin(async move {
                    let expected = entity_wasm_worker_protocol::WireHash::from(expected);
                    match proxy.remove_cas(pid, path.clone(), expected).await {
                        Ok(None) => Ok(Over::Bound),
                        Ok(Some(_moved)) => Ok(Over::Moved),
                        Err(e) => Err(format!("worker remove {path}: {e:?}")),
                    }
                })
            }
        }
    }

    /// Fire-and-forget remove at `path`. Same shape as `put`.
    pub fn remove(&self, path: String) {
        match self {
            WriterHandle::Direct(ctx) => {
                let (fut, id) = (ctx.remove(&path), fence::begin());
                run_local(async move {
                    let result = fut.await;
                    if let Err(e) = &result {
                        tracing::warn!(error = %e, path = %path, "writer: direct remove refused");
                    }
                    fence::end(id, result.is_ok());
                });
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let proxy_clone = proxy.clone();
                let pid = peer_id.clone();
                let path_for_log = path.clone();
                let id = fence::begin();
                wasm_bindgen_futures::spawn_local(async move {
                    let result = proxy_clone.remove(pid, path).await;
                    if let Err(err) = &result {
                        tracing::warn!(error = ?err, path = %path_for_log, "writer: worker remove failed");
                    }
                    fence::end(id, result.is_ok());
                });
            }
        }
    }
}

/// ⛔ **The writes [`WriterHandle`] has spawned and not yet had answered**
/// (`B-178` step 5). A Direct write is dispatched and kept before it is seen,
/// so until its answer a store mark (`save_ack::Written`, `keep`) cannot see
/// it at all: it has not been polled, and nothing is queued. *Saved* taken
/// then would be said about a write that has not happened. Every spawned tree
/// write takes a number here; a mark holds the range taken between its start
/// and its end, and waits on it ([`settled`]).
///
/// Per thread: writes are spawned on the thread that runs the page.
pub mod fence {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::task::Waker;

    #[derive(Default)]
    struct State {
        next: u64,
        outstanding: BTreeSet<u64>,
        /// Failed writes, kept for the marks that may still ask; the oldest
        /// go first (a mark asks about writes it watched being spawned).
        failed: BTreeSet<u64>,
        waiting: Vec<Waker>,
    }

    const FAILED_KEPT: usize = 1024;

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State::default());
    }

    /// The number the next spawned write will take: a mark's bound.
    pub fn now() -> u64 {
        STATE.with(|s| s.borrow().next)
    }

    /// A spawned write starts. Answer it with [`end`].
    pub fn begin() -> u64 {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let id = s.next;
            s.next += 1;
            s.outstanding.insert(id);
            id
        })
    }

    /// Write `id` was answered: `ok` = kept.
    pub fn end(id: u64, ok: bool) {
        let waiting = STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.outstanding.remove(&id);
            if !ok {
                s.failed.insert(id);
                while s.failed.len() > FAILED_KEPT {
                    s.failed.pop_first();
                }
            }
            std::mem::take(&mut s.waiting)
        });
        waiting.into_iter().for_each(Waker::wake);
    }

    /// Where the writes numbered `from..to` are.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Range {
        Answered,
        InFlight,
        /// At least one was refused: nothing it carried was kept.
        Refused,
    }

    pub fn range(from: u64, to: u64) -> Range {
        STATE.with(|s| {
            let s = s.borrow();
            if s.failed.range(from..to).next().is_some() {
                Range::Refused
            } else if s.outstanding.range(from..to).next().is_some() {
                Range::InFlight
            } else {
                Range::Answered
            }
        })
    }

    /// The writes in flight now: what a barrier with no mark waits on.
    pub fn in_flight() -> Vec<u64> {
        STATE.with(|s| s.borrow().outstanding.iter().copied().collect())
    }

    /// Resolves once every write in `ids` has been answered: `false` if one
    /// was refused.
    pub async fn all_kept(ids: Vec<u64>) -> bool {
        std::future::poll_fn(|cx| {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                if ids.iter().any(|id| s.outstanding.contains(id)) {
                    s.waiting.push(cx.waker().clone());
                    std::task::Poll::Pending
                } else {
                    std::task::Poll::Ready(!ids.iter().any(|id| s.failed.contains(id)))
                }
            })
        })
        .await
    }

    /// Spawn a flow of writes as ONE numbered write: a mark taken after this
    /// call waits for the whole flow, and `false` from it is a refusal. For an
    /// order the writes need (write the new binding, THEN remove the old one).
    pub fn spawn_tracked(flow: impl std::future::Future<Output = bool> + 'static) {
        let id = begin();
        super::run_local(async move { end(id, flow.await) });
    }

    /// Resolves once every write numbered `from..to` has been answered.
    pub async fn settled(from: u64, to: u64) -> Range {
        std::future::poll_fn(|cx| match range(from, to) {
            Range::InFlight => {
                STATE.with(|s| s.borrow_mut().waiting.push(cx.waker().clone()));
                std::task::Poll::Pending
            }
            done => std::task::Poll::Ready(done),
        })
        .await
    }
}

/// What [`WriterHandle::load_closure_outcome`] found.
pub enum ClosureLoad {
    /// The blob and every chunk this peer holds (a missing chunk is left out;
    /// the resolver names it).
    Ready(Vec<Entity>),
    /// The blob is not held.
    Absent,
    /// The blob is held and could not be read.
    Unreadable,
}

/// Blob closures a **synchronous render** needs, read ahead of it.
///
/// A render cannot await, and a large body the store keeps on disk can only be
/// read by an await (`DESIGN-2026-11-15-b`). So a render that finds a blob held
/// but not readable asks [`Self::warm`], draws its waiting state, and is marked
/// dirty when the closure lands; the next render finds it with [`Self::get`].
/// The owner releases what it no longer shows ([`Self::retain`], [`Self::forget`]):
/// this holds bytes, and it is bounded by what is on screen, not by the store.
#[derive(Clone, Default)]
pub struct WarmClosures(std::rc::Rc<std::cell::RefCell<WarmInner>>);

#[derive(Default)]
struct WarmInner {
    ready: std::collections::HashMap<entity_hash::Hash, std::rc::Rc<Vec<Entity>>>,
    loading: std::collections::HashSet<entity_hash::Hash>,
    /// ⛔ Warms whose blob could not be read (`B-153` M9). Not *loading*: a read
    /// that came back empty was cached as a closure with nothing in it, and a
    /// render waited on it for good. Not retried by [`WarmClosures::warm`] (a
    /// render that re-asks every frame would read the disk every frame); it is
    /// retried once it is released — [`WarmClosures::forget`],
    /// or a sweep/retain after the render stopped asking for it.
    failed: std::collections::HashSet<entity_hash::Hash>,
    /// Warms that found the blob **not held** (`B-72`). Only the Worker arm
    /// warms without asking first, so this is how its render learns *fetch it*
    /// rather than *unreadable*. Released like `failed`.
    absent: std::collections::HashSet<entity_hash::Hash>,
    /// Asked for since the last [`WarmClosures::sweep`].
    used: std::collections::HashSet<entity_hash::Hash>,
    /// Closures that have landed, ever: an owner that re-renders only on a
    /// changed output compares this ([`WarmClosures::landed`]).
    landed: u64,
}

impl WarmClosures {
    pub fn new() -> Self {
        Self::default()
    }

    /// The loaded closure of `blob`, if [`Self::warm`] has finished it. Marks it
    /// used, for [`Self::sweep`].
    pub fn get(&self, blob: &entity_hash::Hash) -> Option<std::rc::Rc<Vec<Entity>>> {
        let mut inner = self.0.borrow_mut();
        inner.used.insert(*blob);
        inner.ready.get(blob).cloned()
    }

    /// Did the last warm of `blob` fail to read it? An **answer**, not a wait:
    /// draw an error, never *loading*. Marks it used, as [`Self::get`] does.
    pub fn failed(&self, blob: &entity_hash::Hash) -> bool {
        let mut inner = self.0.borrow_mut();
        inner.used.insert(*blob);
        inner.failed.contains(blob)
    }

    /// Did the last warm of `blob` find it **not held**? Then the caller fetches
    /// it (or says there is nowhere to), and [`Self::forget`]s it once it is
    /// held. Marks it used, as [`Self::get`] does.
    pub fn absent(&self, blob: &entity_hash::Hash) -> bool {
        let mut inner = self.0.borrow_mut();
        inner.used.insert(*blob);
        inner.absent.contains(blob)
    }

    /// Read `blob`'s closure unless it is loaded, loading, or failed; `on_ready`
    /// runs once it lands or fails (mark the window dirty there).
    pub fn warm(&self, writer: &WriterHandle, blob: entity_hash::Hash, on_ready: impl FnOnce() + 'static) {
        {
            let mut inner = self.0.borrow_mut();
            inner.used.insert(blob);
            if inner.ready.contains_key(&blob)
                || inner.failed.contains(&blob)
                || inner.absent.contains(&blob)
                || !inner.loading.insert(blob)
            {
                return;
            }
        }
        let this = self.clone();
        let writer = writer.clone();
        run_local(async move {
            let outcome = writer.load_closure_outcome(&blob).await;
            let mut inner = this.0.borrow_mut();
            inner.loading.remove(&blob);
            // A closure missing a chunk is still handed over; its resolver
            // names the chunk.
            match outcome {
                ClosureLoad::Ready(closure) => {
                    inner.ready.insert(blob, std::rc::Rc::new(closure));
                }
                ClosureLoad::Absent => {
                    inner.absent.insert(blob);
                }
                ClosureLoad::Unreadable => {
                    tracing::warn!(blob = %blob.to_hex(), "a held body could not be read from this device's storage");
                    inner.failed.insert(blob);
                }
            }
            inner.landed += 1;
            drop(inner);
            on_ready();
        });
    }

    /// Release one loaded (or failed) closure.
    pub fn forget(&self, blob: &entity_hash::Hash) {
        let mut inner = self.0.borrow_mut();
        inner.ready.remove(blob);
        inner.failed.remove(blob);
        inner.absent.remove(blob);
    }

    /// After a render: release every loaded closure the render did not ask for
    /// ([`Self::get`] / [`Self::warm`] / [`Self::failed`]), so what is held is
    /// what is on screen — and a failure no longer on screen is retried when
    /// it is next asked for.
    pub fn sweep(&self) {
        let mut inner = self.0.borrow_mut();
        let used = std::mem::take(&mut inner.used);
        inner.ready.retain(|h, _| used.contains(h));
        inner.failed.retain(|h| used.contains(h));
        inner.absent.retain(|h| used.contains(h));
    }

    /// Release every loaded (or failed) closure `keep` does not name.
    pub fn retain(&self, keep: impl Fn(&entity_hash::Hash) -> bool) {
        let mut inner = self.0.borrow_mut();
        inner.ready.retain(|h, _| keep(h));
        inner.failed.retain(|h| keep(h));
        inner.absent.retain(|h| keep(h));
    }

    /// Closures held loaded: what a release is measured by, in a test.
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.0.borrow().ready.len()
    }

    /// How many closures have landed, ever. Changes when a render would now draw
    /// something it could not before.
    pub fn landed(&self) -> u64 {
        self.0.borrow().landed
    }

    /// Bytes held: what this costs, in a test (as [`Self::held`]; no Monitor reads it).
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.0.borrow().ready.values().flat_map(|c| c.iter()).map(|e| e.data.len()).sum()
    }
}

/// The entity at `path`, for a **synchronous render** — the one read a window
/// may make of something that can be large (an app bundle, a save, a page).
///
/// In memory (the store's cache, the SDK's body copy, or the Worker arm's
/// mirror): answered now. Any other body is on disk, and a synchronous read of
/// it is `None`: it is warmed into
/// `warm` off this render, `None` is returned, and `on_ready` runs when it
/// lands (mark the window dirty there). ⛔ **A `None` here does not mean
/// absent** when [`Peers::has_entity`] says held: draw "loading", never "empty",
/// and never write over it.
/// Every product caller asks [`read_for_render`] since `B-153` M9 (a `None`
/// here cannot say *unreadable*); this stays as the shorthand its tests use.
#[cfg(test)]
pub fn entity_for_render(
    peers: &crate::adapters::entity::peers::Peers,
    peer_id: &str,
    path: &str,
    warm: &WarmClosures,
    on_ready: impl FnOnce() + 'static,
) -> Option<Entity> {
    read_for_render(peers, peer_id, path, warm, on_ready).entity()
}

/// What a synchronous render can draw for the entity at a path — the four
/// facts `entity_for_render`'s `None` stood for, kept apart (`B-153` M9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForRender {
    /// Here: draw it.
    Ready(Entity),
    /// Held, and still being read: draw *loading*, and never write over it.
    Loading,
    /// ⛔ Held, and the read FAILED: draw an error. Not *loading*, which would
    /// wait for good, and not *absent*, which invites a write over it. Read
    /// again once the render stops asking for it ([`WarmClosures::sweep`]).
    Unreadable,
    /// Nothing bound at the path.
    Absent,
}

impl ForRender {
    pub fn entity(self) -> Option<Entity> {
        match self {
            ForRender::Ready(e) => Some(e),
            _ => None,
        }
    }
}

/// The entity at `path` for a synchronous render, saying which of
/// [`ForRender`]'s states it is in. ⛔ Only `Ready` may be drawn as the entity;
/// `Loading` and `Unreadable` must never be drawn as empty or written over.
pub fn read_for_render(
    peers: &crate::adapters::entity::peers::Peers,
    peer_id: &str,
    path: &str,
    _warm: &WarmClosures,
    _on_ready: impl FnOnce() + 'static,
) -> ForRender {
    // ⭐ B-161: the SDK's copy answers which of the four it is, so no size line
    // decides it (step 5 removes it). A read that had to wait redraws through
    // the frame loop's compare of `entity_sdk::body_copy::generation`, so the
    // caller's `on_ready` is not needed for one entity; `WarmClosures` stays
    // for what is read as a closure.
    use entity_sdk::body_copy::HeldRead;
    match peers.entity_read(peer_id, path) {
        HeldRead::Ready(e) => ForRender::Ready(e),
        HeldRead::Loading => ForRender::Loading,
        HeldRead::Unreadable => ForRender::Unreadable,
        HeldRead::NotHeld if peers.has_entity(peer_id, path) => ForRender::Loading,
        HeldRead::NotHeld => ForRender::Absent,
    }
}

/// What [`copy_entity`] did. Three answers, because *nothing there* and
/// *there, and it could not be read* are different sentences — and the second
/// must stop whatever was waiting on the copy (an import that backs up first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copied {
    /// Written (queued: [`crate::shell::monitor::save_ack`] says when it is on disk).
    /// Carries the hash `from` was bound to when it was read: what was copied,
    /// so a write that replaces `from` can bind on it (`B-184` item 6).
    Done(entity_hash::Hash),
    /// Nothing was bound at `from`.
    Nothing,
    /// Something is bound at `from` and could not be read. Nothing was written.
    Unreadable,
}

/// Bind the entity at `from` at `to` as well (a backup, a restore): read with
/// [`WriterHandle::load_at`], since a large body is on disk, then `put`.
/// `done` says which [`Copied`] it was. On native it completes now. ⛔ Say
/// nothing about the copy before `done`: it is spawned, and "Backed up" used to
/// be said before it was even in memory.
pub fn copy_entity(writer: &WriterHandle, from: String, to: String, done: impl FnOnce(Copied) + 'static) {
    let writer = writer.clone();
    run_local(async move {
        match writer.load_at(&from).await {
            Ok(Some(e)) => {
                let copied = e.content_hash;
                writer.put(to, e);
                done(Copied::Done(copied));
            }
            Ok(None) => {
                tracing::warn!(from = %from, "copy_entity: nothing to copy");
                done(Copied::Nothing);
            }
            Err(e) => {
                tracing::error!(from = %from, error = %e, "copy_entity: it could not be read — nothing copied");
                done(Copied::Unreadable);
            }
        }
    });
}

/// A lookup over a loaded closure, for the synchronous resolvers.
pub fn closure_lookup(closure: &[Entity]) -> impl Fn(&entity_hash::Hash) -> Option<Entity> + '_ {
    move |h| closure.iter().find(|e| &e.content_hash == h).cloned()
}

/// Run an awaited **write** now: polled once at the call, so a binding the
/// store makes in memory before it waits on its medium is visible to the code
/// right after the call, as the synchronous write it replaces was (K-57); then,
/// if it is still waiting (IndexedDB keeping the write), the rest is spawned.
/// Native stores answer at once, so on native it completes here.
///
/// ⚠ Nothing it runs is readable in the same pass on IndexedDB: a dispatched
/// write is kept before it is seen (`B-178` step 5). A read-then-act flow
/// wants [`run_local`].
pub(crate) fn write_now(fut: impl std::future::Future<Output = ()> + 'static) {
    let mut fut = Box::pin(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    if fut.as_mut().poll(&mut cx).is_ready() {
        return;
    }
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(fut);
    #[cfg(not(target_arch = "wasm32"))]
    tracing::error!("writer: a native store pended on a write; it was not completed");
}

/// Run a local future: spawned on wasm; polled to completion now on native,
/// where every store answers at once (a native store never keeps a body cold).
pub(crate) fn run_local(fut: impl std::future::Future<Output = ()> + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(fut);
    #[cfg(all(test, not(target_arch = "wasm32")))]
    if let Some(queue) = deferred::QUEUE.with(|q| q.borrow().is_some().then(|| q.clone())) {
        queue.borrow_mut().as_mut().expect("checked").push(Box::pin(fut));
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut fut = std::pin::pin!(fut);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        if fut.as_mut().poll(&mut cx).is_pending() {
            tracing::error!("WarmClosures: a native store pended on load; nothing was warmed");
        }
    }
}

/// [`run_local`] **as wasm runs it**, for a test: a spawned future runs after
/// the synchronous code that spawned it, not inside it. Native `run_local`
/// polls inline, so a caller that writes right after spawning a read of the
/// same path passes natively and is wrong in the browser — an import's backup
/// read the save the import had just put (`B-153`).
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod deferred {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;

    type Queue = Rc<RefCell<Option<Vec<Pin<Box<dyn Future<Output = ()>>>>>>>;

    thread_local! {
        pub(super) static QUEUE: Queue = Rc::new(RefCell::new(None));
    }

    /// Run `f` with spawning deferred, then run what it spawned (and what
    /// that spawned) until nothing is left.
    pub fn spawn_after<R>(f: impl FnOnce() -> R) -> R {
        QUEUE.with(|q| *q.borrow_mut() = Some(Vec::new()));
        let out = f();
        loop {
            let batch = QUEUE.with(|q| std::mem::take(q.borrow_mut().as_mut().expect("set above")));
            if batch.is_empty() {
                break;
            }
            for mut fut in batch {
                let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
                assert!(fut.as_mut().poll(&mut cx).is_ready(), "a native store pended");
            }
        }
        QUEUE.with(|q| *q.borrow_mut() = None);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// ⭐ The fence: a range is in flight while any write in it is unanswered,
    /// and refused if any was refused, which is what keeps a save mark from
    /// saying *on disk* about a spawned write nobody has polled yet (`B-178`
    /// step 5). Another range's refusal is not this one's.
    #[test]
    fn a_fenced_range_is_in_flight_until_answered_and_refused_if_one_was() {
        use fence::Range;
        let from = fence::now();
        let (a, b) = (fence::begin(), fence::begin());
        let to = fence::now();
        assert_eq!(fence::range(from, to), Range::InFlight);
        fence::end(a, true);
        assert_eq!(fence::range(from, to), Range::InFlight, "one is still out");
        let later = fence::begin();
        fence::end(later, false);
        fence::end(b, true);
        assert_eq!(fence::range(from, to), Range::Answered, "a refusal after the range is not its");
        assert_eq!(fence::range(to, fence::now()), Range::Refused);
        let pending = fence::begin();
        let mut waits = Box::pin(fence::all_kept(vec![pending]));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(std::future::Future::poll(waits.as_mut(), &mut cx).is_pending(), "a barrier waits for a write in flight");
        fence::end(pending, true);
        assert_eq!(std::future::Future::poll(waits.as_mut(), &mut cx), std::task::Poll::Ready(true));
    }
    use crate::adapters::entity::peers::Peers;
    use entity_ecf::{cbor_map, to_ecf};

    fn make_entity() -> Entity {
        let data = to_ecf(&cbor_map! { "marker" => entity_ecf::text("test") });
        Entity::new("app/test/marker", data).expect("entity construction")
    }

    /// ⭐ A synchronous render cannot read a body the store keeps on disk, and
    /// the app must not take that as *not held* (B-153 P2c). Over a store whose
    /// large bodies are cold: the sync read fails, the closure is known to be
    /// held, `warm` reads it, it resolves to the bytes, and releasing it frees
    /// them.
    /// ⛔ Step 5 (e): after a boot EVERY body is on disk, the blob entity too,
    /// and its first synchronous read answers *loading*. `closure_held` must still
    /// say *held* — it gates the warm that reads it — or a site's figure and an
    /// installed app's payload read as missing on the first render after a
    /// reload (`worker_boots_and_opens_all_windows` Phase 19, 2026-11-19).
    #[test]
    fn a_held_closure_whose_blob_is_not_in_memory_is_still_held() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let writer = peers.writer_handle_for(&pid).expect("a writer for the cold peer");
        let scratch: Arc<dyn entity_store::ContentStore> = Arc::new(entity_store::MemoryContentStore::new());
        let (entry, closure) = crate::domain::apps::assets::stage_bytes(b"a small figure", &scratch).unwrap();
        for e in closure {
            crate::domain::feed::feed_read::block_on(writer.content_put_kept(e)).expect("kept");
        }
        // Every body cold, and a disk read pends once, as IndexedDB's does.
        cold.make_all_cold();
        cold.set_loads_wait_once(true);
        assert!(writer.content_get(&entry.blob).is_none(), "fixture: the blob is not readable synchronously");
        assert!(writer.closure_held(&entry.blob), "held, so the caller warms it rather than calling it missing");
        let absent = Entity::new("system/content/blob", vec![1, 2, 3]).unwrap().content_hash;
        assert!(!writer.closure_held(&absent), "and a blob not held at all is still not held");
    }

    #[test]
    fn a_cold_closure_is_held_warmed_resolved_and_released() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let writer = peers.writer_handle_for(&pid).expect("a writer for the cold peer");

        let bytes: Vec<u8> = (0..3 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let scratch: Arc<dyn entity_store::ContentStore> = Arc::new(entity_store::MemoryContentStore::new());
        let (entry, closure) = crate::domain::apps::assets::stage_bytes(&bytes, &scratch).unwrap();
        assert!(closure.len() >= 3, "fixture: a blob and at least two large chunks");
        for e in closure {
            crate::domain::feed::feed_read::block_on(writer.content_put_kept(e)).expect("kept");
        }

        // B-161: the synchronous read is the SDK's copy — the awaited load,
        // answered at once on native — never the synchronous `get`.
        let sync = crate::domain::apps::assets::resolve_entry(&entry, |h| writer.content_get(h));
        assert_eq!(sync.unwrap(), bytes, "read through the awaited load");
        assert!(writer.closure_held(&entry.blob), "and the closure is held");

        let warm = WarmClosures::new();
        let landed = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = landed.clone();
        warm.warm(&writer, entry.blob, move || flag.set(true));
        assert!(landed.get(), "on_ready ran: the window would be marked dirty");
        let loaded = warm.get(&entry.blob).expect("warmed");
        assert_eq!(crate::domain::apps::assets::resolve_entry(&entry, closure_lookup(&loaded)).unwrap(), bytes);
        assert!(warm.bytes() >= bytes.len());

        warm.sweep();
        assert!(warm.bytes() > 0, "asked for during this render: kept");
        warm.sweep();
        assert_eq!(warm.bytes(), 0, "not asked for since: released, and the bytes go with it");
        assert!(warm.get(&entry.blob).is_none());
    }

    /// ⭐ `B-72`: a warm is a question on the Worker arm (it cannot ask first),
    /// so *not held* must come back as **absent**, never as *unreadable*: the
    /// first sends the launcher to fetch, the second draws an error for good.
    /// Released like any verdict, so a fetch that lands is warmed again.
    #[test]
    fn a_warm_of_a_blob_not_held_is_absent_not_unreadable_and_is_released() {
        let (peers, pid) = Peers::new_direct_over_store(Arc::new(entity_store::testing::ColdBodiesStore::new()));
        let writer = peers.writer_handle_for(&pid).expect("a writer");
        let not_held = Entity::new("system/content/blob", vec![4, 5, 6]).unwrap().content_hash;

        let warm = WarmClosures::new();
        let landed = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = landed.clone();
        warm.warm(&writer, not_held, move || flag.set(true));
        assert!(landed.get(), "on_ready ran: the window is marked dirty and re-renders");
        assert!(warm.absent(&not_held), "not held reads as absent");
        assert!(!warm.failed(&not_held), "and never as unreadable");
        assert!(warm.get(&not_held).is_none());

        let again = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = again.clone();
        warm.warm(&writer, not_held, move || flag.set(true));
        assert!(!again.get(), "an absent verdict is not re-read every frame");

        warm.forget(&not_held);
        assert!(!warm.absent(&not_held), "forget releases it: a fetch that landed is warmed again");
    }

    /// ⛔ `entity_for_render` over a store that keeps large bodies on disk: a
    /// held large entity is WARMED, never read synchronously (that read is a
    /// counted bug, failed by the e2e suite), and the next render has it. A
    /// small one is answered at once; an absent one is `None` and warms nothing.
    #[test]
    fn a_large_entity_for_a_render_is_warmed_not_read_synchronously() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let big = Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![7u8; 4096]))).unwrap();
        cold.make_cold(big.content_hash);
        let path = format!("/{pid}/app/test/big");
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        crate::domain::feed::feed_read::block_on(peers.put_and_wait(&pid, &path, big.clone(), 0)).expect("the fixture is kept");
        let small_path = format!("/{pid}/app/test/small");
        peers.seed_write(&pid, &small_path, make_entity());

        let warm = WarmClosures::new();
        let landed = std::rc::Rc::new(std::cell::Cell::new(0));
        let flag = landed.clone();
        // B-161: the copy answers a render; a native store answers the awaited
        // load at once, so the first render has it, and the window's warm set
        // and `on_ready` are not used for one entity.
        let first = entity_for_render(&peers, &pid, &path, &warm, move || flag.set(flag.get() + 1));
        assert_eq!(first.expect("the first render has it").data, big.data);
        assert_eq!(landed.get(), 0, "no warm for one entity");
        let second = entity_for_render(&peers, &pid, &path, &warm, || panic!("no warm"));
        assert_eq!(second.expect("and the next").data, big.data);

        let small = entity_for_render(&peers, &pid, &small_path, &warm, || panic!("small: no warm"));
        assert!(small.is_some(), "a small entity is answered now");
        let absent = format!("/{pid}/app/test/absent");
        assert!(entity_for_render(&peers, &pid, &absent, &warm, || panic!("absent: no warm")).is_none());
    }

    /// ⛔ `K-57` / `B-167`: **a reclaim that cannot read the live set keeps the
    /// blob.** A large record (held, not in memory, and here unreadable) names a
    /// blob; read synchronously, the record was `None`, counted as naming
    /// nothing, and saves, game eviction and the site editor removed a blob a
    /// bound entity still reached.
    #[test]
    fn content_remove_keeps_a_blob_an_unreadable_body_names() {
        let store = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let blob = Entity::new("system/blob", b"save bytes".to_vec()).unwrap();
        let blob_h = blob.content_hash;
        crate::domain::feed::feed_read::block_on(peers.seed_content_kept(&pid, blob)).expect("kept");
        let blob_ref = to_ecf(&ciborium::Value::Bytes(blob_h.to_bytes().to_vec()));
        // An array: the reference, then the padding as one byte string.
        let mut data = vec![0x82];
        data.extend_from_slice(&blob_ref);
        data.extend_from_slice(&to_ecf(&ciborium::Value::Bytes(vec![0u8; 64])));
        let record = Entity::new("app/app-save", data).unwrap();
        store.make_unreadable(record.content_hash);
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        crate::domain::feed::feed_read::block_on(peers.put_and_wait(&pid, format!("/{pid}/app/test/save"), record, 0)).expect("the fixture is kept");

        let writer = peers.writer_handle_for(&pid).expect("a direct peer has a writer");
        writer.content_remove(blob_h);
        assert!(writer.content_has(&blob_h), "a blob an unreadable bound body may name is kept");
    }

    /// ⛔ `B-153` M9: **a held entity that cannot be read is an error, not an
    /// eternal *loading*.** The failed read was cached as an empty closure, so
    /// every render after it said *loading* while `has_entity` said held. Now it
    /// is `Unreadable` at once, it is not re-read every frame, and once the
    /// render stops asking for it the next ask reads again (the retry).
    #[test]
    fn a_held_entity_that_cannot_be_read_is_an_error_not_loading_forever() {
        let store = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let big = Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![7u8; 4096]))).unwrap();
        store.make_unreadable(big.content_hash);
        let path = format!("/{pid}/app/test/big");
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        crate::domain::feed::feed_read::block_on(peers.put_and_wait(&pid, &path, big, 0)).expect("the fixture is kept");
        assert!(peers.has_entity(&pid, &path), "fixture: held");

        // B-161: the copy says *unreadable* at once and keeps saying it (it is
        // read again after `entity_sdk::body_copy::RETRY_AFTER`, the copy's
        // own row); nothing is cached in the window as an empty closure.
        let warm = WarmClosures::new();
        for _ in 0..4 {
            assert_eq!(
                read_for_render(&peers, &pid, &path, &warm, || {}),
                ForRender::Unreadable,
                "every render draws the error, never loading"
            );
        }
        assert_eq!(warm.held(), 0, "nothing empty is cached as a closure");

        let absent = format!("/{pid}/app/test/absent");
        assert_eq!(read_for_render(&peers, &pid, &absent, &warm, || panic!("absent")), ForRender::Absent);
    }

    /// A store whose `load` of a hash marked [`Self::keep_on_medium`] waits
    /// once — what IndexedDB does for a body it keeps on its medium. The rest
    /// answer at once, so the peer still builds synchronously.
    #[derive(Default)]
    pub(crate) struct WaitsOnceStore {
        inner: entity_store::MemoryContentStore,
        on_medium: std::sync::Mutex<std::collections::HashSet<entity_hash::Hash>>,
    }

    impl WaitsOnceStore {
        pub(crate) fn keep_on_medium(&self, h: entity_hash::Hash) {
            self.on_medium.lock().unwrap().insert(h);
        }
    }

    impl entity_store::ContentStore for WaitsOnceStore {
        fn put(&self, e: Entity) -> Result<entity_hash::Hash, entity_store::StoreError> {
            self.inner.put(e)
        }
        fn has(&self, h: &entity_hash::Hash) -> bool {
            self.inner.has(h)
        }
        fn header(&self, h: &entity_hash::Hash) -> Option<entity_store::Header> {
            self.inner.header(h)
        }
        fn load<'a>(&'a self, h: &'a entity_hash::Hash) -> entity_store::LoadFuture<'a> {
            let waits = self.on_medium.lock().unwrap().contains(h);
            Box::pin(async move {
                if waits {
                    tokio::task::yield_now().await;
                }
                self.inner.load(h).await
            })
        }
        fn remove(&self, h: &entity_hash::Hash) -> bool {
            self.inner.remove(h)
        }
        fn len(&self) -> usize {
            self.inner.len()
        }
    }

    /// ⭐ B-161, the browser's path: a body the store can only read later is
    /// *loading* for the render, never *absent*; when it lands the generation
    /// the frame loop compares advances, and the next render draws it.
    #[tokio::test(flavor = "current_thread")]
    async fn a_body_read_later_is_loading_then_drawn_after_the_generation_advances() {
        let store = Arc::new(WaitsOnceStore::default());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let body = Entity::new("app/test/read-later", entity_ecf::to_ecf(&ciborium::Value::Bytes(b"b-161: drawn once it lands".to_vec()))).unwrap();
        let path = format!("/{pid}/app/test/read-later");
        store.keep_on_medium(body.content_hash);
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        peers.put_and_wait(&pid, &path, body.clone(), 0).await.expect("the fixture is kept");
        assert!(peers.has_entity(&pid, &path), "fixture: held");

        let warm = WarmClosures::new();
        let before = entity_sdk::body_copy::generation();
        assert_eq!(read_for_render(&peers, &pid, &path, &warm, || {}), ForRender::Loading);
        assert!(peers.get_entity(&pid, &path).is_none(), "not drawn yet, and not absent: has_entity says held");
        for _ in 0..16 {
            if entity_sdk::body_copy::generation() > before {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(entity_sdk::body_copy::generation() > before, "the frame loop is told");
        assert_eq!(read_for_render(&peers, &pid, &path, &warm, || {}), ForRender::Ready(body));
    }

    /// ⛔ B-161, the write side: a body held and not read yet is
    /// [`crate::adapters::entity::peers::WriteBase::NotYet`] — never `Absent`, which is the answer
    /// a default is written on — and once it lands it is `Here`.
    #[tokio::test]
    async fn a_held_body_not_read_yet_is_not_absent_to_a_writer() {
        use crate::adapters::entity::peers::WriteBase;
        let store = Arc::new(WaitsOnceStore::default());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let body = Entity::new("app/test/write-base", entity_ecf::to_ecf(&ciborium::Value::Bytes(b"b-161: never written over".to_vec()))).unwrap();
        let path = format!("/{pid}/app/test/write-base");
        store.keep_on_medium(body.content_hash);
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        peers.put_and_wait(&pid, &path, body.clone(), 0).await.expect("the fixture is kept");

        assert!(matches!(peers.read_for_write(&pid, &path), WriteBase::NotYet), "held, not read: write nothing");
        for _ in 0..64 {
            if !matches!(peers.read_for_write(&pid, &path), WriteBase::NotYet) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(matches!(peers.read_for_write(&pid, &path), WriteBase::Here(e) if e == body), "read once it lands");
        let absent = format!("/{pid}/app/test/never-written");
        assert!(matches!(peers.read_for_write(&pid, &absent), WriteBase::Absent));
    }

    /// `load_at` and `copy_entity` read a large body from disk where a
    /// synchronous read cannot.
    #[tokio::test]
    async fn load_at_and_copy_entity_read_a_large_body_from_disk() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let writer = peers.writer_handle_for(&pid).unwrap();
        let big = Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![9u8; 4096]))).unwrap();
        cold.make_cold(big.content_hash);
        let (from, to) = (format!("/{pid}/app/test/from"), format!("/{pid}/app/test/to"));
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        peers.put_and_wait(&pid, &from, big.clone(), 0).await.expect("the fixture is kept");
        assert_eq!(writer.load_at(&from).await.unwrap().unwrap().data, big.data);
        copy_entity(&writer, from, to.clone(), |c| assert!(matches!(c, Copied::Done(_))));
        assert_eq!(peers.entity_hash(&pid, &to), Some(big.content_hash), "copied whole");
        assert!(writer.load_at(&format!("/{pid}/app/test/absent")).await.unwrap().is_none());
    }

    /// ⛔ A body that is bound and cannot be read is `Err` from `load_at`, and
    /// `copy_entity` says `Unreadable` and writes nothing — never *nothing to
    /// copy*, which a caller reads as *absent*.
    #[tokio::test]
    async fn an_unreadable_body_is_an_error_not_absent_and_is_not_copied() {
        let store = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let writer = peers.writer_handle_for(&pid).unwrap();
        let big = Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![7u8; 4096]))).unwrap();
        store.make_unreadable(big.content_hash);
        let (from, to) = (format!("/{pid}/app/test/from"), format!("/{pid}/app/test/to"));
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        peers.put_and_wait(&pid, &from, big, 0).await.expect("the fixture is kept");
        assert!(writer.load_at(&from).await.is_err(), "bound and unreadable is an error");
        let said = std::rc::Rc::new(std::cell::Cell::new(None));
        let s = said.clone();
        copy_entity(&writer, from, to.clone(), move |c| s.set(Some(c)));
        assert_eq!(said.get(), Some(Copied::Unreadable));
        assert_eq!(peers.entity_hash(&pid, &to), None, "nothing written");
    }

    /// Constructing a handle from a Direct `Peers` returns the
    /// Direct variant wired to the primary peer's PeerContext.
    #[test]
    fn direct_writer_handle_is_constructed() {
        let peers = Peers::new_direct();
        let handle = peers.writer_handle().expect("Direct peers yield a handle");
        match handle {
            WriterHandle::Direct(_) => {}
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => panic!("expected Direct variant"),
        }
    }

    /// `put` through the Direct variant lands in the underlying tree
    /// — verifies the abstraction doesn't drop writes.
    #[test]
    fn direct_put_writes_to_tree() {
        let peers = Peers::new_direct();
        let handle = peers.writer_handle().expect("handle");
        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/marker", pid);
        handle.put(path.clone(), make_entity());

        let read_back = peers.get_entity(&pid, &path).expect("entity present");
        assert_eq!(read_back.entity_type, "app/test/marker");
    }

    /// `remove` through the Direct variant drops the entry.
    #[test]
    fn direct_remove_drops_entry() {
        let peers = Peers::new_direct();
        let handle = peers.writer_handle().expect("handle");
        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/marker", pid);
        handle.put(path.clone(), make_entity());
        assert!(peers.get_entity(&pid, &path).is_some(), "put landed");

        handle.remove(path.clone());
        assert!(peers.get_entity(&pid, &path).is_none(), "remove dropped it");
    }

    /// `writer_handle_for(peer)` round-trips a write keyed to that peer.
    /// The point of the per-peer variant is that on the Worker arm it targets
    /// the peer's OWN store (so a `/{peer}/...` read sees it) instead of the
    /// primary's — native shares one store, so this asserts the API exists and
    /// lands the write where the matching reader looks. Pairs with the
    /// Worker-arm e2e that exercises the cross-store divergence directly.
    #[test]
    fn per_peer_writer_handle_writes_under_its_peer() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let handle = peers
            .writer_handle_for(&pid)
            .expect("per-peer handle for a hosted peer");
        let path = format!("/{}/app/test/per_peer", pid);
        handle.put(path.clone(), make_entity());
        assert!(
            peers.get_entity(&pid, &path).is_some(),
            "per-peer writer lands where get_entity(peer, …) reads"
        );
        // An unrouted peer yields no handle — never a silent fall-through to
        // the primary's store (the divergence this method exists to prevent).
        assert!(peers.writer_handle_for("ghost-peer").is_none());
    }

    /// The handle is `Clone` — required so writers can move clones
    /// into spawned futures. This is a compile-time guarantee but
    /// asserting it in a test makes the intent explicit and locks the
    /// Clone bound in.
    #[test]
    fn handle_is_clone_and_clones_share_target() {
        let peers = Peers::new_direct();
        let handle = peers.writer_handle().expect("handle");
        let clone = handle.clone();

        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/from_clone", pid);
        clone.put(path.clone(), make_entity());

        // Original handle (not the clone) reads via the same Peers —
        // they're two views of the same underlying transport.
        assert!(peers.get_entity(&pid, &path).is_some());
    }
}

