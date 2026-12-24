//! The shell window's session over the app's `Peers`, and its two sinks (`SelectionSink`,
//! `AppActionSink`).
//!
//! ⭐ **The data half is core-rust's `entity_shell_port::ShellBinding`, over our port**
//! (`B-357`, their C4): every read, write, query and dispatch a verb makes goes through
//! [`PeersPort`](crate::adapters::entity::folder_peer::PeersPort), the same port the duties use,
//! so the shell does what Godot's does. This module is only what the page decides: which peers,
//! which connections, and the dispatch ladder ([`Ladder`](crate::adapters::entity::ops::execute)).

use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;

use entity_shell::{
    AppActionSink, BoxAttempts, PeerMode, PeerSession, SelectionSink, ShellRequest, Target, TailInfo,
};
use entity_shell_port::{HostPeers, ShellBinding};
use entity_sdk_port::port::HostPeer;

use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::WindowId;
use super::model::TailEntry;

/// The shell's binding for one verb call: the data half over this page's session.
pub fn binding<'a>(peers: &'a Peers, bound_peer: &'a str) -> ShellBinding<PeersSession<'a>> {
    ShellBinding::new(PeersSession { peers, bound_peer })
}

/// The page's [`PeerSession`] + [`HostPeers`], borrowed for one verb call.
///
/// Connected-peer enumeration goes through the app-tier
/// `connections::read_connected` registry — that is the source of
/// truth for "currently connected remotes" in this app (the SDK pool
/// is internal).
pub struct PeersSession<'a> {
    peers: &'a Peers,
    bound_peer: &'a str,
}

impl HostPeers for PeersSession<'_> {
    fn host_peer(&self, peer_id: &str) -> Option<Box<dyn HostPeer + '_>> {
        self.peers.dispatch_handle(peer_id)?;
        Some(Box::new(self.peers.peer_port(peer_id.to_string())))
    }
}

impl PeerSession for PeersSession<'_> {
    fn peer_id(&self) -> &str {
        self.bound_peer
    }

    fn primary_peer_id(&self) -> String {
        self.peers.primary_peer_id().to_string()
    }

    fn peer_ids(&self) -> Vec<String> {
        self.peers.peer_ids()
    }

    fn connected_peers(&self) -> Vec<String> {
        crate::adapters::connectivity::connections::read_connected(self.peers)
    }

    fn peer_label(&self, peer_id: &str) -> Option<String> {
        self.peers
            .peer_metadata(peer_id)
            .and_then(|m| m.label)
    }

    fn primary_arm(&self) -> &'static str {
        if self.peers.primary_is_direct() {
            "Direct" // i18n-ignore — SDK arm identifier, not UI text
        } else {
            "Worker" // i18n-ignore — SDK arm identifier, not UI text
        }
    }

    fn remove_connection(&self, peer_id: &str) {
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(self.peers);
        connections.remove(peer_id);
    }

    fn connect_peer(
        &self,
        from_peer: &str,
        address: String,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<String, String>> {
        // Wrap `Peers::connect_peer` so success updates the local
        // connections registry before returning the remote pid (the
        // existing verb did this inline; crate-side connect verb just
        // forwards the success).
        let connect_fut = self.peers.connect_peer(from_peer, address.clone());
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(self.peers);
        Box::pin(async move {
            match connect_fut.await {
                Ok(remote_pid) => {
                    // Remember the address that worked → one-tap reconnect (§13.2).
                    connections.add(&remote_pid);
                    Ok(remote_pid)
                }
                Err(e) => Err(e),
            }
        })
    }

    /// The app's one dispatch ladder (`ops::execute`'s), for `exec`: renew a stale grant, redial a
    /// dead connection, take a refusal at its word for a while, one access row per attempt. A local
    /// target never retries.
    fn attempts(&self, target: &Target) -> BoxAttempts {
        Box::new(crate::adapters::entity::ops::execute::Ladder::new(
            self.peers,
            &target.peer_id,
            &target.handler_uri,
            &target.operation,
            target.resource.as_deref(),
        ))
    }
}

/// `SelectionSink` impl that publishes through the app's
/// `selection::publish_entity_selection` (writes both per-panel and
/// app-aggregate slots).
pub struct PanelSelectionSink<'a> {
    peers: &'a Peers,
    peer_id: &'a str,
    window_id: WindowId,
}

impl<'a> PanelSelectionSink<'a> {
    pub fn new(peers: &'a Peers, peer_id: &'a str, window_id: WindowId) -> Self {
        Self { peers, peer_id, window_id }
    }
}

impl<'a> SelectionSink for PanelSelectionSink<'a> {
    fn publish(&self, path: &str) {
        crate::shell::windowing::selection::publish_entity_selection(
            self.peers,
            self.peer_id,
            self.window_id,
            path,
        );
    }
}

