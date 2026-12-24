//! Save-state management — back it up, restore it, hand it to another peer.
//!
//! An entity app persists opaque save state through the host loop
//! (`dom::games` → [`crate::app_paths::app_save_path`]). That was the whole
//! story: one live save per app, overwritten in place, reachable only by
//! running the app. This module is the other half — the save as something a
//! person **owns**: they can snapshot it before a risky move, roll back to a
//! snapshot, and carry it to another install.
//!
//! Three rules the shapes here exist to enforce:
//!
//! **A save outlives its catalog.** [`list_saves`] enumerates the *save*
//! prefix, not the catalog — so a save for an app that is no longer published
//! still lists, still backs up, and can still be sent somewhere it does run.
//! Joining against the catalog first would make an origin going away look like
//! the user's data going away.
//!
//! **A backup is a distinct entity, never a second live save.** It lives under
//! `…/backups/{id}/{stamp}` and nothing reads it but this module; the app only
//! ever sees `…/state/{id}`. Restore *copies* backwards. That keeps "which save
//! is the app playing" a question with one answer.
//!
//! **A save crossing to another peer carries what it is.** [`SaveBundle`] wraps
//! the opaque state with the R12 key it belongs to, so the receiving side
//! files it against the right app instead of trusting a filename. The bytes
//! ride the ordinary file-offer path ([`crate::domain::files::file_offer`]) — pull, never
//! push: a stranger does not write into your tree.

use entity_entity::Entity;
use entity_hash::Hash;

use super::format::{AppSave, APP_SAVE_TYPE};
use crate::app_paths::{self, APP_ID};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::writer_handle::WriterExt;

/// Entity type for a save packaged for another peer. Distinct from
/// [`APP_SAVE_TYPE`] on purpose: a bundle is a *transfer* envelope, and a
/// consumer that confuses the two would write the envelope where the app
/// expects bare state.
pub const SAVE_BUNDLE_TYPE: &str = "app/app-save-bundle";

/// The file-name suffix a bundle is offered under. Cosmetic — the receiver
/// identifies a bundle by decoding it, never by its name — but it is what the
/// File Transfer window shows, so it should say what the thing is.
pub const BUNDLE_SUFFIX: &str = ".entitysave";

/// One app's live save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRow {
    /// R12's `{id}-{h}` (`S-1`) — what the save is keyed by, and what every
    /// operation on it takes. Carry THIS, never the id: two publishers' `calc`
    /// share an id.
    pub key: String,
    /// Size of the opaque state, in bytes of its serialized form.
    pub bytes: usize,
    /// Content hash of the save entity — the identity a backup dedups against.
    pub hash: Hash,
}

/// One snapshot of an app's save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRow {
    /// Epoch milliseconds, decoded from the path segment.
    pub stamp_ms: u64,
    pub bytes: usize,
    pub hash: Hash,
}

impl SaveRow {
    /// The app id the key was derived from — display only.
    pub fn id(&self) -> &str {
        super::identity::id_of_state_key(&self.key).unwrap_or(&self.key)
    }
}

