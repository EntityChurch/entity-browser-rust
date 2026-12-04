//! ⭐⭐⭐ **Keep a folder another peer shared with us, on this peer** —
//! `APP-CONVENTION-FILES` F-11's *kept current*, as its two legs (`B-122`).
//!
//! ## What *kept* means here, and the one rule this module enforces
//!
//! A kept folder is **one of this peer's own folders** (`files/{id}/`, listed in
//! My files like any other) plus one app-tier record naming whose folder it
//! follows ([`Kept`]). A sync is two kernel operations and nothing of ours in
//! between:
//!
//! 1. **`system/revision:pull`** ([`crate::domain::files::person_files::pull_folder`]) — brings
//!    the folder's RECORDS: names, paths, content hashes, deletions.
//! 2. **the byte pass** ([`crate::domain::files::file_offer::hold_from`]) — makes every
//!    record's bytes held in this peer's own store, fetching only the chunks it
//!    does not already hold.
//!
//! ⛔⛔ **A folder is *kept* only when leg 2 has finished for every file** —
//! [`SyncReport::kept`]. A `pull` that fast-forwards and a listing that shows
//! every name is exactly what *your folder is on this peer* would be rendered
//! from, and it is false about every file the person then opens with the other
//! peer away (`B-122`, measured). The gate for that sentence is bytes in our
//! store, never a merge status.
//!
//! ## Which id the folder gets — `B-114`, without the identity extension
//!
//! **Always a new one, today.** F-1 lets a folder keep its id only when it
//! arrives from *the person's own* peer, and the operator's ruling is that
//! *mine* is **declared**, never inferred from a connection — and no
//! declaration exists in this product yet. So every kept folder is a new
//! folder of ours that follows theirs, which is also the safe error: a new id
//! can never graft a history onto a folder the person already has
//! (`EXTENSION-REVISION` §8.7.3). The day *this peer is mine* exists, that is
//! where an adopted id is decided, and [`keep`] is the one place to change.
//!
//! ## Conflicts — the kernel records them, the person settles them
//!
//! When both peers changed a file while apart, the merge keeps **ours** at the
//! path and writes a `system/revision/conflict` naming both records
//! (`merge.rs::store_conflict`). [`conflicts`] reads those entries where the
//! engine wrote them — through the engine's own `prefix_hash`, never a copy of
//! it — and [`resolve`] is `system/revision:resolve`. Nothing here picks a side.

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::person_files::{self, FileRecord, PullOutcome, SharedFolder};

/// `app/entity-browser/kept-folder` — this folder follows another peer's.
pub const KEPT_TYPE: &str = "app/entity-browser/kept-folder";

/// The label record's segment. A conflict on it is not the person's to settle:
/// the label is the owner's, so it is taken from them ([`sync`]).
const LABEL: &str = person_files::FOLDER_RECORD;

/// One kept folder: **whose** folder ours follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The peer that shared it.
    pub from: String,
    /// The folder's id **at that peer**. Ours is the record's path segment.
    pub folder: String,
}

impl Kept {
    pub fn to_entity(&self) -> Result<Entity, String> {
        // ECF order: `from` < `folder` by length, then bytes.
        let data = to_ecf(&Value::Map(vec![
            (text("from"), text(self.from.clone())),
            (text("folder"), text(self.folder.clone())),
        ]));
        Entity::new(KEPT_TYPE, data).map_err(|e| e.to_string())
    }

    /// The type is checked first, and both fields must be there (F-8's rule
    /// applied to our own record): a half record must not sync from nowhere.
    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        if entity.entity_type != KEPT_TYPE {
            return Err(format!("not a {KEPT_TYPE}: {}", entity.entity_type));
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))?;
        let get = |key: &str| {
            value
                .as_map()
                .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)))
                .and_then(|(_, v)| v.as_text().map(str::to_string))
        };
        let from = get("from").ok_or("kept-folder record has no `from`")?;
        let folder = get("folder").ok_or("kept-folder record has no `folder`")?;
        if from.is_empty() || !person_files::valid_folder_id(&folder) {
            return Err("kept-folder record names no peer or no folder".into());
        }
        Ok(Kept { from, folder })
    }
}

/// The prefix a surface subscribes so [`list_kept`] answers on the Worker arm (`D27`).
pub fn kept_prefix(peer_id: &str) -> String {
    crate::app_paths::kept_folders_prefix(crate::app_paths::APP_ID, peer_id)
}

/// Every folder this peer keeps, as `(our folder id, whose it follows)`.
/// A record that does not decode is skipped: it cannot be synced, and it must
/// not hide the others.
pub fn list_kept(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<(String, Kept)> {
    let prefix = kept_prefix(me);
    let mut out: Vec<(String, Kept)> = peers
        .tree_listing(me, &prefix)
        .into_iter()
        .filter_map(|entry| {
            let id = entry.path.strip_prefix(&prefix)?;
            if !person_files::valid_folder_id(id) {
                return None;
            }
            let kept = Kept::from_entity(&peers.get_entity(me, &entry.path)?).ok()?;
            Some((id.to_string(), kept))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Is `owner`'s folder `folder` already kept here? Our folder id, if so.
pub fn kept_as(kept: &[(String, Kept)], owner: &str, folder: &str) -> Option<String> {
    kept.iter().find(|(_, k)| k.from == owner && k.folder == folder).map(|(id, _)| id.clone())
}

/// Why [`keep`] did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeepRefused {
    /// The owner shares a live view only — no versions grant (F-12), so a
    /// `pull` would be refused at their end. *They* have to allow it.
    LiveViewOnly,
    /// This peer could not version a new folder, so there is nothing to pull into.
    NoVersioning(String),
    Failed(String),
}

/// ⭐ **The person's act: keep this folder on this peer.** Makes a new folder of
/// ours, versioned, labelled as the owner labelled it, and records that it
/// follows theirs. The first [`sync`] is the caller's next step.
///
/// ⚠ **The label is written before the first pull, and it must be.** A `pull`
/// into a prefix with no version is refused `400 no_head`, so ours needs one
/// commit — and the share's title *is* the owner's label at share time, so the
/// two `.folder` records are the same entity and merge as one. If the owner
/// renamed it since, [`sync`] takes their label (see [`LABEL`]).
pub async fn keep(dispatch: &DispatchHandle, shared: &SharedFolder) -> Result<String, KeepRefused> {
    if !shared.versions {
        return Err(KeepRefused::LiveViewOnly);
    }
    let id = person_files::mint_folder_id();
    let me = dispatch.local_peer_id();
    match person_files::enable_versioning(dispatch, &id).await {
        person_files::VersioningState::On => {}
        other => return Err(KeepRefused::NoVersioning(format!("{other:?}"))),
    }
    let label = if shared.label.trim().is_empty() { shared.folder_id.clone() } else { shared.label.clone() };
    person_files::relabel(dispatch, &id, &label).await.map_err(KeepRefused::Failed)?;
    let kept = Kept { from: shared.owner.clone(), folder: shared.folder_id.clone() };
    dispatch
        .put(
            crate::app_paths::kept_folder_path(crate::app_paths::APP_ID, &me, &id),
            kept.to_entity().map_err(KeepRefused::Failed)?,
        )
        .await
        .map_err(KeepRefused::Failed)?;
    // ⭐ The second direction: our copy, shared back to its owner with versions,
    // saying whose folder it is a copy of. The owner follows it only on its own
    // consent (`follow_back_for`). A failure here leaves a ONE-way keep, which
    // is still a correct keep — so it is logged, not a refusal.
    let back = share_back(&me, &id, &label, &shared.owner, &shared.folder_id, crate::domain::share::now_epoch_ms());
    match crate::domain::share::share_entity(&back) {
        Ok(entity) => {
            let path = crate::app_paths::share_path(crate::app_paths::APP_ID, &me, &back.id());
            if let Err(e) = dispatch.put(path, entity).await {
                tracing::warn!(folder = %id, %e, "folder-sync: kept, but our copy was not shared back — one-way only");
            }
        }
        Err(e) => tracing::warn!(folder = %id, %e, "folder-sync: the share-back did not encode — one-way only"),
    }
    Ok(id)
}

/// Our kept copy `ours`, shared to `owner` with versions, as the copy of
/// `their_folder`.
pub fn share_back(me: &str, ours: &str, label: &str, owner: &str, their_folder: &str, now: u64) -> crate::domain::share::Share {
    crate::domain::share::Share::folder(me, ours, label, vec![crate::domain::share::AudienceMember::direct(owner, now)], now)
        .with_versions(true)
        .with_copy_of(owner, their_folder)
}

/// ⭐⭐ **Which copies of OUR folders we follow back** — the owner's half of
/// two-way sync, decided only from the owner's own records.
///
/// `offered` is what a peer shares with us; a row counts when it carries
/// versions and claims to be a copy of a folder of **ours** that **we** share
/// with **that same peer** with versions on (`own`). The claim alone is never
/// enough: a peer we never let keep the folder cannot write into it by saying
/// it is a copy, and a peer we let keep folder X cannot reach folder Y.
pub fn follow_back_for(
    me: &str,
    own: &[crate::domain::share::Share],
    offered: &[SharedFolder],
) -> Vec<(String, Kept)> {
    let versioned_to = |folder: &str, peer: &str| {
        let prefix = person_files::folder_prefix(me, folder);
        own.iter().any(|s| {
            s.versions
                && matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if *p == prefix)
                && s.grantees().contains(&peer)
        })
    };
    offered
        .iter()
        .filter(|f| f.versions && f.owner != me)
        .filter_map(|f| {
            let of = f.copy_of.as_ref()?;
            (of.peer == me && person_files::valid_folder_id(&of.folder) && versioned_to(&of.folder, &f.owner))
                .then(|| (of.folder.clone(), Kept { from: f.owner.clone(), folder: f.folder_id.clone() }))
        })
        .collect()
}

/// `app/entity-browser/kept-folder-stopped` — the person stopped syncing this
/// folder. A record and not a removal, so the follow-back discovery does not
/// quietly start again what the person stopped.
pub const STOPPED_TYPE: &str = "app/entity-browser/kept-folder-stopped";

/// Stop keeping a folder in sync: the record becomes a tombstone, **the folder
/// and its files stay**. What was synced is the person's now; deleting it is a
/// separate act.
pub fn stop_keeping(writer: &crate::adapters::entity::writer_handle::WriterHandle, me: &str, folder_id: &str) {
    if let Ok(stopped) = Entity::new(STOPPED_TYPE, to_ecf(&Value::Map(vec![]))) {
        writer.put(crate::app_paths::kept_folder_path(crate::app_paths::APP_ID, me, folder_id), stopped);
    }
}

/// Our folders with any record — kept or stopped — so discovery adds nothing
/// over a keep or a stop. Sync, under [`KeptSync`]'s subscription (`D27`).
pub fn occupied(peers: &crate::adapters::entity::peers::Peers, me: &str) -> std::collections::BTreeSet<String> {
    let prefix = kept_prefix(me);
    peers
        .tree_listing(me, &prefix)
        .into_iter()
        .filter_map(|e| e.path.strip_prefix(&prefix).map(str::to_string))
        .collect()
}

/// The peers worth asking for follow-backs: everyone we share a folder with,
/// with versions on. Sorted, once each.
pub fn follow_back_audience(own: &[crate::domain::share::Share]) -> Vec<String> {
    let mut audience: Vec<String> = own
        .iter()
        .filter(|s| s.versions && matches!(s.target, crate::domain::share::ShareTarget::Prefix(_)))
        .flat_map(|s| s.grantees().into_iter().map(str::to_string).collect::<Vec<_>>())
        .collect();
    audience.sort();
    audience.dedup();
    audience
}

/// ⭐ **Find and record the copies of our folders we follow back.** For each
/// `(peer, renew)` — [`follow_back_audience`], with a `connect:renew` to that
/// peer — read what they share with us, take [`follow_back_for`]'s answer, and
/// record each as a [`Kept`] of ours unless a record (kept or stopped) is
/// already there. Returns what was added.
///
/// ⚠ **The renew is load-bearing, not a retry nicety.** The peer published its
/// share-back AFTER we connected, so our connection's grant from them does not
/// cover it until renewed (`B-104`'s shape) — the read is refused `not-shared`
/// and, without the renew, every discovery would find nothing (measured: the
/// two-browser leg, 2026-11-11). `renew` is awaited only on that refusal.
///
/// `own` and `occupied` are read by the caller (sync reads, so a spawned job
/// does not hold the `Peers`).
pub async fn discover_follow_backs<R>(
    dispatch: &DispatchHandle,
    own: &[crate::domain::share::Share],
    occupied: &std::collections::BTreeSet<String>,
    peers_to_ask: Vec<(String, R)>,
) -> Vec<(String, Kept)>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    let me = dispatch.local_peer_id();
    let mut added = Vec::new();
    for (peer, renew) in peers_to_ask {
        let offered = match person_files::folders_shared_with_renewing(dispatch, &peer, &me, renew).await {
            Ok(offered) => offered,
            Err(e) => {
                tracing::info!(%peer, err = ?e, "folder-sync: follow-back: could not read what they share with us");
                continue;
            }
        };
        let found = follow_back_for(&me, own, &offered);
        tracing::info!(%peer, offered = offered.len(), copies_of_ours = found.len(), "folder-sync: follow-back: asked");
        for (ours, kept) in found {
            if occupied.contains(&ours) || added.iter().any(|(id, _): &(String, Kept)| *id == ours) {
                continue;
            }
            let Ok(entity) = kept.to_entity() else { continue };
            match dispatch.put(crate::app_paths::kept_folder_path(crate::app_paths::APP_ID, &me, &ours), entity).await {
                Ok(()) => {
                    tracing::info!(folder = %ours, from = %kept.from, "folder-sync: following their copy of our folder back");
                    added.push((ours, kept));
                }
                Err(e) => tracing::warn!(folder = %ours, %e, "folder-sync: follow-back not recorded"),
            }
        }
    }
    added
}

/// What one sync did, in the person's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Leg 1, verbatim.
    pub pull: PullOutcome,
    /// Files in our folder after the pull.
    pub files: usize,
    /// …whose bytes are in our store now.
    pub held: usize,
    /// Chunks leg 2 fetched from the owner, of `chunks` in all.
    pub fetched_chunks: usize,
    pub chunks: usize,
    /// Files whose bytes are not here, and why. Non-empty ⇒ **not kept**.
    pub missing: Vec<(String, String)>,
    /// Paths changed on both peers, waiting for the person ([`conflicts`]).
    pub conflicts: Vec<String>,
    /// Our own folder could not be listed after the pull.
    pub unlisted: Option<String>,
}

impl SyncReport {
    /// Every file our folder lists has its bytes here. ⚠ **Vacuous for a folder
    /// nothing has reached yet** — zero files, zero missing — which is why this
    /// alone never says *kept* ([`Status::kept`] needs the folder to have landed).
    pub fn all_held(&self) -> bool {
        self.unlisted.is_none() && self.missing.is_empty() && self.held == self.files
    }

    /// ⛔ Kept **and checked now**: the pull reached the owner and every byte is
    /// here. A refused pull is never *kept* on its own report — whether the
    /// folder is still kept from an earlier sync is [`Status`]'s to say.
    pub fn kept(&self) -> bool {
        self.current() && self.all_held()
    }

    /// Did leg 1 reach the owner and bring us level with them?
    pub fn current(&self) -> bool {
        matches!(self.pull, PullOutcome::Merged { .. } | PullOutcome::NothingToBringOver { .. })
    }
}

/// ⭐⭐ **One sync of one kept folder: pull, then hold every byte.**
///
/// The byte pass runs **even when the pull is refused**: it asks our own store
/// first, so with the owner away it still answers *which files are here* —
/// and that answer, not the pull's, is what decides [`SyncReport::kept`].
///
/// ⭐ **`renew` is awaited only if the pull is refused**, and then the pull runs
/// once more — `B-104`'s shape, as *Shared with me* does it. The case it exists
/// for is the ordinary one: the owner turned on *let them keep it in sync*
/// after we connected, so our connection's grant has no `revision:fetch` in it
/// until it is renewed. A renew that fails leaves the first refusal standing.
///
/// Test-only since `1df3633e` (`B-136`): the product calls [`sync_with`] with its `Hold`.
#[cfg(test)]
pub async fn sync<R>(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept, renew: R) -> SyncReport
where
    R: std::future::Future<Output = Result<String, String>>,
{
    sync_with(dispatch, folder_id, kept, renew, Hold::Respect).await
}

/// ⭐ **Whether one sync honours the followed peer's open conflict**
/// ([`crate::domain::share::Share::unsettled`], `B-136` §3/§5).
///
/// [`Hold::TakeAnyway`] is **the person's escape, never a default**: the hold
/// is unbounded while the other peer is online and does not act, and a person
/// must be able to say *I'll take their version as it stands*. It is one-shot:
/// the next sync honours the mark again, so it never silently becomes *ignore
/// conflicts from now on*. What it costs is on the button, not hidden: the path
/// gets whichever side the other peer's merge left there (`A-144`), and the
/// other side survives in history and in their conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Respect,
    TakeAnyway,
}

