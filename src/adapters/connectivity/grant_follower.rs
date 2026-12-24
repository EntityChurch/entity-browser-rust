//! ⭐⭐ **A grant is followed, never sampled — the page's half** (AUDIT-2026-12-17-a).
//!
//! What a peer may do on another is a policy entry in the OTHER peer's tree. It changes there — given,
//! widened, taken back — and until 12-17 this page learned of it only by being refused: the app road
//! renewed on a 403, the SDK road never did, so the operator's browser, given full access after it
//! connected, kept its connect-time token and every Builds read was refused with nothing saying why.
//!
//! So, per peer this page is connected to:
//!
//! 1. **subscribe** to that peer's grants doorbell (`entity_browser_host_settings::access::
//!    grants_changed_path`; a native peer's `default` lets every connected peer read and subscribe to
//!    it, and rewrites it after every grant it writes or takes back);
//! 2. **on a ring** — and once when the subscription takes, for anything given before it did —
//!    `connect:renew`, which presents the grant the peer gives NOW on every road, the SDK's included;
//! 3. **record what is held** in this page's own tree (`app_paths::held_grant_path`: `{remote,
//!    token}`). The record changes only when the token does, so an unchanged grant wakes nothing; a
//!    changed one wakes every surface that watches it (the managed-peer read, Builds, Repositories),
//!    which read again. **The tree is the signal; nothing here knows a window.**
//!
//! ⚠ **What it does not cover, said rather than hidden**: (a) the Worker arm has no remote subscribe
//! (`HostPeer::subscribe_remote` is `None`) and stays on the 403 ladder and the ledger's timers;
//! (b) a doorbell can go silent with nothing said (T21, the terminal's) — the 403 ladder is the net;
//! (c) a peer this page connected to while ALREADY holding a wide grant subscribed under that token,
//! so a take-back that revokes it ends the subscription too (the engine checks a subscriber's
//! capability at every delivery) — its next request is refused, renews and subscribes again. That one
//! is an ask (a subscribe presenting a capability of the caller's choosing), not ours to paper over.
//!
//! ⭐ **The 403 ladder is on the SDK road too since `B-421`**: `DispatchHandle::execute` renews once on a
//! remote refusal and asks again, on both arms. That is the net against a peer with no doorbell — every
//! browser today: only B's `default` gives one, so a subscribe here at a browser is refused and asked
//! again every [`RETRY_MS`]. A doorbell on browser peers is deferred to the permissions review (`B-421`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::adapters::entity::dispatch_ext::DispatchExt;
use crate::adapters::entity::peers::Peers;

/// A failed subscribe is asked again after this long, not every frame.
const RETRY_MS: f64 = 10_000.0;

/// The record's entity type: `{remote, token}`.
pub const HELD_GRANT_TYPE: &str = "app/entity-browser/held-grant";

/// One remote's doorbell: being asked, held, or failed at a time.
enum Doorbell {
    Asking,
    Held(#[allow(dead_code)] entity_sdk_port::port::Held), // held for its subscription, never read
    Failed(f64),
}

/// The app-lifetime follower. Driven from the frame loop ([`GrantFollower::tick`]).
pub struct GrantFollower {
    system_pid: String,
    /// Remotes whose doorbell rang: written by the ring, which is `Send + Sync`, drained by `tick`.
    rung: Arc<Mutex<BTreeSet<String>>>,
    doorbells: Rc<RefCell<BTreeMap<String, Doorbell>>>,
}

impl GrantFollower {
    pub fn new(peers: &Peers) -> Self {
        Self {
            system_pid: peers.system_peer_id().to_string(),
            rung: Arc::new(Mutex::new(BTreeSet::new())),
            doorbells: Rc::new(RefCell::new(BTreeMap::new())),
        }
    }

    /// **Every frame**: a doorbell for each remote connected now (none for one gone), and a renew for
    /// each that rang. Cheap when nothing changed.
    pub fn tick(&self, peers: &Peers, now_ms: f64) {
        let connected = crate::adapters::desktop::device_authorizations::connected_remotes(peers, &self.system_pid);
        self.doorbells.borrow_mut().retain(|remote, _| connected.contains(remote));
        for remote in &connected {
            let ask = match self.doorbells.borrow().get(remote) {
                None => true,
                Some(Doorbell::Failed(at)) => now_ms - at >= RETRY_MS,
                Some(_) => false,
            };
            if ask {
                self.subscribe(peers, remote, now_ms);
            }
        }
        let rung: Vec<String> = std::mem::take(&mut *self.rung.lock().unwrap_or_else(|p| p.into_inner())).into_iter().collect();
        for remote in rung {
            self.renew(peers, &remote);
        }
    }

