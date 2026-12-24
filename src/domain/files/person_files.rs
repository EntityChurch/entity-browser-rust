//! **The person's files, at the address the convention gives them** —
//! `APP-CONVENTION-FILES` DRAFT 2 (`B-106` step 1).
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_sdk_files::person_files`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `WriterHandle`, a
//! window watch, or the app's words.

pub use entity_sdk_files::person_files::*;

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use crate::adapters::entity::writer_handle::WriterExt;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::file_offer;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::base::bytes::MAX_OFFER_BYTES;

/// The handler that serves a folder's bytes through the folder (`B-189`).
pub mod handler;

/// `app/files/file` and F-2's record live in the files handler's package, which
/// reads them on both arms (`entity_sdk_files_handler`).
pub use entity_sdk_files_handler::{FileRecord, FILE_TYPE};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_sdk_files_handler::{body_of, field};

/// Every folder in this peer's `files/` domain, by id, sorted by id so rows do
/// not reshuffle between reads.
///
/// ⚠ A folder exists because **something is bound under its prefix** — a label
/// record, a file, or an empty-directory record. A folder with a record and no
/// files is a folder (the first of §4's six configurations); a prefix with files
/// and no label record is also a folder, and shows its id.
pub fn list_folders(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Vec<FolderEntry> {
    let prefix = domain_prefix(peer_id);
    let mut found: std::collections::BTreeMap<String, Option<String>> = Default::default();
    for entry in peers.tree_listing(peer_id, &prefix) {
        let Some(rest) = entry.path.strip_prefix(&prefix) else { continue };
        let (id, within) = match rest.split_once('/') {
            Some(pair) => pair,
            // ⛔ An entity bound directly at `files/{x}` is not a folder —
            // `files/` holds folders and nothing else (F-1), and a folder is a
            // PREFIX. Ignored rather than shown as a folder with no contents.
            None => continue,
        };
        if !valid_folder_id(id) {
            continue;
        }
        let slot = found.entry(id.to_string()).or_default();
        if within == FOLDER_RECORD {
            // The label, if the record decodes. A record that does not decode
            // leaves the folder labelled by its id, which is F-1's fallback and
            // strictly better than hiding the folder.
            *slot = peers
                .get_entity(peer_id, &entry.path)
                .and_then(|e| Folder::from_entity(&e).ok())
                .map(|f| f.label);
        }
    }
    found.into_iter().map(|(id, label)| FolderEntry { id, label }).collect()
}

/// Read one folder's contents. Files sorted by path; unreadable rows reported
/// (F-8).
pub fn read_folder(peers: &crate::adapters::entity::peers::Peers, peer_id: &str, folder_id: &str) -> FolderListing {
    let prefix = folder_prefix(peer_id, folder_id);
    let mut out = FolderListing::default();
    for entry in peers.tree_listing(peer_id, &prefix) {
        let Some(rel) = entry.path.strip_prefix(&prefix) else { continue };
        if rel.is_empty() || rel == FOLDER_RECORD {
            continue;
        }
        let Some(entity) = peers.get_entity(peer_id, &entry.path) else { continue };
        match read_record(&entity) {
            Ok(Record::File(record)) => out.files.push(FolderFile { rel: rel.to_string(), record }),
            Ok(Record::Directory) => out.empty_directories.push(rel.to_string()),
            // A folder record below the top of the folder is not this folder's
            // label — a nested folder is not a thing F-1 has, so it is reported
            // rather than read as anything.
            Ok(Record::Folder(_)) => out
                .unreadable
                .push((rel.to_string(), format!("a {FOLDER_TYPE} below the top of a folder"))),
            Err(why) => out.unreadable.push((rel.to_string(), why)),
        }
    }
    out.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.empty_directories.sort();
    out.unreadable.sort();
    out
}

fn root_pointer_entity(folder_id: &str) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![(text("folder"), text(folder_id))]));
    Entity::new(ROOT_POINTER_TYPE, data).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) fn root_pointer_entity_for_test(folder_id: &str) -> Entity {
    root_pointer_entity(folder_id).unwrap()
}

/// The root folder's id, read **synchronously** for a render.
///
/// ⛔ `D27`: a read of a SUBSCRIPTION — `file_kinds::watch_prefixes` carries the
/// pointer's path (app tier, so not this module's [`watch_prefixes`]), so the Worker arm's mirror holds it while a Files window is open. A
/// write path must not decide *there is no root* off this read; that is
/// [`ensure_root_folder`]'s job, which reads awaited.
pub fn root_folder_id(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Option<String> {
    peers.get_entity(peer_id, &root_pointer_path(peer_id)).as_ref().and_then(root_from_entity)
}

/// [`root_folder_id`] for a write that must know which folder is the root
/// (`B-161`): `Err(())` while the pointer is held and not read yet. ⛔ The
/// *never delete the root* guard read the render's `None` as *no root*, and a
/// delete of the root folder then removed everything in it.
pub fn root_folder_id_for_write(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Result<Option<String>, ()> {
    match peers.read_for_write(peer_id, &root_pointer_path(peer_id)) {
        crate::adapters::entity::peers::WriteBase::Here(e) => Ok(root_from_entity(&e)),
        crate::adapters::entity::peers::WriteBase::Absent => Ok(None),
        crate::adapters::entity::peers::WriteBase::NotYet => Err(()),
    }
}

/// Roots this process has already resolved, and the peers whose root is being
/// made right now. **Global, not thread-local**: native tests run multi-thread.
static ROOTS: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

static MAKING_ROOT: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);

fn known_root(peer_id: &str) -> Option<String> {
    ROOTS.lock().unwrap().as_ref().and_then(|m| m.get(peer_id).cloned())
}

/// What the root folder was labelled before `B-150` (*My files*, in English
/// and in each locale's old translation). A root still carrying one of these is
/// relabelled to the current name the next time it is looked up: a label is
/// not an id (F-1), so nothing that names the folder moves.
const LEGACY_ROOT_LABELS: [&str; 30] = [
    "Berkas saya", "Dosyalarım", "Fișierele mele", "I miei file", "Meine Dateien", "Mes fichiers", "Mijn bestanden",
    "Mina filer", "Mine filer", "Mis archivos", "Moje pliki", "Moje soubory", "My files", "Omat tiedostot",
    "Os meus ficheiros", "Saját fájlok", "Tệp của tôi", "Τα αρχεία μου", "Мои файлы", "Мої файли", "הקבצים שלי",
    "فایل‌های من", "ملفاتي", "میری فائلیں", "मेरी फ़ाइलें", "আমার ফাইল", "ไฟล์ของฉัน", "マイファイル", "我的文件", "내 파일",
];

/// The root of the person's Files Hub, made on first need — `S-2`: every file the person
/// keeps is a record in one of their folders (F-1/F-2), never the legacy
/// `user-file`.
///
/// ⛔⛔ **One root, even when two drops race.** Two files dropped at once both
/// reach here before either has written the pointer; without the in-flight set
/// each would mint a folder and the person would get two roots, one of them
/// orphaned behind a pointer that names the other. The second caller waits for
/// the first. The read of the pointer is **awaited** (`AP41`): a synchronous
/// read on the Worker arm can answer from an unseeded mirror and say *no root*
/// about a profile that has one.
pub async fn ensure_root_folder(dispatch: &DispatchHandle, label: &str) -> Result<String, String> {
    let peer_id = dispatch.local_peer_id();
    once_per_peer(&peer_id, || async {
        if let Some(id) = read_own_entity(dispatch, &root_pointer_path(&peer_id)).await?.as_ref().and_then(root_from_entity) {
            // ⭐ `B-150`: a root made under the old name takes the new one. A
            // label the PERSON chose is left alone — only the legacy names move.
            let record = read_own_entity(dispatch, &folder_record_path(&peer_id, &id)).await.ok().flatten();
            if let Some(folder) = record.as_ref().and_then(|e| Folder::from_entity(e).ok()) {
                if folder.label != label && LEGACY_ROOT_LABELS.contains(&folder.label.as_str()) {
                    if let Err(e) = relabel(dispatch, &id, label).await {
                        tracing::warn!(%e, "files: the root folder keeps its old name");
                    }
                }
            }
            return Ok(id);
        }
        let id = create_folder(dispatch, label).await?.id;
        dispatch.put(root_pointer_path(&peer_id), root_pointer_entity(&id)?).await?;
        Ok(id)
    })
    .await
}

/// The guard [`ensure_root_folder`] rests on: run `make` for `peer_id` at most
/// once at a time, and remember what it returned. A second caller that arrives
/// while the first is running waits for it instead of running `make` again.
async fn once_per_peer<F, Fut>(peer_id: &str, make: F) -> Result<String, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    loop {
        if let Some(id) = known_root(peer_id) {
            return Ok(id);
        }
        let mine = {
            let mut making = MAKING_ROOT.lock().unwrap();
            making.get_or_insert_with(Default::default).insert(peer_id.to_string())
        };
        if mine {
            break;
        }
        crate::adapters::entity::dispatch_handle::delay_ms(25).await;
    }
    let made = make().await;
    if let Ok(id) = &made {
        ROOTS.lock().unwrap().get_or_insert_with(Default::default).insert(peer_id.to_string(), id.clone());
    }
    MAKING_ROOT.lock().unwrap().get_or_insert_with(Default::default).remove(peer_id);
    made
}

/// Rename a folder — **rewrites the label and nothing else** (F-1). Every
/// attachment names the folder by its prefix, so a rename that moved the prefix
/// would break each of them: the share, the app slot, the history, the mount.
///
/// ⛔ Over the record as it is when the write binds (`rewrite_awaited`): the
/// rule (F-13) and any field a newer device added are kept, and a change that
/// landed meanwhile is re-read, never overwritten.
pub async fn relabel(dispatch: &DispatchHandle, folder_id: &str, label: &str) -> Result<(), String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("a folder needs a name".into());
    }
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let path = folder_record_path(&dispatch.local_peer_id(), folder_id);
    let label = label.to_string();
    let derive = move |now: Option<&Entity>| {
        let Some(now) = now else { return Folder::labelled(label.clone()).to_entity().ok() };
        // F-13: the rule is the person's, and a rename does not touch it.
        let merge = Folder::from_entity(now).ok().and_then(|f| f.merge);
        let renamed = Folder { label: label.clone(), merge };
        (Folder::from_entity(now).ok().as_ref() != Some(&renamed)).then(|| renamed.over(now).ok()).flatten()
    };
    written(crate::adapters::entity::peers::rewrite_awaited(crate::adapters::entity::writer_handle::WriterHandle::from_dispatch(dispatch), path, derive).await)
}

/// ⭐ **Set or clear the folder's merge rule — the person's act, and only that**
/// (F-13). `None` removes the field rather than writing the default. The record
/// is under the folder's prefix, so the rule travels to every device with the
/// next pull; until both records agree, pulls carry the disagreement rule.
/// Written over the record as it is, as [`relabel`] is.
pub async fn set_merge_rule(dispatch: &DispatchHandle, folder_id: &str, rule: Option<MergeRule>) -> Result<(), String> {
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let path = folder_record_path(&dispatch.local_peer_id(), folder_id);
    read_own_entity(dispatch, &path)
        .await?
        .ok_or_else(|| "this folder has no record".to_string())
        .and_then(|e| Folder::from_entity(&e))?;
    let derive = move |now: Option<&Entity>| {
        let mut folder = Folder::from_entity(now?).ok()?;
        if folder.merge == rule {
            return None;
        }
        folder.merge = rule.clone();
        folder.over(now?).ok()
    };
    written(crate::adapters::entity::peers::rewrite_awaited(crate::adapters::entity::writer_handle::WriterHandle::from_dispatch(dispatch), path, derive).await)
}

/// A person's act on the folder record, as its outcome: written, or already so.
fn written(outcome: crate::adapters::entity::peers::Rewrite) -> Result<(), String> {
    use crate::adapters::entity::peers::Rewrite;
    match outcome {
        Rewrite::Wrote | Rewrite::Left | Rewrite::Sent => Ok(()),
        Rewrite::NotYet | Rewrite::Refused => Err("the folder record could not be written".into()),
    }
}

/// The bytes of a file in a folder **another peer** shared with us — read
/// live, from them, now.
///
/// ⛔ Asks in [`NAMESPACE`], which is the capability resource the grant names —
/// `file_offer::pull_offer` asks in the offers namespace and would take a 403 on
/// every file in a shared folder.
///
/// # ⛔ This is NOT F-11's `pull`, and the name says so
///
/// `APP-CONVENTION-FILES` F-11 spends the word **pull** on one thing: the sync
/// road, `revision/fetch` → `fetch-entities` → `merge`, which is what makes a
/// folder *kept current* and is the only road a delete travels. **This function
/// is a read-through**: it copies nothing into our tree, keeps no head, and
/// carries no version. It was called `pull_from_peer`, and a reader of that
/// name would reasonably have concluded this seat had built F-11. It has not
/// (`B-103`). Arch's seam #7 is *words*, and this is one.
///
/// ⭐ **Read through the folder** (`B-189`): `get-request` on the file's own
/// path at the owner's `crate::domain::files::person_files::handler`, so the grant on the path is the
/// whole of the authority. `folder_id` and `rel` are **the owner's**; the
/// record must still be what is bound there, or the owner answers the blob `missing`.
/// Test-only since `ad13ec13` (`B-153` P3b-2): the product reads through `Holder::File`; the two-peer
/// `B-187` / `B-189` rows still read bytes with it.
#[cfg(test)]
pub async fn read_peer_file_bytes(
    dispatch: &DispatchHandle,
    peer: &str,
    folder_id: &str,
    rel: &str,
    record: &FileRecord,
) -> Result<Vec<u8>, String> {
    file_offer::pull_file(dispatch, peer, &file_path(peer, folder_id, rel), &record.content).await
}

/// ⭐⭐⭐ **THE SYNC ROAD'S FIRST LEG, END TO END, BETWEEN TWO PEERS** — and the
/// gate that would have caught the grant being one resource short.
#[cfg(test)]
mod two_peer_tests {
    use super::*;
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::adapters::entity::peers::Peers;
    use entity_handler::ExecuteOptions;
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_762_300_000_000;

    /// One list of a `system/content/content-response` (`found` / `missing`).
    fn content_response_lists(result: &entity_entity::Entity, key: &str) -> Vec<entity_hash::Hash> {
        let value: entity_ecf::Value = ciborium::from_reader(result.data.as_slice()).expect("a content-response");
        value
            .as_map()
            .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)))
            .and_then(|(_, v)| v.as_array())
            .expect("the list")
            .iter()
            .map(|v| entity_hash::Hash::from_bytes(v.as_bytes().expect("a bstr")).expect("a hash"))
            .collect()
    }

    /// ⭐⭐⭐ **`FILES-SHARE-NO-VERSIONS` — F-12's falsifier, and arch asked for
    /// this one FIRST.**
    ///
    /// *"A person shares a folder read-only with another person and does not
    /// grant [the versions]: the reader lists, reads and watches what the folder
    /// holds now; its `system/revision:fetch` and `fetch-entities` on the prefix
    /// are **refused**. With the [versions] grant, the same fetch succeeds."*
    /// — `PROPOSAL-APP-CONVENTION-FILES` DRAFT 3 §6, named there as
    /// `FILES-SHARE-NO-HISTORY`. ⚠ **Renamed here to `…-NO-VERSIONS`** because
    /// the subject is REVISION's version DAG and `EXTENSION-HISTORY` is a
    /// different extension (`A-139`, routed).
    ///
    /// ## Why it is two arms in one test and not two tests
    ///
    /// **The refusal is only evidence if the identical road succeeds under the
    /// other grant.** A `403` on its own is indistinguishable from a folder
    /// that was never versioned, a prefix spelled wrong, or a handler that is
    /// not registered — and each of those would read as *F-12 is enforced*
    /// while enforcing nothing. So the second arm re-authors the **same share**
    /// to the **same peer** over the **same connection**, changing one boolean,
    /// and requires the same dispatch to pass.
    ///
    /// ⚠ **The share is re-authored BEFORE the second dial, and that is `B-104`:**
    /// `assemble_inbound_grants` unions the matched policy entry at
    /// **authenticate** time, so a peer connected first and granted second keeps
    /// reading `403` until it re-handshakes. The second arm therefore uses a
    /// fresh reader peer rather than the first one — which is also the honest
    /// shape, since a person deciding to include versions is a new act.
    #[tokio::test]
    async fn a_folder_share_grants_the_versions_only_when_the_person_said_so() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");

        // A versioned folder with one file, through the product.
        let made = create_folder(&dispatch_a, "Holiday").await.expect("a folder");
        assert_eq!(made.versioning, VersioningState::On, "the folder is not versioned");
        place_bytes(&dispatch_a, &made.id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("placed");
        let prefix = folder_prefix(&pid_owner, &made.id);

        // One arm = one fresh reader, one share shape, one dial, one fetch.
        async fn fetch_arm(
            registry: &std::sync::Arc<MemoryTransportRegistry>,
            owner: &Peers,
            pid_owner: &str,
            folder_id: &str,
            prefix: &str,
            with_versions: bool,
        ) -> u32 {
            let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
            tokio::task::yield_now().await;

            let writer = owner.writer_handle_for(pid_owner).expect("a writer");
            let share = crate::domain::share::Share::folder(
                pid_owner,
                folder_id,
                "Holiday",
                vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
                NOW,
            )
            .with_versions(with_versions);
            // ⭐ The record carries the choice, so the grant is DERIVED and not
            // a second decision — F-12's third MUST.
            assert_eq!(share.versions_for(pid_reader.as_str()), with_versions);
            crate::domain::share::publish_share(&writer, pid_owner, &share).expect("the share encodes");

            let mut sync = crate::domain::share::ShareSync::new(owner, pid_owner);
            let mut wrote: Vec<(String, u32)> = Vec::new();
            for _ in 0..4 {
                wrote.extend(sync.sync_awaited(owner).await.wrote);
                if wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)) {
                    break;
                }
                crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            }
            assert!(
                wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)),
                "the reconcile authored no entry for the reader: {wrote:?}"
            );

            let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_owner}"));
            tokio::time::timeout(Duration::from_secs(2), connect)
                .await
                .expect("connect timed out")
                .expect("connect must succeed");
            let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

            // ⚠ Dispatched AT THE OWNER — `fetch` is the serving side, and it
            // is the granter who authorizes it. (`pull` runs at the follower
            // and reaches out, so it is not what a grant can cover.)
            let status = dispatch_b
                .execute(
                    format!("entity://{pid_owner}/system/revision"),
                    "fetch".into(),
                    entity_sdk::revision::build_fetch_params(prefix.to_string(), None, None),
                    ExecuteOptions::default(),
                )
                .await
                .map(|r| r.status)
                .unwrap_or(0);
            h_b.abort();
            status
        }

        // ── Arm 1: the person did NOT include the versions.
        let without =
            fetch_arm(&registry, &owner, &pid_owner, &made.id, &prefix, false).await;
        assert_eq!(
            without, 403,
            "a share that does not carry the versions still let the reader `revision:fetch` the \
             folder's prefix (status {without}) — every retained version, INCLUDING FILES THE \
             PERSON DELETED, is reachable through that road (H-1). Expected 403; a 0 means the \
             dispatch itself failed and this measured the transport, not the grant"
        );

        // ── Arm 2: the same share, the same folder, one boolean different.
        let with = fetch_arm(&registry, &owner, &pid_owner, &made.id, &prefix, true).await;
        assert!(
            with < 400,
            "the person DID include the versions and the identical fetch was still refused \
             (status {with}) — so arm 1's 403 is no evidence about F-12. Check that \
             `Share::grants` names `system/revision` with `fetch` + `fetch-entities` on the \
             folder's prefix"
        );

        h_a.abort();
    }

    /// ⭐ **No migration: a file opens through its folder wherever this peer
    /// stored its bytes** (`B-189`). The handler reads the record at the path and
    /// loads what it names from the peer's own store, so the namespace a build
    /// ingested into is storage and decides nothing. Two files: one placed the
    /// way every build before `B-187` placed it (`user-files`), one the way
    /// `B-187`'s `dev` builds did (`user-files/{folder}`). Both open for the
    /// peer the folder is shared with, and the share's reconcile binds nothing.
    ///
    /// **Falsify** by making the handler ask a namespace instead of loading from
    /// the store: one of the two reds, whichever it does not ask.
    #[tokio::test]
    async fn a_file_placed_by_any_earlier_build_opens_through_its_folder_with_no_migration() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch_a, "Old").await.expect("a folder").id;
        let mut placed = Vec::new();
        for (rel, ns, raw) in [
            ("old.txt", NAMESPACE.to_string(), b"placed before B-187".to_vec()),
            ("b187.txt", b187_namespace(&id), b"placed by a B-187 dev build".to_vec()),
        ] {
            let blob = file_offer::ingest_into(&dispatch_a, &ns, &raw).await.expect("ingest");
            let record = FileRecord { content: blob.content_hash, size: raw.len() as u64, media_type: None, modified_at: None };
            dispatch_a.put(file_path(&pid_owner, &id, rel), record.to_entity().unwrap()).await.expect("record bound");
            placed.push((rel, record, raw));
        }

        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &id,
            "Old",
            vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        for _ in 0..4 {
            if !sync.sync_awaited(&owner).await.wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }

        // ⚠ F-6's ledger is one migration: an earlier build's records were bound
        // before it began, and the boot that begins it admits them once.
        let Some(crate::adapters::entity::writer_handle::WriterHandle::Direct(ctx)) = owner.writer_handle_for(&pid_owner) else {
            panic!("a Direct owner")
        };
        dispatch_a.remove(entity_sdk_files_handler::ledger_begun_path(&pid_owner)).await.expect("the ledger un-begun");
        assert!(entity_sdk_files_handler::admit_what_is_bound(&ctx, &pid_owner).await.expect("admitted") >= placed.len());

        reader.connect_peer(&pid_reader, format!("memory://{pid_owner}")).await.expect("connect");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");
        for (rel, record, raw) in &placed {
            let got = read_peer_file_bytes(&dispatch_b, &pid_owner, &id, rel, record).await;
            assert_eq!(got.as_deref(), Ok(raw.as_slice()), "{rel} did not open through its folder");
        }

        for h in [h_a, h_b] {
            h.abort();
        }
    }


    /// ⭐⭐⭐ **A shares a folder with B, and B reads the files AND the bytes —
    /// through the product's own act, the product's own reconcile, and the
    /// product's own reader.**
    ///
    /// This is `APP-CONVENTION-FILES` F-7's share row and the first leg of
    /// F-11's road: everything except the versioning. Nothing here builds a
    /// `GrantEntry` or calls `configure`.
    ///
    /// ⛔⛔ **It is also the gate that catches a grant one resource short.**
    /// `Share::grants` hardcoded the *offers* content namespace, so the records
    /// would have been readable and **every byte 403** — *"it is shared and none
    /// of it opens"*, which reads as corruption rather than as a missing
    /// resource. The record half and the byte half are separate assertions here
    /// for exactly that reason: a gate that only listed the folder would have
    /// gone green on it.
    ///
    /// ⚠ **The share is authored BEFORE the dial**, as everywhere:
    /// `assemble_inbound_grants` unions the matched policy entry at
    /// **authenticate** time, so a peer connected first and granted second reads
    /// 403 until it re-handshakes (`B-104`).
    ///
    /// **Falsify** by not publishing the share: the listing reds as
    /// `NotShared` — *they are reachable, so this is a permission they have not
    /// granted*.
    #[tokio::test]
    async fn a_peer_reads_a_shared_folders_files_and_their_bytes() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // ── A makes a folder and places two files in it, through the product.
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        let one = place_bytes(&dispatch_a, &id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("the first file is placed");
        let two = place_bytes(&dispatch_a, &id, "trip/photo.bin", b"PHOTOBYTES", None, None, None)
            .await
            .expect("the second file is placed");

        // ── A shares it with B — the product's share, not a hand-built grant.
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");

        // ── …and the product's reconcile turns it into the capability entry.
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..4 {
            wrote.extend(sync.sync_awaited(&owner).await.wrote);
            if !wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(!wrote.is_empty(), "the reconcile authored no policy entry");
        for (key, status) in &wrote {
            assert!(*status < 300, "the policy write for {key} was refused: {status}");
        }
        assert!(wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)), "no entry for the reader: {wrote:?}");

        // ── B dials A.
        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_owner}"));
        let remote = tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        assert_eq!(remote, pid_owner);
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

        // ── B reads the RECORDS.
        let listing = read_peer_folder(&dispatch_b, &pid_owner, &id)
            .await
            .expect("a shared folder lists for the peer it was shared with");
        let files = &listing.files;
        let names: Vec<&str> = files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(names, ["notes.md", "trip/photo.bin"], "the folder did not list as authored");
        assert_eq!(files[0].record, one);
        assert_eq!(files[1].record, two);
        assert!(!listing.truncated, "the walk hit a cap on a two-file folder");
        assert!(listing.unreadable.is_empty(), "{:?}", listing.unreadable);

        // ── ⛔⛔ …and the BYTES, which is the half the old grant refused.
        let bytes = read_peer_file_bytes(&dispatch_b, &pid_owner, &id, &files[0].rel, &files[0].record)
            .await
            .expect("a shared file's BYTES — this is what the content namespace in the grant is for");
        assert_eq!(bytes, b"the notes");
        let bytes = read_peer_file_bytes(&dispatch_b, &pid_owner, &id, &files[1].rel, &files[1].record).await.expect("…and the nested one");
        assert_eq!(bytes, b"PHOTOBYTES");

        // ── ⛔ And NOT a folder nobody shared: the second folder is refused,
        // which is what makes the first result evidence about the grant rather
        // than about the transport.
        let private = create_folder(&dispatch_a, "Private").await.expect("a second folder").id;
        let secret = place_bytes(&dispatch_a, &private, "secret.txt", b"ssh", None, None, None)
            .await
            .expect("placed");

        // ── ⛔⛔ `B-187` / `B-189`: **a folder share reaches that folder's bytes
        // and no other's, and knowing a hash grants nothing.** B knows the hash
        // of a file in a folder nobody shared with it (a hash is not a secret
        // worth the name: it travels in records, shares, logs) and tries every
        // road. When every folder's bytes sat in one granted namespace, the
        // first answered `ssh`.
        //
        // (a) By namespace: no folder share grants `system/content` at all.
        for ns in [NAMESPACE.to_string(), b187_namespace(&id), b187_namespace(&private)] {
            let leaked = file_offer::pull_in(&dispatch_b, &pid_owner, &ns, &secret.content).await;
            assert!(leaked.is_err(), "a folder share handed out an UNSHARED folder's bytes through `{ns}`: {leaked:?}");
        }
        // (b) Through the unshared folder's own path: the dispatcher refuses it,
        // before the handler runs — the grant is on the path.
        let private_path = file_path(&pid_owner, &private, "secret.txt");
        let leaked = file_offer::pull_file(&dispatch_b, &pid_owner, &private_path, &secret.content).await;
        assert!(matches!(&leaked, Err(e) if e.contains("status 403")), "the unshared folder's path: {leaked:?}");
        // (c) Through a path B holds, naming the other folder's blob: the record
        // there names other bytes, so the handler answers it `missing`, exactly
        // as a blob it does not hold (`A-23b-1`).
        let mine_path = file_path(&pid_owner, &id, "notes.md");
        let leaked = file_offer::pull_file(&dispatch_b, &pid_owner, &mine_path, &secret.content).await;
        assert!(
            matches!(&leaked, Err(e) if file_offer::is_not_served(e) && !e.contains("status 404")),
            "another folder's blob through a shared path: {leaked:?}"
        );
        let asked = crate::adapters::entity::remote_read::remote_execute(
            &dispatch_b,
            crate::domain::files::person_files::handler::handler_uri(&pid_owner),
            crate::domain::files::person_files::handler::GET_REQUEST.to_string(),
            crate::domain::files::person_files::handler::get_request_params(&secret.content, &[secret.content]).unwrap(),
            crate::adapters::entity::remote_read::resource_opts(&mine_path),
        )
        .await
        .expect("an answer");
        assert_eq!(
            (asked.status, asked.included.contains_key(&secret.content), content_response_lists(&asked.result, "missing")),
            (200, false, vec![secret.content]),
            "a blob the path does not name is answered as one not held"
        );
        // (d) Through a path B holds, naming ITS blob, asking for another blob's
        // hash as though it were a chunk: the handler serves only that blob's own.
        let asked = crate::adapters::entity::remote_read::remote_execute(
            &dispatch_b,
            crate::domain::files::person_files::handler::handler_uri(&pid_owner),
            crate::domain::files::person_files::handler::GET_REQUEST.to_string(),
            crate::domain::files::person_files::handler::get_request_params(&one.content, &[secret.content]).unwrap(),
            crate::adapters::entity::remote_read::resource_opts(&mine_path),
        )
        .await
        .expect("an answer");
        assert_eq!(
            (asked.status, asked.included.contains_key(&secret.content), content_response_lists(&asked.result, "missing")),
            (200, false, vec![secret.content]),
            "a hash outside the record's blob is answered as one not held, and not served"
        );
        // (e) FILES A12-1: the input is `app/files/get-request` with `blob_hash`
        // required. The system content type (`{hashes}`, CONTENT §6.2), and our
        // type without `blob_hash`, are each refused `400 invalid_params`.
        // Each carries an otherwise good body, so each refusal is the one named.
        let good = crate::domain::files::person_files::handler::get_request_params(&one.content, &[one.content]).unwrap();
        let system = Entity::new("system/content/get-request", good.data.clone()).unwrap();
        let no_blob = Entity::new(&good.entity_type, file_offer::get_params(&[one.content]).unwrap().data).unwrap();
        for (what, params) in [("the system type", system), ("no blob_hash", no_blob)] {
            let asked = crate::adapters::entity::remote_read::remote_execute(
                &dispatch_b,
                crate::domain::files::person_files::handler::handler_uri(&pid_owner),
                crate::domain::files::person_files::handler::GET_REQUEST.to_string(),
                params,
                crate::adapters::entity::remote_read::resource_opts(&mine_path),
            )
            .await
            .expect("an answer");
            let code = asked.result.data.windows(b"invalid_params".len()).any(|w| w == b"invalid_params");
            let served = asked.included.contains_key(&one.content);
            assert_eq!((asked.status, code, served), (400, true, false), "A12-1, {what}: refused invalid_params, the blob not served");
        }
        // (f) FILES A5-1 `[MUST]`: no record at a path the caller may read is `404 not_found`, the code
        // a tree `get` gives. Red if the handler spells it otherwise (it said `file_not_found`, which is
        // LOCAL-FILES' mounted-folder code, until core-rust's census read it, `B-345`).
        let absent = file_path(&pid_owner, &id, "absent.md");
        let asked = crate::adapters::entity::remote_read::remote_execute(
            &dispatch_b,
            crate::domain::files::person_files::handler::handler_uri(&pid_owner),
            crate::domain::files::person_files::handler::GET_REQUEST.to_string(),
            crate::domain::files::person_files::handler::get_request_params(&one.content, &[one.content]).unwrap(),
            crate::adapters::entity::remote_read::resource_opts(&absent),
        )
        .await
        .expect("an answer");
        let spelled = |code: &[u8]| asked.result.data.windows(code.len()).any(|w| w == code);
        assert_eq!(
            (asked.status, spelled(b"not_found"), spelled(b"file_not_found")),
            (404, true, false),
            "A5-1: no record at the path is `404 not_found`"
        );

        let seen = read_peer_folder(&dispatch_b, &pid_owner, &private).await;
        match &seen {
            Err(e) => assert_eq!(
                e.kind(),
                "not-shared",
                "an unshared folder must refuse as `not-shared`; `faulted` means the status was \
                 not 403 and `unreachable` means this measured the transport. Got: {e}"
            ),
            Ok(rows) => panic!("an unshared folder listed {} row(s) to a stranger", rows.files.len()),
        }

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⭐ `B-226`: *Shared with me* opens **one level at a time**, pages a level
    /// that is long, and a *Can view* reader's *Save a copy to my files* makes a
    /// folder of its own — a new id, the same files and bytes.
    ///
    /// **Falsify** by making `read_peer_level` return the walk: the top level
    /// then lists `trip/a.bin`, and the first assertion reds.
    #[tokio::test]
    async fn a_shared_folder_opens_one_level_at_a_time_and_saves_as_a_copy() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        for (rel, body) in [("notes.md", &b"the notes"[..]), ("trip/a.bin", b"AAA"), ("trip/2024/b.bin", b"BBBB")] {
            place_bytes(&dispatch_a, &id, rel, body, None, None, None).await.expect("placed");
        }
        let many = LEVEL_PAGE + 5;
        for n in 0..many {
            place_bytes(&dispatch_a, &id, &format!("many/f{n:03}.txt"), format!("{n}").as_bytes(), None, None, None)
                .await
                .expect("placed");
        }
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        for _ in 0..4 {
            if !sync.sync_awaited(&owner).await.wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_owner}"));
        tokio::time::timeout(Duration::from_secs(2), connect).await.expect("in time").expect("connects");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

        let names = |l: &PeerLevel| (l.dirs.clone(), l.files.iter().map(|f| f.rel.clone()).collect::<Vec<_>>());
        let top = read_peer_level(&dispatch_b, &pid_owner, &id, "", 0).await.expect("the top level");
        assert_eq!(names(&top), (vec!["many".to_string(), "trip".into()], vec!["notes.md".to_string()]), "one level, folders first");
        assert_eq!((top.page, top.pages, top.total), (0, 1, 3));
        let trip = read_peer_level(&dispatch_b, &pid_owner, &id, "trip", 0).await.expect("one level down");
        assert_eq!(names(&trip), (vec!["trip/2024".to_string()], vec!["trip/a.bin".to_string()]));
        let deep = read_peer_level(&dispatch_b, &pid_owner, &id, "trip/2024", 0).await.expect("two down");
        assert_eq!(names(&deep), (Vec::<String>::new(), vec!["trip/2024/b.bin".to_string()]));
        assert_eq!(deep.files[0].record.size, 4, "a file row carries its record");

        // ── A long level pages, and no row is on two pages.
        let p0 = read_peer_level(&dispatch_b, &pid_owner, &id, "many", 0).await.expect("page one");
        let p1 = read_peer_level(&dispatch_b, &pid_owner, &id, "many", 1).await.expect("page two");
        assert_eq!((p0.files.len(), p1.files.len(), p0.pages, p0.total), (LEVEL_PAGE, 5, 2, many));
        assert!(p0.files.last().unwrap().rel < p1.files[0].rel, "pages are slices of one order");
        let past = read_peer_level(&dispatch_b, &pid_owner, &id, "many", 9).await.expect("a page past the end");
        assert_eq!(past.page, 1, "a page past the end is the last page");

        // ── Save a copy: a folder of B's own, every file and its bytes.
        let copy = copy_peer_folder(&dispatch_b, &pid_owner, &id, "Holiday").await.expect("a copy");
        assert_ne!(copy.folder_id, id, "a copy is a NEW folder, never theirs under their id");
        assert_eq!((copy.copied, copy.failed.len(), copy.truncated), (3 + many, 0, false), "{:?}", copy.failed);
        let mine = read_own_folder(&dispatch_b, &copy.folder_id).await.expect("the copy lists");
        let b = mine.files.iter().find(|f| f.rel == "trip/2024/b.bin").expect("the deepest file was copied");
        assert_eq!(read_bytes(&dispatch_b, &copy.folder_id, &b.record).await.expect("its bytes are here"), b"BBBB");

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⭐ **Shared with me — discovered, not told.** A has three folders: one
    /// shared with B, one shared with C, one with nobody. B finds exactly the
    /// first, by reading A's share records over the grant the share itself
    /// authored.
    ///
    /// **Falsify** by dropping the `grantees().contains(me)` check: C's folder
    /// is still refused to B at the manifest read, so this stays green — the
    /// audience check is the second line, and the first is the grant. Falsify
    /// the grant instead by not publishing B's share: the listing of A's shares
    /// prefix reds as `not-shared`, because nothing grants B the prefix.
    #[tokio::test]
    async fn a_peer_finds_the_folders_shared_with_it_and_no_others() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        let (_other, pid_other, h_c) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let mine = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        let theirs = create_folder(&dispatch_a, "Work").await.expect("a folder").id;
        let _private = create_folder(&dispatch_a, "Private").await.expect("a folder").id;

        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        for (id, label, grantee) in [(&mine, "Holiday", &pid_reader), (&theirs, "Work", &pid_other)] {
            let share = crate::domain::share::Share::folder(
                &pid_owner,
                id,
                label,
                vec![crate::domain::share::AudienceMember::direct(grantee.as_str(), NOW)],
                NOW,
            );
            crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");
        }
        // Both grants authored BEFORE the dial (`B-104`).
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..8 {
            wrote.extend(sync.sync_awaited(&owner).await.wrote);
            if wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)) && wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_other)) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)), "no entry for the reader: {wrote:?}");

        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_owner}"));
        tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

        let found = folders_shared_with(&dispatch_b, &pid_owner, &pid_reader)
            .await
            .expect("the shares prefix lists for a peer something is shared with");
        assert_eq!(
            found,
            vec![SharedFolder {
                owner: pid_owner.clone(),
                folder_id: mine.clone(),
                label: "Holiday".into(),
                versions: false,
                unsettled: false,
            }],
            "B must find the folder shared with B — and not C's, and not the private one"
        );

        for h in [h_a, h_b, h_c] {
            h.abort();
        }
    }

    /// ⭐⭐ **`B-104`, in the order a person actually does it** — B connects to
    /// A FIRST (A can only share with a peer it knows), THEN A shares. B holds
    /// the handshake's grant, minted before the share existed, so B is refused;
    /// one `connect:renew` later, over the same connection, B finds the folder.
    ///
    /// **Falsify** by making `folders_shared_with_renewing` skip the renew: the
    /// second read stays `not-shared` — measured — which is the bug a person met
    /// before this existed.
    /// Run the owner's reconcile until it has caught up with every share.
    async fn settle(sync: &mut crate::domain::share::ShareSync, owner: &Peers) {
        for _ in 0..4 {
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
            sync.sync_awaited(owner).await;
        }
    }

    /// ⛔⛔ **A SECOND folder shared with a peer we already reached is found too**
    /// — the reconcile authors the kernel's canonical policy key
    /// (`share::policy_key_for`), not the Base58 pre-contact form the kernel
    /// re-keys on first match and never reads again. Before that, the first
    /// share reached the peer and every later change to what we share with them
    /// was shadowed: a second folder, *let them keep it in sync*.
    #[tokio::test]
    async fn a_second_folder_shared_with_a_peer_already_reached_is_found_after_one_renew() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        let share_one = |id: &str, label: &str| {
            crate::domain::share::Share::folder(
                &pid_owner,
                id,
                label,
                vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
                NOW,
            )
        };
        // ── The first folder, shared before B connects: the ordinary road.
        let first = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        crate::domain::share::publish_share(&writer, &pid_owner, &share_one(&first, "Holiday")).expect("encodes");
        settle(&mut sync, &owner).await;
        tokio::time::timeout(Duration::from_secs(2), reader.connect_peer(&pid_reader, format!("memory://{pid_owner}")))
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");
        let found = folders_shared_with(&dispatch_b, &pid_owner, &pid_reader).await.expect("the first share lists");
        assert_eq!(found.len(), 1);

        // ── THEN a second folder. Renewed, B must find both.
        let second = create_folder(&dispatch_a, "Work").await.expect("a folder").id;
        crate::domain::share::publish_share(&writer, &pid_owner, &share_one(&second, "Work")).expect("encodes");
        settle(&mut sync, &owner).await;
        reader.renew_peer(&pid_reader, &pid_owner).await.expect("renew");
        let mut ids: Vec<String> = folders_shared_with(&dispatch_b, &pid_owner, &pid_reader)
            .await
            .expect("both shares list")
            .into_iter()
            .map(|f| f.folder_id)
            .collect();
        ids.sort();
        let mut want = vec![first.clone(), second.clone()];
        want.sort();
        assert_eq!(ids, want, "the renewed grant does not carry the second folder");
        read_peer_folder(&dispatch_b, &pid_owner, &second)
            .await
            .expect("the second folder's files list — its grant reached the kernel");

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⛔ **A folder shared after connecting, by an owner who ALREADY shares
    /// something our handshake covers** (B-132). The public feed share grants
    /// the shares prefix, so the listing is let through — and lists only what
    /// the stale grant covers, so the new folder's record is ABSENT, not
    /// refused (measured: the listing held only the feed's manifest). The
    /// renewing read must renew on a granted listing, not only a refused one.
    ///
    /// **Falsifier:** the plain read, after the folder share, finds nothing.
    #[tokio::test]
    async fn a_folder_shared_after_connecting_is_found_when_the_listing_was_already_granted() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);

        // ── Before B connects: the owner's feed goes public (the composer's default).
        assert!(crate::domain::feed::feed_disclosure::apply_default(&owner, &writer, &pid_owner, NOW));
        settle(&mut sync, &owner).await;
        tokio::time::timeout(Duration::from_secs(2), reader.connect_peer(&pid_reader, format!("memory://{pid_owner}")))
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

        // ── THEN a folder, shared with B.
        let folder = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &folder,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("encodes");
        settle(&mut sync, &owner).await;

        let plain = folders_shared_with(&dispatch_b, &pid_owner, &pid_reader)
            .await
            .expect("the listing is granted by the public feed share");
        assert!(plain.is_empty(), "the handshake grant predates the folder share, so the plain read finds nothing");

        let found = folders_shared_with_renewing(
            &dispatch_b,
            &pid_owner,
            &pid_reader,
            reader.renew_peer(&pid_reader, &pid_owner),
        )
        .await
        .expect("renewed, the folder lists");
        assert_eq!(found.iter().map(|f| f.folder_id.clone()).collect::<Vec<_>>(), vec![folder]);

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    #[tokio::test]
    async fn a_folder_shared_after_the_connection_is_found_after_one_renew() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // ── B connects first.
        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_owner}"));
        tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");

        // ── THEN A makes a folder and shares it with B.
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch_a, "Holiday").await.expect("a folder").id;
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");
        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..8 {
            wrote.extend(sync.sync_awaited(&owner).await.wrote);
            if wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_reader)), "no entry for the reader: {wrote:?}");

        // ── Before a renew: B holds the old grant and is refused.
        match folders_shared_with(&dispatch_b, &pid_owner, &pid_reader).await {
            Err(e) => assert_eq!(e.kind(), "not-shared", "expected B-104's refusal, got {e}"),
            Ok(found) => panic!(
                "B found {found:?} on the handshake's grant — the share reached a connected \
                 peer without a renew, so this test no longer measures B-104"
            ),
        }

        // ── The product's road: refused, one renew, ask again.
        let found = folders_shared_with_renewing(
            &dispatch_b,
            &pid_owner,
            &pid_reader,
            reader.renew_peer(&pid_reader, &pid_owner),
        )
        .await
        .expect("after a renew, the shares prefix lists for the peer it was shared with");
        assert_eq!(found.iter().map(|f| f.folder_id.as_str()).collect::<Vec<_>>(), [id.as_str()]);
        // …and the folder's files, which is what a person opens next.
        read_peer_folder(&dispatch_b, &pid_owner, &id).await.expect("the folder lists after a renew");

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// The whole two-device road, run once and reported, so that the gate pair
    /// below measures **one** road and the two cannot drift apart.
    struct PullRoad {
        /// The app tier's own `revision:fetch` at the owner — the
        /// discriminator, and the reason a `502` below is readable at all.
        direct_fetch: u32,
        outcome: PullOutcome,
        /// The FOLLOWER's own folder, read by the product's own local reader.
        listing: FolderListing,
        bytes_local: Result<Vec<u8>, String>,
        bytes_from_owner: Result<Vec<u8>, String>,
    }

    /// ⭐⭐⭐ **`B-103` increment 1's road, end to end between two real peers:**
    /// a versioned folder with two files on one device, shared **with the
    /// versions** (F-12), adopted on the other device (`B-114`), and pulled.
    ///
    /// Everything here is the product's own act — `create_folder`,
    /// `place_bytes`, `Share::folder(...).with_versions(true)`, `ShareSync`,
    /// `enable_versioning`, `relabel`, `pull_folder`. Nothing builds a
    /// `GrantEntry`, calls `configure`, or computes a prefix hash.
    ///
    /// ## ⛔ Three steps a later session must not read as scaffolding
    ///
    /// 1. **The share is authored BEFORE the dial** — `assemble_inbound_grants`
    ///    unions the matched policy entry at **authenticate** time, so a peer
    ///    connected first and granted second reads `403` until it re-handshakes
    ///    (`B-104`).
    /// 2. **The follower ADOPTS the id** — a versioned prefix plus a local
    ///    label, in increment 0's order (config before record). `handle_pull`
    ///    merges the remote DAG *into* a local one, so a prefix never committed
    ///    here has no head to merge into and the pull is **`400 no_head`**.
    ///    Measured: that is the exact refusal without these two calls. This is
    ///    `B-114`'s F-1 id adoption, standing in for the surface that will do it.
    /// 3. **The app tier's own `fetch` runs first** — `handle_pull` reports
    ///    every outbound failure as `502 remote_fetch_failed`, folding *no
    ///    route*, *the grant refused us* and *the remote has nothing* into one
    ///    status. Without this arm a `502` is unattributable.
    async fn pull_road(registry: std::sync::Arc<MemoryTransportRegistry>) -> PullRoad {
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (follower, pid_follower, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // ── The owner's device: a versioned folder with two files.
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let made = create_folder(&dispatch_a, "Holiday").await.expect("a folder");
        assert_eq!(
            made.versioning,
            VersioningState::On,
            "the folder is not versioned, so there is no version DAG to pull"
        );
        place_bytes(&dispatch_a, &made.id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("the first file is placed");
        place_bytes(&dispatch_a, &made.id, "trip/photo.bin", b"PHOTOBYTES", None, None, None)
            .await
            .expect("the second file is placed");

        // ── The share, WITH the versions: F-12's derived grant is what the
        // `fetch` *inside* `handle_pull` is authorized by at the owner.
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &made.id,
            "Holiday",
            vec![crate::domain::share::AudienceMember::direct(&pid_follower, NOW)],
            NOW,
        )
        .with_versions(true);
        crate::domain::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");

        let mut sync = crate::domain::share::ShareSync::new(&owner, &pid_owner);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..4 {
            wrote.extend(sync.sync_awaited(&owner).await.wrote);
            if wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_follower)) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(
            wrote.iter().any(|(k, _)| *k == crate::domain::share::policy_key_for(&pid_follower)),
            "the reconcile authored no entry for the follower: {wrote:?}"
        );

        // ── The follower dials the owner.
        let connect = follower.connect_peer(&pid_follower, format!("memory://{pid_owner}"));
        tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch_b = follower.dispatch_handle(&pid_follower).expect("the follower is routed");

        // ── Step 2: the follower adopts the id (`B-114`).
        let adopted = enable_versioning(&dispatch_b, &made.id).await;
        assert_eq!(
            adopted,
            VersioningState::On,
            "the follower could not version the prefix it is adopting"
        );
        relabel(&dispatch_b, &made.id, "Holiday").await.expect("the follower's own label");

        // ── Step 3: the discriminator.
        let direct_fetch = dispatch_b
            .execute(
                format!("entity://{pid_owner}/system/revision"),
                "fetch".into(),
                entity_sdk::revision::build_fetch_params(
                    folder_prefix(&pid_owner, &made.id),
                    None,
                    None,
                ),
                ExecuteOptions::default(),
            )
            .await
            .map(|r| r.status)
            .unwrap_or(0);

        // ── ⭐⭐ `K-27` §3's precondition, measured rather than assumed: the
        // follower DOES hold a session for the owner. **This assertion is what
        // made the second defect findable, and it stays for that reason.**
        //
        // `outbound_sub_dispatch_authorized` reads
        // `/{pid}/system/peer/session/{identity-hex}` → `held_capability` to
        // decide whether Dimension 4 may be relaxed by a target-minted
        // credential. ⇒ so when the relax does not fire, it is **not** because
        // there is no session: the row is here, and the question is what is
        // inside it. That narrowing is the difference between *"the harness
        // never handshook"* (ours) and *"the credential is absent from the
        // session, or does not cover this handler"* (theirs, `core/peer`), and
        // without this assertion the packet could not tell them apart.
        //
        // ⭐ **It was the second**, and they traced it one step further: the row
        // was present and the credential covered `revision:fetch`, but
        // `collect_chain_bundle` answered `Unreachable` on it — the capability
        // was held without its granter's identity, because the explicit-dial
        // road never ingested the chain. ⇒ *"the session exists"* and *"the
        // session's contents are usable"* are two readings, and a listing count
        // only ever answers the first.
        let sessions =
            follower.tree_listing(&pid_follower, &format!("/{pid_follower}/system/peer/session/"));
        assert_eq!(
            sessions.len(),
            1,
            "the follower holds {} session row(s) after a successful dial — `K-27` §3's reading \
             assumes exactly one, for the owner. Zero means this harness never completed a \
             handshake and every conclusion below is about the rig: {:?}",
            sessions.len(),
            sessions.iter().map(|r| r.path.clone()).collect::<Vec<_>>()
        );

        // ── ⭐⭐⭐ THE PULL. Dispatched at the FOLLOWER, naming the owner.
        // The same folder id on both devices — two agents of one person (S4/S5)
        // — so only the peer-id in the prefix differs, which is exactly why
        // `remote_prefix` is never `None` here.
        let outcome = pull_folder(&dispatch_b, &pid_owner, &made.id, &made.id, &agreed_rule(None, None, false)).await;
        eprintln!("[B-103/1] app-tier fetch at the owner = {direct_fetch}");
        eprintln!("[B-103/1] pull outcome = {outcome:?}");

        let listing = read_folder(&follower, &pid_follower, &made.id);
        let first = listing.files.first().map(|f| (f.rel.clone(), f.record.clone()));
        let (bytes_local, bytes_from_owner) = match first {
            Some((rel, record)) => (
                read_bytes(&dispatch_b, &made.id, &record).await,
                read_peer_file_bytes(&dispatch_b, &pid_owner, &made.id, &rel, &record).await,
            ),
            None => (Err("no record arrived".into()), Err("no record arrived".into())),
        };

        for h in [h_a, h_b] {
            h.abort();
        }
        PullRoad { direct_fetch, outcome, listing, bytes_local, bytes_from_owner }
    }

    /// ⭐⭐⭐ **`FILES-PULL-ARRIVES` — a folder pulled from another device
    /// arrives, with its files. THE ROW `entity-core-rust` ASKED US FOR, and it
    /// is LIVE: no `#[ignore]`, no patch, their committed tip.**
    ///
    /// Their `ROUTING-2026-11-10-d` §2.2: *"What it does not show: a successful
    /// two-peer `pull`. No row in this tree runs one through the SDK. That is
    /// the measurement your two-device arm makes, and we would like to see its
    /// number"*, and §6 records it as deliberately not done.
    ///
    /// ## ⭐ `K-27` IS CLOSED — and the second defect is the one worth keeping
    ///
    /// This row was `#[ignore]`d for one day, against a kernel where it could
    /// not pass. `entity-core-rust` `6aaae7e` took the patch and found a
    /// **second** defect underneath it, either one of which refuses every pull:
    ///
    /// 1. `system/revision` declared no `internal_scope()` — ours, patched,
    ///    taken **at `peers: None`**, not the `["*"]` we shipped under protest.
    /// 2. ⭐⭐ **The §6.5 dialer-side credential ingestion was written inline in
    ///    the LAZY dial road (`adopt_transport_connection`) and missing from the
    ///    EXPLICIT one (`connect_and_pool`) — which is the road this arm uses.**
    ///    So the follower held the owner's capability without its granter's
    ///    identity, `collect_chain_bundle` answered `Unreachable`, and
    ///    `presented_credential_relaxes_peers` returned `false` before its
    ///    coverage check ran. Now one function, `keep_the_held_connection_grant`,
    ///    called by both roads.
    ///
    /// ⇒ **`peers: ["*"]` would have turned this row green while deleting the
    /// Dimension-4 check and leaving every other explicit-dial sub-dispatch
    /// unrelaxed.** The wildcard was the wrong half of the fix, and the thing
    /// that found the right one was declining to take it.
    ///
    /// **Measured here 2026-11-11, `make test-one
    /// T=a_folder_pulled_from_another_device CORE_RUST_REF=6aaae7e`, no patch:
    /// `1 passed; 0 failed`**, outcome `Merged { status: "fast_forward",
    /// changed: 0, removed: 0, conflicts: [] }`, and the follower's own folder
    /// listing `["notes.md", "trip/photo.bin"]`.
    ///
    /// ## ⭐⭐ The two things this road taught that nothing else could
    ///
    /// 1. ⛔ **A pull transports the folder's RECORDS, not its BYTES.** Measured
    ///    here in both directions: the record arrives and `read_bytes` on the
    ///    follower says *the browser no longer holds the file's contents*, while
    ///    `read_peer_file_bytes` at the owner returns them. The version DAG
    ///    covers the bindings under the prefix; a file's bytes live in the
    ///    content namespace and are reached by hash, which is a separate grant
    ///    and a separate road. ⇒ **F-11's *"kept current"* is `pull` PLUS a byte
    ///    pass**, and a surface reporting *"your folder is on both devices"* off
    ///    a `fast_forward` alone would be untrue about every file the person
    ///    then tried to open. That second leg is `B-122`.
    /// 2. ⚠ **`changed` and `removed` are `0` on a fast-forward even when a
    ///    whole folder arrived** — `merge_status_result("fast_forward", …, 0, 0,
    ///    …)` passes literal zeroes. **Ruled by the kernel seat, and the ruling
    ///    is that the values stay**: they are optional fields of their
    ///    `merge-result` descriptor that **only the three-way merge writes**, and
    ///    changing them would change what goes on the wire for a field §4.4.8's
    ///    fast-forward does not define (their `-11-a` §4). ⇒ **the counts are
    ///    `0` on `fast_forward`, `already_in_sync` and `remote_empty` by
    ///    specification, so no surface may render them as *"n files updated"* —
    ///    read the tree.** Nothing here asserts on them: the evidence that the
    ///    folder landed is the follower's own listing.
    #[tokio::test]
    async fn a_folder_pulled_from_another_device_arrives_with_its_files() {
        let road = pull_road(MemoryTransportRegistry::new()).await;

        assert!(
            road.direct_fetch < 400,
            "the versions grant does not authorize `revision:fetch` at all (status {})",
            road.direct_fetch
        );

        let status = match &road.outcome {
            PullOutcome::Merged { status, .. } => status.clone(),
            other => panic!(
                "the pull did not merge: {other:?}. A `Refused` naming `502 \
                 remote_fetch_failed … status=403 capability_denied` is `K-27` REGRESSED — \
                 either `system/revision` has lost its `internal_scope()`, or a dial road has \
                 stopped calling `keep_the_held_connection_grant`, and those are two different \
                 reverts in `entity-core-rust` (their `-11-a` §1 names the mutation row for \
                 each). `RemoteEmpty` means the two prefixes did not line up, so check that \
                 `remote_prefix` is sent. `Refused` with `400 no_head` means the follower never \
                 adopted the id (`B-114`)"
            ),
        };
        assert!(
            road.outcome.conflicts().is_empty(),
            "a first pull into a freshly adopted folder reported conflicts: {:?}",
            road.outcome.conflicts()
        );

        // ⭐⭐ The assertion that makes this a SYNC measurement rather than a
        // dispatch measurement: a status proves the merge RAN (increment 0's
        // lesson), and only the follower's own tree proves it LANDED.
        let names: Vec<&str> = road.listing.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(
            names,
            ["notes.md", "trip/photo.bin"],
            "the pull reported `{status}` and the follower's own folder does not hold the \
             owner's files. Unreadable: {:?}",
            road.listing.unreadable
        );

        // ⭐⭐ Finding 1, asserted in BOTH directions so neither half can change
        // silently: the bytes are not here, and they are reachable there.
        assert!(
            road.bytes_local.is_err(),
            "the pull transported a file's BYTES into the local content store. That is a better \
             world than the one measured — but `B-122` and F-11's copy are both written for the \
             road where it does not, so re-read them before taking this as a win: {:?}",
            road.bytes_local.as_ref().map(|b| b.len())
        );
        assert_eq!(
            road.bytes_from_owner.as_deref(),
            Ok(b"the notes".as_slice()),
            "the record arrived and its bytes are not fetchable from the owner either, so the \
             folder cannot be opened on this device at all — check the share's `system/content` \
             resource"
        );
    }
}