/// [`sync`], with the person's choice about the hold ([`Hold`]).
pub async fn sync_with<R>(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept, renew: R, on_conflict: Hold) -> SyncReport
where
    R: std::future::Future<Output = Result<String, String>>,
{
    let head_before = person_files::folder_head(dispatch, folder_id).await;
    let (rule, mut theirs) = agreed_rule(dispatch, folder_id, kept).await;
    let mut pull = if on_conflict == Hold::Respect && their_copy_is_unsettled(dispatch, kept).await {
        PullOutcome::Held(format!("{} has a conflict open on this folder", kept.from)) // i18n-ignore — a diagnostic; the surface's sentence is translated
    } else {
        person_files::pull_folder(dispatch, &kept.from, &kept.folder, folder_id, &rule).await
    };
    if let PullOutcome::Refused(why) = &pull {
        match renew.await {
            Ok(_) => {
                // A renew can be what lets us read their record at all.
                let (rule, read) = agreed_rule(dispatch, folder_id, kept).await;
                theirs = read;
                pull = person_files::pull_folder(dispatch, &kept.from, &kept.folder, folder_id, &rule).await
            }
            Err(e) => tracing::debug!(folder_id, %why, %e, "folder-sync: renew did not run; keeping the refusal"),
        }
    }
    let head_after = person_files::folder_head(dispatch, folder_id).await;
    match &pull {
        PullOutcome::Merged { status, changed, removed, conflicts } => tracing::info!(
            folder_id, from = %kept.from, %status, changed, removed, conflicts = ?conflicts,
            head_before = ?head_before, head_after = ?head_after, at_ms = person_files::now_ms(),
            "folder-sync: pulled"
        ),
        other => tracing::info!(
            folder_id, from = %kept.from, outcome = ?other, head_before = ?head_before, head_after = ?head_after, at_ms = person_files::now_ms(),
            "folder-sync: pulled"
        ),
    }
    let mut conflicts: Vec<String> = pull.conflicts().to_vec();
    if conflicts.iter().any(|p| p == LABEL) {
        take_their_label(dispatch, folder_id).await;
        conflicts.retain(|p| p != LABEL);
    }
    if matches!(pull, PullOutcome::Merged { .. }) {
        settle_keep_both(dispatch, folder_id, theirs.as_ref().map(|(e, _)| e)).await;
    }
    let mut report = SyncReport {
        pull,
        files: 0,
        held: 0,
        fetched_chunks: 0,
        chunks: 0,
        missing: Vec::new(),
        conflicts,
        unlisted: None,
    };
    let listing = match person_files::read_own_folder(dispatch, folder_id).await {
        Ok(listing) => listing,
        Err(e) => {
            report.unlisted = Some(e.to_string());
            return report;
        }
    };
    report.files = listing.files.len();
    let files: Vec<(String, FileRecord)> = listing.files.iter().map(|f| (f.rel.clone(), f.record.clone())).collect();
    let pass = byte_pass(&files, HOLD_GIVE_UP_MS, |rel, record, ask| async move {
        if ask {
            hold_verified(dispatch, record.clone(), hold(dispatch, kept, folder_id, &rel, &record)).await
        } else {
            held_here(dispatch, &record).await
        }
    })
    .await;
    for (rel, why) in &pass.missing {
        tracing::info!(folder_id, %rel, %why, "folder-sync: not held");
    }
    report.held = pass.held;
    report.fetched_chunks = pass.fetched_chunks;
    report.chunks = pass.chunks;
    report.missing = pass.missing;
    mark_unsettled(dispatch, folder_id).await;
    report
}

/// How long ONE file's bytes may take to arrive before the holder is taken to
/// be away for the rest of the pass (`B-200` 1). Sized for the largest file we
/// keep (16 MiB, [`crate::base::bytes::MAX_OFFER_BYTES`]) at under 1 Mbit/s;
/// a 15 MB file took well under a minute in a browser.
const HOLD_GIVE_UP_MS: u32 = 3 * 60 * 1000;

/// What one byte pass found, file by file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Pass {
    held: usize,
    fetched_chunks: usize,
    chunks: usize,
    missing: Vec<(String, String)>,
}

/// ⭐ **The byte pass: every listed file held, and the holder asked until it is
/// found away** (`B-200` 1, 2).
///
/// `hold(rel, record, ask)` holds one file; with `ask` false it may look only
/// here. **The first file whose hold gives up for want of a path, or does not
/// finish in `bound_ms`, ends the asking**: every file after it is checked in
/// our own store only. Before this a holder that never answered wedged the pass
/// for the whole sync's give-up, and an unreachable one cost every unheld file
/// its full establish ladder, so about sixty files reached the ten-minute
/// give-up each cycle. What is already here still counts as held, so *kept,
/// not current* survives the holder being away.
async fn byte_pass<F, Fut>(files: &[(String, FileRecord)], bound_ms: u32, mut hold: F) -> Pass
where
    F: FnMut(String, FileRecord, bool) -> Fut,
    Fut: std::future::Future<Output = Result<crate::domain::files::file_offer::Held, String>>,
{
    let mut pass = Pass::default();
    let mut away: Option<String> = None;
    for (rel, record) in files {
        let ask = away.is_none();
        // Boxed: a hold is the deepest future in a sync, and inline it overflowed
        // a test thread's stack in a debug build once `within` wrapped it.
        let (answer, wedged) = match within(bound_ms, Box::pin(hold(rel.clone(), record.clone(), ask))).await {
            Some(answer) => (answer, false),
            None => (Err(format!("its bytes did not arrive within {} s", bound_ms / 1000)), true), // i18n-ignore — a diagnostic; the surface's sentence is translated
        };
        match answer {
            Ok(held) => {
                pass.held += 1;
                pass.fetched_chunks += held.fetched;
                pass.chunks += held.total;
            }
            Err(why) => {
                if ask && (wedged || crate::adapters::entity::remote_read::is_unreachable(&why)) {
                    away = Some(why.clone());
                }
                let why = match (&away, ask) {
                    (Some(first), false) => format!("not asked: the holder was away this sync ({first})"), // i18n-ignore — a diagnostic
                    _ => why,
                };
                pass.missing.push((rel.clone(), why));
            }
        }
    }
    pass
}

thread_local! {
    /// ⭐ **Blobs this session has walked whole into this peer's store**, by
    /// `(peer, blob)`, with their chunk count (`B-200` 3). A hold of one of these
    /// reads nothing: before this, every sync re-read every held chunk to decide
    /// it was held, so a sync cost the whole folder, as often as the doorbell's
    /// gap allows.
    ///
    /// ⛔ **Why a session's own walk, and not *the manifest is here*:**
    /// `system/content:ingest` stores an envelope's root BEFORE its chunks and
    /// checks no closure, and [`crate::domain::files::file_offer::ingest_stream`]
    /// sends the manifest with the last batch, so a write that failed half way can
    /// leave a manifest whose tail is not here. A walk is the only proof we have.
    /// It stays true: we never reclaim a kept file's bytes (`B-200`'s design limits),
    /// and a browser that evicts storage evicts the session's store with it.
    static VERIFIED: std::cell::RefCell<std::collections::HashMap<(String, Hash), usize>> = Default::default();
}

/// [`hold`], or nothing at all if this session already walked `record`'s blob
/// whole here; a hold that succeeds is remembered.
async fn hold_verified(
    dispatch: &DispatchHandle,
    record: FileRecord,
    hold: impl std::future::Future<Output = Result<crate::domain::files::file_offer::Held, String>>,
) -> Result<crate::domain::files::file_offer::Held, String> {
    let key = (dispatch.local_peer_id(), record.content);
    if let Some(total) = VERIFIED.with(|v| v.borrow().get(&key).copied()) {
        return Ok(crate::domain::files::file_offer::Held { fetched: 0, total });
    }
    let held = hold.await?;
    VERIFIED.with(|v| v.borrow_mut().insert(key, held.total));
    Ok(held)
}

/// Is `record`'s blob whole in our own store? Asks nobody else: the walk is a
/// rebind from our namespace into itself, so a chunk not here is reported, never
/// fetched. Remembered as [`hold_verified`] is.
async fn held_here(dispatch: &DispatchHandle, record: &FileRecord) -> Result<crate::domain::files::file_offer::Held, String> {
    use crate::domain::files::file_offer::{hold_into, Holder};
    let ns = person_files::NAMESPACE;
    hold_verified(dispatch, record.clone(), async {
        hold_into(dispatch, Holder::Local, ns, ns, &record.content)
            .await
            .map_err(|e| format!("its bytes are not here ({e})")) // i18n-ignore — a diagnostic
    })
    .await
}

/// ⭐ **Does the peer we follow have conflicts open on its copy?** Read off its
/// own share record of the folder ([`crate::domain::share::Share::unsettled`]) — the one
/// record a follower is already granted. Any failure to read it reads *no*: the
/// hold is a courtesy, and the pull that follows answers for itself.
/// ⭐ **F-13 for one pull:** our folder record's rule against theirs, read
/// fresh each sync (a rule changed on either device counts from the next round).
/// Their record unread — away, refused — is a disagreement, never the default:
/// guessing their rule is exactly what F-13 forbids.
async fn agreed_rule(
    dispatch: &DispatchHandle,
    folder_id: &str,
    kept: &Kept,
) -> (entity_sdk::revision::PerCallMergeRule, Option<(Entity, person_files::Folder)>) {
    let me = dispatch.local_peer_id();
    let ours = person_files::read_own_entity(dispatch, &person_files::folder_record_path(&me, folder_id))
        .await
        .ok()
        .flatten()
        .and_then(|e| person_files::Folder::from_entity(&e).ok())
        .and_then(|f| f.merge);
    let theirs = crate::adapters::entity::remote_read::read_entity_once(dispatch, &kept.from, &person_files::folder_record_path(&kept.from, &kept.folder))
        .await
        .ok()
        .flatten()
        .and_then(|e| person_files::Folder::from_entity(&e).ok().map(|f| (e, f)));
    let rule = match &theirs {
        Some((_, f)) => person_files::agreed_rule(ours.as_ref(), f.merge.as_ref(), false),
        None => person_files::agreed_rule(ours.as_ref(), None, true),
    };
    (rule, theirs)
}

/// ⭐ **After a pull under `keep-both`** (`B-136` §2): two kinds of copy the
/// kernel made are not the person's to settle.
/// - **`.folder.keep-both-…`** — the folder's own record collided. It is
///   settled as a label conflict is: theirs, because the folder is theirs to
///   name (and its rule rides in it, so the rules agree from the next round).
///   Without their record (read just before the pull) ours stays.
/// - **a file copy whose bytes are the original's** — a collision that changed
///   nothing (F-2 makes equal bytes one record, so this is rare): removed.
async fn settle_keep_both(dispatch: &DispatchHandle, folder_id: &str, theirs: Option<&Entity>) {
    let Ok(listing) = person_files::read_own_folder(dispatch, folder_id).await else { return };
    let me = dispatch.local_peer_id();
    let prefix = person_files::folder_prefix(&me, folder_id);
    let label_copies: Vec<&String> =
        listing.unreadable.iter().filter(|rel| person_files::keep_both_original(rel) == Some(LABEL)).collect();
    if !label_copies.is_empty() {
        if let Some(entity) = theirs {
            if let Err(e) = dispatch.put(person_files::folder_record_path(&me, folder_id), entity.clone()).await {
                tracing::warn!(folder_id, %e, "folder-sync: their folder record was not taken");
                return;
            }
        }
        for rel in label_copies {
            let _ = dispatch.remove(format!("{prefix}{rel}")).await;
        }
    }
    for copy in &listing.files {
        let Some(original) = person_files::keep_both_original(&copy.rel) else { continue };
        if listing.files.iter().any(|f| f.rel == original && f.record.content == copy.record.content) {
            let _ = dispatch.remove(format!("{prefix}{}", copy.rel)).await;
        }
    }
}

async fn their_copy_is_unsettled(dispatch: &DispatchHandle, kept: &Kept) -> bool {
    let id = crate::domain::share::Share::folder_share_id(&kept.from, &kept.folder);
    let path = crate::app_paths::share_path(crate::app_paths::APP_ID, &kept.from, &id);
    // One attempt: with the peer away, the pull that follows says so itself.
    match crate::adapters::entity::remote_read::read_entity_once(dispatch, &kept.from, &path).await {
        Ok(Some(entity)) => crate::domain::share::decode_share(&entity, &kept.from).is_ok_and(|s| s.unsettled),
        _ => false,
    }
}

/// ⭐ **Say on our own shares of `folder_id` whether we have conflicts open on
/// it** (`B-136` §3), so a peer following us holds its pull until the person
/// here has settled them. Run after every sync and every resolve; writes only
/// when the answer changed, so a settled folder costs no write.
pub async fn mark_unsettled(dispatch: &DispatchHandle, folder_id: &str) {
    let me = dispatch.local_peer_id();
    let open = match person_files::list_keys(dispatch, None, &conflicts_prefix(&me, folder_id)).await {
        Ok(keys) => keys.iter().any(|k| !k.is_empty() && k != LABEL),
        Err(_) => return,
    };
    let prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, &me);
    let folder = person_files::folder_prefix(&me, folder_id);
    let Ok(keys) = person_files::list_keys(dispatch, None, &prefix).await else { return };
    for key in keys.into_iter().filter(|k| !k.is_empty() && !k.contains('/')) {
        let path = format!("{prefix}{key}");
        let Ok(Some(entity)) = person_files::read_own_entity(dispatch, &path).await else { continue };
        let Ok(share) = crate::domain::share::decode_share(&entity, &me) else { continue };
        if !matches!(&share.target, crate::domain::share::ShareTarget::Prefix(p) if *p == folder) || share.unsettled == open {
            continue;
        }
        match crate::domain::share::share_entity(&share.with_unsettled(open)) {
            Ok(entity) => match dispatch.put(path, entity).await {
                Ok(()) => tracing::info!(folder_id, open, "folder-sync: marked our share's conflicts"),
                Err(e) => tracing::warn!(folder_id, %e, "folder-sync: share not marked"),
            },
            Err(e) => tracing::warn!(folder_id, %e, "folder-sync: share did not encode"),
        }
    }
}

/// Hold one file's bytes here, **read through their folder** (`B-189`):
/// `get-request` on the file's path in `kept.folder` at their peer — the grant on
/// that path is the authority — into our own store. Whatever we already hold is
/// read here and not asked for.
///
/// ⚠ **Their CURRENT file at `rel`.** A version they have moved past is
/// answered `missing`, as not held (`A-23b-1`): the read road serves what the folder holds now, and an older version's
/// bytes are the versions grant's to serve (`FILES` F-14, H-3, not built).
async fn hold(dispatch: &DispatchHandle, kept: &Kept, folder_id: &str, rel: &str, record: &FileRecord) -> Result<crate::domain::files::file_offer::Held, String> {
    use crate::domain::files::file_offer::{hold_into, Holder};
    // The record's size first, free: a file over the limit costs no round trip.
    // `hold_into` checks the manifest's own size too, which is the authority.
    crate::domain::files::file_offer::admit_received(record.size)?;
    let _ = folder_id;
    let path = person_files::file_path(&kept.from, &kept.folder, rel);
    let source = Holder::File { peer: &kept.from, path: &path, blob: record.content };
    match hold_into(dispatch, source, "", person_files::NAMESPACE, &record.content).await {
        Ok(held) => Ok(held),
        // ⭐ **Our path is not always theirs.** A merge that keeps both sides binds
        // their version under a new name here (`….keep-both-…`), and they may have
        // renamed since. So ask which of THEIR paths holds this blob now, and read
        // it through that one — the grant still decides; nothing is asked by hash.
        Err(why) if crate::domain::files::file_offer::is_not_served(&why) => {
            let theirs = person_files::read_peer_folder(dispatch, &kept.from, &kept.folder).await.map_err(|_| why.clone())?;
            let Some(at) = theirs.files.iter().find(|f| f.record.content == record.content) else {
                return Err(why);
            };
            let path = person_files::file_path(&kept.from, &kept.folder, &at.rel);
            let source = Holder::File { peer: &kept.from, path: &path, blob: record.content };
            hold_into(dispatch, source, "", person_files::NAMESPACE, &record.content).await
        }
        Err(why) => Err(why),
    }
}

/// The label conflict: theirs wins, because the folder is theirs to name.
/// Their label's hash is the conflict record's, named by the SDK (`B-135` §4),
/// and the entity arrived with the pull — nothing is read from the owner.
async fn take_their_label(dispatch: &DispatchHandle, folder_id: &str) {
    let me = dispatch.local_peer_id();
    let entry = person_files::read_own_entity(dispatch, &format!("{}{LABEL}", conflicts_prefix(&me, folder_id))).await;
    let Ok(Some(entity)) = entry else { return };
    let Ok(conflict) = entity_sdk::RevisionConflict::decode(&entity) else { return };
    let theirs = conflict.caller_sides("deterministic").theirs;
    if let Err(e) = resolve_to(dispatch, folder_id, LABEL, theirs).await {
        tracing::warn!(folder_id, %e, "folder-sync: their label was not taken");
    }
}

// ---------------------------------------------------------------------------
// The last answer, in the tree — so every surface repaints off a subscription
// ---------------------------------------------------------------------------

/// `app/entity-browser/folder-sync-status` — what the last sync of one kept
/// folder found.
pub const STATUS_TYPE: &str = "app/entity-browser/folder-sync-status";

/// [`SyncReport`], reduced to what a surface says. **Written only when it
/// changes**, so a folder that stays current costs no write per sync — which is
/// also why there is no timestamp in it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// ⛔ **The only field a surface may say *kept* from**: the folder has
    /// landed at least once and every file it lists has its bytes here.
    pub kept: bool,
    pub current: bool,
    /// Has one pull ever reached the owner? Carried forward, so a folder synced
    /// yesterday with the owner away today is *kept, not current* — and a folder
    /// nothing ever reached is neither.
    pub landed: bool,
    pub files: u64,
    pub held: u64,
    /// Files whose bytes are not here.
    pub missing: Vec<String>,
    /// Why the pull did not bring us level, when it did not (`F3`).
    pub why: Option<String>,
    /// ⭐ The pull was HELD: the peer we follow has conflicts open on its copy
    /// (`B-136` §3). Not *away*, and not *current*.
    pub waiting: bool,
}

impl Status {
    /// The status after `report`, given the one recorded before it.
    pub fn after(report: &SyncReport, before: Option<&Status>) -> Self {
        let landed = report.current() || before.is_some_and(|b| b.landed);
        Status { kept: landed && report.all_held(), landed, ..Status::of(report) }
    }

    fn of(report: &SyncReport) -> Self {
        let why = match &report.pull {
            PullOutcome::Refused(why) => Some(why.clone()),
            PullOutcome::RemoteEmpty => Some("the other peer no longer has this folder".into()), // i18n-ignore — a diagnostic carried into a sentence that is translated
            PullOutcome::Held(why) => Some(why.clone()),
            _ => report.unlisted.clone(),
        };
        Status {
            kept: report.kept(),
            current: report.current(),
            landed: report.current(),
            files: report.files as u64,
            held: report.held as u64,
            missing: report.missing.iter().map(|(rel, _)| rel.clone()).collect(),
            why,
            waiting: matches!(report.pull, PullOutcome::Held(_)),
        }
    }

    pub fn to_entity(&self) -> Result<Entity, String> {
        use entity_ecf::integer;
        let mut fields = vec![
            (text("kept"), Value::Bool(self.kept)),
            (text("held"), integer(self.held as i64)),
            (text("files"), integer(self.files as i64)),
            (text("landed"), Value::Bool(self.landed)),
            (text("current"), Value::Bool(self.current)),
            (text("missing"), Value::Array(self.missing.iter().map(|m| text(m.clone())).collect())),
        ];
        if let Some(why) = &self.why {
            fields.push((text("why"), text(why.clone())));
        }
        // Emitted only when true: a record from before the field reads the same.
        if self.waiting {
            fields.push((text("waiting"), Value::Bool(true)));
        }
        Entity::new(STATUS_TYPE, to_ecf(&Value::Map(fields))).map_err(|e| e.to_string())
    }