/// Every live save, in key order.
///
/// Reads the save prefix directly — see the module note on why this is not
/// joined against the catalog. A row whose entity is missing or is not a save
/// is skipped rather than surfaced as an empty save. ⚠ Saves written before
/// `S-1` (keyed `apps/{set}/state/{id}`) are not listed: kept, not read.
pub fn list_all_saves(peers: &Peers, peer_id: &str) -> Vec<SaveRow> {
    let prefix = app_paths::app_saves_prefix(APP_ID, peer_id);
    let mut out = Vec::new();
    for entry in peers.tree_listing(peer_id, &prefix) {
        let Some(key) = entry.path.strip_prefix(&prefix) else {
            continue;
        };
        // The prefix is one level deep; anything below it is not a save.
        if key.is_empty() || key.contains('/') {
            continue;
        }
        let Some((bytes, hash)) = save_size(peers, peer_id, &entry.path) else {
            continue;
        };
        out.push(SaveRow { key: key.to_string(), bytes, hash });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// One app's backups, **newest first**.
///
/// A path segment that is not a number is skipped: the stamp is the ordering
/// key, and a row that cannot be placed in time is worse than absent — it would
/// sort somewhere arbitrary and read as a backup from 1970.
pub fn list_backups(peers: &Peers, peer_id: &str, key: &str) -> Vec<BackupRow> {
    let prefix = app_paths::app_backups_for(APP_ID, peer_id, key);
    let mut out = Vec::new();
    for entry in peers.tree_listing(peer_id, &prefix) {
        let Some(stamp) = entry.path.strip_prefix(&prefix) else {
            continue;
        };
        let Ok(stamp_ms) = stamp.parse::<u64>() else {
            continue;
        };
        let Some((bytes, hash)) = save_size(peers, peer_id, &entry.path) else {
            continue;
        };
        out.push(BackupRow { stamp_ms, bytes, hash });
    }
    out.sort_by(|a, b| b.stamp_ms.cmp(&a.stamp_ms));
    out
}

/// Whether this app's live save is already byte-identical to its newest backup.
///
/// Backing up an unchanged save twice would bind a second presence entity for
/// content the store already holds, and give the user two rows that differ only
/// by a timestamp. Content addressing makes the *blob* free; the binding is
/// not, and nothing in the app reclaims one (buildout item 21).
pub fn already_backed_up(peers: &Peers, peer_id: &str, key: &str) -> bool {
    let Some(live) = peers.entity_hash(peer_id, &app_paths::app_save_path(APP_ID, peer_id, key)) else {
        return false;
    };
    list_backups(peers, peer_id, key)
        .first()
        .map(|b| b.hash == live)
        .unwrap_or(false)
}

/// A save's listed size and hash, type-checked. ⛔ Never a synchronous read of a
/// LARGE save: it is on disk, and reading it to list it dropped it from the list
/// (`B-153`). A small one is in memory on both arms, so it is measured exactly —
/// its state's length, which is the size of the file the person downloads
/// (AP83). A large one is its stored size, a few bytes of framing over the state.
fn save_size(peers: &Peers, peer_id: &str, path: &str) -> Option<(usize, entity_hash::Hash)> {
    let header = peers.entity_header(peer_id, path)?;
    if header.entity_type != APP_SAVE_TYPE {
        return None;
    }
    let hash = peers.entity_hash(peer_id, path)?;
    // B-161: exact when the body is here; its stored size while it is read or
    // when it cannot be — never dropped from the list (`B-153`).
    match peers.entity_read(peer_id, path) {
        entity_sdk::body_copy::HeldRead::Ready(e) => Some((AppSave::from_entity(&e).state.len(), hash)),
        _ => Some((header.size as usize, hash)),
    }
}

/// A save packaged for another peer: the opaque state plus enough to file it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveBundle {
    /// Advisory — the host grouping at the sending end, kept so an older
    /// reader still gets the field it required. Never filed by.
    pub set: String,
    pub id: String,
    /// ⭐ R12's `{id}-{h}` (`S-1`): what the receiver files by, and the only
    /// thing that names ONE app — `h` is the publisher's. Empty in a bundle
    /// written before 2026-11-11, which [`import_bundle`] files only through
    /// R12's rule ([`super::identity::rekey_decision`]), never by its id.
    pub key: String,
    /// The app's display name at the sending end — shown while choosing what to
    /// import, and the only human-readable thing in the envelope. Advisory: the
    /// receiver files by `set`/`id`, never by this.
    pub app_name: String,
    pub state: String,
    /// When the sender packaged it, epoch milliseconds. `0` = not stated.
    pub saved_at_ms: u64,
}

impl SaveBundle {
    /// The name this bundle is offered under. Includes the set, because two
    /// apps in different sets may share an id and a person choosing between two
    /// offered files should be able to tell them apart.
    pub fn file_name(&self) -> String {
        format!("{}{}", if self.key.is_empty() { &self.id } else { &self.key }, BUNDLE_SUFFIX)
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (
                entity_ecf::Value::Text("set".into()),
                entity_ecf::text(&self.set),
            ),
            (
                entity_ecf::Value::Text("id".into()),
                entity_ecf::text(&self.id),
            ),
            (
                entity_ecf::Value::Text("key".into()),
                entity_ecf::text(&self.key),
            ),
            (
                entity_ecf::Value::Text("app_name".into()),
                entity_ecf::text(&self.app_name),
            ),
            (
                entity_ecf::Value::Text("state".into()),
                entity_ecf::text(&self.state),
            ),
            (
                entity_ecf::Value::Text("saved_at_ms".into()),
                entity_ecf::uinteger(self.saved_at_ms),
            ),
        ]));
        Entity::new(SAVE_BUNDLE_TYPE, data).unwrap()
    }

    /// The bytes to hand to [`crate::domain::files::file_offer::offer_file`].
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_entity().data
    }

    /// Decode a bundle from the bytes a pull returned.
    ///
    /// Returns `None` for anything that is not a bundle — including an ordinary
    /// file someone happened to offer. The import surface pulls from a list the
    /// user chose from, so it WILL meet non-bundles; treating a decode failure
    /// as an error rather than as "that is not a save" would make an unrelated
    /// offer look like a corrupt one.
    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        let value: ciborium::Value = ciborium::from_reader(raw).ok()?;
        let map = value.as_map()?;
        let mut out = Self::default();
        for (k, v) in map {
            match k.as_text() {
                Some("set") => out.set = v.as_text()?.to_string(),
                Some("id") => out.id = v.as_text()?.to_string(),
                Some("key") => out.key = v.as_text().unwrap_or("").to_string(),
                Some("app_name") => out.app_name = v.as_text().unwrap_or("").to_string(),
                Some("state") => out.state = v.as_text()?.to_string(),
                Some("saved_at_ms") => {
                    out.saved_at_ms = v
                        .as_integer()
                        .and_then(|i| u64::try_from(i).ok())
                        .unwrap_or(0)
                }
                _ => {}
            }
        }
        // A bundle that names no app cannot be filed, which is the one thing a
        // bundle exists to make possible. A key that does not derive from its
        // own id is not trusted to name anything.
        if !out.key.is_empty() && super::identity::id_of_state_key(&out.key) != Some(out.id.as_str()) {
            out.key.clear();
        }
        (!out.id.is_empty()).then_some(out)
    }
}

// ---------------------------------------------------------------------------
// The save operations — ONE implementation, two surfaces.
//
// The Apps window's Saves panel and the Files window both back up, restore,
// drop and import saves. They used to be methods on the Apps window only; a
// second surface would have had to copy them, and the copy of "back up what an
// import replaces" is exactly the line a copy forgets. Each returns what it did
// as an enum, so each surface words it its own way without re-deciding it.
// ---------------------------------------------------------------------------

/// What [`backup_live`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupOutcome {
    BackedUp,
    /// The newest backup already holds these exact bytes — a second row that
    /// differs only by a clock would be noise and one more binding nothing
    /// reclaims.
    Unchanged,
    /// There is no live save to back up.
    NoSave,
}

