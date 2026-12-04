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
//! [`crate::domain::files::user_files`] is still the writer the Files window's *My files*
//! place reads through, and the two are both visible on purpose. A migration
//! moves a person's bytes, which `R8` governs (*"the publisher's bytes can be
//! fetched again; the person's cannot"*) — so it is its own increment with its
//! own read-back gate, and the cheap half is this one: **the records are
//! expressible before anything is migrated.**
//!
//! ## ⛔⛔ VOCABULARY — *versioning* is `EXTENSION-REVISION`; *history* is a DIFFERENT EXTENSION
//!
//! **Read this before naming anything in here, because this module got it wrong
//! once and shipped it** (2026-11-10, corrected by the operator the same day).
//! Two independent extensions, and `EXTENSION-HISTORY` §8.3 says so in as many
//! words: *"A peer can have history without versioning (local audit and undo).
//! A peer can have versioning without history (collaboration without per-write
//! audit). **They're independent extensions** sharing the emit pathway as the
//! integration point."*
//!
//! | | what it is | ops | what it is FOR |
//! |---|---|---|---|
//! | **versioning** — `EXTENSION-REVISION` | version entries: **multi-path snapshots with a parent DAG** over a *prefix* | `config` · `commit` · `log` · `fetch` · `fetch-entities` · `merge` · `pull` … (20) | keeping a folder the same on two devices — F-11, `pull`, sync |
//! | **history** — `EXTENSION-HISTORY` | a **per-path transition chain**: who, when, under what capability, grouped by `chain_id` | **`query` · `rollback`** (two) | local audit, and **undo / redo** |
//!
//! ⇒ **What this module switches on is VERSIONING** ([`enable_versioning`]).
//! `system/history` is **not installed here and is not called** — so *undo* is
//! not a thing this file provides, and [`VersioningState`] is not a claim about
//! one. ⚠ `EXTENSION-HISTORY` §8.1 is the bridge worth knowing: between two
//! version entries, history is what says *which paths changed, by whom, under
//! what authority* — so the two compose, and neither substitutes for the other.
//!
//! ⚠⚠ **And the collision is partly inherited, which is why it is written down
//! rather than just fixed.** `APP-CONVENTION-FILES` F-7 calls an
//! `auto_version` revision config *"a history"*, and F-12 calls a
//! `system/revision` `fetch` + `fetch-entities` grant *"the **history**
//! grant"* — while the extension named HISTORY is independent of both. Where
//! this file says *history* (the F-7 attachment list, and [`needs_rebind`]'s
//! note) it is **quoting the convention**, not naming the extension. Routed to
//! arch, because a host reading F-12 cannot tell which extension it must
//! install.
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
//! checked rather than believed.** A record under `files/` in this tree arrives
//! one of two ways:
//!
//! 1. [`place_bytes`], whose caller supplies the bytes;
//! 2. ⚠ **since 2026-11-11, a `pull` into a folder this peer keeps**
//!    (`crate::domain::files::folder_sync`), which binds the *owner's* records. Their bytes
//!    are held only through `file_offer::hold_from`, which fetches them **from
//!    that owner** and verifies them by reassembly before ingest, so a kept
//!    record's bytes were delivered by the party whose folder it is. A record
//!    whose bytes did not arrive stays unheld, and `folder_sync` says *not
//!    kept* instead of serving it.
//! 3. ⚠ **since 2026-11-11 (two-way), a `pull` into a folder of OUR OWN from
//!    a peer's kept copy of it** (`folder_sync::follow_back_for`). Those
//!    records were bound by **another party**, which is exactly F-6's case.
//!    What holds it: the owner follows only a copy it itself let that peer
//!    sync (its own share, read from its own tree, never the peer's claim
//!    alone), and the bytes come only through `hold_from` **from that peer**,
//!    verified by reassembly — so the party that bound a record delivered its
//!    bytes, and is one the person chose to sync with. ⇒ *Sync it with them*
//!    **is** write authority over the folder, and its copy says so.
//!
//! And **no share this host authors takes writes**: `share::policy_entries`
//! grants `fetch` / `fetch-entities`, never `put`, on a files prefix. The day
//! either of those stops being true, this paragraph is false and
//! [`read_bytes`] needs the delivery check. **The greps are `policy_entries` +
//! `ShareTarget::Prefix`, and `hold_from`'s callers**; the row that owns it is
//! `B-106`.
//!
//! ## Where the bytes live, and who may read them (`B-189`)
//!
//! **Stored** in [`NAMESPACE`] (`user-files`) on this peer. **Read by another
//! peer only through the folder**: `crate::domain::files::person_files::handler`'s `get-request` on
//! the file's own path, under the grant on that path (CONTENT §4.1–§4.2). No
//! share grants `system/content` on a folder's bytes, so the namespace is
//! storage and not an access boundary, and knowing a hash grants nothing.
//!
//! ⛔ **What this replaced, and why** (`DESIGN-2026-11-22-a-…`): `B-187` made
//! the namespace the boundary — one per folder, granted by each share — which
//! is a second authority beside the tree's grant on the folder, and LOCAL-FILES
//! v1.6 R2 §3.2 rejects it by name (*"two authorities for one fact"*). Before
//! `B-187` every folder shared one granted namespace, so a share of one folder
//! reached the bytes of all of them (`FILES` A4-2, `W-21t-1`).

use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::file_offer;
use crate::base::bytes::MAX_OFFER_BYTES;

/// The handler that serves a folder's bytes through the folder (`B-189`).
pub mod handler;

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

/// Where this peer **stores** the bytes of the person's folders (the same
/// `system/content` namespace [`crate::domain::files::user_files`] uses). Storage only: no share
/// grants it (`B-189`, module note).
pub const NAMESPACE: &str = crate::domain::files::user_files::NAMESPACE;

/// ⚠ **Where `dev` builds between `8d86338d` and `B-189` stored a folder's bytes**
/// (`user-files/{folder_id}`, `B-187`'s design, about five hours on `dev`, never
/// released). Our own reads ask it after [`NAMESPACE`] so a file placed then still
/// opens here; nothing writes or grants it. **Remove with the first release cut.**
fn b187_namespace(folder_id: &str) -> String {
    format!("{NAMESPACE}/{folder_id}")
}

/// The namespaces our own reads of `folder_id`'s bytes ask, in order.
pub fn own_namespaces(folder_id: &str) -> [String; 2] {
    [NAMESPACE.to_string(), b187_namespace(folder_id)]
}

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

