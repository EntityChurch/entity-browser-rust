//! **The folder loop's port over the app's `Peers` façade** — the page's side of
//! [`entity_browser_files_host::port::FolderPeer`] (`DESIGN-2026-11-27-j` §6.1).
//!
//! Each call is the `Peers` method the scheduler called before the port, so both
//! arms answer exactly as they did: the Worker arm's `None` from
//! `subscribe_remote_changes` is still *no doorbell here*, and its reads are
//! still the mirror's. B does not use this; it holds a
//! [`DirectPeer`](entity_browser_files_host::port::DirectPeer).

use entity_browser_files_host::port::{FolderPeer, Renewing, Ring, Subscribing, Watch};
use entity_sdk::body_copy::HeldRead;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::peers::{LocationEntry, Peers};
use crate::adapters::entity::window_watch::WindowWatch;

/// One peer, through the façade.
pub struct PeersPort<'a> {
    peers: &'a Peers,
    peer_id: &'a str,
}

impl Peers {
    /// The folder loop's port for `peer_id`.
    pub fn folder_peer<'a>(&'a self, peer_id: &'a str) -> PeersPort<'a> {
        PeersPort { peers: self, peer_id }
    }
}

impl Watch for WindowWatch {
    fn take_dirty(&self) -> bool {
        WindowWatch::take_dirty(self)
    }
}

impl FolderPeer for PeersPort<'_> {
    fn peer_id(&self) -> String {
        self.peer_id.to_string()
    }

    fn read(&self, path: &str) -> HeldRead {
        self.peers.entity_read(self.peer_id, path)
    }

    fn list(&self, prefix: &str) -> Vec<LocationEntry> {
        self.peers.tree_listing(self.peer_id, prefix)
    }

    fn watch(&self, prefixes: &[String]) -> Box<dyn Watch> {
        let mut watch = WindowWatch::new();
        for p in prefixes {
            self.peers.watch_prefix(&mut watch, self.peer_id, p.clone());
        }
        Box::new(watch)
    }

    fn dispatch(&self) -> Option<DispatchHandle> {
        self.peers.dispatch_handle(self.peer_id)
    }

    fn renew(&self, remote: &str) -> Renewing {
        self.peers.renew_peer(self.peer_id, remote)
    }

    fn subscribe_remote(&self, remote: &str, pattern: String, ring: Ring) -> Option<Subscribing> {
        self.peers.subscribe_remote_changes(self.peer_id, remote, pattern, ring)
    }
}