/// ⭐⭐⭐ **`B-103` increment 0 — a folder's versioning, against the real handler.**
///
/// These run on a Direct peer with `system/revision` registered, and every
/// reading is **the handler's own answer**: `revision:log` echoes the prefix and
/// returns the version walk, so nothing here computes a `prefix_hash` or derives
/// a head path. ⛔ That is not style — a hash we computed ourselves would be a
/// second expression of the engine's derivation, able to be wrong in precisely
/// the way that reads as *"no version"* (`memory/method-how-we-measure`, the
/// `B-85` probe's lesson).
#[cfg(test)]
mod versioning_tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use entity_handler::ExecuteOptions;

    /// ⭐ The guard under [`ensure_root_folder`]: two callers that overlap run
    /// the operation ONCE. ⚠ Measured with a `make` that yields, because a
    /// Direct-arm dispatch completes without yielding and so cannot race in a
    /// native test at all — the race is the Worker arm's and a browser's.
    /// **Falsified** by deleting the in-flight wait: `ran` is 2.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_overlapping_callers_run_the_root_making_once() {
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let make = |ran: std::sync::Arc<std::sync::atomic::AtomicUsize>| move || async move {
            ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            crate::adapters::entity::dispatch_handle::delay_ms(60).await;
            Ok::<String, String>("root-id".to_string())
        };
        let pid = format!("once-{}", mint_folder_id());
        let (a, b) = tokio::join!(once_per_peer(&pid, make(ran.clone())), once_per_peer(&pid, make(ran.clone())));
        assert_eq!((a.unwrap(), b.unwrap()), ("root-id".to_string(), "root-id".to_string()));
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1, "two overlapping callers ran it twice");
    }

    /// ⭐ `B-150`: a root made under the old name (any locale's *My files*) takes
    /// the new one on its next lookup; a name the person chose is left alone.
    /// Falsified: without the relabel the first assertion reads "Meine Dateien".
    #[tokio::test]
    async fn a_root_made_as_my_files_is_renamed_and_a_chosen_name_is_not() {
        let label = |peers: &Peers, pid: &str, id: &str| {
            peers.get_entity(pid, &folder_record_path(pid, id)).and_then(|e| Folder::from_entity(&e).ok()).map(|f| f.label)
        };
        for (old, expect) in [("Meine Dateien", "Files Hub"), ("Holiday photos", "Holiday photos")] {
            let peers = Peers::new_direct();
            let pid = peers.primary_peer_id().to_string();
            let dispatch = peers.dispatch_handle(&pid).expect("routed");
            let id = ensure_root_folder(&dispatch, old).await.expect("a root");
            if old != "Meine Dateien" {
                relabel(&dispatch, &id, old).await.expect("the person renames it");
            }
            ROOTS.lock().unwrap().get_or_insert_with(Default::default).remove(&pid);
            assert_eq!(ensure_root_folder(&dispatch, "Files Hub").await.expect("a root"), id, "the same root");
            assert_eq!(label(&peers, &pid, &id).as_deref(), Some(expect), "{old}");
        }
    }

    /// ⭐ `S-2`: a root made through the product is one ordinary folder, the
    /// pointer names it, and a later session that has forgotten it finds the
    /// same one in the tree rather than minting a second.
    /// ⛔ **A field a newer device added survives a rename and a rule change
    /// from here** (plan §3b Q3's finding). Both used to decode the record into
    /// the two fields this host knows and write that back, so the third field
    /// was dropped on every device at the next pull.
    #[tokio::test]
    async fn a_rename_and_a_rule_change_keep_a_field_this_host_does_not_know() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = create_folder(&dispatch, "Photos").await.expect("made");
        let path = folder_record_path(&pid, &made.id);
        let newer = Entity::new(
            FOLDER_TYPE,
            to_ecf(&Value::Map(vec![(text("label"), text("Photos")), (text("x-colour"), text("teal"))])),
        )
        .unwrap();
        dispatch.put(path.clone(), newer).await.expect("a newer device's record");
        relabel(&dispatch, &made.id, "Holiday").await.expect("renamed");
        set_merge_rule(&dispatch, &made.id, Some(MergeRule::choose())).await.expect("rule set");
        let now = read_own_entity(&dispatch, &path).await.unwrap().expect("the record");
        let body = body_of(&now, FOLDER_TYPE).unwrap();
        assert_eq!(field(&body, "x-colour").and_then(|v| v.as_text()), Some("teal"), "a field this host does not know was dropped");
        let folder = Folder::from_entity(&now).unwrap();
        assert_eq!((folder.label.as_str(), folder.merge), ("Holiday", Some(MergeRule::choose())));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_racing_drops_make_one_root_and_a_fresh_session_finds_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("the primary peer is routed");

        let (a, b) = tokio::join!(
            ensure_root_folder(&dispatch, "Files Hub"),
            ensure_root_folder(&dispatch, "Files Hub")
        );
        let (a, b) = (a.expect("a root"), b.expect("a root"));
        assert_eq!(a, b, "two racing callers made two roots");
        assert_eq!(list_folders(&peers, &pid).len(), 1, "exactly one folder exists");
        assert_eq!(root_folder_id(&peers, &pid).as_deref(), Some(a.as_str()), "the pointer names it");

        // A fresh session: the process cache is gone, the tree is not.
        ROOTS.lock().unwrap().get_or_insert_with(Default::default).remove(&pid);
        assert_eq!(ensure_root_folder(&dispatch, "Files Hub").await.expect("a root"), a);
        assert_eq!(list_folders(&peers, &pid).len(), 1, "a fresh session did not mint a second root");

        // And a file placed at the root is an ordinary F-2 record in it.
        place_bytes(&dispatch, &a, "notes.txt", b"hello", None, None, None).await.expect("placed");
        let listed = read_folder(&peers, &pid, &a);
        assert_eq!(listed.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), ["notes.txt"]);
    }

    /// The version walk for a prefix, **as `revision:log` reports it** (§4.4.2).
    /// Empty when the prefix has never been committed.
    async fn versions(peers: &Peers, pid: &str, prefix: &str) -> Vec<Hash> {
        let result = peers
            .execute(
                pid,
                "system/revision".into(),
                "log".into(),
                entity_sdk::revision::build_log_params(prefix.to_string(), None, None),
                ExecuteOptions::default(),
            )
            .await
            .expect("the revision handler is registered on a Direct peer");
        assert!(result.status < 400, "revision:log refused the prefix: status {}", result.status);
        let log = entity_sdk::revision::decode_log_result(&result.result).expect("the log decodes");
        // ⚠ The handler echoes the prefix it walked. Asserting it here is what
        // makes a zero-length walk mean *no versions* rather than *we asked
        // about a different prefix* — the two are indistinguishable in a count.
        assert_eq!(log.prefix, prefix, "revision:log walked a prefix we did not ask for");
        log.versions
    }

    /// ⭐⭐⭐ **`FILES-FOLDER-HISTORY` — a folder made through the product is
    /// versioned, its LABEL is inside the version chain, and a placed file advances
    /// it.**
    ///
    /// Three assertions, and each one is a design decision's gate:
    ///
    /// 1. **`versioning` is `On`** — the real handler accepts `auto_version` over a
    ///    `files/{id}/` prefix in the **fully-qualified** form. ⛔ This is
    ///    `K-19`'s regression gate from the product side: before
    ///    `entity-core-rust` `79f333b` an absolute prefix returned **status 200
    ///    and matched nothing**, so a gate asserting only *the config was
    ///    accepted* would have passed on the defect. Hence (2).
    /// 2. **The walk is non-empty before any file is placed** — which is the
    ///    gate on [`create_folder`]'s ordering: the config goes in *before* the
    ///    `.folder` record, so the label's own write is the folder's first
    ///    version. Reverse the two lines in `create_folder` and this reds.
    ///    Without it, a `pull` would deliver a folder with no name.
    /// 3. **A placed file ADVANCES the walk** — asserted as a **delta**, never
    ///    as an absolute count (`AP83`): the number of versions a label write
    ///    produces is the engine's business, and a gate pinning it would fail on
    ///    a kernel that batches differently while the property still holds.
    ///
    /// **Falsified** by deleting the `enable_versioning` call: (1) reds on `Off`.
    /// By swapping the config and the put: (2) reds with an empty walk. By
    /// passing `auto_version: false`: (2) and (3) both red.
    #[tokio::test]
    async fn a_folder_made_through_the_product_is_versioned_and_a_placed_file_advances_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("the primary peer is routed");

        let made = create_folder(&dispatch, "Holiday").await.expect("a folder");
        assert_eq!(
            made.versioning,
            VersioningState::On,
            "the real handler refused auto-version over a folder prefix — read its status before \
             touching `enable_versioning`; the params are the SDK's own builder"
        );

        let prefix = folder_prefix(&pid, &made.id);
        let after_create = versions(&peers, &pid, &prefix).await;
        assert!(
            !after_create.is_empty(),
            "the folder's own label write produced no version. Either the config landed AFTER the \
             `.folder` put (so the label is outside the version chain and a pull delivers an untitled \
             folder), or the prefix form stopped matching (`K-19`)"
        );

        // ── and a placed file advances it.
        place_bytes(&dispatch, &made.id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("the file is placed");
        let after_place = versions(&peers, &pid, &prefix).await;
        assert!(
            after_place.len() > after_create.len(),
            "a placed file did not advance the folder's version chain: {} version(s) before, {} after. \
             The config is accepted and auto-version is not firing — which is exactly what `K-19` \
             looked like, so re-read `engine::local_canonical_prefix` before suspecting this file",
            after_create.len(),
            after_place.len()
        );
    }

    /// `enable_versioning` **refuses an unaddressable id without dispatching** —
    /// the same guard every other writer here carries, so a bad id cannot put a
    /// config at a prefix that is not a folder.
    #[tokio::test]
    async fn versioning_refuses_an_id_that_is_not_a_folder() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        for bad in ["", "..", "a/b", FOLDER_RECORD] {
            match enable_versioning(&dispatch, bad).await {
                VersioningState::Off(why) => assert!(why.contains("not a folder id"), "{bad:?}: {why}"),
                VersioningState::On => panic!("{bad:?} was configured as a folder prefix"),
            }
        }
    }

    /// ⭐⭐⭐ **THE MEASUREMENT `B-103` increment 0 owes — what a folder COSTS
    /// once its versioning is on, and whether that cost grows.**
    ///
    /// A green that auto-version fires says nothing about what it costs, and the
    /// cost is the open question: `H-1` makes a kept version retain every byte
    /// it names **transitively**, so a folder's price is not its current
    /// contents. ⚠ **The operator's standing question is which peer should carry
    /// this** — it runs on the system peer today — and that is a decision about
    /// this number, so the number is measured rather than asserted about.
    ///
    /// ## What makes it a measurement rather than an anecdote
    ///
    /// **A control arm.** The same `N` edits are run twice: once on a folder
    /// whose versioning is on, once on a folder with **no config at all**. The
    /// difference between the two is auto-version's price; the second arm is
    /// what the bytes and the records would have cost anyway. ⛔ Without it this
    /// would report the cost of *writing files* and attribute it to versioning.
    ///
    /// **And the shape, not just the total.** The deltas are reported for the
    /// first half and the second half of the run separately, because *"what
    /// happens as it grows"* is answered by whether edit 16 costs what edit 1
    /// did — a linear cost is a capacity question, a super-linear one is a
    /// design defect. That comparison is the assertion; the absolute numbers are
    /// printed and deliberately **not** pinned, since the engine's internal
    /// node count is its business and a gate on it would red on an unrelated
    /// kernel improvement.
    ///
    /// ⚠ **Direct arm only, and that is a real limit.** `entity_count` /
    /// `path_count` are exact on Direct and a **cache-derived estimate** on
    /// Worker (`Sdk::entity_count`'s own caveat: *"accurate only for the
    /// prefixes the consumer has subscribed to"*). So this measures the native
    /// store, and the browser's OPFS cost is **not** covered here. Named rather
    /// than implied.
    ///
    /// ## What it measured, 2026-11-10 (the reference point, not a budget)
    ///
    /// `make test-one T=what_a_folders_versioning_costs`, Direct arm, 16 edits of
    /// one file, **byte-identical at `entity-core-rust` `a07efc0` and
    /// `615103e`** (their tree moved mid-session; re-run at the second rather
    /// than cited from the first):
    ///
    /// | arm | entities | first half | second half | paths |
    /// |---|---|---|---|---|
    /// | versioning on | **+80** (5.0/edit) | +40 | +40 | +33 |
    /// | control (no config) | **+48** (3.0/edit) | +24 | +24 | +33 |
    ///
    /// ⇒ **versioning's own price is +32 entities over 16 edits — 2 per edit,
    /// and FLAT.** The halves are identical in both arms, so the cost is linear
    /// in the number of edits and **not** in the depth of the version chain already
    /// there. The person's folder still holds exactly two paths. The `+33` is
    /// the content store's own bookkeeping and is the same in both arms — see
    /// assertion 3.
    ///
    /// ⚠ **What this does NOT answer**, said rather than left to be assumed:
    /// how long a version is **kept**. `H-1` retains every byte a kept version
    /// names, and no retention bound is specified anywhere (arch's hole #2) — so
    /// *2 entities per edit* is a rate, and the total is that rate times a
    /// horizon nobody has set. A folder edited daily for a year is the question
    /// this measurement makes askable, not one it answers.
    ///
    /// Run it with the numbers:
    /// `make test-one T=what_a_folders_versioning_costs -- --nocapture`
    #[tokio::test]
    async fn what_a_folders_versioning_costs_per_edit_and_whether_it_grows() {
        /// Edits per arm. Two halves of eight, so the growth comparison has
        /// something to compare.
        const EDITS: usize = 16;

        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");

        // ── The arm under test: versioning on, through the product.
        let versioned = create_folder(&dispatch, "Versioned").await.expect("a folder");
        assert_eq!(versioned.versioning, VersioningState::On);

        // ── The control: a folder with NO config. Written the way
        //    `create_folder` writes its record, minus the one call.
        let plain_id = mint_folder_id();
        dispatch
            .put(
                folder_record_path(&pid, &plain_id),
                Folder::labelled("Plain").to_entity().unwrap(),
            )
            .await
            .expect("the control folder's record");

        // One edit = re-placing ONE path with distinct bytes, which is what a
        // person editing a file does. F-3 makes an unchanged save not a write,
        // so the bytes differ every round or the measurement measures nothing.
        //
        // ⛔⛔ **The folder id is IN the body, and that is a correction, not a
        // flourish.** The first version of this measurement used
        // `"revision {n}"` alone for both arms — so the control arm re-wrote
        // bytes the versioned arm had already stored, **content addressing
        // deduped every one of them**, and the control reported `+0 entities`
        // for sixteen edits. The run then read as *versioning costs 80 entities
        // and not versioning costs nothing*, which is the instrument's artefact
        // and not the substrate's behaviour. ⇒ a control that shares an input
        // with the arm it controls for is not a control (`memory/method-how-we-measure`:
        // *two readings of one thing is not two arms*).
        async fn edit(dispatch: &DispatchHandle, folder: &str, n: usize) {
            let body = format!("revision {n} of {folder}, with enough bytes to be a real blob");
            place_bytes(dispatch, folder, "notes.md", body.as_bytes(), None, None, None)
                .await
                .expect("the edit is placed");
        }

        let mut rows: Vec<(&str, usize, usize, usize, usize)> = Vec::new();
        for (label, folder) in [("versioning on", &versioned.id), ("control", &plain_id)] {
            let start = (peers.entity_count(&pid), peers.path_count(&pid));
            for n in 0..EDITS / 2 {
                edit(&dispatch, folder, n).await;
            }
            let mid = (peers.entity_count(&pid), peers.path_count(&pid));
            for n in EDITS / 2..EDITS {
                edit(&dispatch, folder, n).await;
            }
            let end = (peers.entity_count(&pid), peers.path_count(&pid));
            rows.push((
                label,
                mid.0 - start.0, // entities, first half
                end.0 - mid.0,   // entities, second half
                end.1 - start.1, // paths, whole run
                end.0 - start.0, // entities, whole run
            ));
        }

        // ── The report. Printed, because the number is the deliverable.
        println!("\n── what a folder's versioning costs ── {EDITS} edits of one file, Direct arm");
        println!("   (entity_count/path_count are EXACT on Direct and an estimate on Worker)");
        for (label, first, second, paths, total) in &rows {
            println!(
                "   {label:<12} entities +{total:<4} (first half +{first}, second half +{second})  \
                 paths +{paths}  ⇒ {:.1} entities/edit",
                *total as f64 / EDITS as f64
            );
        }
        let (on, control) = (&rows[0], &rows[1]);
        println!(
            "   ⇒ versioning's own price: +{} entities over {EDITS} edits ({:.1} per edit)\n",
            on.4 as i64 - control.4 as i64,
            (on.4 as f64 - control.4 as f64) / EDITS as f64
        );

        // ── The assertions, which are about SHAPE and not about magnitude.
        //
        // 1. Versioning costs something. If this reds, auto-version is not
        //    firing and the gate above is passing for the wrong reason.
        assert!(
            on.4 > control.4,
            "a versioned folder cost no more than an unversioned one over {EDITS} edits \
             ({} vs {}) — auto-version is not retaining anything",
            on.4,
            control.4
        );
        // 2. ⭐ **The growth question.** The second half must not cost
        //    dramatically more than the first. A factor of 2 is the ceiling —
        //    generous on purpose, because this is a defect detector, not a
        //    budget: linear is `1.0`, and anything walking the whole version DAG per
        //    write lands far above 2.
        let (first, second) = (on.1.max(1) as f64, on.2 as f64);
        assert!(
            second / first <= 2.0,
            "the cost per edit GROWS with the folder's version depth: first {} edits cost {} \
             entities, the next {} cost {} — ratio {:.2}. A per-write walk of the whole \
             version DAG is the shape that produces this, and it makes a folder's price \
             quadratic in its own age",
            EDITS / 2,
            on.1,
            EDITS / 2,
            on.2,
            second / first
        );
        // 3. ⭐⭐ **Arm zero: the PERSON still has one file in the folder.**
        //
        //    ⛔ **This assertion started out peer-wide and was wrong, and the
        //    way it was wrong is the useful part.** It asserted that the control
        //    arm touched **one** path for sixteen edits of one file; the run
        //    reported **33**, in BOTH arms. That is not versioning and not a
        //    defect: `place_bytes` ingests through
        //    `file_offer::ingest_into`, which **chunks** the bytes, and
        //    `system/content:ingest` binds the blob and each chunk at its own
        //    path in the namespace — so one edit of a small file is two content
        //    bindings, and 16 × 2 + 1 (the file record, bound once and re-bound
        //    after) is exactly 33.
        //
        //    ⇒ the peer-wide path count is the right thing to REPORT and the
        //    wrong thing to assert, because it counts the content store's
        //    bookkeeping alongside the person's files. What a folder's versioning
        //    must not do is multiply the **person's** paths, and that is what
        //    this now checks, at the folder's own prefix.
        for (label, folder) in [("versioning on", &versioned.id), ("control", &plain_id)] {
            let paths: Vec<String> = peers
                .tree_listing(&pid, &folder_prefix(&pid, folder))
                .into_iter()
                .map(|e| e.path)
                .collect();
            assert_eq!(
                paths.len(),
                2,
                "{label}: the folder holds {} path(s) after {EDITS} edits of ONE file, not the \
                 `.folder` record plus `notes.md`: {paths:?}. A version is not a new path in the \
                 person's folder — if it has become one, the engine is writing versions INTO the \
                 tracked prefix and a listing will show the person their own versions as files",
                paths.len()
            );
        }
    }

    /// ⚠ **A named hole, not coverage.** The `Ok(status >= 400)` arm of
    /// [`enable_versioning`] — *the handler reached us and refused* — has **no test
    /// here**, because a Direct peer with the real handler accepts a narrow
    /// `files/{id}/` config and nothing in reach makes it refuse one. The arm is
    /// three lines and is read by the `FolderCreated` surface above it; what is
    /// untested is the **refusal**, not the reporting. ⇒ `B-103` carries it, and
    /// the cheap falsifier when somebody needs it is §6.1's required-exclude
    /// validator, which refuses an un-excluded auto-version over a whole
    /// namespace.
    #[test]
    fn the_handler_refusal_arm_is_a_declared_hole() {
        // Deliberately asserts nothing about the substrate — it exists so the
        // hole is in the test list rather than only in a comment, and so
        // deleting the comment deletes a visible test.
        assert!(matches!(VersioningState::Off("x".into()), VersioningState::Off(_)));
        assert!(!VersioningState::Off("x".into()).is_on());
        assert!(VersioningState::On.is_on());
    }
}

