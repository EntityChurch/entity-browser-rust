//! ⭐ **What the page spells on top of a [`DispatchHandle`]** (core-rust `-09-h` step 1, `B-345`,
//! `DESIGN-2026-12-09-l`): [`DispatchExt`] (the detached writes, the ordering write, the closure
//! loaders, each one call into the SDK), the write [`fence`], the host's spawn seams, and the render
//! helpers that read ahead of a synchronous render ([`WarmClosures`], [`read_for_render`]).
//!
//! The page had a write handle of its own, a two-arm enum beside the dispatch handle with a write
//! engine and the content forms of its own. Those moved to the SDK (the awaited forms onto
//! [`DispatchHandle`] in `entity-sdk-dispatch`, the bound-write loop and the detached writes into
//! `entity-sdk-port::write`), and the name went with S5: **one handle.**
//!
//! ⛔ **A detached write is `*_detached`.** [`DispatchHandle::put`] returns a future; a
//! `handle.put(p, e);` drops it and writes nothing (rustc warns, and `make lint` denies the warning on
//! native; a wasm-only site has only the name). Fire-and-forget is
//! [`DispatchExt::put_detached`].

use entity_entity::Entity;

pub use entity_sdk_dispatch::dispatch_handle::{DispatchHandle, Over};
pub use entity_sdk_files::closure::ClosureLoad;

/// ⭐ **What the page spells on top of the handle**: the detached writes (the port's, numbered in
/// [`fence`]), the ordering write, and the closure loaders (`entity-sdk-files::closure`). Every one
/// is a call into the SDK; nothing here chooses an arm.
pub trait DispatchExt {
    /// The handle a write goes through: an `OpenOnly` mark is for dispatches, and a local write opens
    /// no connection, so it is unwrapped.
    fn from_dispatch(dispatch: &DispatchHandle) -> DispatchHandle {
        let mut arm = dispatch;
        while let DispatchHandle::OpenOnly(inner) = arm {
            arm = inner;
        }
        arm.clone()
    }

    /// ⛔ Fire-and-forget write at `path` (`entity_sdk_port::write::put_detached`): spawned, numbered,
    /// its refusal logged. On wasm it is not visible to the code right after this call: a caller
    /// that reads the value back awaits [`Self::put_wait`].
    fn put_detached(&self, path: String, entity: Entity);

    /// Fire-and-forget remove at `path`. Same shape as [`Self::put_detached`].
    fn remove_detached(&self, path: String);

    /// Binding-safe content reclaim, fire-and-forget (`DispatchHandle::content_remove`, spawned).
    fn content_remove_detached(&self, hash: entity_hash::Hash);

    /// Awaitable write at `path`, resolved once the owning store took it, so a dispatch made after
    /// awaiting this observes the value (`program_host`'s tick ordering). No Worker mirror wait:
    /// `DispatchHandle::put_without_mirror_wait`.
    fn put_wait(&self, path: String, entity: Entity) -> entity_sdk_dispatch::dispatch_handle::DispatchFuture<()>;

