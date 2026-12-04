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
use entity_browser_dispatch::dispatch_handle::DispatchHandle;

use crate::person_files::{self, FileRecord, PullOutcome, SharedFolder};

/// `app/entity-browser/kept-folder` — this folder follows another peer's.
pub const KEPT_TYPE: &str = "app/entity-browser/kept-folder";

/// The label record's segment. A conflict on it is not the person's to settle:
/// the label is the owner's, so it is taken from them ([`sync`]).
pub const LABEL: &str = person_files::FOLDER_RECORD;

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
    entity_browser_convention::app_paths::kept_folders_prefix(entity_browser_convention::app_paths::APP_ID, peer_id)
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

/// Our kept copy `ours`, shared to `owner` with versions, as the copy of
/// `their_folder`.
pub fn share_back(me: &str, ours: &str, label: &str, owner: &str, their_folder: &str, now: u64) -> crate::share::Share {
    crate::share::Share::folder(me, ours, label, vec![crate::share::AudienceMember::direct(owner, now)], now)
        .with_versions(true)
        .with_copy_of(owner, their_folder)
}

/// ⭐⭐ **The rest of a keep another peer asked for** — `DESIGN-2026-11-27-j`
/// S4.3, `REVIEW-2026-11-26-h` Option A (desired state in this peer's tree; this
/// peer reconciles its own store). Another peer asks ([`ask_to_keep`]) and our
/// own `app/folder-sync` handler writes only the [`Kept`] record; this makes the folder it names, as the app's
/// `keep` does on its own peer: versioning on, our copy shared back, the label.
/// [`sync_with`] runs it when our folder has no `.folder` record yet, so a keep
/// the app made itself finds it done for the price of one local read.
///
/// ⭐ **Each step is checked, never assumed, so a peer stopped half way resumes
/// on its next sync:** versioning is a `set`, and repeating it is harmless; the
/// share-back is written only where nothing is bound at its path; the label
/// goes **last**, because its presence is what says the keep is finished — so a
/// share-back the person withdraws later is never re-made from here.
///
/// `label` is the owner's, which the caller reads after its renew. `None` falls
/// back to their folder id, as `keep` does for an unnamed share; the first
/// pull's label conflict then takes theirs (`take_their_label`).
async fn finish_keep(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept, label: Option<&str>) -> Result<(), String> {
    match person_files::enable_versioning(dispatch, folder_id).await {
        person_files::VersioningState::On => {}
        person_files::VersioningState::Off(why) => return Err(format!("this peer could not version the folder: {why}")), // i18n-ignore — a diagnostic; the surface's sentence is translated
    }
    let me = dispatch.local_peer_id();
    let label = label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&kept.folder).to_string();
    let back = share_back(&me, folder_id, &label, &kept.from, &kept.folder, crate::share::now_epoch_ms());
    let back_path = entity_browser_convention::app_paths::share_path(entity_browser_convention::app_paths::APP_ID, &me, &back.id());
    if person_files::read_own_entity(dispatch, &back_path).await?.is_none() {
        // As in `keep`: a share-back that does not land leaves a ONE-way keep,
        // which is still a correct keep — logged, not a refusal.
        match crate::share::share_entity(&back) {
            Ok(entity) => {
                if let Err(e) = dispatch.put(back_path, entity).await {
                    tracing::warn!(folder = %folder_id, %e, "folder-sync: kept, but our copy was not shared back — one-way only");
                }
            }
            Err(e) => tracing::warn!(folder = %folder_id, %e, "folder-sync: the share-back did not encode — one-way only"),
        }
    }
    dispatch.put(person_files::folder_record_path(&me, folder_id), person_files::Folder::labelled(label).to_entity()?).await
}

/// Why [`ask_to_keep`] did not land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskRefused {
    /// The owner shares a live view only (F-12): the host's `pull` would be
    /// refused at their end, so nothing is asked.
    LiveViewOnly,
    /// The host answered, and said no: its policy gives us no `keep` there,
    /// or the ask was refused (a bad id, an occupied one).
    Refused(u32),
    /// It did not reach the host, or did not encode.
    Failed(String),
}

/// ⭐⭐ **Ask `host` to keep a folder: a call, and the host writes its own record**
/// (`DESIGN-2026-11-27-j` §7b Q-A mechanism 2, [`crate::keep_handler`]). It
/// replaces S4.3's `system/tree:put` into `host`'s tree. The id is minted here
/// so the call has a concrete resource for the kernel to check the grant
/// against. **Everything after the record is the host's** ([`finish_keep`],
/// then its loop), so the asker may close the moment this returns. Answers the
/// host's folder id. If the host already keeps the folder, that is its existing
/// id, not the one minted here.
///
/// ⚠ `shared` must be a share `host` can pull: one whose audience is `host`.
/// Who it is shared with is the owner's act, not this function's.
pub async fn ask_to_keep(dispatch: &DispatchHandle, host: &str, shared: &SharedFolder) -> Result<String, AskRefused> {
    if !shared.versions {
        return Err(AskRefused::LiveViewOnly);
    }
    let id = person_files::mint_folder_id();
    let kept = Kept { from: shared.owner.clone(), folder: shared.folder_id.clone() };
    let path = entity_browser_convention::app_paths::kept_folder_path(entity_browser_convention::app_paths::APP_ID, host, &id);
    let params = crate::keep_handler::keep_params(&kept).map_err(AskRefused::Failed)?;
    let opts = entity_handler::ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![path], exclude: vec![] }),
        ..Default::default()
    };
    match dispatch.execute(crate::keep_handler::handler_uri(host), crate::keep_handler::KEEP.into(), params, opts).await {
        Ok(result) if result.status < 400 => crate::keep_handler::kept_answer(&result.result).map_err(AskRefused::Failed),
        Ok(result) => Err(AskRefused::Refused(result.status)),
        Err(e) => Err(AskRefused::Failed(e)),
    }
}