#[cfg(test)]
mod tests {

    // ── F-13 ────────────────────────────────────────────────────────────

    #[test]
    fn a_folder_record_carries_a_rule_only_when_one_was_set() {
        let plain = Folder::labelled("Notes");
        assert_eq!(Folder::from_entity(&plain.to_entity().unwrap()).unwrap(), plain);
        let ruled = Folder { label: "Notes".into(), merge: Some(MergeRule::keep_both()) };
        assert_eq!(Folder::from_entity(&ruled.to_entity().unwrap()).unwrap(), ruled);
        assert_ne!(plain.to_entity().unwrap().data, ruled.to_entity().unwrap().data);
        // An unknown value is held verbatim, so agreement can refuse it.
        let odd = Folder { label: "N".into(), merge: Some(MergeRule { strategy: "lww".into(), deletion_resolution: None }) };
        assert_eq!(Folder::from_entity(&odd.to_entity().unwrap()).unwrap(), odd);
    }

    #[test]
    fn the_agreed_rule_is_both_halves_and_only_on_agreement() {
        let rule = |s: &str, d: &str| entity_sdk::revision::PerCallMergeRule { strategy: Some(s.into()), deletion_resolution: Some(d.into()) };
        let kb = MergeRule::keep_both();
        let explicit_default = MergeRule { strategy: "keep-both".into(), deletion_resolution: Some("preserve-on-conflict".into()) };
        let choose = MergeRule::choose();
        // ⭐ DRAFT 6: both absent is keep-both, BOTH halves passed.
        assert_eq!(agreed_rule(None, None, false), rule("keep-both", "preserve-on-conflict"));
        // Absent == explicit default, in both spellings.
        assert_eq!(agreed_rule(None, Some(&explicit_default), false), rule("keep-both", "preserve-on-conflict"));
        assert_eq!(agreed_rule(None, Some(&kb), false), rule("keep-both", "preserve-on-conflict"));
        assert_eq!(agreed_rule(Some(&choose), Some(&choose), false), rule("three-way", "preserve-on-conflict"));
        // Disagreement, an unknown value, or their record unread: nothing resolved by guessing.
        let disagree = rule("three-way", "three-way-fallthrough");
        assert_eq!(agreed_rule(Some(&choose), None, false), disagree);
        assert_eq!(agreed_rule(Some(&kb), Some(&kb), true), disagree);
        let lww = MergeRule { strategy: "lww".into(), deletion_resolution: None };
        assert_eq!(agreed_rule(Some(&lww), Some(&lww), false), disagree);
    }