    pub fn from_entity(entity: &Entity) -> Option<Self> {
        if entity.entity_type != STATUS_TYPE {
            return None;
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
        let map = value.as_map()?;
        let get = |key: &str| map.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v);
        let int = |key: &str| get(key).and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i128::from(i)).ok());
        Some(Status {
            kept: get("kept")?.as_bool()?,
            current: get("current")?.as_bool()?,
            landed: get("landed").and_then(|v| v.as_bool()).unwrap_or(false),
            files: int("files")?,
            held: int("held")?,
            missing: get("missing")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|m| m.as_text().map(str::to_string)).collect())
                .unwrap_or_default(),
            why: get("why").and_then(|v| v.as_text().map(str::to_string)),
            waiting: get("waiting").and_then(|v| v.as_bool()).unwrap_or(false),
        })
    }
}

/// Where the subscription engine binds each remote subscription to our tree
/// (`EXTENSION-SUBSCRIPTION`; `/{local}/system/subscription/{id}`). Watched, not
/// read: a new one is when a peer started following something of ours.
pub fn subscribers_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/system/subscription/")
}

/// The prefix a surface subscribes for [`status`] (`D27`).
pub fn status_prefix(peer_id: &str) -> String {
    crate::app_paths::folder_sync_status_prefix(crate::app_paths::APP_ID, peer_id)
}

/// The last recorded answer for one kept folder; `None` before its first sync.
pub fn status(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str) -> Option<Status> {
    let path = crate::app_paths::folder_sync_status_path(crate::app_paths::APP_ID, me, folder_id);
    Status::from_entity(&peers.get_entity(me, &path)?)
}

/// Record what `report` means given what was recorded before, and return it.
/// No write when nothing changed.
async fn record(dispatch: &DispatchHandle, folder_id: &str, report: &SyncReport) -> Status {
    let path = crate::app_paths::folder_sync_status_path(crate::app_paths::APP_ID, &dispatch.local_peer_id(), folder_id);
    let before =
        person_files::read_own_entity(dispatch, &path).await.ok().flatten().and_then(|e| Status::from_entity(&e));
    let status = Status::after(report, before.as_ref());
    if before.as_ref() != Some(&status) {
        if let Ok(entity) = status.to_entity() {
            if let Err(e) = dispatch.put(path, entity).await {
                tracing::debug!(folder_id, %e, "folder-sync: status not recorded");
            }
        }
    }
    status
}

// ---------------------------------------------------------------------------
// One sync at a time per folder, whoever asked
// ---------------------------------------------------------------------------

thread_local! {
    static RUNNING: std::cell::RefCell<std::collections::BTreeSet<String>> = Default::default();
    /// Every surface that renders [`is_syncing`] ([`watch_syncing`]).
    static RUNNING_WATCHERS: std::cell::RefCell<Vec<crate::adapters::entity::window_watch::DirtyFlag>> = Default::default();
}

/// Is a sync of this folder running now? The *Sync now* control says so rather
/// than starting a second.
///
/// ⛔ **A render that reads this must [`watch_syncing`]** (`D27`): it is memory,
/// not the tree, so no subscription fires when it changes. Measured 2026-11-14
/// (`e2e-webrtc-shared-folder` 12k/13): a doorbell sync that changed files
/// rebuilt B's File Manager mid-sync, the sync then ended with its status
/// unchanged — which writes nothing — and *Syncing…* stayed on a disabled
/// button for good. Before the doorbell nearly every sync was a *Sync now*
/// press, whose own completion repainted, which is what hid it.
pub fn is_syncing(folder_id: &str) -> bool {
    RUNNING.with(|r| r.borrow().contains(folder_id))
}

/// Mark `flag` whenever any folder's sync starts or ends. Dropped by itself
/// once its window is gone.
pub fn watch_syncing(flag: crate::adapters::entity::window_watch::DirtyFlag) {
    RUNNING_WATCHERS.with(|w| w.borrow_mut().push(flag));
}

fn set_running(folder_id: &str, on: bool) -> bool {
    let changed = RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        if on { r.insert(folder_id.to_string()) } else { r.remove(folder_id) }
    });
    if changed {
        RUNNING_WATCHERS.with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|f| !f.is_orphaned());
            w.iter().for_each(|f| f.mark());
        });
    }
    changed
}

/// [`sync`], **at most one per folder at once**, with its answer recorded.
/// `None` when one was already running — the background job and the person's
/// *Sync now* must not pull the same prefix twice concurrently.
pub async fn sync_once<R>(
    dispatch: &DispatchHandle,
    folder_id: &str,
    kept: &Kept,
    renew: R,
) -> Option<(SyncReport, Status)>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    sync_once_with(dispatch, folder_id, kept, renew, Hold::Respect).await
}

/// [`sync_once`], with the person's choice about the hold ([`Hold`]).
pub async fn sync_once_with<R>(
    dispatch: &DispatchHandle,
    folder_id: &str,
    kept: &Kept,
    renew: R,
    hold: Hold,
) -> Option<(SyncReport, Status)>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    if !set_running(folder_id, true) {
        return None;
    }
    // ⛔ **A sync that never finishes must not stop the folder syncing for good.**
    // Measured 2026-11-13 (1000-file gate, after the edits had landed): B's sync
    // awaited something that never answered, the folder read *Syncing…* for
    // 30+ minutes with no traffic, and this guard was never released. Abandoning
    // it is safe: every step is idempotent and the next sync resumes versioning
    // (`person_files::PullVersioning`). The cause is not yet found (`B-123`).
    let Some(report) = within(SYNC_GIVE_UP_MS, sync_with(dispatch, folder_id, kept, renew, hold)).await else {
        tracing::warn!(folder_id, give_up_ms = SYNC_GIVE_UP_MS, "folder-sync: a sync did not finish; abandoned so the next one can run");
        set_running(folder_id, false);
        return None;
    };
    let status = record(dispatch, folder_id, &report).await;
    set_running(folder_id, false);
    Some((report, status))
}

/// How long one sync of one folder may run before it is abandoned. A first sync
/// of 1000 small files took 16.5 s in a browser and a 15 MB file well under a
/// minute; this is for a sync that is waiting on nothing.
const SYNC_GIVE_UP_MS: u32 = 10 * 60 * 1000;