/// F-1's folder record: a label, and the folder's merge rule when the person set
/// one (F-13). The id is not in it: a record carrying its own id could disagree
/// with the path it is bound at, and then a reader has two answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// What the person calls it. Any string; **never parsed as a path segment.**
    pub label: String,
    /// F-13. ⛔ `None` is the convention's default, and **only the person's act
    /// writes `Some`** — never a host restating the default (an explicit default
    /// and an absent one are two different records of one folder).
    pub merge: Option<MergeRule>,
}

impl Folder {
    pub fn labelled(label: impl Into<String>) -> Self {
        Folder { label: label.into(), merge: None }
    }

    pub fn to_entity(&self) -> Result<Entity, String> {
        let mut fields = vec![(text("label"), text(self.label.clone()))];
        if let Some(rule) = &self.merge {
            fields.push((text("merge"), rule.to_value()));
        }
        Entity::new(FOLDER_TYPE, to_ecf(&Value::Map(fields))).map_err(|e| e.to_string())
    }

    /// This record's `label` and `merge` written **over `read`, the record as it
    /// is now**: every field this host does not know is kept. A field a newer
    /// device added is that device's, and a rename or a rule change from here
    /// must not drop it. `read` that is not a folder map is replaced whole.
    pub fn over(&self, read: &Entity) -> Result<Entity, String> {
        let Ok(Value::Map(mut fields)) = body_of(read, FOLDER_TYPE) else { return self.to_entity() };
        fields.retain(|(k, _)| !matches!(k.as_text(), Some("label" | "merge")));
        fields.push((text("label"), text(self.label.clone())));
        if let Some(rule) = &self.merge {
            fields.push((text("merge"), rule.to_value()));
        }
        Entity::new(FOLDER_TYPE, to_ecf(&Value::Map(fields))).map_err(|e| e.to_string())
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
        Ok(Folder { label, merge: field(&value, "merge").and_then(MergeRule::from_value) })
    }
}

/// F-13's `app/files/merge-rule`, **kept verbatim** — a value this host does not
/// know is held, not dropped, so [`agreed_rule`] can see it and refuse to guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRule {
    /// Edit against edit: `three-way` · `keep-both` · `manual`.
    pub strategy: String,
    /// Delete against edit; absent means `preserve-on-conflict`.
    pub deletion_resolution: Option<String>,
}

/// F-13's default — **a constant of the convention, never a host's setting.**
/// ⭐ FILES DRAFT 6 (Q6 closed, arch `ROUTING-2026-11-13-h-…` §1): absent
/// `merge` means `keep-both` + `preserve-on-conflict`, so a folder on the
/// default rule never holds an open conflict. *Let me choose* is an explicit
/// `three-way` record ([`MergeRule::choose`]).
pub const DEFAULT_STRATEGY: &str = "keep-both";
/// What a pull carries when the two sides' rules DISAGREE — unchanged by DRAFT
/// 6: a collision becomes a conflict entity and neither side's rule decides.
const DISAGREE_STRATEGY: &str = "three-way";
pub const DEFAULT_DELETION: &str = "preserve-on-conflict";
/// The rule a pull carries when the two sides disagree: a collision becomes a
/// conflict entity and nothing is resolved by either side's rule.
const DISAGREE_DELETION: &str = "three-way-fallthrough";
const KNOWN_STRATEGIES: [&str; 3] = ["three-way", "keep-both", "manual"];
const KNOWN_DELETIONS: [&str; 3] = ["preserve-on-conflict", "deletion-wins", "three-way-fallthrough"];

impl MergeRule {
    #[cfg(test)]
    pub fn keep_both() -> Self {
        MergeRule { strategy: "keep-both".into(), deletion_resolution: None }
    }

    /// *Let me choose*: an edit on both sides becomes a conflict the person
    /// settles. Explicit, because since DRAFT 6 the absent rule keeps both.
    pub fn choose() -> Self {
        MergeRule { strategy: "three-way".into(), deletion_resolution: None }
    }

    fn to_value(&self) -> Value {
        let mut fields = vec![(text("strategy"), text(self.strategy.clone()))];
        if let Some(dr) = &self.deletion_resolution {
            fields.push((text("deletion_resolution"), text(dr.clone())));
        }
        Value::Map(fields)
    }

    fn from_value(value: &Value) -> Option<Self> {
        Some(MergeRule {
            strategy: field(value, "strategy")?.as_text()?.to_string(),
            deletion_resolution: field(value, "deletion_resolution").and_then(|v| v.as_text().map(str::to_string)),
        })
    }

    /// `(strategy, deletion_resolution)` with F-13's defaults filled in, so an
    /// absent rule and an explicitly written default compare equal.
    pub fn effective(rule: Option<&MergeRule>) -> (String, String) {
        match rule {
            Some(r) => (r.strategy.clone(), r.deletion_resolution.clone().unwrap_or_else(|| DEFAULT_DELETION.into())),
            None => (DEFAULT_STRATEGY.into(), DEFAULT_DELETION.into()),
        }
    }

    pub fn keeps_both(rule: Option<&MergeRule>) -> bool {
        MergeRule::effective(rule).0 == "keep-both"
    }
}

