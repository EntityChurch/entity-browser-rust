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
//! 1. **`system/revision:pull`** ([`crate::person_files::pull_folder`]) — brings
//!    the folder's RECORDS: names, paths, content hashes, deletions.
//! 2. **the byte pass** ([`crate::file_offer::hold_from`]) — makes every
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

use crate::dispatch_handle::DispatchHandle;
use crate::person_files::{self, FileRecord, PullOutcome, SharedFolder};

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
pub fn list_kept(peers: &crate::peers::Peers, me: &str) -> Vec<(String, Kept)> {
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
    let back = share_back(&me, &id, &label, &shared.owner, &shared.folder_id, crate::share::now_epoch_ms());
    match crate::share::share_entity(&back) {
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
pub fn share_back(me: &str, ours: &str, label: &str, owner: &str, their_folder: &str, now: u64) -> crate::share::Share {
    crate::share::Share::folder(me, ours, label, vec![crate::share::AudienceMember::direct(owner, now)], now)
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
    own: &[crate::share::Share],
    offered: &[SharedFolder],
) -> Vec<(String, Kept)> {
    let versioned_to = |folder: &str, peer: &str| {
        let prefix = person_files::folder_prefix(me, folder);
        own.iter().any(|s| {
            s.versions
                && matches!(&s.target, crate::share::ShareTarget::Prefix(p) if *p == prefix)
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
pub fn stop_keeping(writer: &crate::writer_handle::WriterHandle, me: &str, folder_id: &str) {
    if let Ok(stopped) = Entity::new(STOPPED_TYPE, to_ecf(&Value::Map(vec![]))) {
        writer.put(crate::app_paths::kept_folder_path(crate::app_paths::APP_ID, me, folder_id), stopped);
    }
}

/// Our folders with any record — kept or stopped — so discovery adds nothing
/// over a keep or a stop. Sync, under [`KeptSync`]'s subscription (`D27`).
pub fn occupied(peers: &crate::peers::Peers, me: &str) -> std::collections::BTreeSet<String> {
    let prefix = kept_prefix(me);
    peers
        .tree_listing(me, &prefix)
        .into_iter()
        .filter_map(|e| e.path.strip_prefix(&prefix).map(str::to_string))
        .collect()
}

/// The peers worth asking for follow-backs: everyone we share a folder with,
/// with versions on. Sorted, once each.
pub fn follow_back_audience(own: &[crate::share::Share]) -> Vec<String> {
    let mut audience: Vec<String> = own
        .iter()
        .filter(|s| s.versions && matches!(s.target, crate::share::ShareTarget::Prefix(_)))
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
    own: &[crate::share::Share],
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
pub async fn sync<R>(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept, renew: R) -> SyncReport
where
    R: std::future::Future<Output = Result<String, String>>,
{
    let head_before = person_files::folder_head(dispatch, folder_id).await;
    let mut pull = person_files::pull_folder(dispatch, &kept.from, &kept.folder, folder_id).await;
    if let PullOutcome::Refused(why) = &pull {
        match renew.await {
            Ok(_) => pull = person_files::pull_folder(dispatch, &kept.from, &kept.folder, folder_id).await,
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
        take_their_label(dispatch, folder_id, kept).await;
        conflicts.retain(|p| p != LABEL);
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
    for file in &listing.files {
        match hold(dispatch, &kept.from, &file.record).await {
            Ok(held) => {
                report.held += 1;
                report.fetched_chunks += held.fetched;
                report.chunks += held.total;
            }
            Err(why) => report.missing.push((file.rel.clone(), why)),
        }
    }
    report
}

async fn hold(dispatch: &DispatchHandle, from: &str, record: &FileRecord) -> Result<crate::file_offer::Held, String> {
    crate::file_offer::hold_from(dispatch, from, person_files::NAMESPACE, &record.content).await
}

/// The label conflict: theirs wins, because the folder is theirs to name.
async fn take_their_label(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept) {
    let theirs = crate::remote_read::read_entity_at(
        dispatch,
        &kept.from,
        &person_files::folder_record_path(&kept.from, &kept.folder),
    )
    .await;
    if let Ok(Some(entity)) = theirs {
        let _ = resolve_to(dispatch, folder_id, LABEL, Some(entity)).await;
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
        })
    }
}

/// The prefix a surface subscribes for [`status`] (`D27`).
pub fn status_prefix(peer_id: &str) -> String {
    crate::app_paths::folder_sync_status_prefix(crate::app_paths::APP_ID, peer_id)
}

/// The last recorded answer for one kept folder; `None` before its first sync.
pub fn status(peers: &crate::peers::Peers, me: &str, folder_id: &str) -> Option<Status> {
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
}

/// Is a sync of this folder running now? The *Sync now* control says so rather
/// than starting a second.
pub fn is_syncing(folder_id: &str) -> bool {
    RUNNING.with(|r| r.borrow().contains(folder_id))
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
    if !RUNNING.with(|r| r.borrow_mut().insert(folder_id.to_string())) {
        return None;
    }
    let report = sync(dispatch, folder_id, kept, renew).await;
    let status = record(dispatch, folder_id, &report).await;
    RUNNING.with(|r| r.borrow_mut().remove(folder_id));
    Some((report, status))
}

/// How often a kept folder is synced in the background, and how soon after
/// boot or a new keep. Slow is acceptable (the operator's ruling); a person who
/// wants it now presses *Sync now*.
const SYNC_EVERY_MS: f64 = 30_000.0;
const FIRST_SYNC_MS: f64 = 3_000.0;

/// ⭐ **The background half: every kept folder, on a timer, whatever window is
/// open** — `device_authorizations`' lesson, that a poll a surface drives is
/// only correct while somebody is looking at it.
///
/// ⛔ `D27`: it holds its own subscription of [`kept_prefix`], so the list it
/// syncs is populated on the Worker arm without any window open.
pub struct KeptSync {
    #[allow(dead_code)] // the subscription is the point; read on the wasm tick
    watch: crate::window_watch::WindowWatch,
    peer_id: String,
    #[allow(dead_code)] // read on the wasm tick
    next_at: f64,
}

impl KeptSync {
    pub fn new(peers: &crate::peers::Peers, peer_id: &str) -> Self {
        let mut watch = crate::window_watch::WindowWatch::new();
        peers.watch_prefix(&mut watch, peer_id, kept_prefix(peer_id));
        // `follow_back_for` reads our own shares synchronously (`D27`).
        peers.watch_prefix(&mut watch, peer_id, crate::app_paths::shares_prefix(crate::app_paths::APP_ID, peer_id));
        KeptSync { watch, peer_id: peer_id.to_string(), next_at: 0.0 }
    }

    /// Called every frame. Cheap unless a sync is due.
    #[cfg(target_arch = "wasm32")]
    pub fn tick(&mut self, peers: &crate::peers::Peers) {
        let now = js_sys::Date::now();
        if self.next_at == 0.0 {
            self.next_at = now + FIRST_SYNC_MS;
        }
        // A new keep (or a stop) dirties the prefix: run soon, not in 30 s.
        if self.watch.take_dirty() {
            self.next_at = self.next_at.min(now + FIRST_SYNC_MS);
        }
        if now < self.next_at {
            return;
        }
        self.next_at = now + SYNC_EVERY_MS;
        let kept = list_kept(peers, &self.peer_id);
        let own = crate::share::read_own_shares(peers, &self.peer_id);
        let versioned_out = own.iter().any(|s| s.versions);
        if kept.is_empty() && !versioned_out {
            return;
        }
        let occupied = occupied(peers, &self.peer_id);
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else { return };
        let renew_for = |from: &str| peers.renew_peer(&self.peer_id, from);
        let jobs: Vec<_> = kept.into_iter().map(|(id, k)| {
            let renew = renew_for(&k.from);
            (id, k, renew)
        }).collect();
        let ask: Vec<_> = if versioned_out {
            follow_back_audience(&own).into_iter().map(|p| { let r = renew_for(&p); (p, r) }).collect()
        } else {
            Vec::new()
        };
        // A follow-back found this tick is synced next tick (its renew is
        // built here, where the `Peers` is); the new record dirties the
        // prefix, so that is FIRST_SYNC_MS away, not 30 s.
        wasm_bindgen_futures::spawn_local(async move {
            if !ask.is_empty() {
                let _ = discover_follow_backs(&dispatch, &own, &occupied, ask).await;
            }
            for (id, k, renew) in jobs {
                let _ = sync_once(&dispatch, &id, &k, renew).await;
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn tick(&mut self, _peers: &crate::peers::Peers) {
        let _ = (&self.peer_id, SYNC_EVERY_MS, FIRST_SYNC_MS);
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
}

/// Where the engine keeps a folder's open conflicts — through **its own**
/// `prefix_hash`, so this cannot drift from where they were written.
pub fn conflicts_prefix(me: &str, folder_id: &str) -> String {
    let ph = entity_revision::prefix_hash(&person_files::folder_prefix(me, folder_id));
    format!("/{me}/system/revision/{ph}/conflicts/")
}

/// The folder's open conflicts, read where the engine wrote them. Sync, so a
/// surface subscribes [`conflicts_prefix`] for the Worker arm (`D27`).
pub fn conflicts(peers: &crate::peers::Peers, me: &str, folder_id: &str) -> Vec<Conflict> {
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
            (entity.entity_type == "system/revision/conflict").then_some(())?;
            let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
            let hash = |key: &str| {
                value
                    .as_map()
                    .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)))
                    .and_then(|(_, v)| v.as_bytes())
                    .and_then(|b| Hash::from_bytes(b).ok())
            };
            Some(Conflict { path, ours: hash("local"), theirs: hash("remote") })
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
}

/// ⭐ **The person picked one** — `system/revision:resolve` binds it at the path
/// and clears the conflict. Keeping theirs then holds its bytes, so the choice
/// is a file that opens, not a name.
///
/// Both versions are read from a TREE, which works on either arm: *ours* is
/// what the merge left bound at the path (`merge.rs` keeps local as the
/// placeholder), and *theirs* is the owner's record now — so keeping theirs
/// needs them reachable, and says so when they are not. A side that deleted
/// the file (`None`) resolves by unbinding it.
pub async fn resolve(
    dispatch: &DispatchHandle,
    folder_id: &str,
    kept: &Kept,
    conflict: &Conflict,
    side: Side,
) -> Result<(), String> {
    let me = dispatch.local_peer_id();
    let entity = match side {
        Side::Ours if conflict.ours.is_some() => {
            person_files::read_own_entity(dispatch, &person_files::file_path(&me, folder_id, &conflict.path)).await?
        }
        Side::Theirs if conflict.theirs.is_some() => crate::remote_read::read_entity_at(
            dispatch,
            &kept.from,
            &person_files::file_path(&kept.from, &kept.folder, &conflict.path),
        )
        .await
        .map_err(|e| e.to_string())?,
        _ => None,
    };
    if let Some(entity) = &entity {
        if let Ok(person_files::Record::File(record)) = person_files::read_record(entity) {
            hold(dispatch, &kept.from, &record).await?;
        }
    }
    resolve_to(dispatch, folder_id, &conflict.path, entity).await
}

/// Bind `entity` at `path` inside the folder (or unbind it for `None`) and
/// clear the conflict there.
///
/// ⚠ The record is **put** before the `resolve`, and that is what makes the
/// choice a version: `resolve` binds at L0 and records nothing, so without the
/// put a later pull from us would not see what the person chose. The put also
/// guarantees the entity is in our store, which `resolve` requires (R2).
async fn resolve_to(
    dispatch: &DispatchHandle,
    folder_id: &str,
    path: &str,
    entity: Option<Entity>,
) -> Result<(), String> {
    let me = dispatch.local_peer_id();
    let resolved = match &entity {
        Some(entity) => {
            dispatch
                .put(format!("{}{path}", person_files::folder_prefix(&me, folder_id)), entity.clone())
                .await?;
            Some(entity.content_hash)
        }
        None => None,
    };
    let result = dispatch
        .execute(
            "system/revision".into(),
            "resolve".into(),
            entity_sdk::revision::build_resolve_params(
                person_files::folder_prefix(&me, folder_id),
                path.to_string(),
                resolved,
            ),
            Default::default(),
        )
        .await?;
    if result.status >= 400 {
        return Err(format!("resolve refused: status {}", result.status));
    }
    Ok(())
}

#[cfg(test)]
mod two_peer_tests {
    use super::*;
    use crate::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::peers::Peers;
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
        person_files::read_bytes(dispatch, &record).await.ok()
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
        let big = noise(4_500_000, 7);
        for (rel, bytes) in [("notes.md", b"the notes".to_vec()), ("trip/photo.bin", b"PHOTO".to_vec()), ("big.bin", big.clone())] {
            person_files::place_bytes(&dispatch_a, &made.id, rel, &bytes, None, None, None).await.expect("placed");
        }

        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        // ⭐ Shared as a LIVE VIEW first, and connected under that grant — then
        // the owner allows syncing. That is the order a person meets it in, and
        // it is what makes the renew inside `sync` load-bearing: the
        // connection's grant has no `revision:fetch` until it is renewed.
        let share = crate::share::Share::folder(
            &pid_a,
            &made.id,
            "Holiday",
            vec![crate::share::AudienceMember::direct(&pid_b, NOW)],
            NOW,
        );
        let mut reconcile = crate::share::ShareSync::new(&owner, &pid_a);
        crate::share::publish_share(&writer_a, &pid_a, &share).expect("share encodes");
        for _ in 0..4 {
            if reconcile.sync_awaited(&owner).await.iter().any(|(k, _)| *k == crate::share::policy_key_for(&pid_b)) {
                break;
            }
            crate::dispatch_handle::delay_ms(20).await;
        }
        tokio::time::timeout(Duration::from_secs(2), follower.connect_peer(&pid_b, format!("memory://{pid_a}")))
            .await
            .expect("connect timed out")
            .expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        crate::share::publish_share(&writer_a, &pid_a, &share.with_versions(true)).expect("share encodes");
        for _ in 0..4 {
            crate::dispatch_handle::delay_ms(20).await;
            reconcile.sync_awaited(&owner).await;
        }
        let renew = || follower.renew_peer(&pid_b, &pid_a);

        // ── A live view is refused before anything is written.
        let live = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Holiday".into(), versions: false, copy_of: None };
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
        crate::dispatch_handle::delay_ms(20).await;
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
        assert_eq!(
            bytes_here(&dispatch_b, &follower, &pid_b, &ours, "notes.md").await.as_deref(),
            Some(b"B's edit".as_slice()),
            "the merge overwrote this peer's edit before the person chose"
        );
        let open = conflicts(&follower, &pid_b, &ours);
        assert_eq!(open.len(), 1, "the engine's conflict entry was not found where it was written: {open:?}");
        assert!(open[0].ours.is_some() && open[0].theirs.is_some() && open[0].ours != open[0].theirs);

        resolve(&dispatch_b, &ours, &k, &open[0], Side::Theirs).await.expect("resolve");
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
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::share::ShareSync::new(&owner, &pid_a);
        crate::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::dispatch_handle::delay_ms(20).await;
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
        let mut rec_b = crate::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, copy_of: None };
        let fb = keep(&dispatch_b, &shared).await.expect("kept");
        let back = crate::share::read_own_shares(&follower, &pid_b);
        assert!(
            back.iter().any(|s| s.versions
                && s.grantees() == [pid_a.as_str()]
                && s.copy_of == Some(crate::share::CopyOf { peer: pid_a.clone(), folder: made.id.clone() })),
            "keeping did not share the copy back to its owner: {back:?}"
        );
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::dispatch_handle::delay_ms(20).await;
        }
        let k_b = Kept { from: pid_a.clone(), folder: made.id.clone() };
        let first = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(first.kept(), "{first:?}");

        // ── A discovers the copy, on its own consent, and records the follow.
        let own_a = crate::share::read_own_shares(&owner, &pid_a);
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
        crate::dispatch_handle::delay_ms(20).await;
        let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(sa.current(), "{sa:?}");
        assert_eq!(names(&owner, &pid_a, &made.id), ["notes.md"], "B's delete did not reach A");

        // ── A stops syncing: a tombstone, and discovery does not undo it.
        stop_keeping(&writer_a, &pid_a, &made.id);
        crate::dispatch_handle::delay_ms(20).await;
        assert!(list_kept(&owner, &pid_a).is_empty(), "a stopped folder is still listed as kept");
        assert!(
            discover_follow_backs(&dispatch_a, &own_a, &occupied(&owner, &pid_a), ask(&owner)).await.is_empty(),
            "discovery started again a sync the person stopped"
        );
    }
}

#[cfg(test)]
mod follow_back_tests {
    use super::*;
    use crate::share::{AudienceMember, CopyOf, Share};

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
        let back = crate::share::decode_share(&crate::share::share_entity(&s).unwrap(), ME).unwrap();
        assert_eq!(back.copy_of, Some(CopyOf { peer: "Z".into(), folder: FB.into() }));
        let plain = crate::share::decode_share(&crate::share::share_entity(&mine_to("B", true)).unwrap(), ME).unwrap();
        assert_eq!(plain.copy_of, None, "no claim was made, so none may decode");
        let half = Share { copy_of: Some(CopyOf { peer: "Z".into(), folder: String::new() }), ..mine_to("B", true) };
        let back = crate::share::decode_share(&crate::share::share_entity(&half).unwrap(), ME).unwrap();
        assert_eq!(back.copy_of, None, "a claim missing its folder decoded as a claim");
    }
}
