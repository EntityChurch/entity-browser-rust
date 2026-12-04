//! ⭐⭐ **What the folder loop's scheduler needs from the peer it runs on** —
//! `DESIGN-2026-11-27-j` §6.1, slice S4.1.
//!
//! Seven calls, measured from the scheduler at `ae508d49`, and on a peer this
//! process owns each is ONE `PeerContext` call: a read, a listing, a local
//! prefix watch, the dispatch handle, `connect:renew`, and a remote subscribe
//! (the doorbell). So B's side of the port is one impl over its own
//! `PeerContext`, here rather than in `backend/` (S4.2). The page's side is
//! the app's, over its `Peers` façade, because only the page has a Worker arm.
//!
//! ⚠ **`renew` is not a dial.** It asks a peer this one is ALREADY connected
//! to for the grant its policy gives us now (core §4.4, `B-104`). Who connects
//! to whom is the host's business and stays out of this trait.

use std::future::Future;
use std::pin::Pin;
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk::body_copy::HeldRead;
use entity_sdk::subscription::L1SubscriptionHandle;
use entity_store::LocationEntry;

/// A future awaited on the thread that built it — the page's one thread, or
/// B's duty thread.
pub type LocalFuture<T> = Pin<Box<dyn Future<Output = T>>>;

/// `connect:renew`'s answer: the renewed token's hash, hex.
pub type Renewing = LocalFuture<Result<String, String>>;

/// A remote subscribe's answer: the handle, held to keep it.
pub type Subscribing = LocalFuture<Result<L1SubscriptionHandle, String>>;

/// What a doorbell calls when the remote side changes. The path is `None`
/// when we hold no tree `get` on it (core-rust G-20d-3).
pub type Ring = Box<dyn Fn(Option<String>) + Send + Sync>;

/// A local prefix watch: dirty when anything under its prefixes changed since
/// the last [`take_dirty`](Self::take_dirty). **Starts dirty**, so the first
/// look is a boot pass. Dropping it unsubscribes.
pub trait Watch {
    fn take_dirty(&self) -> bool;
}

/// ⭐ The port. One value per peer: every call is about [`peer_id`](Self::peer_id)'s
/// own tree, or made as that peer.
pub trait FolderPeer {
    /// The peer the loop runs as.
    fn peer_id(&self) -> String;
    /// One path in our own tree, saying which of the four answers it is.
    fn read(&self, path: &str) -> HeldRead;
    /// Everything bound under `prefix` in our own tree.
    fn list(&self, prefix: &str) -> Vec<LocationEntry>;
    /// One watch over all of `prefixes`.
    fn watch(&self, prefixes: &[String]) -> Box<dyn Watch>;
    /// The handle every leg of a sync is written against.
    fn dispatch(&self) -> Option<DispatchHandle>;
    /// `connect:renew` with `remote`; resolves to the renewed token's hash, hex.
    fn renew(&self, remote: &str) -> Renewing;
    /// Subscribe to `pattern` at `remote`. **`None` means this peer cannot**
    /// (the page's Worker arm), and the caller stays on its timer.
    fn subscribe_remote(&self, remote: &str, pattern: String, ring: Ring) -> Option<Subscribing>;
}

/// A [`Watch`] over the peer's own store: a flag its prefix subscriptions set.
struct StoreWatch {
    dirty: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Held to keep the subscriptions; dropping them unsubscribes.
    _handles: Vec<entity_sdk::sdk::SubscriptionHandle>,
}

impl Watch for StoreWatch {
    fn take_dirty(&self) -> bool {
        self.dirty.swap(false, std::sync::atomic::Ordering::AcqRel)
    }
}

/// ⭐ **B's side of the port: a peer this process owns** (`DESIGN-2026-11-27-j`
/// §6.1, S4.2). Each method is the one `PeerContext` call the app's Direct arm
/// makes for the same question, so a loop over this and a loop over the
/// page's `Peers` on the Direct arm ask the store the same things.
pub struct DirectPeer {
    ctx: std::sync::Arc<entity_sdk::PeerContext>,
}

impl DirectPeer {
    pub fn new(ctx: std::sync::Arc<entity_sdk::PeerContext>) -> Self {
        DirectPeer { ctx }
    }
}

impl FolderPeer for DirectPeer {
    fn peer_id(&self) -> String {
        self.ctx.peer_id().to_string()
    }

    fn read(&self, path: &str) -> HeldRead {
        self.ctx.store().read(path)
    }

    fn list(&self, prefix: &str) -> Vec<LocationEntry> {
        self.ctx.store().list(prefix)
    }

    fn watch(&self, prefixes: &[String]) -> Box<dyn Watch> {
        // Starts dirty, as the trait says: the first look is a boot pass.
        let dirty = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let handles = prefixes
            .iter()
            .map(|p| {
                let d = dirty.clone();
                self.ctx.store().on_prefix_change(p.clone(), move |_| d.store(true, std::sync::atomic::Ordering::Release))
            })
            .collect();
        Box::new(StoreWatch { dirty, _handles: handles })
    }

    fn dispatch(&self) -> Option<DispatchHandle> {
        Some(DispatchHandle::Direct(self.ctx.clone()))
    }

    fn renew(&self, remote: &str) -> Renewing {
        let renew = self.ctx.renew(remote);
        Box::pin(async move { renew.await.map(|h| h.to_hex()).map_err(|e| e.to_string()) })
    }

    fn subscribe_remote(&self, remote: &str, pattern: String, ring: Ring) -> Option<Subscribing> {
        let fut = self.ctx.subscribe_at(remote.to_string(), pattern, move |ev| ring(ev.path));
        Some(Box::pin(async move { fut.await.map_err(|e| e.to_string()) }))
    }
}