/// The path a `keep-both` copy was made beside, when `rel` is one:
/// `{path}.keep-both-{8 hex}` (`EXTENSION-REVISION` §2.3, *KeepBoth path
/// naming*: the first 8 hex of the second entity's hash). A file the person
/// happened to name that way reads as a copy too; the surface only labels it.
pub fn keep_both_original(rel: &str) -> Option<&str> {
    let (path, hex) = rel.rsplit_once(".keep-both-")?;
    (!path.is_empty() && hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(path)
}

/// ⭐ **F-13: the rule a pull of this folder carries.** Both halves, every pull,
/// the default included. The two **effective** rules equal and both known ⇒
/// that rule; otherwise `three-way` + `three-way-fallthrough`, so the round in
/// which a rule changes resolves nothing by guessing and both sides converge.
/// `theirs: None` is *their record says nothing* — the default — and the caller
/// passes [`MergeRule::effective`]-equivalent `None` for it; a record it could
/// not READ is a disagreement, which the caller says with `unread_theirs`.
pub fn agreed_rule(
    ours: Option<&MergeRule>,
    theirs: Option<&MergeRule>,
    unread_theirs: bool,
) -> entity_sdk::revision::PerCallMergeRule {
    let (a, b) = (MergeRule::effective(ours), MergeRule::effective(theirs));
    let known = |(s, d): &(String, String)| KNOWN_STRATEGIES.contains(&s.as_str()) && KNOWN_DELETIONS.contains(&d.as_str());
    let (strategy, deletion) = if !unread_theirs && a == b && known(&a) {
        a
    } else {
        (DISAGREE_STRATEGY.to_string(), DISAGREE_DELETION.to_string())
    };
    entity_sdk::revision::PerCallMergeRule { strategy: Some(strategy), deletion_resolution: Some(deletion) }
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
            .and_then(entity_local_files::types::decode_hash_record)?;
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
#[cfg_attr(not(test), allow(dead_code))] // next feature's building block; tests exercise it today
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
// The root of *My files* — one of the person's folders, and nothing more
// ---------------------------------------------------------------------------

/// Entity type of the pointer naming which folder is the root of *My files*.
/// **App tier, not the convention**: `APP-CONVENTION-FILES` has no notion of a
/// root, so which folder this host shows at the top is this host's setting —
/// the folder itself is an ordinary F-1 folder, shareable and syncable like any.
pub const ROOT_POINTER_TYPE: &str = "app/entity-browser/files-root";

/// `/{peer_id}/app/entity-browser/settings/files-root` — the pointer's path.
pub fn root_pointer_path(peer_id: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, peer_id, "files-root")
}

fn root_pointer_entity(folder_id: &str) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![(text("folder"), text(folder_id))]));
    Entity::new(ROOT_POINTER_TYPE, data).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) fn root_pointer_entity_for_test(folder_id: &str) -> Entity {
    root_pointer_entity(folder_id).unwrap()
}

/// The folder id a pointer names, or `None` for anything that is not one.
pub fn root_from_entity(entity: &Entity) -> Option<String> {
    let value = body_of(entity, ROOT_POINTER_TYPE).ok()?;
    let id = field(&value, "folder")?.as_text()?.to_string();
    (!id.is_empty()).then_some(id)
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

/// One entity from this peer's OWN tree, read awaited (`system/tree:get`, local).
pub(crate) async fn read_own_entity(dispatch: &DispatchHandle, path: &str) -> Result<Option<Entity>, String> {
    tree_get(dispatch, None, path).await.map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Writing — the person's acts (F-1, F-9)
// ---------------------------------------------------------------------------

/// Create a folder: mint an id, bind the label record inside the prefix, and
/// return the id. **The person's act** (F-1).
pub async fn create_folder(dispatch: &DispatchHandle, label: &str) -> Result<FolderCreated, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("a folder needs a name".into());
    }
    let id = mint_folder_id();
    let peer_id = dispatch.local_peer_id();

    // ⭐⭐ **The config comes BEFORE the record, and the order is the design.**
    // `folder_record_path` is INSIDE `folder_prefix` (F-1, *"so it travels with
    // the folder"*), so configuring first makes the label's own write the
    // folder's **first version**. The other order leaves `.folder` outside
    // versioning, and a `pull` would then deliver a folder with no name — the
    // defect would show up two increments away, on another device, as an
    // untitled folder.
    let versioning = enable_versioning(dispatch, &id).await;

    dispatch
        .put(folder_record_path(&peer_id, &id), Folder::labelled(label).to_entity()?)
        .await?;
    Ok(FolderCreated { id, versioning })
}

/// What [`create_folder`] made, and **whether its versioning is on** (`B-103`
/// increment 0).
///
/// ⛔ **Two fields rather than one id, because the degraded mode has to have a
/// surface.** `F1` of the Feature Doctrine: *a state with no surface is an
/// observability violation by construction.* A folder whose `revision:config`
/// was refused is a **working folder that keeps no versions** — F-12 has a name for
/// what a reader of one gets (*a live view*) — so the creation succeeds, and the
/// caller is told what it does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCreated {
    /// The folder id, as [`mint_folder_id`] minted it.
    pub id: String,
    /// Whether `auto_version` is tracking this folder's prefix.
    pub versioning: VersioningState,
}

/// Is this folder's prefix versioned? [`VersioningState::Off`] **carries the
/// reason**, never a bare flag (`F3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersioningState {
    /// ⛔⛔ **`revision:config` ACCEPTED the config — which is not the same as
    /// *versioning is on*, and the difference is `K-19` exactly.** All this variant
    /// can honestly carry is a status below 400. **Measured, by falsifying the
    /// gate:** building the very same call with `auto_version: false` still
    /// yields `On` here, because the handler accepts that config too and simply
    /// tracks nothing.
    ///
    /// ⇒ **acceptance is proven by the status; TRACKING is proven only by a
    /// version existing**, which is
    /// `versioning_tests::a_folder_made_through_the_product_is_versioned_and_a_placed_file_advances_it`'s
    /// job and not this type's. A surface that needs *is versioning really on for
    /// this folder* must ask `revision:log`, never this flag. Deliberately not
    /// verified at creation: it would cost a second dispatch per folder, and the
    /// property it would check is a standing one that a gate holds better than a
    /// one-shot read.
    On,
    /// It did not, and this is what it said. ⚠ **The folder still exists** — see
    /// [`FolderCreated`].
    Off(String),
}

impl VersioningState {
    pub fn is_on(&self) -> bool {
        matches!(self, VersioningState::On)
    }
}

/// The `name` a folder's revision config is labelled with.
///
/// ⚠ **A label, not an address.** `K-18`'s contract is that **`prefix`
/// addresses a config and `name` labels it**, and the pair has to be the same on
/// the `set` and on the `delete` or the delete resolves nothing (the round trip
/// that returned 404 before `entity-core-rust` `bb7e56a` and 400 after). So it
/// is derived from the folder id and nothing else — never from the label, which
/// a relabel moves (F-1).
pub fn versioning_config_name(folder_id: &str) -> String {
    format!("files-{folder_id}")
}