    #[test]
    fn a_keep_both_copy_names_its_original() {
        assert_eq!(keep_both_original("notes.md.keep-both-0a1b2c3d"), Some("notes.md"));
        assert_eq!(keep_both_original("trip/a.keep-both-ABCDEF01"), Some("trip/a"));
        assert_eq!(keep_both_original(".folder.keep-both-00000000"), Some(".folder"));
        for not in ["notes.md", "x.keep-both-123", "x.keep-both-0a1b2c3g", ".keep-both-0a1b2c3d"] {
            assert_eq!(keep_both_original(not), None, "{not}");
        }
    }
    use super::*;
    use crate::adapters::entity::peers::Peers;

    fn file_record(bytes: &[u8]) -> FileRecord {
        FileRecord {
            content: Hash::sha256_over_bytes(bytes),
            size: bytes.len() as u64,
            media_type: None,
            modified_at: None,
        }
    }

    /// ⭐⭐ **F-1's floor, measured rather than asserted about a constant.** An
    /// id is 128 bits of randomness, hex, a valid path segment, and **not
    /// derived from the label** — so two folders created with the same label
    /// have different ids, which is the whole reason the segment is not a name.
    #[test]
    fn a_folder_id_is_128_random_bits_and_owes_nothing_to_the_label() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..64 {
            let id = mint_folder_id();
            assert_eq!(id.len(), FOLDER_ID_BYTES * 2, "{id} is not 128 bits of hex");
            assert!(id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{id}");
            assert!(valid_folder_id(&id), "{id} is not a valid path segment");
            assert!(seen.insert(id.clone()), "{id} was minted twice in 64 draws");
        }
        // …and the label contributes nothing: two folders, one label.
        let (a, b) = (mint_folder_id(), mint_folder_id());
        assert_ne!(a, b);
    }

