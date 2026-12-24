//! ⭐⭐ **What this peer keeps doing whatever window is open, and whether or not anything is drawn**
//! (audit `AUDIT-2026-11-25-a` §1b item 9; entity-core-go's
//! `ROUTING-2026-11-24-g-entity-browser-rust-a-review-of-your-folder-sync-the-standing-leg-belongs-in-the-peer-and-the-model-is-a-star`
//! §2.1, §3).
//!
//! ⭐ **The roster is `peer-duties`', the same B runs** (`DESIGN-2026-12-08-j`): shares (`B-164`), kept
//! folders (`B-122`), and every kept subject through its kind, plus the page's one named extra kind.
//! Two more are the page's alone, the legacy file model's (AP57):
//! - [`TakeBack`](crate::domain::files::kept_files::TakeBack) — takes back an app file an earlier build
//!   offered;
//! - [`MoveOut`](crate::domain::files::kept_files::MoveOut) — moves what is left in *Kept by apps* into
//!   My files › App output (`B-244`), and gone once the place is empty.
//!
//! ⛔ **They used to be three fields on `EntityApp`, ticked from `frame()`, and `frame()` runs on
//! `requestAnimationFrame` — which the browser PAUSES in a hidden tab and a minimized window.** So a
//! person who pressed *Stop sharing* and switched tab had a withdrawal that did not finish until they
//! came back, and a folder kept in a background tab did not sync at all. The duties were the render
//! loop's, which is not what they are. [`PeerDuties::tick`] is now called by a clock of its own
//! (`shell::app::start`'s duty interval, which a hidden tab throttles but does not stop) **and** by
//! the frame, so a visible tab keeps its one-frame latency.
//!
//! ⭐ **B runs the same roster with no page at all** (`backend/src/folder_loop.rs`, on its duty
//! thread over its own `PeerContext`). Go's answer to the trigger — a subscription on the other side's revision head whose
//! installed continuation dispatches `revision:pull` — is S5's, and the kernel composition under it
//! is not ours to build here (`AGENTS.md` § Where the lines are).
//!
//! Every tick is one atomic check per duty unless a watch went dirty or a sync is due, so calling
//! it from two clocks costs nothing. Each duty guards its own in-flight pass, so two clocks never
//! start two passes.

use std::cell::RefCell;

use entity_sdk::exchange::Trigger;
use entity_sdk_exchange::declarations::KeptSubject;

use crate::adapters::entity::peers::Peers;
use crate::domain::files::kept_files::{MoveOut, TakeBack};

/// How many asks for other peers [`PeerDuties::tick_at`] leaves waiting.
const MAX_UNTAKEN: usize = 64;

thread_local! {
    /// What surfaces raised since the duties last looked ([`raise`]).
    static RAISED: RefCell<Vec<(String, KeptSubject, Trigger)>> = const { RefCell::new(Vec::new()) };
}

/// ⭐ **A surface on peer `me` asks for one kept subject's pass now** (DX §6.6's *a consumer's need*;
/// `B-294` S3): a conversation opened (`Trigger::Need`), a message sent (`Trigger::Person`). `me`'s duty
/// runs it at its next tick, after any pass already running, and drops it if the subject is not kept.
/// **A window asks here and holds no delivery of its own.** App-wide, as `reach_window::arm` is: the
/// window holds no handle to the duties. Keyed by `me`, so a duty takes only its own peer's asks; one
/// for a peer with no duty here (a second local peer: [`PeerDuties`]' stated scope) is never taken.
pub fn raise(me: &str, subject: KeptSubject, trigger: Trigger) {
    RAISED.with(|r| r.borrow_mut().push((me.to_string(), subject, trigger)));
}

/// The duties of one peer — the one whose shares this app publishes and whose kept folders it
/// syncs. **Scope, stated:** the system peer. A second local peer keeping its own folders syncs
/// on keep and on *Sync now*, as before.
pub struct PeerDuties {
    /// ⭐ The roster B runs too (`peer-duties`, `DESIGN-2026-12-08-j`): shares, kept folders, and every
    /// kept subject through its kind, plus the page's one named extra kind (adopted apps' catalogs).
    duties: entity_sdk_duties::Duties,
    /// The legacy file model's two (AP57), page only.
    take_back: TakeBack,
    move_out: MoveOut,
}

impl PeerDuties {
    /// Subscribe everything the duties watch. Each watch starts dirty, so the first
    /// [`tick`](Self::tick) performs the boot pass (which is what finishes a withdrawal a crash
    /// interrupted).
    pub fn new(peers: &Peers, peer_id: &str) -> Self {
        Self {
            duties: entity_sdk_duties::Duties::new(&peers.folder_peer(peer_id), crate::domain::kept::page_extra_kinds()).owning_default(), // B-441: only writer of `default`
            take_back: TakeBack::new(peers, peer_id),
            move_out: MoveOut::new(peers, peer_id),
        }
    }

    /// Run whatever is due. Cheap when nothing is.
    pub fn tick(&mut self, peers: &Peers) {
        self.take_back.sync(peers);
        self.move_out.sync(peers);
        // The page's clock; the spawner is `host-port`'s. Natively the app drives no loop here (its
        // tests call [`tick_at`](Self::tick_at) on a clock and a spawner of their own).
        #[cfg(target_arch = "wasm32")]
        {
            let pid = self.duties.peer_id().to_string();
            self.tick_at(&peers.folder_peer(&pid), js_sys::Date::now());
        }
    }

    /// The shared roster at `now` over this peer's `port`, with what surfaces on this peer [`raise`]d since
    /// the last look handed to it first.
    pub fn tick_at(&mut self, port: &dyn entity_sdk_port::port::HostPeer, now: f64) {
        let pid = self.duties.peer_id().to_string();
        let ours = RAISED.with(|r| {
            let mut r = r.borrow_mut();
            let (ours, mut others): (Vec<_>, Vec<_>) = std::mem::take(&mut *r).into_iter().partition(|(me, ..)| *me == pid);
            // Bounded: asks for a peer no duty here takes are dropped oldest first.
            others.drain(..others.len().saturating_sub(MAX_UNTAKEN));
            *r = others;
            ours
        });
        for (_, subject, trigger) in ours {
            self.duties.raise(subject, trigger);
        }
        self.duties.tick(port, now);
    }

    /// The kinds this peer keeps current: the standard ones, then the page's extra.
    #[cfg(test)]
    pub fn kinds(&self) -> Vec<&'static str> {
        self.duties.kinds()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐ **`B-341` 1c: the page runs B's roster, plus exactly its named extras.** The standard kinds
    /// come from `peer-duties` on both hosts (B runs `entity_sdk_duties::native::start`, which passes none); the page adds the adopted
    /// apps' catalogs and its connections' profiles (`B-441`, declared by app records B does not hold) and nothing else.
    #[test]
    fn the_page_and_b_run_the_same_standard_kinds() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let standard: Vec<&str> = entity_sdk_duties::standard_kinds().iter().map(|k| k.kind()).collect();
        let mut want = standard.clone();
        want.extend([crate::domain::kept::APP_CATALOG, crate::adapters::connectivity::self_names::KIND]);
        assert_eq!(PeerDuties::new(&peers, &me).kinds(), want);
    }
}