/// `fut`, or `None` if `ms` passes first.
async fn within<F: std::future::Future>(ms: u32, fut: F) -> Option<F::Output> {
    use std::future::Future as _;
    use std::task::Poll;
    let mut fut = std::pin::pin!(fut);
    let mut timer = std::pin::pin!(crate::adapters::entity::dispatch_handle::delay_ms(ms));
    std::future::poll_fn(|cx| {
        if let Poll::Ready(v) = fut.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        if timer.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

/// How often a kept folder is synced in the background, and how soon after
/// boot or a new keep. Slow is acceptable (the operator's ruling); a person who
/// wants it now presses *Sync now*. **Since `B-152` this is the FALLBACK**: the
/// doorbell below brings one folder's sync forward when the other side writes,
/// and the timer is what still runs when the doorbell cannot (the Worker arm, a
/// refused or lost subscription, a direction a transport does not deliver).
const SYNC_EVERY_MS: f64 = 30_000.0;
const FIRST_SYNC_MS: f64 = 3_000.0;

/// ⭐ **The doorbell's two bounds** (`B-152`). A ring waits `SETTLE` for the
/// writes behind it — one file is several entities, and the first notification
/// arrives before the last is written — and one folder's doorbell syncs start at
/// least `MIN_GAP` apart, however often it rings. Rings in between coalesce into
/// the next one, so a burst of writes is a sync or two, never a storm.
const DOORBELL_SETTLE_MS: f64 = 300.0;
const DOORBELL_MIN_GAP_MS: f64 = 1_500.0;
/// A subscribe that has not answered in this long is given up (and asked again
/// after the next sync that reaches them), so it can never hold a sync back.
const DOORBELL_ASK_GIVE_UP_MS: u32 = 10_000;

/// ⭐ **What a doorbell watches: the other peer's copy of the folder, whole** —
/// exactly the resource the share's `system/subscription` grant names
/// (`Share::grants`, `{prefix}*`), so a share that lets us keep a folder already
/// lets us ring on it. Both halves of two-way sync are a [`Kept`], so one rule
/// covers the follower's bell on the owner and the owner's on the follow-back.
pub fn doorbell_pattern(kept: &Kept) -> String {
    format!("{}*", person_files::folder_prefix(&kept.from, &kept.folder))
}

/// Where one kept folder's doorbell is.
enum BellState {
    /// Known, not asked: the subscribe needs a connection to them, so it waits
    /// for a sync that reached them.
    Idle,
    /// A sync reached them; the next tick asks.
    Wanted,
    Asking,
    /// Held. Dropping it unsubscribes (`L1SubscriptionHandle`'s `Drop`).
    /// Boxed: the handle is most of the enum's size, and only this variant holds one.
    Ringing { _handle: Box<entity_sdk::subscription::L1SubscriptionHandle> },
    /// Refused, failed or lost: asked again after the next sync that reaches
    /// them. The timer covers the gap.
    Deaf,
    /// This arm has no remote subscribe (the Worker arm): the timer alone.
    Unavailable,
}

struct Bell {
    follows: Kept,
    state: BellState,
}

#[derive(Default)]
struct Bells {
    by_folder: std::collections::BTreeMap<String, Bell>,
    /// Folders whose doorbell trouble has been said once at warn/info; after
    /// that it is debug, so a peer that never grants it is not a log flood.
    said: std::collections::BTreeSet<String>,
}

impl Bells {
    /// What one finished sync says about the folder's bell. A sync that reached
    /// them is the moment to ask (the connection exists). A **timer** sync that
    /// brought work over while the bell was held means the bell did not ring for
    /// it — lost on their side (a reload drops their engine's subscriptions) or
    /// on the road — so it is asked for again.
    fn after_sync(&mut self, folder: &str, report: &SyncReport, by_doorbell: bool) {
        let Some(bell) = self.by_folder.get_mut(folder) else { return };
        if matches!(report.pull, PullOutcome::Refused(_)) {
            return;
        }
        let brought = matches!(&report.pull, PullOutcome::Merged { changed, removed, .. } if *changed > 0 || *removed > 0);
        match bell.state {
            BellState::Idle | BellState::Deaf => bell.state = BellState::Wanted,
            BellState::Ringing { .. } if !by_doorbell && brought => {
                tracing::info!(folder, from = %bell.follows.from, "folder-sync: doorbell: the timer found work the doorbell did not announce; asking again");
                bell.state = BellState::Wanted;
            }
            _ => {}
        }
    }

    /// A subscribe answered. It lands only if the bell is still the one asked
    /// for — a stop or a re-keep while it was in flight drops the handle here.
    fn answered(
        &mut self,
        folder: &str,
        follows: &Kept,
        result: Option<Result<entity_sdk::subscription::L1SubscriptionHandle, String>>,
    ) {
        let Some(bell) = self.by_folder.get_mut(folder) else { return };
        if bell.follows != *follows || !matches!(bell.state, BellState::Asking) {
            return;
        }
        match result {
            Some(Ok(handle)) => {
                tracing::info!(folder, from = %follows.from, "folder-sync: doorbell: ringing on their changes");
                bell.state = BellState::Ringing { _handle: Box::new(handle) };
            }
            failed => {
                let why = match failed {
                    Some(Err(e)) => e,
                    _ => format!("no answer in {DOORBELL_ASK_GIVE_UP_MS} ms"),
                };
                if self.said.insert(folder.to_string()) {
                    tracing::warn!(folder, from = %follows.from, %why, "folder-sync: doorbell: not subscribed; the folder syncs on the 30 s timer until it is");
                } else {
                    tracing::debug!(folder, from = %follows.from, %why, "folder-sync: doorbell: still not subscribed");
                }
                bell.state = BellState::Deaf;
            }
        }
    }
}

/// ⭐ **The background half: every kept folder, on a timer, whatever window is
/// open** — `device_authorizations`' lesson, that a poll a surface drives is
/// only correct while somebody is looking at it — **and a doorbell per folder,
/// so a change on the other side is synced in seconds, not ≤30 s** (`B-152`).
///
/// ⛔ `D27`: it holds its own subscription of [`kept_prefix`], so the list it
/// syncs is populated on the Worker arm without any window open.
///
/// ⭐ **The doorbell** is a remote subscription on the other peer's copy
/// ([`doorbell_pattern`], [`crate::adapters::entity::peers::Peers::subscribe_remote_changes`]):
/// when it fires, THAT folder's sync is due ([`DOORBELL_SETTLE_MS`],
/// [`DOORBELL_MIN_GAP_MS`]). Nothing rides the notification and nothing is
/// written at their paths — the sync is the same `pull` + byte pass the timer
/// runs. It is dropped when the folder stops being kept (the record goes, or
/// becomes a tombstone), and any failure to hold it is the timer, said once.
/// ⚠ **Direct arm only**: the Worker arm has no remote subscribe and stays on
/// the timer — logged once per folder.
pub struct KeptSync {
    watch: crate::adapters::entity::window_watch::WindowWatch,
    peer_id: String,
    next_at: f64,
    bells: std::rc::Rc<std::cell::RefCell<Bells>>,
    /// Our folder ids rung since the last tick — written by the subscription
    /// callback, which may run on any thread natively, hence the lock.
    rung: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// Rung and not yet served: when each first rang.
    pending: std::collections::BTreeMap<String, f64>,
    /// When each folder's last doorbell sync started.
    last_rung_sync: std::collections::BTreeMap<String, f64>,
    doorbell: bool,
}

/// One background sync's worth of work: subscriptions to ask for, and syncs
/// to run. Built by [`KeptSync::plan`] (which needs the `Peers`), run by
/// [`SyncJob::run`] (which must not hold it).
pub struct SyncJob {
    asks: Vec<(String, Kept, crate::adapters::entity::peers::RemoteSubscribeFuture)>,
    syncs: Option<Syncs>,
    bells: std::rc::Rc<std::cell::RefCell<Bells>>,
}

struct Syncs {
    dispatch: DispatchHandle,
    own: Vec<crate::domain::share::Share>,
    occupied: std::collections::BTreeSet<String>,
    ask: Vec<(String, crate::adapters::entity::peers::ConnectPeerFuture<'static>)>,
    /// `(our folder, whose, renew, rung)` — `rung`: the doorbell asked for it.
    jobs: Vec<(String, Kept, crate::adapters::entity::peers::ConnectPeerFuture<'static>, bool)>,
}

impl SyncJob {
    pub async fn run(self) {
        for (folder, follows, ask) in self.asks {
            let result = within(DOORBELL_ASK_GIVE_UP_MS, ask).await;
            self.bells.borrow_mut().answered(&folder, &follows, result);
        }
        let Some(s) = self.syncs else { return };
        // A follow-back found here is synced next tick (its renew is built
        // where the `Peers` is); the new record dirties the prefix, so that is
        // FIRST_SYNC_MS away, not 30 s.
        if !s.ask.is_empty() {
            let _ = discover_follow_backs(&s.dispatch, &s.own, &s.occupied, s.ask).await;
        }
        for (id, k, renew, rung) in s.jobs {
            if let Some((report, _)) = sync_once(&s.dispatch, &id, &k, renew).await {
                self.bells.borrow_mut().after_sync(&id, &report, rung);
            }
        }
    }
}

impl KeptSync {
    pub fn new(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Self {
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        peers.watch_prefix(&mut watch, peer_id, kept_prefix(peer_id));
        // `follow_back_for` reads our own shares synchronously (`D27`).
        peers.watch_prefix(&mut watch, peer_id, crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id));
        // ⭐ `B-152`: a peer that keeps our folder subscribes to it (its doorbell),
        // and that record is bound in OUR tree — the one signal we get that a
        // copy now exists to follow back. Without it the follow-back is found on
        // the 30 s timer, and the other side's FIRST edit waits for it: measured
        // in two browsers, B saved 24.7 s before A's bell on B existed.
        peers.watch_prefix(&mut watch, peer_id, subscribers_prefix(peer_id));
        KeptSync {
            watch,
            peer_id: peer_id.to_string(),
            next_at: 0.0,
            bells: Default::default(),
            rung: Default::default(),
            pending: Default::default(),
            last_rung_sync: Default::default(),
            doorbell: true,
        }
    }

    /// Called every frame. Cheap unless a sync is due.
    #[cfg(target_arch = "wasm32")]
    pub fn tick(&mut self, peers: &crate::adapters::entity::peers::Peers) {
        if let Some(job) = self.plan(peers, js_sys::Date::now()) {
            wasm_bindgen_futures::spawn_local(job.run());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn tick(&mut self, _peers: &crate::adapters::entity::peers::Peers) {}

    /// ⭐ **What is due at `now`**: the timer's sync of every kept folder, or the
    /// doorbell's sync of the folders that rang, plus any subscription to ask
    /// for. Clock and spawn are the caller's, so a native test drives this very
    /// decision with a real clock ([`tick`](Self::tick) is the browser's).
    pub fn plan(&mut self, peers: &crate::adapters::entity::peers::Peers, now: f64) -> Option<SyncJob> {
        if self.next_at == 0.0 {
            self.next_at = now + FIRST_SYNC_MS;
        }
        // A new keep (or a stop) dirties the prefix: run soon, not in 30 s.
        if self.watch.take_dirty() {
            self.next_at = self.next_at.min(now + FIRST_SYNC_MS);
        }
        let rung = std::mem::take(&mut *self.rung.lock().unwrap_or_else(|e| e.into_inner()));
        if self.doorbell {
            for id in rung {
                self.pending.entry(id).or_insert(now);
            }
        }
        let syncs = if now >= self.next_at {
            self.next_at = now + SYNC_EVERY_MS;
            self.everything(peers)
        } else {
            self.what_rang(peers, now)
        };
        let asks = self.asks(peers);
        if asks.is_empty() && syncs.is_none() {
            return None;
        }
        Some(SyncJob { asks, syncs, bells: self.bells.clone() })
    }

    /// The timer's sync: every kept folder, and the follow-back discovery.
    fn everything(&mut self, peers: &crate::adapters::entity::peers::Peers) -> Option<Syncs> {
        let kept = list_kept(peers, &self.peer_id);
        self.keep_bells_for(&kept);
        let own = crate::domain::share::read_own_shares(peers, &self.peer_id);
        let versioned_out = own.iter().any(|s| s.versions);
        if kept.is_empty() && !versioned_out {
            self.pending.clear();
            return None;
        }
        let occupied = occupied(peers, &self.peer_id);
        let dispatch = peers.dispatch_handle(&self.peer_id)?;
        // What rang is served by this sync — unless that folder is mid-sync,
        // in which case the ring is for after it (the change may have landed
        // after that sync read their head).
        let mut rang = std::collections::BTreeSet::new();
        self.pending.retain(|id, _| {
            if is_syncing(id) {
                return true;
            }
            rang.insert(id.clone());
            false
        });
        let renew_for = |from: &str| peers.renew_peer(&self.peer_id, from);
        let jobs = kept
            .into_iter()
            .map(|(id, k)| {
                let renew = renew_for(&k.from);
                let by_doorbell = rang.contains(&id);
                (id, k, renew, by_doorbell)
            })
            .collect();
        let ask = if versioned_out {
            follow_back_audience(&own).into_iter().map(|p| { let r = renew_for(&p); (p, r) }).collect()
        } else {
            Vec::new()
        };
        Some(Syncs { dispatch, own, occupied, ask, jobs })
    }

    /// The doorbell's sync: only the folders that rang and are due.
    fn what_rang(&mut self, peers: &crate::adapters::entity::peers::Peers, now: f64) -> Option<Syncs> {
        if self.pending.is_empty() {
            return None;
        }
        let bells = self.bells.borrow();
        // A ring for a folder no longer kept is nobody's.
        self.pending.retain(|id, _| bells.by_folder.contains_key(id));
        let due: Vec<(String, Kept)> = self
            .pending
            .iter()
            .filter(|(id, rung_at)| {
                now >= **rung_at + DOORBELL_SETTLE_MS
                    && self.last_rung_sync.get(*id).is_none_or(|last| now >= last + DOORBELL_MIN_GAP_MS)
                    && !is_syncing(id)
            })
            .filter_map(|(id, _)| bells.by_folder.get(id).map(|b| (id.clone(), b.follows.clone())))
            .collect();
        drop(bells);
        if due.is_empty() {
            return None;
        }
        let dispatch = peers.dispatch_handle(&self.peer_id)?;
        let jobs = due
            .into_iter()
            .map(|(id, k)| {
                self.pending.remove(&id);
                self.last_rung_sync.insert(id.clone(), now);
                tracing::debug!(folder = %id, from = %k.from, "folder-sync: doorbell: syncing now");
                let renew = peers.renew_peer(&self.peer_id, &k.from);
                (id, k, renew, true)
            })
            .collect();
        Some(Syncs { dispatch, own: Vec::new(), occupied: Default::default(), ask: Vec::new(), jobs })
    }

    /// One bell per kept folder, following what the record says now. A folder
    /// no longer kept — or kept from somewhere else — loses its bell, and the
    /// handle's `Drop` unsubscribes.
    fn keep_bells_for(&mut self, kept: &[(String, Kept)]) {
        let mut bells = self.bells.borrow_mut();
        bells.by_folder.retain(|id, bell| {
            let still = kept.iter().any(|(k_id, k)| k_id == id && *k == bell.follows);
            if !still && matches!(bell.state, BellState::Ringing { .. }) {
                tracing::info!(folder = %id, "folder-sync: doorbell: no longer kept; unsubscribed");
            }
            still
        });
        for (id, k) in kept {
            bells.by_folder.entry(id.clone()).or_insert_with(|| Bell { follows: k.clone(), state: BellState::Idle });
        }
    }

    /// Build the subscribe for every bell that wants one.
    fn asks(&mut self, peers: &crate::adapters::entity::peers::Peers) -> Vec<(String, Kept, crate::adapters::entity::peers::RemoteSubscribeFuture)> {
        if !self.doorbell {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut bells = self.bells.borrow_mut();
        let Bells { by_folder, said } = &mut *bells;
        for (id, bell) in by_folder.iter_mut() {
            if !matches!(bell.state, BellState::Wanted) {
                continue;
            }
            let rung = self.rung.clone();
            let ours = id.clone();
            let ring = move |_path: Option<String>| {
                rung.lock().unwrap_or_else(|e| e.into_inner()).insert(ours.clone());
            };
            match peers.subscribe_remote_changes(&self.peer_id, &bell.follows.from, doorbell_pattern(&bell.follows), ring) {
                Some(ask) => {
                    bell.state = BellState::Asking;
                    out.push((id.clone(), bell.follows.clone(), ask));
                }
                None => {
                    bell.state = BellState::Unavailable;
                    if said.insert(id.clone()) {
                        tracing::info!(folder = %id, "folder-sync: doorbell: this arm has no remote subscribe; the folder syncs on the 30 s timer");
                    }
                }
            }
        }
        out
    }

    /// How many doorbells are held now.
    #[cfg(test)]
    fn ringing(&self) -> usize {
        self.bells.borrow().by_folder.values().filter(|b| matches!(b.state, BellState::Ringing { .. })).count()
    }

    /// The control arm: no doorbell, the timer alone (what shipped before `B-152`).
    #[cfg(test)]
    fn without_doorbell(mut self) -> Self {
        self.doorbell = false;
        self
    }

    #[cfg(test)]
    fn next_timer_sync_at(&self) -> f64 {
        self.next_at
    }
}

/// One conflicted path, as the engine recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Inside the folder, as a file's name is (F-2).
    pub path: String,
    /// Our record's entity hash, and theirs. `None` is a side that deleted it.
    pub ours: Option<Hash>,
    pub theirs: Option<Hash>,
    /// The folder's revision prefix, and the version each side was read from —
    /// ours our head when we merged (`version_local`), theirs the one merged in.
    /// A side is READ through its version (`B-185`): since core-rust `5af1adf`
    /// a hash named alone admits nothing, and the side the merge displaced is
    /// bound only in that version's snapshot.
    pub prefix: String,
    pub ours_version: Hash,
    pub theirs_version: Hash,
}

/// Where the engine keeps a folder's open conflicts — through **its own**
/// `prefix_hash`, so this cannot drift from where they were written.
pub fn conflicts_prefix(me: &str, folder_id: &str) -> String {
    let ph = entity_revision::prefix_hash(&person_files::folder_prefix(me, folder_id));
    format!("/{me}/system/revision/{ph}/conflicts/")
}

/// The folder's open conflicts, read where the engine wrote them. Sync, so a
/// surface subscribes [`conflicts_prefix`] for the Worker arm (`D27`).
pub fn conflicts(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str) -> Vec<Conflict> {
    let prefix = conflicts_prefix(me, folder_id);
    let mut out: Vec<Conflict> = peers
        .tree_listing(me, &prefix)
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path.strip_prefix(&prefix)?.to_string();
            if path == LABEL {
                return None;
            }
            let entity = peers.get_entity(me, &entry.path)?;
            // ⛔ The record's `local` is the MERGE's side — under the default
            // deterministic order the lower version's, ours only half the time
            // (`B-135` §4). The SDK names our side from `version_local`. We set
            // no `merge_order` on a folder, so the default is the order it ran.
            let record = entity_sdk::RevisionConflict::decode(&entity).ok()?;
            let sides = record.caller_sides("deterministic");
            Some(Conflict {
                path,
                ours: sides.mine,
                theirs: sides.theirs,
                prefix: person_files::folder_prefix(me, folder_id),
                ours_version: record.version_local,
                theirs_version: record.version_remote,
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Which version of a conflicted file the person keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ours,
    Theirs,
    /// ⭐ Ours at the path, theirs written beside it as a conflict copy
    /// ([`conflict_copy_name`]) — `B-136`. Against a delete there is only one
    /// file to keep, so it keeps that one.
    Both,
}

/// ⭐ **The person picked** — `system/revision:resolve` with the chosen side's
/// entity hash, then `commit` (§4.4.5: resolve binds and records no version;
/// *"the caller SHOULD commit"*), so a later pull from us carries the choice.
/// Keeping theirs holds its bytes, so the choice is a file that opens, not a
/// name.
///
/// Both hashes come from the conflict record, and both entities are already in
/// our store — ours was our own binding, theirs arrived with the pull — so
/// nothing is read from the other peer except, for theirs, bytes not held yet.
/// A side that deleted the file (`None`) resolves by unbinding it.
///
/// Returns the conflict copy's name when [`Side::Both`] wrote one. The copy is
/// an ordinary file write, put **before** the commit, so it travels with it.
pub async fn resolve(
    dispatch: &DispatchHandle,
    folder_id: &str,
    kept: &Kept,
    conflict: &Conflict,
    side: Side,
    copy_label: &str,
) -> Result<Option<String>, String> {
    let me = dispatch.local_peer_id();
    let side = match (side, conflict.ours, conflict.theirs) {
        (Side::Both, None, _) => Side::Theirs,
        (Side::Both, _, None) => Side::Ours,
        (s, _, _) => s,
    };
    let mut copy = None;
    if side == Side::Both {
        let theirs = conflict.theirs.expect("Both keeps two sides");
        let entity = side_entity(dispatch, &conflict.prefix, conflict.theirs_version, theirs)
            .await?
            .ok_or("this peer no longer holds their version")?;
        if let Ok(person_files::Record::File(record)) = person_files::read_record(&entity) {
            hold(dispatch, kept, folder_id, &conflict.path, &record).await?;
        }
        let taken: std::collections::BTreeSet<String> = person_files::read_own_folder(dispatch, folder_id)
            .await
            .map_err(|e| e.to_string())?
            .files
            .into_iter()
            .map(|f| f.rel)
            .collect();
        let name = conflict_copy_name(&conflict.path, copy_label, |n| taken.contains(n));
        dispatch.put(person_files::file_path(&me, folder_id, &name), entity).await?;
        copy = Some(name);
    }
    let chosen = match side {
        Side::Ours | Side::Both => conflict.ours,
        Side::Theirs => conflict.theirs,
    };
    resolve_to(dispatch, folder_id, &conflict.path, chosen).await?;
    if chosen.is_some() {
        let bound = person_files::read_own_entity(dispatch, &person_files::file_path(&me, folder_id, &conflict.path)).await?;
        if let Some(Ok(person_files::Record::File(record))) = bound.as_ref().map(person_files::read_record) {
            hold(dispatch, kept, folder_id, &conflict.path, &record).await?;
        }
    }
    mark_unsettled(dispatch, folder_id).await;
    Ok(copy)
}

/// The name a conflict copy gets: `notes.txt` → `notes (conflict copy).txt`,
/// then `(conflict copy 2)`, … past any name `taken` says is in use. **The
/// extension stays last**, so the copy opens in the same app — the thing the
/// kernel's own `{path}.keep-both-{hex}` breaks (arch `A-147`). A dotfile or a
/// name without one gets the tag at the end.
pub fn conflict_copy_name(path: &str, label: &str, taken: impl Fn(&str) -> bool) -> String {
    let (dir, file) = match path.rsplit_once('/') {
        Some((d, f)) => (format!("{d}/"), f),
        None => (String::new(), path),
    };
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    (1..)
        .map(|n| if n == 1 { format!("{dir}{stem} ({label}){ext}") } else { format!("{dir}{stem} ({label} {n}){ext}") })
        .find(|c| !taken(c))
        .expect("an unbounded range finds a free name")
}

/// One side of a conflict, read for comparing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub size: u64,
    /// The bytes as text, when they are text and small enough to show.
    pub text: Option<String>,
}

/// Both sides of one conflict, for the person to compare (`B-136`). `None` on
/// a side is a side that deleted the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub mine: Option<Version>,
    pub theirs: Option<Version>,
    /// The line diff, folded to its context — present when both sides are text
    /// and the changed middle is within [`crate::base::line_diff::MAX_CELLS`].
    pub diff: Option<Vec<crate::base::line_diff::Row>>,
}

/// Text past this is shown by size only.
pub const MAX_COMPARE_BYTES: u64 = 1 << 20;

/// ⭐ **Read both versions of a conflicted file** — by the hashes the conflict
/// names, from our own store, so it answers on either arm and never depends on
/// which side the merge put at the path. Theirs is HELD first (fetched from the
/// peer we follow if its bytes are not here yet), which is also what *keep
/// theirs* would need.
pub async fn compare(dispatch: &DispatchHandle, kept: &Kept, conflict: &Conflict) -> Result<Comparison, String> {
    let me = dispatch.local_peer_id();
    let folder_id = crate::domain::share::person_folder_id(&conflict.prefix, &me).ok_or("the conflict is not in one of our folders")?;
    let mine = version(dispatch, None, folder_id, &conflict.prefix, &conflict.path, conflict.ours_version, conflict.ours).await?;
    let theirs = version(dispatch, Some(kept), folder_id, &conflict.prefix, &conflict.path, conflict.theirs_version, conflict.theirs).await?;
    let diff = match (mine.as_ref().and_then(|v| v.text.as_deref()), theirs.as_ref().and_then(|v| v.text.as_deref())) {
        (Some(a), Some(b)) => crate::base::line_diff::diff(a, b).map(|d| crate::base::line_diff::collapse(d, 3)),
        _ => None,
    };
    Ok(Comparison { mine, theirs, diff })
}

async fn version(
    dispatch: &DispatchHandle,
    from: Option<&Kept>,
    folder_id: &str,
    prefix: &str,
    rel: &str,
    at: Hash,
    hash: Option<Hash>,
) -> Result<Option<Version>, String> {
    let Some(hash) = hash else { return Ok(None) };
    let entity = side_entity(dispatch, prefix, at, hash).await?.ok_or("this peer no longer holds that version")?;
    let person_files::Record::File(record) = person_files::read_record(&entity).map_err(|e| e.to_string())? else {
        return Err("that version is not a file".into());
    };
    if let Some(kept) = from {
        hold(dispatch, kept, folder_id, rel, &record).await?;
    }
    version_of(dispatch, folder_id, &record).await.map(Some)
}

/// How far back [`side_entity`] looks for a conflict's version. A conflict names
/// our head when we merged and the version merged in, so both sit at the top of
/// the folder's history unless it was committed this many times since.
const SIDE_DEPTH: usize = 256;

/// ⛔ **One side of a conflict, read through the VERSION that holds it** (`B-185`).
///
/// Was `system/content:get` by the record's hash, which served any hash the store
/// held. Since core-rust `5af1adf` (-L, A-67 CONTENT) a hash answers only at a
/// leaf its namespace binds, and a file record is a tree entity: never in a
/// content namespace, and the side the merge displaced is bound nowhere in the
/// live tree. Compare and Keep both answered *no longer holds that version* for a
/// version sitting in our own store.
///
/// The admitted read is `system/revision:fetch-entities` against a **snapshot**
/// the folder's history holds. The snapshot of a version is in its revision
/// entry, which `fetch` carries (`included`) for the versions it walks.
async fn side_entity(dispatch: &DispatchHandle, prefix: &str, at: Hash, hash: Hash) -> Result<Option<Entity>, String> {
    let fetched = dispatch
        .execute(
            "system/revision".into(),
            "fetch".into(),
            entity_sdk::revision::build_fetch_params(prefix.to_string(), Some(SIDE_DEPTH), None),
            Default::default(),
        )
        .await?;
    if fetched.status >= 400 {
        return Err(format!("the folder's history could not be read: status {}", fetched.status));
    }
    let fetched = entity_sdk::revision::decode_fetch_result(&fetched.result).map_err(|e| e.to_string())?;
    let Some(entry) = fetched.included.get(&at).and_then(entity_revision::dag::decode_revision_entry) else {
        return Ok(None);
    };
    let found = dispatch
        .execute(
            "system/revision".into(),
            "fetch-entities".into(),
            entity_sdk::revision::build_fetch_entities_params(prefix.to_string(), entry.root, vec![hash]),
            Default::default(),
        )
        .await?;
    if found.status >= 400 {
        return Err(format!("that version could not be read: status {}", found.status));
    }
    let mut found = entity_sdk::revision::decode_fetch_entities_result(&found.result).map_err(|e| e.to_string())?;
    Ok(found.included.remove(&hash))
}

async fn version_of(dispatch: &DispatchHandle, folder_id: &str, record: &FileRecord) -> Result<Version, String> {
    let text = if record.size <= MAX_COMPARE_BYTES {
        let bytes = person_files::read_bytes(dispatch, folder_id, record).await?;
        String::from_utf8(bytes).ok().filter(|t| !t.contains('\0'))
    } else {
        None
    };
    Ok(Version { size: record.size, text })
}

// ---------------------------------------------------------------------------
// Keep-both copies (`B-136` §2) — two files where a conflict would have been
// ---------------------------------------------------------------------------

/// `(original, copy)` for every keep-both copy in a folder whose original is
/// still there — what the person is asked to look at. A copy whose original was
/// since deleted or renamed is just a file.
pub fn keep_both_pairs(files: &[person_files::FolderFile]) -> Vec<(String, String)> {
    files
        .iter()
        .filter_map(|f| {
            let original = person_files::keep_both_original(&f.rel)?;
            files.iter().any(|o| o.rel == original).then(|| (original.to_string(), f.rel.clone()))
        })
        .collect()
}

/// Both files of a pair, for the person to compare — both are in our own store
/// (the copy is an ordinary binding), so nothing is fetched.
pub async fn compare_copies(dispatch: &DispatchHandle, folder_id: &str, original: &str, copy: &str) -> Result<Comparison, String> {
    let listing = person_files::read_own_folder(dispatch, folder_id).await.map_err(|e| e.to_string())?;
    let record = |rel: &str| listing.files.iter().find(|f| f.rel == rel).map(|f| f.record.clone());
    let (Some(a), Some(b)) = (record(original), record(copy)) else {
        return Err("one of the two files is no longer here".into());
    };
    let (mine, theirs) = (version_of(dispatch, folder_id, &a).await?, version_of(dispatch, folder_id, &b).await?);
    let diff = match (mine.text.as_deref(), theirs.text.as_deref()) {
        (Some(x), Some(y)) => crate::base::line_diff::diff(x, y).map(|d| crate::base::line_diff::collapse(d, 3)),
        _ => None,
    };
    Ok(Comparison { mine: Some(mine), theirs: Some(theirs), diff })
}

/// ⭐ **Keep one file of a pair**: the copy's bytes moved to the original's name
/// (`keep_copy`), or the original kept; either way the copy is removed. Two
/// ordinary versioned writes, so the choice travels to every device.
pub async fn keep_one_copy(dispatch: &DispatchHandle, folder_id: &str, original: &str, copy: &str, keep_copy: bool) -> Result<(), String> {
    let me = dispatch.local_peer_id();
    let copy_path = person_files::file_path(&me, folder_id, copy);
    if keep_copy {
        let entity = person_files::read_own_entity(dispatch, &copy_path)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("the other version is no longer here")?;
        dispatch.put(person_files::file_path(&me, folder_id, original), entity).await?;
    }
    dispatch.remove(copy_path).await
}

/// Bind `resolved` at `path` inside the folder (or unbind it for `None`),
/// clear the conflict there, and commit the folder so the choice is a version.
async fn resolve_to(dispatch: &DispatchHandle, folder_id: &str, path: &str, resolved: Option<Hash>) -> Result<(), String> {
    let me = dispatch.local_peer_id();
    let prefix = person_files::folder_prefix(&me, folder_id);
    let result = dispatch
        .execute(
            "system/revision".into(),
            "resolve".into(),
            entity_sdk::revision::build_resolve_params(prefix.clone(), path.to_string(), resolved),
            Default::default(),
        )
        .await?;
    if result.status >= 400 {
        return Err(format!("resolve refused: status {}", result.status));
    }
    let committed = dispatch
        .execute(
            "system/revision".into(),
            "commit".into(),
            entity_sdk::revision::build_prefix_params("system/revision/commit-params", prefix),
            Default::default(),
        )
        .await?;
    if committed.status >= 400 {
        return Err(format!("the choice was made but not recorded: commit status {}", committed.status));
    }
    Ok(())
}

#[cfg(test)]
mod syncing_watch_tests {
    use super::*;
    use crate::adapters::entity::window_watch::WindowWatch;

    /// The start AND the end of a sync each mark a watching window — the end is
    /// the one that was missing (a stale *Syncing…*). A closed window's flag is
    /// dropped rather than kept for good.
    #[test]
    fn a_sync_starting_and_ending_marks_the_watching_window() {
        let watch = WindowWatch::new();
        assert!(watch.take_dirty(), "a new watch starts dirty");
        watch_syncing(watch.flag());

        assert!(set_running("f-watch", true));
        assert!(watch.take_dirty(), "the start did not mark the window");
        assert!(!set_running("f-watch", true), "a second start of one folder must be refused");
        assert!(!watch.take_dirty(), "a refused start changed nothing, so it must not mark");
        assert!(set_running("f-watch", false));
        assert!(watch.take_dirty(), "the END did not mark the window: Syncing… would stay");

        drop(watch);
        set_running("f-watch", true);
        set_running("f-watch", false);
        assert_eq!(RUNNING_WATCHERS.with(|w| w.borrow().len()), 0, "a closed window's flag was kept");
    }
}

#[cfg(test)]
mod two_peer_tests {
    use super::*;
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::adapters::entity::peers::Peers;
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_762_300_000_000;

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    async fn bytes_here(dispatch: &DispatchHandle, peers: &Peers, me: &str, folder: &str, rel: &str) -> Option<Vec<u8>> {
        let listing = person_files::read_folder(peers, me, folder);
        let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
        person_files::read_bytes(dispatch, folder, &record).await.ok()
    }

    fn names(peers: &Peers, me: &str, folder: &str) -> Vec<String> {
        person_files::read_folder(peers, me, folder).files.into_iter().map(|f| f.rel).collect()
    }

    /// ⭐⭐⭐ **`B-123`'s table, natively, in one road** — keep, edit, a
    /// mid-file edit, delete, an edit on both, the person's pick, the owner away.
    ///
    /// One test rather than six because each row's precondition is the
    /// previous row's end state, which is also how a person meets them.
    #[tokio::test]
    async fn a_kept_folder_follows_edits_and_deletes_and_asks_about_a_conflict() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Holiday").await.expect("a folder");
        // *Let me choose*: this test is about a conflict, which DRAFT 6's default never makes.
        person_files::set_merge_rule(&dispatch_a, &made.id, Some(person_files::MergeRule::choose())).await.expect("rule");
        let big = noise(4_500_000, 7);
        for (rel, bytes) in [("notes.md", b"the notes".to_vec()), ("trip/photo.bin", b"PHOTO".to_vec()), ("big.bin", big.clone())] {
            person_files::place_bytes(&dispatch_a, &made.id, rel, &bytes, None, None, None).await.expect("placed");
        }

        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        // ⭐ Shared as a LIVE VIEW first, and connected under that grant — then
        // the owner allows syncing. That is the order a person meets it in, and
        // it is what makes the renew inside `sync` load-bearing: the
        // connection's grant has no `revision:fetch` until it is renewed.
        let share = crate::domain::share::Share::folder(
            &pid_a,
            &made.id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)],
            NOW,
        );
        let mut reconcile = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share encodes");
        for _ in 0..4 {
            if reconcile.sync_awaited(&owner).await.wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_b)) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        tokio::time::timeout(Duration::from_secs(2), follower.connect_peer(&pid_b, format!("memory://{pid_a}")))
            .await
            .expect("connect timed out")
            .expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        crate::domain::share::publish_share(&writer_a, &pid_a, &share.with_versions(true)).expect("share encodes");
        for _ in 0..4 {
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            reconcile.sync_awaited(&owner).await;
        }
        let renew = || follower.renew_peer(&pid_b, &pid_a);

        // ── A live view is refused before anything is written.
        let live = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Holiday".into(), versions: false, copy_of: None, unsettled: false };
        assert_eq!(keep(&dispatch_b, &live).await, Err(KeepRefused::LiveViewOnly));
        assert!(list_kept(&follower, &pid_b).is_empty(), "a refused keep wrote a record");

        // ── 1. Keep it.
        let shared = SharedFolder { versions: true, ..live };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");
        assert_ne!(ours, made.id, "B-114: no `mine` record exists, so the folder gets a NEW id");
        let kept = list_kept(&follower, &pid_b);
        assert_eq!(kept, vec![(ours.clone(), Kept { from: pid_a.clone(), folder: made.id.clone() })]);
        assert_eq!(kept_as(&kept, &pid_a, &made.id), Some(ours.clone()));
        let k = kept[0].1.clone();

        let unrenewed = sync(&dispatch_b, &ours, &k, async { Err::<String, String>("not renewing".into()) }).await;
        assert!(
            matches!(unrenewed.pull, PullOutcome::Refused(_)),
            "a pull under the live-view grant was not refused, so this road no longer proves the renew: {:?}",
            unrenewed.pull
        );
        assert!(!unrenewed.kept(), "nothing came over, so nothing may be called kept");
        assert!(
            !Status::after(&unrenewed, None).kept,
            "a folder nothing ever reached was recorded as kept — zero files is not every file"
        );
        let first = sync(&dispatch_b, &ours, &k, renew()).await;
        eprintln!("[keep] first sync = {first:?}");
        assert!(first.current(), "the first pull did not land: {:?}", first.pull);
        assert!(first.kept(), "the first sync is not kept: missing {:?}", first.missing);
        assert_eq!(names(&follower, &pid_b, &ours), ["big.bin", "notes.md", "trip/photo.bin"]);
        assert_eq!(first.fetched_chunks, first.chunks, "nothing was here, so every chunk came over");
        assert_eq!(bytes_here(&dispatch_b, &follower, &pid_b, &ours, "big.bin").await, Some(big.clone()));
        let label = person_files::list_folders(&follower, &pid_b).into_iter().find(|f| f.id == ours).and_then(|f| f.label);
        assert_eq!(label.as_deref(), Some("Holiday"));

        // ── 2. Nothing changed: a second sync moves no chunk.
        let again = sync(&dispatch_b, &ours, &k, renew()).await;
        assert!(again.kept() && again.current(), "{again:?}");
        assert_eq!(again.fetched_chunks, 0, "an unchanged folder re-sent {} chunk(s)", again.fetched_chunks);

        // ── 3. Edit on A: a 7-byte insert in the middle of the big file.
        let mut edited = big.clone();
        edited.splice(2_000_000..2_000_000, *b"INSERT!");
        let bound = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "big.bin").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "big.bin", &edited, None, None, bound.as_ref()).await.expect("edit");
        let after_edit = sync(&dispatch_b, &ours, &k, renew()).await;
        eprintln!("[keep] after a mid-file edit: fetched {} of {} chunk(s)", after_edit.fetched_chunks, after_edit.chunks);
        assert!(after_edit.kept() && after_edit.current(), "{after_edit:?}");
        assert_eq!(bytes_here(&dispatch_b, &follower, &pid_b, &ours, "big.bin").await, Some(edited));
        assert!(
            (1..=2).contains(&after_edit.fetched_chunks),
            "a 7-byte insert moved {} chunk(s); FastCDC should re-cut at most two",
            after_edit.fetched_chunks
        );

        // ── 4. Delete on A travels.
        writer_a.remove(person_files::file_path(&pid_a, &made.id, "trip/photo.bin"));
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        let after_delete = sync(&dispatch_b, &ours, &k, renew()).await;
        eprintln!("[keep] after delete = {:?}", after_delete.pull);
        assert!(after_delete.current(), "{after_delete:?}");
        assert_eq!(names(&follower, &pid_b, &ours), ["big.bin", "notes.md"], "the delete did not travel");

        // ── 5. Both edit notes.md while apart: two versions, the person picks.
        let ours_bound = person_files::read_folder(&follower, &pid_b, &ours).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_b, &ours, "notes.md", b"B's edit", None, None, ours_bound.as_ref()).await.expect("B edits");
        let theirs_bound = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"A's edit", None, None, theirs_bound.as_ref()).await.expect("A edits");
        let both = sync(&dispatch_b, &ours, &k, renew()).await;
        eprintln!("[keep] both edited = {both:?}");
        assert_eq!(both.conflicts, ["notes.md"], "an edit on both sides did not surface: {:?}", both.pull);
        // ⚠ Which edit is AT the path while the conflict is open is the
        // deterministic merge order's (§2.2: the lower version's), not ours —
        // so this asserts the record, never the bytes there (`B-135` §4).
        let open = conflicts(&follower, &pid_b, &ours);
        assert_eq!(open.len(), 1, "the engine's conflict entry was not found where it was written: {open:?}");
        assert!(open[0].ours.is_some() && open[0].theirs.is_some() && open[0].ours != open[0].theirs);

        resolve(&dispatch_b, &ours, &k, &open[0], Side::Theirs, "conflict copy").await.expect("resolve");
        assert!(conflicts(&follower, &pid_b, &ours).is_empty(), "the conflict outlived the person's choice");
        assert_eq!(
            bytes_here(&dispatch_b, &follower, &pid_b, &ours, "notes.md").await.as_deref(),
            Some(b"A's edit".as_slice())
        );
        let settled = sync(&dispatch_b, &ours, &k, renew()).await;
        eprintln!("[keep] after resolve = {:?}", settled.pull);
        assert!(settled.conflicts.is_empty(), "the next sync re-raised a settled conflict: {settled:?}");
        assert_eq!(
            bytes_here(&dispatch_b, &follower, &pid_b, &ours, "notes.md").await.as_deref(),
            Some(b"A's edit".as_slice())
        );

        // ── 6. A goes away: the folder still opens, and is kept, not current.
        let (_, before) = sync_once(&dispatch_b, &ours, &k, renew()).await.expect("not already running");
        assert!(before.kept && before.current && before.landed, "{before:?}");
        h_a.abort();
        let _ = h_a.await;
        drop(owner);
        let (away, status) = sync_once(&dispatch_b, &ours, &k, renew()).await.expect("not already running");
        eprintln!("[keep] owner away = {:?}", away.pull);
        assert!(!away.current() && !away.kept(), "a refused pull reported this folder current: {:?}", away.pull);
        assert!(away.all_held(), "with the owner away the bytes stopped being here: {:?}", away.missing);
        assert!(status.kept && !status.current, "kept-not-current was not recorded: {status:?}");
        assert_eq!(super::status(&follower, &pid_b, &ours), Some(status), "the recorded status is not what was read back");
        assert_eq!(away.fetched_chunks, 0);
        assert!(bytes_here(&dispatch_b, &follower, &pid_b, &ours, "big.bin").await.is_some());
        h_b.abort();
    }

    /// ⛔ `B-135` §4: the merge's `local` is the lower VERSION's side, so
    /// *keep mine* read off it kept the other peer's edit in 4 of 8 rounds.
    /// Content varies per round so both orders occur.
    #[tokio::test]
    async fn keep_mine_keeps_mine_whichever_side_the_merge_order_put_at_the_path() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "P").await.expect("a folder");
        // *Let me choose*: this test is about a conflict, which DRAFT 6's default never makes.
        person_files::set_merge_rule(&dispatch_a, &made.id, Some(person_files::MergeRule::choose())).await.expect("rule");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"base", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "P", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW).with_versions(true);
        let mut reconcile = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share encodes");
        for _ in 0..4 { reconcile.sync_awaited(&owner).await; crate::adapters::entity::dispatch_handle::delay_ms(20).await; }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let renew = || follower.renew_peer(&pid_b, &pid_a);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "P".into(), versions: true, copy_of: None, unsettled: false };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");
        let k = list_kept(&follower, &pid_b)[0].1.clone();
        assert!(sync(&dispatch_b, &ours, &k, renew()).await.current());
        let path_b = person_files::file_path(&pid_b, &ours, "notes.md");
        let (mut held_own, mut labelled_own, mut kept_own) = (0, 0, 0);
        for round in 0..8u32 {
            let bound_b = person_files::read_folder(&follower, &pid_b, &ours).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
            let b_bytes = format!("B round {round}");
            person_files::place_bytes(&dispatch_b, &ours, "notes.md", b_bytes.as_bytes(), None, None, bound_b.as_ref()).await.expect("B edits");
            let b_hash = follower.get_entity(&pid_b, &path_b).expect("B bound").content_hash;
            let bound_a = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
            person_files::place_bytes(&dispatch_a, &made.id, "notes.md", format!("A round {round}").as_bytes(), None, None, bound_a.as_ref()).await.expect("A edits");
            let r = sync(&dispatch_b, &ours, &k, renew()).await;
            assert_eq!(r.conflicts, ["notes.md"], "round {round}: {:?}", r.pull);
            let at_path = bytes_here(&dispatch_b, &follower, &pid_b, &ours, "notes.md").await;
            let open = conflicts(&follower, &pid_b, &ours);
            let held = at_path.as_deref() == Some(b_bytes.as_bytes());
            let labelled = open[0].ours == Some(b_hash);
            // Compare reads both by hash, whichever one the merge left at the path.
            let a_bytes = format!("A round {round}");
            let cmp = compare(&dispatch_b, &k, &open[0]).await.expect("compare");
            assert_eq!(cmp.mine.as_ref().and_then(|v| v.text.as_deref()), Some(b_bytes.as_str()), "round {round}");
            assert_eq!(cmp.theirs.as_ref().and_then(|v| v.text.as_deref()), Some(a_bytes.as_str()), "round {round}");
            assert_eq!(
                cmp.diff,
                Some(vec![
                    crate::base::line_diff::Row::Line(crate::base::line_diff::Line::Theirs(a_bytes.clone())),
                    crate::base::line_diff::Row::Line(crate::base::line_diff::Line::Mine(b_bytes.clone())),
                ])
            );
            // Odd rounds keep BOTH: ours at the path, theirs beside it, extension last.
            let side = if round % 2 == 1 { Side::Both } else { Side::Ours };
            let copy = resolve(&dispatch_b, &ours, &k, &open[0], side, "conflict copy").await.expect("resolve");
            if side == Side::Both {
                let n = round / 2 + 1;
                let want = if n == 1 { "notes (conflict copy).md".to_string() } else { format!("notes (conflict copy {n}).md") };
                assert_eq!(copy.as_deref(), Some(want.as_str()), "round {round}");
                assert_eq!(bytes_here(&dispatch_b, &follower, &pid_b, &ours, &want).await.as_deref(), Some(a_bytes.as_bytes()));
            } else {
                assert_eq!(copy, None);
            }
            let after = bytes_here(&dispatch_b, &follower, &pid_b, &ours, "notes.md").await;
            let kept_mine = after.as_deref() == Some(b_bytes.as_bytes());
            assert!(labelled, "round {round}: the conflict named the other peer's edit as ours");
            assert!(kept_mine, "round {round}: keep mine kept the other peer's version");
            held_own += held as u32; labelled_own += labelled as u32; kept_own += kept_mine as u32;
        }
        // The rounds must cover BOTH orders, or this proves nothing about the
        // swap: measured 4 of 8 with the other side at the path.
        assert!(held_own > 0 && held_own < 8, "every round put one side at the path ({held_own}/8) — the swap was not exercised");
        assert_eq!((labelled_own, kept_own), (8, 8));
    }

    /// ⭐⭐⭐ **Two-way: B keeps A's folder, A follows B's copy back, and an
    /// edit on either side reaches the other — and then it settles.**
    ///
    /// The road is the product's, not wired by hand: B's [`keep`] shares the
    /// copy back with `copy_of`, and A's [`discover_follow_backs`] decides from
    /// A's own share whether to follow it.
    #[tokio::test]
    async fn a_kept_folder_syncs_both_ways_and_settles() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        // *Let me choose*: the hold and the conflict below need it since DRAFT 6.
        person_files::set_merge_rule(&dispatch_a, &made.id, Some(person_files::MergeRule::choose())).await.expect("rule");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");

        // ⚠ A dials B too, and BEFORE B keeps — so A's connection grant from B
        // predates B's share-back, which is the order the browsers meet it in
        // and what makes discovery's renew load-bearing (without it: nothing
        // found). Dialled at all because on the memory transport the ACCEPTING
        // side's app-level reads (`system/tree` list) do not reuse the inbound
        // connection — "no transport profile for peer" — while the kernel's own
        // `revision:pull` does (measured 2026-11-11). The two-browser leg is
        // the gate for the accepting side over WebRTC.
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");

        // ── B keeps it. That alone shares B's copy back, claiming what it is.
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, copy_of: None, unsettled: false };
        let fb = keep(&dispatch_b, &shared).await.expect("kept");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b);
        assert!(
            back.iter().any(|s| s.versions
                && s.grantees() == [pid_a.as_str()]
                && s.copy_of == Some(crate::domain::share::CopyOf { peer: pid_a.clone(), folder: made.id.clone() })),
            "keeping did not share the copy back to its owner: {back:?}"
        );
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = Kept { from: pid_a.clone(), folder: made.id.clone() };
        let first = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(first.kept(), "{first:?}");

        // ── A discovers the copy, on its own consent, and records the follow.
        let own_a = crate::domain::share::read_own_shares(&owner, &pid_a);
        let ask = |owner: &Peers| {
            follow_back_audience(&own_a).into_iter().map(|p| { let r = owner.renew_peer(&pid_a, &p); (p, r) }).collect::<Vec<_>>()
        };
        let found = discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await;
        let k_a = Kept { from: pid_b.clone(), folder: fb.clone() };
        assert_eq!(found, vec![(made.id.clone(), k_a.clone())], "A did not find B's copy of its folder");
        assert_eq!(list_kept(&owner, &pid_a), vec![(made.id.clone(), k_a.clone())]);
        assert!(
            discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await.is_empty(),
            "a second discovery re-recorded a follow that is already there"
        );

        // ── B edits → A.
        let bound = person_files::read_folder(&follower, &pid_b, &fb).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_b, &fb, "notes.md", b"v2 from B", None, None, bound.as_ref()).await.expect("B edits");
        let a_pull = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(a_pull.kept(), "{a_pull:?}");
        assert_eq!(bytes_here(&dispatch_a, &owner, &pid_a, &made.id, "notes.md").await.as_deref(), Some(b"v2 from B".as_slice()), "B's edit did not reach A");

        // ── It settles: no side keeps finding work in the other.
        for round in 0..2 {
            let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
            let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
            assert!(
                matches!(sb.pull, PullOutcome::NothingToBringOver { .. }) && matches!(sa.pull, PullOutcome::NothingToBringOver { .. }),
                "round {round} did not settle: B<-A {:?} | A<-B {:?}",
                sb.pull,
                sa.pull
            );
        }

        // ── A edits → B, and a delete on B → A.
        let bound = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v3 from A", None, None, bound.as_ref()).await.expect("A edits");
        person_files::place_bytes(&dispatch_b, &fb, "todo.md", b"from B", None, None, None).await.expect("B adds");
        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sb.kept() && sa.kept(), "B<-A {sb:?} | A<-B {sa:?}");
        assert_eq!(bytes_here(&dispatch_b, &follower, &pid_b, &fb, "notes.md").await.as_deref(), Some(b"v3 from A".as_slice()));
        assert_eq!(names(&owner, &pid_a, &made.id), ["notes.md", "todo.md"], "B's new file did not reach A");
        let writer_b = follower.writer_handle_for(&pid_b).expect("writer");
        writer_b.remove(person_files::file_path(&pid_b, &fb, "todo.md"));
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.current(), "{sa:?}");
        assert_eq!(names(&owner, &pid_a, &made.id), ["notes.md"], "B's delete did not reach A");

        // ── ⭐ Both edit notes.md apart; B keeps BOTH (`B-136`). A, following B
        // back, ends with both edits under two names — nothing overwritten, and
        // no conflict A was never told about.
        let bound_a = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        let bound_b = person_files::read_folder(&follower, &pid_b, &fb).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v4 from A", None, None, bound_a.as_ref()).await.expect("A edits");
        person_files::place_bytes(&dispatch_b, &fb, "notes.md", b"v4 from B", None, None, bound_b.as_ref()).await.expect("B edits");
        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert_eq!(sb.conflicts, ["notes.md"], "{:?}", sb.pull);
        let open = conflicts(&follower, &pid_b, &fb);
        // ⭐ B-136 §3: while B's conflict is open, B's share says so and A's
        // follow-back HOLDS — A keeps its own edit, and is told why.
        let back = crate::domain::share::read_own_shares(&follower, &pid_b).into_iter().find(|s| s.copy_of.is_some()).expect("share-back");
        assert!(back.unsettled, "B has a conflict open and its share-back does not say so");
        let held = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(matches!(held.pull, PullOutcome::Held(_)), "A pulled B's unsettled head: {:?}", held.pull);
        assert_eq!(bytes_here(&dispatch_a, &owner, &pid_a, &made.id, "notes.md").await.as_deref(), Some(b"v4 from A".as_slice()));
        let st = Status::after(&held, None);
        assert!(st.waiting && !st.current, "{st:?}");
        // ⭐ B-136 §5: the person's escape. *Take theirs anyway* pulls past the
        // mark once — A lands on B's merge — and the next plain sync holds again.
        let taken = sync_with(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b), Hold::TakeAnyway).await;
        assert!(taken.current(), "take-anyway did not pull B's head: {:?}", taken.pull);
        let again = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(matches!(again.pull, PullOutcome::Held(_)), "take-anyway outlived its one sync: {:?}", again.pull);
        let copy = resolve(&dispatch_b, &fb, &k_b, &open[0], Side::Both, "conflict copy").await.expect("keep both");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b).into_iter().find(|s| s.copy_of.is_some()).expect("share-back");
        assert!(!back.unsettled, "B settled and its share-back still says unsettled");
        assert_eq!(copy.as_deref(), Some("notes (conflict copy).md"));
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.kept() && sa.conflicts.is_empty(), "{sa:?}");
        for (peers, me, dispatch, folder) in [(&owner, &pid_a, &dispatch_a, &made.id), (&follower, &pid_b, &dispatch_b, &fb)] {
            assert_eq!(names(peers, me, folder), ["notes (conflict copy).md", "notes.md"]);
            assert_eq!(bytes_here(dispatch, peers, me, folder, "notes.md").await.as_deref(), Some(b"v4 from B".as_slice()));
            assert_eq!(bytes_here(dispatch, peers, me, folder, "notes (conflict copy).md").await.as_deref(), Some(b"v4 from A".as_slice()));
        }
        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(sb.conflicts.is_empty() && sb.kept(), "keeping both did not settle: {sb:?}");

        // ── A stops syncing: a tombstone, and discovery does not undo it.
        stop_keeping(&writer_a, &pid_a, &made.id);
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        assert!(list_kept(&owner, &pid_a).is_empty(), "a stopped folder is still listed as kept");
        assert!(
            discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await.is_empty(),
            "discovery started again a sync the person stopped"
        );
    }

    /// Two peers in two-way sync on one folder, set up by the product's road
    /// (the first half of [`a_kept_folder_syncs_both_ways_and_settles`]): A
    /// shares `Notes` with versions, B keeps it (sharing its copy back), and A
    /// discovers and follows the copy back.
    struct TwoWay {
        owner: Peers,
        follower: Peers,
        pid_a: String,
        pid_b: String,
        dispatch_a: DispatchHandle,
        dispatch_b: DispatchHandle,
        folder_a: String,
        folder_b: String,
        _hosts: (tokio::task::JoinHandle<()>, tokio::task::JoinHandle<()>),
    }

    async fn two_way() -> TwoWay {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, copy_of: None, unsettled: false };
        let fb = keep(&dispatch_b, &shared).await.expect("kept");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = Kept { from: pid_a.clone(), folder: made.id.clone() };
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        let own_a = crate::domain::share::read_own_shares(&owner, &pid_a);
        let ask = follow_back_audience(&own_a).into_iter().map(|p| { let r = owner.renew_peer(&pid_a, &p); (p, r) }).collect::<Vec<_>>();
        let found = discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask).await;
        assert_eq!(found.len(), 1, "A did not find B's copy of its folder");
        TwoWay { owner, follower, pid_a, pid_b, dispatch_a, dispatch_b, folder_a: made.id, folder_b: fb, _hosts: (h_a, h_b) }
    }

    /// ⛔ `B-153` H6: **a file another peer offers over the limit is refused on
    /// the way in, before a chunk moves** — kept (`hold_from`) or read through
    /// (`pull_in`). The owner's manifest declares one byte over the limit over a
    /// chunk it really holds: a walk that fetched it would have ingested it
    /// here, then failed on the sum; this one never asks for it.
    #[tokio::test]
    async fn a_file_over_the_limit_is_refused_on_the_way_in_before_a_chunk_moves() {
        let w = two_way().await;
        let raw = noise(4096, 0xb16);
        let real = person_files::place_bytes(&w.dispatch_a, &w.folder_a, "real.bin", &raw, None, None, None).await.expect("placed");
        let (_, chunks) = crate::domain::files::file_offer::chunk_bytes(&raw).unwrap();
        let chunk = chunks[0].content_hash;
        let big = crate::domain::files::file_offer::declared_manifest(crate::base::bytes::MAX_OFFER_BYTES + 1, &[chunk]);
        let ns_a = crate::domain::files::file_offer::namespace_resource_for(&w.pid_a, person_files::NAMESPACE);
        crate::domain::files::file_offer::ingest_batch(&w.dispatch_a, &ns_a, Some(&big), Vec::new()).await.unwrap();
        // The owner's record names it — the folder road serves only what a record
        // at the path names — and understates its size, so only the manifest tells.
        let record = FileRecord { content: big.content_hash, size: 1, media_type: None, modified_at: None };
        w.dispatch_a.put(person_files::file_path(&w.pid_a, &w.folder_a, "big.bin"), record.to_entity().unwrap()).await.unwrap();
        let writer_b = w.follower.writer_handle_for(&w.pid_b).unwrap();
        let _ = real;
        assert!(!writer_b.content_has(&chunk), "fixture: B does not hold the chunk yet");

        let path = person_files::file_path(&w.pid_a, &w.folder_a, "big.bin");
        let source = crate::domain::files::file_offer::Holder::File { peer: &w.pid_a, path: &path, blob: big.content_hash };
        let err = crate::domain::files::file_offer::hold_into(&w.dispatch_b, source, "", person_files::NAMESPACE, &big.content_hash)
            .await
            .expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "{err}");
        assert!(!writer_b.content_has(&chunk), "no chunk of it was kept");
        assert!(!writer_b.content_has(&big.content_hash), "and no manifest");

        let err = person_files::read_peer_file_bytes(&w.dispatch_b, &w.pid_a, &w.folder_a, "big.bin", &record).await.expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "a read-through refuses it too: {err}");

        // A record that states its size is refused before anything is asked:
        // its bytes are held nowhere, so a hold that asked would say *not held*.
        let (ghost, _) = crate::domain::files::file_offer::chunk_bytes(b"held by nobody").unwrap();
        let honest = FileRecord { content: ghost.content_hash, size: crate::base::bytes::MAX_OFFER_BYTES + 1, media_type: None, modified_at: None };
        let kept = Kept { from: w.pid_a.clone(), folder: w.folder_a.clone() };
        let err = hold(&w.dispatch_b, &kept, &w.folder_b, "ghost.bin", &honest).await.expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "{err}");
    }

    /// ⭐ **`hold`'s moved-on fallback, both ways** (`A-23b-1`). Our record
    /// says `draft.md` is version 1; the owner has since renamed version 1 to
    /// `renamed.md` and written version 2 at `draft.md`. Asked at `draft.md`
    /// for version 1, the owner answers *not held* (`missing`: that path serves
    /// only what it holds now), and `hold` must find version 1 at the owner's
    /// other path and read it through that one. ⛔ The control: a version held
    /// at none of their paths stays refused, as not served.
    #[tokio::test]
    async fn a_version_the_owner_moved_to_another_path_is_held_through_that_path() {
        let w = two_way().await;
        let v1 = noise(3000, 0x5a1);
        let first = person_files::place_bytes(&w.dispatch_a, &w.folder_a, "draft.md", &v1, None, None, None).await.expect("v1");
        // The owner renames v1 and writes v2 where it was.
        person_files::place_bytes(&w.dispatch_a, &w.folder_a, "renamed.md", &v1, None, None, None).await.expect("renamed");
        let second = person_files::place_bytes(&w.dispatch_a, &w.folder_a, "draft.md", &noise(3000, 0x5a2), None, None, Some(&first))
            .await
            .expect("v2");
        assert_ne!(first.content, second.content, "fixture: two versions");
        let writer_b = w.follower.writer_handle_for(&w.pid_b).unwrap();
        assert!(!writer_b.content_has(&first.content), "fixture: B does not hold v1 yet");

        let kept = Kept { from: w.pid_a.clone(), folder: w.folder_a.clone() };
        // The direct ask is the premise: without it this measures nothing.
        let path = person_files::file_path(&w.pid_a, &w.folder_a, "draft.md");
        let direct = crate::domain::files::file_offer::Holder::File { peer: &w.pid_a, path: &path, blob: first.content };
        let why = crate::domain::files::file_offer::hold_into(&w.dispatch_b, direct, "", person_files::NAMESPACE, &first.content)
            .await
            .expect_err("premise: their draft.md no longer serves v1");
        assert!(crate::domain::files::file_offer::is_not_served(&why), "premise: answered as not held: {why}");

        hold(&w.dispatch_b, &kept, &w.folder_b, "draft.md", &first).await.expect("held through renamed.md");
        assert!(writer_b.content_has(&first.content), "v1's bytes are held here");

        // Control: a version none of their paths holds.
        let (ghost, _) = crate::domain::files::file_offer::chunk_bytes(&noise(3000, 0x5a3)).unwrap();
        let nowhere = FileRecord { content: ghost.content_hash, size: 3000, media_type: None, modified_at: None };
        let err = hold(&w.dispatch_b, &kept, &w.folder_b, "draft.md", &nowhere).await.expect_err("held nowhere");
        assert!(crate::domain::files::file_offer::is_not_served(&err), "refused as not served: {err}");
    }

    /// ⭐ `B-200` 3: **a sync of a folder already held here reads no bytes.**
    /// Before, every sync re-read every held chunk to decide it was held. The
    /// control: an edit on the owner's side costs that one file's chunks, not the
    /// folder's.
    #[tokio::test]
    async fn a_second_sync_of_a_held_folder_reads_no_bytes_and_an_edit_reads_only_its_own() {
        use crate::domain::files::file_offer::fetched_so_far;
        let w = two_way().await;
        for i in 0..3u32 {
            person_files::place_bytes(&w.dispatch_a, &w.folder_a, &format!("f{i}.bin"), &noise(600_000, 0xb200 + i), None, None, None)
                .await
                .expect("placed");
        }
        let k = Kept { from: w.pid_a.clone(), folder: w.folder_a.clone() };
        let renew = || w.follower.renew_peer(&w.pid_b, &w.pid_a);
        let first = sync(&w.dispatch_b, &w.folder_b, &k, renew()).await;
        assert!(first.kept() && first.files == 4, "fixture: all four held: {first:?}");

        let before = fetched_so_far();
        let second = sync(&w.dispatch_b, &w.folder_b, &k, renew()).await;
        let asked = fetched_so_far() - before;
        assert!(second.kept(), "{second:?}");
        assert_eq!(second.chunks, first.chunks, "the held files' chunk counts were not carried");
        assert_eq!(asked, 0, "a sync with nothing new asked for {asked} hashes");

        let edited = person_files::place_bytes(&w.dispatch_a, &w.folder_a, "f0.bin", &noise(600_000, 0xb2ff), None, None, None)
            .await
            .expect("edited");
        let third = sync(&w.dispatch_b, &w.folder_b, &k, renew()).await;
        assert!(third.kept(), "{third:?}");
        let asked = fetched_so_far() - before;
        let (_, chunks) = crate::domain::files::file_offer::chunk_bytes(&noise(600_000, 0xb2ff)).unwrap();
        let _ = edited;
        // Its manifest and its chunks, each asked here and then there.
        assert_eq!(asked, 2 * (chunks.len() + 1), "an edit to one file cost {asked} hashes, not its own walk");
        assert!(bytes_here(&w.dispatch_b, &w.follower, &w.pid_b, &w.folder_b, "f0.bin").await.is_some());
    }

    /// ⭐ `B-200` 2: **with the holder away, one file pays the establish ladder,
    /// not every unheld file.** The records arrive, the owner goes, and four
    /// files' bytes are not here: the first ask gives up for want of a path, and
    /// the rest are checked here only. What was held before stays held.
    #[tokio::test]
    async fn with_the_holder_away_one_file_pays_the_ladder_and_the_rest_are_not_asked() {
        let w = two_way().await;
        for i in 0..4u32 {
            person_files::place_bytes(&w.dispatch_a, &w.folder_a, &format!("u{i}.bin"), &noise(2_000, 0xa7 + i), None, None, None)
                .await
                .expect("placed");
        }
        let k = Kept { from: w.pid_a.clone(), folder: w.folder_a.clone() };
        let (rule, _) = agreed_rule(&w.dispatch_b, &w.folder_b, &k).await;
        // The records only, as a pull lands them, and then the owner goes.
        let pulled = person_files::pull_folder(&w.dispatch_b, &w.pid_a, &w.folder_a, &w.folder_b, &rule).await;
        assert!(matches!(pulled, PullOutcome::Merged { .. }), "fixture: the records came over: {pulled:?}");
        let TwoWay { owner, _hosts: (h_a, _h_b), dispatch_b, folder_b, follower, pid_b, pid_a, .. } = w;
        h_a.abort();
        let _ = h_a.await;
        drop(owner);

        let started = std::time::Instant::now();
        let away = sync(&dispatch_b, &folder_b, &k, follower.renew_peer(&pid_b, &pid_a)).await;
        let took = started.elapsed();
        eprintln!("[away] {took:?} {:?}", away.missing);
        assert_eq!(away.files, 5, "{away:?}");
        assert_eq!(away.held, 1, "notes.md was held before the owner went: {away:?}");
        let (asked, not_asked): (Vec<_>, Vec<_>) = away.missing.iter().partition(|(_, why)| !why.starts_with("not asked"));
        assert_eq!(asked.len(), 1, "more than one file asked an absent holder: {:?}", away.missing);
        assert!(crate::adapters::entity::remote_read::is_unreachable(&asked[0].1), "the one ask gave up for a path: {}", asked[0].1);
        assert_eq!(not_asked.len(), 3, "{:?}", away.missing);
        assert!(took < Duration::from_secs(25), "one ladder is ~10 s; four would be ~40 s: {took:?}");
    }

    /// A real wall clock natively (`person_files::now_ms` is 0 off the browser).
    fn clock_ms() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_millis() as f64
    }

    /// One frame of the background job on one peer, with a real clock: plan,
    /// and run what is due to the end (the browser spawns it instead).
    async fn frame(ks: &mut KeptSync, peers: &Peers) {
        if let Some(job) = ks.plan(peers, clock_ms()) {
            tokio::time::timeout(Duration::from_secs(20), job.run())
                .await
                .expect("one background job ran for 20 s — a step is waiting on something that never answers");
        }
    }

    /// Run both peers' background jobs until `done`, or `budget_ms`. The
    /// milliseconds it took, or `None` if the budget ran out.
    async fn frames_until<F, Fut>(w: &TwoWay, ks_a: &mut KeptSync, ks_b: &mut KeptSync, budget_ms: u64, mut done: F) -> Option<u64>
    where
        F: FnMut(&KeptSync, &KeptSync) -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        let t0 = clock_ms() as u64;
        loop {
            frame(ks_b, &w.follower).await;
            frame(ks_a, &w.owner).await;
            if done(ks_a, ks_b).await {
                return Some(clock_ms() as u64 - t0);
            }
            if clock_ms() as u64 - t0 > budget_ms {
                return None;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(25).await;
        }
    }

    /// Both background jobs past their first timer sync (so the next is ~30 s
    /// away), the doorbells held if they are on, and the echo of that first
    /// round settled.
    async fn past_the_first_timer_sync(w: &TwoWay, ks_a: &mut KeptSync, ks_b: &mut KeptSync, bells: usize) {
        let ready = frames_until(w, ks_a, ks_b, 15_000, |ks_a, ks_b| {
            let ok = ks_a.ringing() == bells
                && ks_b.ringing() == bells
                && ks_a.next_timer_sync_at() > clock_ms() + 20_000.0
                && ks_b.next_timer_sync_at() > clock_ms() + 20_000.0;
            async move { ok }
        })
        .await;
        assert!(ready.is_some(), "the background jobs never reached their first timer sync (bells held: A {} B {})", ks_a.ringing(), ks_b.ringing());
        frames_until(w, ks_a, ks_b, 1_500, |_, _| async { false }).await;
    }

    /// How long a WINDOW is: well under the 30 s timer, so an arrival inside it
    /// cannot have been the timer (asserted as well, off `next_timer_sync_at`).
    const WINDOW_MS: u64 = 8_000;

    /// ⭐ **`B-152`: the follower's FIRST edit after keeping reaches the owner in
    /// seconds** — the gap the two-browser run measured (B saved 24.7 s before
    /// A's bell on B existed). [`two_way`] cannot show it: it discovers the
    /// follow-back by hand before any background job runs. Here A's job is
    /// already past its first timer sync (the next ≥ 20 s away) when B keeps,
    /// and B edits as soon as its own bell is held. Arrives only if B's subscribe
    /// on A brings A's follow-back discovery forward ([`subscribers_prefix`]).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_first_edit_right_after_keeping_reaches_the_owner_in_seconds() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");

        // A's background job runs alone until its next timer sync is far off.
        let mut ks_a = KeptSync::new(&owner, &pid_a);
        let t0 = clock_ms();
        while ks_a.next_timer_sync_at() < clock_ms() + 20_000.0 {
            frame(&mut ks_a, &owner).await;
            assert!(clock_ms() - t0 < 15_000.0, "A's job never reached its first timer sync");
            crate::adapters::entity::dispatch_handle::delay_ms(25).await;
        }

        // B keeps (and shares its copy back), syncs it, and holds its bell on A.
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, copy_of: None, unsettled: false };
        let folder_b = keep(&dispatch_b, &shared).await.expect("kept");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let mut ks_b = KeptSync::new(&follower, &pid_b);
        let t1 = clock_ms();
        while ks_b.ringing() < 1 {
            frame(&mut ks_b, &follower).await;
            assert!(clock_ms() - t1 < 15_000.0, "B never held its doorbell on A");
            crate::adapters::entity::dispatch_handle::delay_ms(25).await;
        }
        let timer_a = ks_a.next_timer_sync_at();

        // B's first edit, at once.
        let bound = person_files::read_folder(&follower, &pid_b, &folder_b).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_b, &folder_b, "notes.md", b"v2 from B", None, None, bound.as_ref()).await.expect("B edits");
        let w = TwoWay { owner, follower, pid_a, pid_b, dispatch_a, dispatch_b, folder_a: made.id, folder_b, _hosts: (h_a, h_b) };
        let b_to_a = frames_until(&w, &mut ks_a, &mut ks_b, 12_000, |_, _| async {
            bytes_here(&w.dispatch_a, &w.owner, &w.pid_a, &w.folder_a, "notes.md").await.as_deref() == Some(b"v2 from B".as_slice())
        })
        .await;
        eprintln!("B-152 first edit after keeping: B->A {b_to_a:?} ms (A's timer was due at +{:.0} ms)", timer_a - clock_ms());
        assert!(
            b_to_a.is_some(),
            "B's first edit after keeping did not reach A inside 12 s — A found B's copy only on its 30 s timer"
        );
    }

    /// ⭐⭐⭐ **`B-152` item 1 — the doorbell: an edit on either side is synced in
    /// seconds, not on the 30 s timer**, by the background job itself
    /// ([`KeptSync::plan`] → [`SyncJob::run`]), both ways; and the bell is
    /// dropped when the person stops syncing.
    ///
    /// The control arm is [`without_the_doorbell_an_edit_waits_for_the_timer`]:
    /// the same road with the doorbell off does not deliver inside the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_doorbell_brings_an_edit_over_in_seconds_both_ways() {
        let w = two_way().await;
        let mut ks_a = KeptSync::new(&w.owner, &w.pid_a);
        let mut ks_b = KeptSync::new(&w.follower, &w.pid_b);
        past_the_first_timer_sync(&w, &mut ks_a, &mut ks_b, 1).await;
        let (timer_a, timer_b) = (ks_a.next_timer_sync_at(), ks_b.next_timer_sync_at());

        // ── A edits → B, with no sync called by the test.
        let bound = person_files::read_folder(&w.owner, &w.pid_a, &w.folder_a).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&w.dispatch_a, &w.folder_a, "notes.md", b"v2 from A", None, None, bound.as_ref()).await.expect("A edits");
        let a_to_b = frames_until(&w, &mut ks_a, &mut ks_b, WINDOW_MS, |_, _| async {
            bytes_here(&w.dispatch_b, &w.follower, &w.pid_b, &w.folder_b, "notes.md").await.as_deref() == Some(b"v2 from A".as_slice())
        })
        .await;

        // ── B edits → A.
        let bound = person_files::read_folder(&w.follower, &w.pid_b, &w.folder_b).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&w.dispatch_b, &w.folder_b, "notes.md", b"v3 from B", None, None, bound.as_ref()).await.expect("B edits");
        let b_to_a = frames_until(&w, &mut ks_a, &mut ks_b, WINDOW_MS, |_, _| async {
            bytes_here(&w.dispatch_a, &w.owner, &w.pid_a, &w.folder_a, "notes.md").await.as_deref() == Some(b"v3 from B".as_slice())
        })
        .await;
        eprintln!("B-152 doorbell: A->B {a_to_b:?} ms, B->A {b_to_a:?} ms (window {WINDOW_MS} ms, timer 30000 ms)");
        assert!(a_to_b.is_some(), "A's edit did not reach B inside {WINDOW_MS} ms — the doorbell did not ring");
        assert!(b_to_a.is_some(), "B's edit did not reach A inside {WINDOW_MS} ms — the follow-back's doorbell did not ring");
        assert_eq!(
            (ks_a.next_timer_sync_at(), ks_b.next_timer_sync_at()),
            (timer_a, timer_b),
            "a timer sync ran inside the window, so the arrival is not the doorbell's"
        );

        // ── It settles: the doorbell syncs' own writes ring the other side,
        // whose sync then finds nothing, and the ringing stops.
        frames_until(&w, &mut ks_a, &mut ks_b, 3_000, |_, _| async { false }).await;
        for (peers, me, folder) in [(&w.owner, &w.pid_a, &w.folder_a), (&w.follower, &w.pid_b, &w.folder_b)] {
            assert_eq!(names(peers, me, folder), ["notes.md"], "the two sides did not settle on one file");
        }
        assert!(!is_syncing(&w.folder_a) && !is_syncing(&w.folder_b));
        let quiet = frames_until(&w, &mut ks_a, &mut ks_b, 2_000, |_, _| async {
            is_syncing(&w.folder_a) || is_syncing(&w.folder_b)
        })
        .await;
        assert!(quiet.is_none(), "the doorbells kept ringing each other after the edits settled");

        // ── B stops syncing: its bell goes (and A's on B stays its own business).
        let writer_b = w.follower.writer_handle_for(&w.pid_b).expect("writer");
        stop_keeping(&writer_b, &w.pid_b, &w.folder_b);
        let dropped = frames_until(&w, &mut ks_a, &mut ks_b, 6_000, |_, ks_b| {
            let gone = ks_b.ringing() == 0;
            async move { gone }
        })
        .await;
        assert!(dropped.is_some(), "B stopped syncing and still holds its doorbell on A");
    }

    /// The control arm of [`the_doorbell_brings_an_edit_over_in_seconds_both_ways`]:
    /// **the same road with the doorbell off** — the timer alone, which is what
    /// shipped before `B-152` — does not bring A's edit over inside the window.
    /// If this ever passes the doorbell test's window, that test measures
    /// something other than the doorbell.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn without_the_doorbell_an_edit_waits_for_the_timer() {
        let w = two_way().await;
        let mut ks_a = KeptSync::new(&w.owner, &w.pid_a).without_doorbell();
        let mut ks_b = KeptSync::new(&w.follower, &w.pid_b).without_doorbell();
        past_the_first_timer_sync(&w, &mut ks_a, &mut ks_b, 0).await;
        let bound = person_files::read_folder(&w.owner, &w.pid_a, &w.folder_a).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&w.dispatch_a, &w.folder_a, "notes.md", b"v2 from A", None, None, bound.as_ref()).await.expect("A edits");
        let a_to_b = frames_until(&w, &mut ks_a, &mut ks_b, WINDOW_MS, |_, _| async {
            bytes_here(&w.dispatch_b, &w.follower, &w.pid_b, &w.folder_b, "notes.md").await.as_deref() == Some(b"v2 from A".as_slice())
        })
        .await;
        assert_eq!(a_to_b, None, "without the doorbell A's edit still arrived inside {WINDOW_MS} ms");
    }

    /// ⭐⭐ **`B-136` §2 — a folder set to *keep both* keeps both, on both
    /// peers**, by F-13: the rule is the person's, written on one device's
    /// folder record; it travels with the next pull (under the DISAGREEMENT
    /// rule, because the two records differ that round); from then on an edit
    /// on both sides is two files, not a conflict. Also measures arch's Q6
    /// (`A-147`): after keep-both settles, do the two peers hold one head?
    #[tokio::test]
    async fn a_folder_set_to_keep_both_keeps_both_on_both_peers() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");

        // ⚠ A dials B too, and BEFORE B keeps — so A's connection grant from B
        // predates B's share-back, which is the order the browsers meet it in
        // and what makes discovery's renew load-bearing (without it: nothing
        // found). Dialled at all because on the memory transport the ACCEPTING
        // side's app-level reads (`system/tree` list) do not reuse the inbound
        // connection — "no transport profile for peer" — while the kernel's own
        // `revision:pull` does (measured 2026-11-11). The two-browser leg is
        // the gate for the accepting side over WebRTC.
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");

        // ── B keeps it. That alone shares B's copy back, claiming what it is.
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, copy_of: None, unsettled: false };
        let fb = keep(&dispatch_b, &shared).await.expect("kept");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b);
        assert!(
            back.iter().any(|s| s.versions
                && s.grantees() == [pid_a.as_str()]
                && s.copy_of == Some(crate::domain::share::CopyOf { peer: pid_a.clone(), folder: made.id.clone() })),
            "keeping did not share the copy back to its owner: {back:?}"
        );
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = Kept { from: pid_a.clone(), folder: made.id.clone() };
        let first = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(first.kept(), "{first:?}");

        // ── A discovers the copy, on its own consent, and records the follow.
        let own_a = crate::domain::share::read_own_shares(&owner, &pid_a);
        let ask = |owner: &Peers| {
            follow_back_audience(&own_a).into_iter().map(|p| { let r = owner.renew_peer(&pid_a, &p); (p, r) }).collect::<Vec<_>>()
        };
        let found = discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await;
        let k_a = Kept { from: pid_b.clone(), folder: fb.clone() };
        assert_eq!(found, vec![(made.id.clone(), k_a.clone())], "A did not find B's copy of its folder");
        assert_eq!(list_kept(&owner, &pid_a), vec![(made.id.clone(), k_a.clone())]);
        assert!(
            discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await.is_empty(),
            "a second discovery re-recorded a follow that is already there"
        );

        // ── A's person turns on keep-both. Only A's record says so.
        person_files::set_merge_rule(&dispatch_a, &made.id, Some(person_files::MergeRule::keep_both())).await.expect("rule set");
        let rule_on = |peers: &Peers, me: &str, folder: &str| {
            peers
                .get_entity(me, &person_files::folder_record_path(me, folder))
                .and_then(|e| person_files::Folder::from_entity(&e).ok())
                // The EXPLICIT record, so travel is visible: since DRAFT 6 an
                // absent rule already keeps both.
                .is_some_and(|f| f.merge == Some(person_files::MergeRule::keep_both()))
        };
        assert!(rule_on(&owner, &pid_a, &made.id) && !rule_on(&follower, &pid_b, &fb));
        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(sb.kept() && sb.conflicts.is_empty(), "the rule's own round: {sb:?}");
        assert!(rule_on(&follower, &pid_b, &fb), "the rule did not travel to B with the pull");
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.kept(), "{sa:?}");

        // ── Both edit notes.md while apart.
        let bound_a = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        let bound_b = person_files::read_folder(&follower, &pid_b, &fb).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"A's edit", None, None, bound_a.as_ref()).await.expect("A edits");
        person_files::place_bytes(&dispatch_b, &fb, "notes.md", b"B's edit", None, None, bound_b.as_ref()).await.expect("B edits");

        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(sb.conflicts.is_empty(), "keep-both still raised a conflict: {sb:?}");
        assert!(sb.kept(), "{sb:?}");
        let names_b = names(&follower, &pid_b, &fb);
        let copy = names_b.iter().find(|n| person_files::keep_both_original(n) == Some("notes.md")).cloned();
        assert!(names_b.contains(&"notes.md".to_string()) && copy.is_some(), "B does not hold both: {names_b:?}");
        let copy = copy.unwrap();
        let both_b = (
            bytes_here(&dispatch_b, &follower, &pid_b, &fb, "notes.md").await,
            bytes_here(&dispatch_b, &follower, &pid_b, &fb, &copy).await,
        );
        let mut got = vec![both_b.0.clone().unwrap_or_default(), both_b.1.clone().unwrap_or_default()];
        got.sort();
        assert_eq!(got, vec![b"A's edit".to_vec(), b"B's edit".to_vec()], "the two copies are not the two edits");

        // ── The follow-back brings both to A, and it settles.
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.conflicts.is_empty() && sa.kept(), "{sa:?}");
        assert_eq!(names(&owner, &pid_a, &made.id), names_b, "A and B do not list the same files");
        let mut settled = false;
        for _ in 0..3 {
            let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
            let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
            if matches!(sb.pull, PullOutcome::NothingToBringOver { .. }) && matches!(sa.pull, PullOutcome::NothingToBringOver { .. }) {
                settled = true;
                break;
            }
        }
        assert!(settled, "keep-both did not settle within three rounds");
        // Arch's Q6, measured rather than asserted: one head, or two?
        let (ha, hb) = (person_files::folder_head(&dispatch_a, &made.id).await, person_files::folder_head(&dispatch_b, &fb).await);
        eprintln!("[Q6] after keep-both settles: A head {ha:?}, B head {hb:?}, equal: {}", ha == hb);

        // ── The person on B keeps the OTHER version; the choice reaches A.
        let pairs = keep_both_pairs(&person_files::read_folder(&follower, &pid_b, &fb).files);
        assert_eq!(pairs, vec![("notes.md".to_string(), copy.clone())]);
        let copy_bytes = bytes_here(&dispatch_b, &follower, &pid_b, &fb, &copy).await.expect("copy bytes");
        let compared = compare_copies(&dispatch_b, &fb, "notes.md", &copy).await.expect("compare");
        assert!(compared.diff.is_some(), "two short texts should compare line by line");
        keep_one_copy(&dispatch_b, &fb, "notes.md", &copy, true).await.expect("keep the copy");
        assert_eq!(names(&follower, &pid_b, &fb), ["notes.md"]);
        assert_eq!(bytes_here(&dispatch_b, &follower, &pid_b, &fb, "notes.md").await, Some(copy_bytes.clone()));
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.conflicts.is_empty() && sa.kept(), "{sa:?}");
        assert_eq!(names(&owner, &pid_a, &made.id), ["notes.md"], "the choice did not reach A");
        assert_eq!(bytes_here(&dispatch_a, &owner, &pid_a, &made.id, "notes.md").await, Some(copy_bytes));
    }

    /// ⭐⭐ **`FILES-KEEP-BOTH` on DRAFT 6's DEFAULT** (arch `ROUTING-2026-11-13-h-…`
    /// §1, the falsifier we owe): no rule written anywhere, two devices each
    /// change one file while out of touch. After both pull, each holds the file
    /// and its kept copy with the same two content hashes, neither holds a
    /// conflict entity, and the two heads agree. Falsified: with
    /// `DEFAULT_STRATEGY = "three-way"` B's pull raises a conflict.
    #[tokio::test]
    async fn files_keep_both_holds_on_the_default_rule() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Default").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Default", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        // A dials B too, before B keeps — see `a_folder_set_to_keep_both_keeps_both_on_both_peers`.
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Default".into(), versions: true, copy_of: None, unsettled: false };
        let fb = keep(&dispatch_b, &shared).await.expect("kept");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = Kept { from: pid_a.clone(), folder: made.id.clone() };
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        let own_a = crate::domain::share::read_own_shares(&owner, &pid_a);
        let ask: Vec<_> = follow_back_audience(&own_a).into_iter().map(|p| { let r = owner.renew_peer(&pid_a, &p); (p, r) }).collect();
        discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask).await;
        let k_a = Kept { from: pid_b.clone(), folder: fb.clone() };
        let no_rule = |peers: &Peers, me: &str, folder: &str| {
            peers
                .get_entity(me, &person_files::folder_record_path(me, folder))
                .and_then(|e| person_files::Folder::from_entity(&e).ok())
                .is_some_and(|f| f.merge.is_none())
        };
        assert!(no_rule(&owner, &pid_a, &made.id) && no_rule(&follower, &pid_b, &fb), "this is the DEFAULT rule's test");

        // ── Both edit notes.md while apart.
        let bound_a = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        let bound_b = person_files::read_folder(&follower, &pid_b, &fb).files.into_iter().find(|f| f.rel == "notes.md").map(|f| f.record);
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"A's edit", None, None, bound_a.as_ref()).await.expect("A edits");
        person_files::place_bytes(&dispatch_b, &fb, "notes.md", b"B's edit", None, None, bound_b.as_ref()).await.expect("B edits");

        let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(sb.conflicts.is_empty() && sb.kept(), "the default rule raised a conflict: {sb:?}");
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.conflicts.is_empty() && sa.kept(), "{sa:?}");
        assert!(conflicts(&follower, &pid_b, &fb).is_empty() && conflicts(&owner, &pid_a, &made.id).is_empty(), "a conflict entity is held");

        let hashes = |peers: &Peers, me: &str, folder: &str| {
            let mut h: Vec<_> = person_files::read_folder(peers, me, folder).files.into_iter().map(|f| f.record.content).collect();
            h.sort();
            h
        };
        let (ha, hb) = (hashes(&owner, &pid_a, &made.id), hashes(&follower, &pid_b, &fb));
        assert_eq!(ha.len(), 2, "A holds the file and its kept copy: {:?}", names(&owner, &pid_a, &made.id));
        assert_eq!(ha, hb, "A and B do not hold the same two content hashes");
        let copy = names(&follower, &pid_b, &fb).into_iter().find(|n| person_files::keep_both_original(n) == Some("notes.md"));
        assert!(copy.is_some(), "the copy is named REVISION §2.3's way");
        for _ in 0..3 {
            let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
            let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
            if matches!(sb.pull, PullOutcome::NothingToBringOver { .. }) && matches!(sa.pull, PullOutcome::NothingToBringOver { .. }) {
                break;
            }
        }
        assert_eq!(
            person_files::folder_head(&dispatch_a, &made.id).await,
            person_files::folder_head(&dispatch_b, &fb).await,
            "Q6: the two heads differ after keep-both settled"
        );
    }

    /// `B-123` *many small files*, natively: where a sync of N files spends its
    /// time — the pull (records), the byte pass, and a steady-state cycle with
    /// everything held, at several N. A measurement, not a gate:
    /// `make test-one T="--ignored many_small_files_timing"`.
    #[tokio::test]
    #[ignore = "timing probe; run by hand"]
    async fn many_small_files_timing() {
        // Several sizes, so the shape (linear or worse) is in one run.
        for n in [125usize, 1000] {
            many_small_files_timing_at(n).await;
        }
    }

    async fn many_small_files_timing_at(n: usize) {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Many").await.expect("a folder");
        let t = std::time::Instant::now();
        for i in 0..n {
            let bytes = noise(200 + (i * 997) % 3800, i as u32);
            person_files::place_bytes(&dispatch_a, &made.id, &format!("small-{i:04}.txt"), &bytes, None, None, None)
                .await
                .expect("placed");
        }
        eprintln!("[timing] place {n} files on A: {:?}", t.elapsed());
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Many", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Many".into(), versions: true, copy_of: None, unsettled: false };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");
        let k = list_kept(&follower, &pid_b)[0].1.clone();

        let t = std::time::Instant::now();
        let pulled = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours, &person_files::agreed_rule(None, None, false)).await;
        eprintln!("[timing] pull (records) of {n}: {:?}  {:?}", t.elapsed(), std::mem::discriminant(&pulled));
        // Did applying the pull emit versions on B's own config? Equal logs and
        // heads ⇒ a clean fast-forward; B longer ⇒ the apply auto-versioned.
        let log_len = |d: DispatchHandle, prefix: String| async move {
            let r = d
                .execute("system/revision".into(), "log".into(), entity_sdk::revision::build_log_params(prefix, Some(1_000_000), None), Default::default())
                .await
                .expect("log");
            entity_sdk::revision::decode_log_result(&r.result).map(|l| l.versions.len()).unwrap_or(0)
        };
        let a_log = log_len(dispatch_a.clone(), person_files::folder_prefix(&pid_a, &made.id)).await;
        let b_log = log_len(dispatch_b.clone(), person_files::folder_prefix(&pid_b, &ours)).await;
        eprintln!(
            "[timing] versions after the pull: A {a_log}, B {b_log}; heads equal: {}",
            person_files::folder_head(&dispatch_a, &made.id).await == person_files::folder_head(&dispatch_b, &ours).await
        );
        let t = std::time::Instant::now();
        let listed = person_files::read_folder(&follower, &pid_b, &ours).files.len();
        eprintln!("[timing] list B's folder ({listed} files): {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let first = sync(&dispatch_b, &ours, &k, follower.renew_peer(&pid_b, &pid_a)).await;
        eprintln!("[timing] byte pass, {} held of {}: {:?}", first.held, first.files, t.elapsed());
        assert!(first.kept(), "not kept: {:?}", first.missing.first());
        let t = std::time::Instant::now();
        let again = sync(&dispatch_b, &ours, &k, follower.renew_peer(&pid_b, &pid_a)).await;
        eprintln!("[timing] steady-state sync, all held, fetched {} chunks: {:?}", again.fetched_chunks, t.elapsed());
        // The browser gate's 10c: A changes every tenth file, B syncs.
        for i in (0..n).step_by(10) {
            person_files::place_bytes(&dispatch_a, &made.id, &format!("small-{i:04}.txt"), &noise(300 + i, 7 + i as u32), None, None, None)
                .await
                .expect("re-placed");
        }
        let t = std::time::Instant::now();
        let changed = sync(&dispatch_b, &ours, &k, follower.renew_peer(&pid_b, &pid_a)).await;
        eprintln!("[timing] change {} of {n} on A, sync B: {:?} {:?} held {}/{}", n / 10, t.elapsed(), changed.pull, changed.held, changed.files);
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for l in status.lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")) {
                eprintln!("[timing] after {n}: {l}");
            }
        }
    }

    /// ⛔ **More than 50 edits between two syncs is not a conflict.** `revision:fetch`
    /// walks 50 versions by default and one version is one write, so after 60
    /// edits on A the common ancestor was out of B's reach and every changed file
    /// came back a conflict though B had edited nothing (found 2026-11-13, the
    /// 1000-file gate: 100 edits ⇒ 100 conflicts, and the tab ran out of memory).
    /// Falsified by passing `None, None` for depth and since: `merged_with_conflicts`.
    #[tokio::test]
    async fn sixty_edits_on_one_device_arrive_as_a_fast_forward_not_as_conflicts() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Edits").await.expect("a folder");
        for i in 0..3 {
            person_files::place_bytes(&dispatch_a, &made.id, &format!("f{i}.txt"), &noise(200, i), None, None, None).await.expect("placed");
        }
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Edits", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Edits".into(), versions: true, copy_of: None, unsettled: false };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");
        let rule = person_files::agreed_rule(None, None, false);
        let first = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours, &rule).await;
        assert!(first.conflicts().is_empty(), "first pull: {first:?}");
        for i in 0..60u32 {
            person_files::place_bytes(&dispatch_a, &made.id, &format!("f{}.txt", i % 3), &noise(200, 100 + i), None, None, None)
                .await
                .expect("edited");
        }
        // A pull abandoned between its two halves leaves B's versioning OFF; the
        // next pull must turn it back on (falsified: gating suspend on
        // auto_version leaves it off for good).
        let abandoned = person_files::PullVersioning::suspend(&dispatch_b, &ours).await.expect("B's folder has a config");
        drop(abandoned);
        let second = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours, &rule).await;
        assert!(second.conflicts().is_empty(), "60 edits on A only came back as conflicts on B: {second:?}");
        assert!(matches!(second, PullOutcome::Merged { .. }), "the edits did not land: {second:?}");
        let ph = entity_revision::prefix_hash(&person_files::folder_prefix(&pid_b, &ours));
        let config = person_files::read_own_entity(&dispatch_b, &format!("/{pid_b}/system/revision/{ph}/config"))
            .await
            .ok()
            .flatten()
            .and_then(|e| entity_revision::engine::decode_revision_config(&e.data))
            .expect("config");
        assert!(config.auto_version, "a pull left B's folder unversioned");
    }

    /// ⛔ `K-35`: **a pull leaves no version on B that deletes a file it was
    /// bringing in.** Under per-write auto-version every intermediate bound the
    /// not-yet-applied paths to the deletion marker (measured 2026-11-13: N=8 ⇒
    /// 7 such versions); with [`person_files::PullVersioning`] the pull is a clean
    /// fast-forward. Falsified by pulling with versioning left on: 7 versions
    /// assert deletions and B's head is not A's.
    #[tokio::test]
    async fn pull_intermediates_assert_deletions_probe() {
        let n = 8usize;
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Many").await.expect("a folder");
        for i in 0..n {
            person_files::place_bytes(&dispatch_a, &made.id, &format!("small-{i:04}.txt"), &noise(300, i as u32), None, None, None)
                .await
                .expect("placed");
        }
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Many", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Many".into(), versions: true, copy_of: None, unsettled: false };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");
        let pulled = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours, &person_files::agreed_rule(None, None, false)).await;
        eprintln!("[probe] pulled: {:?}", std::mem::discriminant(&pulled));

        let prefix = person_files::folder_prefix(&pid_b, &ours);
        let r = dispatch_b
            .execute("system/revision".into(), "log".into(), entity_sdk::revision::build_log_params(prefix.clone(), Some(10_000), None), Default::default())
            .await
            .expect("log");
        let versions = entity_sdk::revision::decode_log_result(&r.result).expect("log decodes").versions;
        let head = versions[0];
        let marker = entity_entity::canonical_deletion_marker_hash();
        eprintln!("[probe] {} versions on B; marker {}", versions.len(), marker);
        for (i, v) in versions.iter().enumerate() {
            let params = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
                (entity_ecf::text("prefix"), entity_ecf::text(&prefix)),
                (entity_ecf::text("base"), entity_ecf::Value::Bytes(head.to_bytes().to_vec())),
                (entity_ecf::text("target"), entity_ecf::Value::Bytes(v.to_bytes().to_vec())),
            ]));
            let params = entity_entity::Entity::new("system/revision/diff-params", params).expect("params");
            let d = dispatch_b.execute("system/revision".into(), "diff".into(), params, Default::default()).await.expect("diff");
            let val: ciborium::Value = ciborium::from_reader(&d.result.data[..]).expect("cbor");
            let field = |k: &str| val.as_map().unwrap().iter().find(|(kk, _)| kk.as_text() == Some(k)).map(|(_, v)| v.clone());
            let changed = field("changed").and_then(|c| c.as_map().cloned()).unwrap_or_default();
            let to_marker = changed
                .iter()
                .filter(|(_, m)| {
                    m.as_map().and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("target")).map(|(_, t)| t.clone()))
                        == Some(ciborium::Value::Bytes(marker.to_bytes().to_vec()))
                })
                .count();
            let removed = field("removed").and_then(|c| c.as_map().map(|m| m.len())).unwrap_or(0);
            eprintln!("[probe] v[{i}] {v}: binds {to_marker} live-at-head paths to the DELETION MARKER, lacks {removed}");
            assert_eq!(to_marker, 0, "version {i} on B deletes {to_marker} files the pull brought in");
        }
        assert_eq!(
            person_files::folder_head(&dispatch_a, &made.id).await,
            person_files::folder_head(&dispatch_b, &ours).await,
            "a pull into an empty copy is a fast-forward: B's head is A's"
        );
    }
}

