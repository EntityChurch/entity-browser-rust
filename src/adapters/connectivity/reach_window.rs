//! `reach_window` — **trying to reach a peer is something a person starts, and
//! it ends.** The gate in front of this app's §6.5 WebRTC establisher.
//!
//! ## Why it exists (operator, 12-03 (i))
//!
//! Every dispatch to a peer with no address consults the establisher, and every
//! consultation is a negotiation through the signaling node: an offer into the
//! pair's mailbox, then a `collect` every 250 ms for up to 15 s. Three loops
//! dispatch at peers on their own — Chat's 5 Hz delivery poll, `reach_keeper`
//! (*"never gives up"*), File Transfer's auto-load — so a browser that had once
//! met a peer it can no longer reach asked the node **~4 times a second, for as
//! long as the tab was open**. Measured on the operator's desktop log: 2,241
//! signaling calls from two LAN browsers in 228 s, targeting a peer that could
//! never answer (`B-272`). The kernel's per-peer cooldown bounds *attempts*,
//! not their cost, so it could not stop this.
//!
//! The rule, as the operator stated it: *"it's supposed to be you taking action
//! to meet. If you don't meet in the timeline, then it stops."*
//!
//! ## The rule
//!
//! - A peer is **armed** for [`TRY_WINDOW`] by a person's action — Connect /
//!   Reconnect, Find, starting or sending in a chat, an offer or a pull — and
//!   **once, automatically, when a working link drops**. The kernel's drop is
//!   one-sided; `link_guard` closes this side's transport on it, which is what
//!   makes the other side see the same drop and come back to the mailbox.
//! - At startup nothing is armed, unless *Auto-connect to known peers on
//!   startup* is on: then the remembered peers get one window.
//! - Outside a window the establisher **declines without a round trip**
//!   (`NotAttempted`), so the dispatch fails locally and the node hears nothing.
//!   The kernel falls through to `Err` on a declined seam — there is no relay
//!   leg behind it (`try_establish_live`, `core/peer/src/remote.rs`).
//!
//! - **After a working link drops, this side keeps listening** for
//!   [`LISTEN_FOR_MS`] (30 min), **continuously**: the drop opens one window
//!   that long, and `reach_keeper` runs attempts back to back inside it. The
//!   other side may be a phone in a pocket; when it comes back, a fresh offer is
//!   already in the mailbox, and its first `collect` (250 ms) finds it. Cost:
//!   ~4 messages a second on the node connection this side already holds, per
//!   dropped peer, for the listening time only — the operator's *"hammer your
//!   own local infrastructure"* (12-04); what a *public* node should take is
//!   `B-273`'s question. This replaced one 20 s try every 90 s (`B-275`), which
//!   left this side away from the mailbox ~3/4 of the time and a returning
//!   phone waiting up to ~70 s for the next try (`B-277`). ⚠ **Only while this
//!   side's frame loop runs** — [`pump`] is
//!   called per rAF frame, and a hidden tab gets none. A side that is itself in
//!   the background listens for nobody; its own return is a [`resume`].
//! - **Coming back to the app is an action.** On a resume (`wake_probe`: the
//!   frame loop stalled past a keepalive interval — a phone in the background, a
//!   lid closed), every peer we were connected to or are listening for gets one
//!   window ([`resume`]). **Not every peer ever wanted:** a Find result that never
//!   answered is not someone we were with, and a phone resumes often.
//!
//! ⚠ **A meet needs BOTH sides in a window at once** — the mailbox is per pair,
//! and nobody is listening at it otherwise. That was true before, too; what
//! changed is that being reachable now costs an action instead of a standing
//! poll. The surfaces offer *Reconnect* wherever a peer reads not connected.
//!
//! ⚠ **Not a retry counter** (`memory/connectivity-webrtc-and-liveness`: *don't add
//! app-tier "how many times has §6.5 failed" state*). This records no failure;
//! it records *when the person last asked*, which the kernel cannot know.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// How long one try lasts. The same two minutes as a Find
/// ([`crate::adapters::connectivity::rendezvous::SEARCH_WINDOW`]) — one number a
/// person can learn for "how long does it keep trying".
pub const TRY_WINDOW_MS: f64 = 120_000.0;