/// Snapshot one app's live save under `now_ms`. `copied` runs once the copy
/// is written (see [`crate::adapters::entity::writer_handle::copy_entity`]) — only for `BackedUp`.
pub fn backup_live(
    peers: &Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    key: &str,
    now_ms: u64,
    copied: impl FnOnce(crate::adapters::entity::writer_handle::Copied) + 'static,
) -> BackupOutcome {
    let live = app_paths::app_save_path(APP_ID, peer_id, key);
    if !peers.has_entity(peer_id, &live) {
        return BackupOutcome::NoSave;
    }
    if already_backed_up(peers, peer_id, key) {
        return BackupOutcome::Unchanged;
    }
    // Copied with an await: a large save is on disk (`B-153`).
    crate::adapters::entity::writer_handle::copy_entity(writer, live, app_paths::app_backup_path(APP_ID, peer_id, key, now_ms), copied);
    BackupOutcome::BackedUp
}

/// Copy a backup back over the live save. The backup entity is written
/// unchanged, so the two share one content blob. `false` = no such backup.
/// `copied` as for [`backup_live`].
pub fn restore_backup(
    peers: &Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    key: &str,
    stamp: u64,
    copied: impl FnOnce(crate::adapters::entity::writer_handle::Copied) + 'static,
) -> bool {
    let from = app_paths::app_backup_path(APP_ID, peer_id, key, stamp);
    if !peers.has_entity(peer_id, &from) {
        return false;
    }
    crate::adapters::entity::writer_handle::copy_entity(writer, from, app_paths::app_save_path(APP_ID, peer_id, key), copied);
    true
}

/// Forget a backup, and reclaim its bytes if nothing else binds them.
/// Reclaim is binding-safe, so a live save restored from this very backup
/// keeps the blob alive.
pub fn drop_backup(
    peers: &Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    key: &str,
    stamp: u64,
) {
    let path = app_paths::app_backup_path(APP_ID, peer_id, key, stamp);
    let hash = peers.entity_hash(peer_id, &path);
    writer.remove_detached(path);
    if let Some(h) = hash {
        writer.content_remove_detached(h);
    }
}

/// What [`import_bundle`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    /// There was no save for that app; this is now it.
    Imported,
    /// A save was replaced — and backed up first, so it is in the backup list.
    ImportedReplacing,
    /// ⛔ R12/R18: a bundle written before `S-1` names an `id` and no
    /// publisher, and this profile does not hold exactly one publisher of that
    /// id — so which app it belongs to is NOT a fact, and filing it by its id
    /// would be the impersonation R18 forbids. Nothing is written.
    Unattributed,
    /// ⛔ The save it would replace is here and **could not be read**, so it
    /// could not be backed up first — and an import that replaced it anyway
    /// would destroy the only copy while saying it was backed up. Nothing is
    /// written. Only ever passed to `written`, never returned.
    NotImportedUnreadable,
    /// ⛔ The save it would replace changed after it was backed up (another
    /// window saved, a sync landed), so replacing it would destroy a save no
    /// backup holds (`B-184` item 6). Nothing is written. Only ever passed to
    /// `written`, never returned.
    NotImportedChanged,
}

impl ImportOutcome {
    /// An import that wrote nothing because of what is already here.
    pub fn refused(&self) -> bool {
        matches!(self, ImportOutcome::NotImportedUnreadable | ImportOutcome::NotImportedChanged)
    }
}