#[cfg(test)]
mod within_tests {
    #[tokio::test]
    async fn a_future_that_never_finishes_is_given_up_and_one_that_does_is_kept() {
        assert_eq!(super::within(20, std::future::pending::<u8>()).await, None);
        assert_eq!(super::within(5_000, async { 7u8 }).await, Some(7));
    }

    fn files(n: usize) -> Vec<(String, super::FileRecord)> {
        (0..n)
            .map(|i| {
                let (blob, _) = crate::domain::files::file_offer::chunk_bytes(format!("file {i}").as_bytes()).unwrap();
                (format!("f{i}"), super::FileRecord { content: blob.content_hash, size: 6, media_type: None, modified_at: None })
            })
            .collect()
    }

    /// ⭐ `B-200` 1: **a hold that never returns costs one bound, and the
    /// holder is not asked again this pass.** Before, it held the whole sync to
    /// its ten-minute give-up. File 0 is held here; file 1 wedges; file 2 is
    /// held here and must still count; file 3 is not.
    #[tokio::test]
    async fn a_hold_that_never_returns_ends_the_asking_and_what_is_here_still_counts() {
        use crate::domain::files::file_offer::Held;
        let asked = std::cell::RefCell::new(Vec::new());
        let pass = super::byte_pass(&files(4), 50, |rel, _, ask| {
            asked.borrow_mut().push((rel.clone(), ask));
            async move {
                match (rel.as_str(), ask) {
                    ("f0", _) | ("f2", false) => Ok(Held { fetched: 0, total: 1 }),
                    ("f1", true) => std::future::pending().await,
                    _ => Err("its bytes are not here".to_string()),
                }
            }
        })
        .await;
        assert_eq!(pass.held, 2, "{pass:?}");
        assert_eq!(
            asked.into_inner(),
            [("f0", true), ("f1", true), ("f2", false), ("f3", false)].map(|(r, a)| (r.to_string(), a)).to_vec()
        );
        assert!(pass.missing[0].1.contains("did not arrive within"), "{:?}", pass.missing);
        assert!(pass.missing[1].1.starts_with("not asked"), "{:?}", pass.missing);
    }

