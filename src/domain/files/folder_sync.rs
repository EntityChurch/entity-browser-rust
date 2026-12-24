//! ⭐⭐⭐ **Keep a folder current on this peer, from each of its other members** —
//! `APP-CONVENTION-FILES` F-11's *kept current*, as its two legs (`B-122`), on
//! A6-1's model: one folder, the same id at every member.
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_sdk_files::folder_sync`
//! and `::members`, `DESIGN-2026-11-27-a` slice 5), re-exported below, **with the
//! module's full doc**. What stays here takes the app's `Peers` façade, a window
//! watch, or the app's words.

pub use entity_sdk_files::folder_sync::*;
pub use entity_sdk_files::members::{join, stop_syncing, JoinRefused};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::dispatch_ext::DispatchExt;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_sdk_files::members::add_member;

#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;

#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::person_files;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::person_files::{FileRecord, PullOutcome, SharedFolder};

/// Every `(folder id, remote)` this peer pulls —
/// [`entity_sdk_files::members::list_members`] through the façade.
pub fn members(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<(String, String)> {
    entity_sdk_files::members::list_members(&peers.folder_peer(me), me)
}

/// The remotes this peer pulls `folder_id` from.
pub fn members_of(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str) -> Vec<String> {
    entity_sdk_files::members::members_of(&peers.folder_peer(me), me, folder_id)
}

/// The prefix a surface subscribes so [`members`] answers on the Worker arm (`D27`).
/// Who shared `folder_id` with this peer — `None` for one made here
/// ([`entity_sdk_files::members::origin_of`]).
pub fn origin_of(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str) -> Option<String> {
    entity_sdk_files::members::origin_of(&peers.folder_peer(me), me, folder_id)
}

pub fn members_prefix(peer_id: &str) -> String {
    entity_sdk_files::members::members_prefix(peer_id)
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

/// ⭐⭐ **One run for one (folder, remote): pull, then hold every byte.**
///
/// The byte pass runs **even when the pull is refused**: it asks our own store
/// first, so with the remote away it still answers *which files are here* —
/// and that answer, not the pull's, is what decides [`SyncReport::kept`].
///
/// ⭐ **`renew` is awaited only if the pull is refused**, and then the pull runs
/// once more — `B-104`'s shape, as *Shared with me* does it. The case it exists
/// for is the ordinary one: the other member turned on *let them keep it in
/// sync* after we connected, so our connection's grant has no `revision:fetch`
/// in it until it is renewed. A renew that fails leaves the first refusal standing.
#[cfg(test)]
pub async fn sync<R>(dispatch: &DispatchHandle, folder_id: &str, remote: &str, renew: R) -> SyncReport
where
    R: std::future::Future<Output = Result<String, String>>,
{
    sync_member(dispatch, folder_id, remote, renew, Hold::Respect).await
}

/// The last recorded answer for one kept folder's run with `remote`; `None`
/// before that member's first sync.
pub fn status(peers: &crate::adapters::entity::peers::Peers, me: &str, folder_id: &str, remote: &str) -> Option<Status> {
    let path = crate::app_paths::folder_sync_status_path(crate::app_paths::APP_ID, me, folder_id, remote);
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
            if is_record(&path) {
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
        person_files::set_merge_rule(&dispatch_a, &made.id, person_files::MergeRule::choose()).await.expect("rule");
        let big = noise(4_500_000, 7);
        for (rel, bytes) in [("notes.md", b"the notes".to_vec()), ("trip/photo.bin", b"PHOTO".to_vec()), ("big.bin", big.clone())] {
            person_files::place_bytes(&dispatch_a, &made.id, rel, &bytes, None, None, None).await.expect("placed");
        }

        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let live = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Holiday".into(), versions: false, unsettled: false };
        assert_eq!(join(&dispatch_b, &live).await, Err(JoinRefused::LiveViewOnly));
        assert!(members(&follower, &pid_b).is_empty(), "a refused join wrote a record");

        // ── 1. Join it: the same id, one member record, and nothing else yet.
        let shared = SharedFolder { versions: true, ..live };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        assert_eq!(ours, made.id, "A7-1: one folder, the same id at every member");
        let joined = members(&follower, &pid_b);
        assert_eq!(joined, vec![(ours.clone(), pid_a.clone())]);
        let k = joined[0].1.clone();

        let unrenewed = sync(&dispatch_b, &ours, &k, async { Err::<String, String>("not renewing".into()) }).await;
        let PullOutcome::Refused(refusal) = &unrenewed.pull else {
            panic!("a pull under the live-view grant was not refused, so this road no longer proves the renew: {:?}", unrenewed.pull)
        };
        // ⭐ `B-362` R4: the REMOTE refused, and the codes say so — `remote_refused` with its own
        // 403 (H-14 row 3), read off the answer, never off the sentence.
        assert_eq!(
            (refusal.status, refusal.code.as_deref(), refusal.remote_status),
            (Some(502), Some("remote_refused"), Some(403)),
            "{refusal:?}"
        );
        assert_eq!(Failure::of(&unrenewed.pull, false), Some(Failure::Refused), "{refusal:?}");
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
        writer_a.remove_detached(person_files::file_path(&pid_a, &made.id, "trip/photo.bin"));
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

        resolve(&dispatch_b, &ours, std::slice::from_ref(&k), &open[0], Side::Theirs, "conflict copy").await.expect("resolve");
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
        let (_, before) = sync_member_once(&dispatch_b, &ours, &k, renew(), Hold::Respect).await.expect("not already running");
        assert!(before.kept && before.current && before.landed, "{before:?}");
        h_a.abort();
        let _ = h_a.await;
        drop(owner);
        let (away, status) = sync_member_once(&dispatch_b, &ours, &k, renew(), Hold::Respect).await.expect("not already running");
        eprintln!("[keep] owner away = {:?}", away.pull);
        assert!(!away.current() && !away.kept(), "a refused pull reported this folder current: {:?}", away.pull);
        assert!(away.all_held(), "with the owner away the bytes stopped being here: {:?}", away.missing);
        assert!(status.kept && !status.current, "kept-not-current was not recorded: {status:?}");
        assert_eq!(super::status(&follower, &pid_b, &ours, &k), Some(status), "the recorded status is not what was read back");
        assert_eq!(away.fetched_chunks, 0);
        assert!(bytes_here(&dispatch_b, &follower, &pid_b, &ours, "big.bin").await.is_some());
        h_b.abort();
    }

    /// ⭐ `B-214`: a member reached whose folder has **versions off** is told
    /// apart from one that no longer has the folder. Its record is readable and
    /// its pull answers `remote_empty`; the status says *unversioned*, never
    /// *current*, and never *no longer has this folder* (workbench-go's follower
    /// at `aa5284e`, `-28-e` `BW-28e-1`).
    #[tokio::test]
    async fn a_member_whose_folder_has_versions_off_is_unversioned_not_gone() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        // A holds the folder, record and one file, and has never versioned it.
        let id = "0123456789abcdef0123456789abcdef".to_string();
        assert!(person_files::valid_folder_id(&id));
        dispatch_a
            .put(person_files::folder_record_path(&pid_a, &id), person_files::Folder::labelled("Holiday").to_entity().unwrap())
            .await
            .expect("A's folder record");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(
            &pid_a,
            &id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)],
            NOW,
        )
        .with_versions(true);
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
        let renew = || follower.renew_peer(&pid_b, &pid_a);

        let (report, status) = sync_member_once(&dispatch_b, &id, &pid_a, renew(), Hold::Respect).await.expect("not already running");
        eprintln!("[keep] a remote with versions off = {:?}, status {status:?}", report.pull);
        assert!(matches!(report.pull, PullOutcome::RemoteEmpty), "the pull did not answer remote_empty: {:?}", report.pull);
        assert!(report.remote_unversioned, "their record is readable, so this is versions off, not gone");
        assert!(!status.current && status.unversioned, "{status:?}");
        assert!(status.why.as_deref().is_some_and(|w| w.contains("versions off")), "{status:?}");
        assert_eq!(super::status(&follower, &pid_b, &id, &pid_a), Some(status), "the recorded status is not what was read back");
        h_a.abort();
        h_b.abort();
    }

    /// ⭐⭐ `B-234` item 2, **measured 2026-11-30 (e)**: the *Device
    /// authorizations* card's Authorize and folder **Share** both wrote
    /// `system/capability/policy/{hex}` for the same person, and `configure`
    /// REPLACES an entry. Driven on one owner, with the card's call exactly as
    /// `handle_authorize_peer` sent it (`build_authorize_params`, the hex key it
    /// reads off `session/*`):
    ///
    /// | after | the entry's handlers |
    /// |---|---|
    /// | Share | `app/files`, `system/revision`, `system/subscription`, `system/tree` |
    /// | the card's Authorize | `local/files` only: **the share's grants gone** |
    /// | the next share pass | the share's again: **the card's gone**, its tokens revoked |
    ///
    /// ⇒ **The share reconcile is the one writer of a person's policy entry**,
    /// and owns it whole. That is what this gate holds. The card's writer was
    /// retired for it (`REFERENCE-CONNECTIONS-UI` §5).
    #[tokio::test]
    async fn the_share_pass_owns_a_persons_policy_entry_whole() {
        use entity_sdk_files::share::{decode_policy_entry_grants, policy_entry_path};
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let id = "0123456789abcdef0123456789abcdef".to_string();
        dispatch_a
            .put(person_files::folder_record_path(&pid_a, &id), person_files::Folder::labelled("Holiday").to_entity().unwrap())
            .await
            .expect("A's folder record");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(
            &pid_a,
            &id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)],
            NOW,
        )
        .with_versions(true);
        let key = crate::domain::share::policy_key_for(&pid_b);
        let mut reconcile = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share encodes");
        for _ in 0..4 {
            if reconcile.sync_awaited(&owner).await.wrote.iter().any(|(k, _)| *k == key) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let entry = || {
            let e = owner.get_entity(&pid_a, &policy_entry_path(&pid_a, &key)).expect("an entry");
            decode_policy_entry_grants(&e).expect("decodes")
        };
        let handlers = |g: &[entity_capability::GrantEntry]| -> Vec<String> {
            let mut h: Vec<String> = g.iter().flat_map(|g| g.handlers.include.clone()).collect();
            h.sort();
            h.dedup();
            h
        };
        let shared = entry();
        eprintln!("[policy] after Share: {:?}", handlers(&shared));
        assert!(handlers(&shared).iter().any(|h| h.contains("revision")), "fixture: the share wrote its grants");

        // The card: Authorize, pull only, keyed as `session/*` keys it (hex).
        let params = crate::adapters::desktop::backend_auth::build_authorize_params(
            &pid_a,
            &key,
            crate::adapters::desktop::backend_auth::GrantProfile::FileTransfer,
        )
        .unwrap();
        let r = dispatch_a.execute("system/capability".into(), "configure".into(), params, Default::default()).await.expect("configure ran");
        assert!(r.status < 400, "configure refused: {}", r.status);
        let after_card = entry();
        eprintln!("[policy] after the card's Authorize: {:?}", handlers(&after_card));

        // The next reconcile pass — the share set is unchanged.
        reconcile.sync_awaited(&owner).await;
        let after_pass = entry();
        eprintln!("[policy] after the next share pass: {:?}", handlers(&after_pass));

        assert!(!handlers(&after_card).iter().any(|h| h.contains("revision")), "configure no longer replaces? the measurement changed: {:?}", handlers(&after_card));
        assert_eq!(after_pass, shared, "the share pass did not restore exactly what the shares ask for");
        drop(follower);
        h_a.abort();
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
        person_files::set_merge_rule(&dispatch_a, &made.id, person_files::MergeRule::choose()).await.expect("rule");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"base", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "P", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW).with_versions(true);
        let mut reconcile = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share encodes");
        for _ in 0..4 { reconcile.sync_awaited(&owner).await; crate::adapters::entity::dispatch_handle::delay_ms(20).await; }
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let renew = || follower.renew_peer(&pid_b, &pid_a);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "P".into(), versions: true, unsettled: false };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        let k = members(&follower, &pid_b)[0].1.clone();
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
            let cmp = compare(&dispatch_b, std::slice::from_ref(&k), &open[0]).await.expect("compare");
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
            let copy = resolve(&dispatch_b, &ours, std::slice::from_ref(&k), &open[0], side, "conflict copy").await.expect("resolve");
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

    /// ⭐⭐⭐ **Two-way: B joins A's folder, A's person adds B as a member, and an
    /// edit on either side reaches the other — and then it settles.**
    ///
    /// The road is the product's: B's [`join`] shares the folder back to A, and A
    /// pulls from B only because A's own act ([`add_member`]) wrote the record.
    /// Nothing B supplies makes A pull (A7-2).
    /// ⛔⛔ **One member joining to edit widens NOBODY ELSE** (11-29 (b)).
    ///
    /// Until the role moved onto the member, [`add_member`] — the road both a
    /// person's *Add to my files* and the `join` handler take — wrote
    /// `.with_versions(true)` over the whole share: Ana, invited to view, was
    /// handed F-12's versions grant (every retained past version, deleted files
    /// included) the moment Bob joined, and nobody chose it. Control arm: the
    /// shipped shape, applied to the same share, does widen Ana.
    #[tokio::test]
    async fn a_member_who_joins_to_edit_widens_nobody_else() {
        let registry = MemoryTransportRegistry::new();
        let (peers, me, _h) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch = peers.dispatch_handle(&me).expect("routed");
        let made = person_files::create_folder(&dispatch, "Notes").await.expect("a folder");
        let (ana, bob) = ("2KAnaPeer", "2KBobPeer");
        let viewing = crate::domain::share::Share::folder(&me, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(ana, NOW)], NOW);
        let writer = peers.dispatch_handle(&me).expect("writer");
        crate::domain::share::publish_share(&writer, &me, &viewing).expect("share");
        for _ in 0..20 {
            if !crate::domain::share::read_own_shares(&peers, &me).is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(10).await;
        }

        add_member(&dispatch, &made.id, bob, "Notes").await.expect("Bob joins to edit");

        let share = crate::domain::share::read_own_shares(&peers, &me)
            .into_iter()
            .find(|s| s.id() == crate::domain::share::Share::folder_share_id(&me, &made.id))
            .expect("the folder's share");
        assert_eq!(share.grantees(), [ana, bob], "both are on it, in order");
        assert!(share.versions_for(bob), "Bob joined to edit: {share:?}");
        assert!(!share.versions_for(ana), "⛔ Ana was invited to VIEW and was widened to the versions grant: {share:?}");
        let entries = crate::domain::share::policy_entries(std::slice::from_ref(&share), &me, &[]);
        let revision = |key: &str| {
            entries.iter().find(|(k, _)| k == key).is_some_and(|(_, g)| g.iter().any(|g| g.handlers.include == ["system/revision"]))
        };
        assert!(revision(bob) && !revision(ana), "the derived grants follow each member's role: {entries:?}");
        // Control: the shape this replaced, over the same audience, widens Ana.
        assert!(share.with_versions(true).versions_for(ana), "control arm: a share-wide flag reaches every member");
    }

    /// ⛔⛔ **A share that comes back round does not change who made the folder**
    /// (11-30 (i), the operator's three-peer hand run). A makes a folder; it goes
    /// round H and C; C's share of it reaches A, and A's person presses *Add*.
    /// Joining is a second road to pull from; it must not record C as the one
    /// who shared it with A, or A is shown *Leave* on its own folder and Stop no
    /// longer withdraws A's share. Control arm: a folder NOT held here does
    /// record who it came from.
    #[tokio::test]
    async fn joining_a_folder_already_held_here_keeps_its_origin() {
        let registry = MemoryTransportRegistry::new();
        let (peers, me, _h) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch = peers.dispatch_handle(&me).expect("routed");
        let made = person_files::create_folder(&dispatch, "Pictures").await.expect("a folder");
        let carol = "2KCarolPeer";
        let back = SharedFolder { owner: carol.into(), folder_id: made.id.clone(), label: "Pictures".into(), versions: true, unsettled: false };

        entity_sdk_files::members::join(&dispatch, &back).await.expect("the join runs");
        assert_eq!(
            entity_sdk_files::members::origin_of_async(&dispatch, &made.id).await.expect("read"),
            None,
            "⛔ the folder made here now says Carol shared it with us"
        );
        assert_eq!(
            entity_sdk_files::members::members_of(&peers.folder_peer(&me), &me, &made.id),
            [carol],
            "the join still adds the second road to pull from"
        );

        // Control: a folder that is not here yet records who shared it.
        let theirs = SharedFolder { owner: carol.into(), folder_id: person_files::mint_folder_id(), label: "Trip".into(), versions: true, unsettled: false };
        entity_sdk_files::members::join(&dispatch, &theirs).await.expect("the join runs");
        assert_eq!(
            entity_sdk_files::members::origin_of_async(&dispatch, &theirs.folder_id).await.expect("read").as_deref(),
            Some(carol),
            "control arm: a joined folder records who shared it"
        );
    }

    #[tokio::test]
    async fn a_kept_folder_syncs_both_ways_and_settles() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        // *Let me choose*: the hold and the conflict below need it since DRAFT 6.
        person_files::set_merge_rule(&dispatch_a, &made.id, person_files::MergeRule::choose()).await.expect("rule");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b);
        assert!(
            back.iter().any(|s| s.versions_for(&pid_a)
                && s.grantees() == [pid_a.as_str()]
                && matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if *p == person_files::folder_prefix(&pid_b, &made.id))),
            "joining did not share the folder back to A, versions on: {back:?}"
        );
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = pid_a.clone();
        let first = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(first.kept(), "{first:?}");

        // ── A's person adds B as a member: A's own act, the only road to A pulling.
        assert!(members(&owner, &pid_a).is_empty(), "B's join made A pull from B: a pairing derived from what B supplied (A7-2)");
        add_member(&dispatch_a, &made.id, &pid_b, "Notes").await.expect("A adds B");
        let k_a = pid_b.clone();
        assert_eq!(members(&owner, &pid_a), vec![(made.id.clone(), k_a.clone())]);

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
        let writer_b = follower.dispatch_handle(&pid_b).expect("writer");
        writer_b.remove_detached(person_files::file_path(&pid_b, &fb, "todo.md"));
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
        // pull from B HOLDS — A keeps its own edit, and is told why.
        let back = crate::domain::share::read_own_shares(&follower, &pid_b).into_iter().find(|s| matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if *p == person_files::folder_prefix(&pid_b, &made.id))).expect("B's share back");
        assert!(back.unsettled, "B has a conflict open and its share back does not say so");
        let held = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(matches!(held.pull, PullOutcome::Held(_)), "A pulled B's unsettled head: {:?}", held.pull);
        assert_eq!(bytes_here(&dispatch_a, &owner, &pid_a, &made.id, "notes.md").await.as_deref(), Some(b"v4 from A".as_slice()));
        let st = Status::after(&held, None);
        assert!(st.waiting && !st.current, "{st:?}");
        // ⭐ B-136 §5: the person's escape. *Take theirs anyway* pulls past the
        // mark once — A lands on B's merge — and the next plain sync holds again.
        let taken = sync_member(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b), Hold::TakeAnyway).await;
        assert!(taken.current(), "take-anyway did not pull B's head: {:?}", taken.pull);
        let again = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
        assert!(matches!(again.pull, PullOutcome::Held(_)), "take-anyway outlived its one sync: {:?}", again.pull);
        let copy = resolve(&dispatch_b, &fb, std::slice::from_ref(&k_b), &open[0], Side::Both, "conflict copy").await.expect("keep both");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b).into_iter().find(|s| matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if *p == person_files::folder_prefix(&pid_b, &made.id))).expect("B's share back");
        assert!(!back.unsettled, "B settled and its share back still says unsettled");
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

        // ── A stops syncing with B: A's record goes, B leaves A's share, and the
        // folder and its files stay.
        stop_syncing(&dispatch_a, &members_of(&owner, &pid_a, &made.id), &made.id).await.expect("A stops");
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        assert!(members(&owner, &pid_a).is_empty(), "a stopped folder is still pulled");
        assert!(
            crate::domain::share::read_own_shares(&owner, &pid_a).iter().all(|s| !s.grantees().contains(&pid_b.as_str())),
            "A stopped syncing with B and still shares the folder with B"
        );
        assert_eq!(names(&owner, &pid_a, &made.id), ["notes (conflict copy).md", "notes.md"], "stopping removed the person's files");
    }

    /// Two members of one folder, set up by the product's road (the first half
    /// of [`a_kept_folder_syncs_both_ways_and_settles`]): A shares `Notes` with
    /// versions, B joins it (sharing it back), and A's person adds B. One id:
    /// `folder_a == folder_b`, kept as two names so each side reads as its own.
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = pid_a.clone();
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        add_member(&dispatch_a, &made.id, &pid_b, "Notes").await.expect("A adds B");
        TwoWay { owner, follower, pid_a, pid_b, dispatch_a, dispatch_b, folder_a: made.id, folder_b: fb, _hosts: (h_a, h_b) }
    }

    /// Put `rule` in the folder's next merge base (`B-362` R3): A's person sets
    /// it and B takes it, so both heads descend from a version that holds it.
    /// Set at both without the exchange, it would decide nothing (R-4).
    async fn rule_in_base(w: &TwoWay, rule: &person_files::MergeRule) {
        person_files::set_merge_rule(&w.dispatch_a, &w.folder_a, rule.clone()).await.expect("rule");
        let took = sync(&w.dispatch_b, &w.folder_b, &w.pid_a, w.follower.renew_peer(&w.pid_b, &w.pid_a)).await;
        assert!(took.current(), "fixture: B took the rule: {:?}", took.pull);
        let held = w.follower.get_entity(&w.pid_b, &person_files::merge_rule_path(&w.pid_b, &w.folder_b)).map(|e| e.content_hash);
        assert_eq!(held, Some(rule.to_record().unwrap().content_hash), "fixture: B holds the rule");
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
        let big = crate::domain::files::file_offer::declared_manifest(&[crate::base::bytes::MAX_OFFER_BYTES + 1], &[chunk]);
        let ns_a = crate::domain::files::file_offer::namespace_resource_for(&w.pid_a, person_files::NAMESPACE);
        crate::domain::files::file_offer::ingest_batch(&w.dispatch_a, &ns_a, Some(&big), Vec::new()).await.unwrap();
        // The owner's record names it — the folder road serves only what a record
        // at the path names — and understates its size, so only the manifest tells.
        let record = FileRecord { content: big.content_hash, size: Some(1), executable: false, media_type: None, modified_at: None };
        w.dispatch_a.put(person_files::file_path(&w.pid_a, &w.folder_a, "big.bin"), person_files::legacy_record_entity(&record)).await.unwrap();
        person_files::mark_delivered(&w.dispatch_a, &w.folder_a, &big.content_hash).await.unwrap();
        let writer_b = w.follower.dispatch_handle(&w.pid_b).unwrap();
        let _ = real;
        assert!(!writer_b.content_has(&chunk), "fixture: B does not hold the chunk yet");

        let path = person_files::file_path(&w.pid_a, &w.folder_a, "big.bin");
        let source = crate::domain::files::file_offer::Holder::File { peer: &w.pid_a, path: &path, blob: big.content_hash };
        let err = crate::domain::files::file_offer::hold_into(&w.dispatch_b, source, "", person_files::NAMESPACE, &big.content_hash)
            .await
            .expect_err("over the limit");
        assert!(err.text().contains("files up to 16.0 MB are supported"), "{err}");
        assert!(!writer_b.content_has(&chunk), "no chunk of it was kept");
        assert!(!writer_b.content_has(&big.content_hash), "and no manifest");

        let err = person_files::read_peer_file_bytes(&w.dispatch_b, &w.pid_a, &w.folder_a, "big.bin", &record).await.expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "a read-through refuses it too: {err}");

        // A record that states its size is refused before anything is asked:
        // its bytes are held nowhere, so a hold that asked would say *not held*.
        let (ghost, _) = crate::domain::files::file_offer::chunk_bytes(b"held by nobody").unwrap();
        let honest = FileRecord { content: ghost.content_hash, size: Some(crate::base::bytes::MAX_OFFER_BYTES + 1), executable: false, media_type: None, modified_at: None };
        let kept = w.pid_a.clone();
        let err = hold(&w.dispatch_b, std::slice::from_ref(&kept), &w.folder_b, "ghost.bin", &honest).await.expect_err("over the limit");
        assert!(err.text().contains("files up to 16.0 MB are supported"), "{err}");
    }

    /// ⛔⛔ **`FILES-BARE-HASH`, F-6's falsifier** (`APP-CONVENTION-FILES` §6): a
    /// member binds, in the folder it syncs, a record naming the hash of a file
    /// the owner holds in a folder that member cannot read. **The record is
    /// listed, and has no bytes** — not kept at the owner, not read by the
    /// owner's own surface, not served through the folder. Before the ledger,
    /// the owner walked the hash locally, called it *held*, and served it
    /// (2026-11-29). ⭐ The control: the same member's real edit, whose bytes it
    /// sent, is kept, read and served.
    #[tokio::test]
    async fn a_record_naming_a_hash_its_writer_never_sent_is_listed_and_has_no_bytes() {
        let w = two_way().await;
        let secret = person_files::create_folder(&w.dispatch_a, "Private").await.expect("a private folder");
        let raw = noise(5000, 0xf6);
        let held = person_files::place_bytes(&w.dispatch_a, &secret.id, "diary.txt", &raw, None, None, None).await.expect("placed");
        let writer_b = w.follower.dispatch_handle(&w.pid_b).unwrap();
        assert!(!writer_b.content_has(&held.content), "fixture: B never held the private file");

        // B, a member A pulls from, binds the bare hash in its copy, and a real file beside it.
        w.dispatch_b.put(person_files::file_path(&w.pid_b, &w.folder_b, "stolen.txt"), held.entry().to_entity().unwrap()).await.unwrap();
        let real = person_files::place_bytes(&w.dispatch_b, &w.folder_b, "real.txt", b"B wrote this", None, None, None).await.expect("B adds");
        let report = sync(&w.dispatch_a, &w.folder_a, &w.pid_b, w.owner.renew_peer(&w.pid_a, &w.pid_b)).await;

        assert!(names(&w.owner, &w.pid_a, &w.folder_a).contains(&"stolen.txt".to_string()), "premise: the pull bound B's record at A: {report:?}");
        assert!(report.missing.iter().any(|(rel, _)| rel == "stolen.txt"), "A called a record whose bytes B never sent kept: {report:?}");
        assert_eq!(bytes_here(&w.dispatch_a, &w.owner, &w.pid_a, &w.folder_a, "stolen.txt").await, None, "A's own surface read another folder's bytes");
        let served = person_files::read_peer_file_bytes(&w.dispatch_b, &w.pid_a, &w.folder_a, "stolen.txt", &held).await;
        assert!(served.is_err(), "A served its private file through the shared folder");
        assert!(!writer_b.content_has(&held.content), "a chunk of the private file reached B");

        // Control: what B did send.
        assert!(!report.missing.iter().any(|(rel, _)| rel == "real.txt"), "B's real edit was not kept: {report:?}");
        assert_eq!(bytes_here(&w.dispatch_a, &w.owner, &w.pid_a, &w.folder_a, "real.txt").await.as_deref(), Some(b"B wrote this".as_slice()));
        let back = person_files::read_peer_file_bytes(&w.dispatch_b, &w.pid_a, &w.folder_a, "real.txt", &real).await;
        assert_eq!(back.as_deref().ok(), Some(b"B wrote this".as_slice()), "A did not serve what B delivered: {back:?}");
        // And the private file is still A's to read where it was placed.
        assert_eq!(bytes_here(&w.dispatch_a, &w.owner, &w.pid_a, &secret.id, "diary.txt").await.as_deref(), Some(raw.as_slice()));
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
        let writer_b = w.follower.dispatch_handle(&w.pid_b).unwrap();
        assert!(!writer_b.content_has(&first.content), "fixture: B does not hold v1 yet");

        let kept = w.pid_a.clone();
        // The direct ask is the premise: without it this measures nothing.
        let path = person_files::file_path(&w.pid_a, &w.folder_a, "draft.md");
        let direct = crate::domain::files::file_offer::Holder::File { peer: &w.pid_a, path: &path, blob: first.content };
        let why = crate::domain::files::file_offer::hold_into(&w.dispatch_b, direct, "", person_files::NAMESPACE, &first.content)
            .await
            .expect_err("premise: their draft.md no longer serves v1");
        assert!(why.is_not_served(), "premise: answered as not held: {why}");

        hold(&w.dispatch_b, std::slice::from_ref(&kept), &w.folder_b, "draft.md", &first).await.expect("held through renamed.md");
        assert!(writer_b.content_has(&first.content), "v1's bytes are held here");

        // Control: a version none of their paths holds.
        let (ghost, _) = crate::domain::files::file_offer::chunk_bytes(&noise(3000, 0x5a3)).unwrap();
        let nowhere = FileRecord { content: ghost.content_hash, size: Some(3000), executable: false, media_type: None, modified_at: None };
        let err = hold(&w.dispatch_b, std::slice::from_ref(&kept), &w.folder_b, "draft.md", &nowhere).await.expect_err("held nowhere");
        assert!(err.is_not_served(), "refused as not served: {err}");
    }

    /// ⭐⭐ **`FILES-DECLARATION-BESIDE` (FILES A14-5), the falsifier for A14-2**
    /// (`B-328` step 3): two devices save the same bytes apart, with different
    /// times. After both pull, **under either rule**: no conflict, one entry, each
    /// declaration at its own hash on both hosts, and every host shows the same
    /// time. Under F-2's record the time was in the entity, so the same bytes were
    /// two entities and this was a conflict on every save.
    ///
    /// **Falsify:** key the declaration by anything but its own hash (a fixed
    /// segment). Under `three-way` the two writers collide at one path; under
    /// `keep-both` the collision is absorbed into a kept copy, and only the key
    /// set says so — which is why both are asserted.
    #[tokio::test]
    async fn the_same_bytes_saved_apart_at_two_times_are_one_entry_and_no_conflict() {
        for rule in [person_files::MergeRule::keep_both(), person_files::MergeRule::choose()] {
            let w = two_way().await;
            rule_in_base(&w, &rule).await;
            let (k_a, k_b) = (w.pid_b.clone(), w.pid_a.clone());
            let a = person_files::place_bytes(&w.dispatch_a, &w.folder_a, "same.txt", b"the same bytes", None, Some(1_000), None).await.expect("A saves");
            let b = person_files::place_bytes(&w.dispatch_b, &w.folder_b, "same.txt", b"the same bytes", None, Some(2_000), None).await.expect("B saves");
            assert_eq!(a.content, b.content, "fixture: the same bytes");

            let sb = sync(&w.dispatch_b, &w.folder_b, &k_b, w.follower.renew_peer(&w.pid_b, &w.pid_a)).await;
            let sa = sync(&w.dispatch_a, &w.folder_a, &k_a, w.owner.renew_peer(&w.pid_a, &w.pid_b)).await;
            assert!(sb.conflicts.is_empty() && sa.conflicts.is_empty(), "{rule:?}: B<-A {:?} | A<-B {:?}", sb.pull, sa.pull);
            assert!(sb.current() && sa.current(), "{rule:?}: B<-A {:?} | A<-B {:?}", sb.pull, sa.pull);

            let key_of = |ms| person_files::floor_key(&person_files::Declaration { media_type: None, modified_at: Some(ms) }.to_entity().unwrap()).unwrap();
            let want: std::collections::BTreeSet<String> = [key_of(1_000), key_of(2_000)].into();
            let mut seen = Vec::new();
            for (peers, pid, folder) in [(&w.owner, &w.pid_a, &w.folder_a), (&w.follower, &w.pid_b, &w.folder_b)] {
                let entry = peers.get_entity(pid, &person_files::file_path(pid, folder, "same.txt")).expect("bound");
                assert_eq!(entry.entity_type, person_files::BUNDLE_FILE_TYPE);
                let at = person_files::declared_prefix(&person_files::folder_prefix(pid, folder), &person_files::floor_key(&entry).unwrap());
                let declared: std::collections::BTreeSet<String> =
                    peers.tree_listing(pid, &at).into_iter().filter_map(|e| e.path.strip_prefix(&at).map(str::to_string)).collect();
                assert_eq!(declared, want, "{rule:?}: {pid} does not hold both declarations at their own keys");
                let shown = person_files::read_folder(peers, pid, folder).files.into_iter().find(|f| f.rel == "same.txt").expect("listed").record.modified_at;
                seen.push((entry.content_hash, shown));
            }
            assert_eq!(seen[0].0, seen[1].0, "{rule:?}: one entry on both");
            let (ta, tb) = (seen[0].1, seen[1].1);
            assert_eq!(ta, tb, "{rule:?}: two hosts show two times for one file");
            assert!(matches!(ta, Some(1_000) | Some(2_000)), "{ta:?}");
        }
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
        let k = w.pid_a.clone();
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
        let k = w.pid_a.clone();
        // The records only, as a pull lands them, and then the owner goes.
        let pulled = person_files::pull_folder(&w.dispatch_b, &w.pid_a, &w.folder_a, &w.folder_b).await;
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
        let (asked, not_asked): (Vec<_>, Vec<_>) = away.missing.iter().partition(|(_, why)| !why.text().starts_with("not asked"));
        assert_eq!(asked.len(), 1, "more than one file asked an absent holder: {:?}", away.missing);
        assert!(asked[0].1.is_unreachable(), "the one ask gave up for a path: {}", asked[0].1);
        assert_eq!(not_asked.len(), 3, "{:?}", away.missing);
        assert!(took < Duration::from_secs(25), "one ladder is ~10 s; four would be ~40 s: {took:?}");
    }

    /// A real wall clock natively (`person_files::now_ms` is 0 off the browser).
    fn clock_ms() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_millis() as f64
    }

    /// ⭐ **The duty over the folder kind alone**, as every host's roster holds it since `B-358`
    /// (`KeptSync` retired): what the rows below drive, one look at a time, with the readings they take.
    struct FolderDuty {
        duty: entity_sdk_exchange::kept_current::KeptCurrent,
        kind: std::rc::Rc<entity_sdk_files::kept::FolderKind>,
        pid: String,
    }

    impl FolderDuty {
        fn new(port: &dyn entity_sdk_port::port::HostPeer) -> Self {
            Self::with(port, entity_sdk_files::kept::FolderKind::new())
        }
        /// The control arm: the duty's own triggers, no doorbell.
        fn without_doorbell(port: &dyn entity_sdk_port::port::HostPeer) -> Self {
            Self::with(port, entity_sdk_files::kept::FolderKind::without_doorbell())
        }
        fn with(port: &dyn entity_sdk_port::port::HostPeer, kind: entity_sdk_files::kept::FolderKind) -> Self {
            use entity_sdk_exchange::kept_current::{HostPorts, KeptCurrent, KeptKind};
            let kind = std::rc::Rc::new(kind);
            let kinds: Vec<std::rc::Rc<dyn KeptKind<HostPorts>>> = vec![kind.clone()];
            FolderDuty { duty: KeptCurrent::new(port, kinds), kind, pid: port.peer_id() }
        }
        fn peer_id(&self) -> &str {
            &self.pid
        }
        fn plan(&mut self, port: &dyn entity_sdk_port::port::HostPeer, now: f64) -> Option<entity_sdk::exchange::LocalBoxFuture<'static, ()>> {
            self.duty.plan(port, now)
        }
        fn ringing(&self) -> usize {
            self.kind.ringing()
        }
        /// When the next timer pass is due; `0` until the start-up pass has ended.
        fn next_timer_sync_at(&self) -> f64 {
            self.duty.next_timer_at().unwrap_or(0.0)
        }
    }

    /// One frame of the duty on one peer, with a real clock: plan, and run
    /// what is due to the end (the browser spawns it instead).
    async fn frame(ks: &mut FolderDuty, peers: &Peers) {
        let pid = ks.peer_id().to_string();
        if let Some(job) = ks.plan(&peers.folder_peer(&pid), clock_ms()) {
            tokio::time::timeout(Duration::from_secs(20), job)
                .await
                .expect("one pass ran for 20 s — a step is waiting on something that never answers");
        }
    }

    /// Run both peers' background jobs until `done`, or `budget_ms`. The
    /// milliseconds it took, or `None` if the budget ran out.
    async fn frames_until<F, Fut>(w: &TwoWay, ks_a: &mut FolderDuty, ks_b: &mut FolderDuty, budget_ms: u64, mut done: F) -> Option<u64>
    where
        F: FnMut(&FolderDuty, &FolderDuty) -> Fut,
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
    async fn past_the_first_timer_sync(w: &TwoWay, ks_a: &mut FolderDuty, ks_b: &mut FolderDuty, bells: usize) {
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

    /// ⭐ **`B-152`: a joiner's FIRST edit reaches the sharer in seconds** — the
    /// gap the two-browser run measured (B saved 24.7 s before A's bell on B
    /// existed). [`two_way`] cannot show it: both sides' records are written
    /// before any background job runs. Here A shared to sync with B (its member
    /// record is there, and its pulls from B fail, B holding nothing yet), A's job
    /// is past its first timer sync (the next ≥ 20 s away) when B joins, and B
    /// edits as soon as its own bell is held. Arrives only if B's subscribe on A
    /// brings A's own run forward (`subscribers_prefix`).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_first_edit_right_after_keeping_reaches_the_owner_in_seconds() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Notes", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
            .with_versions(true);
        let mut rec_a = crate::domain::share::ShareSync::new(&owner, &pid_a);
        crate::domain::share::publish_share(&writer_a, &pid_a, &share).expect("share");
        for _ in 0..4 {
            rec_a.sync_awaited(&owner).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        // A's act: share to sync with B, which is also A's member record for B.
        add_member(&dispatch_a, &made.id, &pid_b, "Notes").await.expect("A adds B");
        follower.connect_peer(&pid_b, format!("memory://{pid_a}")).await.expect("connect");
        owner.connect_peer(&pid_a, format!("memory://{pid_b}")).await.expect("A dials B");

        // A's background job runs alone until its next timer sync is far off.
        let mut ks_a = FolderDuty::new(&owner.folder_peer(&pid_a));
        let t0 = clock_ms();
        while ks_a.next_timer_sync_at() < clock_ms() + 20_000.0 {
            frame(&mut ks_a, &owner).await;
            assert!(clock_ms() - t0 < 15_000.0, "A's job never reached its first timer sync");
            crate::adapters::entity::dispatch_handle::delay_ms(25).await;
        }

        // B joins (and shares it back), syncs it, and holds its bell on A.
        let dispatch_b = follower.dispatch_handle(&pid_b).expect("follower routed");
        let mut rec_b = crate::domain::share::ShareSync::new(&follower, &pid_b);
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, unsettled: false };
        let folder_b = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let mut ks_b = FolderDuty::new(&follower.folder_peer(&pid_b));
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
        eprintln!("B-152 first edit after joining: B->A {b_to_a:?} ms (A's timer was due at +{:.0} ms)", timer_a - clock_ms());
        assert!(
            b_to_a.is_some(),
            "B's first edit after joining did not reach A inside 12 s — A pulled from B only on its 30 s timer"
        );
    }

    /// ⭐⭐⭐ **`B-152` item 1 — the doorbell: an edit on either side is synced in
    /// seconds, not on the 30 s timer**, by the background job itself
    /// (the duty's `plan` and awaiting what it returns), both ways; and the bell is
    /// dropped when the person stops syncing.
    ///
    /// The control arm is [`without_the_doorbell_an_edit_waits_for_the_timer`]:
    /// the same road with the doorbell off does not deliver inside the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_doorbell_brings_an_edit_over_in_seconds_both_ways() {
        let w = two_way().await;
        let mut ks_a = FolderDuty::new(&w.owner.folder_peer(&w.pid_a));
        let mut ks_b = FolderDuty::new(&w.follower.folder_peer(&w.pid_b));
        past_the_first_timer_sync(&w, &mut ks_a, &mut ks_b, 1).await;
        // ⛔ No timer pass can run inside the two windows: each duty's next one is past them, and a pass
        // the doorbell runs only ever brings the timer to its 30 s floor (`KeptCurrent::plan`), which is
        // past them too. So an arrival inside a window is the doorbell's.
        let windows_end = clock_ms() + 2.0 * WINDOW_MS as f64;
        assert!(
            ks_a.next_timer_sync_at() > windows_end && ks_b.next_timer_sync_at() > windows_end,
            "fixture: a timer pass is due inside the windows"
        );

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
        assert!(b_to_a.is_some(), "B's edit did not reach A inside {WINDOW_MS} ms — A's doorbell on B did not ring");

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
        stop_syncing(&w.dispatch_b, &members_of(&w.follower, &w.pid_b, &w.folder_b), &w.folder_b).await.expect("B stops");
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
        let mut ks_a = FolderDuty::without_doorbell(&w.owner.folder_peer(&w.pid_a));
        let mut ks_b = FolderDuty::without_doorbell(&w.follower.folder_peer(&w.pid_b));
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
    /// peers**, by F-13: the rule is the person's, written on one device as the
    /// folder's rule record; it travels with the next pull, and from the first
    /// merge whose base holds it an edit on both sides is two files, not a
    /// conflict (`B-362` R3). The folder starts on *Let me choose*, so the turn
    /// is visible. Also measures arch's Q6 (`A-147`): after keep-both settles,
    /// do the two peers hold one head?
    #[tokio::test]
    async fn a_folder_set_to_keep_both_keeps_both_on_both_peers() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Notes").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "notes.md", b"v1 from A", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Notes".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        let back = crate::domain::share::read_own_shares(&follower, &pid_b);
        assert!(
            back.iter().any(|s| s.versions_for(&pid_a)
                && s.grantees() == [pid_a.as_str()]
                && matches!(&s.target, crate::domain::share::ShareTarget::Prefix(p) if *p == person_files::folder_prefix(&pid_b, &made.id))),
            "joining did not share the folder back to A, versions on: {back:?}"
        );
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = pid_a.clone();
        let first = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
        assert!(first.kept(), "{first:?}");

        // ── A's person adds B as a member: A's own act, the only road to A pulling.
        assert!(members(&owner, &pid_a).is_empty(), "B's join made A pull from B: a pairing derived from what B supplied (A7-2)");
        add_member(&dispatch_a, &made.id, &pid_b, "Notes").await.expect("A adds B");
        let k_a = pid_b.clone();
        assert_eq!(members(&owner, &pid_a), vec![(made.id.clone(), k_a.clone())]);

        // ── The folder is on *Let me choose*, in the merge base at both.
        person_files::set_merge_rule(&dispatch_a, &made.id, person_files::MergeRule::choose()).await.expect("rule set");
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.current());
        let rule_on = |peers: &Peers, me: &str, folder: &str| {
            person_files::rule_keeps_both(peers.get_entity(me, &person_files::merge_rule_path(me, folder)).as_ref(), None)
        };
        assert!(!rule_on(&owner, &pid_a, &made.id) && !rule_on(&follower, &pid_b, &fb), "fixture: both on Let me choose");

        // ── A's person turns on keep-both. Only A's copy says so.
        person_files::set_merge_rule(&dispatch_a, &made.id, person_files::MergeRule::keep_both()).await.expect("rule set");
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
        let copy = names_b.iter().find(|n| person_files::keep_both_original(n).as_deref() == Some("notes.md")).cloned();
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
    /// §1, the falsifier we owe): no rule set by the person — the folder holds
    /// the rule record it was made with (`B-362` R3) — and two devices each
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Default".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let k_b = pid_a.clone();
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        add_member(&dispatch_a, &made.id, &pid_b, "Default").await.expect("A adds B");
        let k_a = pid_b.clone();
        let default_rule = |peers: &Peers, me: &str, folder: &str| {
            peers.get_entity(me, &person_files::merge_rule_path(me, folder)).map(|e| e.content_hash)
                == Some(person_files::MergeRule::keep_both().to_record().unwrap().content_hash)
        };
        assert!(default_rule(&owner, &pid_a, &made.id) && default_rule(&follower, &pid_b, &fb), "this is the DEFAULT rule's test");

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
        let copy = names(&follower, &pid_b, &fb).into_iter().find(|n| person_files::keep_both_original(n).as_deref() == Some("notes.md"));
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

    /// ⭐⭐ **`FILES-RULE-TRAVELS`, as R-4 states it** (`B-362` R3, REVISION
    /// DRAFT 2 §4.2): a rule one device changes decides nothing until a merge
    /// BASE holds it, and then decides at both. The folder keeps both (the
    /// default, in the base); A's person turns on *Let me choose*; both edit
    /// apart. **Round 1** keeps both: the merge reads the base's rule, not either
    /// head. **Round 2**, after the exchange, is a conflict. Round 1 is run with
    /// each side pulling, because a rule read from a head is the puller's in one
    /// and the other side's in the other.
    ///
    /// **Falsify:** pass the rule from the puller's head on the call — red with
    /// A pulling; from the other side's head — red with B pulling; pass
    /// `keep-both` on every call — round 2 keeps both.
    #[tokio::test]
    async fn a_rule_changed_on_one_device_decides_from_the_first_merge_whose_base_holds_it() {
        macro_rules! side {
            ($w:expr, $a:expr) => {
                if $a { (&$w.owner, &$w.dispatch_a, &$w.pid_a, &$w.folder_a, &$w.pid_b) } else { (&$w.follower, &$w.dispatch_b, &$w.pid_b, &$w.folder_b, &$w.pid_a) }
            };
        }
        async fn pull(w: &TwoWay, a: bool) -> SyncReport {
            let (peers, d, me, f, from) = side!(w, a);
            sync(d, f, from, peers.renew_peer(me, from)).await
        }
        async fn edit_both(w: &TwoWay, round: u32) {
            for a in [true, false] {
                let (peers, d, pid, f, _) = side!(w, a);
                let bound = person_files::read_folder(peers, pid, f).files.into_iter().find(|x| x.rel == "notes.md").map(|x| x.record);
                person_files::place_bytes(d, f, "notes.md", format!("{a} round {round}").as_bytes(), None, None, bound.as_ref())
                    .await
                    .expect("edits");
            }
        }
        for a_pulls in [false, true] {
            let w = two_way().await;
            let who = if a_pulls { "A pulls" } else { "B pulls" };
            person_files::set_merge_rule(&w.dispatch_a, &w.folder_a, person_files::MergeRule::choose()).await.expect("rule");

            edit_both(&w, 1).await;
            let first = pull(&w, a_pulls).await;
            assert!(first.conflicts.is_empty(), "{who}: round 1 read a head, not the base: {:?}", first.pull);
            let (peers, _, pid, f, _) = side!(w, a_pulls);
            let copies = names(peers, pid, f).into_iter().filter(|n| person_files::keep_both_original(n).as_deref() == Some("notes.md")).count();
            assert_eq!(copies, 1, "{who}: round 1 did not keep both: {:?}", names(peers, pid, f));
            let back = pull(&w, !a_pulls).await;
            assert!(back.conflicts.is_empty() && back.current(), "{who}: {:?}", back.pull);
            for a in [true, false] {
                let (peers, _, pid, f, _) = side!(w, a);
                let held = peers.get_entity(pid, &person_files::merge_rule_path(pid, f)).map(|e| e.content_hash);
                assert_eq!(held, Some(person_files::MergeRule::choose().to_record().unwrap().content_hash), "{who}: {pid} lacks the rule");
            }

            edit_both(&w, 2).await;
            let second = pull(&w, a_pulls).await;
            assert_eq!(second.conflicts, ["notes.md"], "{who}: round 2, the base holds Let me choose: {:?}", second.pull);
        }
    }

    /// ⭐ **A folder from before R3 gets its rule record after a pull, from the
    /// rule its folder record carried** (`B-362` R3). A's folder is made the old
    /// way: `.folder` carries `merge: three-way` and nothing is at
    /// `.merge-rule`. B joins and syncs: B writes the three-way record, never
    /// the default. A syncs from B: A takes B's record, and both hold one.
    ///
    /// **Falsify:** drop the `ensure_rule_record` call after the pull — B holds
    /// none; translate nothing from `.folder` — B holds the default.
    #[tokio::test]
    async fn a_folder_from_before_r3_gets_its_rule_record_after_a_pull() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let id = person_files::mint_folder_id();
        assert!(person_files::enable_versioning(&dispatch_a, &id).await.is_on());
        let legacy = entity_entity::Entity::new(
            person_files::FOLDER_TYPE,
            entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
                (entity_ecf::text("label"), entity_ecf::text("Old")),
                (
                    entity_ecf::text("merge"),
                    entity_ecf::Value::Map(vec![(entity_ecf::text("strategy"), entity_ecf::text("three-way"))]),
                ),
            ])),
        )
        .unwrap();
        dispatch_a.put(person_files::folder_record_path(&pid_a, &id), legacy).await.expect("the old record");
        person_files::place_bytes(&dispatch_a, &id, "notes.md", b"v1", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &id, "Old", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: id.clone(), label: "Old".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let (rule_a, rule_b) = (person_files::merge_rule_path(&pid_a, &id), person_files::merge_rule_path(&pid_b, &id));
        let three_way = Some(person_files::MergeRule::choose().to_record().unwrap().content_hash);
        assert_eq!(owner.get_entity(&pid_a, &rule_a).map(|e| e.content_hash), None, "fixture: A's folder is from before R3");

        assert!(sync(&dispatch_b, &fb, &pid_a, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        assert_eq!(follower.get_entity(&pid_b, &rule_b).map(|e| e.content_hash), three_way, "B did not write the rule its folder record carried");
        assert!(!person_files::rule_keeps_both(follower.get_entity(&pid_b, &rule_b).as_ref(), None));

        add_member(&dispatch_a, &id, &pid_b, "Old").await.expect("A adds B");
        assert!(sync(&dispatch_a, &id, &pid_b, owner.renew_peer(&pid_a, &pid_b)).await.kept());
        assert_eq!(owner.get_entity(&pid_a, &rule_a).map(|e| e.content_hash), three_way, "A does not hold B's record");
    }

    /// ⛔ **`B-222` / `K-72`: a file only ONE side edits must never come back as a
    /// kept copy.** The soak (`B-221`) found `soak-a-edited.txt.keep-both-…` on
    /// both pages. Here, the smallest shape: one common head H, A edits
    /// `a-edited.txt`, B adds another file, B pulls. **Red at core-rust
    /// `1ec06c9` and `3e1244e`:** B's merge keeps B's OLD bytes at the path and
    /// A's edit in `a-edited.txt.keep-both-…`, and A then fast-forwards to it, so
    /// A's own edit leaves A's own file. Traced: both new versions' parent is H
    /// and both records equal before the edit, so the base is right. The cause is
    /// `three_way_merge` (`extensions/revision/src/merge.rs`): an entity-vs-entity
    /// divergence goes to the strategy with no *local == base* / *remote == base*
    /// check, which only `ThreeWay` does inside its own arm (REVISION §4's merge
    /// applies a strategy only when both changed). Under `choose` it passes.
    /// core-go classifies first (`mergeSnapshots`). Not a criss-cross: sequential
    /// pulls suffice.
    ///
    /// ✅ **Green since core-rust `19856b4`** (`K-72`: *a merge classifies before
    /// any rule runs*), un-ignored 2026-11-28 (i) at their `8a980e7`. It stays as
    /// the regression gate: the class it covers — **one side edits while the other
    /// commits anything else** — is the one no other gate drives, because every
    /// other either edits one side with the other idle (a fast-forward) or edits
    /// the same file on both (copies expected).
    #[tokio::test]
    async fn an_edit_only_one_side_makes_never_comes_back_as_a_kept_copy() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_a, _h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_b, _h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_a).expect("owner routed");
        let made = person_files::create_folder(&dispatch_a, "Soak").await.expect("a folder");
        person_files::place_bytes(&dispatch_a, &made.id, "a-edited.txt", b"round 0", None, None, None).await.expect("placed");
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
        let share = crate::domain::share::Share::folder(&pid_a, &made.id, "Soak", vec![crate::domain::share::AudienceMember::direct(&pid_b, NOW)], NOW)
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Soak".into(), versions: true, unsettled: false };
        let fb = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        for _ in 0..4 {
            rec_b.sync_awaited(&follower).await;
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let (k_a, k_b) = (pid_b.clone(), pid_a.clone());
        assert!(sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await.kept());
        add_member(&dispatch_a, &made.id, &pid_b, "Soak").await.expect("A adds B");
        assert!(sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await.kept());

        let rec_hash = |peers: &Peers, me: &str, folder: &str| {
            peers.get_entity(me, &person_files::file_path(me, folder, "a-edited.txt")).map(|e| e.content_hash.to_hex()[..16].to_string())
        };
        eprintln!(
            "[B-222] before round 1: a-edited.txt record A {:?} / B {:?}; heads A {:?} / B {:?}",
            rec_hash(&owner, &pid_a, &made.id),
            rec_hash(&follower, &pid_b, &fb),
            person_files::folder_head(&dispatch_a, &made.id).await,
            person_files::folder_head(&dispatch_b, &fb).await
        );
        for round in 1..=4u32 {
            // A rewrites ITS file; B adds one of its own. Nobody else touches a-edited.txt.
            let bound = person_files::read_folder(&owner, &pid_a, &made.id).files.into_iter().find(|f| f.rel == "a-edited.txt").map(|f| f.record);
            let text = format!("round {round}");
            person_files::place_bytes(&dispatch_a, &made.id, "a-edited.txt", text.as_bytes(), None, None, bound.as_ref()).await.expect("A edits");
            person_files::place_bytes(&dispatch_b, &fb, &format!("b-{round}.txt"), b"from B", None, None, None).await.expect("B adds");
            // The DAG, read: each side's new version and its parents.
            let version = |peers: &Peers, me: &str, folder: &str| {
                let ph = entity_revision::prefix_hash(&person_files::folder_prefix(me, folder));
                peers.get_entity(me, &format!("/{me}/system/revision/{ph}/head")).map(|e| {
                    let v: ciborium::Value = ciborium::from_reader(e.data.as_slice()).unwrap_or(ciborium::Value::Null);
                    let parents: Vec<String> = v
                        .as_map()
                        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("parents")))
                        .and_then(|(_, p)| p.as_array().cloned())
                        .unwrap_or_default()
                        .iter()
                        .map(|h| h.as_bytes().map(|b| b.iter().skip(1).take(8).map(|x| format!("{x:02x}")).collect::<String>()).unwrap_or_else(|| format!("{h:?}")))
                        .collect();
                    (e.content_hash.to_hex()[..16].to_string(), parents)
                })
            };
            eprintln!("[B-222] round {round} before the pulls: A {:?} / B {:?}", version(&owner, &pid_a, &made.id), version(&follower, &pid_b, &fb));
            // B pulls, then A. No concurrency is needed for it.
            let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
            let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
            eprintln!("[B-222] round {round}: A {:?} / B {:?}", sa.pull, sb.pull);
            for _ in 0..3 {
                let sb = sync(&dispatch_b, &fb, &k_b, follower.renew_peer(&pid_b, &pid_a)).await;
                let sa = sync(&dispatch_a, &made.id, &k_a, owner.renew_peer(&pid_a, &pid_b)).await;
                if matches!(sa.pull, PullOutcome::NothingToBringOver { .. }) && matches!(sb.pull, PullOutcome::NothingToBringOver { .. }) {
                    break;
                }
            }
            let (na, nb) = (names(&owner, &pid_a, &made.id), names(&follower, &pid_b, &fb));
            for n in &nb {
                let bytes = bytes_here(&dispatch_b, &follower, &pid_b, &fb, n).await;
                eprintln!("[B-222] round {round}: B's {n} = {:?}", bytes.map(|b| String::from_utf8_lossy(&b).into_owned()));
            }
            eprintln!("[B-222] round {round}: A holds {na:?}\n                    B holds {nb:?}");
            let edit = bytes_here(&dispatch_a, &owner, &pid_a, &made.id, "a-edited.txt").await;
            assert_eq!(edit.as_deref(), Some(text.as_bytes()), "round {round}: A's own edit left A's own file");
            for (who, held) in [("A", &na), ("B", &nb)] {
                assert!(
                    !held.iter().any(|n| person_files::keep_both_original(n).is_some()),
                    "round {round}: {who} holds a kept copy of a file only A edits: {held:?}"
                );
            }
        }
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Many".into(), versions: true, unsettled: false };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        let k = members(&follower, &pid_b)[0].1.clone();

        let t = std::time::Instant::now();
        let pulled = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours).await;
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Edits".into(), versions: true, unsettled: false };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        // The join's first run: A's folder record, versioning, the first pull.
        let first = sync(&dispatch_b, &ours, &pid_a, follower.renew_peer(&pid_b, &pid_a)).await.pull;
        assert!(first.conflicts().is_empty(), "first pull: {first:?}");
        for i in 0..60u32 {
            person_files::place_bytes(&dispatch_a, &made.id, &format!("f{}.txt", i % 3), &noise(200, 100 + i), None, None, None)
                .await
                .expect("edited");
        }
        // A suspension abandoned between its two halves leaves B's versioning OFF
        // (a pull suspended until `B-362` R5; an upload still does); the next pull
        // must turn it back on. Falsified: drop `pull_folder`'s
        // `resume_if_left_off` (12-11 (e): *a pull left B's folder unversioned*).
        let abandoned = person_files::PullVersioning::suspend(&dispatch_b, &ours).await.expect("B's folder has a config");
        drop(abandoned);
        let second = person_files::pull_folder(&dispatch_b, &pid_a, &made.id, &ours).await;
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
    /// 7 such versions). [`person_files::PullVersioning`] suspended versioning for
    /// the pull until `B-362` R5; since core-rust's R5a the engine versions no write
    /// under a prefix it is applying (KEPT H-11), and the pull runs with versioning
    /// ON and is still a clean fast-forward (12-11 (e)). Falsified, before R5a, by
    /// pulling with versioning left on: 7 versions asserted deletions.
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
        let shared = SharedFolder { owner: pid_a.clone(), folder_id: made.id.clone(), label: "Many".into(), versions: true, unsettled: false };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");
        // The join's first run: A's folder record, versioning, the first pull.
        let pulled = sync(&dispatch_b, &ours, &pid_a, follower.renew_peer(&pid_b, &pid_a)).await.pull;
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
    /// **never**: the only thing driving work is the duty's `plan` (the folder kind's, `B-358`) plus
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
        let writer_a = owner.dispatch_handle(&pid_a).expect("writer");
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
            unsettled: false,
        };
        let ours = join(&dispatch_b, &shared).await.map(|()| shared.folder_id.clone()).expect("joined");

        // The keep is a RECORD, not a transfer. If this were already present
        // the gate below would pass without a loop ever running.
        assert!(
            bytes_here(&dispatch_b, &desktop, &pid_b, &ours, "notes.md").await.is_none(),
            "the keep record alone brought the bytes over, so this gate cannot \
             attribute them to the loop"
        );

        // ── ⭐ The loop, and nothing but the loop.
        let mut kept_sync = FolderDuty::new(&desktop.folder_peer(&pid_b));
        let mut now = NOW as f64;
        for _ in 0..6 {
            if let Some(job) = kept_sync.plan(&desktop.folder_peer(&pid_b), now) {
                job.await;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            now += 3_100.0;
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
