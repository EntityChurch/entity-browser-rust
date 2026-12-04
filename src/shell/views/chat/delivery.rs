//! ChatDelivery — the cross-peer delivery layer (the §1.4 "cache the others'
//! messages" step), proven end-to-end in `peers.rs`'s memory-transport tests.
//!
//! A conversation is a set of per-author, append-only, signed message logs
//! (`model.rs`). Our own log we author directly; the *other* participants' logs
//! we must pull in and cache under their prefix in our own store so the union
//! read (`ChatModel::load_messages`) sees them. That pull has two discovery
//! mechanisms feeding one fetch→cache pipeline:
//!
//! - **follow (reactive, Direct arm):** `PeerContext::follow` each remote
//!   participant in `FollowMode::Payload` — a cross-peer
//!   subscribe-with-payload whose notification carries the changed entity
//!   in-band, and the SDK mirrors it straight into our store. **No fetch
//!   round-trip** on this path (the old subscribe delivered hashes-only, so
//!   it needed a follow-up `tree:get`; `follow` bundles the payload). Needs
//!   a main-thread `PeerContext`, so Direct arm only. This replaces the
//!   hand-rolled subscribe→fetch→cache reactive pipeline with the SDK
//!   `follow` primitive (the poll pipeline below is unchanged).
//! - **poll (arm- and transport-agnostic):** every so often, `execute
//!   tree:get` the remote's messages prefix (a directory listing) and enqueue
//!   the message paths. `execute` routes over the connection pool on **either**
//!   arm and **any** transport, so this is what makes delivery work in Worker
//!   mode (`?worker=1`) — and, since the A-series, over the **Direct-arm** §6.5
//!   WebRTC channel too. Its `execute` to the remote also *triggers* lazy WebRTC
//!   establishment, and its repetition *retries* it until it lands.
//!
//! **Warm-up:** a one-shot `execute` per remote at first pump kicks off lazy
//! WebRTC establishment immediately at bind, so the channel starts warming
//! without waiting a poll cycle. This is the A-series improvement that stuck.
//!
//! **Why the poll is still fast (the A3 finding).** The plan was to make
//! `subscribe_at` the delivery mechanism on the Direct arm and demote the poll
//! to a slow reconcile — the Direct arm now has both subscribe and WebRTC, so
//! the poll looked like a pure worker-era crutch. The default-mode
//! `make e2e-webrtc-chat` refuted that: with the poll demoted to a ~5 s
//! reconcile, delivery went **asymmetric** — B→A landed (reactively) but A→B
//! did not within the window. Two things the fast poll was silently doing came
//! to light: (1) it *retries* establishment — each poll `execute` triggers a
//! fresh `establish_live`, so a single warm-up under-drives the §6.5
//! rendezvous; (2) it catches writes that the reactive path misses on one
//! direction. So the poll is **not** a mere hack — it is load-bearing for
//! establishment-retry and for symmetric delivery over WebRTC. Retiring it needs
//! subscribe-over-WebRTC to deliver both directions AND establishment to be
//! robust with few triggers; that is a separate investigation (see
//! `DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md` / the A-series handoff), not a
//! cadence tweak. Until then the fast poll stays, now *supplemented* by the
//! warm-up and the reactive subscribe rather than being the sole trigger.
//!
//! **The investigation was run 2026-09-09 and found two more prerequisites, one
//! of which nothing had priced** (`docs/plans/PLAN-2026-09-09-b-RETIRING-THE-CHAT-POLL-WHAT-IT-ACTUALLY-COSTS.md`).
//! (a) **§5 keepalive runs on only ONE side of a §6.5 link.**
//! `adopt_transport_connection` early-returns into `serve_traversed_connection`
//! for the §7.4.1 **Responder**, above the pool insert, and that path never
//! calls `spawn_keepalive` — so the Initiator pings every 30 s and the Responder
//! has nothing, and **which browser is which flips run to run** with peer-id
//! ordering. On the responder side this poll really is the only thing refreshing
//! the punched mapping. That is a `core/peer` gap, not an app-tier one, and it
//! must land first. (b) **On the Worker arm this poll is the whole delivery
//! mechanism** — `follow` needs a main-thread `PeerContext` — so retiring it
//! without a Worker-arm replacement un-ships chat on `?worker=1`. Every prior
//! account of this item is written about the Direct arm, where the poll is a
//! supplement. And note `reach_keeper` cannot absorb it: `due` skips any peer
//! the kernel calls `Connected`, so a healthy link gets nothing from the keeper.
//!
//! **The cost of that retry, measured (`EXTENSION-SIGNALING` §13 item 6).**
//! Against a peer that can never be reached, this poll re-triggers
//! `establish_live` at its own cadence — `POLL_EVERY`/60fps = **5 Hz**, measured
//! 5.0/s — **indefinitely**, because the establisher runs one negotiation and
//! keeps no memory of having failed (§7.2.1 `caller_owns_retry`), and nothing
//! here distinguishes "unreachable" from "not yet reachable". Each negotiation
//! is individually conformant (~1.1 offer deposits; §11.5's bound is per
//! establishment), so a node sees ~5 deposits/second/conversation from a peer
//! that is breaking no rule. `make e2e-webrtc-nat` prints the classification;
//! routed 2026-08-15. **Do not "fix" this by slowing the poll** — that is the
//! A3 regression above.
//!
//! **Fixed upstream, and NOT here — where it lands matters.** The stop condition
//! is a per-peer bound on §10.3 *seam consultations*, at the ladder call site in
//! `entity-core-rust` `core/peer` (`RemoteState::note_establish_attempt`; the
//! time-axis twin of obligation 5's single-flight dial gate), proposed in
//! `docs/PROPOSAL-ESTABLISH-CONSULTATION-BACKOFF.md` there. Measured on the same
//! rig: **974 → 28 negotiations** per side per 196s, ~970 → 76 deposits, while
//! `e2e-webrtc-meet` and `e2e-webrtc-chat` stay at **4 deposits/side, unchanged**
//! — the first several consultations are free, so a healthy establishment never
//! reaches the ramp. That is why this file is unchanged: the poll still runs at
//! 5 Hz and still retries establishment; the *seam* declines to re-run a
//! negotiation it just ran. **Do not add app-tier "how many times has §6.5
//! failed" state** — the bound exists one layer down, keyed and scoped correctly,
//! and a second copy up here would be the `connection_health` mirror again.
//!
//! ⛔ **Since 12-03 (i) the retry has a window (`reach_window`, B-272).** The poll still runs at
//! 5 Hz, but its dispatch reaches a negotiation only inside the two minutes a person opened
//! (start, send, *Reconnect*) or after a working link dropped. Outside one the establisher
//! declines locally, so a restored conversation asks the signaling node nothing.
//!
//! The **poll** feeds `notified_tx`; `pump` fetches each new path
//! (`tree:get`) and caches it under `/{author}/…` in our own store
//! (`dispatch_write` — the L1 path the union read reflects). A `seen` set makes
//! it fetch-once. The **follow** path materializes reactively inside the SDK
//! (its own mirror write), so it does not go through this queue; the two
//! overlap idempotently (content-addressed writes) on the Direct arm.
//!
//! **No transport-specific code lives here** — delivery rides the connection
//! pool, so WebSocket, WebRTC, and the in-process memory transport are identical.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use entity_capability::ResourceTarget;
use entity_entity::Entity;
use entity_handler::ExecuteOptions;
use entity_sdk::follow::{FollowHandle, FollowOptions};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::model::conversation_messages_prefix;
use crate::adapters::entity::peers::Peers;