    /// The other way the asking ends: a give-up for want of a path. A refusal
    /// is an answer, and the holder is asked about the next file.
    #[tokio::test]
    async fn an_unreachable_holder_ends_the_asking_and_a_refusal_does_not() {
        let unreachable = format!("x (gave up after 10 attempts — {})", crate::adapters::entity::remote_read::NO_PATH);
        let asked = std::cell::RefCell::new(Vec::new());
        let pass = super::byte_pass(&files(4), 5_000, |rel, _, ask| {
            asked.borrow_mut().push(ask);
            let unreachable = unreachable.clone();
            async move {
                match rel.as_str() {
                    "f0" => Err("get-request refused: status 403".to_string()),
                    "f1" => Err(unreachable),
                    _ => Err("its bytes are not here".to_string()),
                }
            }
        })
        .await;
        assert_eq!(asked.into_inner(), [true, true, false, false]);
        assert_eq!(pass.missing.len(), 4);
    }
}

#[cfg(test)]
mod follow_back_tests {
    use super::*;
    use crate::domain::share::{AudienceMember, CopyOf, Share};

    const ME: &str = "A";
    const FA: &str = "0123456789abcdef0123456789abcdef";
    const FB: &str = "fedcba9876543210fedcba9876543210";

    fn mine_to(peer: &str, versions: bool) -> Share {
        Share::folder(ME, FA, "Notes", vec![AudienceMember::direct(peer, 1)], 1).with_versions(versions)
    }