/// ⭐ **Switch on a folder's versioning** — `system/revision:config` `set` with
/// `auto_version` over `files/{id}/` (`EXTENSION-REVISION` §4.4.17, F-11).
///
/// **This is ladder step 1: the operation is the kernel's, the params builder is
/// the SDK's, and what is ours is only *when* to call it.** Nothing here is a
/// mechanism (`AGENTS.md`'s substrate-inventory rule; arch's
/// `GUIDE-APPLICATION-COMPOSITION` §0).
///
/// ⚠ **`exclude` / `exclude_types` are empty, and that is a measured decision
/// rather than a default.** The engine adopts the tracked root directly only
/// when both are empty — an empty pair is the `O(1)` fast path, and a filtered
/// config pays a **trie build per write**. `revision_probe::config_params`
/// carries the same note and the measurement behind it.
///
/// ⭐⭐ **The prefix is the fully-qualified form, which is the house data model
/// and is now also the form that works.** `K-19` was that an absolute prefix
/// canonicalized to `{peer}/…` while the matcher compared a peer-relative event
/// path, so an absolute config matched nothing: *status 200, a tracking config,
/// and no version, ever.* Fixed in `entity-core-rust` `79f333b` (verified an
/// ancestor of the tree this builds against), where one
/// `local_canonical_prefix` came to feed all five readers of the prefix.
/// ⇒ there is **one** prefix string in this system — the one `.folder` and every
/// file path are built from — and not a second spelling for the versioner.
///
/// ## Which peer carries this
///
/// **The prefix names it, so this function has no opinion.** `files/` is a
/// peer-concern domain and the config addresses `/{peer_id}/files/{id}/`, so
/// moving the person's files to a peer of their own later changes **no record,
/// no config shape and no line here** — only which peer the prefix names. The
/// cost scales with *folders that are versioned × writes to them*, never with the
/// size of the peer's tree.
pub async fn enable_versioning(dispatch: &DispatchHandle, folder_id: &str) -> VersioningState {
    if !valid_folder_id(folder_id) {
        return VersioningState::Off(format!("not a folder id: {folder_id:?}"));
    }
    let peer_id = dispatch.local_peer_id();
    let prefix = folder_prefix(&peer_id, folder_id);
    let params = entity_sdk::revision::build_config_params(
        versioning_config_name(folder_id),
        "set",
        Some(entity_sdk::revision::RevisionConfigInput {
            prefix: prefix.clone(),
            auto_version: true,
            merge_order: None,
            oscillation_depth: None,
            exclude: Vec::new(),
            exclude_types: Vec::new(),
            checkout_under_auto_version: None,
        }),
        None,
    );
    match dispatch
        .execute("system/revision".into(), "config".into(), params, Default::default())
        .await
    {
        // ⚠ **A status is checked, not just an `Ok`.** A dispatch that reaches
        // the handler and is refused returns `Ok` with a 4xx, and treating that
        // as success is exactly how `K-19` hid for weeks.
        Ok(result) if result.status < 400 => VersioningState::On,
        Ok(result) => VersioningState::Off(format!("the peer refused it (status {})", result.status)),
        Err(e) => VersioningState::Off(e),
    }
}

/// ⭐⭐⭐ **What a `pull` did, in the only vocabulary a person's surface should
/// carry** — `B-121`'s ruling: REVISION is our **sync engine**, not a
/// version-control product, so nothing here exposes a version, a head or a DAG.
/// The person's question is *are my files the same on both devices*, and the
/// answer is one of these four.
///
/// ⚠ **`changed` and `removed` count PATHS the merge rebound, never versions.**
/// A version count would be the engine's business and would also be a lie as a
/// measure of work: `EXTENSION-REVISION` §3 lets a covering config produce
/// intermediate entries that were never stable tree states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullOutcome {
    /// The other device's work is now in this device's folder.
    ///
    /// `status` is the handler's own `merge-result.status` kept **verbatim**
    /// (`fast_forward` · `merged` · `merged_with_conflicts`), because a
    /// diagnostic surface and a log need what the engine actually did and we
    /// cannot re-derive it from the counts.
    Merged { status: String, changed: u64, removed: u64, conflicts: Vec<String> },
    /// Nothing came over, **and that is the correct answer** — the two devices
    /// are already the same (`already_in_sync`), or this one is ahead
    /// (`already_ahead`). ⛔ Not an error, and not a failure state in any
    /// surface: *nothing to do* is what success looks like most of the time.
    NothingToBringOver { status: String },
    /// The other device has no such folder — `remote_empty`, which the handler
    /// answers **`200`** and not as an error (their `-10-d` §2.1). Distinct from
    /// [`PullOutcome::Refused`] on purpose: *they have not got it* and *they
    /// would not give it to us* are different things to tell a person.
    RemoteEmpty,
    /// It did not run, and this carries why (`F3` — a failure names its reason).
    Refused(String),
    /// ⭐ **Not asked, on purpose**: the other device has conflicts open on this
    /// folder ([`crate::domain::share::Share::unsettled`]), so its head holds
    /// placeholders and taking it would overwrite our work with an answer nobody
    /// gave (`B-136` §3). Neither a failure nor *current*.
    Held(String),
}

impl PullOutcome {
    /// Did both devices edit the same file? The merge kept both sides' work and
    /// these are the paths a person has to look at.
    #[cfg_attr(not(test), allow(dead_code))] // next feature's building block; tests exercise it today
    pub fn conflicts(&self) -> &[String] {
        match self {
            PullOutcome::Merged { conflicts, .. } => conflicts,
            _ => &[],
        }
    }
}