/// Frames between two looks at the liveness of the peers we track for a drop
/// (~0.5 s at 60 fps). A drop is noticed by the kernel in seconds at best, so
/// looking every frame would buy nothing.
const OBSERVE_EVERY: u32 = 30;

/// How long the side that stayed keeps listening after a working link drops —
/// the length of the window a drop opens.
pub const LISTEN_FOR_MS: f64 = 30.0 * 60_000.0;

/// The windows and the links being watched for a drop. Pure: every method
/// takes `now`, so the rule is testable without a clock.
#[derive(Default)]
pub struct ReachWindow {
    /// remote peer id → the time (ms, host clock) its window closes.
    until: HashMap<String, f64>,
    /// Remotes last seen connected — the ones a drop would re-arm.
    live: HashSet<String>,
    /// Remotes whose working link dropped, and when — listened for until
    /// [`LISTEN_FOR_MS`] after the drop, or until they are back.
    dropped: HashMap<String, f64>,
}

impl ReachWindow {
    /// Open (or extend) `remote`'s window to `now + TRY_WINDOW_MS`.
    pub fn arm(&mut self, remote: &str, now: f64) {
        self.arm_for(remote, now, TRY_WINDOW_MS);
    }

    /// Open (or extend) `remote`'s window to `now + ms`. Never shortens one.
    fn arm_for(&mut self, remote: &str, now: f64, ms: f64) {
        if remote.is_empty() {
            return;
        }
        let end = now + ms;
        let slot = self.until.entry(remote.to_string()).or_insert(end);
        if *slot < end {
            *slot = end;
        }
    }

    /// Whether `remote` is inside a window at `now`.
    pub fn is_armed(&self, remote: &str, now: f64) -> bool {
        self.until.get(remote).is_some_and(|end| now < *end)
    }

    /// The peers worth a liveness look: those in a window, those last seen
    /// connected, and those we are listening for (so their return ends the
    /// listening). Everything else is neither trying nor able to drop.
    pub fn watched(&self, now: f64) -> Vec<String> {
        let mut out: Vec<String> = self.live.iter().cloned().collect();
        for (remote, end) in &self.until {
            if now < *end && !self.live.contains(remote) {
                out.push(remote.clone());
            }
        }
        for remote in self.dropped.keys() {
            if !out.contains(remote) {
                out.push(remote.clone());
            }
        }
        out
    }

    /// Coming back to the app: one window for every peer we were connected to
    /// (the frame that resumes runs before the pump that would see the drop) or
    /// are listening for. Returns the peers armed.
    pub fn resume(&mut self, now: f64) -> Vec<String> {
        let out: Vec<String> = self.live.iter().chain(self.dropped.keys()).cloned().collect();
        for remote in &out {
            self.arm(remote, now);
        }
        out
    }

    /// Record what the kernel says about `remote`. A peer that was connected
    /// and no longer is gets **one** window, [`LISTEN_FOR_MS`] long (the drop
    /// rule); returns `true` then.
    pub fn observe(&mut self, remote: &str, connected: bool, now: f64) -> bool {
        if connected {
            self.live.insert(remote.to_string());
            self.dropped.remove(remote);
            return false;
        }
        if self.live.remove(remote) {
            self.arm_for(remote, now, LISTEN_FOR_MS);
            self.dropped.insert(remote.to_string(), now);
            return true;
        }
        false
    }

    /// A link to `remote` that was in use was given up (`link_guard`, which sees
    /// every peer, not only the watched ones): the drop rule, applied directly.
    /// `true` the first time for this drop.
    pub fn note_drop(&mut self, remote: &str, now: f64) -> bool {
        self.live.remove(remote);
        let fresh = !self.dropped.contains_key(remote);
        self.arm_for(remote, now, LISTEN_FOR_MS);
        self.dropped.insert(remote.to_string(), now);
        fresh
    }

    /// Forget everything about `remote` — the person told us to.
    pub fn forget(&mut self, remote: &str) {
        self.until.remove(remote);
        self.live.remove(remote);
        self.dropped.remove(remote);
    }

