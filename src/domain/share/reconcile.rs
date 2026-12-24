//! ⭐ The reconcile: the ledger of what it authored, the plan, the pass that re-authors policy and
//! finishes a withdrawal (`B-164`), its status for the surfaces, and [`ShareSync`].
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_browser_files_host::share::reconcile`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `WriterHandle`, a
//! window watch, or the app's words.

pub use entity_browser_files_host::share::reconcile::*;

use super::*;

/// The status of each of `keys`, read from the tree. `row` is the share row
/// the surface changed: read first, because on the Worker arm a mirror that
/// has not seeded lists no shares at all, and a status built on that empty
/// list would say *access ended* before anything happened (`B-177`).
pub fn change_status(peers: &crate::adapters::entity::peers::Peers, owner: &str, row: &str, keys: &[String]) -> Vec<KeyStatus> {
    use entity_sdk::body_copy::HeldRead;
    let loading = || keys.iter().map(|_| KeyStatus::Loading).collect();
    if matches!(peers.entity_read(owner, row), HeldRead::Loading | HeldRead::Unreadable) {
        return loading();
    }
    let (shares, established) = read_own_shares_settled_or_not(peers, owner);
    if !established {
        return loading();
    }
    let fact = |path: &str| match peers.entity_read(owner, path) {
        HeldRead::Ready(e) => Fact::Here(e),
        HeldRead::NotHeld => Fact::Absent,
        HeldRead::Loading | HeldRead::Unreadable => Fact::Loading,
    };
    fn decoded<T>(f: Fact<Entity>, decode: impl Fn(&Entity) -> Result<T, String>) -> Fact<T> {
        match f {
            Fact::Here(e) => decode(&e).map(Fact::Here).unwrap_or_else(|why| {
                tracing::warn!(error = %why, "share status: a record does not decode; not read as absent");
                Fact::Loading
            }),
            Fact::Absent => Fact::Absent,
            Fact::Loading => Fact::Loading,
        }
    }
    keys.iter()
        .map(|key| {
            let ledger = decoded(
                fact(&crate::app_paths::share_policy_ledger_path(crate::app_paths::APP_ID, owner, key)),
                decode_ledger,
            );
            let entry = decoded(fact(&policy_entry_path(owner, key)), decode_policy_entry_grants);
            key_status(key, &shares, owner, &ledger, &entry)
        })
        .collect()
}

/// [`entity_browser_files_host::share::reconcile::ShareSync`] through the
/// façade, **for the gates and the probe**: they await one pass. The duty that
/// runs it every tick is the roster's (`peer-duties`, the same on B; `B-341` 1c).
#[cfg(any(test, feature = "probes"))] // the gates and `probes::share_probe`; the duty is `peer-duties`' (`B-341` 1c)
pub struct ShareSync(entity_browser_files_host::share::reconcile::ShareSync);

#[cfg(any(test, feature = "probes"))]
impl ShareSync {
    /// Subscribe the shares prefix and the ledger; the first pass is the boot pass.
    pub fn new(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Self {
        Self(entity_browser_files_host::share::reconcile::ShareSync::new(&peers.folder_peer(peer_id)))
    }

    /// ⭐ **The awaited pass**, for a spawned flow or a gate — the package's
    /// [`sync_awaited`](entity_browser_files_host::share::reconcile::ShareSync::sync_awaited).
    ///
    /// ⚠ **Not for the frame loop** — `DispatchHandle`'s rule.
    pub async fn sync_awaited(&mut self, peers: &crate::adapters::entity::peers::Peers) -> PassOutcome {
        let pid = self.0.peer_id().to_string();
        self.0.sync_awaited(&peers.folder_peer(&pid)).await
    }
}