/// Pumps between poll-list passes. `pump` runs once per frame (~60/s); polling
/// every frame would hammer, so throttle to a fresh listing a few times a
/// second. Fast on **both** arms: on the Worker arm it is the delivery
/// mechanism; on the Direct arm it still retries §6.5 establishment and covers
/// the direction the reactive path misses over WebRTC (the A3 finding — see the
/// module doc). The reactive follow path (Direct arm) rides alongside it.
const POLL_EVERY: u32 = 12;

/// Polls between two `connect:renew`s to the same refusing participant.
///
/// ⛔ **Why a refusal renews at all:** the conversation's grant is a share the
/// other side authors when THEY bind (`Share::conversation`), and the kernel
/// unions a peer's grants at the handshake. Two people who connected first and
/// opened the conversation second — the order a person does it in — hold a
/// handshake grant that predates the share, so every listing is refused until
/// the connection is renewed (`B-104`'s road; `file_offer::list_offers_renewing`
/// for offers). `pump` used to drop the refusal and poll the stale grant forever:
/// `make e2e-webrtc-meet` red with both channels open (B-132).
///
/// ⚠ **Bounded, not once:** unlike an offer list, the other person may bind
/// seconds or minutes after us, so a renew made before their share exists is
/// answered with the same refusal and a one-shot would strand the conversation.
/// 10 polls ≈ 2 s at 60 fps: a bounded re-handshake rate per conversation, and
/// none at all once the listing is served.
const RENEW_EVERY_POLLS: u64 = 10;