    /// An id that arrives from another of the person's devices keeps its id
    /// (F-1), so the check is **path-segment safety and not our minting shape**.
    #[test]
    fn a_conformant_hosts_id_is_accepted_and_an_unaddressable_one_is_not() {
        for ok in ["0f", "a-folder-id", "01234567890123456789012345678901", "ΠΑΠΑ"] {
            assert!(valid_folder_id(ok), "{ok} should be addressable");
        }
        for bad in ["", ".", "..", FOLDER_RECORD, "a/b", "a b\u{7f}", "with\nnewline"] {
            assert!(!valid_folder_id(bad), "{bad:?} should be refused");
        }
        // ⭐ A space is fine — §1.4 admits it in as many words (*"SPACE is
        // admitted; it is a naming character"*), and a host that refused it
        // would refuse a path the cohort stores.
        assert!(valid_folder_id("my folder"));
        assert!(valid_folder_id(" "), "a lone space is a legal segment, odd as it looks");
    }

    /// ⛔ **F-2: nothing a disk observed, and the name is the path.** The record
    /// has exactly the keys the convention gives it — asserted on the encoded
    /// body, because the failure this guards is a *field* appearing, and a field
    /// nobody reads is invisible to every behavioural test.
    #[test]
    fn a_file_record_carries_its_bytes_and_no_observation_and_no_name() {
        // ⚠ The expected ORDER is canonical ECF's — length, then lexical — not
        // the order this file writes the fields in. `to_ecf` canonicalizes and
        // the encoder gets no say (`tools/ecf-lint.sh`).
        let bare = file_record(b"hello");
        let keys = keys_of(&bare.to_entity().unwrap());
        assert_eq!(keys, ["size", "content"], "a bare file record grew a field: {keys:?}");

        let full = FileRecord {
            media_type: Some("text/markdown".into()),
            modified_at: Some(1_762_300_000_000),
            ..file_record(b"hello")
        };
        let keys = keys_of(&full.to_entity().unwrap());
        assert_eq!(keys, ["size", "content", "media_type", "modified_at"], "{keys:?}");
        for forbidden in ["path", "name", "written", "mode", "permissions"] {
            assert!(!keys.contains(&forbidden.to_string()), "{forbidden} is a disk's observation");
        }
        assert_eq!(FileRecord::from_entity(&full.to_entity().unwrap()).unwrap(), full);
        assert_eq!(FileRecord::from_entity(&bare.to_entity().unwrap()).unwrap(), bare);
    }

