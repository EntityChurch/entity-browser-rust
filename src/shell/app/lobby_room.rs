//! ⭐⭐ **The lobby room, by default — app-wide** (`B-415`; CHAT DRAFT 3 §6a, arch `-19-i`).
//!
//! The operator, 12-19 (d): *"by default you join some sort of lobby that's shared"* and *"I keep having to
//! leave the chat and go back if I've connected multiple computers."* CHAT §6a.4: **a host joins the lobby
//! room by default, grants its read to the peers it admitted, and follows the peers it is connected to.**
//!
//! So the system peer, whatever window is open:
//! 1. **joins** the lobby room (a self-add, bound in our roster binding);
//! 2. **grants its read** to every peer in the person's connections (a share of `/*/app/chat/{id}/`,
//!    written as policy by the shares reconcile);
//! 3. **follows** each of them (one follow record per holder), which the standard kinds' `FollowKind`
//!    keeps current on this page and on B, ringing on any author's entry a holder stores.
//!
//! All three are one op, `entity_sdk_chat::lobby::join_granting_and_following`, which `chat lobby` calls too.
//!
//! Re-applied when the connections change, and only then: the set applied is compared with the set read,
//! so a quiet frame writes nothing. ⛔ D27: it holds its own watch on the connections prefix, so the read
//! answers on the Worker arm whatever window is open (`device_authorizations`' shape).
//!
//! ⚠ **Who is admitted** is read as *the person's connections* (`read_connections`), native peers included:
//! a well-connected holder (B) is how browsers that each reach only B share one room, once B holds it too.

use crate::adapters::connectivity::connections::read_connections;
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::shell::windowing::act::act;
use entity_sdk_chat::lobby;

/// An apply that did not land is asked again after this long, not every frame.
const RETRY_MS: f64 = 10_000.0;

/// The app-lifetime default. Driven from the frame loop ([`LobbyRoomDefault::tick`]).
pub struct LobbyRoomDefault {
    system: String,
    watch: WindowWatch,
    /// The connections the default was last applied over; `None` until it first landed.
    applied: Option<Vec<String>>,
    /// An apply in flight: never two at once.
    applying: std::rc::Rc<std::cell::Cell<bool>>,
    /// What the apply in flight was over, taken as `applied` when it lands.
    landed: std::rc::Rc<std::cell::RefCell<Option<Vec<String>>>>,
    /// When an apply that did not land may be asked again.
    retry_at: std::rc::Rc<std::cell::Cell<f64>>,
}

impl LobbyRoomDefault {
    pub fn new(peers: &Peers) -> Self {
        let system = peers.system_peer_id().to_string();
        let mut watch = WindowWatch::new();
        peers.watch_prefix(
            &mut watch,
            &system,
            crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &system),
        );
        Self {
            system,
            watch,
            applied: None,
            applying: Default::default(),
            landed: Default::default(),
            retry_at: std::rc::Rc::new(std::cell::Cell::new(f64::NEG_INFINITY)),
        }
    }

    /// The person's connections, sorted: who the lobby room is granted to and followed from.
    fn admitted(peers: &Peers) -> Vec<String> {
        let mut out: Vec<String> = read_connections(peers).into_iter().map(|c| c.remote_pid).collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every frame: apply the default when the connections changed since it last landed (or never did).
    pub fn tick(&mut self, peers: &Peers, now_ms: f64) {
        if let Some(done) = self.landed.borrow_mut().take() {
            self.applied = Some(done);
        }
        let woke = self.watch.take_dirty();
        if self.applying.get() || now_ms < self.retry_at.get() || (!woke && self.applied.is_some()) {
            return;
        }
        let admitted = Self::admitted(peers);
        if self.applied.as_ref() == Some(&admitted) {
            return;
        }
        let Some(handle) = peers.dispatch_handle(&self.system) else {
            return;
        };
        // The self-add is signed by this peer (CHAT DRAFT 4 §6a.3 step 3): a reader at a holder takes no
        // entry its author did not sign. A peer this profile holds no key for cannot join.
        let Some(signer) = crate::domain::feed::feed_compose::authoring_keypair(&self.system) else {
            tracing::warn!("chat: the lobby room is not joined: this profile does not hold the system peer's key");
            self.retry_at.set(now_ms + RETRY_MS);
            return;
        };
        self.applying.set(true);
        let (applying, landed) = (self.applying.clone(), self.landed.clone());
        let retry_at = self.retry_at.clone();
        let over = admitted.clone();
        act(
            async move {
                lobby::join_granting_and_following(handle, &signer, &over, entity_sdk_chat::records::now_ms()).await
            },
            move |r| {
                applying.set(false);
                match r {
                    Ok(id) => {
                        tracing::info!(lobby_room = %id, admitted = admitted.len(), "chat: the lobby room is joined, granted and followed");
                        *landed.borrow_mut() = Some(admitted);
                    }
                    // Not landed: asked again after RETRY_MS.
                    Err(e) => {
                        retry_at.set(crate::base::clock::now_ms() + RETRY_MS);
                        tracing::warn!(error = %e, "chat: the lobby room's default did not land");
                    }
                }
            },
        );
    }
}