    fn offered(owner: &str, versions: bool, copy_of: Option<(&str, &str)>) -> SharedFolder {
        SharedFolder {
            owner: owner.into(),
            folder_id: FB.into(),
            label: "Notes".into(),
            versions,
            copy_of: copy_of.map(|(peer, folder)| CopyOf { peer: peer.into(), folder: folder.into() }),
            unsettled: false,
        }
    }

    #[test]
    fn a_copy_is_followed_only_on_the_owners_own_versioned_share_to_that_peer() {
        assert!(person_files::valid_folder_id(FA) && person_files::valid_folder_id(FB), "fixture ids must be valid");
        let followed = vec![(FA.to_string(), Kept { from: "B".into(), folder: FB.into() })];
        assert_eq!(follow_back_for(ME, &[mine_to("B", true)], &[offered("B", true, Some((ME, FA)))]), followed);

        let none: Vec<(String, Kept)> = Vec::new();
        // We let B see it, but not keep it in sync.
        assert_eq!(follow_back_for(ME, &[mine_to("B", false)], &[offered("B", true, Some((ME, FA)))]), none);
        // We let C keep it, not B: B's claim reaches nothing.
        assert_eq!(follow_back_for(ME, &[mine_to("C", true)], &[offered("B", true, Some((ME, FA)))]), none);
        // The claim names somebody else's folder, or none.
        assert_eq!(follow_back_for(ME, &[mine_to("B", true)], &[offered("B", true, Some(("Z", FA)))]), none);
        assert_eq!(follow_back_for(ME, &[mine_to("B", true)], &[offered("B", true, None)]), none);
        // A folder of ours we never shared.
        let other = "00000000000000000000000000000001";
        assert_eq!(follow_back_for(ME, &[mine_to("B", true)], &[offered("B", true, Some((ME, other)))]), none);
        // B's copy without versions cannot be pulled.
        assert_eq!(follow_back_for(ME, &[mine_to("B", true)], &[offered("B", false, Some((ME, FA)))]), none);
    }

