//! ⭐ **What each connected peer serves, as last read from it** — the Peer Network's Capability lens
//! (`REFERENCE-CONNECTIONS-UI` §3b; operator 12-20 (f): *"classify the different peers when you connect to them"*).
//!
//! The fact is the peer's own handler roster, read over the link by `entity_sdk_peer_network::read` and classed by
//! its `classify`, which the shell's `network` verb calls too. The reading runs app-wide
//! (`shell::app::peer_network`), on a link opening and again while it stays open; this holds the last answer per
//! peer, and a counter that moves whenever one lands, so a window repaints on it.
//!
//! **In memory, not a tree entity** — the reasoning of [`super::dial_markers`]: an observation of another peer,
//! read again on every link, that nobody wrote and nobody expects back after a reload. Storing it would make a
//! second copy of what the peer itself serves, stale the moment it changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub use entity_sdk_peer_network::{Capabilities, PeerClass};

/// One peer's last answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Roster {
    /// Read and classed.
    Known(Capabilities),
    /// The peer would not say, or the read failed: the reason, in the read's words. Never a guessed class.
    NotKnown(String),
}

#[derive(Default)]
pub struct PeerRosters {
    rows: Mutex<HashMap<String, (Roster, f64)>>,
    generation: AtomicU64,
}

impl PeerRosters {
    /// The last answer for `peer`, and when it landed (wall-clock ms). `None`: never read in this session.
    pub fn get(&self, peer: &str) -> Option<(Roster, f64)> {
        self.rows.lock().unwrap().get(peer).cloned()
    }

    /// Record what a read of `peer` came to. Moves [`Self::generation`] only when the answer changed.
    pub fn set(&self, peer: &str, roster: Roster, at_ms: f64) {
        let mut rows = self.rows.lock().unwrap();
        let changed = rows.get(peer).map(|(r, _)| r) != Some(&roster);
        rows.insert(peer.to_string(), (roster, at_ms));
        if changed {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Moves whenever an answer changes: what a window compares to know it must repaint.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

/// The app's one table. Global for [`super::reach_keeper::global`]'s reason: one app per process, and this is
/// per-session runtime observation, not data.
pub fn global() -> &'static PeerRosters {
    static ROSTERS: OnceLock<PeerRosters> = OnceLock::new();
    ROSTERS.get_or_init(PeerRosters::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(class: PeerClass) -> Capabilities {
        Capabilities {
            class,
            disk: class == PeerClass::Native,
            terminal: false,
            builds: false,
            meeting_point: false,
            keeps_folders: false,
            handlers: 3,
        }
    }

    /// A window repaints on the counter, so it moves when an answer changes and only then.
    #[test]
    fn the_generation_moves_only_when_an_answer_changes() {
        let t = PeerRosters::default();
        let g0 = t.generation();
        t.set("P", Roster::Known(caps(PeerClass::Native)), 1.0);
        let g1 = t.generation();
        assert!(g1 > g0, "a first answer is a change");
        t.set("P", Roster::Known(caps(PeerClass::Native)), 2.0);
        assert_eq!(t.generation(), g1, "the same answer again is not");
        assert_eq!(t.get("P").unwrap().1, 2.0, "but when it was read moves");
        t.set("P", Roster::NotKnown("refused".into()), 3.0);
        assert!(t.generation() > g1);
    }
}
