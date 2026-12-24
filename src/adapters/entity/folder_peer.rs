//! **The folder loop's port over the app's `Peers` façade** — the page's side of
//! [`entity_sdk_port::port::HostPeer`] (`DESIGN-2026-11-27-j` §6.1).
//!
//! Each call is the `Peers` method the scheduler called before the port, so both
//! arms answer exactly as they did: the Worker arm's `None` from
//! `subscribe_remote_changes` is still *no doorbell here*, and its reads are
//! still the mirror's. B does not use this; it holds a
//! [`DirectPeer`](entity_sdk_port::port::DirectPeer).

use std::borrow::Cow;

use entity_sdk_port::port::{HostPeer, PayloadRing, Renewing, Ring, Subscribing, Watch};
use entity_sdk::body_copy::HeldRead;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::peers::{LocationEntry, Peers};
use crate::adapters::entity::window_watch::WindowWatch;

/// One peer, through the façade.
pub struct PeersPort<'a> {
    peers: &'a Peers,
    /// Owned when the caller's id does not outlive the port: the shell's session is asked for a
    /// port by an id it does not hold ([`entity_shell_port::HostPeers::host_peer`]).
    peer_id: Cow<'a, str>,
}

impl Peers {
    /// The folder loop's port for `peer_id`.
    pub fn folder_peer<'a>(&'a self, peer_id: &'a str) -> PeersPort<'a> {
        PeersPort { peers: self, peer_id: Cow::Borrowed(peer_id) }
    }

    /// [`Self::folder_peer`] over an id the port keeps.
    pub fn peer_port(&self, peer_id: String) -> PeersPort<'_> {
        PeersPort { peers: self, peer_id: Cow::Owned(peer_id) }
    }
}

impl Watch for WindowWatch {
    fn take_dirty(&self) -> bool {
        WindowWatch::take_dirty(self)
    }
}

impl HostPeer for PeersPort<'_> {
    fn peer_id(&self) -> String {
        self.peer_id.to_string()
    }

    fn read(&self, path: &str) -> HeldRead {
        self.peers.entity_read(&self.peer_id, path)
    }

    /// The store's header on Direct, so a body kept on disk is not loaded to answer it (`B-153`); the
    /// trait's default reads the body, and a cold one said *not found* to `cat`.
    fn header(&self, path: &str) -> Option<entity_store::Header> {
        self.peers.entity_header(&self.peer_id, path)
    }

    fn list(&self, prefix: &str) -> Vec<LocationEntry> {
        self.peers.tree_listing(&self.peer_id, prefix)
    }

    fn watch(&self, prefixes: &[String]) -> Box<dyn Watch> {
        let mut watch = WindowWatch::new();
        for p in prefixes {
            self.peers.watch_prefix(&mut watch, &self.peer_id, p.clone());
        }
        Box::new(watch)
    }

    fn dispatch(&self) -> Option<DispatchHandle> {
        self.peers.dispatch_handle(&self.peer_id)
    }

    fn renew(&self, remote: &str) -> Renewing {
        self.peers.renew_peer(&self.peer_id, remote)
    }

    fn subscribe_remote(&self, remote: &str, pattern: String, ring: Ring, open_only: bool) -> Option<Subscribing> {
        self.peers.subscribe_remote_changes(&self.peer_id, remote, pattern, open_only, ring)
    }

    /// Direct arm only: `None` on the Worker arm, whose proxy carries a path and no entity, and the
    /// caller takes [`subscribe_remote`](HostPeer::subscribe_remote).
    fn subscribe_remote_payload(&self, remote: &str, pattern: String, ring: PayloadRing, open_only: bool) -> Option<Subscribing> {
        self.peers.subscribe_remote_payload(&self.peer_id, remote, pattern, open_only, ring)
    }

    /// The liveness read-model, from this peer's vantage only: on the page a
    /// `connected` row from before the reload reads as not open
    /// (`peer_liveness::demote_if_from_before`), which is the case FILES A13-1
    /// is about. The loop watches the prefix, so the Worker arm's mirror is seeded.
    fn link_open(&self, remote: &str) -> bool {
        crate::adapters::connectivity::peer_liveness::read_peer_liveness(self.peers, &self.peer_id)
            .into_iter()
            .any(|row| row.remote_pid == remote && row.status.is_connected())
    }

    /// ⭐ FILES A13-1's last sentence on the page: the reach window refuses a
    /// WebRTC dial nobody asked for, and a run started by a trigger for a folder
    /// this peer keeps was asked for — by the keep (`B-320`, D4).
    fn arm_dial(&self, remote: &str) {
        crate::adapters::connectivity::reach_window::arm(remote);
    }

    /// The browser's `fetch`. Natively the page has none (a test hands its own source to what it drives).
    fn bytes(&self) -> Option<std::rc::Rc<dyn entity_sdk_port::fetch::BinSource>> {
        #[cfg(target_arch = "wasm32")]
        return Some(std::rc::Rc::new(crate::adapters::browser::fetch_bin::FetchBinSource));
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    /// The map the page loaded at boot and revalidated against its deployment document
    /// (`peer_supersession::load`, `revalidate`): a synchronous read of the prefix on the Worker arm
    /// could be empty, so the page does not re-read it here.
    fn resolve_peer(&self, peer: &str) -> String {
        crate::adapters::storage::peer_supersession::resolve(peer)
    }

    fn hash_at(&self, path: &str) -> Option<entity_hash::Hash> {
        self.peers.entity_hash(&self.peer_id, path)
    }

    /// ⛔ Not [`read`](Self::read): on the Worker arm a path no subscription covers reads *not held*,
    /// and a write must not take that for *absent* (`write_base_of_mirror`).
    fn read_for_write(&self, path: &str) -> entity_sdk_port::port::WriteBase {
        self.peers.read_for_write(&self.peer_id, path)
    }
}
