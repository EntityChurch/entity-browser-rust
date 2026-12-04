//! Cloneable, arm-agnostic write handle for app-tier modules that
//! publish to the system peer's tree.
//!
//! Use this whenever a writer needs to be moved into a spawned future
//! (event log appends, peer-registry bumps, connection records, etc.).
//! The handle owns the underlying transport — `Arc<PeerShared>` for
//! Direct mode or `Rc<WorkerProxy>` for Worker mode — so the call
//! site doesn't need to branch on `Peers` arm or hold a `&Peers`
//! across `.await`.
//!
//! Construct via [`Peers::writer_handle`](crate::peers::Peers::writer_handle).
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
use entity_peer::PeerShared;

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use entity_wasm_worker_proxy::{WebTransport, WorkerProxy};

#[derive(Clone)]
pub enum WriterHandle {
    /// Direct mode: writes go straight through `PeerShared::tree::put` /
    /// `::remove`. Synchronous, in-process. Errors are logged.
    Direct(Arc<PeerShared>),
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

impl WriterHandle {
    /// Fire-and-forget write at `path`. Direct: sync L0 `tree.put`
    /// (errors logged). Worker: spawns `proxy.put` on the local
    /// runtime; the consumer-side `tree` reflects the value once the
    /// worker round-trips a Change event back through any covering
    /// subscription (~10–20 ms).
    pub fn put(&self, path: String, entity: Entity) {
        match self {
            WriterHandle::Direct(shared) => {
                if let Err(e) = shared.tree.put(&path, entity) {
                    tracing::warn!(error = %e, path = %path, "writer: direct put failed");
                }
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
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(err) = proxy_clone.put(pid, path, wire).await {
                        tracing::warn!(error = ?err, path = %path_for_log, "writer: worker put failed");
                    }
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
    /// **Direct (IDB) arm only, and the bound is real, not a stub.** The
    /// Worker/OPFS proxy has no content-put verb (the same gap
    /// [`Self::content_remove`] records one method up), so a profile on
    /// `?worker=1` cannot hold an oversized asset's bytes locally and its
    /// pointers resolve over HTTP or not at all. Direct/IDB is the shipped
    /// default; `?worker=1` is opt-in. This logs rather than silently
    /// succeeding, because a no-op that returns `Ok` is exactly the
    /// stub-shaped Worker arm this module's own history says bit us three
    /// times in one session.
    pub fn content_put(&self, entity: Entity) {
        match self {
            WriterHandle::Direct(shared) => {
                if let Err(e) = shared.content_store.put(entity) {
                    tracing::warn!(error = %e, "writer: content_put failed");
                }
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => {
                tracing::debug!(
                    hash = %entity.content_hash.to_hex(),
                    "writer: content_put skipped on Worker arm (no proxy verb) — \
                     a pointer asset's bytes are not held locally on this arm"
                );
            }
        }
    }

    /// **Whether this arm can hold content-addressed bytes at all** — the
    /// single predicate for the bound [`Self::content_put`] and
    /// [`Self::content_get`] both document.
    ///
    /// ⛔ It exists because a caller that only sees `content_get() == None`
    /// cannot tell *"not fetched yet"* from *"this arm will never hold it"*,
    /// and those two owe a person completely different sentences — one is a
    /// wait, the other is *change your storage mode* (`AP40`). `B-62`
    /// increment 6b made the difference load-bearing: §2.1 puts an app's own
    /// document in **content** (R3), so on the Worker arm a release's payload
    /// falls into exactly this gap and the app cannot be opened at all.
    pub fn holds_content(&self) -> bool {
        match self {
            WriterHandle::Direct(_) => true,
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => false,
        }
    }

    /// Read a content-addressed entity back by hash — the paired half of
    /// [`Self::content_put`], and what a site asset's `pointer` payload is
    /// resolved through.
    ///
    /// `None` on the Worker arm for the reason above, and `None` on Direct
    /// when the blob simply is not held yet. **Those are the same value and
    /// different facts**; the distinction is drawn one layer up, by
    /// `asset_store::ResolveError`, which is where a caller has something to
    /// say about it.
    pub fn content_get(&self, hash: &entity_hash::Hash) -> Option<Entity> {
        match self {
            WriterHandle::Direct(shared) => shared.content_store.get(hash),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => None,
        }
    }

    /// [`Self::content_get`] for a caller that can await: reads a held large
    /// body the store keeps on disk, where `content_get` answers `None`
    /// (`DESIGN-2026-11-15-b`). `None` on the Worker arm, as `content_get`.
    pub async fn content_load(&self, hash: &entity_hash::Hash) -> Option<Entity> {
        match self {
            WriterHandle::Direct(shared) => shared.content_store.load(hash).await,
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => None,
        }
    }

    /// The entity at `path`, read with an await wherever its body may be on disk
    /// — **the arm-agnostic read for a caller that can await** (an action, a
    /// spawned flow). Direct: the binding, then `ContentStore::load`, so a large
    /// body the store keeps on disk is read rather than answered `None` (`B-153`).
    /// Worker: the worker's own tree `get` (OPFS reads a large body in place).
    /// `None` = nothing bound at `path`, or (Worker) the request failed.
    pub async fn load_at(&self, path: &str) -> Option<Entity> {
        match self {
            WriterHandle::Direct(shared) => {
                let hash = shared.location_index.get(path)?;
                shared.content_store.load(&hash).await
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                match proxy.get(peer_id.clone(), path.to_string()).await {
                    Ok(Some(wire)) => Entity::try_from(wire).ok(),
                    Ok(None) => None,
                    Err(e) => {
                        tracing::warn!(path, error = %e, "load_at: the worker did not answer");
                        None
                    }
                }
            }
        }
    }

    /// A blob and every chunk of it this peer holds, read with
    /// [`Self::content_load`] — **the async step before a synchronous
    /// reassembly.** Hand the result to a `lookup` closure
    /// (`|h| closure.iter().find(..)`) and the pure resolvers
    /// (`assets::resolve_entry`, `release::resolve_payload`, `asset_store::resolve`)
    /// run unchanged over bytes that were cold. What is not held is simply
    /// absent, so the resolver reports it missing exactly as before.
    pub async fn load_closure(&self, blob: &entity_hash::Hash) -> Vec<Entity> {
        let Some(blob_entity) = self.content_load(blob).await else {
            return Vec::new();
        };
        let chunks = crate::content_site::asset_store::chunk_hashes_of(&blob_entity).unwrap_or_default();
        let mut out = Vec::with_capacity(chunks.len() + 1);
        out.push(blob_entity);
        for ch in &chunks {
            if let Some(e) = self.content_load(ch).await {
                out.push(e);
            }
        }
        out
    }

    /// Whether this peer holds `blob` **and every chunk of it**, without reading
    /// a chunk: the question *can this be read with an await*, as opposed to
    /// *must it be fetched*. The blob entity itself is small and read.
    pub fn closure_held(&self, blob: &entity_hash::Hash) -> bool {
        let Some(blob_entity) = self.content_get(blob) else {
            return false;
        };
        crate::content_site::asset_store::chunk_hashes_of(&blob_entity)
            .is_ok_and(|chunks| chunks.iter().all(|h| self.content_has(h)))
    }

    /// Whether this peer holds `hash`, without reading the body. Ask this,
    /// never `content_get(..).is_none()`: a held large body need not be in
    /// memory (`DESIGN-2026-11-15-b`), and *not in memory* read as *not held*
    /// is a fetch from the network for bytes we already have. `false` on the
    /// Worker arm, the same answer [`Self::content_get`] gives there.
    pub fn content_has(&self, hash: &entity_hash::Hash) -> bool {
        match self {
            WriterHandle::Direct(shared) => shared.content_store.has(hash),
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { .. } => false,
        }
    }

    /// Binding-safe content-store reclaim: drop the blob `hash` **iff** no
    /// live path still binds it (`entity_sdk::content_remove_if_unbound` —
    /// GUIDE-GC pitfall #1). Fire-and-forget; used by app-level retention
    /// policies (bounded save-state) to reclaim the superseded blobs the
    /// append-only content store would otherwise keep forever.
    ///
    /// Direct (IDB) arm only — that's where games run, and where the
    /// content store reclaims a real per-record delete. The Worker/OPFS
    /// arm is a no-op here (its remove would be a soft delete pending log
    /// compaction, and the proxy has no content-remove verb yet); growth
    /// there is bounded later by kernel GC, not this handle.
    pub fn content_remove(&self, hash: entity_hash::Hash) {
        match self {
            WriterHandle::Direct(shared) => {
                let outcome = entity_sdk::content_remove_if_unbound(
                    shared.content_store.as_ref(),
                    shared.location_index.as_ref(),
                    &hash,
                );
                tracing::trace!(?outcome, hash = %hash.to_hex(), "writer: content_remove");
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
    /// applied by the owning store (Direct: synchronously, ready
    /// future; Worker: after the worker round-trips the put), so a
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
            WriterHandle::Direct(shared) => {
                let r = shared
                    .tree
                    .put(&path, entity)
                    .map(|_| ())
                    .map_err(|e| format!("direct put {path}: {e}"));
                Box::pin(async move { r })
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

    /// Fire-and-forget remove at `path`. Same shape as `put`.
    pub fn remove(&self, path: String) {
        match self {
            WriterHandle::Direct(shared) => {
                shared.tree.remove(&path);
            }
            #[cfg(target_arch = "wasm32")]
            WriterHandle::Worker { proxy, peer_id } => {
                let proxy_clone = proxy.clone();
                let pid = peer_id.clone();
                let path_for_log = path.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(err) = proxy_clone.remove(pid, path).await {
                        tracing::warn!(error = ?err, path = %path_for_log, "writer: worker remove failed");
                    }
                });
            }
        }
    }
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

    /// Read `blob`'s closure unless it is loaded or loading; `on_ready` runs once
    /// it lands (mark the window dirty there).
    pub fn warm(&self, writer: &WriterHandle, blob: entity_hash::Hash, on_ready: impl FnOnce() + 'static) {
        {
            let mut inner = self.0.borrow_mut();
            inner.used.insert(blob);
            if inner.ready.contains_key(&blob) || !inner.loading.insert(blob) {
                return;
            }
        }
        let this = self.clone();
        let writer = writer.clone();
        run_local(async move {
            let closure = writer.load_closure(&blob).await;
            let mut inner = this.0.borrow_mut();
            inner.loading.remove(&blob);
            inner.ready.insert(blob, std::rc::Rc::new(closure));
            inner.landed += 1;
            drop(inner);
            on_ready();
        });
    }

    /// Release one loaded closure.
    pub fn forget(&self, blob: &entity_hash::Hash) {
        self.0.borrow_mut().ready.remove(blob);
    }

    /// After a render: release every loaded closure the render did not ask for
    /// ([`Self::get`] / [`Self::warm`]), so what is held is what is on screen.
    pub fn sweep(&self) {
        let mut inner = self.0.borrow_mut();
        let used = std::mem::take(&mut inner.used);
        inner.ready.retain(|h, _| used.contains(h));
    }

    /// Release every loaded closure `keep` does not name.
    pub fn retain(&self, keep: impl Fn(&entity_hash::Hash) -> bool) {
        self.0.borrow_mut().ready.retain(|h, _| keep(h));
    }

    /// How many closures have landed, ever. Changes when a render would now draw
    /// something it could not before.
    pub fn landed(&self) -> u64 {
        self.0.borrow().landed
    }

    /// Bytes held: what this costs, for a reader of the Monitor or a test.
    pub fn bytes(&self) -> usize {
        self.0.borrow().ready.values().flat_map(|c| c.iter()).map(|e| e.data.len()).sum()
    }
}

/// The entity at `path`, for a **synchronous render** — the one read a window
/// may make of something that can be large (an app bundle, a save, a page).
///
/// In memory (small, or the Worker arm's mirror): answered now. A large body
/// on the Direct arm is on disk and a synchronous read of it is `None` *and a
/// counted bug* (`sync_large_gets`, failed by the e2e suite): it is warmed into
/// `warm` off this render, `None` is returned, and `on_ready` runs when it
/// lands (mark the window dirty there). ⛔ **A `None` here does not mean
/// absent** when [`Peers::has_entity`] says held: draw "loading", never "empty",
/// and never write over it.
pub fn entity_for_render(
    peers: &crate::peers::Peers,
    peer_id: &str,
    path: &str,
    warm: &WarmClosures,
    on_ready: impl FnOnce() + 'static,
) -> Option<Entity> {
    let hash = peers.entity_hash(peer_id, path)?;
    if let Some(closure) = warm.get(&hash) {
        return closure.first().cloned();
    }
    let large = peers
        .entity_size(peer_id, path)
        .is_some_and(|n| n > entity_store::LARGE_BODY_BYTES as u64);
    if large {
        if let Some(writer) = peers.writer_handle_for(peer_id) {
            if writer.holds_content() {
                warm.warm(&writer, hash, on_ready);
                return None;
            }
        }
    }
    peers.get_entity(peer_id, path)
}

/// Bind the entity at `from` at `to` as well (a backup, a restore): read with
/// [`WriterHandle::load_at`], since a large body is on disk, then `put`.
/// Fire-and-forget like `put` on the Worker arm; on native it completes now.
pub fn copy_entity(writer: &WriterHandle, from: String, to: String) {
    let writer = writer.clone();
    run_local(async move {
        match writer.load_at(&from).await {
            Some(e) => writer.put(to, e),
            None => tracing::warn!(from = %from, "copy_entity: nothing to copy"),
        }
    });
}

/// A lookup over a loaded closure, for the synchronous resolvers.
pub fn closure_lookup(closure: &[Entity]) -> impl Fn(&entity_hash::Hash) -> Option<Entity> + '_ {
    move |h| closure.iter().find(|e| &e.content_hash == h).cloned()
}

/// Run a local future: spawned on wasm; polled to completion now on native,
/// where every store answers at once (a native store never keeps a body cold).
pub(crate) fn run_local(fut: impl std::future::Future<Output = ()> + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(fut);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut fut = std::pin::pin!(fut);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        if fut.as_mut().poll(&mut cx).is_pending() {
            tracing::error!("WarmClosures: a native store pended on load; nothing was warmed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peers::Peers;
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
    #[test]
    fn a_cold_closure_is_held_warmed_resolved_and_released() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let writer = peers.writer_handle_for(&pid).expect("a writer for the cold peer");

        let bytes: Vec<u8> = (0..3 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let scratch: Arc<dyn entity_store::ContentStore> = Arc::new(entity_store::MemoryContentStore::new());
        let (entry, closure) = crate::apps::assets::stage_bytes(&bytes, &scratch).unwrap();
        assert!(closure.len() >= 3, "fixture: a blob and at least two large chunks");
        for e in closure {
            writer.content_put(e);
        }

        let sync = crate::apps::assets::resolve_entry(&entry, |h| writer.content_get(h));
        assert!(sync.is_err(), "fixture: a synchronous read cannot see the cold chunks");
        assert!(writer.closure_held(&entry.blob), "but the closure is held");

        let warm = WarmClosures::new();
        let landed = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = landed.clone();
        warm.warm(&writer, entry.blob, move || flag.set(true));
        assert!(landed.get(), "on_ready ran: the window would be marked dirty");
        let loaded = warm.get(&entry.blob).expect("warmed");
        assert_eq!(crate::apps::assets::resolve_entry(&entry, closure_lookup(&loaded)).unwrap(), bytes);
        assert!(warm.bytes() >= bytes.len());

        warm.sweep();
        assert!(warm.bytes() > 0, "asked for during this render: kept");
        warm.sweep();
        assert_eq!(warm.bytes(), 0, "not asked for since: released, and the bytes go with it");
        assert!(warm.get(&entry.blob).is_none());
    }

    /// ⛔ `entity_for_render` over a store that keeps large bodies on disk: a
    /// held large entity is WARMED, never read synchronously (that read is a
    /// counted bug, failed by the e2e suite), and the next render has it. A
    /// small one is answered at once; an absent one is `None` and warms nothing.
    #[test]
    fn a_large_entity_for_a_render_is_warmed_not_read_synchronously() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let big = Entity::new("app/app-save", vec![7u8; entity_store::LARGE_BODY_BYTES + 1]).unwrap();
        let path = format!("/{pid}/app/test/big");
        peers.seed_write(&pid, &path, big.clone());
        let small_path = format!("/{pid}/app/test/small");
        peers.seed_write(&pid, &small_path, make_entity());
        let misses = cold.cold_misses();

        let warm = WarmClosures::new();
        let landed = std::rc::Rc::new(std::cell::Cell::new(0));
        let flag = landed.clone();
        let first = entity_for_render(&peers, &pid, &path, &warm, move || flag.set(flag.get() + 1));
        assert!(first.is_none(), "the first render waits");
        assert_eq!(landed.get(), 1, "on_ready ran when it landed (native: at once)");
        assert_eq!(cold.cold_misses(), misses, "no synchronous read of the large body");
        let second = entity_for_render(&peers, &pid, &path, &warm, || panic!("already warm"));
        assert_eq!(second.expect("the next render has it").data, big.data);

        let small = entity_for_render(&peers, &pid, &small_path, &warm, || panic!("small: no warm"));
        assert!(small.is_some(), "a small entity is answered now");
        let absent = format!("/{pid}/app/test/absent");
        assert!(entity_for_render(&peers, &pid, &absent, &warm, || panic!("absent: no warm")).is_none());
    }

    /// `load_at` and `copy_entity` read a large body from disk where a
    /// synchronous read cannot.
    #[tokio::test]
    async fn load_at_and_copy_entity_read_a_large_body_from_disk() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold);
        let writer = peers.writer_handle_for(&pid).unwrap();
        let big = Entity::new("app/app-save", vec![9u8; entity_store::LARGE_BODY_BYTES + 1]).unwrap();
        let (from, to) = (format!("/{pid}/app/test/from"), format!("/{pid}/app/test/to"));
        peers.seed_write(&pid, &from, big.clone());
        assert!(peers.get_entity(&pid, &from).is_none(), "fixture: cold");
        assert_eq!(writer.load_at(&from).await.unwrap().data, big.data);
        copy_entity(&writer, from, to.clone());
        assert_eq!(peers.entity_hash(&pid, &to), Some(big.content_hash), "copied whole");
        assert!(writer.load_at(&format!("/{pid}/app/test/absent")).await.is_none());
    }

    /// Constructing a handle from a Direct `Peers` returns the
    /// Direct variant wired to the primary peer's PeerShared.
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