/// File a bundle as this peer's save for the app it names.
///
/// **It backs up whatever it replaces first.** Importing is the one save
/// operation that destroys a save without naming it — the person is thinking
/// about the incoming one — so the outgoing one is snapshotted on the way past.
/// Where the bundle came from (a peer's offer, a file off a USB stick) is not
/// this function's business; the bundle carries what it is.
///
/// `publishers_of_id` — the publishers this profile holds an app with the
/// bundle's id from. Read only for a key-less (pre-`S-1`) bundle, through
/// [`super::identity::rekey_decision`]: exactly one is a fact, anything else
/// is [`ImportOutcome::Unattributed`].
///
/// `written` runs with the outcome once the import is written (queued — say
/// *imported* through [`crate::shell::monitor::save_ack`], once it is on disk), and
/// may run before this returns; never for `Unattributed`, which is returned.
/// ⛔ **`written`'s outcome is the answer**: the returned `ImportedReplacing` is
/// what was attempted, and `written` may yet say
/// [`ImportOutcome::NotImportedUnreadable`] instead.
/// ⛔ The import is put only **after** the backup's read: that read is spawned,
/// and a put made beside it replaced the save before it was copied.
pub fn import_bundle(
    peers: &Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    bundle: &SaveBundle,
    publishers_of_id: &[String],
    now_ms: u64,
    written: impl FnOnce(ImportOutcome) + 'static,
) -> ImportOutcome {
    let key = if !bundle.key.is_empty() {
        bundle.key.clone()
    } else {
        match super::identity::rekey_decision(&bundle.id, publishers_of_id) {
            super::identity::RekeyDecision::ReKey { segment, .. } => segment,
            super::identity::RekeyDecision::LeaveUnattributed(_) => return ImportOutcome::Unattributed,
        }
    };
    let live = app_paths::app_save_path(APP_ID, peer_id, &key);
    let replaced = peers.has_entity(peer_id, &live);
    let outcome = if replaced { ImportOutcome::ImportedReplacing } else { ImportOutcome::Imported };
    type Pending<W> = std::rc::Rc<
        std::cell::RefCell<Option<(crate::adapters::entity::writer_handle::WriterHandle, String, entity_entity::Entity, W)>>,
    >;
    // Settled once: by the put (after the backup's copy, when there is one),
    // or by a refusal that writes nothing. ⛔ `B-184` item 6: the put binds on
    // `bound`, the save the backup copied (`None`: nothing was there), so a
    // save that landed after the copy is never replaced unbacked: the import
    // is refused instead (`NotImportedChanged`).
    fn settle<W: FnOnce(ImportOutcome) + 'static>(pending: &Pending<W>, outcome: ImportOutcome, bound: Option<entity_hash::Hash>) {
        let taken = pending.borrow_mut().take();
        let Some((writer, live, entity, written)) = taken else { return };
        if outcome == ImportOutcome::NotImportedUnreadable {
            written(outcome);
            return;
        }
        use crate::adapters::entity::writer_handle::{fence, run_local, Over};
        #[cfg(test)]
        crate::adapters::entity::peers::race::fire(&live);
        let id = fence::begin();
        let landing = writer.put_over(live.clone(), entity, bound);
        run_local(async move {
            let landed = landing.await;
            fence::end(id, landed.is_ok());
            match landed {
                Ok(Over::Bound) => written(outcome),
                Ok(Over::Moved) => written(ImportOutcome::NotImportedChanged),
                Err(e) => {
                    tracing::warn!(path = %live, error = %e, "import: the save was not written");
                    written(outcome)
                }
            }
        });
    }
    let pending: Pending<_> = std::rc::Rc::new(std::cell::RefCell::new(Some((
        writer.clone(),
        live.clone(),
        AppSave::new(&bundle.state).to_entity(),
        written,
    ))));
    let after_copy = pending.clone();
    let attempted = outcome.clone();
    let copying = replaced
        && backup_live(peers, writer, peer_id, &key, now_ms, move |copied| match copied {
            crate::adapters::entity::writer_handle::Copied::Done(was) => settle(&after_copy, attempted, Some(was)),
            // Nothing there by the time it was read: nothing is replaced.
            crate::adapters::entity::writer_handle::Copied::Nothing => settle(&after_copy, ImportOutcome::Imported, None),
            crate::adapters::entity::writer_handle::Copied::Unreadable => {
                settle(&after_copy, ImportOutcome::NotImportedUnreadable, None)
            }
        }) == BackupOutcome::BackedUp;
    if !copying {
        // Nothing to back up (`None`: a create), or already backed up: bound on
        // the save as it reads now, which is the one the backup holds.
        let bound = if replaced { peers.entity_hash(peer_id, &live) } else { None };
        settle(&pending, outcome.clone(), bound);
    }
    outcome
}

/// Package one app's live save (`stamp: None`) or one backup as a bundle, ready
/// to leave the device. `Ok(None)` = no such save; ⛔ `Err` = there is one and
/// it could not be read — say so, never *no save*. Read with an await: a large save
/// is on disk, and a synchronous read of it answered "no save" (`B-153`). A
/// backup's `saved_at_ms` is its own stamp — when the state was captured, which
/// is what a person importing it later wants to know; a live save's is `now_ms`.
/// `app_name` is advisory (see [`SaveBundle::app_name`]).
pub async fn bundle_at(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    key: &str,
    stamp: Option<u64>,
    app_name: &str,
    now_ms: u64,
) -> Result<Option<SaveBundle>, entity_store::StoreError> {
    let path = match stamp {
        Some(s) => app_paths::app_backup_path(APP_ID, peer_id, key, s),
        None => app_paths::app_save_path(APP_ID, peer_id, key),
    };
    let Some(ent) = writer.load_at(&path).await? else {
        return Ok(None);
    };
    if ent.entity_type != APP_SAVE_TYPE {
        return Ok(None);
    }
    Ok(Some(SaveBundle {
        set: String::new(),
        id: super::identity::id_of_state_key(key).unwrap_or(key).to_string(),
        key: key.to_string(),
        app_name: app_name.to_string(),
        state: AppSave::from_entity(&ent).state,
        saved_at_ms: stamp.unwrap_or(now_ms),
    }))
}

/// What reading a picked file as a save did — the file-picker half of the USB
/// flow, shared by the Files window and the Apps window's Saves panel so both
/// word the same three facts the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileImport {
    /// The file is not a save at all. Carries the file's own name: an ordinary
    /// file picked by mistake is the common case, and "corrupt save" would send
    /// the person looking for a problem that is not there.
    NotASave { file_name: String },
    Imported { app: String },
    ImportedReplacing { app: String },
    /// A pre-`S-1` save file whose app is not a fact here — see
    /// [`ImportOutcome::Unattributed`].
    Unattributed { app: String },
    /// See [`ImportOutcome::NotImportedUnreadable`].
    NotImportedUnreadable { app: String },
    /// See [`ImportOutcome::NotImportedChanged`].
    NotImportedChanged { app: String },
}

