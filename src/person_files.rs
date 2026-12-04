//! **The person's files, at the address the convention gives them** —
//! `APP-CONVENTION-FILES` DRAFT 2 (`B-106` step 1).
//!
//! ## What this module is, and what it is not yet
//!
//! `files/` holds **folders**. A folder is the prefix `files/{id}/`, its label
//! lives in a record *inside* the prefix at `files/{id}/.folder`, and **the id
//! is what makes it the same folder on two devices** (F-1). That sentence is
//! the whole reason this module exists: until it did, the person's files were
//! at `app/entity-browser/files/{blob-hex}` — under *this app's* namespace,
//! keyed by the hash of the bytes, with no folder and therefore **no identity a
//! sync could pull** (`B-106`).
//!
//! ⛔ **Step 1 writes the records beside the existing model; it moves nothing.**
//! [`crate::user_files`] is still the writer the Files window's *My files*
//! place reads through, and the two are both visible on purpose. A migration
//! moves a person's bytes, which `R8` governs (*"the publisher's bytes can be
//! fetched again; the person's cannot"*) — so it is its own increment with its
//! own read-back gate, and the cheap half is this one: **the records are
//! expressible before anything is migrated.**
//!
//! ## The rules this file is the enforcement point for
//!
//! | rule | here |
//! |---|---|
//! | **F-1** a folder is an id with a label; the id is opaque, ≥128 random bits, never derived from the label, never repeated in the record | [`mint_folder_id`], [`Folder`], [`folder_record_path`] |
//! | **F-2** a file record is its bytes and nothing a disk observed; **its name is its path** | [`FileRecord`] — no `path`, no `name`, no `written` |
//! | **F-3** unchanged bytes are not a write | [`needs_rebind`] |
//! | **F-4** a name is NFC on every device, compared as bytes, never case-folded | [`normalize_segment`] |
//! | **F-5** a directory is inferred; a record holds an empty one | [`DIRECTORY_TYPE`], [`FolderListing::empty_directories`] |
//! | **F-8** a reader checks the type before decoding, and one bad row costs that row | [`read_record`], [`read_folder`] |
//!
//! ## ⛔ F-6 — what we may NOT do yet, and the grep that discharges it
//!
//! F-6 (*a folder serves only bytes delivered into it*) is **ruled in direction
//! and open in mechanism**: its mechanism is `EXTENSION-REVISION` §8.6a, which
//! an independent review found defeatable through a binding primitive that
//! binds a hash nobody supplied. Until that lands, a host building this
//! convention MUST NOT serve a file's bytes on the strength of a record naming
//! them alone **where the record could have been bound by another party**.
//!
//! ⇒ **It does not bite here yet, and here is why, stated so it can be
//! checked rather than believed:** every record under `files/` in this tree is
//! written by [`place_bytes`], whose caller supplies the bytes, and **no share
//! this host authors takes writes** — `share::policy_entries` grants `fetch` /
//! `fetch-entities`, never `put`, on a files prefix. The day that stops being
//! true, this paragraph is false and [`read_bytes`] needs the delivery check.
//! **The grep is `policy_entries` + `ShareTarget::Prefix`**, and the row that
//! owns it is `B-106`.
//!
//! ## Where the bytes live, and why that is not a new namespace
//!
//! [`NAMESPACE`] **is [`crate::user_files::NAMESPACE`]**, deliberately. A
//! `system/content` namespace records the act that put bytes there and is **not
//! an access boundary** (`system/content:get` serves by hash) — so pointing the
//! convention's records at the namespace the person's bytes are *already* in
//! makes the migration a **record rebind with no byte move**. That is the
//! difference between an increment `R8` governs and one it does not.

use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;

use crate::dispatch_handle::DispatchHandle;
use crate::file_offer::{self, MAX_OFFER_BYTES};

// ---------------------------------------------------------------------------
// The vocabulary (§2)
// ---------------------------------------------------------------------------

/// `app/files/folder` — the folder record at `files/{id}/.folder`, carrying the
/// label and nothing else (F-1).
pub const FOLDER_TYPE: &str = "app/files/folder";

/// `app/files/file` — a file record, bound at the file's path (F-2).
pub const FILE_TYPE: &str = "app/files/file";

/// `app/files/directory` — a record with no fields, bound at a directory's path
/// **only** to hold a directory with nothing in it (F-5).
pub const DIRECTORY_TYPE: &str = "app/files/directory";