/// Drives delivery for one bound conversation on one local peer.
pub struct ChatDelivery {
    local_pid: String,
    conversation_id: String,
    /// The remote participants whose logs we pull in (everyone but us).
    remote: Vec<String>,
    /// Message paths discovered (by subscribe notification OR poll listing),
    /// awaiting a fetch.
    notified_tx: UnboundedSender<String>,
    notified_rx: UnboundedReceiver<String>,
    /// Fetch outcomes, awaiting a local cache write. `Some` = a 200 fetch to
    /// cache; `None` = the fetch failed (non-200 / transport error) and the path
    /// must be released so a later poll can retry it.
    fetched_tx: UnboundedSender<(String, Option<Entity>)>,
    fetched_rx: UnboundedReceiver<(String, Option<Entity>)>,
    /// Live follow handles — dropping the delivery tears down each follow
    /// (unsubscribe). Shared so the wasm [`start`](ChatDelivery::start) path can
    /// land a handle from the spawned follow-install task.
    follows: Rc<RefCell<Vec<FollowHandle>>>,
    /// Paths successfully cached — never re-fetched. Marked only on a *completed*
    /// cache write, so a failed fetch (e.g. the first one, which is what triggers
    /// lazy WebRTC establishment and often is not yet 200) does NOT poison the
    /// path; the poll re-lists it and it retries.
    seen: HashSet<String>,
    /// Paths with a fetch currently in flight — a dispatch guard so a repeated
    /// notification/poll does not spawn a second concurrent fetch. Cleared on
    /// completion (success or failure).
    in_flight: HashSet<String>,
    /// Frame counter for the poll throttle.
    poll_tick: u32,
    /// Poll cycles run so far — the clock [`RENEW_EVERY_POLLS`] is counted on.
    polls: u64,
    /// Participants whose listing was refused (403), reported by `list_remote`.
    refused_tx: UnboundedSender<String>,
    refused_rx: UnboundedReceiver<String>,
    /// The poll cycle each participant was last renewed at.
    last_renew: HashMap<String, u64>,
    /// Whether the one-shot establishment warm-up (a single listing per remote)
    /// has fired. Done once, at the first `pump`, to trigger lazy WebRTC
    /// establishment at bind rather than waiting for the first poll cycle.
    warmed: bool,
}

#[allow(dead_code)] // some methods are arm- or test-specific
impl ChatDelivery {
    /// The remote participants of this bound conversation — everyone but us.
    /// These are the peers whose connection must survive a drop for the
    /// conversation to keep delivering, so they are what the window hands to
    /// `maintain-peer` (`WindowView::maintained_remotes`).
    pub fn remotes(&self) -> &[String] {
        &self.remote
    }

    pub fn new(local_pid: String, conversation_id: String, participants: Vec<String>) -> Self {
        let (notified_tx, notified_rx) = unbounded_channel();
        let (fetched_tx, fetched_rx) = unbounded_channel();
        let (refused_tx, refused_rx) = unbounded_channel();
        let remote = participants
            .into_iter()
            .filter(|p| p != &local_pid)
            .collect();
        Self {
            local_pid,
            conversation_id,
            remote,
            notified_tx,
            notified_rx,
            fetched_tx,
            fetched_rx,
            follows: Rc::new(RefCell::new(Vec::new())),
            seen: HashSet::new(),
            in_flight: HashSet::new(),
            poll_tick: 0,
            polls: 0,
            refused_tx,
            refused_rx,
            last_renew: HashMap::new(),
            warmed: false,
        }
    }

    /// Follow every remote participant's messages prefix, awaiting each.
    /// For test / awaitable contexts; the live window uses [`start`](Self::start).
    /// Direct arm only: on the Worker arm `Peers::follow_remote` answers
    /// `None` and we skip (poll covers delivery there).
    pub async fn subscribe(&self, peers: &Peers) {
        for participant in &self.remote {
            let prefix = conversation_messages_prefix(participant, &self.conversation_id);
            let Some(follow) = peers.follow_remote(&self.local_pid, participant, prefix, FollowOptions::payload()) else {
                return;
            };
            match follow.await {
                Ok(handle) => self.follows.borrow_mut().push(handle),
                Err(e) => {
                    tracing::warn!(peer = %participant, error = %e, "chat delivery: follow failed")
                }
            }
        }
    }