    /// Canonical ECF sorts keys (length, then lexical), so this reads the keys
    /// back out of the encoded body rather than trusting the author's order.
    fn keys_of(entity: &Entity) -> Vec<String> {
        let value: Value = ciborium::from_reader(entity.data.as_slice()).unwrap();
        value
            .as_map()
            .unwrap()
            .iter()
            .filter_map(|(k, _)| k.as_text().map(str::to_string))
            .collect()
    }

    /// `FILES-TYPE-CHECK` (§6) — **an entity of another type at a file path is
    /// reported as not a file record, never listed with a size.**
    ///
    /// ⛔ The decode that motivates it is real: a record whose fields happen to
    /// align reads as another one and reports a plausible size. Driven with a
    /// type whose body genuinely would decode — our own offer manifest carries
    /// `size` — so this is the dangerous case and not a shape mismatch.
    #[test]
    fn an_entity_of_another_type_at_a_file_path_is_not_a_file_record() {
        let offer = crate::domain::files::file_offer::FileOffer {
            name: "notes.md".into(),
            size: 5,
            blob: Hash::sha256_over_bytes(b"hello"),
            from: "2KPeerA".into(),
            source: None,
        };
        let foreign = crate::domain::files::file_offer::manifest_entity_as(&offer, crate::domain::files::file_offer::OFFER_TYPE).unwrap();
        let err = read_record(&foreign).expect_err("an offer manifest is not an app/files record");
        assert!(err.contains(crate::domain::files::file_offer::OFFER_TYPE), "{err}");
        assert!(FileRecord::from_entity(&foreign).is_err(), "it decoded as a file record");

        // …and the three tags do not decode as each other.
        let folder = Folder::labelled("Photos").to_entity().unwrap();
        assert!(FileRecord::from_entity(&folder).is_err());
        assert!(Folder::from_entity(&file_record(b"x").to_entity().unwrap()).is_err());
        assert_eq!(read_record(&directory_entity().unwrap()), Ok(Record::Directory));
        // A zero-valued record is not the absence of a record (F-8): an
        // `app/files/file` with no fields is an ERROR, not an empty file.
        let empty = Entity::new(FILE_TYPE, to_ecf(&Value::Map(vec![]))).unwrap();
        assert!(FileRecord::from_entity(&empty).is_err(), "a fieldless file record decoded");
    }