impl FileImport {
    /// The sentence for a person.
    pub fn message(&self) -> String {
        match self {
            FileImport::NotASave { file_name } => crate::i18n::t("files.not_a_save", &[("name", file_name)]),
            FileImport::Imported { app } => crate::i18n::t("saves.imported", &[("app", app)]),
            FileImport::ImportedReplacing { app } => crate::i18n::t("saves.imported_replacing", &[("app", app)]),
            FileImport::Unattributed { app } => crate::i18n::t("saves.import_unattributed", &[("app", app)]),
            FileImport::NotImportedUnreadable { app } => crate::i18n::t("saves.import_kept_unreadable", &[("app", app)]),
            FileImport::NotImportedChanged { app } => crate::i18n::t("saves.import_changed_meanwhile", &[("app", app)]),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(
            self,
            FileImport::NotASave { .. }
                | FileImport::Unattributed { .. }
                | FileImport::NotImportedUnreadable { .. }
                | FileImport::NotImportedChanged { .. }
        )
    }
}

/// Import a picked file as a save ([`import_bundle`], which backs up first).
/// `written` as for [`import_bundle`]: show an imported outcome from it, and
/// only an [`FileImport::is_error`] one from the return — except that `written`
/// may itself carry an error ([`FileImport::NotImportedUnreadable`]).
#[allow(clippy::too_many_arguments)] // `import_bundle`'s facts, plus the file's
pub fn import_file(
    peers: &Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    file_name: &str,
    bytes: &[u8],
    publishers_of_id: impl FnOnce(&str) -> Vec<String>,
    now_ms: u64,
    written: impl FnOnce(FileImport) + 'static,
) -> FileImport {
    let Some(bundle) = SaveBundle::from_bytes(bytes) else {
        return FileImport::NotASave { file_name: file_name.to_string() };
    };
    // The bundle's advisory name, else its id: a save is filed by its key.
    let app = if bundle.app_name.is_empty() { bundle.id.clone() } else { bundle.app_name.clone() };
    let held = if bundle.key.is_empty() { publishers_of_id(&bundle.id) } else { Vec::new() };
    let as_file = move |outcome: ImportOutcome, app: String| match outcome {
        ImportOutcome::ImportedReplacing => FileImport::ImportedReplacing { app },
        ImportOutcome::Imported => FileImport::Imported { app },
        ImportOutcome::Unattributed => FileImport::Unattributed { app },
        ImportOutcome::NotImportedUnreadable => FileImport::NotImportedUnreadable { app },
        ImportOutcome::NotImportedChanged => FileImport::NotImportedChanged { app },
    };
    let named = app.clone();
    as_file(import_bundle(peers, writer, peer_id, &bundle, &held, now_ms, move |o| written(as_file(o, named))), app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::identity::state_key_segment;

    const PUB_A: &str = "2KPublisherAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const PUB_B: &str = "2KPublisherBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

    fn k(id: &str) -> String {
        state_key_segment(PUB_A, id)
    }

    fn none(_: &str) -> Vec<String> {
        Vec::new()
    }

    /// ⛔ An import backs up the save it replaces **before** replacing it, as
    /// the browser schedules it: the backup's read is spawned, and runs after
    /// the synchronous code that asked for it. It read the save the import had
    /// just put, so the "backup" was the incoming save and the outgoing one was
    /// gone (`B-153`, from `b571670b`). Natively the read ran inline and hid it.
    #[test]
    fn an_import_backs_up_what_it_replaces_not_what_it_imports() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&pid).expect("writer");
        seed_save(&peers, &pid, &k("chess"), "{\"board\":\"d4\"}");
        let bundle = SaveBundle {
            set: String::new(),
            id: "chess".into(),
            key: k("chess"),
            app_name: "Chess".into(),
            state: "{\"board\":\"e4\"}".into(),
            saved_at_ms: 1,
        };
        let done = std::rc::Rc::new(std::cell::Cell::new(false));
        let outcome = crate::adapters::entity::writer_handle::deferred::spawn_after(|| {
            let d = done.clone();
            import_bundle(&peers, &writer, &pid, &bundle, &[], 2_000, move |_| d.set(true))
        });
        assert_eq!(outcome, ImportOutcome::ImportedReplacing);
        assert!(done.get(), "the caller is told once the import is written");
        let backup = peers
            .get_entity(&pid, &app_paths::app_backup_path(APP_ID, &pid, &k("chess"), 2_000))
            .expect("the replaced save was backed up");
        assert_eq!(AppSave::from_entity(&backup).state, "{\"board\":\"d4\"}", "the backup is the OUTGOING save");
        let live = peers.get_entity(&pid, &app_paths::app_save_path(APP_ID, &pid, &k("chess"))).expect("live");
        assert_eq!(AppSave::from_entity(&live).state, "{\"board\":\"e4\"}", "the imported state is live");
    }

    fn seed_save(peers: &Peers, pid: &str, key: &str, state: &str) {
        peers.seed_write(pid, app_paths::app_save_path(APP_ID, pid, key), AppSave::new(state).to_entity());
    }