    /// Drop windows that closed, so the map does not grow with every peer ever
    /// armed in a long session. Returns how many windows closed.
    fn prune(&mut self, now: f64) -> usize {
        let before = self.until.len();
        self.until.retain(|_, end| now < *end);
        self.dropped.retain(|_, since| now - *since < LISTEN_FOR_MS);
        before - self.until.len()
    }
}

/// Bumped whenever a window opens or closes — **this module's dirty signal**.
///
/// A window is opened by an action and closed by the clock, and neither writes
/// the tree, so no `WindowWatch` fires. A surface that shows *trying* (the
/// Connections row after *Reconnect*) read this map and kept painting the
/// pre-press row: the operator pressed Reconnect and nothing on the screen moved
/// (12-18). Folded into the DOM loop's force-rebuild beside
/// `reachability::generation`.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// See [`GENERATION`].
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

fn bump() {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

struct Global {
    window: ReachWindow,
    frames: u32,
    startup_done: bool,
}

fn global() -> &'static Mutex<Global> {
    static G: OnceLock<Mutex<Global>> = OnceLock::new();
    G.get_or_init(|| {
        Mutex::new(Global { window: ReachWindow::default(), frames: 0, startup_done: false })
    })
}

/// A person acted toward `remote`: open its window.
pub fn arm(remote: &str) {
    let now = crate::base::clock::now_ms();
    if let Ok(mut g) = global().lock() {
        if !g.window.is_armed(remote, now) {
            tracing::info!(remote = %remote, "reach: trying to reach this peer for two minutes");
            bump();
        }
        g.window.arm(remote, now);
    }
}

/// ⭐ ***Reconnect* on a connected row met over WebRTC** (operator 12-19:
/// *"there's no reconnect button when they're connected"*): evict the pooled
/// link `local → remote` first, so the kernel's status leaves `connected` and the
/// keeper reaches again inside the window armed here — a press for a NEW link,
/// not a no-op on the live one. Idempotent: nothing pooled evicts nothing.
/// The caller still records the intent (`reach_keeper::want`).
pub fn reach_fresh(peers: &crate::adapters::entity::peers::Peers, local: &str, remote: &str) {
    let evict = peers.disconnect_peer(local, remote);
    let who = remote.to_string();
    crate::adapters::entity::dispatch_ext::run_local(async move {
        if let Err(e) = evict.await {
            tracing::warn!(remote = %who, error = %e, "Reconnect: the old link was not evicted");
        }
    });
    arm(remote);
}

/// Whether the establisher may run a negotiation toward `remote` now.
pub fn is_armed(remote: &str) -> bool {
    let now = crate::base::clock::now_ms();
    global().lock().map(|g| g.window.is_armed(remote, now)).unwrap_or(false)
}

/// The person forgot `remote` — its window and its drop watch go with it.
pub fn forget(remote: &str) {
    if let Ok(mut g) = global().lock() {
        g.window.forget(remote);
    }
    bump();
}

/// Once per frame: every [`OBSERVE_EVERY`] frames, look at the liveness of the
/// watched peers, and open the listening window for a link that dropped.
pub fn pump(peers: &crate::adapters::entity::peers::Peers) {
    let now = crate::base::clock::now_ms();
    let watched = {
        let Ok(mut g) = global().lock() else { return };
        g.frames = g.frames.wrapping_add(1);
        if g.frames % OBSERVE_EVERY != 0 {
            return;
        }
        if g.window.prune(now) > 0 {
            bump();
        }
        g.window.watched(now)
    };
    if watched.is_empty() {
        return;
    }
    // Read outside the lock: a liveness read is a tree read.
    let seen: Vec<(String, bool)> = watched
        .into_iter()
        .map(|r| {
            let up = crate::adapters::connectivity::peer_liveness::liveness_of(peers, &r).is_connected();
            (r, up)
        })
        .collect();
    let mut dropped = Vec::new();
    if let Ok(mut g) = global().lock() {
        for (remote, up) in seen {
            if g.window.observe(&remote, up, now) {
                dropped.push(remote);
            }
        }
    }
    if !dropped.is_empty() {
        bump();
    }
    // The window alone dials nothing: the keeper's standing intent is what
    // dispatches into it, as for *Reconnect* (`Action::ReachPeer`). A link the
    // OTHER side opened has no intent on this one, so the drop registers it.
    for remote in &dropped {
        tracing::info!(remote = %remote, "reach: a working link dropped — listening for it for 30 minutes");
        crate::adapters::connectivity::reach_keeper::global().want(peers.primary_peer_id(), remote);
    }
}

