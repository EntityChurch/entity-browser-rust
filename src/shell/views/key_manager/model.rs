//! Key Manager model — pass-through over the tree-backed peer
//! registry.
//!
//! No in-memory state. One row per hosted peer, read from the
//! `system/peers/` registry (`peer_registry::read_registry`) — the
//! same tree data the window subscribes to. `peer_id` is the
//! Ed25519-derived public identity; no private key material is read.

use crate::adapters::storage::peer_registry::read_registry;
use crate::adapters::entity::peers::Peers;

use super::output::{KeyEntry, KeyManagerOutput};

#[derive(Debug, Default)]
pub struct KeyManagerModel {}

impl KeyManagerModel {
    pub fn new() -> Self {
        Self {}
    }

    pub fn render_output(&self, peers: &Peers) -> KeyManagerOutput {
        let keys = read_registry(peers)
            .into_iter()
            .map(|r| KeyEntry {
                label: r
                    .label
                    .unwrap_or_else(|| crate::shell::views::short_pid(&r.peer_id)),
                peer_id: r.peer_id,
                role: r.role,
            })
            .collect();
        KeyManagerOutput { keys }
    }
}