    /// Start reactive delivery from the frame loop (wasm, Direct arm): spawn each
    /// participant's follow-install off the loop and land the handle in the
    /// shared `follows`. No-op on the Worker arm — [`pump`](Self::pump)'s poll
    /// covers it.
    #[cfg(target_arch = "wasm32")]
    pub fn start(&self, peers: &Peers) {
        for participant in &self.remote {
            let prefix = conversation_messages_prefix(participant, &self.conversation_id);
            let Some(fut) = peers.follow_remote(&self.local_pid, participant, prefix, FollowOptions::payload()) else {
                return;
            };
            let follows = self.follows.clone();
            let participant = participant.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match fut.await {
                    Ok(handle) => follows.borrow_mut().push(handle),
                    Err(e) => {
                        tracing::warn!(peer = %participant, error = %e, "chat delivery: follow failed")
                    }
                }
            });
        }
    }

    /// One delivery tick — call each frame. (a) throttled poll-list of each
    /// remote's messages prefix, (b) fetch each newly-discovered path, (c) cache
    /// completed fetches into our own store. Cheap when idle. Idempotent: a path
    /// is fetched at most once (`seen`), and the cache write is content-addressed.
    pub fn pump(&mut self, peers: &Peers) {
        // (0) one-shot establishment warm-up: a single listing per remote at the
        // first pump. Its `execute` reaches the remote → the §10.3 seam → lazy
        // WebRTC establishment starts at bind, not one poll cycle later. Also
        // seeds the first message paths. Fires once, on either arm.
        if !self.warmed {
            self.warmed = true;
            for participant in &self.remote {
                self.list_remote(peers, participant);
            }
        }

        // (a) throttled poll: list each remote's prefix over the connection
        // (works on both arms / any transport). Fast on both arms — besides
        // being the Worker-arm delivery path, it retries §6.5 establishment and
        // covers the direction the reactive follow misses over WebRTC (the A3
        // finding). Discovered paths join the notify queue the fetch pipeline
        // drains (the follow path mirrors reactively inside the SDK instead).
        self.poll_tick = self.poll_tick.wrapping_add(1);
        if self.poll_tick >= POLL_EVERY {
            self.poll_tick = 0;
            self.polls += 1;
            for participant in &self.remote {
                self.list_remote(peers, participant);
            }
        }

        // (a') a refused listing renews that connection — at most once every
        // RENEW_EVERY_POLLS per participant (see the constant for why both the
        // renew and the bound). The next poll reads under the renewed grant.
        while let Ok(participant) = self.refused_rx.try_recv() {
            let due = self
                .last_renew
                .get(&participant)
                .is_none_or(|at| self.polls.saturating_sub(*at) >= RENEW_EVERY_POLLS);
            if !due {
                continue;
            }
            self.last_renew.insert(participant.clone(), self.polls);
            let renew = peers.renew_peer(&self.local_pid, &participant);
            spawn(async move {
                if let Err(why) = renew.await {
                    tracing::debug!(peer = %participant, %why, "chat delivery: renew did not run");
                }
            });
        }

        // (b) drain discovered paths → spawn a cross-peer fetch for each new one.
        // A path already cached (`seen`) or already being fetched (`in_flight`)
        // is skipped; everything else spawns a fetch that reports back success OR
        // failure, so a transient failure releases the path for a poll retry.
        while let Ok(path) = self.notified_rx.try_recv() {
            if self.seen.contains(&path) || !self.in_flight.insert(path.clone()) {
                continue;
            }
            let Some(author) = author_of(&path) else {
                self.in_flight.remove(&path);
                continue;
            };
            let fetch = peers.execute(
                &self.local_pid,
                format!("entity://{author}/system/tree"),
                "get".to_string(),
                empty_params(),
                resource_opts(&path),
            );
            let sink = self.fetched_tx.clone();
            spawn(async move {
                match fetch.await {
                    Ok(hr) if hr.status == 200 => {
                        let _ = sink.send((path, Some(hr.result)));
                    }
                    // Non-200 or transport error: report failure so `pump`
                    // releases the in-flight guard and the poll can retry.
                    _ => {
                        let _ = sink.send((path, None));
                    }
                }
            });
        }

        // (c) drain fetch outcomes. Release the in-flight guard either way; a
        // success caches under /{author}/… in OUR store and is marked `seen`
        // (fetch-once); a failure leaves the path unseen so the poll re-lists it.
        while let Ok((path, result)) = self.fetched_rx.try_recv() {
            self.in_flight.remove(&path);
            if let Some(entity) = result {
                if self.seen.insert(path.clone()) {
                    peers.dispatch_write(&self.local_pid, path, entity);
                }
            }
        }
    }

    /// Fire one `system/tree:get` listing of a remote participant's messages
    /// prefix; the discovered child paths join the `notified_tx` queue that the
    /// subscribe notifications also feed. The shared unit of the warm-up and the
    /// poll/reconcile — and, because its `execute` reaches the remote, the call
    /// that warms the §6.5 WebRTC channel on the Direct arm.
    fn list_remote(&self, peers: &Peers, participant: &str) {
        let prefix = conversation_messages_prefix(participant, &self.conversation_id);
        let list = peers.execute(
            &self.local_pid,
            format!("entity://{participant}/system/tree"),
            "get".to_string(),
            empty_params(),
            resource_opts(&prefix),
        );
        let sink = self.notified_tx.clone();
        let refused = self.refused_tx.clone();
        let participant = participant.to_string();
        spawn(async move {
            if let Ok(hr) = list.await {
                match crate::adapters::entity::remote_read::classify(hr.status, &prefix) {
                    crate::adapters::entity::remote_read::ReadOutcome::Served => {
                        for name in listing_child_names(&hr.result) {
                            let _ = sink.send(format!("{prefix}{name}"));
                        }
                    }
                    crate::adapters::entity::remote_read::ReadOutcome::Refused(
                        crate::adapters::entity::remote_read::RemoteReadError::NotShared { .. },
                    ) => {
                        let _ = refused.send(participant);
                    }
                    _ => {}
                }
            }
        });
    }
}