    /// ⛔ A save on a store that keeps it on disk (`ColdBodiesStore::make_cold`:
    /// held, read only through `load`, as on IndexedDB after a reload). It is listed, its backup is detected, it backs up and
    /// restores whole, and it bundles to its own state. Each of these read the
    /// body synchronously and answered "no save" (`B-153`).
    #[tokio::test]
    async fn a_large_save_on_disk_is_listed_backed_up_restored_and_bundled() {
        let cold = std::sync::Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let writer = peers.writer_handle_for(&pid).expect("writer");
        let state = format!("{{\"tape\":\"{}\"}}", "x".repeat(4096));
        cold.make_cold(AppSave::new(&state).to_entity().content_hash);
        let live = app_paths::app_save_path(APP_ID, &pid, &k("emu"));
        seed_save(&peers, &pid, &k("emu"), &state);
        // B-161: a render's read of the cold save is the awaited load, answered
        // at once on native — there is no synchronous `get` to take (step 5 deleted it).

        let rows = list_all_saves(&peers, &pid);
        assert_eq!(rows.len(), 1, "a large save is listed");
        assert_eq!(rows[0].bytes, state.len(), "its size is the whole save's");

        assert_eq!(backup_live(&peers, &writer, &pid, &k("emu"), 9, |_| {}), BackupOutcome::BackedUp);
        assert_eq!(list_backups(&peers, &pid, &k("emu")).len(), 1, "the backup was written");
        assert!(already_backed_up(&peers, &pid, &k("emu")));
        assert_eq!(backup_live(&peers, &writer, &pid, &k("emu"), 10, |_| {}), BackupOutcome::Unchanged);

        let b = bundle_at(&writer, &pid, &k("emu"), None, "Emu", 1).await.unwrap().expect("a large save bundles");
        assert_eq!(b.state, state);
        let b = bundle_at(&writer, &pid, &k("emu"), Some(9), "Emu", 1).await.unwrap().expect("its backup bundles");
        assert_eq!(b.state, state);

        seed_save(&peers, &pid, &k("emu"), "{}");
        assert!(restore_backup(&peers, &writer, &pid, &k("emu"), 9, |_| {}));
        let restored = writer.load_at(&live).await.unwrap().expect("the live save is back");
        assert_eq!(AppSave::from_entity(&restored).state, state, "restored whole");
    }

    /// ⛔ A save that is here and **could not be read** is never treated as no
    /// save: it bundles to an error, its backup says *unreadable*, and an import
    /// over it is REFUSED — it could not be backed up first, so replacing it
    /// would destroy the only copy while saying it was backed up.
    #[tokio::test]
    async fn an_unreadable_save_is_not_no_save_and_an_import_will_not_replace_it() {
        use crate::adapters::entity::writer_handle::Copied;
        let store = std::sync::Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let writer = peers.writer_handle_for(&pid).expect("writer");
        let state = format!("{{\"tape\":\"{}\"}}", "x".repeat(4096));
        store.make_unreadable(AppSave::new(&state).to_entity().content_hash);
        let live = app_paths::app_save_path(APP_ID, &pid, &k("emu"));
        seed_save(&peers, &pid, &k("emu"), &state);
        let held = peers.entity_hash(&pid, &live);

        assert!(bundle_at(&writer, &pid, &k("emu"), None, "Emu", 1).await.is_err(), "an error, not None");

        let copied = std::rc::Rc::new(std::cell::Cell::new(None));
        let c = copied.clone();
        assert_eq!(backup_live(&peers, &writer, &pid, &k("emu"), 9, move |x| c.set(Some(x))), BackupOutcome::BackedUp);
        assert_eq!(copied.get(), Some(Copied::Unreadable));
        assert!(list_backups(&peers, &pid, &k("emu")).is_empty(), "no backup was written");

        let bundle = SaveBundle {
            set: String::new(),
            id: "emu".into(),
            key: k("emu"),
            app_name: "Emu".into(),
            state: "{}".into(),
            saved_at_ms: 1,
        };
        let said = std::rc::Rc::new(std::cell::RefCell::new(None));
        let s = said.clone();
        import_bundle(&peers, &writer, &pid, &bundle, &[], 10, move |o| *s.borrow_mut() = Some(o));
        assert_eq!(*said.borrow(), Some(ImportOutcome::NotImportedUnreadable));
        assert_eq!(peers.entity_hash(&pid, &live), held, "the unreadable save is still the live one");
    }

