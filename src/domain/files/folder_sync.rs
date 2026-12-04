//! ⭐⭐⭐ **Keep a folder another peer shared with us, on this peer** —
//! `APP-CONVENTION-FILES` F-11's *kept current*, as its two legs (`B-122`).
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_browser_files_host::folder_sync`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `WriterHandle`, a
//! window watch, or the app's words.

pub use entity_browser_files_host::folder_sync::*;

use entity_ecf::{to_ecf, Value};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_ecf::text;
use entity_entity::Entity;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::person_files::{self, SharedFolder};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::person_files::PullOutcome;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::person_files::FileRecord;

/// Every folder this peer keeps, as `(our folder id, whose it follows)` —
/// [`entity_browser_files_host::folder_sync::list_kept`] through the façade.
pub fn list_kept(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<(String, Kept)> {
    entity_browser_files_host::folder_sync::list_kept(&peers.folder_peer(me), me)
}

/// Our folders with any record, kept or stopped —
/// [`entity_browser_files_host::folder_sync::occupied`] through the façade.
/// Test-only since S4.1: the scheduler that used it reads through its port.
#[cfg(test)]
pub fn occupied(peers: &crate::adapters::entity::peers::Peers, me: &str) -> std::collections::BTreeSet<String> {
    entity_browser_files_host::folder_sync::occupied(&peers.folder_peer(me), me)
}

/// Mark `flag` whenever any folder's sync starts or ends. Dropped by itself
/// once its window is gone.
pub fn watch_syncing(flag: crate::adapters::entity::window_watch::DirtyFlag) {
    on_syncing_changed(move || {
        if flag.is_orphaned() {
            return false;
        }
        flag.mark();
        true
    });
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

/// Stop keeping a folder in sync: the record becomes a tombstone, **the folder
/// and its files stay**. What was synced is the person's now; deleting it is a
/// separate act.
pub fn stop_keeping(writer: &crate::adapters::entity::writer_handle::WriterHandle, me: &str, folder_id: &str) {
    if let Ok(stopped) = Entity::new(STOPPED_TYPE, to_ecf(&Value::Map(vec![]))) {
        writer.put(crate::app_paths::kept_folder_path(crate::app_paths::APP_ID, me, folder_id), stopped);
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

/// The last recorded answer for one kept folder; `None` before its first sync.
pub fn status(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str) -> Option<Status> {
    let path = crate::app_paths::folder_sync_status_path(crate::app_paths::APP_ID, me, folder_id);
    Status::from_entity(&peers.get_entity(me, &path)?)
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

        assert!(set_running_for_test("f-watch", true));
        assert!(watch.take_dirty(), "the start did not mark the window");
        assert!(!set_running_for_test("f-watch", true), "a second start of one folder must be refused");
        assert!(!watch.take_dirty(), "a refused start changed nothing, so it must not mark");
        assert!(set_running_for_test("f-watch", false));
        assert!(watch.take_dirty(), "the END did not mark the window: Syncing… would stay");

        drop(watch);
        set_running_for_test("f-watch", true);
        set_running_for_test("f-watch", false);
        assert_eq!(syncing_watchers(), 0, "a closed window's flag was kept");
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
        let pid = ks.peer_id().to_string();
        if let Some(job) = ks.plan(&peers.folder_peer(&pid), clock_ms()) {
            tokio::time::timeout(Duration::from_secs(20), job)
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
        let mut ks_a = KeptSync::new(&owner.folder_peer(&pid_a));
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
        let mut ks_b = KeptSync::new(&follower.folder_peer(&pid_b));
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
    /// ([`KeptSync::plan`] and awaiting what it returns), both ways; and the bell is
    /// dropped when the person stops syncing.
    ///
    /// The control arm is [`without_the_doorbell_an_edit_waits_for_the_timer`]:
    /// the same road with the doorbell off does not deliver inside the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_doorbell_brings_an_edit_over_in_seconds_both_ways() {
        let w = two_way().await;
        let mut ks_a = KeptSync::new(&w.owner.folder_peer(&w.pid_a));
        let mut ks_b = KeptSync::new(&w.follower.folder_peer(&w.pid_b));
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
        let mut ks_a = KeptSync::new(&w.owner.folder_peer(&w.pid_a)).without_doorbell();
        let mut ks_b = KeptSync::new(&w.follower.folder_peer(&w.pid_b)).without_doorbell();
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

    /// ⭐⭐⭐ **THE DESKTOP'S OWN PEER KEEPS A FOLDER, BY RUNNING ITS OWN LOOP,
    /// WITH NO WINDOW ANYWHERE** — `B-124` steps 2–3's central claim
    /// (`AUDIT-2026-11-26-f` §9 item 3), as a measurement rather than a
    /// reading. The claim it replaces is the one the audit retracted:
    /// *"the desktop keeps folders while its window is open"*, which was read
    /// from code and never run.
    ///
    /// **What makes this different from every other row in this module.** The
    /// others call [`sync`] — the one pass — directly. This one calls it
    /// **never**: the only thing driving work is [`KeptSync::plan`] plus
    /// awaiting the job it returns, which is precisely the loop, with
    /// the clock and the spawn in the caller where `plan`'s doc puts them. So
    /// a loop that decides there is nothing to do fails this gate while every
    /// other row stays green.
    ///
    /// **And the peer is B's shape, not a convenient one**
    /// ([`spawn_durable_peer_on_registry`]): built through
    /// `EntitySDK::builder()` with a stable keypair and a **SQLite tree on
    /// disk**, wrapped by `Peers::new_direct_from_sdk` — the road that needed
    /// `PeerContextBuilder::{handler, with_seed_policy}`,
    /// `EntitySDKBuilder::sqlite` and `PeerManager::from_sdk` to exist at all
    /// (core-rust `ae64ffb`, `8d5236c`).
    ///
    /// ⚠ **What it does NOT measure, stated so it is not read as done:** a
    /// process that restarts (the store is asserted on disk, not re-opened);
    /// the window being closed as opposed to absent; `src-tauri` itself, which
    /// still builds B with `PeerBuilder`; and the bytes reaching the person's
    /// **disk**, which is `local/files` and E3.
    #[tokio::test]
    async fn the_native_durable_peer_keeps_a_folder_by_running_its_own_loop() {
        let registry = MemoryTransportRegistry::new();
        let dir = tempfile::tempdir().expect("a temp dir");
        let db = dir.path().join("store.db");

        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (desktop, pid_b, _h_b) =
            crate::adapters::entity::peers::memory_transport_tests::spawn_durable_peer_on_registry(
                registry.clone(),
                &db,
            );
        tokio::task::yield_now().await;

        // ── A has a folder with bytes, and shares it with B, versions on.
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"from A", None, None, None).await.expect("placed");
        let writer_a = owner.writer_handle_for(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(
            &pid_a,
            &made.id,
            "Notes",
            vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)],
            NOW,
        )
        .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }

        // ── B dials A and records the keep. ⚠ B is the DIALLER on purpose:
        // the accepting side's app-level reads do not reuse the inbound
        // connection on this transport (`B-129`), and B is the side that reads.
        desktop.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("B dials A");
        let dispatch_b = desktop.dispatch_handle(&pid_b).expect("the desktop peer routed");
        let shared = SharedFolder {
            owner: pid_a.clone(),
            folder_id: made.id.clone(),
            label: "Notes".into(),
            versions: true,
            copy_of: None,
            unsettled: false,
        };
        let ours = keep(&dispatch_b, &shared).await.expect("kept");

        // The keep is a RECORD, not a transfer. If this were already present
        // the gate below would pass without a loop ever running.
        assert!(
            bytes_here(&dispatch_b, &desktop, &pid_b, &ours, "notes.md").await.is_none(),
            "the keep record alone brought the bytes over, so this gate cannot \
             attribute them to the loop"
        );

        // ── ⭐ The loop, and nothing but the loop.
        let mut kept_sync = KeptSync::new(&desktop.folder_peer(&pid_b));
        let mut now = NOW as f64;
        for _ in 0..6 {
            if let Some(job) = kept_sync.plan(&desktop.folder_peer(&pid_b), now) {
                job.await;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            // Past the first-sync delay each round, so the timer arm fires
            // rather than only the doorbell's.
            now += FIRST_SYNC_MS + 100.0;
        }

        // ⛔ BYTES, not a listing and not a merge status: a folder is kept only
        // when leg 2 finished, and a name with no bytes is exactly the false
        // sentence `B-122` measured.
        assert_eq!(
            bytes_here(&dispatch_b, &desktop, &pid_b, &ours, "notes.md").await.as_deref(),
            Some(b"from A".as_slice()),
            "the desktop peer's own loop did not bring the folder's bytes over"
        );
        assert_eq!(
            names(&desktop, &pid_b, &ours),
            vec!["notes.md".to_string()],
            "the records leg did not land either"
        );
        assert!(
            db.exists(),
            "the peer that kept it has no tree on disk — then nothing here \
             outlives the process"
        );
    }
}