/// ⭐⭐⭐ **Bring a folder current from another device** — `system/revision:pull`
/// (`EXTENSION-REVISION` §4.4.8), which is `APP-CONVENTION-FILES` **F-11**'s
/// on-demand leg.
///
/// **Ladder step 1 again: the operation is the kernel's, the params builder is
/// the SDK's, and what is ours is only *which two prefixes* and *when*.**
///
/// ## ⛔ Why this is the only road, so a later session does not go looking again
///
/// F-11 and arch's composition guide both describe `pull` as *"`fetch`, then
/// `fetch-entities`, then `merge`"*, which reads as three dispatches this
/// function could make itself. **It is not.** Between the two fetches
/// `handle_pull` ingests `envelope.included` straight into the **local content
/// store**, then runs `collect_missing_pull_hashes` — a recursive trie-closure
/// walk over that store — re-issuing `fetch-entities` for up to
/// `PULL_MAX_ROUNDS = 32` rounds. That is L0 store access plus the pull
/// algorithm; reimplementing it here would hand the cohort a second
/// implementation of convergence written by a UI seat (`A-140`, routed).
///
/// ## ⭐⭐ Why `remote_prefix` is ALWAYS sent, and never `None`
///
/// The SDK documents it as naming the counterpart's subtree *"when it differs
/// from `prefix`"*. **Here it always differs**, because our tree paths are fully
/// qualified — `/{peer_id}/files/{id}/` — so the two prefixes carry different
/// peer-ids even when the folder id is identical on both devices. ⇒ the
/// optionality in that signature never applies to this product, and a pull that
/// omitted it would address **our own** prefix on the remote and find nothing.
/// This is `K-26`'s whole reason: before `entity-core-rust` `d6db171` the SDK's
/// only params builder (`build_fetch_params`) could express neither `remote` nor
/// `remote_prefix`, so no consumer of this SDK could name the peer to pull from.
///
/// ## Which peer dispatches it
///
/// **This one** — `pull` runs at the **follower** and reaches out, so the
/// granter never dispatches it and no grant of ours can cover it. What the
/// *serving* side must grant is `system/revision` `fetch` + `fetch-entities` on
/// the folder's prefix, which is exactly what `Share::with_versions(true)`
/// derives (F-12, built).
///
/// ⚠ **What this brings is the folder's RECORDS, not its BYTES.** The version
/// DAG covers the bindings under the prefix; a file's bytes live in the content
/// namespace and are fetched by hash. See
/// `two_peer_tests::a_folder_pulled_from_another_device_arrives_with_its_files`,
/// which measures exactly where that line falls.
#[cfg_attr(not(test), allow(dead_code))] // next feature's building block; tests exercise it today
pub async fn pull_folder(
    dispatch: &DispatchHandle,
    remote_peer_id: &str,
    remote_folder_id: &str,
    local_folder_id: &str,
    rule: &entity_sdk::revision::PerCallMergeRule,
) -> PullOutcome {
    if remote_peer_id.trim().is_empty() {
        return PullOutcome::Refused("no device to pull from".into());
    }
    if !valid_folder_id(remote_folder_id) {
        return PullOutcome::Refused(format!("not a folder id: {remote_folder_id:?}"));
    }
    if !valid_folder_id(local_folder_id) {
        return PullOutcome::Refused(format!("not a folder id: {local_folder_id:?}"));
    }
    let peer_id = dispatch.local_peer_id();
    if remote_peer_id == peer_id {
        return PullOutcome::Refused("a device cannot pull from itself".into());
    }
    // ⛔ **History depth, and where to stop** (found 2026-11-13, 1000-file gate):
    // `revision:fetch` returns 50 versions by default, and under auto_version a
    // version is one write — so after 100 edits on the other device the common
    // ancestor was out of reach, the merge had no base, and EVERY changed file
    // came back a conflict (B had edited none). `since` = our head stops the walk
    // where our history joins theirs (the common case: nothing, or only their
    // edits, since the last pull); the depth bounds the walk when it does not.
    let since = folder_head_hash(dispatch, local_folder_id).await;
    // F-13: both halves on every pull, the default included ([`agreed_rule`]).
    let params = entity_sdk::revision::build_pull_params_with_rule(
        folder_prefix(&peer_id, local_folder_id),
        remote_peer_id.to_string(),
        Some(folder_prefix(remote_peer_id, remote_folder_id)),
        Some(PULL_HISTORY_DEPTH),
        since,
        rule,
    );
    // K-35: the apply runs with this folder's auto-version suspended, then one
    // version records where it landed ([`PullVersioning`]).
    let suspended = PullVersioning::suspend(dispatch, local_folder_id).await;
    let dispatched = dispatch
        .execute("system/revision".into(), "pull".into(), params, Default::default())
        .await;
    if let Some(suspended) = suspended {
        suspended.resume(dispatch).await;
    }
    let result = match dispatched {
        // ⚠ **The status is checked, not just the `Ok`** — a dispatch that
        // reaches the handler and is refused comes back `Ok` with a 4xx, and
        // treating that as success is `K-19`'s shape and increment 0's lesson
        // (*a status proves acceptance, never effect*).
        Ok(result) if result.status < 400 => result,
        // ⚠ **The handler's own code and message are carried, not just the
        // status** (`F3`). A bare *"status 502"* is unactionable: `502` here is
        // `remote_fetch_failed`, which covers *no route*, *the grant refused the
        // inner fetch* and *the remote has no such prefix* — three different
        // things to tell a person, and the message is the only place they are
        // distinguishable.
        //
        // ⭐ **And the INNER code now arrives too** — our `-11-a` §6.1 reported a
        // `502 remote_fetch_failed … status=403 ` whose code was blank, and the
        // cause was that `core/peer`'s `connection.rs` built every sub-dispatch
        // refusal as type `compute/error` while `decode_error_entity` reads only
        // `system/protocol/error`. Fixed at `entity-core-rust` `6aaae7e`: eight
        // refusal sites now go through the shared `entity_handler::error_entity`.
        // ⇒ the `(None, None)` arm below is no longer the one a capability
        // refusal lands in; it is a real fallback again rather than the common
        // case. ⚠ It stays — a handler is not obliged to attach an error entity,
        // and a surface that assumed one would render *"refused: "*.
        Ok(result) => {
            let (code, message) = match entity_handler::decode_error_entity(&result.result) {
                Some((code, message)) => (code, message),
                None => (None, None),
            };
            return PullOutcome::Refused(match (code, message) {
                (Some(code), Some(message)) => {
                    format!("status {} {code}: {message}", result.status)
                }
                (Some(code), None) => format!("status {} {code}", result.status),
                (None, Some(message)) => format!("status {}: {message}", result.status),
                (None, None) => format!("the other device refused it (status {})", result.status),
            });
        }
        Err(e) => return PullOutcome::Refused(e),
    };
    let merge = match entity_sdk::revision::decode_merge_result(&result.result) {
        Ok(merge) => merge,
        Err(e) => {
            return PullOutcome::Refused(format!("the pull ran and its result did not decode: {e}"))
        }
    };
    match merge.status.as_str() {
        "remote_empty" => PullOutcome::RemoteEmpty,
        "already_in_sync" | "already_ahead" => {
            PullOutcome::NothingToBringOver { status: merge.status }
        }
        _ => PullOutcome::Merged {
            status: merge.status,
            changed: merge.merged_count,
            removed: merge.deleted_count,
            conflicts: merge.conflicts,
        },
    }
}