/// ⭐⭐ **Which copies of OUR folders we follow back** — the owner's half of
/// two-way sync, decided only from the owner's own records.
///
/// `offered` is what a peer shares with us; a row counts when it carries
/// versions and claims to be a copy of a folder of **ours** that **we** share
/// with **that same peer** with versions on (`own`). The claim alone is never
/// enough: a peer we never let keep the folder cannot write into it by saying
/// it is a copy, and a peer we let keep folder X cannot reach folder Y.
pub(crate) fn follow_back_for(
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
            match dispatch.put(entity_browser_convention::app_paths::kept_folder_path(entity_browser_convention::app_paths::APP_ID, &me, &ours), entity).await {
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

/// ⭐ **Whether one sync honours the followed peer's open conflict**
/// ([`crate::share::Share::unsettled`], `B-136` §3/§5).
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
    let mut renew = Some(renew);
    let me = dispatch.local_peer_id();
    // ⭐ **A keep another peer asked for is finished here** ([`finish_keep`]),
    // and its renew goes FIRST: over a connection the owner opened we hold no
    // grant from them until we renew, and their label read would ride the
    // establish ladder to `Unreachable` (S4.2's 12 s, `B-124`).
    if matches!(person_files::read_own_entity(dispatch, &person_files::folder_record_path(&me, folder_id)).await, Ok(None)) {
        if let Some(Err(e)) = match renew.take() { Some(r) => Some(r.await), None => None } {
            tracing::debug!(folder_id, %e, "folder-sync: renew before finishing a keep did not run");
        }
        let theirs = entity_browser_dispatch::remote_read::read_entity_once(dispatch, &kept.from, &person_files::folder_record_path(&kept.from, &kept.folder))
            .await
            .ok()
            .flatten()
            .and_then(|e| person_files::Folder::from_entity(&e).ok());
        if let Err(why) = finish_keep(dispatch, folder_id, kept, theirs.as_ref().map(|f| f.label.as_str())).await {
            tracing::warn!(folder_id, %why, "folder-sync: a keep asked of this peer was not finished");
            return SyncReport {
                pull: PullOutcome::Refused(why),
                files: 0,
                held: 0,
                fetched_chunks: 0,
                chunks: 0,
                missing: Vec::new(),
                conflicts: Vec::new(),
                unlisted: None,
            };
        }
        tracing::info!(folder_id, from = %kept.from, label = ?theirs.map(|f| f.label), "folder-sync: finished a keep asked of this peer");
    }
    pull_and_sweep(dispatch, folder_id, kept, renew, on_conflict, Settle::Origin).await
}

/// Whose word settles the folder's own record after a merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settle {
    /// ⛔ The copy model ([`Kept`]): the peer followed is the folder's origin and
    /// its label wins. Retired with [`Kept`] (`DESIGN-2026-11-27-s` §5 step 7).
    Origin,
    /// One folder with no origin (FILES A6-1): nobody's label outranks anybody's.
    /// A `keep-both` copy of the record is dropped and the record at the path
    /// stays, which the `deterministic` merge chose identically at every member.
    Member,
}

fn refused(why: String) -> SyncReport {
    SyncReport { pull: PullOutcome::Refused(why), files: 0, held: 0, fetched_chunks: 0, chunks: 0, missing: Vec::new(), conflicts: Vec::new(), unlisted: None }
}