/// The reserved segment at the top of a folder. **No file is bound here** — the
/// label record is, and a disk entry of this name at a mount's root is a
/// conflict the bridge reports (F-1).
pub const FOLDER_RECORD: &str = ".folder";

/// The `system/content` namespace a placed file's bytes are ingested into.
///
/// ⭐ **The same namespace [`crate::user_files`] already uses**, which is what
/// makes `B-106`'s migration a record rebind rather than a byte move. See the
/// module note; a namespace is not an access boundary.
pub const NAMESPACE: &str = crate::user_files::NAMESPACE;

/// How many bytes of a folder id are minted. **16 = 128 bits, which is F-1's
/// floor**, from the one random source this crate already compiles on both
/// targets.
const FOLDER_ID_BYTES: usize = 16;

// ---------------------------------------------------------------------------
// Paths — the person's domain, NOT this app's namespace
// ---------------------------------------------------------------------------
//
// ⛔ These helpers are deliberately NOT in `crate::app_paths`, whose whole
// subject is `app/{app_id}/…`. `files/` is a **peer-concern domain**
// (`GUIDE-PEER-CONCERNS-AND-NAMESPACES` §4.2a) — the person's, not an
// application's — and a second host reading this tree addresses it without
// knowing our app id. A helper under `app_paths` would read as though the
// domain were ours to name.

/// `/{peer_id}/files/` — the domain. Holds **folders and nothing else** (F-1).
pub fn domain_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/files/")
}

/// `/{peer_id}/files/{id}/` — one folder's prefix, the coordinate every
/// attachment binds to (F-7).
pub fn folder_prefix(peer_id: &str, folder_id: &str) -> String {
    format!("/{peer_id}/files/{folder_id}/")
}

/// `/{peer_id}/files/{id}/.folder` — where the label lives. **Inside the
/// prefix, so it travels with the folder** (F-1).
pub fn folder_record_path(peer_id: &str, folder_id: &str) -> String {
    format!("{}{FOLDER_RECORD}", folder_prefix(peer_id, folder_id))
}

/// `/{peer_id}/files/{id}/{rel}` — a file's path, which **is its name** (F-2).
///
/// ⚠ Takes `rel` as given. Normalize it with [`normalize_relative`] first; a
/// formatter that silently rewrote a caller's path would hide the refusal F-4
/// requires.
pub fn file_path(peer_id: &str, folder_id: &str, rel: &str) -> String {
    format!("{}{rel}", folder_prefix(peer_id, folder_id))
}

/// What a surface reading this domain must subscribe (`D27` — a synchronous
/// read of shared state is a read of a *subscription*).
pub fn watch_prefixes(peer_id: &str) -> Vec<String> {
    vec![domain_prefix(peer_id)]
}

// ---------------------------------------------------------------------------
// F-1 — the id
// ---------------------------------------------------------------------------

/// Mint a folder id: 128 bits of randomness, lower-case hex.
///
/// ⭐ **The entropy is `Nonce::generate`'s, and that is a reuse rather than a
/// shortcut.** F-1's floor is *"at least 128 bits from a random source, so that
/// two of a person's devices creating folders while apart do not collide"*, and
/// this crate has exactly one random source that compiles for wasm32 **and** for
/// native: the signaling nonce the §6.5 rendezvous mints on every offer. Adding
/// a `rand`/`getrandom` edge of our own would be a second source of the same
/// 16 bytes, with the wasm `getrandom` backend to configure twice.
///
/// ⛔ **Never derived from the label** (F-1), and nothing may parse it (Q4).
pub fn mint_folder_id() -> String {
    let nonce = entity_signaling::coordination::Nonce::generate();
    let bytes = nonce.as_bytes();
    debug_assert!(bytes.len() >= FOLDER_ID_BYTES, "a folder id is at least 128 bits");
    bytes.iter().take(FOLDER_ID_BYTES).map(|b| format!("{b:02x}")).collect()
}

/// Is `id` a folder id this host will address? **A valid path segment** (F-1),
/// which here means: non-empty, no `/`, no control characters, not `.` or `..`,
/// and not the reserved [`FOLDER_RECORD`].
///
/// ⚠ **It does NOT require our own minting shape.** An id arrives from another
/// of the person's devices and keeps its id (F-1); a check that demanded 32 hex
/// characters would refuse a conformant host's folder, which is the opposite of
/// what the id is for. Q4: *nothing parses it*.
pub fn valid_folder_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id != FOLDER_RECORD
        && !id.contains('/')
        && entity_entity::path_rules_hold(id)
}