    /// `entity_sdk_files::closure::load_closure`.
    fn load_closure(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = Vec<Entity>>;

    /// `entity_sdk_files::closure::load_closure_outcome`.
    fn load_closure_outcome(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = ClosureLoad>;

    /// `entity_sdk_files::closure::closure_held`.
    fn closure_held(&self, blob: &entity_hash::Hash) -> bool;

    /// `entity_sdk_files::closure::closure_held_awaited`.
    fn closure_held_awaited(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = bool>;
}

impl DispatchExt for DispatchHandle {
    fn put_detached(&self, path: String, entity: Entity) {
        entity_sdk_port::write::put_detached(self, path, entity);
    }

    fn remove_detached(&self, path: String) {
        entity_sdk_port::write::remove_detached(self, path);
    }

    fn content_remove_detached(&self, hash: entity_hash::Hash) {
        entity_sdk_port::write::content_remove_detached(self, hash);
    }

    fn put_wait(&self, path: String, entity: Entity) -> entity_sdk_dispatch::dispatch_handle::DispatchFuture<()> {
        self.put_without_mirror_wait(path, entity)
    }

    fn load_closure(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = Vec<Entity>> {
        entity_sdk_files::closure::load_closure(self, blob)
    }

    fn load_closure_outcome(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = ClosureLoad> {
        entity_sdk_files::closure::load_closure_outcome(self, blob)
    }

    fn closure_held(&self, blob: &entity_hash::Hash) -> bool {
        entity_sdk_files::closure::closure_held(self, blob)
    }

    fn closure_held_awaited(&self, blob: &entity_hash::Hash) -> impl std::future::Future<Output = bool> {
        entity_sdk_files::closure::closure_held_awaited(self, blob)
    }
}

/// ⛔ **The writes a host has spawned and not yet had answered** (`B-178` step 5): the numbering and
/// the barrier are `entity_sdk_dispatch::fence`, and [`fence::spawn_tracked`] is the port's
/// (`entity_sdk_port::write`), on the spawner the host installed.
pub mod fence {
    pub use entity_sdk_dispatch::fence::{all_kept, begin, end, in_flight, now, range, settled, Range};
    pub use entity_sdk_port::write::spawn_tracked;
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
    pub fn warm(&self, writer: &DispatchHandle, blob: entity_hash::Hash, on_ready: impl FnOnce() + 'static) {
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
/// [`DispatchHandle::load_at`], since a large body is on disk, then `put`.
/// `done` says which [`Copied`] it was. On native it completes now. ⛔ Say
/// nothing about the copy before `done`: it is spawned, and "Backed up" used to
/// be said before it was even in memory.
pub fn copy_entity(writer: &DispatchHandle, from: String, to: String, done: impl FnOnce(Copied) + 'static) {
    let writer = writer.clone();
    run_local(async move {
        match writer.load_at(&from).await {
            Ok(Some(e)) => {
                let copied = e.content_hash;
                writer.put_detached(to, e);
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

/// Run an awaited **write** now: polled once at the call, so a binding made in
/// memory is visible right after it (K-57); the rest is spawned. ⭐ **The body
/// is `files-host`'s** (`entity_sdk_port::spawn::write_now`): on native
/// it completes through the spawner the HOST installed on this thread (B's duty
/// thread installs one), and with none installed it is abandoned and logged, as
/// it always was.
///
/// ⚠ Nothing it runs is readable in the same pass on IndexedDB: a dispatched
/// write is kept before it is seen (`B-178` step 5). A read-then-act flow
/// wants [`run_local`].
pub(crate) fn write_now(fut: impl std::future::Future<Output = ()> + 'static) {
    entity_sdk_port::spawn::write_now(fut);
}

/// Run a local future: spawned on wasm; on native, through the host's installed
/// spawner, else polled once (`entity_sdk_port::spawn::run_local`, whose module
/// doc carries the ⛔). A test defers it by installing one ([`deferred`]).
pub(crate) fn run_local(fut: impl std::future::Future<Output = ()> + 'static) {
    entity_sdk_port::spawn::run_local(fut);
}

/// [`run_local`] **as wasm runs it**, for a test: a spawned future runs after
/// the synchronous code that spawned it, not inside it. Native `run_local`
/// polls inline, so a caller that writes right after spawning a read of the
/// same path passes natively and is wrong in the browser — an import's backup
/// read the save the import had just put (`B-153`).
///
/// The host's own spawner seam (`entity_sdk_port::spawn::install`), so it defers
/// every spawn the SDK makes for this thread too: the port's detached writes, a
/// bound write that pended, a tracked flow.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod deferred {
    use std::cell::RefCell;
    use std::rc::Rc;

    use entity_sdk_port::spawn::LocalFuture;

    /// Run `f` with spawning deferred, then run what it spawned (and what
    /// that spawned) until nothing is left.
    pub fn spawn_after<R>(f: impl FnOnce() -> R) -> R {
        let queue: Rc<RefCell<Vec<LocalFuture>>> = Rc::default();
        let into = queue.clone();
        let installed = entity_sdk_port::spawn::install(Rc::new(move |fut| into.borrow_mut().push(fut)));
        let out = f();
        loop {
            let batch = std::mem::take(&mut *queue.borrow_mut());
            if batch.is_empty() {
                break;
            }
            for mut fut in batch {
                let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
                assert!(fut.as_mut().poll(&mut cx).is_ready(), "a native store pended");
            }
        }
        drop(installed);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;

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
        let writer = peers.dispatch_handle(&pid).expect("a writer for the cold peer");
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
        let writer = peers.dispatch_handle(&pid).expect("a writer for the cold peer");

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
        let writer = peers.dispatch_handle(&pid).expect("a writer");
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

        let writer = peers.dispatch_handle(&pid).expect("a direct peer has a writer");
        writer.content_remove_detached(blob_h);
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
        let writer = peers.dispatch_handle(&pid).unwrap();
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
        let writer = peers.dispatch_handle(&pid).unwrap();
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
    fn direct_dispatch_handle_is_constructed() {
        let peers = Peers::new_direct();
        let handle = peers.primary_dispatch_handle().expect("Direct peers yield a handle");
        match handle {
            DispatchHandle::Direct(_) => {}
            #[cfg(target_arch = "wasm32")]
            DispatchHandle::Worker { .. } => panic!("expected Direct variant"),
            DispatchHandle::OpenOnly(_) => panic!("expected Direct variant"),
        }
    }

    /// `put` through the Direct variant lands in the underlying tree
    /// — verifies the abstraction doesn't drop writes.
    #[test]
    fn direct_put_writes_to_tree() {
        let peers = Peers::new_direct();
        let handle = peers.primary_dispatch_handle().expect("handle");
        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/marker", pid);
        handle.put_detached(path.clone(), make_entity());

        let read_back = peers.get_entity(&pid, &path).expect("entity present");
        assert_eq!(read_back.entity_type, "app/test/marker");
    }

    /// `remove` through the Direct variant drops the entry.
    #[test]
    fn direct_remove_drops_entry() {
        let peers = Peers::new_direct();
        let handle = peers.primary_dispatch_handle().expect("handle");
        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/marker", pid);
        handle.put_detached(path.clone(), make_entity());
        assert!(peers.get_entity(&pid, &path).is_some(), "put landed");

        handle.remove_detached(path.clone());
        assert!(peers.get_entity(&pid, &path).is_none(), "remove dropped it");
    }

    /// `dispatch_handle(peer)` round-trips a write keyed to that peer.
    /// The point of the per-peer variant is that on the Worker arm it targets
    /// the peer's OWN store (so a `/{peer}/...` read sees it) instead of the
    /// primary's — native shares one store, so this asserts the API exists and
    /// lands the write where the matching reader looks. Pairs with the
    /// Worker-arm e2e that exercises the cross-store divergence directly.
    #[test]
    fn per_peer_dispatch_handle_writes_under_its_peer() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let handle = peers
            .dispatch_handle(&pid)
            .expect("per-peer handle for a hosted peer");
        let path = format!("/{}/app/test/per_peer", pid);
        handle.put_detached(path.clone(), make_entity());
        assert!(
            peers.get_entity(&pid, &path).is_some(),
            "per-peer writer lands where get_entity(peer, …) reads"
        );
        // An unrouted peer yields no handle — never a silent fall-through to
        // the primary's store (the divergence this method exists to prevent).
        assert!(peers.dispatch_handle("ghost-peer").is_none());
    }

    /// The handle is `Clone` — required so writers can move clones
    /// into spawned futures. This is a compile-time guarantee but
    /// asserting it in a test makes the intent explicit and locks the
    /// Clone bound in.
    #[test]
    fn handle_is_clone_and_clones_share_target() {
        let peers = Peers::new_direct();
        let handle = peers.primary_dispatch_handle().expect("handle");
        let clone = handle.clone();

        let pid = peers.primary_peer_id().to_string();
        let path = format!("/{}/app/test/from_clone", pid);
        clone.put_detached(path.clone(), make_entity());

        // Original handle (not the clone) reads via the same Peers —
        // they're two views of the same underlying transport.
        assert!(peers.get_entity(&pid, &path).is_some());
    }
}