/// The authoring peer-id of a message path `/{author}/app/chat/{conv}/messages/…`.
fn author_of(path: &str) -> Option<String> {
    path.strip_prefix('/')?.split('/').next().map(str::to_string)
}

/// Empty params entity for a `system/tree:get` (the path travels in the resource).
fn empty_params() -> Entity {
    Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).unwrap()
}

/// `ExecuteOptions` targeting a single path/prefix via the resource.
fn resource_opts(target: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(ResourceTarget {
            targets: vec![target.to_string()],
            exclude: vec![],
        }),
        ..Default::default()
    }
}

/// The child names (message-hash leaf segments) of a `system/tree` listing
/// entity (`{count, entries: {name: {..}}, offset, path}`). Empty on any
/// non-listing / malformed entity — never panics.
fn listing_child_names(entity: &Entity) -> Vec<String> {
    let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
        return Vec::new();
    };
    let Some(map) = value.as_map() else {
        return Vec::new();
    };
    for (k, v) in map {
        if k.as_text() == Some("entries") {
            if let Some(entries) = v.as_map() {
                return entries
                    .iter()
                    .filter_map(|(name, _)| name.as_text().map(str::to_string))
                    .collect();
            }
        }
    }
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn<F: std::future::Future<Output = ()> + Send + 'static>(f: F) {
    tokio::spawn(f);
}

#[cfg(target_arch = "wasm32")]
fn spawn<F: std::future::Future<Output = ()> + 'static>(f: F) {
    wasm_bindgen_futures::spawn_local(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn author_of_extracts_the_leading_peer_segment() {
        assert_eq!(
            author_of("/2KAlice/app/chat/conv1/messages/ecfv1-sha256:beef").as_deref(),
            Some("2KAlice")
        );
        assert_eq!(author_of("no-leading-slash").as_deref(), None);
    }

    #[test]
    fn listing_child_names_parses_a_tree_listing() {
        // The shape core/tree's handle_listing emits.
        use entity_ecf::{integer, text, to_ecf, Value};
        let data = to_ecf(&Value::Map(vec![
            (text("count"), integer(2)),
            (
                text("entries"),
                Value::Map(vec![
                    (text("ecfv1-sha256:aaaa"), Value::Map(vec![])),
                    (text("ecfv1-sha256:bbbb"), Value::Map(vec![])),
                ]),
            ),
            (text("offset"), integer(0)),
            (text("path"), text("/p/app/chat/c/messages/")),
        ]));
        let entity = Entity::new("system/tree/listing", data).unwrap();
        let mut names = listing_child_names(&entity);
        names.sort();
        assert_eq!(names, vec!["ecfv1-sha256:aaaa", "ecfv1-sha256:bbbb"]);

        assert!(listing_child_names(&Entity::new("x", vec![0xff]).unwrap()).is_empty());
    }
}