// ---------------------------------------------------------------------------
// F-4 — a name is one string on every device
// ---------------------------------------------------------------------------

/// `entity-registry`'s case-normalization knob, spelled for *no case folding*.
///
/// ⛔ Its only special value is `"lower"`; anything else means NFC alone. F-4 is
/// explicit — **no case folding, anywhere**: `Notes` and `notes` are two files.
/// Named rather than inlined because `""` at a call site reads like an omission.
const NO_CASE_FOLD: &str = "nfc-only";

/// Normalize one path segment of a person's file name to F-4's form, or refuse
/// it.
///
/// **NFC, compared as bytes, never case-folded.** The normalizer is
/// `entity-registry`'s `normalize_name` — the seat that already implements
/// `EXTENSION-REGISTRY` §6.3's identical NFC rule, and a second spelling of a
/// Unicode normalization is `C15` drift with another implementation's bytes on
/// the far end of it.
///
/// ⛔⛔ **The SAFETY half is the kernel's `path_rules_hold`, and it is NOT
/// `entity-registry`'s `validate_name_safety` — this was measured, and taking
/// the whole of theirs would have refused every filename with a space in it.**
/// A registry name and a person's file name are different subjects: §6.3 refuses
/// `U+0000–U+0020`, i.e. SPACE, because a registry name is typed and resolved;
/// §1.4 — *the* path rule, through its one predicate — refuses **C0 and DEL
/// only** and says in as many words that *"SPACE is admitted; it is a naming
/// character."* A host that refused `my notes.txt` would refuse a path the
/// cohort stores, which is the replication break at the seam that D-16's
/// one-set argument exists to prevent, pointing the other way. **That answers
/// F-4's Q1 for this host:** the filenames a person actually uses pass the
/// core's segment rules.
///
/// Refused on top of the kernel's: `/` (one segment, not a path), `.` and `..`
/// (a path segment that is not a name), and [`FOLDER_RECORD`] (reserved by F-1).
pub fn normalize_segment(segment: &str) -> Result<String, String> {
    let nfc = entity_registry::data::normalize_name(segment, NO_CASE_FOLD);
    if nfc.is_empty() {
        return Err("a name cannot be empty".into());
    }
    if nfc.contains('/') {
        return Err(format!("{nfc:?} is a path, not one name"));
    }
    if !entity_entity::path_rules_hold(&nfc) {
        return Err(format!("{nfc:?} holds a control character (§1.4)"));
    }
    if nfc == "." || nfc == ".." {
        return Err(format!("{nfc:?} is a path segment, not a name"));
    }
    if nfc == FOLDER_RECORD {
        return Err(format!("{FOLDER_RECORD} at the top of a folder is the label record (F-1)"));
    }
    Ok(nfc)
}

/// Normalize a `/`-separated path relative to a folder's prefix — every segment
/// through [`normalize_segment`].
///
/// ⚠ **An empty path, a trailing slash and a doubled slash are refusals, not
/// repairs.** A path this function rewrote would be bound under a name the
/// caller did not ask for, and F-4's whole point is that *the same name* means
/// the same bytes on every device.
pub fn normalize_relative(rel: &str) -> Result<String, String> {
    if rel.is_empty() {
        return Err("a file's path inside a folder is its name, and cannot be empty".into());
    }
    let mut out = Vec::new();
    for segment in rel.split('/') {
        out.push(normalize_segment(segment)?);
    }
    Ok(out.join("/"))
}

// ---------------------------------------------------------------------------
// The three records (§2)
// ---------------------------------------------------------------------------

/// F-1's folder record. **One field**, and the id is not in it: a record
/// carrying its own id could disagree with the path it is bound at, and then a
/// reader has two answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// What the person calls it. Any string; **never parsed as a path segment.**
    pub label: String,
}

impl Folder {
    pub fn to_entity(&self) -> Result<Entity, String> {
        let data = to_ecf(&Value::Map(vec![(text("label"), text(self.label.clone()))]));
        Entity::new(FOLDER_TYPE, data).map_err(|e| e.to_string())
    }

    /// Decode a folder record. **The type is checked first** (F-8); a `label`
    /// that is absent or not a string is an error, never `""` — an empty label
    /// and *no record* are different answers, and F-1 lets a host show the id
    /// for the second.
    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        let value = body_of(entity, FOLDER_TYPE)?;
        let label = field(&value, "label")
            .and_then(|v| v.as_text().map(str::to_string))
            .ok_or_else(|| "folder record has no label".to_string())?;
        Ok(Folder { label })
    }
}

