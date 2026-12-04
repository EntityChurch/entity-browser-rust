//! `DispatchHandle` — a cloneable, arm-agnostic **dispatch** handle for
//! app-tier flows that make several L1 calls in a row from a spawned task.
//!
//! [`crate::writer_handle::WriterHandle`] is the write-side twin and the reason
//! this shape is already blessed here: an app-tier writer that must survive
//! being moved into a future cannot hold `&Peers`, so it owns the transport
//! instead (`Arc<PeerShared>` on Direct, `Rc<WorkerProxy>` on Worker). That
//! handle is deliberately **fire-and-forget and write-only**, which is enough
//! for an event-log append and not enough for a *conversation*: a flow that
//! reads a result and then dispatches again — list, then read each row; fetch a
//! blob, then fetch the chunks it names — has to await, and it has to still be
//! dispatching after the first `.await` point.
//!
//! Every `Peers` L1 method already returns an **owning** future; what none of
//! them gives you is a way to make the *second* call, because that needs
//! `&Peers` again and the borrow is long gone. Existing multi-step flows work
//! around it by being pumped from the frame loop with a fresh `&Peers` each
//! frame (`MeetSession`, `ChatDelivery`) — a state machine per flow, and the
//! shape AP21 names as a footgun (a pump cannot detect its own changes by
//! diffing around itself). This handle is the alternative for flows that are
//! genuinely sequential rather than reactive: hold it, `.await` in a straight
//! line, and let the arm difference stay in one file.
//!
//! Construct via [`Peers::dispatch_handle`](crate::peers::Peers::dispatch_handle).
//! It does **not** replace `WriterHandle` — a fire-and-forget mirror write
//! should stay fire-and-forget.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use entity_entity::Entity;
use entity_handler::{ExecuteOptions, HandlerResult};

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use entity_wasm_worker_proxy::{WebTransport, WorkerProxy};

/// A future this handle returns. Non-`Send` on wasm (the Worker arm holds
/// `Rc`s and everything runs on the main thread), `Send` on native so a
/// `tokio::spawn` can take it.
#[cfg(not(target_arch = "wasm32"))]
pub type DispatchFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send>>;
#[cfg(target_arch = "wasm32")]
pub type DispatchFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// Why a write a person is about to be told about is not saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsaved {
    /// Written and held, not on disk yet: the store retries it, and it is
    /// saved once the store is durable through `seq`.
    NotYet { seq: u64 },
    /// Refused — nothing is held.
    Failed(String),
}

impl Unsaved {
    #[cfg(target_arch = "wasm32")]
    fn from_sdk(e: entity_sdk::SdkError) -> Self {
        match e {
            entity_sdk::SdkError::NotYetSaved { seq, .. } => Unsaved::NotYet { seq },
            e => Unsaved::Failed(e.to_string()),
        }
    }
}

/// What [`DispatchHandle::put_saved`] returns.
#[cfg(target_arch = "wasm32")]
pub type SavedFuture = Pin<Box<dyn Future<Output = Result<(), Unsaved>>>>;

/// Sleep, on whichever runtime this is. Exists for **caller-owned retry**
/// (§7.2.1): the §6.5 establisher runs exactly one negotiation and never
/// retries it, so a caller whose first cross-peer dispatch loses the
/// establishment race must try again — and a retry with no gap just loses it
/// faster. `ChatDelivery` gets this for free from its 5 Hz poll; a one-shot
/// flow has to ask for it.
///
/// Wasm: `setTimeout` via the window. With no window (a worker context — where
/// today's `DispatchHandle::Worker` does not run, since the proxy lives on the
/// main thread) this returns immediately rather than hanging, which degrades a
/// retry loop to a tight one instead of a deadlock.
#[cfg(not(target_arch = "wasm32"))]
pub async fn delay_ms(ms: u32) {
    tokio::time::sleep(std::time::Duration::from_millis(ms as u64)).await;
}

#[cfg(target_arch = "wasm32")]
pub async fn delay_ms(ms: u32) {
    let Some(window) = web_sys::window() else { return };
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms as i32);
    });
    // A dropped rejecting promise reloads the whole app (`index.html`'s
    // `unhandledrejection` guard), so this is consumed, never `let _ = promise`.
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

#[derive(Clone)]
pub enum DispatchHandle {
    /// Direct arm: the peer's own `PeerContext`, whose L1 methods already
    /// return owning futures — and whether this handle is [`holding`]
    /// (`Self::holding`): a write applied but not yet on disk answers `Ok`.
    Direct(Arc<entity_sdk::PeerContext>, bool),
    /// Worker arm: the proxy plus the peer whose tree/dispatcher the calls
    /// address. Mirrors `WorkerPeerStore`'s own wire conversion — same
    /// `WireEntity`/`WireExecuteOptions` round-trip, so `included` survives
    /// (the worker protocol carries it in both directions, which is what makes
    /// a content pull possible on this arm at all).
    #[cfg(target_arch = "wasm32")]
    Worker {
        proxy: Rc<WorkerProxy<WebTransport>>,
        peer_id: String,
    },
}

