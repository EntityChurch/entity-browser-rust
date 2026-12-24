//! **The person's files, at the address the convention gives them** —
//! `APP-CONVENTION-FILES` DRAFT 2 (`B-106` step 1).
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_sdk_files::person_files`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `DispatchHandle`, a
//! window watch, or the app's words.

pub use entity_sdk_files::person_files::*;

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use crate::adapters::entity::dispatch_ext::DispatchExt;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::domain::files::file_offer;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::base::bytes::MAX_OFFER_BYTES;

/// The handler that serves a folder's bytes through the folder (`B-189`).
pub mod handler;

/// `B-373` half 2 on the page, once per peer. Compiled where it runs: the page's boot (wasm) and the tests.
#[cfg(any(test, target_arch = "wasm32"))]
pub use rechunk::*;

#[cfg(any(test, target_arch = "wasm32"))]
mod rechunk {
    use crate::adapters::entity::dispatch_handle::DispatchHandle;
    use crate::adapters::entity::peers::{rewrite_awaited, Rewrite};

    /// The one-shot marker: this peer's own files stored before CONTENT v3.9 were
    /// placed again. Local state, never read by a counterpart.
    pub fn rechunked_path(me: &str) -> String {
        crate::app_paths::settings_path(crate::app_paths::APP_ID, me, "migrations/files-rechunked-v3-9")
    }

    /// What [`rechunk_once`] did.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Rechunk {
        /// It ran before on this peer: nothing read, nothing written.
        Already,
        /// It ran, and the marker is written.
        Done(entity_sdk_files::person_files::Rechunked),
        /// ⛔ A listing or a write did not complete: **no marker**, so the next
        /// start-up runs it again. What was placed so far stays placed.
        NotYet(String),
    }

    /// ⭐⭐ **`B-373` half 2, once per peer: the person's files stored before
    /// CONTENT v3.9 are placed again** (`rechunk_pre_v3_9`, the SDK's; B runs the
    /// same call at every start-up). The operator, 12-13 (c): it ships in the
    /// next release, the reader is held about two releases, then removed.
    ///
    /// The marker is written last, and only after a run that completed: a file
    /// whose bytes are not here is reported in [`Rechunk::Done`] and left to the
    /// reader, never retried, so a missing chunk cannot make every boot walk
    /// every folder.
    pub async fn rechunk_once(writer: DispatchHandle, me: String) -> Rechunk {
        let marker = rechunked_path(&me);
        match writer.load_at(&marker).await {
            Ok(Some(_)) => return Rechunk::Already,
            Ok(None) => {}
            Err(e) => return Rechunk::NotYet(format!("the marker could not be read: {e}")),
        }
        let done = match entity_sdk_files::person_files::rechunk_pre_v3_9(&writer).await {
            Ok(done) => done,
            Err(why) => return Rechunk::NotYet(why),
        };
        let Ok(mark) = entity_entity::Entity::new(
            "app/state/migration",
            entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])),
        ) else {
            return Rechunk::NotYet("the marker would not encode".into());
        };
        match rewrite_awaited(writer, marker, move |now| now.is_none().then(|| mark.clone())).await {
            Rewrite::NotYet | Rewrite::Refused => Rechunk::NotYet("the marker was refused".into()),
            _ => Rechunk::Done(done),
        }
    }

    /// [`rechunk_once`] at boot, logged: `false` when it did not complete (the
    /// next start-up tries again). Nothing waits on it; the reader answers until
    /// it lands.
    pub async fn rechunk_once_logged(writer: DispatchHandle, pid: String) -> bool {
        match rechunk_once(writer, pid.clone()).await {
            Rechunk::Already => true,
            Rechunk::Done(done) => {
                tracing::info!(peer = %pid, placed = done.converted, unreadable = ?done.unreadable, "pre-v3.9 files placed again (B-373)");
                true
            }
            Rechunk::NotYet(why) => {
                tracing::warn!(peer = %pid, why = %why, "pre-v3.9 files not placed again yet; the next start-up tries again (B-373)");
                false
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
        use entity_peer::transport::MemoryTransportRegistry;
        use entity_sdk_files::person_files::Rechunked;

        /// ⭐ Once per peer: the first start-up runs the SDK's pass and writes the
        /// marker; the next reads the marker and nothing else. The pass itself is
        /// the SDK's rows (`a_pre_v3_9_file_is_placed_again`). Falsify: drop the
        /// marker read (red: the second start-up is `Done` again).
        #[tokio::test]
        async fn the_page_places_its_pre_v3_9_files_again_once() {
            let (peers, me, _h) = spawn_peer_on_registry(MemoryTransportRegistry::new());
            tokio::task::yield_now().await;
            let writer = peers.dispatch_handle(&me).expect("a local writer");
            entity_sdk_files::person_files::create_folder(&writer, "Notes").await.expect("a folder");
            assert_eq!(rechunk_once(writer.clone(), me.clone()).await, Rechunk::Done(Rechunked::default()));
            assert_eq!(rechunk_once(writer, me).await, Rechunk::Already, "once per peer");
        }
    }
}

/// F-2's record (the read view of either generation) lives in the files handler's
/// package, which reads it on both arms (`entity_sdk_files_handler`). `FILE_TYPE`
/// arrives with the glob above.
pub use entity_sdk_files_handler::FileRecord;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_sdk_files_handler::{body_of, field};

/// A pre-A14 `app/files/file` record, spelled by hand for the rows that read
/// one: **nothing in this host encodes it since `B-328` step 3**, so a row that
/// needs an old record has to say so.
#[cfg(test)]
pub(crate) fn legacy_record_entity(record: &FileRecord) -> Entity {
    let mut fields = vec![
        (text("content"), entity_ecf::bytes(record.content.to_bytes())),
        (text("size"), entity_ecf::integer(record.size.expect("a legacy record has its size") as i64)),
    ];
    if let Some(mt) = &record.media_type {
        fields.push((text("media_type"), text(mt.clone())));
    }
    if let Some(ms) = record.modified_at {
        fields.push((text("modified_at"), entity_ecf::integer(ms as i64)));
    }
    Entity::new(FILE_TYPE, to_ecf(&Value::Map(fields))).unwrap()
}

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

/// A file's size in bytes. A legacy record carries it; a file-bundle entry does
/// not (FILES A14-1), so it is read from the blob's manifest: one read, no chunk,
/// on either arm. ⛔ **Every size limit asks this, never `record.size`**: a
/// guard that read an unknown size as `0` would let any bundle file past it.
/// `Err` is F-6's (*never arrived in this folder*) or a manifest that would not
/// read.
pub async fn size_of(dispatch: &DispatchHandle, folder_id: &str, record: &FileRecord) -> Result<u64, String> {
    match record.size {
        Some(size) => Ok(size),
        None => read_range(dispatch, folder_id, record, 0, 0).await.map(|(_, size)| size),
    }
}

/// Read one folder's contents. Files sorted by path; unreadable rows reported
/// (F-8).
///
/// **Both generations of a file** (FILES Amendment 14, `B-328` step 1): a legacy
/// `app/files/file` reads as it always has; a file-bundle entry takes its size
/// from its blob where this peer holds it (`None` = not known yet, never `0`)
/// and its writer's time and media type from the lowest declaration beside it
/// (A14-2). ⛔ **Nothing at or below `.folder` is a file** — this scan is
/// recursive, so it collects the declarations there instead of listing them.
pub fn read_folder(peers: &crate::adapters::entity::peers::Peers, peer_id: &str, folder_id: &str) -> FolderListing {
    let prefix = folder_prefix(peer_id, folder_id);
    let mut out = FolderListing::default();
    // `{entry_hex}` → the declaration segments bound under it.
    let mut declared: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    // `(index into out.files, entry_hex)` of each bundle file.
    let mut bundle_keys: Vec<(usize, String)> = Vec::new();
    for entry in peers.tree_listing(peer_id, &prefix) {
        let Some(rel) = entry.path.strip_prefix(&prefix) else { continue };
        if let Some((entry_hex, segment)) =
            rel.strip_prefix(DECLARED_DIR).and_then(|rest| rest.split_once('/'))
        {
            declared.entry(entry_hex.to_string()).or_default().push(segment.to_string());
            continue;
        }
        if rel.is_empty() || is_folder_reserved(rel) {
            continue;
        }
        let Some(entity) = peers.get_entity(peer_id, &entry.path) else { continue };
        match read_record(&entity) {
            Ok(Record::File(mut record)) => {
                if FileRecord::is_bundle_entry(&entity) {
                    record.size = peers
                        .content_by_hash(peer_id, &record.content)
                        .and_then(|blob| crate::adapters::storage::blob::blob_layout(&blob).ok())
                        .map(|(total, _)| total);
                    if let Some(key) = floor_key(&entity) {
                        bundle_keys.push((out.files.len(), key));
                    }
                }
                out.files.push(FolderFile { rel: rel.to_string(), record })
            }
            Ok(Record::Directory) => out.empty_directories.push(rel.to_string()),
            Ok(Record::Link(target)) => out.links.push((rel.to_string(), target)),
            // A folder record below the top of the folder is not this folder's
            // label — a nested folder is not a thing F-1 has, so it is reported
            // rather than read as anything.
            Ok(Record::Folder(_)) => out
                .unreadable
                .push((rel.to_string(), format!("a {FOLDER_TYPE} below the top of a folder"))),
            Err(why) => out.unreadable.push((rel.to_string(), why)),
        }
    }
    // A14-2: the lowest declaration, compared as bytes, is the one every host
    // shows. One that does not decode costs its fields, never the file.
    for (index, key) in bundle_keys {
        let Some(segments) = declared.get(&key) else { continue };
        let Some(lowest) = lowest_declaration(segments.iter().map(String::as_str)) else { continue };
        let path = format!("{}{lowest}", declared_prefix(&prefix, &key));
        if let Some(declaration) = peers
            .get_entity(peer_id, &path)
            .and_then(|e| Declaration::from_entity(&e).ok())
        {
            let file = &mut out.files[index];
            file.record = file.record.clone().declared(&declaration);
        }
    }
    out.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.empty_directories.sort();
    out.links.sort();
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
        let renamed = Folder::labelled(label.clone());
        (Folder::from_entity(now).ok().as_ref() != Some(&renamed)).then(|| renamed.over(now).ok()).flatten()
    };
    written(crate::adapters::entity::peers::rewrite_awaited(crate::adapters::entity::dispatch_handle::DispatchHandle::from_dispatch(dispatch), path, derive).await)
}

/// ⭐ **Set the folder's merge rule — the person's act** (F-13, `B-362` R3): the
/// rule record at [`MERGE_RULE`], under the folder's prefix, so it travels with
/// the next pull. ⚠ **It decides a merge only once a merge BASE holds it**
/// (REVISION DRAFT 2 §4.2): between one person's devices, after the next
/// exchange; with another person, once they have taken this change. A file
/// bound there from before the name was reserved is refused, never overwritten.
pub async fn set_merge_rule(dispatch: &DispatchHandle, folder_id: &str, rule: MergeRule) -> Result<(), String> {
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let me = dispatch.local_peer_id();
    read_own_entity(dispatch, &folder_record_path(&me, folder_id))
        .await?
        .ok_or_else(|| "this folder has no record".to_string())
        .and_then(|e| Folder::from_entity(&e))?;
    let path = merge_rule_path(&me, folder_id);
    let is_rule = |e: &Entity| entity_revision::merge::BaseRule::from_entity(e).is_some();
    if read_own_entity(dispatch, &path).await?.is_some_and(|e| !is_rule(&e)) {
        return Err(format!("{MERGE_RULE} in this folder is a file, not its merge rule"));
    }
    let record = rule.to_record()?;
    let derive = move |now: Option<&Entity>| match now {
        Some(now) if *now == record || !is_rule(now) => None,
        _ => Some(record.clone()),
    };
    written(crate::adapters::entity::peers::rewrite_awaited(crate::adapters::entity::dispatch_handle::DispatchHandle::from_dispatch(dispatch), path, derive).await)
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
/// Test-only since `ad13ec13` (`B-153` P3b-2): the product reads through `Holder::file`; the two-peer
/// `B-187` / `B-189` rows still read bytes with it.
#[cfg(test)]
pub async fn read_peer_file_bytes(
    dispatch: &DispatchHandle,
    peer: &str,
    folder_id: &str,
    rel: &str,
    record: &FileRecord,
) -> Result<Vec<u8>, String> {
    file_offer::pull_file(dispatch, peer, &file_path(peer, folder_id, rel), &record.content).await.map_err(String::from)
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

            let writer = owner.dispatch_handle(pid_owner).expect("a writer");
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
            let record = FileRecord { content: blob.content_hash, size: Some(raw.len() as u64), executable: false, media_type: None, modified_at: None };
            dispatch_a.put(file_path(&pid_owner, &id, rel), legacy_record_entity(&record)).await.expect("record bound");
            placed.push((rel, record, raw));
        }

        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let Some(crate::adapters::entity::dispatch_handle::DispatchHandle::Direct(ctx)) = owner.dispatch_handle(&pid_owner) else {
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


    // ── FILES Amendment 14, the reader's half (`B-328` step 1) ──────────────

    /// Binds one folder holding every shape A14 gives a reader, through the
    /// peer's own dispatch: a legacy record, an executable bundle file whose blob
    /// is here, a bundle file whose blob is not, a link, an empty bundle
    /// directory, two declarations for one entry, and junk under `.folder/`.
    /// Returns `(folder id, run.sh's bytes, the modified_at every reader must show)`.
    async fn bind_a14_folder(dispatch: &DispatchHandle, pid: &str) -> (String, Vec<u8>, u64) {
        let id = create_folder(dispatch, "Mixed").await.expect("a folder").id;
        let old = b"a legacy record";
        let old_blob = file_offer::ingest_into(dispatch, NAMESPACE, old).await.expect("ingest");
        mark_delivered(dispatch, &id, &old_blob.content_hash).await.expect("delivered");
        let old = FileRecord { content: old_blob.content_hash, size: Some(old.len() as u64), executable: false, media_type: None, modified_at: None };
        dispatch.put(file_path(pid, &id, "old.txt"), legacy_record_entity(&old)).await.expect("legacy");
        let run = b"#!/bin/sh\necho hi\n".to_vec();
        let blob = file_offer::ingest_into(dispatch, NAMESPACE, &run).await.expect("ingest");
        mark_delivered(dispatch, &id, &blob.content_hash).await.expect("delivered");
        let entry = BundleEntry::File { content: blob.content_hash, executable: true }.to_entity().unwrap();
        let elsewhere = Hash::sha256_over_bytes(b"a blob this peer never held");
        let far = BundleEntry::File { content: elsewhere, executable: false }.to_entity().unwrap();
        let link = Entity::new(
            BUNDLE_LINK_TYPE,
            to_ecf(&Value::Map(vec![(text("target"), entity_ecf::bytes(b"run.sh\xff".to_vec()))])),
        )
        .unwrap();
        let dir = Entity::new(BUNDLE_DIRECTORY_TYPE, to_ecf(&Value::Map(vec![]))).unwrap();
        let prefix = folder_prefix(pid, &id);
        let key = floor_key(&entry).expect("a floor entry has a key");
        let one = Declaration { media_type: Some("text/x-sh".into()), modified_at: Some(1_000) }.to_entity().unwrap();
        let two = Declaration { media_type: None, modified_at: Some(2_000) }.to_entity().unwrap();
        let shown = if one.content_hash.to_bytes() < two.content_hash.to_bytes() { 1_000 } else { 2_000 };
        for (path, entity) in [
            (file_path(pid, &id, "run.sh"), entry.clone()),
            (file_path(pid, &id, "far.bin"), far),
            (file_path(pid, &id, "latest"), link),
            (file_path(pid, &id, "empty"), dir),
            (format!("{}{}", declared_prefix(&prefix, &key), two.content_hash.to_hex()), two.clone()),
            (format!("{}{}", declared_prefix(&prefix, &key), one.content_hash.to_hex()), one.clone()),
            // ⛔ Nothing at or below `.folder` is a file, a declaration or not.
            (format!("{prefix}.folder/declared/junk/x"), Entity::new("app/something-else", to_ecf(&Value::Map(vec![]))).unwrap()),
            (format!("{prefix}.folder/other"), one),
        ] {
            dispatch.put(path, entity).await.expect("bound");
        }
        (id, run, shown)
    }

    /// ⭐ **Every reader takes both generations, and nothing under the folder
    /// record is a file** (A14-1, A14-2, `DESIGN-2026-12-10-h` rows 1, 3, 4, 6).
    /// The sync listing (the Files window), the async walk (a folder read
    /// through a dispatch) and the app's snapshot (`x-fs`) read one folder.
    ///
    /// **Falsify:** skip only `rel == ".folder"` in `read_folder` (the
    /// pre-A14 test) and the unreadable rows fill with the declarations; pick
    /// the highest declaration and the time is the other one; drop the blob read
    /// and run.sh's size is `None`.
    #[tokio::test]
    async fn every_reader_takes_both_generations_and_nothing_under_the_folder_record_is_a_file() {
        let registry = MemoryTransportRegistry::new();
        let (peers, pid, h) = spawn_peer_on_registry(registry);
        tokio::task::yield_now().await;
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let (id, run, shown) = bind_a14_folder(&dispatch, &pid).await;

        // 1. The sync listing.
        let listing = read_folder(&peers, &pid, &id);
        let names: Vec<&str> = listing.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(names, ["far.bin", "old.txt", "run.sh"], "{listing:?}");
        assert!(listing.unreadable.is_empty(), "something under .folder was read as a row: {:?}", listing.unreadable);
        assert_eq!(listing.empty_directories, ["empty"]);
        assert_eq!(listing.links, [("latest".to_string(), b"run.sh\xff".to_vec())], "a link is listed with its target, as bytes");
        let file = |l: &[FolderFile], rel: &str| l.iter().find(|f| f.rel == rel).unwrap().record.clone();
        let sh = file(&listing.files, "run.sh");
        assert!(sh.executable);
        assert_eq!(sh.size, Some(run.len() as u64), "a held blob gives a bundle file its size");
        assert_eq!(sh.modified_at, Some(shown), "the lowest declaration is the one shown");
        assert_eq!(file(&listing.files, "far.bin").size, None, "a blob not here: not known yet, never 0");
        let old = file(&listing.files, "old.txt");
        assert_eq!((old.size, old.executable), (Some(15), false), "a legacy record reads as it always has");

        // 2. The async walk.
        let walked = read_own_folder(&dispatch, &id).await.expect("the walk");
        let walked_names: Vec<&str> = walked.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(walked_names, names);
        assert!(walked.unreadable.is_empty(), "{:?}", walked.unreadable);
        assert_eq!(walked.links, listing.links);
        let sh_walked = file(&walked.files, "run.sh");
        assert_eq!((sh_walked.executable, sh_walked.modified_at), (true, Some(shown)));

        // 3. The app's snapshot.
        let snap = crate::domain::apps::app_fs::folder_snapshot(&dispatch, &pid, &id).expect("a snapshot");
        assert!(snap.keys().all(|k| !k.starts_with(".folder")), "{:?}", snap.keys().collect::<Vec<_>>());
        assert_eq!(snap["run.sh"].size, run.len() as u64);
        assert_eq!(snap["run.sh"].mtime, shown);
        h.abort();
    }

    /// ⭐ **A bundle file opens through its folder for the peer it is shared
    /// with** (`DESIGN-2026-12-10-h` row 7, D7): the handler's `get-request` and
    /// the ledger's first admission read a file of either generation. Without
    /// this, every file of a desktop-mounted folder is `404` to its members once
    /// the bridge writes bundle entries.
    ///
    /// **Falsify:** make `FileRecord::from_entity` legacy-only and the read is
    /// refused.
    #[tokio::test]
    async fn a_bundle_file_opens_through_its_folder_for_the_peer_it_is_shared_with() {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let dispatch_a = owner.dispatch_handle(&pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch_a, "Bundle").await.expect("a folder").id;
        let raw = b"bytes a bridge bound as a file-bundle entry".to_vec();
        let blob = file_offer::ingest_into(&dispatch_a, NAMESPACE, &raw).await.expect("ingest");
        let entry = BundleEntry::File { content: blob.content_hash, executable: true }.to_entity().unwrap();
        dispatch_a.put(file_path(&pid_owner, &id, "tool"), entry.clone()).await.expect("entry bound");

        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
        let share = crate::domain::share::Share::folder(
            &pid_owner,
            &id,
            "Bundle",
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
        // The ledger's first admission takes a bundle file as it takes a record.
        let Some(crate::adapters::entity::dispatch_handle::DispatchHandle::Direct(ctx)) = owner.dispatch_handle(&pid_owner) else {
            panic!("a Direct owner")
        };
        dispatch_a.remove(entity_sdk_files_handler::ledger_begun_path(&pid_owner)).await.expect("the ledger un-begun");
        assert_eq!(entity_sdk_files_handler::admit_what_is_bound(&ctx, &pid_owner).await.expect("admitted"), 1);

        reader.connect_peer(&pid_reader, format!("memory://{pid_owner}")).await.expect("connect");
        let dispatch_b = reader.dispatch_handle(&pid_reader).expect("the reader is routed");
        let theirs = read_peer_folder(&dispatch_b, &pid_owner, &id).await.expect("the reader lists it");
        let tool = &theirs.files.iter().find(|f| f.rel == "tool").expect("listed").record;
        assert!(tool.executable && tool.size.is_none(), "{tool:?}");
        let got = read_peer_file_bytes(&dispatch_b, &pid_owner, &id, "tool", tool).await;
        assert_eq!(got.as_deref(), Ok(raw.as_slice()), "a bundle file did not open through its folder");

        // ── `B-328` step 3, A14-6: *Save a copy* carries the flag, the link and
        // the writer's time (falsify: copy with `executable: false`, or skip
        // the links, and the copy reads otherwise).
        let declared = Declaration { media_type: None, modified_at: Some(4_242) }.to_entity().unwrap();
        let key = floor_key(&entry).expect("a floor key");
        let at = format!("{}{}", declared_prefix(&folder_prefix(&pid_owner, &id), &key), floor_key(&declared).unwrap());
        dispatch_a.put(at, declared).await.expect("declared");
        let link = BundleEntry::Link { target: b"tool".to_vec() }.to_entity().unwrap();
        dispatch_a.put(file_path(&pid_owner, &id, "latest"), link).await.expect("a link");
        let copy = copy_peer_folder(&dispatch_b, &pid_owner, &id, "Mine").await.expect("a copy");
        assert!(copy.failed.is_empty(), "{:?}", copy.failed);
        let mine = read_own_folder(&dispatch_b, &copy.folder_id).await.expect("the copy lists");
        let tool = &mine.files.iter().find(|f| f.rel == "tool").expect("copied").record;
        assert!(tool.executable, "the copy dropped the flag: {tool:?}");
        assert_eq!(tool.modified_at, Some(4_242), "the copy dropped the writer's time");
        assert_eq!(mine.links, [("latest".to_string(), b"tool".to_vec())], "the copy dropped the link");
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        // A file-bundle entry carries no size (A14-1): a whole-folder walk says
        // *not known yet* until the blob is here. The window's paged reader
        // asks the blob (`read_peer_level`, below).
        assert_eq!(files[0].record, FileRecord { size: None, ..one.clone() });
        assert_eq!(files[1].record, FileRecord { size: None, ..two.clone() });
        let level = read_peer_level(&dispatch_b, &pid_owner, &id, "", 0).await.expect("the top level");
        assert_eq!(level.files[0].record, one, "the window's reader did not size the file from its blob");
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
        assert!(matches!(&leaked, Err(e) if e.is_refused()), "the unshared folder's path: {leaked:?}");
        // (c) Through a path B holds, naming the other folder's blob: the record
        // there names other bytes, so the handler answers it `missing`, exactly
        // as a blob it does not hold (`A-23b-1`).
        let mine_path = file_path(&pid_owner, &id, "notes.md");
        let leaked = file_offer::pull_file(&dispatch_b, &pid_owner, &mine_path, &secret.content).await;
        assert!(
            matches!(&leaked, Err(file_offer::HoldError::Missing { .. })),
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        assert_eq!(deep.files[0].record.size, Some(4), "a file row carries its record");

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

        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let shares = entity_sdk_convention::app_paths::shares_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, &pid_owner);
        let stale = crate::adapters::entity::peers::memory_transport_tests::refused_on_the_held_grant(&reader, &pid_reader, &pid_owner, &shares);
        assert!(stale.await, "B's handshake grant already covers the shares prefix: this no longer measures B-104");
        // ⭐ `B-421`: the plain listing renews on that refusal itself.
        let plain = folders_shared_with(&dispatch_b, &pid_owner, &pid_reader).await.expect("the plain listing renews and reads");
        assert_eq!(plain.iter().map(|f| f.folder_id.as_str()).collect::<Vec<_>>(), [id.as_str()]);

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
    /// 3. **The app tier's own `fetch` runs first** — so a failed pull is
    ///    attributed to the grant or to the pull itself before its codes are
    ///    read (H-14: `remote_refused` carries the remote's own status).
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
        let writer = owner.dispatch_handle(&pid_owner).expect("a writer");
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
        let outcome = pull_folder(&dispatch_b, &pid_owner, &made.id, &made.id).await;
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
                 remote_refused … status=403 capability_denied` is `K-27` REGRESSED — \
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
        let legacy = Value::Map(vec![(text("strategy"), text("three-way"))]);
        let newer = Entity::new(
            FOLDER_TYPE,
            to_ecf(&Value::Map(vec![(text("label"), text("Photos")), (text("x-colour"), text("teal")), (text("merge"), legacy)])),
        )
        .unwrap();
        dispatch.put(path.clone(), newer).await.expect("a newer device's record");
        relabel(&dispatch, &made.id, "Holiday").await.expect("renamed");
        set_merge_rule(&dispatch, &made.id, MergeRule::choose()).await.expect("rule set");
        let now = read_own_entity(&dispatch, &path).await.unwrap().expect("the record");
        let body = body_of(&now, FOLDER_TYPE).unwrap();
        assert_eq!(field(&body, "x-colour").and_then(|v| v.as_text()), Some("teal"), "a field this host does not know was dropped");
        // R3: the retired `merge` is a field this host no longer writes, so it is kept too.
        assert_eq!(legacy_merge(&now), Some(MergeRule::choose()), "the retired rule field was dropped");
        assert_eq!(Folder::from_entity(&now).unwrap().label, "Holiday");
        let rule = read_own_entity(&dispatch, &merge_rule_path(&pid, &made.id)).await.unwrap();
        assert_eq!(rule, Some(MergeRule::choose().to_record().unwrap()), "the rule is the rule record's, not the folder record's");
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
        //    The folder's own records (`.folder`, and since `B-362` R3 the rule
        //    record a made folder carries) are not the person's paths.
        for (label, folder) in [("versioning on", &versioned.id), ("control", &plain_id)] {
            let prefix = folder_prefix(&pid, folder);
            let paths: Vec<String> = peers
                .tree_listing(&pid, &prefix)
                .into_iter()
                .filter_map(|e| e.path.strip_prefix(&prefix).map(str::to_string))
                .filter(|rel| !is_folder_reserved(rel))
                .collect();
            assert_eq!(
                paths,
                ["notes.md"],
                "{label}: the folder holds {} path(s) of the person's after {EDITS} edits of ONE \
                 file, not `notes.md`: {paths:?}. A version is not a new path in the person's \
                 folder — if it has become one, the engine is writing versions INTO the tracked \
                 prefix and a listing will show the person their own versions as files",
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

    /// ⭐ `B-362` R3: **the rule record is read by the engine's own reader**, and
    /// says what each rule means for a file, at any depth, and for the folder's
    /// own records. Two writes of one rule are one entity.
    #[test]
    fn the_rule_record_says_to_the_engine_what_the_person_chose() {
        use entity_revision::merge::{BaseRule, DeletionResolution, MergeStrategy};
        let read = |r: &MergeRule| BaseRule::from_entity(&r.to_record().unwrap()).expect("a rule record");
        let (kb, choose) = (read(&MergeRule::keep_both()), read(&MergeRule::choose()));
        for path in ["notes.md", "trip/2024/a.jpg"] {
            assert_eq!(kb.strategy_for(path), MergeStrategy::KeepBoth, "{path}");
            assert_eq!(choose.strategy_for(path), MergeStrategy::ThreeWay, "{path}");
            assert_eq!(kb.deletion_resolution_for(path), DeletionResolution::PreserveOnConflict);
        }
        for own in [FOLDER_RECORD, MERGE_RULE] {
            assert_eq!(choose.strategy_for(own), MergeStrategy::KeepBoth, "{own} would be a conflict no surface offers");
        }
        let deletes = MergeRule { strategy: "three-way".into(), deletion_resolution: Some("deletion-wins".into()) };
        assert_eq!(read(&deletes).deletion_resolution_for("a"), DeletionResolution::DeletionWins);
        assert_eq!(MergeRule::keep_both().to_record().unwrap(), MergeRule::keep_both().to_record().unwrap());
        assert_ne!(MergeRule::keep_both().to_record().unwrap(), MergeRule::choose().to_record().unwrap());
    }

    /// What the toggle shows: the rule record when there is one, read as a merge
    /// reads it; before R3's record, the folder record's rule, else the default.
    #[test]
    fn the_toggle_reads_the_rule_record_and_before_it_the_folder_record() {
        let record = |r: MergeRule| r.to_record().unwrap();
        let legacy = |merge: Option<&str>| {
            let mut fields = vec![(text("label"), text("N"))];
            if let Some(m) = merge {
                fields.push((text("merge"), Value::Map(vec![(text("strategy"), text(m))])));
            }
            Entity::new(FOLDER_TYPE, to_ecf(&Value::Map(fields))).unwrap()
        };
        assert!(rule_keeps_both(Some(&record(MergeRule::keep_both())), Some(&legacy(Some("three-way")))));
        assert!(!rule_keeps_both(Some(&record(MergeRule::choose())), None));
        let a_file = Entity::new(BUNDLE_FILE_TYPE, to_ecf(&Value::Map(vec![(text("content"), entity_ecf::bytes(vec![0; 32]))]))).unwrap();
        assert!(!rule_keeps_both(Some(&a_file), None), "a file at .merge-rule is no rule, and nothing keeps both");
        assert!(rule_keeps_both(None, None));
        assert!(rule_keeps_both(None, Some(&legacy(None))));
        assert!(!rule_keeps_both(None, Some(&legacy(Some("three-way")))));
        assert_eq!(legacy_merge(&legacy(Some("manual"))).map(|r| r.strategy), Some("manual".into()));
        assert_eq!(legacy_merge(&legacy(None)), None);
    }

    /// `.merge-rule` is the folder's at its top, and an ordinary name below it.
    #[test]
    fn the_rule_record_name_is_reserved_at_the_top_of_a_folder_only() {
        assert!(normalize_relative(MERGE_RULE).is_err());
        assert!(normalize_relative(&format!("{MERGE_RULE}/x")).is_err());
        assert_eq!(normalize_relative(&format!("notes/{MERGE_RULE}")).unwrap(), format!("notes/{MERGE_RULE}"));
        assert!(is_folder_reserved(MERGE_RULE));
        assert!(!is_folder_reserved(&format!("notes/{MERGE_RULE}")));
        assert!(!is_folder_reserved(".merge-rules"));
    }

    #[test]
    fn a_keep_both_copy_names_its_original() {
        assert_eq!(keep_both_original("notes.keep-both-0a1b2c3d.md").as_deref(), Some("notes.md"));
        assert_eq!(keep_both_original("notes.md.keep-both-0a1b2c3d").as_deref(), Some("notes.md"), "a copy made before H-8 item 4");
        assert_eq!(keep_both_original("trip/a.keep-both-ABCDEF01").as_deref(), Some("trip/a"));
        assert_eq!(keep_both_original(".folder.keep-both-00000000").as_deref(), Some(".folder"));
        assert_eq!(keep_both_original(".merge-rule.keep-both-00000000").as_deref(), Some(".merge-rule"));
        for not in ["notes.md", "x.keep-both-123", "x.keep-both-0a1b2c3g", ".keep-both-0a1b2c3d"] {
            assert_eq!(keep_both_original(not), None, "{not}");
        }
    }
    use super::*;
    use crate::adapters::entity::peers::Peers;

    fn file_record(bytes: &[u8]) -> FileRecord {
        FileRecord {
            content: Hash::sha256_over_bytes(bytes),
            size: Some(bytes.len() as u64),
            executable: false,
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
        // `B-328` step 3: what a writer binds is A14-1's entry — its bytes and
        // whether it runs. The size is the blob's; the writer's media type and
        // time go beside it as a declaration (A14-2).
        let bare = file_record(b"hello");
        let full = FileRecord {
            media_type: Some("text/markdown".into()),
            modified_at: Some(1_762_300_000_000),
            ..file_record(b"hello")
        };
        let entry = full.entry().to_entity().unwrap();
        assert_eq!(entry.entity_type, BUNDLE_FILE_TYPE);
        let keys = keys_of(&entry);
        assert_eq!(keys, ["content"], "a file entry grew a field: {keys:?}");
        assert_eq!(entry, bare.entry().to_entity().unwrap(), "what was declared reached the entry");
        let runs = FileRecord { executable: true, ..bare.clone() };
        assert_eq!(keys_of(&runs.entry().to_entity().unwrap()), ["content", "executable"]);
        let declared = full.declaration().expect("a declaration").to_entity().unwrap();
        assert_eq!(keys_of(&declared), ["media_type", "modified_at"]);
        assert_eq!(bare.declaration(), None, "nothing declared, nothing written");
        for forbidden in ["path", "name", "written", "mode", "permissions", "size"] {
            assert!(!keys.contains(&forbidden.to_string()), "{forbidden} is not the file's");
        }
        // A legacy record still reads as it always has.
        assert_eq!(FileRecord::from_entity(&legacy_record_entity(&full)).unwrap(), full);
        assert_eq!(FileRecord::from_entity(&legacy_record_entity(&bare)).unwrap(), bare);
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
        assert!(Folder::from_entity(&file_record(b"x").entry().to_entity().unwrap()).is_err());
        assert!(Folder::from_entity(&legacy_record_entity(&file_record(b"x"))).is_err());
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
        // A14-3: F-3 compares the whole ENTRY. A change to the flag alone is a
        // write; a declaration is not part of the entry.
        assert!(!entry_changed(Some(&bound), &redeclared), "a re-declaration rebound the path");
        let runs = FileRecord { executable: true, ..bound.clone() };
        assert!(entry_changed(Some(&bound), &runs), "a flag-only change was not a write");
        assert!(entry_changed(None, &bound), "a first write must bind");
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
        peers.seed_write(&pid, file_path(&pid, &id, "a.txt"), file_record(b"a").entry().to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "trip/b.txt"), file_record(b"b").entry().to_entity().unwrap());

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
        peers.seed_write(&pid, merge_rule_path(&pid, &id), MergeRule::keep_both().to_record().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "notes.md"), file_record(b"n").entry().to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "src/main.rs"), file_record(b"fn main(){}").entry().to_entity().unwrap());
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
        // ⛔ The folder's own label record and rule record are not its files,
        // nor unreadable ones (`B-362` R3).
        assert!(!names.contains(&FOLDER_RECORD) && !names.contains(&MERGE_RULE));
        // …and the file record's name is its path, so the nested one keeps it.
        assert_eq!(listing.files[1].record.content, Hash::sha256_over_bytes(b"fn main(){}"));
        assert_eq!(listing.files[1].record.size, None, "a blob not here: not known yet, never 0");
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
        assert_eq!(record.size, Some(9));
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

    /// Every entity bound under the person's `files/` domain, by type.
    fn types_under_files(peers: &Peers, pid: &str) -> Vec<(String, String)> {
        peers
            .tree_listing(pid, &domain_prefix(pid))
            .into_iter()
            .filter_map(|e| peers.get_entity(pid, &e.path).map(|x| (e.path, x.entity_type)))
            .collect()
    }

    fn declarations_in(peers: &Peers, pid: &str, id: &str) -> Vec<String> {
        let at = format!("{}{DECLARED_DIR}", folder_prefix(pid, id));
        peers.tree_listing(pid, &at).into_iter().map(|e| e.path).collect()
    }

    /// ⛔⛔ **`B-328` step 3's gate: no `app/files/file` is written anywhere.**
    /// Every writer this host has — a placed file, an edit, a second name for the
    /// same bytes, an app's output, an empty directory — binds A14-1's entry,
    /// and what the writer declares goes beside it, **once per entry** (A14-3).
    ///
    /// The compiler holds most of it: there is no encoder for the retired types.
    /// This row holds the rest. **Falsify:** write the declaration on every save
    /// (drop `declare`'s *has one already* check) and the count reds; bind the
    /// entry without its declaration and the times read `None`.
    #[tokio::test]
    async fn every_writer_binds_a_bundle_entry_and_declares_once_and_no_retired_type_is_written() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let id = create_folder(&dispatch, "Work").await.expect("a folder").id;

        let first = place_bytes(&dispatch, &id, "a.txt", b"one", Some("text/plain".into()), Some(5), None).await.expect("placed");
        let edited = place_bytes(&dispatch, &id, "a.txt", b"two", None, Some(6), Some(&first)).await.expect("edited");
        place_bytes(&dispatch, &id, "plain.txt", b"undeclared", None, None, None).await.expect("placed");
        dispatch.put(file_path(&pid, &id, "empty"), directory_entity().unwrap()).await.expect("a directory");
        let output = crate::domain::files::app_output::place(&dispatch, "My files", "App output", "Test app", "out.txt", b"from an app", Some("text/plain".into()), 7)
            .await
            .expect("an app's output");
        assert_eq!(declarations_in(&peers, &pid, &id).len(), 2, "one per declared entry: a.txt's two versions");

        // F-3: the same bytes again, declared otherwise, write neither an entry nor a declaration.
        let again = place_bytes(&dispatch, &id, "a.txt", b"two", None, Some(99), Some(&edited)).await.expect("a re-save");
        assert_eq!(again.content, edited.content);
        // FILES-RECORD-PORTABLE: the same bytes at a second name are the same entry,
        // and it is declared already, so the second writer adds nothing.
        place_bytes(&dispatch, &id, "copy.txt", b"two", None, Some(100), None).await.expect("a second name");
        assert_eq!(declarations_in(&peers, &pid, &id).len(), 2, "a writer added a declaration to an entry that had one");
        assert_eq!(
            peers.get_entity(&pid, &file_path(&pid, &id, "copy.txt")).map(|e| e.content_hash),
            peers.get_entity(&pid, &file_path(&pid, &id, "a.txt")).map(|e| e.content_hash),
            "two writers of the same bytes bound two entities"
        );

        let listing = read_folder(&peers, &pid, &id);
        let file = |rel: &str| listing.files.iter().find(|f| f.rel == rel).unwrap_or_else(|| panic!("{rel}: {listing:?}")).record.clone();
        assert_eq!((file("a.txt").modified_at, file("copy.txt").modified_at), (Some(6), Some(6)), "the time is the entry's, wherever it is bound");
        assert_eq!(file("plain.txt").modified_at, None);
        assert_eq!(listing.empty_directories, ["empty"]);

        let all = types_under_files(&peers, &pid);
        for (path, ty) in &all {
            assert!(ty != FILE_TYPE && ty != DIRECTORY_TYPE, "{path} was written as {ty}, a retired type");
        }
        for rel in ["a.txt", "plain.txt", "copy.txt"] {
            let at = file_path(&pid, &id, rel);
            assert!(all.iter().any(|(p, t)| *p == at && t == BUNDLE_FILE_TYPE), "{rel} is not a bundle entry: {all:?}");
        }
        let out = file_path(&pid, &output.folder, &output.rel);
        assert!(all.iter().any(|(p, t)| *p == out && t == BUNDLE_FILE_TYPE), "the app's output is not a bundle entry: {all:?}");
        assert_eq!(declarations_in(&peers, &pid, &output.folder).len(), 1, "the app's output declared its type and time");
    }

    /// A14-6: **an edit keeps the flag.** A file a disk bound as executable and a
    /// person then edited in this host's UI still runs — the mixed window
    /// between core-rust's L1 and this step, closed. **Falsify:** bind
    /// `executable: false` on every place and this reds.
    #[tokio::test]
    async fn an_edit_keeps_the_flag_and_a_flag_only_change_is_a_write() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let id = create_folder(&dispatch, "Tools").await.expect("a folder").id;
        let raw = b"#!/bin/sh\necho one\n";
        let blob = file_offer::ingest_into(&dispatch, NAMESPACE, raw).await.expect("ingest");
        mark_delivered(&dispatch, &id, &blob.content_hash).await.expect("delivered");
        let runs = BundleEntry::File { content: blob.content_hash, executable: true }.to_entity().unwrap();
        dispatch.put(file_path(&pid, &id, "run.sh"), runs).await.expect("a disk's entry");

        let bound = read_folder(&peers, &pid, &id).files.into_iter().find(|f| f.rel == "run.sh").expect("listed").record;
        assert!(bound.executable, "fixture");
        let edited = place_bytes(&dispatch, &id, "run.sh", b"#!/bin/sh\necho two\n", None, Some(9), Some(&bound)).await.expect("edited");
        assert!(edited.executable, "the edit dropped the flag");
        let now = peers.get_entity(&pid, &file_path(&pid, &id, "run.sh")).expect("bound");
        assert_eq!(now.entity_type, BUNDLE_FILE_TYPE);
        assert!(FileRecord::from_entity(&now).unwrap().executable, "the bound entry lost the flag");
        assert!(entry_changed(Some(&bound), &FileRecord { executable: false, ..bound.clone() }), "a flag-only change is a write");
    }
}