/// ⭐ **A pull applies with the folder's auto-version SUSPENDED, then commits
/// once** — `K-35`, the operator's ruling 2026-11-13: *a delay is acceptable, a
/// freeze is not.*
///
/// `EXTENSION-REVISION`'s merge advances head to V_merge and then writes the N
/// merged paths one by one; under `auto_version` every write mints an
/// intermediate whose §6.1 carry-forward compares the partial tree with V_merge.
/// That is Θ(N) per write — a 1000-file pull froze a Direct tab ~20 s — **and
/// each intermediate binds the not-yet-applied paths to the deletion marker**
/// (measured: `folder_sync::two_peer_tests::pull_intermediates_assert_deletions_probe`).
///
/// ⭐ **The spec names this workaround itself** (§4.4.4, *"disable auto-version
/// for the prefix during the merge (and re-enable after)"*), so this is a
/// composition of `revision:config` and `revision:commit`, not a mechanism. The
/// commit after re-enabling captures anything written while the pull ran and
/// dedups to V_merge when nothing was. Arch's ruling on the merge order itself
/// is still owed (`K-35`); when it lands this goes.
///
/// ⚠ **Only a folder with a revision config is touched**, and the config is
/// rewritten with every other field as read. A tab that dies between the two
/// halves leaves the folder unversioned until its next pull, which resumes it —
/// every pulled folder is pulled again within one `KeptSync` tick.
pub(crate) struct PullVersioning {
    folder_id: String,
    config: entity_revision::engine::RevisionConfig,
}

impl PullVersioning {
    pub(crate) async fn suspend(dispatch: &DispatchHandle, folder_id: &str) -> Option<Self> {
        let me = dispatch.local_peer_id();
        let ph = entity_revision::prefix_hash(&folder_prefix(&me, folder_id));
        let entity = read_own_entity(dispatch, &format!("/{me}/system/revision/{ph}/config")).await.ok().flatten()?;
        // ⚠ **Not gated on `auto_version` being on.** A pull abandoned between
        // the two halves (a dropped tab, [`crate::domain::files::folder_sync`]'s give-up) leaves
        // it OFF, and a gate here would read that as the person's choice and never
        // resume it. Nothing in the product switches a folder's versioning off, so
        // a folder with a config is a versioned folder: every pull ends with it on.
        let config = entity_revision::engine::decode_revision_config(&entity.data)?;
        let this = PullVersioning { folder_id: folder_id.to_string(), config };
        match this.set(dispatch, false).await {
            Ok(()) => Some(this),
            Err(e) => {
                tracing::warn!(folder_id, %e, "folder-sync: could not suspend versioning for the pull; pulling with it on");
                None
            }
        }
    }

    pub(crate) async fn resume(self, dispatch: &DispatchHandle) {
        if let Err(e) = self.set(dispatch, true).await {
            tracing::warn!(folder_id = %self.folder_id, %e, "folder-sync: versioning NOT resumed after the pull; the next pull retries");
            return;
        }
        let params = entity_sdk::revision::build_prefix_params("system/revision/commit-params", self.config.prefix.clone());
        match dispatch.execute("system/revision".into(), "commit".into(), params, Default::default()).await {
            Ok(r) if r.status < 400 => {}
            Ok(r) => tracing::warn!(folder_id = %self.folder_id, status = r.status, "folder-sync: the post-pull commit was refused"),
            Err(e) => tracing::warn!(folder_id = %self.folder_id, %e, "folder-sync: the post-pull commit did not run"),
        }
    }

    async fn set(&self, dispatch: &DispatchHandle, on: bool) -> Result<(), String> {
        let c = &self.config;
        let params = entity_sdk::revision::build_config_params(
            versioning_config_name(&self.folder_id),
            "set",
            Some(entity_sdk::revision::RevisionConfigInput {
                prefix: c.prefix.clone(),
                auto_version: on,
                merge_order: Some(c.merge_order.clone()),
                oscillation_depth: c.oscillation_depth,
                exclude: c.exclude.clone(),
                exclude_types: c.exclude_types.clone(),
                checkout_under_auto_version: Some(c.checkout_under_auto_version.clone()),
            }),
            None,
        );
        match dispatch.execute("system/revision".into(), "config".into(), params, Default::default()).await {
            Ok(r) if r.status < 400 => Ok(()),
            Ok(r) => Err(format!("status {}", r.status)),
            Err(e) => Err(e),
        }
    }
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
    written(crate::adapters::entity::peers::rewrite_awaited(dispatch.writer(), path, derive).await)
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
    written(crate::adapters::entity::peers::rewrite_awaited(dispatch.writer(), path, derive).await)
}

/// A person's act on the folder record, as its outcome: written, or already so.
fn written(outcome: crate::adapters::entity::peers::Rewrite) -> Result<(), String> {
    use crate::adapters::entity::peers::Rewrite;
    match outcome {
        Rewrite::Wrote | Rewrite::Left | Rewrite::Sent => Ok(()),
        Rewrite::NotYet | Rewrite::Refused => Err("the folder record could not be written".into()),
    }
}

/// **Place** bytes into a folder at `rel` — a file the person added from this
/// device is *placed*, not imported (F-9).
///
/// `bound` is the record currently at that path, read by the caller: F-3 makes
/// an unchanged re-save **not a write** ([`needs_rebind`]). ⛔ Read it awaited
/// ([`read_own_entity`]) just before this call, never earlier: a record read
/// when a job was queued said *unchanged* for a file deleted since (`B-184`).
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
    let read = |start: u64, end: u64| std::future::ready(Ok(raw[start as usize..end as usize].to_vec()));
    place_stream(dispatch, folder_id, rel, raw.len() as u64, read, media_type, modified_at, bound).await
}

/// [`place_bytes`] for a file of `size` bytes read a piece at a time through
/// `read(start, end)` ([`file_offer::ingest_stream`]): a file the tab never
/// holds whole (`B-153` P3).
#[allow(clippy::too_many_arguments)]
pub async fn place_stream<F, R>(
    dispatch: &DispatchHandle,
    folder_id: &str,
    rel: &str,
    size: u64,
    read: F,
    media_type: Option<String>,
    modified_at: Option<u64>,
    bound: Option<&FileRecord>,
) -> Result<FileRecord, String>
where
    F: FnMut(u64, u64) -> R,
    R: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    if !valid_folder_id(folder_id) {
        return Err(format!("not a folder id: {folder_id:?}"));
    }
    let rel = normalize_relative(rel)?;
    if size > MAX_OFFER_BYTES {
        return Err(file_offer::too_large_message(&rel, size));
    }
    let peer_id = dispatch.local_peer_id();
    let blob = file_offer::ingest_stream(dispatch, NAMESPACE, size, read).await?;
    let record = FileRecord {
        content: blob.content_hash,
        size,
        media_type,
        modified_at,
    };
    if needs_rebind(bound, &record.content) {
        dispatch.put(file_path(&peer_id, folder_id, &rel), record.to_entity()?).await?;
        // The head read is a dispatch; pay it only when someone is tracing.
        if tracing::enabled!(tracing::Level::DEBUG) {
            tracing::debug!(
                folder_id, %rel, size = record.size, head = ?folder_head(dispatch, folder_id).await, at_ms = now_ms(),
                "files: placed"
            );
        }
    }
    Ok(record)
}