    #[test]
    fn copy_of_round_trips_and_a_half_claim_is_no_claim() {
        let s = mine_to("B", true).with_copy_of("Z", FB);
        let back = crate::domain::share::decode_share(&crate::domain::share::share_entity(&s).unwrap(), ME).unwrap();
        assert_eq!(back.copy_of, Some(CopyOf { peer: "Z".into(), folder: FB.into() }));
        let plain = crate::domain::share::decode_share(&crate::domain::share::share_entity(&mine_to("B", true)).unwrap(), ME).unwrap();
        assert_eq!(plain.copy_of, None, "no claim was made, so none may decode");
        let half = Share { copy_of: Some(CopyOf { peer: "Z".into(), folder: String::new() }), ..mine_to("B", true) };
        let back = crate::domain::share::decode_share(&crate::domain::share::share_entity(&half).unwrap(), ME).unwrap();
        assert_eq!(back.copy_of, None, "a claim missing its folder decoded as a claim");
    }
}

#[cfg(test)]
mod copy_name_tests {
    use super::conflict_copy_name;

    #[test]
    fn a_conflict_copy_keeps_its_extension_and_finds_a_free_name() {
        let none = |_: &str| false;
        assert_eq!(conflict_copy_name("notes.txt", "conflict copy", none), "notes (conflict copy).txt");
        assert_eq!(conflict_copy_name("a/b/report.final.docx", "conflict copy", none), "a/b/report.final (conflict copy).docx");
        assert_eq!(conflict_copy_name("Makefile", "conflict copy", none), "Makefile (conflict copy)");
        assert_eq!(conflict_copy_name(".bashrc", "conflict copy", none), ".bashrc (conflict copy)");
        let taken = |n: &str| n == "notes (conflict copy).txt" || n == "notes (conflict copy 2).txt";
        assert_eq!(conflict_copy_name("notes.txt", "conflict copy", taken), "notes (conflict copy 3).txt");
    }
}