/// ⭐⭐ **One run for a member: pull `files/{folder_id}/` from `remote`, the same id
/// at both ends, then the byte sweep** (`DESIGN-2026-11-27-s`; FILES A6-1, A7-1,
/// A10-1). [`crate::members`] holds the record that says to.
///
/// ⭐ **A join is the first run.** With no folder record here yet, this peer
/// versions the prefix and takes the remote's folder record **verbatim** (the
/// record travels with the folder, F-13), then pulls. A pull into a prefix with
/// no head is `400 no_head`, so the record is what gives it one, and being the
/// remote's own entity it merges with no conflict. Nothing else is written: no
/// share, no keep record, no new id. A remote whose record is not readable yet
/// leaves nothing here, and the next run tries again.
pub(crate) async fn sync_member<R>(dispatch: &DispatchHandle, folder_id: &str, remote: &str, renew: R, on_conflict: Hold) -> SyncReport
where
    R: std::future::Future<Output = Result<String, String>>,
{
    let mut renew = Some(renew);
    let me = dispatch.local_peer_id();
    let follows = Kept { from: remote.to_string(), folder: folder_id.to_string() };
    let ours = person_files::folder_record_path(&me, folder_id);
    if matches!(person_files::read_own_entity(dispatch, &ours).await, Ok(None)) {
        if let Some(Err(e)) = match renew.take() { Some(r) => Some(r.await), None => None } {
            tracing::debug!(folder_id, %e, "folder-sync: renew before a join did not run");
        }
        let theirs = entity_browser_dispatch::remote_read::read_entity_once(dispatch, remote, &person_files::folder_record_path(remote, folder_id))
            .await
            .ok()
            .flatten()
            .filter(|e| person_files::Folder::from_entity(e).is_ok());
        let Some(theirs) = theirs else {
            return refused(format!("{remote} has no readable record of folder {folder_id} yet")); // i18n-ignore — a diagnostic
        };
        if let person_files::VersioningState::Off(why) = person_files::enable_versioning(dispatch, folder_id).await {
            return refused(format!("this peer could not version the folder: {why}")); // i18n-ignore — a diagnostic
        }
        if let Err(e) = dispatch.put(ours, theirs).await {
            return refused(format!("the folder record was not written: {e}")); // i18n-ignore — a diagnostic
        }
        tracing::info!(folder_id, %remote, "folder-sync: joined the folder");
    }
    pull_and_sweep(dispatch, folder_id, &follows, renew, on_conflict, Settle::Member).await
}