    fn subscribe(&self, peers: &Peers, remote: &str, now_ms: f64) {
        let me = peers.folder_peer(&self.system_pid);
        let rung = self.rung.clone();
        let who = remote.to_string();
        let ring = Box::new(move |_path: Option<String>| {
            rung.lock().unwrap_or_else(|p| p.into_inner()).insert(who.clone());
        });
        let pattern = entity_browser_host_settings::access::grants_changed_path(remote);
        // `open_only`: following a grant never dials; a peer not connected is not followed.
        let Some(subscribing) = entity_sdk_port::port::HostPeer::subscribe_remote(&me, remote, pattern, ring, true) else {
            // The Worker arm: no remote subscribe (module note (a)). Not asked again.
            self.doorbells.borrow_mut().insert(remote.to_string(), Doorbell::Failed(f64::INFINITY));
            return;
        };
        self.doorbells.borrow_mut().insert(remote.to_string(), Doorbell::Asking);
        let (doorbells, rung, remote) = (self.doorbells.clone(), self.rung.clone(), remote.to_string());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let held = subscribing.await;
            let mut bells = doorbells.borrow_mut();
            // Gone while asking: drop what was held, unsubscribing.
            if !bells.contains_key(&remote) {
                return;
            }
            match held {
                Ok(h) => {
                    bells.insert(remote.clone(), Doorbell::Held(h));
                    // What was given before the subscription took is read now.
                    rung.lock().unwrap_or_else(|p| p.into_inner()).insert(remote);
                }
                Err(e) => {
                    tracing::debug!(remote = %remote, error = %e, "grants: no doorbell on this peer; the 403 ladder is the net");
                    bells.insert(remote, Doorbell::Failed(now_ms));
                }
            }
        });
    }

    /// `connect:renew`, then record the token: one record per remote, unchanged when the token is.
    fn renew(&self, peers: &Peers, remote: &str) {
        let renewing = peers.renew_peer(&self.system_pid, remote);
        let handle = peers.primary_dispatch_handle();
        let (system_pid, remote) = (self.system_pid.clone(), remote.to_string());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let token = match renewing.await {
                Ok(t) => t,
                Err(e) => {
                    tracing::debug!(remote = %remote, error = %e, "grants: the doorbell rang and the renew failed; the 403 ladder is the net");
                    return;
                }
            };
            crate::adapters::entity::ops::execute::forget_refusals(&system_pid, &remote);
            let Some(handle) = handle else { return };
            let path = crate::app_paths::held_grant_path(crate::app_paths::APP_ID, &system_pid, &remote);
            match held_grant_entity(&remote, &token) {
                Ok(e) => handle.put_detached(path, e),
                Err(e) => tracing::warn!(error = %e, "grants: the held-grant record did not encode"),
            }
        });
    }
}

/// `{remote, token}`: no time, so an unchanged token is an unchanged record and wakes nothing.
pub fn held_grant_entity(remote: &str, token: &str) -> Result<entity_entity::Entity, String> {
    use entity_ecf::{text, to_ecf, Value};
    let data = to_ecf(&Value::Map(vec![(text("remote"), text(remote)), (text("token"), text(token))]));
    entity_entity::Entity::new(HELD_GRANT_TYPE, data).map_err(|e| e.to_string())
}

/// The token this page last recorded holding on `remote`, read from its own (subscribed) tree.
pub fn held_token(peers: &Peers, system_pid: &str, remote: &str) -> Option<String> {
    let e = peers.get_entity(system_pid, &crate::app_paths::held_grant_path(crate::app_paths::APP_ID, system_pid, remote))?;
    let entity_ecf::Value::Map(fields) = ciborium::from_reader::<entity_ecf::Value, _>(e.data.as_slice()).ok()? else {
        return None;
    };
    fields.iter().find(|(k, _)| k.as_text() == Some("token")).and_then(|(_, v)| v.as_text().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unchanged token is an unchanged record: renewing on every ring wakes nothing unless the
    /// grant really changed.
    #[test]
    fn the_record_is_its_token_and_nothing_else() {
        let a = held_grant_entity("2KRemote", "00aa").unwrap();
        let again = held_grant_entity("2KRemote", "00aa").unwrap();
        let other = held_grant_entity("2KRemote", "00bb").unwrap();
        assert_eq!(a.content_hash, again.content_hash, "the same token must not rewrite the record");
        assert_ne!(a.content_hash, other.content_hash);
    }
}