/// `link_guard` saw this side give up on a working link to `remote`: listen for
/// it ([`LISTEN_FOR_MS`]) and keep the intent that dials into the window — for
/// any peer, including one whose link the other side opened.
pub fn note_drop(peers: &crate::adapters::entity::peers::Peers, remote: &str) {
    let now = crate::base::clock::now_ms();
    let fresh = match global().lock() {
        Ok(mut g) => g.window.note_drop(remote, now),
        Err(_) => return,
    };
    bump();
    if fresh {
        tracing::info!(remote = %remote, "reach: a working link dropped — listening for it for 30 minutes");
    }
    crate::adapters::connectivity::reach_keeper::global().want(peers.primary_peer_id(), remote);
}

/// The app came back (`wake_probe`): one window for every peer we were
/// connected to or are listening for, and the intent that dials it. Returns how
/// many were armed.
pub fn resume(peers: &crate::adapters::entity::peers::Peers) -> usize {
    let now = crate::base::clock::now_ms();
    let keeper = crate::adapters::connectivity::reach_keeper::global();
    let armed = match global().lock() {
        Ok(mut g) => g.window.resume(now),
        Err(_) => return 0,
    };
    if !armed.is_empty() {
        bump();
    }
    for remote in &armed {
        keeper.want(peers.primary_peer_id(), remote);
    }
    armed.len()
}

/// `true` exactly once per session — the first frame's chance to apply
/// *Auto-connect to known peers on startup* (the shell reads the setting; this
/// part may not).
pub fn take_startup() -> bool {
    let Ok(mut g) = global().lock() else { return false };
    !std::mem::replace(&mut g.startup_done, true)
}

/// The gate itself: this app's §6.5 establisher, declining outside a window.
pub struct GatedEstablisher {
    inner: std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish>,
}

