//! `link_guard` — **a link is up on both sides or closed on both sides** (`B-277`).
//!
//! ## Why it exists (the operator's phone, 2026-12-04)
//!
//! The kernel drops its route to a peer — one request that waits past its 30 s
//! deadline, or three missed keepalives — by evicting the binding and writing
//! `system/peer/status`. **It closes nothing.** The WebRTC connection under the
//! route stays open, and on the side that accepted it the kernel's serving loop
//! keeps answering the far side, pings included. So the far side sees every
//! check succeed: it shows *Connected*, offers no *Reconnect*, and never
//! re-dials. If it is the pair's §6.5 offerer (the lower id), nobody can — the
//! side that dropped can only answer. Measured: a phone back from the
//! background said *connected* indefinitely while the desktop said *offline*,
//! and `make e2e-webrtc-pause` with `FREEZE=page ROLE=offers` reproduces it
//! (`AUDIT-2026-12-04-c-…`).
//!
//! ## The rule
//!
//! Every way this side stops using a link passes through one place — the
//! kernel's status for that peer leaving *connected* — because every surface
//! that shows *not connected* reads that status (`peer_liveness`). So this
//! module watches the status, per local vantage, and when a link is **given
//! up** it closes this side's transport ([`LinkCloser`]). The far side then
//! learns by its transport (the data channel's `close`, or ICE consent failing),
//! which ends its route too, and whichever side is the offerer re-dials.
//! Nothing here depends on which side that is.
//!
//! **Given up** is [`given_up`]: `disconnected`, or `suspect` because a
//! transport error already evicted the route. A `suspect` from missed
//! keepalives is NOT given up: the kernel waits a grace period in which the link
//! may recover, and escalates to `disconnected` if it does not.
//!
//! The same moment opens the listening window ([`reach_window::note_drop`]) for
//! the peer whose WebRTC link was closed — not only for one a window happened
//! to arm: a link the other side opened has no intent here, and its drop must
//! still be answered.
//!
//! Runs per frame AND on the app's 1 s duty clock: a hidden tab draws no frames,
//! and the side that stayed is often a tab in the background.
//!
//! **The other direction:** when the FAR side closes, this side's kernel gets the
//! EOF but writes no liveness for it, so an idle peer would read *connected*
//! until it next sends. The establisher reports the end ([`note_transport_over`])
//! and the next look sends one probe; its failure is the kernel's demotion.
//!
//! A close covers only links opened before the failure began (`failing_since`):
//! one opened since is the re-dial replacing it. And the listening window opens
//! only when a WebRTC link really was closed.
//! ⚠ Direct arm only: the Worker arm has no closer (`?worker=1`, known limit).

use std::collections::HashMap;

use crate::adapters::connectivity::peer_liveness::{self, LiveStatus, PeerLiveness};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;

/// The kernel's reason when a transport error evicted the route at once
/// (`entity_peer::peer_status::PEER_STATUS_REASON_TRANSPORT_ERROR`).
const REASON_TRANSPORT_ERROR: &str = entity_peer::peer_status::PEER_STATUS_REASON_TRANSPORT_ERROR;

/// Frames between two looks when nothing marked the watch dirty — a backstop
/// for a status write the subscription did not report (~1 s at 60 fps).
const BACKSTOP_EVERY: u32 = 60;

/// Something that can close this side's transport to a peer. The Direct arm's
/// WebRTC establisher is one (`MainThreadWebRtcEstablisher::close_peer`); the app
/// registers it where it builds it, and this module needs nothing wasm-only.
pub trait LinkCloser {
    /// Close every open transport to `remote` that opened at or before
    /// `before_ms` (all of them when `None`); how many. `None` when the thing
    /// behind it is gone (an establisher the app rebuilt) — that unregisters it.
    fn close_peer(&self, remote: &str, before_ms: Option<u64>) -> Option<usize>;
}

