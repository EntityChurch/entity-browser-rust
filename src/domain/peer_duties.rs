//! ⭐⭐ **What this peer keeps doing whatever window is open, and whether or not anything is drawn**
//! (audit `AUDIT-2026-11-25-a` §1b item 9; entity-core-go's
//! `ROUTING-2026-11-24-g-entity-browser-rust-a-review-of-your-folder-sync-the-standing-leg-belongs-in-the-peer-and-the-model-is-a-star`
//! §2.1, §3).
//!
//! Four domain lifetimes, held as one:
//! - [`ShareSync`](crate::domain::share::ShareSync) — re-authors the share policy and finishes a
//!   withdrawal (`B-164`);
//! - [`TakeBack`](crate::domain::files::kept_files::TakeBack) — takes back an app file an earlier build
//!   offered;
//! - [`KeptSync`](crate::domain::files::folder_sync::KeptSync) — syncs every folder this peer keeps
//!   (`B-122`);
//! - [`MoveOut`](crate::domain::files::kept_files::MoveOut) — moves what is left in *Kept by apps* into
//!   My files › App output (`B-244`), legacy like `TakeBack`, and gone once the place is empty.
//!
//! ⛔ **They used to be three fields on `EntityApp`, ticked from `frame()`, and `frame()` runs on
//! `requestAnimationFrame` — which the browser PAUSES in a hidden tab and a minimized window.** So a
//! person who pressed *Stop sharing* and switched tab had a withdrawal that did not finish until they
//! came back, and a folder kept in a background tab did not sync at all. The duties were the render
//! loop's, which is not what they are. [`PeerDuties::tick`] is now called by a clock of its own
//! (`shell::app::start`'s duty interval, which a hidden tab throttles but does not stop) **and** by
//! the frame, so a visible tab keeps its one-frame latency.
//!
//! ⭐ **B runs two of the three with no page at all** (`DESIGN-2026-11-27-j` S4.2): `KeptSync` and
//! `ShareSync`'s scheduler are `files-host`'s, and `backend/src/folder_loop.rs` ticks the same ones
//! on B's duty thread over its own `PeerContext`. `TakeBack` is the legacy file model's (AP57) and
//! stays here. Go's answer to the trigger — a subscription on the other side's revision head whose
//! installed continuation dispatches `revision:pull` — is S5's, and the kernel composition under it
//! is not ours to build here (`AGENTS.md` § Where the lines are).
//!
//! Every tick is one atomic check per duty unless a watch went dirty or a sync is due, so calling
//! it from two clocks costs nothing. Each duty guards its own in-flight pass, so two clocks never
//! start two passes.

use crate::adapters::entity::peers::Peers;
use crate::domain::files::folder_sync::KeptSync;
use crate::domain::files::kept_files::{MoveOut, TakeBack};
use crate::domain::kept::KeptCurrent;
use crate::domain::share::ShareSync;

/// The duties of one peer — the one whose shares this app publishes and whose kept folders it
/// syncs. **Scope, stated:** the system peer. A second local peer keeping its own folders syncs
/// on keep and on *Sync now*, as before.
pub struct PeerDuties {
    share: ShareSync,
    take_back: TakeBack,
    move_out: MoveOut,
    kept: KeptSync,
    /// ⭐ `B-323` 3b: every kept subject this page keeps through the entry point
    /// (today the adopted apps' catalogs), at start-up, on a changed declaration
    /// and on the self-spaced timer, with no window open.
    current: KeptCurrent,
}

impl PeerDuties {
    /// Subscribe everything the three duties watch. Each watch starts dirty, so the first
    /// [`tick`](Self::tick) performs the boot pass (which is what finishes a withdrawal a crash
    /// interrupted).
    pub fn new(peers: &Peers, peer_id: &str) -> Self {
        Self {
            share: ShareSync::new(peers, peer_id),
            take_back: TakeBack::new(peers, peer_id),
            move_out: MoveOut::new(peers, peer_id),
            kept: KeptSync::new(&peers.folder_peer(peer_id)),
            current: KeptCurrent::new(crate::domain::kept::Declarations::new(
                &peers.folder_peer(peer_id),
                &crate::domain::kept::page_extra_prefixes(peer_id),
            )),
        }
    }

    /// Run whatever is due. Cheap when nothing is.
    pub fn tick(&mut self, peers: &Peers) {
        self.share.sync(peers);
        self.take_back.sync(peers);
        self.move_out.sync(peers);
        // The page's clock and spawner. Natively the app drives no loop here
        // (its tests call `plan` themselves).
        #[cfg(target_arch = "wasm32")]
        {
            let pid = self.kept.peer_id().to_string();
            let now = js_sys::Date::now();
            self.kept.tick(&peers.folder_peer(&pid), now);
            let keeper = crate::domain::kept::PageKeeper {
                peers,
                me: &pid,
                src: std::rc::Rc::new(crate::domain::content_site::http_poll::FetchBinSource),
            };
            if let Some(pass) = self.current.plan(|| crate::domain::kept::page_kept_set(peers, &pid), &keeper, now) {
                wasm_bindgen_futures::spawn_local(pass);
            }
        }
    }
}