    /// `FILES-ONE-NAME` (§6), the one-host half — **a name written decomposed is
    /// bound composed**, no case folding, and a name that cannot be a segment is
    /// refused rather than repaired.
    #[test]
    fn a_name_is_nfc_and_never_case_folded_and_a_bad_segment_is_refused() {
        // e + combining acute → é. Decomposed in, composed out.
        let decomposed = "cafe\u{301}.txt";
        let composed = "caf\u{e9}.txt";
        assert_ne!(decomposed, composed, "the fixture is not testing anything");
        assert_eq!(normalize_segment(decomposed).unwrap(), composed);
        assert_eq!(normalize_segment(composed).unwrap(), composed, "NFC is idempotent");

        // ⛔ No case folding, anywhere: `Notes` and `notes` are two files.
        assert_eq!(normalize_segment("Notes").unwrap(), "Notes");
        assert_ne!(normalize_segment("Notes").unwrap(), normalize_segment("notes").unwrap());

        for bad in ["", ".", "..", FOLDER_RECORD, "a/b", "tab\there"] {
            assert!(normalize_segment(bad).is_err(), "{bad:?} was accepted as a name");
        }

        // A relative path normalizes every segment, and is refused rather than
        // repaired: an empty, trailing or doubled separator binds a name the
        // caller did not ask for.
        assert_eq!(normalize_relative("notes/cafe\u{301}.txt").unwrap(), format!("notes/{composed}"));
        for bad in ["", "a/", "/a", "a//b", "a/./b", FOLDER_RECORD] {
            assert!(normalize_relative(bad).is_err(), "{bad:?} was accepted as a path");
        }
    }

