//! ⭐⭐ **B runs its duties** — `DESIGN-2026-11-27-j` §6.1 (slice S4.2), as one roster since
//! `DESIGN-2026-12-08-j` (`peer-duties`).
//!
//! The duties the page runs from `domain::peer_duties`, the same roster (`peer-duties`), over B's own
//! `PeerContext` ([`DirectPeer`]):
//! - `ShareSync` — re-authors the share policy. **Not optional here:**
//!   keeping a folder shares our copy back to its owner, and only a pass
//!   authors that share's grant, so a B without it would keep one way only.
//! - `KeptCurrent` over the standard kinds — the feeds this tree follows, held in B's tree
//!   (`B-324` 4f), the folders it keeps (`B-122`; a kind since `B-358`, when `KeptSync` retired) and the
//!   conversations; the same duty, kinds and passes the page runs (`peer-duties`, `DESIGN-2026-12-08-j`).
//!
//! Both run on B's duty thread (`entity_sdk_port::runtime`), because the bodies are written for
//! one thread (`Rc`, `thread_local!`), and are stopped with it: when
//! `BackendPeer::stop` returns, no sync is running against `ctx`.
//!
//! **What survives a restart is the tree, not this module** (A10-1): the keep
//! record, the folder, the ledger, all in B's SQLite. Each watch starts dirty,
//! so the first tick after a boot is a full pass over what the tree says.
//!
//! **A keep reaches B as one call**, `app/folder-sync:join` (`folder_sync::ask_to_join`), and
//! B's own handler writes the member record (`join_handler`); the folder kind's first pass over it
//! (`sync_member`'s join branch) finishes the keep on B, and holds the doorbell on each member's
//! revision head. ⚠ The join and its records retire (arch `-10-o`), and no surface offers the ask
//! today.

use std::rc::Rc;
use std::sync::Arc;

use entity_sdk_port::fetch::BinSource;
use entity_sdk_port::port::DirectPeer;
use entity_sdk_port::runtime::{DutyThread, Stopped};
use entity_sdk::PeerContext;

/// Start the roster on `duty` over `ctx`: the SDK's native loop (`entity_sdk_duties::native`, `-09-h`
/// step 2) over B's `DirectPeer`, with an HTTP client for published trees. It runs until the duty thread
/// stops.
pub(crate) fn start(duty: &DutyThread, ctx: Arc<PeerContext>) -> Result<(), Stopped> {
    entity_sdk_duties::native::start(duty, move || {
        let bytes: Option<Rc<dyn BinSource>> = match entity_sdk_published::native::HttpBinSource::new() {
            Ok(s) => Some(Rc::new(s)),
            Err(e) => {
                log::warn!("backend duties: no HTTP client, so published trees are not read ({e})");
                None
            }
        };
        DirectPeer::new(ctx).with_bytes(bytes)
    })
}