/// The version this peer's copy of a folder is at — `…/system/revision/{ph}/head`
/// (`EXTENSION-REVISION` §3.1), short. A diagnostic: which version a write or a
/// pull left the folder at is the first fact a sync that lost an edit has to
/// answer, and it is otherwise invisible from the window.
/// How many of the other device's versions one pull may walk back to find where
/// the two histories meet (`revision:fetch`'s default is 50). One version is
/// one write under auto_version, so this is *edits between two syncs*; each
/// costs ~1.2 KB on the wire (a version entry and its 32-way root node), and
/// `since` keeps the ordinary pull far below it.
const PULL_HISTORY_DEPTH: usize = 1000;

/// The folder's head version hash, in full ([`folder_head`] is its log form).
async fn folder_head_hash(dispatch: &DispatchHandle, folder_id: &str) -> Option<entity_hash::Hash> {
    let me = dispatch.local_peer_id();
    let ph = entity_revision::prefix_hash(&folder_prefix(&me, folder_id));
    read_own_entity(dispatch, &format!("/{me}/system/revision/{ph}/head")).await.ok().flatten().map(|e| e.content_hash)
}

pub(crate) async fn folder_head(dispatch: &DispatchHandle, folder_id: &str) -> Option<String> {
    let me = dispatch.local_peer_id();
    let ph = entity_revision::prefix_hash(&folder_prefix(&me, folder_id));
    let entity = read_own_entity(dispatch, &format!("/{me}/system/revision/{ph}/head")).await.ok().flatten()?;
    Some(entity.content_hash.to_hex().chars().take(16).collect())
}

/// Wall-clock milliseconds, for ordering two peers' logs; 0 off the browser.
pub(crate) fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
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
) -> Result<PeerFolderListing, crate::adapters::entity::remote_read::RemoteReadError> {
    walk_folder(dispatch, Some(peer), folder_id).await
}

/// [`read_peer_folder`] over **this** peer's own tree, awaited — for a spawned
/// job that holds a dispatch handle and no `Peers` (`folder_sync`'s byte pass).
/// A local dispatch, not `entity://{self}/…`, for [`read_own_entity`]'s reason.
pub async fn read_own_folder(
    dispatch: &DispatchHandle,
    folder_id: &str,
) -> Result<PeerFolderListing, crate::adapters::entity::remote_read::RemoteReadError> {
    walk_folder(dispatch, None, folder_id).await
}

/// One `system/tree:get` — at `peer`, or locally for `None`.
async fn tree_get(
    dispatch: &DispatchHandle,
    peer: Option<&str>,
    path: &str,
) -> Result<Option<Entity>, crate::adapters::entity::remote_read::RemoteReadError> {
    use crate::adapters::entity::remote_read::{classify, empty_params, resource_opts, ReadOutcome, RemoteReadError};
    let Some(peer) = peer else {
        let result = dispatch
            .execute("system/tree".to_string(), "get".to_string(), empty_params(), resource_opts(path))
            .await
            .map_err(|detail| RemoteReadError::Unreachable { detail })?;
        return match classify(result.status, path) {
            ReadOutcome::Served => Ok(Some(result.result)),
            ReadOutcome::Absent => Ok(None),
            ReadOutcome::Refused(e) => Err(e),
        };
    };
    crate::adapters::entity::remote_read::read_entity_at(dispatch, peer, path).await
}

pub(crate) async fn list_keys(
    dispatch: &DispatchHandle,
    peer: Option<&str>,
    prefix: &str,
) -> Result<Vec<String>, crate::adapters::entity::remote_read::RemoteReadError> {
    match peer {
        Some(peer) => crate::adapters::entity::remote_read::list_keys_at(dispatch, peer, prefix).await,
        None => {
            use crate::adapters::entity::remote_read::{classify, empty_params, resource_opts, ReadOutcome, RemoteReadError};
            let result = dispatch
                .execute("system/tree".to_string(), "get".to_string(), empty_params(), resource_opts(prefix))
                .await
                .map_err(|detail| RemoteReadError::Unreachable { detail })?;
            match classify(result.status, prefix) {
                ReadOutcome::Served => crate::adapters::entity::remote_read::listing_keys(&result.result, prefix),
                ReadOutcome::Absent => Ok(Vec::new()),
                ReadOutcome::Refused(e) => Err(e),
            }
        }
    }
}