/// A holding handle's answer: `NotYetSaved` is the write applied and held
/// (the store retries it), so it is `Ok` — the caller's save mark says whether
/// it reached the disk. Every other error, and every error of a strict
/// handle, is text as before.
fn held_is_applied(r: Result<(), entity_sdk::SdkError>, hold: bool) -> Result<(), String> {
    match r {
        Err(entity_sdk::SdkError::NotYetSaved { .. }) if hold => Ok(()),
        r => r.map_err(|e| e.to_string()),
    }
}

impl DispatchHandle {
    /// ⭐ **This handle, for a flow whose caller tells the person about the
    /// disk itself** — through a `save_ack` mark taken before the flow
    /// (`FilesWindow::say_saved`, `save_ack::acknowledge`). Its `put`, `remove`
    /// and `execute` answer a write that is applied but **not yet on disk** as
    /// `Ok`, so a multi-step flow goes on to its last step instead of stopping
    /// half-done at the first one a struggling disk has not yet taken; the mark
    /// then says *Saving…* / *Not saved yet* / the done copy, or *not saved*
    /// for a refusal.
    ///
    /// ⛔ **Only with a mark.** A strict handle's `NotYetSaved` error is what
    /// keeps every unconverted *saved* honest; a holding handle without a mark
    /// would say *saved* about a write that is not on disk. The Worker arm has
    /// no such state (OPFS has written by the time `put` returns).
    pub fn holding(&self) -> Self {
        match self {
            DispatchHandle::Direct(ctx, _) => DispatchHandle::Direct(ctx.clone(), true),
            #[cfg(target_arch = "wasm32")]
            other @ DispatchHandle::Worker { .. } => other.clone(),
        }
    }

    /// The local peer these calls act as — the id a counterpart sees, and the
    /// peer whose pool, grants and routes the dispatch rides.
    pub fn local_peer_id(&self) -> String {
        match self {
            DispatchHandle::Direct(ctx, _) => ctx.peer_id().to_string(),
            #[cfg(target_arch = "wasm32")]
            DispatchHandle::Worker { peer_id, .. } => peer_id.clone(),
        }
    }

    /// One L1 `execute`. A local target is a bare handler URI
    /// (`system/content`); a remote one is `entity://{peer}/system/content`
    /// and resolves through the connection pool — over whatever transport
    /// reaches it.
    pub fn execute(
        &self,
        handler_uri: String,
        operation: String,
        params: Entity,
        opts: ExecuteOptions,
    ) -> DispatchFuture<HandlerResult> {
        match self {
            DispatchHandle::Direct(ctx, false) => {
                let fut = ctx.execute(handler_uri, operation, params, opts);
                Box::pin(async move { fut.await.map_err(|e| e.to_string()) })
            }
            DispatchHandle::Direct(ctx, true) => {
                let fut = ctx.execute_held(handler_uri, operation, params, opts);
                Box::pin(async move { fut.await.map_err(|e| e.to_string()) })
            }
            #[cfg(target_arch = "wasm32")]
            DispatchHandle::Worker { proxy, peer_id } => {
                let (proxy, peer_id) = (proxy.clone(), peer_id.clone());
                Box::pin(async move {
                    let wire_params =
                        entity_wasm_worker_protocol::WireEntity::try_from(params)
                            .map_err(|e| format!("Entity→WireEntity conversion: {e}"))?;
                    let wire_opts =
                        entity_wasm_worker_protocol::WireExecuteOptions::from(&opts);
                    let wire_result = proxy
                        .execute(peer_id, handler_uri, operation, wire_params, wire_opts)
                        .await
                        .map_err(|e| format!("proxy.execute: {e:?}"))?;
                    HandlerResult::try_from(wire_result)
                        .map_err(|e| format!("WireHandlerResult→HandlerResult: {e}"))
                })
            }
        }
    }

    /// Write `entity` at `path` in the **local** peer's tree, awaited. Uses each
    /// arm's own put (not a hand-rolled `system/tree:put` execute) so the
    /// Direct arm's generation bump and the Worker arm's cache-reflection wait
    /// both still happen — the two things a raw dispatch would silently skip.
    pub fn put(&self, path: String, entity: Entity) -> DispatchFuture<()> {
        match self {
            DispatchHandle::Direct(ctx, hold) => {
                let (fut, hold) = (ctx.put(path, entity), *hold);
                Box::pin(async move { held_is_applied(fut.await.map(|_| ()), hold) })
            }
            #[cfg(target_arch = "wasm32")]
            DispatchHandle::Worker { proxy, peer_id } => {
                let (proxy, peer_id) = (proxy.clone(), peer_id.clone());
                Box::pin(async move {
                    let wire = entity_wasm_worker_protocol::WireEntity::try_from(entity)
                        .map_err(|e| format!("Entity→WireEntity conversion: {e}"))?;
                    proxy
                        .put_and_wait_for_cache(peer_id, path, wire, 5_000)
                        .await
                        .map_err(|e| format!("proxy.put_and_wait_for_cache: {e:?}"))?;
                    Ok(())
                })
            }
        }
    }

