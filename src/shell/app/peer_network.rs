//! ⭐ **Every connected peer is asked what it serves — app-wide** (`REFERENCE-CONNECTIONS-UI` §3b, the Peer
//! Network's Capability lens; operator 12-20 (f)).
//!
//! Whatever window is open, the system peer asks each peer it is connected to for its handler roster
//! (`entity_sdk_peer_network::read`, the op the shell's `network` verb calls) when the link to it opens, and again
//! every [`ASK_AGAIN_MS`] while it stays open: a native peer can start serving a terminal later. The answer is
//! classed (`classify`) and kept in [`peer_rosters`], which the Peer Network window reads.
//!
//! ⛔ **It never dials** (`MODEL-DATA-EXCHANGE-AND-REACH`: a timer may observe): only a peer whose liveness says
//! *connected* is asked. ⛔ D27: it holds its own watch on the system peer's liveness prefix, so the read answers
//! on the Worker arm whatever window is open (`device_authorizations`' shape).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::adapters::connectivity::peer_liveness;
use crate::adapters::connectivity::peer_rosters::{self, Roster};
use crate::adapters::desktop::device_authorizations::connected_remotes;
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::act::act;

/// How often a peer that stays connected is asked again. Each ask is a walk of its handler registry (about forty
/// reads), so not often; a link opening asks at once.
pub const ASK_AGAIN_MS: f64 = 5.0 * 60.0 * 1000.0;

/// The app-lifetime reader. Driven from the frame loop ([`PeerNetwork::tick`]).
pub struct PeerNetwork {
    system: String,
    watch: WindowWatch,
    /// Connected at the last look: a peer not in it has just connected, and is asked now.
    connected: HashSet<String>,
    /// When each peer was last asked.
    asked_at: HashMap<String, f64>,
    /// Asks in flight: never two at once for one peer.
    asking: Rc<RefCell<HashSet<String>>>,
}

impl PeerNetwork {
    pub fn new(peers: &Peers) -> Self {
        let system = peers.system_peer_id().to_string();
        let mut watch = WindowWatch::new();
        peers.watch_prefix(&mut watch, &system, peer_liveness::peer_status_prefix(&system));
        Self { system, watch, connected: HashSet::new(), asked_at: HashMap::new(), asking: Default::default() }
    }

    /// Every frame: ask each peer that has just connected, or has not been asked for [`ASK_AGAIN_MS`].
    pub fn tick(&mut self, peers: &Peers, now_ms: f64) {
        let _ = self.watch.take_dirty();
        let now: HashSet<String> = connected_remotes(peers, &self.system).into_iter().collect();
        let due: Vec<String> = now
            .iter()
            .filter(|pid| {
                !self.connected.contains(*pid)
                    || self.asked_at.get(*pid).is_none_or(|at| now_ms - at >= ASK_AGAIN_MS)
            })
            .filter(|pid| !self.asking.borrow().contains(*pid))
            .cloned()
            .collect();
        self.connected = now;
        for pid in due {
            self.ask(peers, &pid, now_ms);
        }
    }

    fn ask(&mut self, peers: &Peers, peer: &str, now_ms: f64) {
        let Some(handle) = peers.dispatch_handle(&self.system) else {
            return;
        };
        self.asked_at.insert(peer.to_string(), now_ms);
        self.asking.borrow_mut().insert(peer.to_string());
        let (asking, who) = (self.asking.clone(), peer.to_string());
        let target = who.clone();
        act(
            async move { entity_sdk_peer_network::read(&handle, &target).await },
            move |r| {
                asking.borrow_mut().remove(&who);
                let roster = match r {
                    Ok(bindings) => Roster::Known(entity_sdk_peer_network::classify(&bindings)),
                    Err(e) => {
                        tracing::info!(peer = %who, error = %e, "peer network: the peer did not say what it serves");
                        Roster::NotKnown(e.to_string())
                    }
                };
                peer_rosters::global().set(&who, roster, crate::base::clock::now_ms());
            },
        );
    }
}