/// F-2's file record: **its bytes, and nothing a disk observed.**
///
/// ⛔ There is no `path`, no `name` and no `written` here, and that is the
/// record's whole content. The file's name is the last segment of the path it is
/// bound at, so a copy is one new binding of the same entity, a rename is a
/// re-bind, and two identical files are one entity. A record carrying a
/// root-relative path, a disk's mtime or a *written* flag would be a different
/// entity on every device holding the same bytes — and then two replicas of one
/// folder disagree about a file neither changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    /// The `system/content/blob` carrying the bytes.
    pub content: Hash,
    /// The blob's `total_size`.
    pub size: u64,
    /// **Declared** by whoever wrote the file — absent when nobody declared one.
    ///
    /// ⛔ A host that infers a media type from an extension does so **at display
    /// time** and MUST NOT write the guess here (two hosts' extension tables
    /// differ). ⚠ **This is why a file placed from a browser's file picker
    /// carries `None`:** a `File`'s `type` is the engine's extension lookup, not
    /// a declaration by the writer, and writing it would make the same bytes a
    /// different entity on a device whose engine guesses differently.
    pub media_type: Option<String>,
    /// ms since epoch: when the **writer** changed the content. Carried
    /// unchanged by every replica and every mount; never a replica's own
    /// observation. A picker's `lastModified` is the disk's declaration of the
    /// writer's time and may be used **once, at first index** (F-2).
    pub modified_at: Option<u64>,
}

impl FileRecord {
    /// Encode F-2's record.
    ///
    /// ⭐ `content` is a bstr of `Hash::to_bytes()` — **the encoding
    /// `entity-local-files` already writes for the same field**
    /// (`hash_to_record`), so the bridge's records and ours are byte-comparable.
    /// Their encoder is `pub(crate)`, so the spelling is restated here and the
    /// *decode* calls theirs ([`body_of`]'s sibling below).
    pub fn to_entity(&self) -> Result<Entity, String> {
        let mut fields = vec![
            (text("content"), ecf_bytes(self.content.to_bytes())),
            (text("size"), integer(self.size as i64)),
        ];
        // Absent, never null/empty — their encoder omits an absent optional and
        // a decoder that required the key reports every bare file as malformed.
        if let Some(mt) = &self.media_type {
            fields.push((text("media_type"), text(mt.clone())));
        }
        if let Some(ms) = self.modified_at {
            fields.push((text("modified_at"), integer(ms as i64)));
        }
        let data = to_ecf(&Value::Map(fields));
        Entity::new(FILE_TYPE, data).map_err(|e| e.to_string())
    }

    /// Decode a file record. Type checked first (F-8); `content` and `size` are
    /// **required**, because a file row with no content and `size: 0` is a
    /// nameless empty file in a listing, which is a worse answer than an error.
    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        let value = body_of(entity, FILE_TYPE)?;
        let content = field(&value, "content")
            .ok_or_else(|| "file record has no content".to_string())
            .and_then(|v| entity_local_files::types::decode_hash_record(v))?;
        let size = field(&value, "size")
            .and_then(entity_local_files::types::value_to_u64)
            .ok_or_else(|| "file record has no size".to_string())?;
        Ok(FileRecord {
            content,
            size,
            media_type: field(&value, "media_type").and_then(|v| v.as_text().map(str::to_string)),
            modified_at: field(&value, "modified_at").and_then(entity_local_files::types::value_to_u64),
        })
    }
}

/// F-5's empty-directory record — **no fields**. Bound at a directory's path
/// only to hold a directory with nothing in it; a reader treats a recorded
/// directory and an inferred one as the same directory.
pub fn directory_entity() -> Result<Entity, String> {
    Entity::new(DIRECTORY_TYPE, to_ecf(&Value::Map(vec![]))).map_err(|e| e.to_string())
}

/// What an entity bound under `files/` **is** — F-8's check, as a type.
///
/// ⛔ `None` means *not a record of this convention*, which is **not** an empty
/// or zero-valued one. A share can deliver any entity to a path, and a decoder
/// that fits whatever fields happen to align reads one record as another without
/// failing: a document record has decoded cleanly as a file record and reported
/// the right size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Folder(Folder),
    File(FileRecord),
    /// An empty directory (F-5).
    Directory,
}