/// `AppActionSink` impl that pushes `ShellRequest` variants onto the
/// shell window's `pending_out` queue as the embedding-side `Action`
/// variants. Also exposes the window catalog (`model::window_types`) for `open` and
/// reads `ShellModel::tails` for `tails`.
pub struct ShellActionSink<'a> {
    pending: &'a Mutex<Vec<crate::shell::action::Action>>,
    window_id: WindowId,
    tails_handle: Arc<Mutex<Vec<TailEntry>>>,
}

impl<'a> ShellActionSink<'a> {
    pub fn new(
        pending: &'a Mutex<Vec<crate::shell::action::Action>>,
        window_id: WindowId,
        tails_handle: Arc<Mutex<Vec<TailEntry>>>,
    ) -> Self {
        Self { pending, window_id, tails_handle }
    }
}

impl<'a> AppActionSink for ShellActionSink<'a> {
    fn submit(&self, request: ShellRequest) {
        let action = match request {
            ShellRequest::SpawnWindow { type_name, peer_id } => {
                // SpawnWindow's `type_name` is `&'static str` — look
                // up the crate-resolved name against our static list.
                let resolved = resolve_static_window_name(&type_name)
                    .unwrap_or("Shell"); // i18n-ignore — identity key; mirrors WindowType.name
                crate::shell::action::Action::SpawnWindow {
                    type_name: resolved,
                    peer_id,
                    // `window open <type>` names a window, never a subject —
                    // the shell's aimed verb is `name open`, which routes
                    // through `open_target` and does not come through here.
                    target: None,
                }
            }
            ShellRequest::CreatePeer { mode, label } => {
                let app_mode = match mode {
                    PeerMode::Frontend => crate::base::peer_mode::PeerMode::Frontend,
                    PeerMode::BackendMemory => crate::base::peer_mode::PeerMode::BackendMemory,
                    PeerMode::BackendOpfs => crate::base::peer_mode::PeerMode::BackendOpfs,
                };
                crate::shell::action::Action::CreatePeerWithMode { label, mode: app_mode }
            }
            ShellRequest::DeletePeer { peer_id } => {
                crate::shell::action::Action::DeletePeer(peer_id)
            }
            ShellRequest::RenamePeer { peer_id, label } => {
                crate::shell::action::Action::RenamePeer { peer_id, label }
            }
            ShellRequest::InstallTail { prefix } => crate::shell::action::Action::ShellTail {
                window_id: self.window_id,
                prefix,
            },
            ShellRequest::UninstallTail { target } => {
                // Flip active flags inline on the tails list; no
                // app-tier Action is needed because subscription
                // teardown is signaled by the atomic the callback
                // observes.
                let entries = self.tails_handle.lock().unwrap();
                for t in entries.iter() {
                    if target == "all" || t.prefix == target {
                        t.active.store(false, Ordering::Relaxed);
                    }
                }
                return;
            }
        };
        self.pending.lock().unwrap().push(action);
    }

    fn list_tails(&self) -> Vec<TailInfo> {
        self.tails_handle
            .lock()
            .unwrap()
            .iter()
            .map(|t| TailInfo {
                prefix: t.prefix.clone(),
                active: t.active.load(Ordering::Relaxed),
            })
            .collect()
    }

    fn available_windows(&self) -> Vec<String> {
        super::model::window_types().iter().map(|s| s.to_string()).collect()
    }

    fn resolve_window_name(&self, input: &str) -> Option<String> {
        super::model::resolve_window_name(input).map(|s| s.to_string())
    }

    /// The same line the menu shows as the window's tooltip (`window_about.<slug>`, `B-389` item 4), in
    /// the person's language: what bare `open` shows beside each name.
    fn window_description(&self, name: &str) -> Option<String> {
        crate::base::i18n::window_description(name)
    }
}

fn resolve_static_window_name(name: &str) -> Option<&'static str> {
    super::model::window_types().iter().copied().find(|s| *s == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ `B-153`: `cat` of a held large entity on the Direct arm (its body on
    /// disk) describes it from the header; it said *not found*.
    #[test]
    fn cat_of_a_large_entity_on_disk_describes_it_not_missing() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let big = entity_entity::Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![7u8; 4097]))).unwrap();
        cold.make_cold(big.content_hash);
        let path = format!("/{pid}/app/test/big");
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        crate::domain::feed::feed_read::block_on(peers.put_and_wait(&pid, &path, big, 0)).expect("the fixture is kept");
        let binding = binding(&peers, &pid);
        match entity_shell::verbs::cat::cat_op(&binding, &path).expect("held") {
            entity_shell::VerbOutput::Entity(v) => {
                assert_eq!(v.entity_type, "app/app-save");
                assert_eq!(v.byte_len, 4100, "4097 bytes and their ECF byte-string header");
            }
            other => panic!("{other:?}"),
        }
    }
}
