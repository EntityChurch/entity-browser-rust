//! ⭐⭐ **B runs its duties** — `DESIGN-2026-11-27-j` §6.1 (slice S4.2), as one roster since
//! `DESIGN-2026-12-08-j` (`peer-duties`).
//!
//! The duties the page runs from `domain::peer_duties`, the same roster (`peer-duties`), over B's own
//! `PeerContext` ([`DirectPeer`]):
//! - `KeptSync` — syncs every folder this peer keeps (`B-122`);
//! - `ShareSync` — re-authors the share policy. **Not optional here:**
//!   keeping a folder shares our copy back to its owner, and only a pass
//!   authors that share's grant, so a B without it would keep one way only.
//! - `KeptCurrent` over the standard kinds — the feeds this tree follows, held in B's tree
//!   (`B-324` 4f); the same duty, kinds and passes the page runs (`peer-duties`, `DESIGN-2026-12-08-j`).
//!
//! Both run on B's duty thread (`duty.rs`), because the bodies are written for
//! one thread (`Rc`, `thread_local!`), and are stopped with it: when
//! `BackendPeer::stop` returns, no sync is running against `ctx`.
//!
//! **What survives a restart is the tree, not this module** (A10-1): the keep
//! record, the folder, the ledger, all in B's SQLite. Each watch starts dirty,
//! so the first tick after a boot is a full pass over what the tree says.
//!
//! **A keep reaches B as one call**, `app/folder-sync:keep`, and B's own handler
//! writes the record (`folder_sync::ask_to_keep`, `keep_handler`); the loop's first sync of
//! it finishes the keep on B (`folder_sync::finish_keep`).
//!
//! ⚠ **Not here, stated so it is not read as done:** the doorbell on the
//! remote revision head (S5), and any surface that offers the ask.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use entity_browser_host_port::fetch::BinSource;
use entity_browser_host_port::port::DirectPeer;
use entity_browser_peer_duties::Duties;
use entity_sdk::PeerContext;

/// How often B looks. Each duty is one flag check unless something is due; the
/// page ticks every frame and every second, and B has no frame, so this is
/// short enough that the doorbell's 300 ms settle is not swamped by it.
pub(crate) const TICK: Duration = Duration::from_millis(250);

/// Milliseconds since the epoch, the clock the duties plan against (the page
/// passes `Date.now()`).
fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

/// ⭐ **B's roster**: the standard duties and kinds (`peer-duties`), and **no extra** — B names no
/// kind. The page's one extra (adopted apps' catalogs) is the page's, until its records are a package's.
pub fn duties_for(port: &DirectPeer) -> Duties {
    Duties::new(port, Vec::new())
}

/// Start the roster on `duty` over `ctx`. It runs until the duty thread stops.
pub(crate) fn start(duty: &crate::duty::DutyThread, ctx: Arc<PeerContext>) -> Result<(), crate::duty::Stopped> {
    duty.spawn(move || async move {
        let bytes: Option<Rc<dyn BinSource>> = match entity_browser_published_host::native::HttpBinSource::new() {
            Ok(s) => Some(Rc::new(s)),
            Err(e) => {
                log::warn!("backend duties: no HTTP client, so published trees are not read ({e})");
                None
            }
        };
        let port = DirectPeer::new(ctx).with_bytes(bytes);
        let mut duties = duties_for(&port);
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let pid = duties.peer_id().to_string();
        log::info!("backend duties: running for {} ({:?})", &pid[..12.min(pid.len())], duties.kinds());
        loop {
            every.tick().await;
            duties.tick(&port, now_ms());
        }
    })
}