thread_local! {
    /// `(vantage, closer)`: the establisher belongs to one local peer, and only
    /// that peer's give-up may close its links. Thread-local: the establisher
    /// lives on the main thread, and a closer holds it weakly.
    static CLOSERS: std::cell::RefCell<Vec<(String, Box<dyn LinkCloser>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Register `closer` for `vantage`'s links, for the rest of the session.
pub fn register_closer(vantage: &str, closer: Box<dyn LinkCloser>) {
    CLOSERS.with(|c| c.borrow_mut().push((vantage.to_string(), closer)));
}

fn close_links(vantage: &str, remote: &str, before_ms: Option<u64>) -> usize {
    CLOSERS.with(|c| {
        let mut total = 0;
        c.borrow_mut().retain(|(v, closer)| {
            if v != vantage {
                return true;
            }
            match closer.close_peer(remote, before_ms) {
                Some(n) => {
                    total += n;
                    true
                }
                None => false,
            }
        });
        total
    })
}

/// Has this side stopped using the link? See the module doc.
pub fn given_up(row: &PeerLiveness) -> bool {
    match row.status {
        LiveStatus::Disconnected => true,
        LiveStatus::Suspect => row.reason.as_deref() == Some(REASON_TRANSPORT_ERROR),
        LiveStatus::Connected | LiveStatus::Unknown => false,
    }
}

/// What the guard remembers per `(vantage, remote)`: whether the link was in use
/// at the last look. Pure, so the transition rule is testable without a peer.
#[derive(Default)]
pub struct Transitions {
    in_use: HashMap<(String, String), bool>,
}

impl Transitions {
    /// Feed one look; `true` when the link was in use last time and is given up
    /// now — the one moment to close. A row first seen already given up is a
    /// link from before (a reload): nothing in this page holds it.
    pub fn observe(&mut self, vantage: &str, row: &PeerLiveness) -> bool {
        if row.status == LiveStatus::Unknown {
            return false; // no status is no news, not a drop
        }
        let now_in_use = !given_up(row);
        let key = (vantage.to_string(), row.remote_pid.clone());
        let was_in_use = self.in_use.insert(key, now_in_use).unwrap_or(false);
        was_in_use && !now_in_use
    }
}

/// The app-wide guard. One per app; [`LinkGuard::pump`] once per frame.
#[derive(Default)]
pub struct LinkGuard {
    watch: Option<WindowWatch>,
    watched_vantages: Vec<String>,
    transitions: Transitions,
    frames: u32,
}

impl LinkGuard {
    pub fn pump(&mut self, peers: &Peers) {
        self.frames = self.frames.wrapping_add(1);
        let vantages = peers.peer_ids();
        if self.watch.is_none() || vantages != self.watched_vantages {
            // (Re)subscribe when the local peer set changes — a watch made
            // before a peer existed does not see its vantage.
            let mut w = WindowWatch::new();
            peer_liveness::watch_all_vantages(peers, &mut w);
            self.watch = Some(w);
            self.watched_vantages = vantages.clone();
        }
        let dirty = self.watch.as_ref().is_some_and(|w| w.take_dirty());
        if !dirty && !self.frames.is_multiple_of(BACKSTOP_EVERY) {
            return;
        }
        for vantage in &vantages {
            for row in peer_liveness::read_peer_liveness(peers, vantage) {
                if !self.transitions.observe(vantage, &row) {
                    continue;
                }
                // Only links opened before the failure began: one opened since
                // is the re-dial replacing it.
                let closed = close_links(vantage, &row.remote_pid, row.failing_since);
                tracing::info!(
                    remote = %row.remote_pid,
                    status = ?row.status,
                    reason = row.reason.as_deref().unwrap_or("-"),
                    closed,
                    "link: this side gave up on a link — closed its transport so the other side knows"
                );
                // Listen for it only if a WebRTC link really was in use — not
                // for a peer with an address, or a link that was never ours.
                if closed > 0 {
                    crate::adapters::connectivity::reach_window::note_drop(peers, &row.remote_pid);
                }
            }
        }
    }
}

thread_local! {
    /// `(vantage, remote)` links the FAR side ended since the last look, from
    /// the establisher's callback ([`note_transport_over`]).
    static OVER: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The far side ended `vantage`'s open link to `remote`. The kernel got the EOF
/// but writes no liveness for it, so an idle peer would read *connected* until
/// its next dispatch. The next look sends that dispatch — the probe whose
/// failure makes the kernel demote — and the guard then sees the drop.
pub fn note_transport_over(vantage: &str, remote: &str) {
    OVER.with(|o| o.borrow_mut().push((vantage.to_string(), remote.to_string())));
}

thread_local! {
    static GUARD: std::cell::RefCell<LinkGuard> = std::cell::RefCell::new(LinkGuard::default());
}

/// Once per frame, before `reach_window::pump`, AND on the duty clock — a hidden
/// tab draws no frames, and the side that stayed is often a tab in the background.
pub fn pump(peers: &Peers) {
    let over: Vec<(String, String)> = OVER.with(|o| std::mem::take(&mut *o.borrow_mut()));
    for (vantage, remote) in over {
        tracing::info!(remote = %remote, "link: the other side ended the link — checking it now so this side sees the drop");
        if let Some(fut) = crate::adapters::connectivity::peer_probe::probe(peers, &vantage, &remote) {
            crate::adapters::connectivity::peer_probe::spawn(fut);
        }
    }
    GUARD.with(|g| g.borrow_mut().pump(peers));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: LiveStatus, reason: Option<&str>) -> PeerLiveness {
        PeerLiveness {
            remote_pid: "R".to_string(),
            status,
            reason: reason.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn a_transport_error_or_a_disconnect_is_given_up_and_a_keepalive_suspect_is_not() {
        assert!(given_up(&row(LiveStatus::Disconnected, Some("keepalive-miss"))));
        assert!(given_up(&row(LiveStatus::Suspect, Some(REASON_TRANSPORT_ERROR))));
        assert!(!given_up(&row(LiveStatus::Suspect, Some("keepalive-miss"))));
        assert!(!given_up(&row(LiveStatus::Suspect, Some("from-before-reload"))));
        assert!(!given_up(&row(LiveStatus::Connected, None)));
    }

    #[test]
    fn a_link_in_use_that_is_given_up_closes_once() {
        let mut t = Transitions::default();
        assert!(!t.observe("V", &row(LiveStatus::Connected, None)));
        assert!(t.observe("V", &row(LiveStatus::Suspect, Some(REASON_TRANSPORT_ERROR))));
        assert!(!t.observe("V", &row(LiveStatus::Disconnected, None)), "once, not per look");
    }

    #[test]
    fn a_keepalive_suspect_waits_for_the_kernel_to_decide() {
        let mut t = Transitions::default();
        t.observe("V", &row(LiveStatus::Connected, None));
        assert!(!t.observe("V", &row(LiveStatus::Suspect, Some("keepalive-miss"))));
        assert!(t.observe("V", &row(LiveStatus::Disconnected, Some("keepalive-miss"))));
    }

    #[test]
    fn a_link_first_seen_given_up_is_from_before_and_closes_nothing() {
        let mut t = Transitions::default();
        assert!(!t.observe("V", &row(LiveStatus::Disconnected, None)));
    }

    #[test]
    fn vantages_are_separate_links() {
        let mut t = Transitions::default();
        t.observe("V1", &row(LiveStatus::Connected, None));
        assert!(!t.observe("V2", &row(LiveStatus::Disconnected, None)), "V2 never had it");
    }

    struct Counting(std::rc::Rc<std::cell::RefCell<Vec<String>>>, bool);
    impl LinkCloser for Counting {
        fn close_peer(&self, remote: &str, _before_ms: Option<u64>) -> Option<usize> {
            if !self.1 {
                return None;
            }
            self.0.borrow_mut().push(remote.to_string());
            Some(1)
        }
    }

    #[test]
    fn only_the_vantages_own_live_closer_is_asked() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let other = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        register_closer("V", Box::new(Counting(seen.clone(), true)));
        register_closer("V", Box::new(Counting(Default::default(), false)));
        register_closer("W", Box::new(Counting(other.clone(), true)));
        assert_eq!(close_links("V", "P", None), 1);
        assert_eq!(*seen.borrow(), vec!["P".to_string()]);
        assert!(other.borrow().is_empty());
        assert_eq!(CLOSERS.with(|c| c.borrow().len()), 2, "the dead closer unregistered");
    }
}