/// The pull from `kept.from`'s `kept.folder` into our `folder_id`, then the byte
/// sweep from the same peer. Shared by both models until [`Kept`] is retired.
async fn pull_and_sweep<R>(dispatch: &DispatchHandle, folder_id: &str, kept: &Kept, renew: Option<R>, on_conflict: Hold, settle: Settle) -> SyncReport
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
    if let (PullOutcome::Refused(why), Some(renew)) = (&pull, renew) {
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
    if settle == Settle::Origin && conflicts.iter().any(|p| p == LABEL) {
        take_their_label(dispatch, folder_id).await;
        conflicts.retain(|p| p != LABEL);
    }
    if matches!(pull, PullOutcome::Merged { .. }) {
        let theirs = match settle {
            Settle::Origin => theirs.as_ref().map(|(e, _)| e),
            Settle::Member => None,
        };
        settle_keep_both(dispatch, folder_id, theirs).await;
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
/// keep (16 MiB, [`crate::bytes::MAX_OFFER_BYTES`]) at under 1 Mbit/s;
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
    Fut: std::future::Future<Output = Result<crate::file_offer::Held, String>>,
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
                if ask && (wedged || entity_browser_dispatch::remote_read::is_unreachable(&why)) {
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
    /// checks no closure, and [`crate::file_offer::ingest_stream`]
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
    hold: impl std::future::Future<Output = Result<crate::file_offer::Held, String>>,
) -> Result<crate::file_offer::Held, String> {
    let key = (dispatch.local_peer_id(), record.content);
    if let Some(total) = VERIFIED.with(|v| v.borrow().get(&key).copied()) {
        return Ok(crate::file_offer::Held { fetched: 0, total });
    }
    let held = hold.await?;
    VERIFIED.with(|v| v.borrow_mut().insert(key, held.total));
    Ok(held)
}

/// Is `record`'s blob whole in our own store? Asks nobody else: the walk is a
/// rebind from our namespace into itself, so a chunk not here is reported, never
/// fetched. Remembered as [`hold_verified`] is.
async fn held_here(dispatch: &DispatchHandle, record: &FileRecord) -> Result<crate::file_offer::Held, String> {
    use crate::file_offer::{hold_into, Holder};
    let ns = person_files::NAMESPACE;
    hold_verified(dispatch, record.clone(), async {
        hold_into(dispatch, Holder::Local, ns, ns, &record.content)
            .await
            .map_err(|e| format!("its bytes are not here ({e})")) // i18n-ignore — a diagnostic
    })
    .await
}

/// ⭐ **Does the peer we follow have conflicts open on its copy?** Read off its
/// own share record of the folder ([`crate::share::Share::unsettled`]) — the one
/// record a follower is already granted. Any failure to read it reads *no*: the
/// hold is a courtesy, and the pull that follows answers for itself.
/// ⭐ **F-13 for one pull:** our folder record's rule against theirs, read
/// fresh each sync (a rule changed on either device counts from the next round).
/// Their record unread — away, refused — is a disagreement, never the default:
/// guessing their rule is exactly what F-13 forbids.
pub async fn agreed_rule(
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
    let theirs = entity_browser_dispatch::remote_read::read_entity_once(dispatch, &kept.from, &person_files::folder_record_path(&kept.from, &kept.folder))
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
    let id = crate::share::Share::folder_share_id(&kept.from, &kept.folder);
    let path = entity_browser_convention::app_paths::share_path(entity_browser_convention::app_paths::APP_ID, &kept.from, &id);
    // One attempt: with the peer away, the pull that follows says so itself.
    match entity_browser_dispatch::remote_read::read_entity_once(dispatch, &kept.from, &path).await {
        Ok(Some(entity)) => crate::share::decode_share(&entity, &kept.from).is_ok_and(|s| s.unsettled),
        _ => false,
    }
}

/// ⭐ **Say on our own shares of `folder_id` whether we have conflicts open on
/// it** (`B-136` §3), so a peer following us holds its pull until the person
/// here has settled them. Run after every sync and every resolve; writes only
/// when the answer changed, so a settled folder costs no write.
pub(crate) async fn mark_unsettled(dispatch: &DispatchHandle, folder_id: &str) {
    let me = dispatch.local_peer_id();
    let open = match person_files::list_keys(dispatch, None, &conflicts_prefix(&me, folder_id)).await {
        Ok(keys) => keys.iter().any(|k| !k.is_empty() && k != LABEL),
        Err(_) => return,
    };
    let prefix = entity_browser_convention::app_paths::shares_prefix(entity_browser_convention::app_paths::APP_ID, &me);
    let folder = person_files::folder_prefix(&me, folder_id);
    let Ok(keys) = person_files::list_keys(dispatch, None, &prefix).await else { return };
    for key in keys.into_iter().filter(|k| !k.is_empty() && !k.contains('/')) {
        let path = format!("{prefix}{key}");
        let Ok(Some(entity)) = person_files::read_own_entity(dispatch, &path).await else { continue };
        let Ok(share) = crate::share::decode_share(&entity, &me) else { continue };
        if !matches!(&share.target, crate::share::ShareTarget::Prefix(p) if *p == folder) || share.unsettled == open {
            continue;
        }
        match crate::share::share_entity(&share.with_unsettled(open)) {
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
pub async fn hold(dispatch: &DispatchHandle, kept: &Kept, folder_id: &str, rel: &str, record: &FileRecord) -> Result<crate::file_offer::Held, String> {
    use crate::file_offer::{hold_into, Holder};
    // The record's size first, free: a file over the limit costs no round trip.
    // `hold_into` checks the manifest's own size too, which is the authority.
    crate::file_offer::admit_received(record.size)?;
    let _ = folder_id;
    let path = person_files::file_path(&kept.from, &kept.folder, rel);
    let source = Holder::File { peer: &kept.from, path: &path, blob: record.content };
    match hold_into(dispatch, source, "", person_files::NAMESPACE, &record.content).await {
        Ok(held) => Ok(held),
        // ⭐ **Our path is not always theirs.** A merge that keeps both sides binds
        // their version under a new name here (`….keep-both-…`), and they may have
        // renamed since. So ask which of THEIR paths holds this blob now, and read
        // it through that one — the grant still decides; nothing is asked by hash.
        Err(why) if crate::file_offer::is_not_served(&why) => {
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
pub(crate) const STATUS_TYPE: &str = "app/entity-browser/folder-sync-status";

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
pub(crate) fn subscribers_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/system/subscription/")
}

/// The prefix a surface subscribes for [`status`] (`D27`).
pub fn status_prefix(peer_id: &str) -> String {
    entity_browser_convention::app_paths::folder_sync_status_prefix(entity_browser_convention::app_paths::APP_ID, peer_id)
}

/// `fut`, or `None` if `ms` passes first.
pub async fn within<F: std::future::Future>(ms: u32, fut: F) -> Option<F::Output> {
    use std::future::Future as _;
    use std::task::Poll;
    let mut fut = std::pin::pin!(fut);
    let mut timer = std::pin::pin!(entity_browser_dispatch::dispatch_handle::delay_ms(ms));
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

/// ⭐ **What a doorbell watches: the other peer's copy of the folder, whole** —
/// exactly the resource the share's `system/subscription` grant names
/// (`Share::grants`, `{prefix}*`), so a share that lets us keep a folder already
/// lets us ring on it. Both halves of two-way sync are a [`Kept`], so one rule
/// covers the follower's bell on the owner and the owner's on the follow-back.
pub(crate) fn doorbell_pattern(kept: &Kept) -> String {
    format!("{}*", person_files::folder_prefix(&kept.from, &kept.folder))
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
pub(crate) fn conflict_copy_name(path: &str, label: &str, taken: impl Fn(&str) -> bool) -> String {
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
    /// and the changed middle is within [`crate::line_diff::MAX_CELLS`].
    pub diff: Option<Vec<crate::line_diff::Row>>,
}

/// Text past this is shown by size only.
pub(crate) const MAX_COMPARE_BYTES: u64 = 1 << 20;

/// ⭐ **Read both versions of a conflicted file** — by the hashes the conflict
/// names, from our own store, so it answers on either arm and never depends on
/// which side the merge put at the path. Theirs is HELD first (fetched from the
/// peer we follow if its bytes are not here yet), which is also what *keep
/// theirs* would need.
pub async fn compare(dispatch: &DispatchHandle, kept: &Kept, conflict: &Conflict) -> Result<Comparison, String> {
    let me = dispatch.local_peer_id();
    let folder_id = crate::share::person_folder_id(&conflict.prefix, &me).ok_or("the conflict is not in one of our folders")?;
    let mine = version(dispatch, None, folder_id, &conflict.prefix, &conflict.path, conflict.ours_version, conflict.ours).await?;
    let theirs = version(dispatch, Some(kept), folder_id, &conflict.prefix, &conflict.path, conflict.theirs_version, conflict.theirs).await?;
    let diff = match (mine.as_ref().and_then(|v| v.text.as_deref()), theirs.as_ref().and_then(|v| v.text.as_deref())) {
        (Some(a), Some(b)) => crate::line_diff::diff(a, b).map(|d| crate::line_diff::collapse(d, 3)),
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
        (Some(x), Some(y)) => crate::line_diff::diff(x, y).map(|d| crate::line_diff::collapse(d, 3)),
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

/// Every folder this peer keeps, as `(our folder id, whose it follows)`.
/// A record that does not decode is skipped: it cannot be synced, and it must
/// not hide the others.
pub fn list_kept(port: &dyn crate::port::FolderPeer, me: &str) -> Vec<(String, Kept)> {
    let prefix = kept_prefix(me);
    let mut out: Vec<(String, Kept)> = port
        .list(&prefix)
        .into_iter()
        .filter_map(|entry| {
            let id = entry.path.strip_prefix(&prefix)?;
            if !person_files::valid_folder_id(id) {
                return None;
            }
            let kept = Kept::from_entity(&port.read(&entry.path).entity()?).ok()?;
            Some((id.to_string(), kept))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Our folders with any record — kept or stopped — so discovery adds nothing
/// over a keep or a stop. Sync, under [`KeptSync`]'s subscription (`D27`).
pub fn occupied(port: &dyn crate::port::FolderPeer, me: &str) -> std::collections::BTreeSet<String> {
    let prefix = kept_prefix(me);
    port
        .list(&prefix)
        .into_iter()
        .filter_map(|e| e.path.strip_prefix(&prefix).map(str::to_string))
        .collect()
}

/// Record what `report` means given what was recorded before, and return it.
/// No write when nothing changed.
async fn record(dispatch: &DispatchHandle, folder_id: &str, report: &SyncReport) -> Status {
    let path = entity_browser_convention::app_paths::folder_sync_status_path(entity_browser_convention::app_paths::APP_ID, &dispatch.local_peer_id(), folder_id);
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
    static RUNNING_WATCHERS: std::cell::RefCell<Vec<Box<dyn Fn() -> bool>>> = Default::default();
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

/// Call `watcher` whenever any folder's sync starts or ends, until it answers
/// `false` (its surface is gone) — the app's `watch_syncing` marks a window
/// with it.
pub fn on_syncing_changed(watcher: impl Fn() -> bool + 'static) {
    RUNNING_WATCHERS.with(|w| w.borrow_mut().push(Box::new(watcher)));
}

/// How many [`on_syncing_changed`] watchers are held — for the app's test that
/// a closed window's is dropped.
#[cfg(any(test, feature = "test-rig"))]
pub fn syncing_watchers() -> usize {
    RUNNING_WATCHERS.with(|w| w.borrow().len())
}

#[cfg(any(test, feature = "test-rig"))]
pub fn set_running_for_test(folder_id: &str, on: bool) -> bool {
    set_running(folder_id, on)
}

fn set_running(folder_id: &str, on: bool) -> bool {
    let changed = RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        if on { r.insert(folder_id.to_string()) } else { r.remove(folder_id) }
    });
    if changed {
        RUNNING_WATCHERS.with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|still| still());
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
    guarded(dispatch, folder_id, sync_with(dispatch, folder_id, kept, renew, hold)).await
}

/// [`sync_member`], **at most one per folder at once**, with its answer recorded:
/// two remotes' pulls into one prefix never overlap.
pub(crate) async fn sync_member_once<R>(dispatch: &DispatchHandle, folder_id: &str, remote: &str, renew: R) -> Option<(SyncReport, Status)>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    guarded(dispatch, folder_id, sync_member(dispatch, folder_id, remote, renew, Hold::Respect)).await
}

async fn guarded(dispatch: &DispatchHandle, folder_id: &str, run: impl std::future::Future<Output = SyncReport>) -> Option<(SyncReport, Status)> {
    if !set_running(folder_id, true) {
        return None;
    }
    // ⛔ **A sync that never finishes must not stop the folder syncing for good.**
    // Measured 2026-11-13 (1000-file gate, after the edits had landed): B's sync
    // awaited something that never answered, the folder read *Syncing…* for
    // 30+ minutes with no traffic, and this guard was never released. Abandoning
    // it is safe: every step is idempotent and the next sync resumes versioning
    // (`person_files::PullVersioning`). The cause is not yet found (`B-123`).
    let Some(report) = within(SYNC_GIVE_UP_MS, run).await else {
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

/// How often a kept folder is synced in the background, and how soon after
/// boot or a new keep. Slow is acceptable (the operator's ruling); a person who
/// wants it now presses *Sync now*. **Since `B-152` this is the FALLBACK**: the
/// doorbell below brings one folder's sync forward when the other side writes,
/// and the timer is what still runs when the doorbell cannot (the Worker arm, a
/// refused or lost subscription, a direction a transport does not deliver).
const SYNC_EVERY_MS: f64 = 30_000.0;

/// How soon after boot or a new keep the first background sync runs.
pub const FIRST_SYNC_MS: f64 = 3_000.0;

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

/// What one of our folders is pulled from: a [`Kept`] record's one peer (the copy
/// model, retired in `DESIGN-2026-11-27-s` §5 step 7), or a member record's remote,
/// the same id at both ends ([`crate::members`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Kept(Kept),
    Member(String),
}

impl Source {
    fn from(&self) -> &str {
        match self {
            Source::Kept(k) => &k.from,
            Source::Member(remote) => remote,
        }
    }

    /// Their folder, as the pull and the doorbell name it.
    fn follows(&self, ours: &str) -> Kept {
        match self {
            Source::Kept(k) => k.clone(),
            Source::Member(remote) => Kept { from: remote.clone(), folder: ours.to_string() },
        }
    }
}

/// `(our folder id, the peer it is pulled from)`. A member folder has one per
/// remote, so everything the loop tracks is per pair; only [`RUNNING`] is per
/// folder, because two pulls into one prefix must never overlap.
type Pair = (String, String);

struct Bell {
    source: Source,
    state: BellState,
}

#[derive(Default)]
struct Bells {
    by_pair: std::collections::BTreeMap<Pair, Bell>,
    /// Pairs whose doorbell trouble has been said once at warn/info; after
    /// that it is debug, so a peer that never grants it is not a log flood.
    said: std::collections::BTreeSet<Pair>,
}

impl Bells {
    /// What one finished sync says about the folder's bell. A sync that reached
    /// them is the moment to ask (the connection exists). A **timer** sync that
    /// brought work over while the bell was held means the bell did not ring for
    /// it — lost on their side (a reload drops their engine's subscriptions) or
    /// on the road — so it is asked for again.
    fn after_sync(&mut self, pair: &Pair, report: &SyncReport, by_doorbell: bool) {
        let folder = &pair.0;
        let Some(bell) = self.by_pair.get_mut(pair) else { return };
        if matches!(report.pull, PullOutcome::Refused(_)) {
            return;
        }
        let brought = matches!(&report.pull, PullOutcome::Merged { changed, removed, .. } if *changed > 0 || *removed > 0);
        match bell.state {
            BellState::Idle | BellState::Deaf => bell.state = BellState::Wanted,
            BellState::Ringing { .. } if !by_doorbell && brought => {
                tracing::info!(folder, from = %pair.1, "folder-sync: doorbell: the timer found work the doorbell did not announce; asking again");
                bell.state = BellState::Wanted;
            }
            _ => {}
        }
    }

    /// A subscribe answered. It lands only if the bell is still the one asked
    /// for — a stop or a re-keep while it was in flight drops the handle here.
    fn answered(
        &mut self,
        pair: &Pair,
        source: &Source,
        result: Option<Result<entity_sdk::subscription::L1SubscriptionHandle, String>>,
    ) {
        let (folder, from) = (&pair.0, &pair.1);
        let Some(bell) = self.by_pair.get_mut(pair) else { return };
        if bell.source != *source || !matches!(bell.state, BellState::Asking) {
            return;
        }
        match result {
            Some(Ok(handle)) => {
                tracing::info!(folder, %from, "folder-sync: doorbell: ringing on their changes");
                bell.state = BellState::Ringing { _handle: Box::new(handle) };
            }
            failed => {
                let why = match failed {
                    Some(Err(e)) => e,
                    _ => format!("no answer in {DOORBELL_ASK_GIVE_UP_MS} ms"),
                };
                if self.said.insert(pair.clone()) {
                    tracing::warn!(folder, %from, %why, "folder-sync: doorbell: not subscribed; the folder syncs on the 30 s timer until it is");
                } else {
                    tracing::debug!(folder, %from, %why, "folder-sync: doorbell: still not subscribed");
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
/// ([`doorbell_pattern`], [`crate::port::FolderPeer::subscribe_remote`]):
/// when it fires, THAT folder's sync is due ([`DOORBELL_SETTLE_MS`],
/// [`DOORBELL_MIN_GAP_MS`]). Nothing rides the notification and nothing is
/// written at their paths — the sync is the same `pull` + byte pass the timer
/// runs. It is dropped when the folder stops being kept (the record goes, or
/// becomes a tombstone), and any failure to hold it is the timer, said once.
/// ⚠ **Direct arm only**: the Worker arm has no remote subscribe and stays on
/// the timer — logged once per folder.
pub struct KeptSync {
    watch: Box<dyn crate::port::Watch>,
    peer_id: String,
    next_at: f64,
    bells: std::rc::Rc<std::cell::RefCell<Bells>>,
    /// Pairs rung since the last tick — written by the subscription
    /// callback, which may run on any thread natively, hence the lock.
    rung: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<Pair>>>,
    /// Rung and not yet served: when each first rang.
    pending: std::collections::BTreeMap<Pair, f64>,
    /// When each pair's last doorbell sync started.
    last_rung_sync: std::collections::BTreeMap<Pair, f64>,
    doorbell: bool,
}

/// One background sync's worth of work: subscriptions to ask for, and syncs
/// to run. Built by [`KeptSync::plan`] (which needs the port), run by
/// [`SyncJob::run`] (which must not hold it).
struct SyncJob {
    asks: Vec<(Pair, Source, crate::port::Subscribing)>,
    syncs: Option<Syncs>,
    bells: std::rc::Rc<std::cell::RefCell<Bells>>,
}

struct Syncs {
    dispatch: DispatchHandle,
    own: Vec<crate::share::Share>,
    occupied: std::collections::BTreeSet<String>,
    ask: Vec<(String, crate::port::Renewing)>,
    /// `(our folder, whose, renew, rung)` — `rung`: the doorbell asked for it.
    jobs: Vec<(String, Source, crate::port::Renewing, bool)>,
}

impl SyncJob {
    async fn run(self) {
        for (pair, source, ask) in self.asks {
            let result = within(DOORBELL_ASK_GIVE_UP_MS, ask).await;
            self.bells.borrow_mut().answered(&pair, &source, result);
        }
        let Some(s) = self.syncs else { return };
        // A follow-back found here is synced next tick (its renew is built
        // where the port is); the new record dirties the prefix, so that is
        // FIRST_SYNC_MS away, not 30 s.
        if !s.ask.is_empty() {
            let _ = discover_follow_backs(&s.dispatch, &s.own, &s.occupied, s.ask).await;
        }
        for (id, source, renew, rung) in s.jobs {
            let done = match &source {
                Source::Kept(k) => sync_once(&s.dispatch, &id, k, renew).await,
                Source::Member(remote) => sync_member_once(&s.dispatch, &id, remote, renew).await,
            };
            if let Some((report, _)) = done {
                self.bells.borrow_mut().after_sync(&(id, source.from().to_string()), &report, rung);
            }
        }
    }
}

impl KeptSync {
    pub fn new(port: &dyn crate::port::FolderPeer) -> Self {
        let peer_id = &port.peer_id();
        let watch = port.watch(&[
            kept_prefix(peer_id),
            crate::members::members_prefix(peer_id),
            // `follow_back_for` reads our own shares synchronously (`D27`).
            entity_browser_convention::app_paths::shares_prefix(entity_browser_convention::app_paths::APP_ID, peer_id),
            // ⭐ `B-152`: a peer that keeps our folder subscribes to it (its doorbell),
            // and that record is bound in OUR tree — the one signal we get that a
            // copy now exists to follow back. Without it the follow-back is found on
            // the 30 s timer, and the other side's FIRST edit waits for it: measured
            // in two browsers, B saved 24.7 s before A's bell on B existed.
            subscribers_prefix(peer_id),
        ]);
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

    /// The peer this loop runs as.
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// Called every frame, or on a host's interval. Cheap unless a sync is due.
    /// The job runs on the host's spawner ([`crate::spawn::run_local`]).
    pub fn tick(&mut self, port: &dyn crate::port::FolderPeer, now: f64) {
        if let Some(job) = self.plan(port, now) {
            crate::spawn::run_local(job);
        }
    }

    /// ⭐ **What is due at `now`**: the timer's sync of every kept folder, or the
    /// doorbell's sync of the folders that rang, plus any subscription to ask
    /// for, as ONE future that does it and borrows nothing — so the port is
    /// needed to plan and never while it runs. Clock and spawn are the
    /// caller's, so a native test awaits this very decision with a real clock
    /// ([`tick`](Self::tick) spawns it).
    pub fn plan(&mut self, port: &dyn crate::port::FolderPeer, now: f64) -> Option<impl std::future::Future<Output = ()> + 'static> {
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
            self.everything(port)
        } else {
            self.what_rang(port, now)
        };
        let asks = self.asks(port);
        if asks.is_empty() && syncs.is_none() {
            return None;
        }
        Some(SyncJob { asks, syncs, bells: self.bells.clone() }.run())
    }

    /// The timer's sync: every kept folder, and the follow-back discovery.
    fn everything(&mut self, port: &dyn crate::port::FolderPeer) -> Option<Syncs> {
        let sources: Vec<(String, Source)> = list_kept(port, &self.peer_id)
            .into_iter()
            .map(|(id, k)| (id, Source::Kept(k)))
            .chain(crate::members::list_members(port, &self.peer_id).into_iter().map(|(id, remote)| (id, Source::Member(remote))))
            .collect();
        self.keep_bells_for(&sources);
        let own = crate::share::own_shares(port, &self.peer_id);
        let versioned_out = own.iter().any(|s| s.versions);
        if sources.is_empty() && !versioned_out {
            self.pending.clear();
            return None;
        }
        let occupied = occupied(port, &self.peer_id);
        let dispatch = port.dispatch()?;
        // What rang is served by this sync — unless that folder is mid-sync,
        // in which case the ring is for after it (the change may have landed
        // after that sync read their head).
        let mut rang = std::collections::BTreeSet::new();
        self.pending.retain(|pair, _| {
            if is_syncing(&pair.0) {
                return true;
            }
            rang.insert(pair.clone());
            false
        });
        let renew_for = |from: &str| port.renew(from);
        let jobs = sources
            .into_iter()
            .map(|(id, source)| {
                let renew = renew_for(source.from());
                let by_doorbell = rang.contains(&(id.clone(), source.from().to_string()));
                (id, source, renew, by_doorbell)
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
    fn what_rang(&mut self, port: &dyn crate::port::FolderPeer, now: f64) -> Option<Syncs> {
        if self.pending.is_empty() {
            return None;
        }
        let bells = self.bells.borrow();
        // A ring for a pair no longer pulled is nobody's.
        self.pending.retain(|pair, _| bells.by_pair.contains_key(pair));
        let due: Vec<(Pair, Source)> = self
            .pending
            .iter()
            .filter(|(pair, rung_at)| {
                now >= **rung_at + DOORBELL_SETTLE_MS
                    && self.last_rung_sync.get(*pair).is_none_or(|last| now >= last + DOORBELL_MIN_GAP_MS)
                    && !is_syncing(&pair.0)
            })
            .filter_map(|(pair, _)| bells.by_pair.get(pair).map(|b| (pair.clone(), b.source.clone())))
            .collect();
        drop(bells);
        if due.is_empty() {
            return None;
        }
        let dispatch = port.dispatch()?;
        let jobs = due
            .into_iter()
            .map(|(pair, source)| {
                self.pending.remove(&pair);
                self.last_rung_sync.insert(pair.clone(), now);
                tracing::debug!(folder = %pair.0, from = %pair.1, "folder-sync: doorbell: syncing now");
                let renew = port.renew(&pair.1);
                (pair.0, source, renew, true)
            })
            .collect();
        Some(Syncs { dispatch, own: Vec::new(), occupied: Default::default(), ask: Vec::new(), jobs })
    }

    /// One bell per kept folder, following what the record says now. A folder
    /// no longer kept — or kept from somewhere else — loses its bell, and the
    /// handle's `Drop` unsubscribes.
    fn keep_bells_for(&mut self, sources: &[(String, Source)]) {
        let mut bells = self.bells.borrow_mut();
        bells.by_pair.retain(|pair, bell| {
            let still = sources.iter().any(|(id, s)| *id == pair.0 && s.from() == pair.1 && *s == bell.source);
            if !still && matches!(bell.state, BellState::Ringing { .. }) {
                tracing::info!(folder = %pair.0, from = %pair.1, "folder-sync: doorbell: no longer pulled; unsubscribed");
            }
            still
        });
        for (id, source) in sources {
            bells
                .by_pair
                .entry((id.clone(), source.from().to_string()))
                .or_insert_with(|| Bell { source: source.clone(), state: BellState::Idle });
        }
    }

    /// Build the subscribe for every bell that wants one.
    fn asks(&mut self, port: &dyn crate::port::FolderPeer) -> Vec<(Pair, Source, crate::port::Subscribing)> {
        if !self.doorbell {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut bells = self.bells.borrow_mut();
        let Bells { by_pair, said } = &mut *bells;
        for (pair, bell) in by_pair.iter_mut() {
            if !matches!(bell.state, BellState::Wanted) {
                continue;
            }
            let rung = self.rung.clone();
            let ours = pair.clone();
            let ring = move |_path: Option<String>| {
                rung.lock().unwrap_or_else(|e| e.into_inner()).insert(ours.clone());
            };
            match port.subscribe_remote(&pair.1, doorbell_pattern(&bell.source.follows(&pair.0)), Box::new(ring)) {
                Some(ask) => {
                    bell.state = BellState::Asking;
                    out.push((pair.clone(), bell.source.clone(), ask));
                }
                None => {
                    bell.state = BellState::Unavailable;
                    if said.insert(pair.clone()) {
                        tracing::info!(folder = %pair.0, from = %pair.1, "folder-sync: doorbell: this arm has no remote subscribe; the folder syncs on the 30 s timer");
                    }
                }
            }
        }
        out
    }

    /// How many doorbells are held now.
    #[cfg(any(test, feature = "test-rig"))]
    pub fn ringing(&self) -> usize {
        self.bells.borrow().by_pair.values().filter(|b| matches!(b.state, BellState::Ringing { .. })).count()
    }

    /// The control arm: no doorbell, the timer alone (what shipped before `B-152`).
    #[cfg(any(test, feature = "test-rig"))]
    pub fn without_doorbell(mut self) -> Self {
        self.doorbell = false;
        self
    }

    #[cfg(any(test, feature = "test-rig"))]
    pub fn next_timer_sync_at(&self) -> f64 {
        self.next_at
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
                let (blob, _) = crate::file_offer::chunk_bytes(format!("file {i}").as_bytes()).unwrap();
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
        use crate::file_offer::Held;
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
        let unreachable = format!("x (gave up after 10 attempts — {})", entity_browser_dispatch::remote_read::NO_PATH);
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
        let back = crate::share::decode_share(&crate::share::share_entity(&s).unwrap(), ME).unwrap();
        assert_eq!(back.copy_of, Some(CopyOf { peer: "Z".into(), folder: FB.into() }));
        let plain = crate::share::decode_share(&crate::share::share_entity(&mine_to("B", true)).unwrap(), ME).unwrap();
        assert_eq!(plain.copy_of, None, "no claim was made, so none may decode");
        let half = Share { copy_of: Some(CopyOf { peer: "Z".into(), folder: String::new() }), ..mine_to("B", true) };
        let back = crate::share::decode_share(&crate::share::share_entity(&half).unwrap(), ME).unwrap();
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