    /// [`Self::put`], **for a write a person is told about**: the SDK's
    /// `NotYetSaved` kept as a fact rather than erased into text, so a surface
    /// can say *not saved yet* and then *saved* when the retry lands
    /// (`DESIGN-2026-11-16-b` §1b, R3).
    #[cfg(target_arch = "wasm32")]
    pub fn put_saved(&self, path: String, entity: Entity) -> SavedFuture {
        match self {
            DispatchHandle::Direct(ctx, _) => {
                let fut = ctx.put(path, entity);
                Box::pin(async move { fut.await.map(|_| ()).map_err(Unsaved::from_sdk) })
            }
            DispatchHandle::Worker { .. } => {
                let fut = self.put(path, entity);
                Box::pin(async move { fut.await.map_err(Unsaved::Failed) })
            }
        }
    }

    /// [`Self::remove`], typed as [`Self::put_saved`] is.
    #[cfg(target_arch = "wasm32")]
    pub fn remove_saved(&self, path: String) -> SavedFuture {
        match self {
            DispatchHandle::Direct(ctx, _) => {
                let ctx = ctx.clone();
                Box::pin(async move { ctx.remove(&path).await.map(|_| ()).map_err(Unsaved::from_sdk) })
            }
            DispatchHandle::Worker { .. } => {
                let fut = self.remove(path);
                Box::pin(async move { fut.await.map_err(Unsaved::Failed) })
            }
        }
    }

    /// Wait for this peer's queued writes to reach the disk when more than
    /// `above` bytes are waiting: the backpressure a long write needs so it
    /// never queues faster than the store saves (`B-153` P3). Only the Direct
    /// arm's IndexedDB store queues; OPFS (the Worker arm) has written a body by
    /// the time its put returns, and an in-memory store has nowhere to write.
    /// ⛔ A failed save is an `Err`: a writer that kept going would hold
    /// everything it wrote in memory, which is the failure this exists to stop.
    pub async fn settle_writes(&self, above: u64) -> Result<(), String> {
        #[cfg(test)]
        if let Some(why) = settle_test::failing() {
            return Err(why);
        }
        #[cfg(target_arch = "wasm32")]
        if let DispatchHandle::Direct(ctx, _) = self {
            if let Some(cp) = ctx.idb_checkpoint().cloned() {
                if cp.health().pending_bytes > above {
                    return cp.checkpoint().await.map_err(|e| format!("saving to this device failed: {e}"));
                }
            }
        }
        let _ = above;
        Ok(())
    }

    /// Unbind `path` in the **local** peer's tree, awaited — [`Self::put`]'s
    /// twin. On Direct it is the SDK's dispatched remove, which answers once
    /// the remove is on disk (`DESIGN-2026-11-16-b` §1b). It was an L0 store
    /// remove that resolved at once: a "settled" that a reload could undo.
    pub fn remove(&self, path: String) -> DispatchFuture<()> {
        match self {
            DispatchHandle::Direct(ctx, hold) => {
                let (ctx, hold) = (ctx.clone(), *hold);
                Box::pin(async move { held_is_applied(ctx.remove(&path).await.map(|_| ()), hold) })
            }
            #[cfg(target_arch = "wasm32")]
            DispatchHandle::Worker { proxy, peer_id } => {
                let (proxy, peer_id) = (proxy.clone(), peer_id.clone());
                Box::pin(async move { proxy.remove(peer_id, path).await.map(|_| ()).map_err(|e| format!("proxy.remove: {e:?}")) })
            }
        }
    }
}

/// A test's way to make [`DispatchHandle::settle_writes`] fail, as a full disk
/// makes it fail in a browser (natively there is no write queue to settle).
/// Per thread, so it reaches only the test that set it.
#[cfg(test)]
pub(crate) mod settle_test {
    use std::cell::RefCell;

    thread_local! {
        static FAILING: RefCell<Option<String>> = const { RefCell::new(None) };
        static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// While the guard lives, every settle on this thread is `Err(why)`.
    pub(crate) fn fail_with(why: &str) -> Guard {
        FAILING.with(|f| *f.borrow_mut() = Some(why.to_string()));
        Guard
    }

    /// Settles asked for on this thread, failing or not.
    pub(crate) fn calls() -> usize {
        CALLS.with(|c| c.get())
    }

    pub(super) fn failing() -> Option<String> {
        CALLS.with(|c| c.set(c.get() + 1));
        FAILING.with(|f| f.borrow().clone())
    }

    pub(crate) struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            FAILING.with(|f| *f.borrow_mut() = None);
        }
    }
}