/// Read whatever is bound at a path under `files/`, by its type tag (F-8).
/// `Err` carries why — a row that does not decode is *reported*, never silently
/// absent.
pub fn read_record(entity: &Entity) -> Result<Record, String> {
    match entity.entity_type.as_str() {
        FOLDER_TYPE => Folder::from_entity(entity).map(Record::Folder),
        FILE_TYPE => FileRecord::from_entity(entity).map(Record::File),
        DIRECTORY_TYPE => Ok(Record::Directory),
        other => Err(format!("{other} is not a record of app/files")),
    }
}

/// The CBOR body of an entity whose type must be `expected` (F-8).
fn body_of(entity: &Entity, expected: &str) -> Result<Value, String> {
    if entity.entity_type != expected {
        return Err(format!("not a {expected}: {}", entity.entity_type));
    }
    ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_map()?.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v)
}

// ---------------------------------------------------------------------------
// F-3 — unchanged bytes are not a write
// ---------------------------------------------------------------------------

/// Does binding `content` at a path whose current record is `bound` **change**
/// anything? (F-3)
///
/// ⛔ **A party that re-saves a file whose bytes hash to the `content` already
/// bound at that path MUST NOT rebind the path.** Without this, a peer that
/// re-reads what it was sent sends it back as a change, every history layered
/// over the folder records a version for a file nobody touched, and a share
/// bounces once per round trip.
///
/// ⭐ **A pure function, because the caller is the only party that can read the
/// bound record.** [`DispatchHandle`] has no `get` — the Worker proxy has no
/// async tree read — so the surface that *has* `&Peers` does the read and hands
/// the answer in. Keeping the decision here is what makes it testable rather
/// than a condition spelled differently at each writer.
pub fn needs_rebind(bound: Option<&FileRecord>, content: &Hash) -> bool {
    match bound {
        Some(record) => &record.content != content,
        None => true,
    }
}

// ---------------------------------------------------------------------------
// Reading a folder (§2, F-5, F-8)
// ---------------------------------------------------------------------------

/// One folder, as a listing of the domain found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// The opaque path segment. **This is the identity** (F-1).
    pub id: String,
    /// The label from the folder's record, or `None` when the folder has no
    /// record — in which case a host MAY show the id (F-1).
    pub label: Option<String>,
}

impl FolderEntry {
    /// What to show when there is no label: F-1's own fallback, the id.
    pub fn label_or_id(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.id)
    }
}

/// One file inside a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderFile {
    /// The path relative to the folder's prefix. **This is the name** (F-2).
    pub rel: String,
    pub record: FileRecord,
}

/// What a folder holds, plus what could not be read (F-8).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FolderListing {
    pub files: Vec<FolderFile>,
    /// Paths of F-5 empty-directory records, relative to the folder.
    pub empty_directories: Vec<String>,
    /// `(relative path, why)` for every entity under the folder that is not a
    /// record of this convention.
    ///
    /// ⛔ **One row that does not decode costs that row, never the listing**
    /// (F-8): a person cannot tell an empty folder from a folder whose listing
    /// failed, so the rest is shown and this one is reported as unreadable.
    pub unreadable: Vec<(String, String)>,
}