async fn walk_folder(
    dispatch: &DispatchHandle,
    peer: Option<&str>,
    folder_id: &str,
) -> Result<PeerFolderListing, crate::adapters::entity::remote_read::RemoteReadError> {
    let owner = peer.map(str::to_string).unwrap_or_else(|| dispatch.local_peer_id());
    let root = folder_prefix(&owner, folder_id);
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
        for key in list_keys(dispatch, peer, &prefix).await? {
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
            let entity = tree_get(dispatch, peer, &path).await.ok().flatten();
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

/// A folder another peer has shared with us, as **their share record** names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFolder {
    /// Whose folder it is — the namespace the record was read from, never a
    /// field in its body (`decode_share`'s rule).
    pub owner: String,
    pub folder_id: String,
    /// The share's title, which [`crate::domain::share::Share::folder`] sets to the
    /// folder's label. What the person who shared it calls it.
    pub label: String,
    /// Does the share carry the folder's versions (F-12)?
    pub versions: bool,
    /// The sharer's claim that this is its kept copy of somebody's folder
    /// ([`crate::domain::share::Share::copy_of`]). A claim, never a fact on its own.
    pub copy_of: Option<crate::domain::share::CopyOf>,
    /// The sharer has conflicts open on it ([`crate::domain::share::Share::unsettled`]).
    pub unsettled: bool,
}

/// ⭐ **Which of `owner`'s folders are shared with `me`** — discovered through
/// the share records themselves, which is what a folder share's grant already
/// covers: the shares prefix to list, and the one manifest that names us
/// ([`crate::domain::share::Share::grants`]). No second grant, no announcement.
///
/// ⛔ **The listing's refusal is fatal; a record's is not.** Every other
/// share `owner` has published is listed to us too, and its manifest is
/// refused — that is the grant working, so a refused row is skipped rather
/// than reported. Only a record that both reads and **names `me` in its
/// audience** counts: being able to read it is the grant's fact, being named
/// in it is the person's.
pub async fn folders_shared_with(
    dispatch: &DispatchHandle,
    owner: &str,
    me: &str,
) -> Result<Vec<SharedFolder>, crate::adapters::entity::remote_read::RemoteReadError> {
    let prefix = crate::app_paths::shares_prefix(crate::app_paths::APP_ID, owner);
    let domain = domain_prefix(owner);
    let mut out = Vec::new();
    for key in crate::adapters::entity::remote_read::list_keys_at(dispatch, owner, &prefix).await? {
        if key.is_empty() || key.contains('/') {
            continue;
        }
        let path = format!("{prefix}{key}");
        let Ok(Some(entity)) = crate::adapters::entity::remote_read::read_entity_at(dispatch, owner, &path).await else {
            continue;
        };
        let Ok(share) = crate::domain::share::decode_share(&entity, owner) else { continue };
        let crate::domain::share::ShareTarget::Prefix(p) = &share.target else { continue };
        let Some(folder_id) = p.strip_prefix(&domain).and_then(|rest| rest.strip_suffix('/')) else {
            continue;
        };
        if !valid_folder_id(folder_id) || !share.grantees().contains(&me) {
            continue;
        }
        out.push(SharedFolder {
            owner: owner.to_string(),
            folder_id: folder_id.to_string(),
            label: share.title.clone(),
            versions: share.versions,
            copy_of: share.copy_of.clone(),
            unsettled: share.unsettled,
        });
    }
    out.sort_by(|a, b| a.label.cmp(&b.label).then(a.folder_id.cmp(&b.folder_id)));
    Ok(out)
}

/// [`folders_shared_with`], then **one `connect:renew` and one more ask** — so
/// a folder `owner` shared after we connected is found without the person
/// reconnecting (`B-104`; core §4.4).
///
/// `renew` is awaited after a refused listing AND after a granted one (the
/// note in the body says why the second cannot be skipped). A renew that fails
/// (not connected, an endpoint with no slot) leaves the **original** answer
/// standing — the refusal, or what the first ask listed: the person is told
/// what the peer said, not why our retry could not run.
pub async fn folders_shared_with_renewing<R>(
    dispatch: &DispatchHandle,
    owner: &str,
    me: &str,
    renew: R,
) -> Result<Vec<SharedFolder>, crate::adapters::entity::remote_read::RemoteReadError>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    // ⛔ **A GRANTED listing renews too** (B-132). Every share grants the
    // shares prefix, so once `owner` has ANY share our handshake covers — a
    // public feed, a file offer, an earlier folder — the listing succeeds, and
    // the kernel lists only the records our grant covers: a folder shared after
    // we connected is simply ABSENT, never refused. Absence after a granted
    // listing cannot be told from *nothing new is shared*, so the only read
    // that finds it renews once regardless. The cost: one renew per call — one
    // per peer per `folder_sync` tick, plus each Shared-with-me load.
    match folders_shared_with(dispatch, owner, me).await {
        Ok(found) => match renew.await {
            Ok(_) => folders_shared_with(dispatch, owner, me).await,
            Err(why) => {
                tracing::debug!(owner, %why, "shared-with-me: renew did not run; keeping what was read");
                Ok(found)
            }
        },
        Err(refused @ crate::adapters::entity::remote_read::RemoteReadError::NotShared { .. }) => match renew.await {
            Ok(_) => folders_shared_with(dispatch, owner, me).await,
            Err(why) => {
                tracing::debug!(owner, %why, "shared-with-me: renew did not run; keeping the refusal");
                Err(refused)
            }
        },
        Err(other) => Err(other),
    }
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
///
/// ⭐ **Read through the folder** (`B-189`): `get-request` on the file's own
/// path at the owner's `crate::domain::files::person_files::handler`, so the grant on the path is the
/// whole of the authority. `folder_id` and `rel` are **the owner's**; the
/// record must still be what is bound there, or the owner answers `409`.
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

/// The bytes of a file in one of the person's folders. Local: no peer, no
/// connection.
///
/// ⛔ See the module note on **F-6**: this serves a record's bytes from our own
/// store, which is sound only while every record under `files/` in this tree was
/// bound by us. No share this host authors takes writes.
pub async fn read_bytes(dispatch: &DispatchHandle, folder_id: &str, record: &FileRecord) -> Result<Vec<u8>, String> {
    read_blob(dispatch, folder_id, &record.content).await
}

/// [`read_bytes`] by the blob hash alone — for a caller that carries the
/// pointer and not the record (an export plan).
pub async fn read_blob(dispatch: &DispatchHandle, folder_id: &str, blob: &Hash) -> Result<Vec<u8>, String> {
    let [first, then] = own_namespaces(folder_id);
    match file_offer::read_own_in(dispatch, &first, blob).await {
        Ok(bytes) => Ok(bytes),
        Err(why) => file_offer::read_own_in(dispatch, &then, blob).await.map_err(|_| why),
    }
}

/// Bytes `start..end` of a file in one of the person's folders, reading only the
/// chunks that cover them ([`file_offer::read_range_in`]); `known` carries the
/// chunk lengths learned between reads of the same file. Returns the bytes and
/// the file's size. Local, as [`read_bytes`].
pub async fn read_range(
    dispatch: &DispatchHandle,
    folder_id: &str,
    record: &FileRecord,
    start: u64,
    end: u64,
    known: &mut file_offer::ChunkLengths,
) -> Result<(Vec<u8>, u64), String> {
    let [first, then] = own_namespaces(folder_id);
    match file_offer::read_range_in(dispatch, &first, &record.content, start, end, known).await {
        Ok(read) => Ok(read),
        Err(why) => file_offer::read_range_in(dispatch, &then, &record.content, start, end, known).await.map_err(|_| why),
    }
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
            assert_eq!(share.versions, with_versions);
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
        // there names other bytes, so the handler answers `409`.
        let mine_path = file_path(&pid_owner, &id, "notes.md");
        let leaked = file_offer::pull_file(&dispatch_b, &pid_owner, &mine_path, &secret.content).await;
        assert!(matches!(&leaked, Err(e) if e.contains("status 409")), "another folder's blob through a shared path: {leaked:?}");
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
        assert_eq!(asked.status, 400, "a hash outside the record's blob was served");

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
                copy_of: None,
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