impl GatedEstablisher {
    pub fn new(inner: std::sync::Arc<dyn entity_peer::live_establish::LiveEstablish>) -> Self {
        Self { inner }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl entity_peer::live_establish::LiveEstablish for GatedEstablisher {
    async fn establish_live(
        &self,
        ctx: entity_peer::live_establish::EstablishCtx,
        peer_id: &str,
    ) -> Result<entity_peer::live_establish::LivePath, entity_peer::live_establish::LiveEstablishError> {
        if !is_armed(peer_id) {
            return Err(entity_peer::live_establish::LiveEstablishError::NotAttempted {
                substrate: "webrtc",
                reason: "no one asked to reach this peer recently and no link to it dropped — press Reconnect".to_string(), // i18n-ignore — kernel log reason, not UI copy
            });
        }
        self.inner.establish_live(ctx, peer_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_nobody_asked_for_is_not_tried() {
        let w = ReachWindow::default();
        assert!(!w.is_armed("P", 0.0));
    }

    #[test]
    fn an_action_opens_two_minutes_and_then_it_stops() {
        let mut w = ReachWindow::default();
        w.arm("P", 1_000.0);
        assert!(w.is_armed("P", 1_000.0));
        assert!(w.is_armed("P", 1_000.0 + TRY_WINDOW_MS - 1.0));
        assert!(!w.is_armed("P", 1_000.0 + TRY_WINDOW_MS), "the window ends");
    }

    #[test]
    fn a_second_action_extends_and_never_shortens() {
        let mut w = ReachWindow::default();
        w.arm("P", 0.0);
        w.arm("P", 60_000.0);
        assert!(w.is_armed("P", TRY_WINDOW_MS + 1.0));
        w.arm("P", 10_000.0); // an older clock reading must not pull the end in
        assert!(w.is_armed("P", 60_000.0 + TRY_WINDOW_MS - 1.0));
    }

    #[test]
    fn a_dropped_link_gets_one_window_and_only_one() {
        let mut w = ReachWindow::default();
        assert!(!w.observe("P", false, 0.0), "never connected: no drop");
        assert!(!w.is_armed("P", 0.0));
        w.observe("P", true, 0.0);
        assert!(w.observe("P", false, 5_000.0), "connected → not: a drop");
        assert!(w.is_armed("P", 5_000.0));
        assert!(!w.observe("P", false, 6_000.0), "still down is not a second drop");
        assert!(w.is_armed("P", 5_000.0 + LISTEN_FOR_MS - 1.0), "the window is the listening time");
        assert!(!w.is_armed("P", 5_000.0 + LISTEN_FOR_MS), "and it still ends");
    }

    #[test]
    fn watched_is_the_armed_and_the_live_and_nothing_else() {
        let mut w = ReachWindow::default();
        w.arm("A", 0.0);
        w.observe("L", true, 0.0);
        let mut got = w.watched(0.0);
        got.sort();
        assert_eq!(got, vec!["A".to_string(), "L".to_string()]);
        assert_eq!(w.watched(TRY_WINDOW_MS), vec!["L".to_string()], "a closed window is not watched");
    }

    #[test]
    fn forget_drops_the_window_and_the_drop_watch() {
        let mut w = ReachWindow::default();
        w.arm("P", 0.0);
        w.observe("P", true, 0.0);
        w.forget("P");
        assert!(!w.is_armed("P", 0.0));
        assert!(!w.observe("P", false, 1.0), "a forgotten peer's drop re-arms nothing");
    }

    /// A dropped link: the side that stayed is at the mailbox for the WHOLE
    /// listening time — no gap a returning phone can fall into (`B-277`) — and
    /// then stops.
    ///
    /// Mutation check: restore periodic tries (a short window every N s) and
    /// the sweep finds the first gap.
    #[test]
    fn after_a_drop_this_side_listens_without_a_gap_then_stops() {
        let mut w = ReachWindow::default();
        w.observe("P", true, 0.0);
        w.observe("P", false, 0.0);
        let mut now = 0.0;
        while now < LISTEN_FOR_MS {
            assert!(w.is_armed("P", now), "a gap in the listening at {now} ms");
            now += 500.0;
        }
        assert!(!w.is_armed("P", LISTEN_FOR_MS), "listening stops");
        w.prune(LISTEN_FOR_MS);
        assert!(w.watched(LISTEN_FOR_MS).is_empty(), "and nothing is left");
    }

    #[test]
    fn a_peer_that_comes_back_is_no_longer_listened_for() {
        let mut w = ReachWindow::default();
        w.observe("P", true, 0.0);
        w.observe("P", false, 0.0);
        w.observe("P", true, 10_000.0);
        assert!(!w.dropped.contains_key("P"));
    }

    #[test]
    fn forget_stops_the_listening_too() {
        let mut w = ReachWindow::default();
        w.observe("P", true, 0.0);
        w.observe("P", false, 0.0);
        w.forget("P");
        assert!(!w.is_armed("P", 1_000.0));
        assert!(w.watched(1_000.0).is_empty());
    }

    /// Coming back arms the live and the listened-for, each once — and nobody
    /// else, however many peers were ever asked for.
    #[test]
    fn a_resume_arms_every_peer_we_were_with() {
        let mut w = ReachWindow::default();
        w.observe("L", true, 0.0);
        w.observe("D", true, 0.0);
        w.observe("D", false, 0.0);
        let now = LISTEN_FOR_MS - 1_000.0;
        w.prune(now);
        w.arm("K", 0.0); // asked for once, long ago, never connected
        let mut got = w.resume(now);
        got.sort();
        assert_eq!(got, vec!["D".to_string(), "L".to_string()]);
        assert!(!w.is_armed("K", now), "a peer we were never with is not re-tried");
        for p in ["D", "L"] {
            assert!(w.is_armed(p, now + TRY_WINDOW_MS - 1.0), "{p} gets two minutes");
        }
        assert!(!w.is_armed("X", now));
    }
}