/// Every folder in this peer's `files/` domain, by id, sorted by id so rows do
/// not reshuffle between reads.
///
/// ⚠ A folder exists because **something is bound under its prefix** — a label
/// record, a file, or an empty-directory record. A folder with a record and no
/// files is a folder (the first of §4's six configurations); a prefix with files
/// and no label record is also a folder, and shows its id.
pub fn list_folders(peers: &crate::peers::Peers, peer_id: &str) -> Vec<FolderEntry> {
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
pub fn read_folder(peers: &crate::peers::Peers, peer_id: &str, folder_id: &str) -> FolderListing {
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

/// What to call each folder on a surface, with same-label folders told apart.
///
/// ⛔ **Two folders with the same label are two folders** (F-1) — two devices
/// that each created *Photos* while apart hold two after they meet, and a host
/// MUST NOT combine them without the person's act. A list that showed both as
/// *Photos* would be a surface claiming they are one thing, so a collision
/// carries a short piece of the id, which is the only thing that distinguishes
/// them.
///
/// Presentation, not a record (F-10): nothing is stored, and the label itself is
/// never rewritten.
pub fn display_labels(folders: &[FolderEntry]) -> Vec<(String, String)> {
    const SHORT: usize = 6;
    folders
        .iter()
        .map(|folder| {
            let base = folder.label_or_id().to_string();
            let collides = folder.label.is_some()
                && folders.iter().any(|other| other.id != folder.id && other.label_or_id() == base);
            let shown = if collides {
                let short: String = folder.id.chars().take(SHORT).collect();
                format!("{base} ({short})")
            } else {
                base
            };
            (folder.id.clone(), shown)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Writing — the person's acts (F-1, F-9)
// ---------------------------------------------------------------------------

/// Create a folder: mint an id, bind the label record inside the prefix, and
/// return the id. **The person's act** (F-1).
pub async fn create_folder(dispatch: &DispatchHandle, label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("a folder needs a name".into());
    }
    let id = mint_folder_id();
    let peer_id = dispatch.local_peer_id();
    dispatch
        .put(folder_record_path(&peer_id, &id), Folder { label: label.to_string() }.to_entity()?)
        .await?;
    Ok(id)
}

/// Rename a folder — **rewrites the label and nothing else** (F-1). Every
/// attachment names the folder by its prefix, so a rename that moved the prefix
/// would break each of them: the share, the app slot, the history, the mount.
pub async fn relabel(dispatch: &DispatchHandle, folder_id: &str, label: &str) -> Result<(), String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("a folder needs a name".into());
    }
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let peer_id = dispatch.local_peer_id();
    dispatch
        .put(folder_record_path(&peer_id, folder_id), Folder { label: label.to_string() }.to_entity()?)
        .await
}

/// **Place** bytes into a folder at `rel` — a file the person added from this
/// device is *placed*, not imported (F-9).
///
/// `bound` is the record currently at that path, read by the caller: F-3 makes
/// an unchanged re-save **not a write** ([`needs_rebind`]), and this handle
/// cannot read the tree itself.
///
/// ⚠ **The ingest is not skipped when the rebind is.** F-3 governs the
/// *binding*; F-6 governs the *bytes*, and the way a record stays served is that
/// its writer supplied them. Re-ingesting bytes the store already holds is a
/// hash-keyed no-op; skipping it to save a dispatch would leave a record whose
/// bytes might never have been delivered.
pub async fn place_bytes(
    dispatch: &DispatchHandle,
    folder_id: &str,
    rel: &str,
    raw: &[u8],
    media_type: Option<String>,
    modified_at: Option<u64>,
    bound: Option<&FileRecord>,
) -> Result<FileRecord, String> {
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let rel = normalize_relative(rel)?;
    if raw.len() as u64 > MAX_OFFER_BYTES {
        return Err(file_offer::too_large_message(&rel, raw.len() as u64));
    }
    let peer_id = dispatch.local_peer_id();
    let blob = file_offer::ingest_into(dispatch, NAMESPACE, raw).await?;
    let record = FileRecord {
        content: blob.content_hash,
        size: raw.len() as u64,
        media_type,
        modified_at,
    };
    if needs_rebind(bound, &record.content) {
        dispatch.put(file_path(&peer_id, folder_id, &rel), record.to_entity()?).await?;
    }
    Ok(record)
}

/// ⭐⭐ **Read a folder somebody has shared with us** — the consumer half of
/// F-7's share, over whatever connection reaches them.
///
/// Returns the folder's files with their records. ⛔ **A refusal is a refusal**:
/// `remote_read`'s four-outcome split is kept, so *they have not shared this*
/// cannot arrive as *the folder is empty* — which is the one confusion that
/// would make a permission look like an outage.
///
/// ⚠ **It reads records, not bytes.** The bytes are a second act
/// ([`read_peer_file_bytes`]), because a folder listing must be cheap: a person opening
/// a shared folder is not asking for every file in it.
pub async fn read_peer_folder(
    dispatch: &DispatchHandle,
    peer: &str,
    folder_id: &str,
) -> Result<PeerFolderListing, crate::remote_read::RemoteReadError> {
    let root = folder_prefix(peer, folder_id);
    // ⛔⛔ **A LISTING IS IMMEDIATE CHILDREN, SO THIS WALKS — measured, not
    // assumed.** The first version read one level and asserted the folder's
    // files; the listing came back `[".folder", "notes.md", "trip"]` and the
    // nested file was simply absent. `system/tree:get` on a trailing-slash
    // resource answers the children of that prefix, and F-2 makes a file's name
    // its **whole path inside the folder** — so a one-level read silently
    // reports a folder as shallower than it is, which is the *worst* kind of
    // wrong answer about somebody else's files.
    let mut out = PeerFolderListing::default();
    // ⚠ **Bounded, because the shape is the OTHER peer's to choose.** An
    // unbounded walk over a tree somebody else authored is a denial of service
    // we commit against ourselves (`D23`'s class), so the two caps are explicit
    // and a listing that hit one **says so** rather than returning a short
    // answer that looks complete.
    let mut queue = vec![(root.clone(), 0usize)];
    while let Some((prefix, depth)) = queue.pop() {
        if depth > MAX_PEER_FOLDER_DEPTH || out.files.len() >= MAX_PEER_FOLDER_ROWS {
            out.truncated = true;
            continue;
        }
        for key in crate::remote_read::list_keys_at(dispatch, peer, &prefix).await? {
            // The listing answers a child's own segment; the path is ours to
            // build, from the prefix we asked about.
            let path = format!("{prefix}{key}");
            let Some(rel) = path.strip_prefix(&root) else { continue };
            if rel.is_empty() || rel == FOLDER_RECORD {
                continue;
            }
            // ⛔ F-8 one layer out: a row we cannot read costs that row. A
            // refusal on the *listing* is fatal (above); a single unreadable
            // record is not, and dropping the listing for it would hide every
            // readable file.
            let entity = crate::remote_read::read_entity_at(dispatch, peer, &path).await.ok().flatten();
            match entity.as_ref().map(read_record) {
                Some(Ok(Record::File(record))) => {
                    out.files.push(FolderFile { rel: rel.to_string(), record })
                }
                Some(Ok(Record::Directory)) => out.empty_directories.push(rel.to_string()),
                Some(Ok(Record::Folder(_))) | Some(Err(_)) => {
                    out.unreadable.push(rel.to_string());
                }
                // ⭐ **No entity at that exact path = an INFERRED directory**
                // (F-5), which is the common case: `trip` exists because
                // `trip/photo.bin` does. `EXTENSION-TREE` lets a path hold an
                // entity *and* have children, so a file record is queued for a
                // walk too rather than being assumed to be a leaf.
                None => {}
            }
            queue.push((format!("{path}/"), depth + 1));
        }
    }
    out.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.empty_directories.sort();
    out.unreadable.sort();
    Ok(out)
}

/// How deep a walk of **somebody else's** folder goes, and how many rows it
/// takes. Both are ours to bound: the shape is the other peer's to choose.
const MAX_PEER_FOLDER_DEPTH: usize = 16;
const MAX_PEER_FOLDER_ROWS: usize = 2_000;

/// What another peer's folder holds, as we could read it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeerFolderListing {
    pub files: Vec<FolderFile>,
    pub empty_directories: Vec<String>,
    /// Paths that hold something which is not a record of this convention (F-8).
    pub unreadable: Vec<String>,
    /// ⚠ **A cap was hit, so this listing is SHORT.** A surface must say so —
    /// a truncated listing that looks complete is a claim about another party's
    /// files that is simply false.
    pub truncated: bool,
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
pub async fn read_peer_file_bytes(
    dispatch: &DispatchHandle,
    peer: &str,
    record: &FileRecord,
) -> Result<Vec<u8>, String> {
    file_offer::pull_in(dispatch, peer, NAMESPACE, &record.content).await
}

/// The bytes of a file in one of the person's folders. Local: no peer, no
/// connection.
///
/// ⛔ See the module note on **F-6**: this serves a record's bytes from our own
/// store, which is sound only while every record under `files/` in this tree was
/// bound by us. No share this host authors takes writes.
pub async fn read_bytes(dispatch: &DispatchHandle, record: &FileRecord) -> Result<Vec<u8>, String> {
    file_offer::read_own_in(dispatch, NAMESPACE, &record.content).await
}

/// ⭐⭐⭐ **THE SYNC ROAD'S FIRST LEG, END TO END, BETWEEN TWO PEERS** — and the
/// gate that would have caught the grant being one resource short.
#[cfg(test)]
mod two_peer_tests {
    use super::*;
    use crate::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::peers::Peers;
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_762_300_000_000;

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
        let id = create_folder(&dispatch_a, "Holiday").await.expect("a folder");
        let one = place_bytes(&dispatch_a, &id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("the first file is placed");
        let two = place_bytes(&dispatch_a, &id, "trip/photo.bin", b"PHOTOBYTES", None, None, None)
            .await
            .expect("the second file is placed");

        // ── A shares it with B — the product's share, not a hand-built grant.
        let writer = owner.writer_handle_for(&pid_owner).expect("a writer");
        let share = crate::share::Share::folder(
            &pid_owner,
            &id,
            "Holiday",
            vec![crate::share::AudienceMember::direct(&pid_reader, NOW)],
            NOW,
        );
        crate::share::publish_share(&writer, &pid_owner, &share).expect("the share encodes");

        // ── …and the product's reconcile turns it into the capability entry.
        let mut sync = crate::share::ShareSync::new(&owner, &pid_owner);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..4 {
            wrote.extend(sync.sync_awaited(&owner).await);
            if !wrote.is_empty() {
                break;
            }
            crate::dispatch_handle::delay_ms(20).await;
        }
        assert!(!wrote.is_empty(), "the reconcile authored no policy entry");
        for (key, status) in &wrote {
            assert!(*status < 300, "the policy write for {key} was refused: {status}");
        }
        assert!(wrote.iter().any(|(k, _)| *k == pid_reader), "no entry for the reader: {wrote:?}");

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
        let bytes = read_peer_file_bytes(&dispatch_b, &pid_owner, &files[0].record)
            .await
            .expect("a shared file's BYTES — this is what the content namespace in the grant is for");
        assert_eq!(bytes, b"the notes");
        let bytes = read_peer_file_bytes(&dispatch_b, &pid_owner, &files[1].record).await.expect("…and the nested one");
        assert_eq!(bytes, b"PHOTOBYTES");

        // ── ⛔ And NOT a folder nobody shared: the second folder is refused,
        // which is what makes the first result evidence about the grant rather
        // than about the transport.
        let private = create_folder(&dispatch_a, "Private").await.expect("a second folder");
        place_bytes(&dispatch_a, &private, "secret.txt", b"ssh", None, None, None)
            .await
            .expect("placed");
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peers::Peers;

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
        let offer = crate::file_offer::FileOffer {
            name: "notes.md".into(),
            size: 5,
            blob: Hash::sha256_over_bytes(b"hello"),
            from: "2KPeerA".into(),
            source: None,
        };
        let foreign = crate::file_offer::manifest_entity_as(&offer, crate::file_offer::OFFER_TYPE).unwrap();
        let err = read_record(&foreign).expect_err("an offer manifest is not an app/files record");
        assert!(err.contains(crate::file_offer::OFFER_TYPE), "{err}");
        assert!(FileRecord::from_entity(&foreign).is_err(), "it decoded as a file record");

        // …and the three tags do not decode as each other.
        let folder = Folder { label: "Photos".into() }.to_entity().unwrap();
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
        for bad in ["", "a/", "/a", "a//b", "a/./b", &format!("{FOLDER_RECORD}")] {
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
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder { label: "Photos".into() }.to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "a.txt"), file_record(b"a").to_entity().unwrap());
        peers.seed_write(&pid, file_path(&pid, &id, "trip/b.txt"), file_record(b"b").to_entity().unwrap());

        let before: Vec<String> =
            peers.tree_listing(&pid, &folder_prefix(&pid, &id)).into_iter().map(|e| e.path).collect();
        assert_eq!(list_folders(&peers, &pid), vec![FolderEntry { id: id.clone(), label: Some("Photos".into()) }]);

        // The relabel, written exactly as `relabel` writes it.
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder { label: "Holiday".into() }.to_entity().unwrap());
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
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder { label: "Work".into() }.to_entity().unwrap());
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
        peers.seed_write(&pid, folder_record_path(&pid, &id), Folder { label: "Notes".into() }.to_entity().unwrap());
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
        assert_ne!(FILE_TYPE, crate::local_files::TYPE_FILE);
    }

    /// The bytes go where the person's bytes already are — which is what makes
    /// the migration a rebind rather than a byte move (`R8`).
    #[test]
    fn the_namespace_is_the_one_the_persons_bytes_are_already_in() {
        assert_eq!(NAMESPACE, crate::user_files::NAMESPACE);
        assert_ne!(NAMESPACE, crate::file_offer::NAMESPACE, "the person's files are not offers");
    }

    /// ⭐ **`place_bytes` is driven end to end on the Direct arm** — ingest,
    /// bind, read the bytes back, and the second identical save is not a write.
    #[tokio::test]
    async fn placing_a_file_binds_a_record_whose_bytes_read_back_and_a_resave_rebinds_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("the local peer is routed");

        let id = create_folder(&dispatch, "  Holiday  ").await.expect("a folder is created");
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
        assert_eq!(read_bytes(&dispatch, &record).await.unwrap(), b"the bytes");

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