    /// ⛔ **`B-184` item 6, red first**: another window saves after the
    /// import's backup copied the save and before the import's put. The put
    /// replaced that save, which no backup holds, and said *backed up first*.
    #[tokio::test]
    async fn an_import_never_replaces_a_save_that_landed_after_its_backup() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&pid).expect("writer");
        seed_save(&peers, &pid, &k("chess"), "{\"board\":\"e4\"}");
        let live = app_paths::app_save_path(APP_ID, &pid, &k("chess"));
        let theirs = AppSave::new("{\"board\":\"d4\"}").to_entity();
        let (other, landed) = (writer.clone(), theirs.clone());
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |p| other.put_detached(p.to_string(), landed));
        let bundle = SaveBundle {
            set: String::new(),
            id: "chess".into(),
            key: k("chess"),
            app_name: "Chess".into(),
            state: "{\"board\":\"c4\"}".into(),
            saved_at_ms: 1,
        };
        let said = std::rc::Rc::new(std::cell::RefCell::new(None));
        let s = said.clone();
        import_bundle(&peers, &writer, &pid, &bundle, &[], 10, move |o| *s.borrow_mut() = Some(o));
        assert!(raced.fired(), "the import's put is not bound to what its backup copied");
        assert_eq!(*said.borrow(), Some(ImportOutcome::NotImportedChanged), "an import replaced a save no backup holds");
        assert_eq!(peers.entity_hash(&pid, &live), Some(theirs.content_hash), "the save that landed meanwhile is gone");
    }

    #[tokio::test]
    async fn a_backup_bundles_with_its_own_stamp_and_a_picked_non_save_says_so() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&pid).expect("writer");
        peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, &k("chess"), 42), AppSave::new("old").to_entity());
        let b = bundle_at(&writer, &pid, &k("chess"), Some(42), "Chess", 1).await.unwrap().expect("a backup bundles");
        assert_eq!((b.state.as_str(), b.saved_at_ms, b.app_name.as_str()), ("old", 42, "Chess"));
        assert_eq!((b.id.as_str(), b.key.as_str()), ("chess", k("chess").as_str()), "a bundle names its key");
        assert!(bundle_at(&writer, &pid, &k("chess"), Some(43), "Chess", 1).await.unwrap().is_none());

        assert_eq!(
            import_file(&peers, &writer, &pid, "photo.jpg", b"\xff\xd8", none, 1, |_| {}),
            FileImport::NotASave { file_name: "photo.jpg".into() }
        );
        assert_eq!(
            import_file(&peers, &writer, &pid, "x.entitysave", &b.to_bytes(), none, 1, |_| {}),
            FileImport::Imported { app: "Chess".into() }
        );
        assert_eq!(
            import_file(&peers, &writer, &pid, "x.entitysave", &b.to_bytes(), none, 2, |_| {}),
            FileImport::ImportedReplacing { app: "Chess".into() }
        );
    }

    /// The USB flow end to end at the data layer: a save leaves one profile as
    /// bytes, arrives in another under the SAME key (derive-to-meet), and the
    /// second profile's save is backed up on the way past rather than lost.
    #[tokio::test]
    async fn a_save_leaves_as_bytes_and_an_import_backs_up_what_it_replaces() {
        let from = Peers::new_direct();
        let from_pid = from.primary_peer_id().to_string();
        seed_save(&from, &from_pid, &k("chess"), "{\"board\":\"e4\"}");
        let from_writer = from.writer_handle_for(&from_pid).expect("writer");
        let bytes = bundle_at(&from_writer, &from_pid, &k("chess"), None, "Chess", 7)
            .await
            .unwrap()
            .expect("a live save bundles")
            .to_bytes();

        let to = Peers::new_direct();
        let to_pid = to.primary_peer_id().to_string();
        let writer = to.writer_handle_for(&to_pid).expect("writer");
        let bundle = SaveBundle::from_bytes(&bytes).expect("the bytes are a bundle");

        assert_eq!(import_bundle(&to, &writer, &to_pid, &bundle, &[], 1_000, |_| {}), ImportOutcome::Imported);
        assert!(list_backups(&to, &to_pid, &k("chess")).is_empty(), "nothing replaced, nothing backed up");

        seed_save(&to, &to_pid, &k("chess"), "{\"board\":\"d4\"}");
        assert_eq!(import_bundle(&to, &writer, &to_pid, &bundle, &[], 2_000, |_| {}), ImportOutcome::ImportedReplacing);
        assert_eq!(list_backups(&to, &to_pid, &k("chess")).len(), 1, "the replaced save was backed up first");
        let saves = list_all_saves(&to, &to_pid);
        assert_eq!(saves[0].key, k("chess"));
        assert_eq!(saves[0].bytes, "{\"board\":\"e4\"}".len(), "the imported state is live");
    }

    /// ⛔ R12/R18 — a save file written before `S-1` names an id and no
    /// publisher. It is filed only when the publisher is a FACT here (exactly
    /// one holds that id), never by matching the id.
    #[tokio::test]
    async fn a_keyless_save_file_is_filed_only_when_one_publisher_is_a_fact() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&pid).expect("writer");
        let old = SaveBundle { set: "games".into(), id: "chess".into(), state: "s".into(), ..Default::default() };
        let bytes = old.to_bytes();
        assert_eq!(SaveBundle::from_bytes(&bytes).map(|b| b.key), Some(String::new()), "an old bundle has no key");

        assert_eq!(import_bundle(&peers, &writer, &pid, &old, &[], 1, |_| {}), ImportOutcome::Unattributed);
        assert_eq!(
            import_bundle(&peers, &writer, &pid, &old, &[PUB_A.into(), PUB_B.into()], 1, |_| {}),
            ImportOutcome::Unattributed,
            "two publishers of `chess`: filing by id would hand the save to either"
        );
        assert!(list_all_saves(&peers, &pid).is_empty(), "a refusal writes nothing");

        assert_eq!(import_bundle(&peers, &writer, &pid, &old, &[PUB_A.into()], 1, |_| {}), ImportOutcome::Imported);
        assert_eq!(list_all_saves(&peers, &pid).iter().map(|r| r.key.clone()).collect::<Vec<_>>(), [k("chess")]);
        assert_eq!(
            import_file(&peers, &writer, &pid, "chess.entitysave", &bytes, |_| vec![PUB_A.into(), PUB_B.into()], 2, |_| {}),
            FileImport::Unattributed { app: "chess".into() }
        );
    }

    #[tokio::test]
    async fn backup_reports_no_save_and_unchanged_as_their_own_outcomes() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.writer_handle_for(&pid).expect("writer");
        assert_eq!(backup_live(&peers, &writer, &pid, &k("chess"), 1, |_| {}), BackupOutcome::NoSave);
        seed_save(&peers, &pid, &k("chess"), "s");
        assert_eq!(backup_live(&peers, &writer, &pid, &k("chess"), 2, |_| {}), BackupOutcome::BackedUp);
        assert_eq!(backup_live(&peers, &writer, &pid, &k("chess"), 3, |_| {}), BackupOutcome::Unchanged);
    }

    #[tokio::test]
    async fn saves_are_listed_from_the_save_prefix_not_the_catalog() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // No catalog is seeded anywhere here — that is the point. An app whose
        // publisher went away still has a save the user owns.
        seed_save(&peers, &pid, &k("chess"), "{\"board\":1}");
        seed_save(&peers, &pid, &k("synth"), "{\"bpm\":120}");

        let all = list_all_saves(&peers, &pid);
        assert_eq!(all.iter().map(|r| r.id()).collect::<Vec<_>>(), ["chess", "synth"]);
        assert_eq!(all[0].bytes, "{\"board\":1}".len());
    }

    /// ⭐ R1 — **two publishers' apps with the same id are different apps**, so
    /// they are two saves (the reason `S-1` exists; the set never was enough).
    #[tokio::test]
    async fn the_same_id_from_two_publishers_is_two_independent_saves() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_save(&peers, &pid, &state_key_segment(PUB_A, "loom"), "a-state");
        seed_save(&peers, &pid, &state_key_segment(PUB_B, "loom"), "b-state");

        let all = list_all_saves(&peers, &pid);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|r| r.id() == "loom"));
        assert_ne!(all[0].hash, all[1].hash, "different states, different blobs");
    }

    /// ⚠ The operator's one-time reset: a save at the pre-`S-1` path is KEPT in
    /// the tree (R8) and not listed.
    #[tokio::test]
    async fn a_pre_s1_save_is_kept_in_the_tree_and_not_listed() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let legacy = format!("/{pid}/app/{APP_ID}/apps/games/state/chess");
        peers.seed_write(&pid, legacy.clone(), AppSave::new("old").to_entity());
        assert!(list_all_saves(&peers, &pid).is_empty());
        assert!(peers.get_entity(&pid, &legacy).is_some(), "the legacy save is still there");
    }

    /// Backups are newest-first and keyed by a stamp that sorts chronologically
    /// as a STRING — the zero-padding in `app_backup_path` is what makes the
    /// tree's own listing order usable.
    #[tokio::test]
    async fn backups_come_back_newest_first_across_a_digit_boundary() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // 999_999_999_999 is 12 digits, 1_000_000_000_000 is 13: unpadded, the
        // shorter one sorts AFTER the longer and the panel lies about order.
        for (stamp, state) in [(999_999_999_999u64, "older"), (1_000_000_000_000u64, "newer")] {
            peers.seed_write(&pid, app_paths::app_backup_path(APP_ID, &pid, &k("chess"), stamp), AppSave::new(state).to_entity());
        }
        let backups = list_backups(&peers, &pid, &k("chess"));
        assert_eq!(backups.len(), 2);
        assert_eq!(backups[0].stamp_ms, 1_000_000_000_000);
        assert_eq!(backups[1].stamp_ms, 999_999_999_999);
    }

    /// A backup is not a live save: it must not appear in the app's own save
    /// list, or the launcher would show phantom apps named after timestamps.
    #[tokio::test]
    async fn a_backup_is_not_listed_as_a_live_save() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_save(&peers, &pid, &k("chess"), "live");
        peers.seed_write(
            &pid,
            app_paths::app_backup_path(APP_ID, &pid, &k("chess"), 1_700_000_000_000),
            AppSave::new("snapshot").to_entity(),
        );
        let saves = list_all_saves(&peers, &pid);
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].id(), "chess");
        assert_eq!(saves[0].bytes, "live".len());
    }

    #[tokio::test]
    async fn a_second_backup_of_an_unchanged_save_is_recognised_as_redundant() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        seed_save(&peers, &pid, &k("chess"), "same");
        assert!(!already_backed_up(&peers, &pid, &k("chess")), "no backups yet");
        peers.seed_write(
            &pid,
            app_paths::app_backup_path(APP_ID, &pid, &k("chess"), 1_700_000_000_000),
            AppSave::new("same").to_entity(),
        );
        assert!(already_backed_up(&peers, &pid, &k("chess")));
        // …and a move since the backup makes it worth taking another.
        seed_save(&peers, &pid, &k("chess"), "moved");
        assert!(!already_backed_up(&peers, &pid, &k("chess")));
    }

    #[test]
    fn a_bundle_round_trips_through_the_bytes_that_cross_the_wire() {
        let b = SaveBundle {
            set: String::new(),
            id: "chess".into(),
            key: k("chess"),
            app_name: "Chess".into(),
            state: "{\"board\":\"e4\"}".into(),
            saved_at_ms: 1_755_630_000_000,
        };
        assert_eq!(SaveBundle::from_bytes(&b.to_bytes()), Some(b.clone()));
        assert_eq!(b.file_name(), format!("{}.entitysave", k("chess")));
        assert_eq!(b.to_entity().entity_type, SAVE_BUNDLE_TYPE);
    }

    /// A key that does not derive from the bundle's own id names nothing — it
    /// is dropped, and the bundle is then a key-less one (R12's rule decides).
    #[test]
    fn a_key_that_is_not_the_ids_own_is_not_trusted() {
        let b = SaveBundle { id: "chess".into(), key: k("synth"), state: "s".into(), ..Default::default() };
        assert_eq!(SaveBundle::from_bytes(&b.to_bytes()).map(|b| b.key), Some(String::new()));
    }

    /// The import surface pulls from a list of everything a peer offers, so it
    /// meets ordinary files. Those are "not a save", not "a corrupt save".
    #[test]
    fn anything_that_is_not_a_bundle_decodes_to_none() {
        assert_eq!(SaveBundle::from_bytes(b"hello, world"), None);
        assert_eq!(SaveBundle::from_bytes(&[]), None);
        // Well-formed CBOR that simply is not a bundle — an app save's own
        // encoding, which names no app and so cannot be filed.
        let bare = AppSave::new("just state").to_entity().data;
        assert_eq!(SaveBundle::from_bytes(&bare), None);
    }
}