    /// ⛔⛔ **F-3's falsifier, at the decision.** Re-saving bytes that hash to
    /// what is already bound is **not a write** — without it a replica that
    /// re-reads what it was sent sends it back as a change, and every history
    /// over the folder records a version for a file nobody touched.
    #[test]
    fn unchanged_bytes_are_not_a_write_and_changed_bytes_are() {
        let bound = file_record(b"hello");
        assert!(!needs_rebind(Some(&bound), &bound.content), "an unchanged re-save rebound the path");
        assert!(needs_rebind(Some(&bound), &Hash::sha256_over_bytes(b"hello!")), "a real edit did not");
        assert!(needs_rebind(None, &bound.content), "a first write must bind");
        // ⚠ The comparison is on CONTENT alone. A record whose declared
        // media_type or modified_at differs but whose bytes do not is still not
        // a write — that is the field-level half of the no-bounce rule.
        let redeclared = FileRecord { media_type: Some("text/plain".into()), modified_at: Some(9), ..bound.clone() };
        assert!(!needs_rebind(Some(&redeclared), &bound.content));
    }

    /// `FILES-FOLDER-ID` (§6) — **a relabel changes only `files/{id}`'s record;
    /// every path under the folder is unchanged.** The check is on the paths,
    /// because that is what an attachment binds to (F-7).
    #[tokio::test]
    async fn a_relabel_moves_no_path_and_the_label_travels_inside_the_prefix() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = mint_folder_id();
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder::labelled("Photos").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "a.txt"), file_record(b"a").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "trip/b.txt"), file_record(b"b").to_entity().unwrap());

        let before: Vec<String> =
            peers.tree_listing(&pid, &folder_prefix(&pid, &id)).into_iter().map(|e| e.path).collect();
        assert_eq!(list_folders(&peers, &pid), vec![FolderEntry { id: id.clone(), label: Some("Photos".into()) }]);

        // The relabel, written exactly as `relabel` writes it.
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder::labelled("Holiday").to_entity().unwrap());
        let after: Vec<String> =
            peers.tree_listing(&pid, &folder_prefix(&pid, &id)).into_iter().map(|e| e.path).collect();
        assert_eq!(before, after, "a relabel moved a path");
        assert_eq!(list_folders(&peers, &pid)[0].label.as_deref(), Some("Holiday"));
        // ⭐ The label is INSIDE the prefix, so anything bound to the prefix
        // carries it — that is why `.folder` is not at `files/{id}.folder`.
        assert!(folder_record_path(&pid, &id).starts_with(&folder_prefix(&pid, &id)));
    }

    /// A listing shows every row it can read, reports the one it cannot, and
    /// tells an empty-directory record from a file (F-5, F-8).
    #[tokio::test]
    async fn a_folder_lists_its_files_its_empty_directories_and_what_it_could_not_read() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = mint_folder_id();
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder::labelled("Work").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "notes.md"), file_record(b"n").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "src/main.rs"), file_record(b"fn main(){}").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "empty"), directory_entity().unwrap());
        peers.seed_write(
            &pid,
            file_path(&pid, &id, "mystery"),
            Entity::new("app/something-else", to_ecf(&Value::Map(vec![]))).unwrap(),
        );

        let listing = read_folder(&peers, &pid, &id);
        let names: Vec<&str> = listing.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(names, ["notes.md", "src/main.rs"], "the listing is not the files it holds");
        assert_eq!(listing.empty_directories, ["empty"]);
        assert_eq!(listing.unreadable.len(), 1, "{:?}", listing.unreadable);
        assert_eq!(listing.unreadable[0].0, "mystery");
        // ⛔ The folder's own label record is not one of its files.
        assert!(!names.contains(&FOLDER_RECORD));
        // …and the file record's name is its path, so the nested one keeps it.
        assert_eq!(listing.files[1].record.size, 11);
    }

    /// `FILES-TWO-SAME-LABEL` (§6), the surface half — **two folders with one
    /// label are two folders**, and a list that showed both as *Photos* would
    /// claim they are one thing.
    #[test]
    fn two_folders_with_the_same_label_are_told_apart_without_renaming_either() {
        let a = FolderEntry { id: "aaaaaaaa1111".into(), label: Some("Photos".into()) };
        let b = FolderEntry { id: "bbbbbbbb2222".into(), label: Some("Photos".into()) };
        let c = FolderEntry { id: "cccccccc3333".into(), label: Some("Work".into()) };
        let d = FolderEntry { id: "dddddddd4444".into(), label: None };
        let shown = display_labels(&[a, b, c, d]);
        let labels: Vec<&str> = shown.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(labels, ["Photos (aaaaaa)", "Photos (bbbbbb)", "Work", "dddddddd4444"]);
        // ⛔ Distinct, which is the property a person needs — and the stored
        // label is untouched: disambiguation is presentation (F-10).
        let unique: std::collections::HashSet<&&str> = labels.iter().collect();
        assert_eq!(unique.len(), labels.len());
    }

    /// A folder with a label record and no files is a folder (§4's first
    /// configuration), and an entity bound directly at `files/{x}` is not one.
    #[tokio::test]
    async fn a_folder_with_no_files_is_a_folder_and_a_bare_entity_in_the_domain_is_not() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = mint_folder_id();
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder::labelled("Notes").to_entity().unwrap());
        peers.seed_write(
            &pid,
            format!("{}stray", domain_prefix(&pid)),
            Entity::new("app/something-else", to_ecf(&Value::Map(vec![]))).unwrap(),
        );
        let folders = list_folders(&peers, &pid);
        assert_eq!(folders.len(), 1, "{folders:?}");
        assert_eq!(folders[0].id, id);
        assert!(read_folder(&peers, &pid, &id).files.is_empty());
    }

    /// A folder whose label record does not decode still LISTS, under its id —
    /// the F-8 policy one level up: an unreadable label costs the label, never
    /// the folder.
    #[tokio::test]
    async fn a_folder_whose_label_record_is_broken_still_lists_under_its_id() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let id = mint_folder_id();
        // Right type, no `label` — which is an error, not `""`.
        peers.seed_write(
            &pid,
            folder_record_path(&pid, &id),
            Entity::new(FOLDER_TYPE, to_ecf(&Value::Map(vec![]))).unwrap(),
        );
        let folders = list_folders(&peers, &pid);
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].label, None, "a broken label decoded as a blank one");
        assert_eq!(folders[0].label_or_id(), id, "a folder with no label shows its id (F-1)");
    }

    /// The paths, as one expression — the coordinate every attachment binds to.
    #[test]
    fn the_domain_is_the_persons_and_not_this_apps_namespace() {
        assert_eq!(domain_prefix("2KPeerA"), "/2KPeerA/files/");
        assert_eq!(folder_prefix("2KPeerA", "0f"), "/2KPeerA/files/0f/");
        assert_eq!(folder_record_path("2KPeerA", "0f"), "/2KPeerA/files/0f/.folder");
        assert_eq!(file_path("2KPeerA", "0f", "a/b.txt"), "/2KPeerA/files/0f/a/b.txt");
        assert_eq!(watch_prefixes("2KPeerA"), vec!["/2KPeerA/files/".to_string()]);
        // ⛔ Not under `app/entity-browser/` — that is what `B-106` is about.
        assert!(!domain_prefix("2KPeerA").contains(crate::app_paths::APP_ID));
        // ⚠ And the legacy address is still there, on purpose: step 1 writes
        // beside the old model and moves nothing.
        assert!(crate::app_paths::user_files_prefix(crate::app_paths::APP_ID, "2KPeerA")
            .contains(crate::app_paths::APP_ID));
    }

    /// The three tags are the convention's, distinct, and under one domain —
    /// so a reader keying on a prefix cannot confuse one for another.
    #[test]
    fn the_three_tags_are_the_conventions() {
        assert_eq!(FOLDER_TYPE, "app/files/folder");
        assert_eq!(FILE_TYPE, "app/files/file");
        assert_eq!(DIRECTORY_TYPE, "app/files/directory");
        let tags = [FOLDER_TYPE, FILE_TYPE, DIRECTORY_TYPE];
        for tag in tags {
            assert!(tag.starts_with("app/files/"), "{tag} is not under the domain");
        }
        let mut dedup = tags.to_vec();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(dedup.len(), tags.len());
        // ⛔ And NOT the bridge's `local/files/*`, which the convention retires
        // as a bound record (§5.1) — the bridge becomes the edge, and the
        // vocabulary has a non-bridge home.
        assert_ne!(FILE_TYPE, crate::domain::files::local_files::TYPE_FILE);
    }

    /// The bytes go where the person's bytes already are — which is what makes
    /// the migration a rebind rather than a byte move (`R8`).
    #[test]
    fn the_namespace_is_the_one_the_persons_bytes_are_already_in() {
        assert_eq!(NAMESPACE, crate::domain::files::user_files::NAMESPACE);
        assert_ne!(NAMESPACE, crate::domain::files::file_offer::NAMESPACE, "the person's files are not offers");
    }

    /// ⭐ **`place_bytes` is driven end to end on the Direct arm** — ingest,
    /// bind, read the bytes back, and the second identical save is not a write.
    #[tokio::test]
    async fn placing_a_file_binds_a_record_whose_bytes_read_back_and_a_resave_rebinds_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("the local peer is routed");

        let id = create_folder(&dispatch, "  Holiday  ").await.expect("a folder is created").id;
        assert!(valid_folder_id(&id));
        assert_eq!(
            Folder::from_entity(&peers.get_entity(&pid, &folder_record_path(&pid, &id)).expect("the label record"))
                .unwrap()
                .label,
            "Holiday",
            "the label was not trimmed"
        );

        let record = place_bytes(&dispatch, &id, "trip/notes.md", b"the bytes", None, Some(7), None)
            .await
            .expect("the file is placed");
        assert_eq!(record.size, 9);
        assert_eq!(record.modified_at, Some(7));
        assert_eq!(record.media_type, None, "a guessed media type was written (F-2)");
        assert_eq!(read_bytes(&dispatch, &id, &record).await.unwrap(), b"the bytes");

        let listing = read_folder(&peers, &pid, &id);
        assert_eq!(listing.files.len(), 1);
        assert_eq!(listing.files[0].rel, "trip/notes.md", "the name is the path");
        assert_eq!(listing.files[0].record, record);

        // F-3: the same bytes again bind nothing new.
        let again = place_bytes(&dispatch, &id, "trip/notes.md", b"the bytes", None, Some(99), Some(&record))
            .await
            .expect("a re-save is accepted");
        assert_eq!(again.content, record.content);
        assert_eq!(
            read_folder(&peers, &pid, &id).files[0].record.modified_at,
            Some(7),
            "an unchanged re-save rewrote the bound record"
        );

        // A refusal is a refusal: a bad path and a bad folder id never reach
        // the tree.
        assert!(place_bytes(&dispatch, &id, "a//b", b"x", None, None, None).await.is_err());
        assert!(place_bytes(&dispatch, "a/b", "x", b"x", None, None, None).await.is_err());
        assert!(create_folder(&dispatch, "   ").await.is_err());
    }
}
