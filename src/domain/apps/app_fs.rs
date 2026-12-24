//! `app_fs` — **the person's files, across the app boundary** (`x-fs`), host
//! side, pure half (`B-56`).
//!
//! The contract is entity-apps' `docs/HOST-FILES.md` (normative, written from
//! their reference host's code; it wins over their `CONTRACT.md` §1–§3). Section
//! numbers below (`§2`, `§9` …) are that file's. This module holds every rule
//! that can be decided without a browser — addressing, grants, listings,
//! versions, `expect`, and the change list a watch sends — and
//! `dom::app_fs` turns messages into calls against it.
//!
//! ## Where `x-fs` lands: on the person's FOLDERS, behind a GRANT
//!
//! Our `REVIEW-2026-11-02-a` §3, and it is why this is cheap now: an app reads
//! and writes **`files/{id}/`** through [`crate::domain::files::person_files`], so a file an app
//! saves is an ordinary file of an ordinary folder — **shared, synced and kept
//! by exactly the code that does it for a file the person dropped in.** Nothing
//! here knows about sync; a save into a kept folder simply travels.
//!
//! - **A grant** ([`Grant`]) is *this app may read (or read and write) this
//!   folder, or this one file in it*: one record per handle, in this profile's
//!   tree, keyed by the app's state key (`{id}-{h}`, R12) so it **outlives the
//!   session** (§3) and dies with nothing but the app's own record.
//! - **A handle is a lookup, never a path** (§2): the app never learns a folder
//!   id, a peer id or a tree path.
//! - **A version is the blob's content hash** (§9): two reads that report the
//!   same version report the same bytes, across removal and re-creation, for
//!   free — the property the reference host had to retrofit.
//!
//! ## What is not built yet, and how each one is refused
//!
//! | verb | today |
//! |---|---|
//! | `x-fs-move` rename-in-place (`name`, no `to`) | `bad-path` — MAY (§4); the app says to rename it in the host's window |
//! | `x-fs-blob-get` | `unavailable` — optional (§4); the app reads ranges |
//! | Open with (`x-opens`, `init.open`, `x-fs-open`) | built (§8, B-132): [`candidates`], [`grant_for`], [`open_request_path`] |
//!
//! A refusal is always an answer (§1: *every verb a host receives MUST be
//! answered*). `media` is the record's **declared** type, else
//! `application/octet-stream` — content sniffing (§4 SHOULD) is a W, not an F.

use std::collections::BTreeMap;

use entity_ecf::{integer, text, to_ecf, Value};
use entity_entity::Entity;

use crate::domain::files::person_files::{FileRecord, FolderListing};

/// What the player knows about an app that declared `x-fs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsSource {
    /// R12's `{id}-{h}` — what grants are filed under ([`grants_prefix`]).
    pub app_key: String,
    /// The app's name, for the picker's sentences.
    pub app_name: String,
}

/// The `init` key the host answers under — with an **object** (§1: `true` echoed back reads as
/// *absent*). The catalog key an app sets to `true` is the same word, and is
/// [`crate::domain::apps::format::FS_MANIFEST_KEY`]: the catalog codec reads it, and this host is built on
/// `apps`, so the key lives on that side.
pub const INIT_KEY: &str = "x-fs";

pub const MSG_PICK: &str = "x-fs-pick";
pub const MSG_PICKED: &str = "x-fs-picked";
/// §8: Open with, to an app that is already running.
pub const MSG_OPEN: &str = "x-fs-open";
pub const MSG_LIST: &str = "x-fs-list";
pub const MSG_LISTING: &str = "x-fs-listing";
pub const MSG_STAT: &str = "x-fs-stat";
pub const MSG_INFO: &str = "x-fs-info";
pub const MSG_READ: &str = "x-fs-read";
pub const MSG_DATA: &str = "x-fs-data";
pub const MSG_BLOB_GET: &str = "x-fs-blob-get";
pub const MSG_BLOB: &str = "x-fs-blob";
pub const MSG_WRITE: &str = "x-fs-write";
pub const MSG_WRITTEN: &str = "x-fs-written";
pub const MSG_MKDIR: &str = "x-fs-mkdir";
pub const MSG_MOVE: &str = "x-fs-move";
pub const MSG_REMOVE: &str = "x-fs-remove";
pub const MSG_WATCH: &str = "x-fs-watch";
pub const MSG_UNWATCH: &str = "x-fs-unwatch";
pub const MSG_DONE: &str = "x-fs-done";
pub const MSG_CHANGED: &str = "x-fs-changed";

/// The reply each request is answered under — **a refusal travels under the
/// same name** (§4), so this is also where a refusal goes. `None`: not ours.
pub fn reply_type(request: &str) -> Option<&'static str> {
    Some(match request {
        MSG_PICK => MSG_PICKED,
        MSG_LIST => MSG_LISTING,
        MSG_STAT => MSG_INFO,
        MSG_READ => MSG_DATA,
        MSG_BLOB_GET => MSG_BLOB,
        MSG_WRITE => MSG_WRITTEN,
        MSG_MKDIR | MSG_MOVE | MSG_REMOVE | MSG_WATCH | MSG_UNWATCH => MSG_DONE,
        _ => return None,
    })
}


/// Largest whole-file read (§4 `too-large`); ranges always work. The reference
/// host's number, so an app tuned against it meets the same edge here.
pub const MAX_WHOLE_READ: u64 = 64 * 1024 * 1024;

// ---------------------------------------------------------------------------
// §10 — the closed set of refusals
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    NotGranted,
    NotFound,
    /// Carries what is there now — `None` for nothing (§9 MUST).
    Conflict(Option<String>),
    TooLarge,
    Quota,
    ReadOnly,
    IsFolder,
    NotFolder,
    Exists,
    Cancelled,
    /// The host cannot: a verb not built, an internal failure. The detail is
    /// for the log, never the wire.
    Unavailable(String),
    BadPath,
    BadRequest,
}

impl Reason {
    /// The wire code. The SDK maps anything outside §10 to `unavailable`, so a
    /// new variant here without a §10 row is a defect.
    pub fn code(&self) -> &'static str {
        match self {
            Reason::NotGranted => "not-granted",
            Reason::NotFound => "not-found",
            Reason::Conflict(_) => "conflict",
            Reason::TooLarge => "too-large",
            Reason::Quota => "quota",
            Reason::ReadOnly => "read-only",
            Reason::IsFolder => "is-folder",
            Reason::NotFolder => "not-folder",
            Reason::Exists => "exists",
            Reason::Cancelled => "cancelled",
            Reason::Unavailable(_) => "unavailable",
            Reason::BadPath => "bad-path",
            Reason::BadRequest => "bad-request",
        }
    }
}

// ---------------------------------------------------------------------------
// §2 — addressing
// ---------------------------------------------------------------------------

/// A relative path per §2: segments joined by `/`, no leading `/`, no empty
/// segment, no `.`/`..`, no `\`, no control character, ≤ 255 bytes a segment,
/// ≤ 4096 in all. **Refused, never tidied** — `""` is the root and is valid.
pub fn valid_rel(rel: &str) -> bool {
    if rel.is_empty() {
        return true;
    }
    rel.len() <= 4096
        && rel.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg.len() <= 255
                && !seg.contains('\\')
                && !seg.chars().any(char::is_control)
        })
}

/// `<handle>:/<rel>`, `<handle>:/`, or `<handle>` alone → `(handle, rel)`.
pub fn parse_address(at: &str) -> Result<(String, String), Reason> {
    let (handle, rel) = match at.split_once(":/") {
        Some((h, r)) => (h, r),
        None => (at, ""),
    };
    if handle.is_empty() || handle.contains('/') || handle.contains(':') {
        return Err(Reason::BadPath);
    }
    if !valid_rel(rel) {
        return Err(Reason::BadPath);
    }
    Ok((handle.to_string(), rel.to_string()))
}

fn join(base: &str, rel: &str) -> String {
    match (base.is_empty(), rel.is_empty()) {
        (true, _) => rel.to_string(),
        (_, true) => base.to_string(),
        _ => format!("{base}/{rel}"),
    }
}

/// `path` (inside the folder) relative to `root` (inside the folder), or `None`
/// when it is not under it. The grant's root itself is `""`.
fn under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(path);
    }
    if path == root {
        return Some("");
    }
    path.strip_prefix(root).and_then(|r| r.strip_prefix('/'))
}

// ---------------------------------------------------------------------------
// §3 — grants
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::File => "file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Read,
    Write,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Read => "read",
            Mode::Write => "write",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Mode::Read),
            "write" => Some(Mode::Write),
            _ => None,
        }
    }
}

/// `app/entity-browser/fs-grant` — one app's reach into the person's files.
pub const GRANT_TYPE: &str = "app/entity-browser/fs-grant";

/// *This app may read (or read and write) this folder, or this one file.*
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub handle: String,
    /// The person's folder (`files/{folder}/`).
    pub folder: String,
    /// Where in the folder the grant is rooted — `""` for the whole folder, a
    /// directory path for a sub-folder, the file's path for a file grant.
    pub root: String,
    pub kind: Kind,
    pub mode: Mode,
    /// ms since epoch, this host's clock — shown on the person's *App access*.
    pub granted_at: u64,
}

impl Grant {
    pub fn to_entity(&self) -> Result<Entity, String> {
        // ECF map order: by encoded length, then bytes.
        let data = to_ecf(&Value::Map(vec![
            (text("kind"), text(self.kind.as_str())),
            (text("mode"), text(self.mode.as_str())),
            (text("root"), text(self.root.clone())),
            (text("folder"), text(self.folder.clone())),
            (text("handle"), text(self.handle.clone())),
            (text("granted_at"), integer(self.granted_at as i64)),
        ]));
        Entity::new(GRANT_TYPE, data).map_err(|e| e.to_string())
    }

    /// Type first, every field required (F-8's rule on our own record): a half
    /// grant must reach nothing.
    pub fn from_entity(entity: &Entity) -> Result<Self, String> {
        if entity.entity_type != GRANT_TYPE {
            return Err(format!("not a {GRANT_TYPE}: {}", entity.entity_type));
        }
        let value: Value = ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))?;
        let map = value.as_map().ok_or("grant is not a map")?;
        let get = |k: &str| map.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v);
        let txt = |k: &str| get(k).and_then(|v| v.as_text()).map(str::to_string).ok_or(format!("grant has no {k}"));
        let kind = match txt("kind")?.as_str() {
            "folder" => Kind::Folder,
            "file" => Kind::File,
            other => return Err(format!("grant kind {other:?}")),
        };
        let mode = Mode::parse(&txt("mode")?).ok_or("grant mode")?;
        let root = txt("root")?;
        let folder = txt("folder")?;
        if !crate::domain::files::person_files::valid_folder_id(&folder) || !valid_rel(&root) || (kind == Kind::File && root.is_empty()) {
            return Err("grant names no folder, or an invalid root".into());
        }
        let granted_at = get("granted_at")
            .and_then(|v| v.as_integer())
            .and_then(|i| u64::try_from(i128::from(i)).ok())
            .unwrap_or(0);
        Ok(Grant { handle: txt("handle")?, folder, root, kind, mode, granted_at })
    }

    /// `rel` (relative to this grant, §2) → the path inside the folder.
    pub fn resolve(&self, rel: &str) -> Result<String, Reason> {
        if !valid_rel(rel) {
            return Err(Reason::BadPath);
        }
        match self.kind {
            Kind::File if !rel.is_empty() => Err(Reason::NotFolder),
            Kind::File => Ok(self.root.clone()),
            Kind::Folder => Ok(join(&self.root, rel)),
        }
    }

    /// A change: refused through a read grant (§10 `read-only`).
    pub fn writable(&self) -> Result<(), Reason> {
        match self.mode {
            Mode::Write => Ok(()),
            Mode::Read => Err(Reason::ReadOnly),
        }
    }

    /// The path inside the folder, back to the grant's frame (§2: paths in
    /// replies are relative to the GRANT's root; a file grant's is `""`).
    pub fn relative(&self, in_folder: &str) -> Option<String> {
        under(in_folder, &self.root).map(str::to_string)
    }
}

/// Where an app's grants live — per app, by its state key (R12's `{id}-{h}`).
pub fn grants_prefix(me: &str, app_key: &str) -> String {
    format!("/{me}/app/{}/apps/fs/{app_key}/", crate::app_paths::APP_ID)
}

pub fn grant_path(me: &str, app_key: &str, handle: &str) -> String {
    format!("{}{handle}", grants_prefix(me, app_key))
}

/// A new opaque handle. Not derived from anything the app or the folder says.
pub fn mint_handle() -> String {
    format!("h{}", crate::domain::files::person_files::mint_folder_id())
}

/// §3 *the same thing picked again by the same app SHOULD return the same
/// handle*: the grant already on this exact thing, if any.
pub fn existing<'a>(grants: &'a [Grant], folder: &str, root: &str, kind: Kind) -> Option<&'a Grant> {
    grants.iter().find(|g| g.folder == folder && g.root == root && g.kind == kind)
}

/// The grant a pick answers with — **the one rule, for the app's own picker
/// and for Open with** (§8: *the grant is the one an open pick would make*).
/// §3: the same thing picked again by the same app is the same handle; a read
/// grant asked for write is widened, never narrowed.
pub fn grant_for(existing_grants: &[Grant], folder: &str, root: &str, kind: Kind, mode: Mode, now_ms: u64) -> Grant {
    match existing(existing_grants, folder, root, kind) {
        Some(g) if g.mode == Mode::Write || mode == Mode::Read => g.clone(),
        Some(g) => Grant { mode: Mode::Write, ..g.clone() },
        None => Grant {
            handle: mint_handle(),
            folder: folder.to_string(),
            root: root.to_string(),
            kind,
            mode,
            granted_at: now_ms,
        },
    }
}

// ---------------------------------------------------------------------------
// Open with (§8) — a pick the person makes in the HOST's files window
// ---------------------------------------------------------------------------

/// *Hand this grant's file to this app* — written by the Files window, taken
/// (and removed) by the app's host: in the launch offer (`init['x-fs'].open`)
/// or, if the app is already running, as `x-fs-open`. **State in the tree, not
/// a hand-off between two windows' Rust**, so it works whichever of the two
/// happens first and survives a reload in between.
pub const OPEN_TYPE: &str = "app/entity-browser/fs-open";

/// One per app (by R12's state key): a second Open with before the first is
/// taken replaces it — the person's latest choice is the one they meant.
pub fn open_request_path(me: &str, app_key: &str) -> String {
    format!("/{me}/app/{}/apps/fs-open/{app_key}", crate::app_paths::APP_ID)
}

pub fn open_request_entity(handle: &str) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![(text("handle"), text(handle))]));
    Entity::new(OPEN_TYPE, data).map_err(|e| e.to_string())
}

/// The handle an open request names, or `None` for anything else.
pub fn open_request_handle(entity: &Entity) -> Option<String> {
    if entity.entity_type != OPEN_TYPE {
        return None;
    }
    let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    value.as_map()?.iter().find(|(k, _)| k.as_text() == Some("handle")).and_then(|(_, v)| v.as_text()).map(str::to_string)
}

/// *Open this kind with that app next time* — §8: *the remembered app first;
/// choosing one remembers it*. One record, extension → the app's selection key.
pub const REMEMBERED_TYPE: &str = "app/entity-browser/open-with";

pub fn remembered_path(me: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, me, "open-with")
}

pub fn remembered_from_entity(entity: &Entity) -> BTreeMap<String, String> {
    if entity.entity_type != REMEMBERED_TYPE {
        return BTreeMap::new();
    }
    let Ok(value) = ciborium::from_reader::<Value, _>(entity.data.as_slice()) else { return BTreeMap::new() };
    value
        .as_map()
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.as_text()?.to_string(), v.as_text()?.to_string()))).collect())
        .unwrap_or_default()
}

pub fn remembered_entity(map: &BTreeMap<String, String>) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(map.iter().map(|(k, v)| (text(k.as_str()), text(v.as_str()))).collect()));
    Entity::new(REMEMBERED_TYPE, data).map_err(|e| e.to_string())
}

/// *Choosing one remembers it*: `selection` becomes the opener for `ext`, and
/// every other ending's choice is kept. ⛔ `B-178`: the whole map is written,
/// so it is written over what was read, and a choice another window made
/// meanwhile is re-read and kept. ⛔ `B-161`: a map still being read is read
/// awaited and the choice added to it (`Peers::rewrite_act`).
pub fn remember_opener(peers: &crate::adapters::entity::peers::Peers, me: &str, ext: &str, selection: &str) -> crate::adapters::entity::peers::Rewrite {
    let (ext, selection) = (ext.to_string(), selection.to_string());
    peers.rewrite_act(me, remembered_path(me), move |now| {
        let mut map = now.map(remembered_from_entity).unwrap_or_default();
        map.insert(ext.clone(), selection.clone());
        remembered_entity(&map)
            .map_err(|e| tracing::warn!(error = %e, "files: the open-with choice would not encode"))
            .ok()
    })
}

/// A file name's ending, as Open with compares it: lowercased, no dot.
pub fn ext_of(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
}

/// One app that can open a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The launcher's selection key (`{set}/{id}@{publisher}`).
    pub selection: String,
    pub name: String,
    /// `edit` (the grant is write) or `view` (read) — §8.
    pub edit: bool,
}

/// An installed app and what it declared it opens.
pub struct Opener<'a> {
    pub selection: String,
    pub name: String,
    pub opens: &'a [crate::domain::apps::requests::Open],
    /// Its release asks for `folder_pick` (`x-fs`), so it is offered the person's
    /// files and takes an open request — whatever endings it names (`B-243`).
    pub takes_files: bool,
}

/// ⭐ **Who is listed for `ext`** (§8): every app whose `x-opens` names the
/// ending, the remembered app first, then the ones that EDIT it, then by name.
///
/// ⚠ **The comparison rule lives here, where both sides are in hand** —
/// `AppRequests::opens_for_ext` deliberately compares verbatim. A publisher's
/// `"CSV"` or `".csv"` names the same ending as a file called `data.csv`; an app
/// that lists an ending twice (once `edit`, once `view`) edits it.
pub fn candidates(ext: &str, apps: &[Opener<'_>], remembered: Option<&str>) -> Vec<Candidate> {
    let want = ext.trim_start_matches('.').to_lowercase();
    let mut out: Vec<Candidate> = apps
        .iter()
        .filter_map(|a| {
            let matching: Vec<_> = a
                .opens
                .iter()
                .filter(|o| o.ext.iter().any(|e| e.trim_start_matches('.').to_lowercase() == want))
                .collect();
            (!matching.is_empty()).then(|| Candidate {
                selection: a.selection.clone(),
                name: a.name.clone(),
                edit: matching.iter().any(|o| o.mode == crate::domain::apps::requests::AccessMode::Write),
            })
        })
        .collect();
    out.sort_by(|x, y| {
        let first = |c: &Candidate| Some(c.selection.as_str()) != remembered;
        (first(x), !x.edit, x.name.to_lowercase()).cmp(&(first(y), !y.edit, y.name.to_lowercase()))
    });
    out
}

/// ⭐ **Open with's escape hatch** (`B-243`): every app that can be handed a
/// file at all and is not already in `listed` — by name, view only. The person
/// may know an app reads an ending its publisher never named.
///
/// ⚠ **"Every app" means every app that TAKES files**, not every app installed:
/// one without `folder_pick` is never offered the person's files, so it would
/// never see the open request, and its button would be a press that does
/// nothing (`AP83`, counts and shows agree).
pub fn others(apps: &[Opener<'_>], listed: &[Candidate]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = apps
        .iter()
        .filter(|a| a.takes_files && !listed.iter().any(|c| c.selection == a.selection))
        .map(|a| Candidate { selection: a.selection.clone(), name: a.name.clone(), edit: false })
        .collect();
    out.sort_by_key(|c| c.name.to_lowercase());
    out
}

// ---------------------------------------------------------------------------
// The folder as an app sees it — one snapshot, every read answered from it
// ---------------------------------------------------------------------------

/// One thing in a folder, keyed by its path inside the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: Kind,
    /// Files: the blob hash, hex (§9). Folders: `None`.
    pub version: Option<String>,
    pub size: u64,
    pub mtime: u64,
    pub media: String,
}

/// A folder's contents, files **and** the directories they imply (F-5), keyed by
/// path inside the folder. The root `""` is always a folder.
pub type Snapshot = BTreeMap<String, Node>;

/// One folder's listing, and its label, from the entities bound under its
/// prefix — `(path inside the folder, entity)`. F-8: a row that is not a record
/// of the convention is reported, never read as something else.
///
/// **Both generations of a file** (FILES Amendment 14, `B-328` step 1): a
/// file-bundle entry's size is its blob's, from `content` where the blob is held
/// (else not known: the snapshot says `0`, and the bytes are not readable yet
/// either), and its time and media type are the lowest declaration under
/// `.folder/declared/` (A14-2), which this collects from the same entries.
/// ⛔ Nothing else at or below `.folder` is read. A link is not given to an app:
/// `HOST-FILES` has no link kind (the Files window lists it).
pub fn listing_from(
    entries: impl IntoIterator<Item = (String, Entity)>,
    content: &dyn Fn(&entity_hash::Hash) -> Option<Entity>,
) -> (FolderListing, Option<String>) {
    use crate::domain::files::person_files::{
        floor_key, is_folder_reserved, lowest_declaration, read_record, Declaration, FolderFile, Record,
        DECLARED_DIR, FOLDER_RECORD,
    };
    let mut listing = FolderListing::default();
    let mut label = None;
    let mut declared: BTreeMap<String, Vec<(String, Entity)>> = BTreeMap::new();
    let mut bundle_keys: Vec<(usize, String)> = Vec::new();
    for (rel, entity) in entries {
        if let Some((entry_hex, segment)) = rel.strip_prefix(DECLARED_DIR).and_then(|r| r.split_once('/')) {
            declared.entry(entry_hex.to_string()).or_default().push((segment.to_string(), entity));
            continue;
        }
        if rel != FOLDER_RECORD && is_folder_reserved(&rel) {
            continue;
        }
        match read_record(&entity) {
            Ok(Record::Folder(f)) if rel == FOLDER_RECORD => label = Some(f.label),
            Ok(Record::File(mut record)) if rel != FOLDER_RECORD => {
                if FileRecord::is_bundle_entry(&entity) {
                    record.size = content(&record.content)
                        .and_then(|blob| crate::adapters::storage::blob::blob_layout(&blob).ok())
                        .map(|(total, _)| total);
                    if let Some(key) = floor_key(&entity) {
                        bundle_keys.push((listing.files.len(), key));
                    }
                }
                listing.files.push(FolderFile { rel, record })
            }
            Ok(Record::Directory) => listing.empty_directories.push(rel),
            Ok(Record::Link(target)) => listing.links.push((rel, target)),
            Ok(_) => listing.unreadable.push((rel, "a record in the wrong place".into())),
            Err(why) => listing.unreadable.push((rel, why)),
        }
    }
    for (index, key) in bundle_keys {
        let Some(found) = declared.get(&key) else { continue };
        let Some(lowest) = lowest_declaration(found.iter().map(|(s, _)| s.as_str())) else { continue };
        let declaration = found
            .iter()
            .find(|(s, _)| s == lowest)
            .and_then(|(_, e)| Declaration::from_entity(e).ok());
        if let Some(declaration) = declaration {
            let file = &mut listing.files[index];
            file.record = file.record.clone().declared(&declaration);
        }
    }
    listing.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    (listing, label)
}

pub use crate::base::file_types::media_for;

/// ⭐ **A move, planned** — every `(old, new)` path inside the folder(s), the
/// moved thing first and then what is under it. `src` / `dst` are the two
/// folders' snapshots (the same one for a move inside a folder, `same`).
///
/// §10 and §6.5, in the order an app can tell them apart: nothing there →
/// `not-found`; something at the target → `exists`; a folder into itself →
/// `bad-path`; a target under a FILE → `not-folder`. A move **keeps each
/// file's version** for free: the record entity moves, so its blob does not.
pub fn plan_move(src: &Snapshot, at: &str, dst: &Snapshot, to: &str, same: bool) -> Result<Vec<(String, String)>, Reason> {
    if at.is_empty() || to.is_empty() {
        return Err(Reason::BadPath);
    }
    src.get(at).ok_or(Reason::NotFound)?;
    if same && (to == at || to.starts_with(&format!("{at}/"))) {
        return Err(Reason::BadPath);
    }
    if dst.contains_key(to) {
        return Err(Reason::Exists);
    }
    let mut parent = to;
    while let Some((p, _)) = parent.rsplit_once('/') {
        if dst.get(p).is_some_and(|n| n.kind == Kind::File) {
            return Err(Reason::NotFolder);
        }
        parent = p;
    }
    Ok(src
        .keys()
        .filter_map(|p| under(p, at).map(|rest| (p.clone(), join(to, rest))))
        .collect())
}

/// §3 *a grant follows its file*: `grant` re-rooted by a move of `at` → `to`
/// inside `folder` (to `to_folder`), or `None` when the move does not touch it.
pub fn follow(grant: &Grant, folder: &str, at: &str, to_folder: &str, to: &str) -> Option<Grant> {
    if grant.folder != folder {
        return None;
    }
    let rest = under(&grant.root, at)?;
    Some(Grant { folder: to_folder.to_string(), root: join(to, rest), ..grant.clone() })
}

/// §9: the version of a file is its content hash.
pub fn version_of(record: &FileRecord) -> String {
    record.content.to_hex()
}

fn folder_node() -> Node {
    Node { kind: Kind::Folder, version: None, size: 0, mtime: 0, media: String::new() }
}

pub fn snapshot(listing: &FolderListing) -> Snapshot {
    let mut snap = Snapshot::new();
    snap.insert(String::new(), folder_node());
    let add_parents = |snap: &mut Snapshot, path: &str| {
        let mut at = path;
        while let Some((parent, _)) = at.rsplit_once('/') {
            snap.entry(parent.to_string()).or_insert_with(folder_node);
            at = parent;
        }
    };
    for dir in &listing.empty_directories {
        snap.insert(dir.clone(), folder_node());
        add_parents(&mut snap, dir);
    }
    for f in &listing.files {
        snap.insert(
            f.rel.clone(),
            Node {
                kind: Kind::File,
                version: Some(version_of(&f.record)),
                size: f.record.size.unwrap_or(0),
                mtime: f.record.modified_at.unwrap_or(0),
                media: media_for(&f.rel, f.record.media_type.as_deref()),
            },
        );
        add_parents(&mut snap, &f.rel);
    }
    snap
}

/// One listing / `x-fs-info` entry (§4 *entry*). `path` is relative to the grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryOut {
    pub name: String,
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    pub mtime: u64,
    pub version: Option<String>,
    pub media: String,
}

fn entry(grant: &Grant, in_folder: &str, node: &Node, label: &str) -> EntryOut {
    let path = grant.relative(in_folder).unwrap_or_default();
    let name = match in_folder.rsplit_once('/') {
        Some((_, last)) => last.to_string(),
        None if in_folder.is_empty() => label.to_string(),
        None => in_folder.to_string(),
    };
    EntryOut {
        name,
        path,
        kind: node.kind,
        size: node.size,
        mtime: node.mtime,
        version: node.version.clone(),
        media: if node.kind == Kind::File { node.media.clone() } else { String::new() },
    }
}

/// `x-fs-stat` → `x-fs-info`. `label` names the folder's root.
pub fn info(snap: &Snapshot, grant: &Grant, rel: &str, label: &str) -> Result<EntryOut, Reason> {
    let at = grant.resolve(rel)?;
    snap.get(&at).map(|n| entry(grant, &at, n, label)).ok_or(Reason::NotFound)
}

/// `x-fs-list` — children of `rel` (or everything under it, `deep`), metadata
/// only (§4: a listing MUST NOT read a byte — this reads none, it has no store).
pub fn list(snap: &Snapshot, grant: &Grant, rel: &str, deep: bool, label: &str) -> Result<Vec<EntryOut>, Reason> {
    let at = grant.resolve(rel)?;
    match snap.get(&at) {
        None => return Err(Reason::NotFound),
        Some(n) if n.kind == Kind::File => return Err(Reason::NotFolder),
        Some(_) => {}
    }
    Ok(snap
        .iter()
        .filter(|(p, _)| !p.is_empty() && *p != &at)
        .filter_map(|(p, n)| {
            let below = under(p, &at)?;
            (!below.is_empty() && (deep || !below.contains('/'))).then(|| entry(grant, p, n, label))
        })
        .collect())
}

/// One page of a listing (§4 `cursor` / `limit`). The cursor is the index of
/// the next entry, opaque to the app; `None` at the end.
pub fn page(entries: Vec<EntryOut>, cursor: Option<&str>, limit: Option<u32>) -> (Vec<EntryOut>, Option<String>) {
    let start = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let limit = limit.unwrap_or(256).clamp(1, 1000) as usize;
    let end = (start + limit).min(entries.len());
    let next = (end < entries.len()).then(|| end.to_string());
    (entries.into_iter().skip(start).take(end.saturating_sub(start)).collect(), next)
}

/// §9 `expect`: `None` = unconditional; `Some(None)` = "nothing there";
/// `Some(Some(v))` = "exactly v". A mismatch carries what is there now.
pub fn check_expect(current: Option<&Node>, expect: Option<Option<&str>>) -> Result<(), Reason> {
    let now = current.and_then(|n| n.version.clone());
    match expect {
        None => Ok(()),
        Some(None) if current.is_none() => Ok(()),
        Some(Some(v)) if now.as_deref() == Some(v) => Ok(()),
        Some(_) => Err(Reason::Conflict(now)),
    }
}

/// A write's target, checked against the snapshot before anything is stored.
pub fn check_write(snap: &Snapshot, at: &str, expect: Option<Option<&str>>) -> Result<(), Reason> {
    if at.is_empty() {
        return Err(Reason::IsFolder);
    }
    let here = snap.get(at);
    if here.is_some_and(|n| n.kind == Kind::Folder) {
        return Err(Reason::IsFolder);
    }
    // A parent that is a file: `notes.txt/x` cannot exist.
    let mut parent = at;
    while let Some((p, _)) = parent.rsplit_once('/') {
        if snap.get(p).is_some_and(|n| n.kind == Kind::File) {
            return Err(Reason::NotFolder);
        }
        parent = p;
    }
    check_expect(here, expect)
}

// ---------------------------------------------------------------------------
// §6–§7 — what a watch is told
// ---------------------------------------------------------------------------

/// One `x-fs-changed` item (§4 *change*).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeOut {
    pub path: String,
    pub kind: Kind,
    pub change: &'static str,
    pub version: Option<String>,
    /// A move's other end, in the grant's frame (§6.5): `from` on what
    /// appeared, `to` on what disappeared.
    pub from: Option<String>,
    pub to: Option<String>,
    /// Why a root `disappeared` when it is still in the person's files:
    /// `"not-granted"`, the grant was taken back (§3, §4). `None` otherwise.
    pub why: Option<&'static str>,
    /// On a root (`path: ""`) `appeared`: the held thing was renamed or moved,
    /// and this is its name now (§3, §4).
    pub name: Option<String>,
}

/// What a watch is told when its GRANT changed under it, rather than the
/// files (§3): re-read from the tree on every pass, so a take-back or a move
/// made anywhere — the person's Files window, another app, a hand that gave
/// up — reaches the app the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Regrant {
    /// The grant is as the watch holds it.
    Same,
    /// The grant is gone: the root `disappeared` with `why: 'not-granted'`,
    /// then the watch is dropped.
    TakenBack(ChangeOut),
    /// The grant followed a move (§3): watch `at` under `grant` from now on;
    /// the root `appeared` with its new `name`.
    Moved { grant: Grant, at: String, item: ChangeOut },
}

/// [`Regrant`] for a watch on `at` holding `held`, given the grant record
/// now in the tree (`None` when there is none).
pub fn regrant(held: &Grant, now: Option<Grant>, at: &str) -> Regrant {
    let root = |kind, change, why, name| ChangeOut { path: String::new(), kind, change, version: None, from: None, to: None, why, name };
    match now {
        None => Regrant::TakenBack(root(held.kind, "disappeared", Some(Reason::NotGranted.code()), None)),
        Some(g) if g.folder == held.folder && g.root == held.root => Regrant::Same,
        Some(g) => {
            let at = join(&g.root, under(at, &held.root).unwrap_or(""));
            let name = g.root.rsplit('/').next().unwrap_or_default().to_string();
            let item = root(g.kind, "appeared", None, Some(name));
            Regrant::Moved { grant: g, at, item }
        }
    }
}

/// Everything that differs between two snapshots under the watched `at`, in
/// the grant's frame. §6.5's order: appearances shallowest first (folders
/// before their contents), disappearances deepest first.
///
/// `moves` are the `(old, new)` paths inside the folder of the moves that ran
/// since `before` ([`plan_move`]), so each end can name the other.
pub fn changes(before: &Snapshot, after: &Snapshot, grant: &Grant, at: &str, moves: &[(String, String)]) -> Vec<ChangeOut> {
    let watched = |p: &str| under(p, at).is_some();
    let mut appeared = Vec::new();
    let mut modified = Vec::new();
    let mut gone = Vec::new();
    for (p, n) in after.iter().filter(|(p, _)| watched(p)) {
        match before.get(p) {
            None => appeared.push((p.clone(), n.clone())),
            Some(b) if b.kind != n.kind => {
                gone.push((p.clone(), b.clone()));
                appeared.push((p.clone(), n.clone()));
            }
            Some(b) if b.version != n.version => modified.push((p.clone(), n.clone())),
            Some(_) => {}
        }
    }
    for (p, b) in before.iter().filter(|(p, _)| watched(p)) {
        if !after.contains_key(p) {
            gone.push((p.clone(), b.clone()));
        }
    }
    let depth = |p: &str| if p.is_empty() { 0 } else { p.matches('/').count() + 1 };
    appeared.sort_by(|a, b| depth(&a.0).cmp(&depth(&b.0)).then(a.0.cmp(&b.0)));
    gone.sort_by(|a, b| depth(&b.0).cmp(&depth(&a.0)).then(a.0.cmp(&b.0)));
    let out = |(p, n): (String, Node), change: &'static str| {
        let other = |m: &(String, String)| if change == "appeared" { (m.1 == p).then(|| m.0.clone()) } else { (m.0 == p).then(|| m.1.clone()) };
        let end = moves.iter().find_map(other).and_then(|o| grant.relative(&o));
        grant.relative(&p).map(|path| ChangeOut {
            path,
            kind: n.kind,
            change,
            version: if change == "disappeared" { None } else { n.version },
            from: if change == "appeared" { end.clone() } else { None },
            to: if change == "disappeared" { end } else { None },
            why: None,
            name: None,
        })
    };
    gone.into_iter()
        .filter_map(|x| out(x, "disappeared"))
        .chain(appeared.into_iter().filter_map(|x| out(x, "appeared")))
        .chain(modified.into_iter().filter_map(|x| out(x, "modified")))
        .collect()
}

// ---------------------------------------------------------------------------
// Changes to the person's files — ONE implementation, two callers
// ---------------------------------------------------------------------------

/// The tree a change to the person's files is made over.
///
/// ⭐ **Two callers, one set of rules** (`B-131`): an app's `x-fs-*` verbs
/// (`dom::app_fs`, over its [`crate::adapters::entity::dispatch_handle::DispatchHandle`]) and the
/// person's own Files window (over `Peers`' subscribed reads). A rename or move
/// in Files therefore re-roots every app's grant exactly as an app's move does —
/// §3 *a grant follows its file* holds whoever moved it.
pub trait FsTree {
    fn get(&self, path: &str) -> Option<Entity>;
    /// Full tree paths bound under `prefix`.
    fn list(&self, prefix: &str) -> Vec<String>;
    /// A content entity this peer holds, by hash — a file-bundle entry's blob,
    /// for its size (A14-1). Required, never defaulted to `None`: a default that
    /// answers *not held* would report every bundle file's size as unknown.
    fn content_get(&self, hash: &entity_hash::Hash) -> Option<Entity>;
    fn put_detached(&self, path: String, entity: Entity);
    fn remove_detached(&self, path: String);
    /// ⛔ **A bound remove** (`B-198`): `path` is unbound only while `expected`
    /// is what is bound there. `Ok(false)` = something else is there now (a
    /// newer version folder sync or another window landed), and nothing was
    /// removed.
    fn remove_over(&self, path: String, expected: entity_hash::Hash) -> CreateFuture;
    /// ⛔ **A create**: `entity` lands at `path` only while nothing is bound
    /// there. `Ok(false)` = something was, and nothing was written.
    fn create(&self, path: String, entity: Entity) -> CreateFuture;
}

/// [`FsTree::create`]'s and [`FsTree::remove_over`]'s answer: `Ok(true)` = done.
pub type CreateFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>>>>;

impl FsTree for crate::adapters::entity::dispatch_handle::DispatchHandle {
    fn get(&self, path: &str) -> Option<Entity> {
        crate::domain::apps::workspace::WorkStore::get(self, path)
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        crate::domain::apps::workspace::WorkStore::list(self, prefix)
    }
    fn content_get(&self, hash: &entity_hash::Hash) -> Option<Entity> {
        // `None` on the Worker arm, which answers no synchronous content read:
        // there a bundle file's snapshot size is `0` until read (`size_of`).
        crate::adapters::entity::dispatch_handle::DispatchHandle::content_get(self, hash)
    }
    fn put_detached(&self, path: String, entity: Entity) {
        crate::adapters::entity::dispatch_ext::DispatchExt::put_detached(self, path, entity)
    }
    fn remove_detached(&self, path: String) {
        crate::adapters::entity::dispatch_ext::DispatchExt::remove_detached(self, path)
    }
    fn remove_over(&self, path: String, expected: entity_hash::Hash) -> CreateFuture {
        use crate::adapters::entity::dispatch_ext::Over;
        let remove = crate::adapters::entity::dispatch_handle::DispatchHandle::remove_over(self, path, expected);
        Box::pin(async move { remove.await.map(|over| over == Over::Bound).map_err(String::from) })
    }
    fn create(&self, path: String, entity: Entity) -> CreateFuture {
        use crate::adapters::entity::dispatch_ext::Over;
        let put = self.put_over(path, entity, None);
        Box::pin(async move { put.await.map(|over| over == Over::Bound).map_err(String::from) })
    }
}

/// What a change to the person's files writes, decided from one snapshot and
/// carried out by [`apply`].
///
/// ⛔ **The snapshot is the mirror, and the mirror can be behind** (`B-193`
/// R2): a file another tab, or folder sync, has just bound is not in it. So a
/// write AT a new path is never a put — it is a create, and a create that
/// finds the path taken refuses the whole change and writes nothing else.
#[derive(Debug, Default)]
#[must_use = "a change does nothing until it is applied"]
pub struct Change {
    /// Each lands only where nothing is bound. One that finds its path taken
    /// is `exists`, and the ones before it are taken back.
    creates: Vec<(String, Entity)>,
    /// The records to unbind, once every create has landed — each only while it
    /// is still the record the plan read (`B-198`).
    removes: Vec<Remove>,
    /// The apps' grants that follow a move (§3).
    grants: Vec<(String, Entity)>,
    /// What a move across folders carries **beside** the records, written
    /// before the creates so a moved file is never bound short of it: F-6's
    /// ledger entries (a blob delivered into the folder it left is delivered
    /// into the one it lands in), and A14-2's declarations (the time and media
    /// type a file showed where it was, it shows where it lands).
    beside: Vec<(String, Entity)>,
    /// A directory record a move leaves behind for its emptied parent, created
    /// if nothing is there. Losing that race is not a refusal.
    keep: Option<(String, Entity)>,
}

/// One record a [`Change`] unbinds: `path`, while `expected` is bound there.
/// A move's remove names the `copy` it made of the record, which is taken back
/// if the original turns out to have changed.
#[derive(Debug)]
struct Remove {
    path: String,
    expected: entity_hash::Hash,
    copy: Option<String>,
}

/// The version of the file bound at `path` now, for a [`Reason::Conflict`].
fn version_at<T: FsTree + ?Sized>(t: &T, path: &str) -> Option<String> {
    use crate::domain::files::person_files::{read_record, Record};
    match read_record(&t.get(path)?) {
        Ok(Record::File(record)) => Some(version_of(&record)),
        _ => None,
    }
}

/// Carry out `change`: the creates first, awaited; then, only if all of them
/// landed, the removes and the grants. ⛔ In that order — a moved record is
/// bound at its new path before its old one goes.
///
/// ⛔ **`B-198`: every remove is bound to the record the plan read.** Folder sync
/// or another window can land a newer version between the person's press and
/// the remove. That version stays where it is; a move's copy of the older one
/// is taken back, so nothing is lost and nothing is doubled; and the change
/// answers [`Reason::Conflict`] with what is there now. If nothing was removed
/// at all, the grants and the directory record are not written either: the
/// change did not happen. If part of a directory moved, they are.
pub async fn apply<T: FsTree + ?Sized>(t: &T, change: Change) -> Result<(), Reason> {
    let Change { creates, removes, grants, beside, keep } = change;
    for (path, entity) in beside {
        t.put_detached(path, entity);
    }
    let mut landed = Vec::new();
    for (path, entity) in creates {
        let hash = entity.content_hash;
        match t.create(path.clone(), entity).await {
            Ok(true) => landed.push((path, hash)),
            refused => {
                // Ours, created a moment ago, and taken back only while they are
                // still ours. The originals were never touched.
                for (p, h) in landed {
                    let _ = t.remove_over(p, h).await;
                }
                return Err(match refused {
                    Ok(_) => Reason::Exists,
                    Err(why) => Reason::Unavailable(why),
                });
            }
        }
    }
    let (mut removed, mut changed, mut failed) = (removes.is_empty(), None::<Option<String>>, None);
    for Remove { path, expected, copy } in removes {
        match t.remove_over(path.clone(), expected).await {
            Ok(true) => removed = true,
            not_removed => {
                if let Some(copy) = copy {
                    let _ = t.remove_over(copy, expected).await;
                }
                match not_removed {
                    Ok(_) => {
                        changed.get_or_insert_with(|| version_at(t, &path));
                    }
                    Err(why) => failed = Some(why),
                }
            }
        }
    }
    let refusal = match (changed, failed) {
        (Some(now), _) => Some(Reason::Conflict(now)),
        (None, Some(why)) => Some(Reason::Unavailable(why)),
        (None, None) => None,
    };
    if !removed {
        return Err(refusal.unwrap_or(Reason::Conflict(None)));
    }
    if let Some((path, dir)) = keep {
        if let Err(why) = t.create(path, dir).await {
            tracing::warn!(%why, "files: the emptied directory's record was not written");
        }
    }
    for (path, entity) in grants {
        t.put_detached(path, entity);
    }
    refusal.map_or(Ok(()), Err)
}

/// Every app's grants, across every app — what a move must re-root.
pub fn all_grants_prefix(me: &str) -> String {
    format!("/{me}/app/{}/apps/fs/", crate::app_paths::APP_ID)
}

/// ⭐ Every app's grant on this peer, as `(app_key, grant)` — what the person's
/// *Apps that can open this* lists (`B-128` item 2, HOST-FILES §3: *the person
/// can see and take back every grant*).
pub fn all_grants(t: &dyn FsTree, me: &str) -> Vec<(String, Grant)> {
    let prefix = all_grants_prefix(me);
    t.list(&prefix)
        .into_iter()
        .filter_map(|path| {
            let (app_key, _handle) = path.strip_prefix(&prefix)?.split_once('/')?;
            let grant = Grant::from_entity(&t.get(&path)?).ok()?;
            Some((app_key.to_string(), grant))
        })
        .collect()
}

/// The grants rooted exactly at `at` in `folder` (`""`: the folder itself) —
/// one row's *Apps*. A grant on a folder above it is that folder's row, so
/// each permission shows once, where it was given.
pub fn grants_at<'a>(all: &'a [(String, Grant)], folder: &'a str, at: &'a str) -> impl Iterator<Item = &'a (String, Grant)> + 'a {
    all.iter().filter(move |(_, g)| g.folder == folder && g.root == at)
}

/// One folder's snapshot, or `NotFound` when nothing is bound under it.
///
/// ⛔ `Unavailable` while a listed record is not read yet (`B-161`). Every
/// caller WRITES from this snapshot (make a directory, remove, move), and a
/// record left out of it is a file the write cannot see: a directory record
/// went over a file, a move planned onto a target that was there.
pub fn folder_snapshot(t: &dyn FsTree, me: &str, folder: &str) -> Result<Snapshot, Reason> {
    let prefix = crate::domain::files::person_files::folder_prefix(me, folder);
    let mut entries: Vec<(String, Entity)> = Vec::new();
    for p in t.list(&prefix) {
        let Some(rel) = p.strip_prefix(&prefix) else { continue };
        let Some(entity) = t.get(&p) else {
            return Err(Reason::Unavailable(format!("{p} is still being read"))); // i18n-ignore — log detail, never the wire
        };
        entries.push((rel.to_string(), entity));
    }
    if entries.is_empty() {
        return Err(Reason::NotFound);
    }
    Ok(snapshot(&listing_from(entries, &|h| t.content_get(h)).0))
}

/// Make a directory at `at` inside `folder` (F-5's empty-directory record). An
/// existing directory is not an error (an empty [`Change`]); an existing FILE
/// there is `not-folder`. Carry it out with [`apply`].
pub fn make_directory(t: &dyn FsTree, me: &str, folder: &str, at: &str) -> Result<Change, Reason> {
    if at.is_empty() || !valid_rel(at) {
        return Err(Reason::BadPath);
    }
    let snap = folder_snapshot(t, me, folder)?;
    match snap.get(at) {
        Some(n) if n.kind == Kind::Folder => Ok(Change::default()),
        Some(_) => Err(Reason::NotFolder),
        None => {
            if parent_is_file(&snap, at) {
                return Err(Reason::NotFolder);
            }
            let dir = crate::domain::files::person_files::directory_entity().map_err(Reason::Unavailable)?;
            Ok(Change { creates: vec![(crate::domain::files::person_files::file_path(me, folder, at), dir)], ..Change::default() })
        }
    }
}

/// Remove the file or directory at `at` inside `folder`, and everything under
/// it. ⚠ *Unbind*, as everywhere in this convention: the bytes stay in the
/// content store until storage reclaim exists. Carry it out with [`apply`]:
/// each record goes only while it is the one this snapshot read (`B-198`).
pub fn remove_entry(t: &dyn FsTree, me: &str, folder: &str, at: &str) -> Result<Change, Reason> {
    if at.is_empty() {
        return Err(Reason::BadPath);
    }
    let snap = folder_snapshot(t, me, folder)?;
    let node = snap.get(at).ok_or(Reason::NotFound)?;
    let prefix = crate::domain::files::person_files::folder_prefix(me, folder);
    let mut paths = if node.kind == Kind::Folder { t.list(&format!("{prefix}{at}/")) } else { Vec::new() };
    // A directory only implied by the paths under it has no record of its own.
    let own = format!("{prefix}{at}");
    if t.get(&own).is_some() {
        paths.push(own);
    }
    let mut change = Change { keep: keep_parent(t, me, folder, &snap, at), ..Change::default() };
    for path in paths {
        let Some(entity) = t.get(&path) else {
            return Err(Reason::Unavailable(format!("{path} is still being read"))); // i18n-ignore — log detail, never the wire
        };
        change.removes.push(Remove { path, expected: entity.content_hash, copy: None });
    }
    Ok(change)
}

/// Move `at` in `from_folder` to `to` in `to_folder` — a rename when both
/// folders are one and only the last segment differs. The records move, so every
/// file keeps its version (§6.5), and **every app's grant under `at` follows**
/// (§3). Returns the `(old, new)` paths it plans to move, and the [`Change`]
/// that moves them: carry it out with [`apply`].
pub fn move_entry(
    t: &dyn FsTree,
    me: &str,
    from_folder: &str,
    at: &str,
    to_folder: &str,
    to: &str,
) -> Result<(Vec<(String, String)>, Change), Reason> {
    if !valid_rel(to) {
        return Err(Reason::BadPath);
    }
    let same = from_folder == to_folder;
    let src = folder_snapshot(t, me, from_folder)?;
    let dst = if same { src.clone() } else { folder_snapshot(t, me, to_folder)? };
    let plan = plan_move(&src, at, &dst, to, same)?;
    let src_prefix = crate::domain::files::person_files::folder_prefix(me, from_folder);
    let dst_prefix = crate::domain::files::person_files::folder_prefix(me, to_folder);
    let mut change = Change::default();
    for (old, new) in &plan {
        if let Some(entity) = t.get(&format!("{src_prefix}{old}")) {
            if !same {
                if let Ok(record) = FileRecord::from_entity(&entity) {
                    use crate::domain::files::person_files::{delivered_entity, delivered_path};
                    if t.get(&delivered_path(me, from_folder, &record.content)).is_some() {
                        if let Ok(marker) = delivered_entity() {
                            change.beside.push((delivered_path(me, to_folder, &record.content), marker));
                        }
                    }
                }
                change.beside.extend(carried_declaration(t, &entity, &src_prefix, &dst_prefix));
            }
            let (old, new) = (format!("{src_prefix}{old}"), format!("{dst_prefix}{new}"));
            change.removes.push(Remove { path: old, expected: entity.content_hash, copy: Some(new.clone()) });
            change.creates.push((new, entity));
        }
    }
    let parent_of = |p: &str| p.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    if !(same && parent_of(at) == parent_of(to)) {
        change.keep = keep_parent(t, me, from_folder, &src, at);
    }
    for path in t.list(&all_grants_prefix(me)) {
        let Some(g) = t.get(&path).and_then(|e| Grant::from_entity(&e).ok()) else { continue };
        if let Some(next) = follow(&g, from_folder, at, to_folder, to) {
            if let Ok(entity) = next.to_entity() {
                change.grants.push((path, entity));
            }
        }
    }
    Ok((plan, change))
}

/// A14-2: a declaration is keyed by the entry **inside one folder**, so a rename
/// or a copy within it finds it with no write, but a move to another folder
/// leaves it behind. This is the declaration a reader shows for `entity` in the
/// folder at `src_prefix` (the lowest), bound at the same key under `dst_prefix`
/// — or `None` for an entry with none, a legacy record (it carries its own), or
/// a destination where the entry is declared already (A14-3: *a writer whose
/// entry already has a declaration adds none*).
fn carried_declaration(t: &dyn FsTree, entity: &Entity, src_prefix: &str, dst_prefix: &str) -> Option<(String, Entity)> {
    use crate::domain::files::person_files::{declared_prefix, floor_key, lowest_declaration};
    if !FileRecord::is_bundle_entry(entity) {
        return None;
    }
    let key = floor_key(entity)?;
    let (from, to) = (declared_prefix(src_prefix, &key), declared_prefix(dst_prefix, &key));
    if !t.list(&to).is_empty() {
        return None;
    }
    let held = t.list(&from);
    let lowest = lowest_declaration(held.iter().filter_map(|p| p.strip_prefix(&from)))?;
    let declaration = t.get(&format!("{from}{lowest}"))?;
    Some((format!("{to}{lowest}"), declaration))
}

/// ⭐ **A directory at a folder's top becomes a folder of its own**
/// (`B-232` item 8): everything under `dir` in `from_folder` moves to the TOP
/// of `to_folder`, which the caller has made (and labelled) first, and the
/// directory's own record goes, so nothing is left behind where it was.
///
/// One [`Change`], so [`apply`]'s rules hold for the whole of it: it all
/// lands or none of it does, and a file that changed since the press stays
/// where it is (`B-198`). The records move, so every file keeps its version;
/// an app's grant on the directory, or under it, follows to the new folder.
///
/// It is `move_entry` once per child because a move's destination is a path
/// inside a folder and a folder's top is not one; and it keeps no record for
/// the emptied directory, because the directory is what is going.
pub fn lift_directory(t: &dyn FsTree, me: &str, from_folder: &str, dir: &str, to_folder: &str) -> Result<Change, Reason> {
    if dir.is_empty() || dir.contains('/') || !valid_rel(dir) || from_folder == to_folder {
        return Err(Reason::BadPath);
    }
    let src = folder_snapshot(t, me, from_folder)?;
    match src.get(dir) {
        Some(n) if n.kind == Kind::Folder => {}
        Some(_) => return Err(Reason::NotFolder),
        None => return Err(Reason::NotFound),
    }
    let mut children: Vec<&str> = src
        .keys()
        .filter_map(|k| under(k, dir).filter(|r| !r.is_empty()).map(|r| r.split('/').next().unwrap_or(r)))
        .collect();
    children.dedup();
    let mut change = Change::default();
    for child in children {
        let (_, moved) = move_entry(t, me, from_folder, &format!("{dir}/{child}"), to_folder, child)?;
        change.creates.extend(moved.creates);
        change.removes.extend(moved.removes);
        change.beside.extend(moved.beside);
    }
    let own = crate::domain::files::person_files::file_path(me, from_folder, dir);
    if let Some(entity) = t.get(&own) {
        change.removes.push(Remove { path: own, expected: entity.content_hash, copy: None });
    }
    for path in t.list(&all_grants_prefix(me)) {
        let Some(g) = t.get(&path).and_then(|e| Grant::from_entity(&e).ok()) else { continue };
        if let Some(next) = follow(&g, from_folder, dir, to_folder, "") {
            if let Ok(entity) = next.to_entity() {
                change.grants.push((path, entity));
            }
        }
    }
    Ok(change)
}

fn parent_is_file(snap: &Snapshot, at: &str) -> bool {
    let mut parent = at;
    while let Some((p, _)) = parent.rsplit_once('/') {
        if snap.get(p).is_some_and(|n| n.kind == Kind::File) {
            return true;
        }
        parent = p;
    }
    false
}

/// Taking the last thing out of a directory leaves the directory, as every
/// file manager does — so a directory only implied by `at` gets its own record.
fn keep_parent(t: &dyn FsTree, me: &str, folder: &str, before: &Snapshot, at: &str) -> Option<(String, Entity)> {
    let (parent, _) = at.rsplit_once('/')?;
    let path = crate::domain::files::person_files::file_path(me, folder, parent);
    if t.get(&path).is_some() {
        return None;
    }
    let others = before.keys().any(|k| under(k, parent).is_some_and(|r| !r.is_empty()) && under(k, at).is_none());
    if others {
        return None;
    }
    crate::domain::files::person_files::directory_entity().ok().map(|dir| (path, dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::file_types::UNKNOWN_MEDIA;
    use crate::domain::files::person_files::FolderFile;
    use entity_hash::Hash;

    // ── Open with (§8) ────────────────────────────────────────────────────

    fn opens(ext: &[&str], write: bool) -> crate::domain::apps::requests::Open {
        crate::domain::apps::requests::Open {
            media: None,
            ext: ext.iter().map(|e| e.to_string()).collect(),
            mode: if write { crate::domain::apps::requests::AccessMode::Write } else { crate::domain::apps::requests::AccessMode::Read },
        }
    }

    /// ⛔ **B-178, red first**: another window remembers an app for `.md`
    /// while this one remembers one for `.txt`. Both are kept. The blind
    /// write put back the map as it had read it, so `.md` was forgotten.
    #[test]
    fn two_endings_remembered_at_once_are_both_kept() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = peers.dispatch_handle(&me).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            let theirs = BTreeMap::from([("md".to_string(), "pub/notes".to_string())]);
            other.put_detached(path.to_string(), remembered_entity(&theirs).unwrap());
        });
        remember_opener(&peers, &me, "txt", "pub/editor");
        assert!(raced.fired(), "the choice's write is not bound to what it read");
        let map = peers.get_entity(&me, &remembered_path(&me)).map(|e| remembered_from_entity(&e)).unwrap_or_default();
        assert_eq!(map.get("txt").map(String::as_str), Some("pub/editor"), "this choice was remembered");
        assert_eq!(map.get("md").map(String::as_str), Some("pub/notes"), "the other window's choice was forgotten");
    }

    #[test]
    fn open_with_lists_every_app_naming_the_ending_remembered_first_then_editors() {
        let words = [opens(&["docx", "TXT"], true)];
        let code = [opens(&[".txt", "md"], true)];
        let viewer = [opens(&["txt"], false)];
        let sheets = [opens(&["csv"], true)];
        let apps = [
            Opener { selection: "apps/wordsmith@P".into(), name: "Wordsmith".into(), opens: &words, takes_files: true },
            Opener { selection: "apps/viewer@P".into(), name: "A viewer".into(), opens: &viewer, takes_files: true },
            Opener { selection: "apps/code-editor@P".into(), name: "Code Editor".into(), opens: &code, takes_files: true },
            Opener { selection: "apps/spreadsheets@P".into(), name: "Spreadsheets".into(), opens: &sheets, takes_files: true },
        ];
        let names = |r: Option<&str>| candidates("txt", &apps, r).into_iter().map(|c| c.name).collect::<Vec<_>>();
        // Case and a leading dot are the publisher's spelling, not a different ending.
        assert_eq!(names(None), ["Code Editor", "Wordsmith", "A viewer"], "editors first, then by name; no Spreadsheets");
        assert_eq!(names(Some("apps/viewer@P")), ["A viewer", "Code Editor", "Wordsmith"], "the remembered app first");
        assert!(!candidates("txt", &apps, None)[2].edit, "a view-only app gets a read grant");
        assert!(candidates("pdf", &apps, None).is_empty());
    }

    #[test]
    fn every_other_app_that_takes_files_is_offered_view_only_and_one_that_cannot_is_not() {
        let txt = [opens(&["txt"], true)];
        let none: [crate::domain::apps::requests::Open; 0] = [];
        let apps = [
            Opener { selection: "apps/editor@P".into(), name: "Editor".into(), opens: &txt, takes_files: true },
            Opener { selection: "apps/zviewer@P".into(), name: "zViewer".into(), opens: &none, takes_files: true },
            Opener { selection: "apps/hex@P".into(), name: "Hex".into(), opens: &none, takes_files: true },
            Opener { selection: "games/war@P".into(), name: "War".into(), opens: &none, takes_files: false },
        ];
        let listed = candidates("txt", &apps, None);
        let other = others(&apps, &listed);
        let names: Vec<_> = other.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Hex", "zViewer"], "the declared opener is not repeated, by name, and War takes no files");
        assert!(other.iter().all(|c| !c.edit), "an app that never said it reads the ending gets a read grant");
        // A file no app names: every app that takes files, still.
        assert_eq!(others(&apps, &candidates("pdf", &apps, None)).len(), 3);
    }

    #[test]
    fn an_ending_is_lowercased_and_a_dotfile_has_none() {
        assert_eq!(ext_of("Notes.TXT").as_deref(), Some("txt"));
        assert_eq!(ext_of("archive.tar.gz").as_deref(), Some("gz"));
        assert_eq!(ext_of(".bashrc"), None);
        assert_eq!(ext_of("README"), None);
    }

    #[test]
    fn open_with_reuses_the_handle_a_pick_made_and_widens_read_to_write() {
        let first = grant_for(&[], FOLDER, "a.txt", Kind::File, Mode::Read, 5);
        let again = grant_for(std::slice::from_ref(&first), FOLDER, "a.txt", Kind::File, Mode::Read, 9);
        assert_eq!(again, first, "§3: the same file again is the same handle");
        let widened = grant_for(std::slice::from_ref(&first), FOLDER, "a.txt", Kind::File, Mode::Write, 9);
        assert_eq!((widened.handle.as_str(), widened.mode), (first.handle.as_str(), Mode::Write));
        let kept = grant_for(std::slice::from_ref(&widened), FOLDER, "a.txt", Kind::File, Mode::Read, 9);
        assert_eq!(kept.mode, Mode::Write, "never narrowed");
    }

    #[test]
    fn an_open_request_and_the_remembered_apps_round_trip_and_refuse_other_types() {
        let e = open_request_entity("habc").unwrap();
        assert_eq!(open_request_handle(&e).as_deref(), Some("habc"));
        let mut m = BTreeMap::new();
        m.insert("txt".to_string(), "apps/code-editor@P".to_string());
        let r = remembered_entity(&m).unwrap();
        assert_eq!(remembered_from_entity(&r), m);
        assert_eq!(open_request_handle(&r), None, "a remembered-apps record is not an open request");
        assert!(remembered_from_entity(&e).is_empty());
    }

    const FOLDER: &str = "0123456789abcdef0123456789abcdef";

    fn rec(bytes: &[u8]) -> FileRecord {
        FileRecord { content: Hash::compute("test", bytes), size: Some(bytes.len() as u64), executable: false, media_type: None, modified_at: Some(7) }
    }

    fn listing(files: &[(&str, &[u8])], dirs: &[&str]) -> FolderListing {
        FolderListing {
            files: files.iter().map(|(rel, b)| FolderFile { rel: rel.to_string(), record: rec(b) }).collect(),
            empty_directories: dirs.iter().map(|d| d.to_string()).collect(),
            links: vec![],
            unreadable: vec![],
        }
    }

    fn folder_grant(root: &str, mode: Mode) -> Grant {
        Grant { handle: "h1".into(), folder: FOLDER.into(), root: root.into(), kind: Kind::Folder, mode, granted_at: 1 }
    }

    #[test]
    fn addresses_are_refused_never_tidied() {
        assert_eq!(parse_address("h1:/notes/a.txt"), Ok(("h1".into(), "notes/a.txt".into())));
        assert_eq!(parse_address("h1:/"), Ok(("h1".into(), "".into())));
        assert_eq!(parse_address("h1"), Ok(("h1".into(), "".into())));
        for bad in ["h1://a", "h1:/a//b", "h1:/./a", "h1:/a/..", "h1:/a\\b", "h1:/a\u{7}", ":/a", "h1:/a/"] {
            assert_eq!(parse_address(bad), Err(Reason::BadPath), "{bad:?} was not refused");
        }
        assert!(!valid_rel(&"x".repeat(256)), "a segment over 255 bytes");
        assert!(!valid_rel(&["a"; 2100].join("/")), "a path over 4096 bytes");
    }

    #[test]
    fn a_grant_round_trips_and_a_half_grant_reaches_nothing() {
        let g = Grant { kind: Kind::File, root: "notes/a.txt".into(), ..folder_grant("", Mode::Write) };
        assert_eq!(Grant::from_entity(&g.to_entity().unwrap()), Ok(g.clone()));
        let rootless = Grant { root: String::new(), ..g };
        assert!(Grant::from_entity(&rootless.to_entity().unwrap()).is_err(), "a file grant with no file decoded");
    }

    #[test]
    fn a_file_grant_is_reached_as_its_root_and_nothing_under_it() {
        let g = Grant { kind: Kind::File, root: "notes/a.txt".into(), ..folder_grant("", Mode::Read) };
        assert_eq!(g.resolve(""), Ok("notes/a.txt".into()));
        assert_eq!(g.resolve("x"), Err(Reason::NotFolder));
        assert_eq!(g.relative("notes/a.txt").as_deref(), Some(""), "§2: a file grant's path is ''");
        assert_eq!(g.writable(), Err(Reason::ReadOnly));
    }

    #[test]
    fn a_listing_is_relative_to_the_grant_and_shallow_unless_deep() {
        let snap = snapshot(&listing(&[("src/app.js", b"js"), ("src/lib/x.js", b"x"), ("README", b"r")], &["empty"]));
        let g = folder_grant("", Mode::Read);
        let names = |v: Vec<EntryOut>| v.into_iter().map(|e| e.path).collect::<Vec<_>>();
        assert_eq!(names(list(&snap, &g, "", false, "Code").unwrap()), ["README", "empty", "src"]);
        assert_eq!(names(list(&snap, &g, "src", false, "Code").unwrap()), ["src/app.js", "src/lib"]);
        assert_eq!(
            names(list(&snap, &g, "src", true, "Code").unwrap()),
            ["src/app.js", "src/lib", "src/lib/x.js"],
            "§2: paths relative to the GRANT, never to `at`"
        );
        assert_eq!(list(&snap, &g, "README", false, "Code"), Err(Reason::NotFolder));
        assert_eq!(list(&snap, &g, "nope", false, "Code"), Err(Reason::NotFound));
        let sub = folder_grant("src", Mode::Read);
        assert_eq!(names(list(&snap, &sub, "", false, "Code").unwrap()), ["app.js", "lib"]);
        let root = info(&snap, &g, "", "Code").unwrap();
        assert_eq!((root.name.as_str(), root.kind), ("Code", Kind::Folder), "the root is named by the folder's label");
        let f = info(&snap, &g, "src/app.js", "Code").unwrap();
        assert_eq!(f.version, Some(Hash::compute("test", b"js").to_hex()), "§9: the version is the bytes' hash");
        assert_eq!(f.media, "text/javascript", "undeclared, so guessed from the name at display");
    }

    #[test]
    fn pages_cover_the_listing_once() {
        let snap = snapshot(&listing(&[("a", b"1"), ("b", b"2"), ("c", b"3")], &[]));
        let all = list(&snap, &folder_grant("", Mode::Read), "", false, "F").unwrap();
        let (p1, c1) = page(all.clone(), None, Some(2));
        let (p2, c2) = page(all, c1.as_deref(), Some(2));
        assert_eq!((p1.len(), p2.len(), c2), (2, 1, None));
    }

    #[test]
    fn expect_is_exact_and_a_conflict_says_what_is_there() {
        let snap = snapshot(&listing(&[("a.txt", b"one")], &[]));
        let v = Hash::compute("test", b"one").to_hex();
        assert_eq!(check_write(&snap, "a.txt", None), Ok(()));
        assert_eq!(check_write(&snap, "a.txt", Some(Some(&v))), Ok(()));
        assert_eq!(check_write(&snap, "a.txt", Some(Some("stale"))), Err(Reason::Conflict(Some(v.clone()))));
        assert_eq!(check_write(&snap, "a.txt", Some(None)), Err(Reason::Conflict(Some(v))), "null = nothing there");
        assert_eq!(check_write(&snap, "new.txt", Some(None)), Ok(()));
        assert_eq!(check_write(&snap, "new.txt", Some(Some("x"))), Err(Reason::Conflict(None)));
        assert_eq!(check_write(&snap, "", None), Err(Reason::IsFolder));
        assert_eq!(check_write(&snap, "a.txt/x", None), Err(Reason::NotFolder));
    }

    #[test]
    fn a_watch_hears_appearances_shallow_first_and_removals_deep_first() {
        let before = snapshot(&listing(&[("keep.txt", b"k"), ("old/deep/x", b"x"), ("edit.txt", b"1")], &[]));
        let after = snapshot(&listing(&[("keep.txt", b"k"), ("new/y", b"y"), ("edit.txt", b"2")], &[]));
        let got: Vec<_> = changes(&before, &after, &folder_grant("", Mode::Read), "", &[])
            .into_iter()
            .map(|c| (c.path, c.change))
            .collect();
        assert_eq!(
            got,
            [
                ("old/deep/x".to_string(), "disappeared"),
                ("old/deep".to_string(), "disappeared"),
                ("old".to_string(), "disappeared"),
                ("new".to_string(), "appeared"),
                ("new/y".to_string(), "appeared"),
                ("edit.txt".to_string(), "modified"),
            ]
        );
        let file = Grant { kind: Kind::File, root: "edit.txt".into(), ..folder_grant("", Mode::Read) };
        let one = changes(&before, &after, &file, "edit.txt", &[]);
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].path.as_str(), one[0].change), ("", "modified"), "§2: a file grant's change has path ''");
        assert_eq!(one[0].version, Some(Hash::compute("test", b"2").to_hex()), "§6.3: the notice carries the new version");
        assert!(changes(&before, &before, &folder_grant("", Mode::Read), "", &[]).is_empty());
        let moved = snapshot(&listing(&[("keep.txt", b"k"), ("old/deep/x", b"x"), ("renamed.txt", b"1")], &[]));
        let m = changes(&before, &moved, &folder_grant("", Mode::Read), "", &[("edit.txt".into(), "renamed.txt".into())]);
        let ends: Vec<_> = m.iter().map(|c| (c.path.as_str(), c.change, c.from.as_deref(), c.to.as_deref())).collect();
        assert_eq!(
            ends,
            [("edit.txt", "disappeared", None, Some("renamed.txt")), ("renamed.txt", "appeared", Some("edit.txt"), None)],
            "§6.5: each end of a move names the other"
        );
    }

    /// BR-10 (HOST-FILES §3, §4): a watch re-reads its grant; a take-back and
    /// a move made anywhere reach the app as the two root items.
    #[test]
    fn a_watch_is_told_when_its_grant_is_taken_back_or_follows_a_move() {
        let held = Grant { kind: Kind::File, ..folder_grant("notes/a.txt", Mode::Read) };
        assert_eq!(regrant(&held, Some(held.clone()), "notes/a.txt"), Regrant::Same);
        match regrant(&held, None, "notes/a.txt") {
            Regrant::TakenBack(c) => {
                assert_eq!((c.path.as_str(), c.change, c.why, c.kind), ("", "disappeared", Some("not-granted"), Kind::File));
                assert_eq!(c.name, None);
            }
            other => panic!("a missing grant is a take-back: {other:?}"),
        }
        let moved = Grant { root: "archive/b.txt".into(), ..held.clone() };
        match regrant(&held, Some(moved.clone()), "notes/a.txt") {
            Regrant::Moved { grant, at, item } => {
                assert_eq!((grant, at.as_str()), (moved, "archive/b.txt"));
                assert_eq!((item.path.as_str(), item.change, item.name.as_deref(), item.why), ("", "appeared", Some("b.txt"), None));
            }
            other => panic!("a re-rooted grant is a move: {other:?}"),
        }
        // A folder grant watched below its root keeps the same place under the new root.
        let dir = folder_grant("src", Mode::Write);
        let to = Grant { folder: "other".into(), root: "code/src".into(), ..dir.clone() };
        match regrant(&dir, Some(to), "src/lib") {
            Regrant::Moved { at, item, .. } => assert_eq!((at.as_str(), item.name.as_deref()), ("code/src/lib", Some("src"))),
            other => panic!("{other:?}"),
        }
    }

    /// `B-128` item 2: the person sees each app's grant on the row it was given
    /// for — once, never on the rows under it.
    #[test]
    fn a_grant_is_listed_on_the_row_it_was_given_for() {
        let all = vec![
            ("pub-editor".to_string(), Grant { kind: Kind::File, ..folder_grant("notes/a.txt", Mode::Write) }),
            ("pub-viewer".to_string(), folder_grant("notes", Mode::Read)),
            ("pub-viewer".to_string(), folder_grant("", Mode::Read)),
            ("pub-other".to_string(), Grant { folder: "elsewhere".into(), ..folder_grant("notes", Mode::Read) }),
        ];
        let keys = |at| grants_at(&all, FOLDER, at).map(|(k, _)| k.as_str()).collect::<Vec<_>>();
        assert_eq!(keys("notes/a.txt"), ["pub-editor"]);
        assert_eq!(keys("notes"), ["pub-viewer"], "the other folder's `notes` is not this one");
        assert_eq!(keys(""), ["pub-viewer"]);
        assert!(keys("notes/b.txt").is_empty(), "a folder grant above is that folder's row");
    }

    #[test]
    fn a_move_plans_every_path_and_refuses_in_contract_order() {
        let snap = snapshot(&listing(&[("src/a.js", b"a"), ("src/lib/b.js", b"b"), ("README", b"r")], &[]));
        let plan = plan_move(&snap, "src", &snap, "code", true).unwrap();
        assert_eq!(
            plan,
            [
                ("src".into(), "code".into()),
                ("src/a.js".into(), "code/a.js".into()),
                ("src/lib".into(), "code/lib".into()),
                ("src/lib/b.js".into(), "code/lib/b.js".into()),
            ]
        );
        assert_eq!(plan_move(&snap, "nope", &snap, "x", true), Err(Reason::NotFound));
        assert_eq!(plan_move(&snap, "src/a.js", &snap, "README", true), Err(Reason::Exists));
        assert_eq!(plan_move(&snap, "src", &snap, "src/lib/deeper", true), Err(Reason::BadPath), "a folder into itself");
        assert_eq!(plan_move(&snap, "src/a.js", &snap, "README/a.js", true), Err(Reason::NotFolder));
        assert_eq!(plan_move(&snap, "", &snap, "x", true), Err(Reason::BadPath), "the root does not move");
    }

    #[test]
    fn a_grant_follows_what_it_names() {
        let file = Grant { kind: Kind::File, root: "src/a.js".into(), ..folder_grant("", Mode::Write) };
        let moved = follow(&file, FOLDER, "src", FOLDER, "code").unwrap();
        assert_eq!((moved.root.as_str(), moved.handle.as_str()), ("code/a.js", "h1"), "same handle, new root");
        assert_eq!(follow(&file, FOLDER, "other", FOLDER, "x"), None);
        assert_eq!(follow(&file, "ffffffffffffffffffffffffffffffff", "src", FOLDER, "x"), None, "another folder's move");
    }

    #[test]
    fn media_is_declared_else_guessed_by_name_at_display() {
        assert_eq!(media_for("notes/a.txt", None), "text/plain");
        assert_eq!(media_for("a.TXT", None), "text/plain");
        assert_eq!(media_for("a.txt", Some("text/markdown")), "text/markdown", "a declaration wins");
        assert_eq!(media_for("noext", None), UNKNOWN_MEDIA);
    }

    #[test]
    fn every_request_has_its_reply_name() {
        for (req, rep) in [(MSG_PICK, MSG_PICKED), (MSG_STAT, MSG_INFO), (MSG_READ, MSG_DATA), (MSG_WATCH, MSG_DONE)] {
            assert_eq!(reply_type(req), Some(rep));
        }
        assert_eq!(reply_type(MSG_CHANGED), None, "host → app only");
    }

    // ── the shared change operations (`B-131`) ─────────────────────────────

    #[derive(Default)]
    struct Mem(std::cell::RefCell<BTreeMap<String, Entity>>);

    impl FsTree for Mem {
        fn get(&self, path: &str) -> Option<Entity> {
            self.0.borrow().get(path).cloned()
        }
        fn list(&self, prefix: &str) -> Vec<String> {
            self.0.borrow().keys().filter(|k| k.starts_with(prefix)).cloned().collect()
        }
        fn content_get(&self, _hash: &entity_hash::Hash) -> Option<Entity> {
            None
        }
        fn put_detached(&self, path: String, entity: Entity) {
            self.0.borrow_mut().insert(path, entity);
        }
        fn remove_detached(&self, path: String) {
            self.0.borrow_mut().remove(&path);
        }
        fn remove_over(&self, path: String, expected: Hash) -> CreateFuture {
            let bound = self.0.borrow().get(&path).is_some_and(|e| e.content_hash == expected);
            if bound {
                self.0.borrow_mut().remove(&path);
            }
            Box::pin(std::future::ready(Ok(bound)))
        }
        fn create(&self, path: String, entity: Entity) -> CreateFuture {
            let free = !self.0.borrow().contains_key(&path);
            if free {
                self.0.borrow_mut().insert(path, entity);
            }
            Box::pin(std::future::ready(Ok(free)))
        }
    }

    /// Plan a move and carry it out.
    async fn mv(m: &Mem, from: &str, at: &str, to_folder: &str, to: &str) -> Result<(), Reason> {
        let (_, change) = move_entry(m, ME, from, at, to_folder, to)?;
        apply(m, change).await
    }

    async fn mkdir(m: &Mem, folder: &str, at: &str) -> Result<(), Reason> {
        apply(m, make_directory(m, ME, folder, at)?).await
    }

    const ME: &str = "2KaME";

    fn mem(files: &[(&str, &str)]) -> Mem {
        let m = Mem::default();
        for (folder, rel) in files {
            m.put_detached(crate::domain::files::person_files::file_path(ME, folder, rel), rec(rel.as_bytes()).entry().to_entity().unwrap());
        }
        m
    }

    fn paths(m: &Mem, folder: &str) -> Vec<String> {
        let prefix = crate::domain::files::person_files::folder_prefix(ME, folder);
        m.list(&prefix).into_iter().map(|p| p.strip_prefix(&prefix).unwrap().to_string()).collect()
    }

    /// A14-2: a declaration is keyed by the entry inside one folder, so a rename
    /// finds it with no write — and a move to another folder carries the one a
    /// reader shows, or the file arrives with no time (`B-328` step 3).
    /// **Falsify:** drop `carried_declaration` from `move_entry` and `f2` shows 0.
    #[tokio::test]
    async fn a_move_to_another_folder_carries_the_writers_time_and_a_rename_writes_none() {
        use crate::domain::files::person_files::{declared_prefix, file_path, floor_key, folder_prefix, Declaration, DECLARED_DIR};
        let m = mem(&[("f1", "a.txt"), ("f2", "keep.txt")]);
        let key = floor_key(&m.get(&file_path(ME, "f1", "a.txt")).unwrap()).unwrap();
        let declared = Declaration { media_type: None, modified_at: Some(77) }.to_entity().unwrap();
        let at = |folder: &str| format!("{}{}", declared_prefix(&folder_prefix(ME, folder), &key), floor_key(&declared).unwrap());
        m.put_detached(at("f1"), declared.clone());
        let declarations = |folder: &str| m.list(&format!("{}{DECLARED_DIR}", folder_prefix(ME, folder))).len();

        mv(&m, "f1", "a.txt", "f1", "b.txt").await.unwrap();
        assert_eq!(declarations("f1"), 1, "a rename wrote a declaration");
        mv(&m, "f1", "b.txt", "f2", "b.txt").await.unwrap();
        assert_eq!(m.get(&at("f2")), Some(declared), "the move left the writer's time behind");
        assert_eq!(folder_snapshot(&m, ME, "f2").unwrap()["b.txt"].mtime, 77);
    }

    #[tokio::test]
    async fn a_rename_keeps_the_version_and_the_apps_grant_follows() {
        let m = mem(&[("f1", "trip/a.txt"), ("f1", "trip/b.txt")]);
        let before = m.get(&crate::domain::files::person_files::file_path(ME, "f1", "trip/a.txt")).unwrap();
        let g = Grant { handle: "h9".into(), folder: "f1".into(), root: "trip".into(), kind: Kind::Folder, mode: Mode::Write, granted_at: 1 };
        let gpath = grant_path(ME, "wordsmith-0123", "h9");
        m.put_detached(gpath.clone(), g.to_entity().unwrap());

        mv(&m, "f1", "trip", "f1", "holiday").await.unwrap();

        assert_eq!(paths(&m, "f1"), vec!["holiday/a.txt", "holiday/b.txt"]);
        assert_eq!(m.get(&crate::domain::files::person_files::file_path(ME, "f1", "holiday/a.txt")), Some(before), "the record moves, so the version is kept");
        let followed = Grant::from_entity(&m.get(&gpath).unwrap()).unwrap();
        assert_eq!(followed.root, "holiday", "an app's grant follows a rename made by the person");
    }

    #[tokio::test]
    async fn moving_the_last_file_out_leaves_its_directory_and_a_move_across_folders_lands() {
        let m = mem(&[("f1", "trip/a.txt"), ("f2", "keep.txt")]);
        mv(&m, "f1", "trip/a.txt", "f2", "a.txt").await.unwrap();
        assert_eq!(paths(&m, "f1"), vec!["trip"], "the emptied directory stays, as a record");
        assert_eq!(paths(&m, "f2"), vec!["a.txt", "keep.txt"]);
        assert_eq!(mv(&m, "f2", "a.txt", "f2", "keep.txt").await, Err(Reason::Exists));
        assert_eq!(mv(&m, "f1", "trip", "f1", "trip/inner").await, Err(Reason::BadPath));
    }

    /// ⛔ F-6: **a move across folders carries delivery only where there was
    /// some.** A file whose bytes arrived in the folder it leaves still opens in
    /// the one it lands in; one that never had any gains none by moving.
    #[tokio::test]
    async fn a_move_across_folders_carries_what_was_delivered_and_nothing_else() {
        use crate::domain::files::person_files::{delivered_entity, delivered_path};
        let m = mem(&[("f1", "a.txt"), ("f1", "b.txt"), ("f2", "keep.txt")]);
        let (a, b) = (rec(b"a.txt"), rec(b"b.txt"));
        m.put_detached(delivered_path(ME, "f1", &a.content), delivered_entity().unwrap());
        mv(&m, "f1", "a.txt", "f2", "a.txt").await.unwrap();
        mv(&m, "f1", "b.txt", "f2", "b.txt").await.unwrap();
        assert!(m.get(&delivered_path(ME, "f2", &a.content)).is_some(), "a delivered file lost its bytes by moving");
        assert!(m.get(&delivered_path(ME, "f2", &b.content)).is_none(), "an undelivered file gained bytes by moving");
    }

    #[tokio::test]
    async fn a_rename_in_place_writes_no_record_for_the_parent() {
        let m = mem(&[("f1", "trip/a.txt")]);
        mv(&m, "f1", "trip/a.txt", "f1", "trip/b.txt").await.unwrap();
        assert_eq!(paths(&m, "f1"), vec!["trip/b.txt"]);
    }

    #[tokio::test]
    async fn a_directory_is_made_and_removed_with_everything_under_it() {
        let m = mem(&[("f1", "a.txt")]);
        mkdir(&m, "f1", "new").await.unwrap();
        mkdir(&m, "f1", "new").await.unwrap();
        assert_eq!(mkdir(&m, "f1", "a.txt").await, Err(Reason::NotFolder));
        assert_eq!(mkdir(&m, "f1", "a.txt/x").await, Err(Reason::NotFolder));
        assert_eq!(paths(&m, "f1"), vec!["a.txt", "new"]);
        m.put_detached(crate::domain::files::person_files::file_path(ME, "f1", "new/b.txt"), rec(b"b").entry().to_entity().unwrap());
        apply(&m, remove_entry(&m, ME, "f1", "new").unwrap()).await.unwrap();
        assert_eq!(paths(&m, "f1"), vec!["a.txt"]);
        assert_eq!(remove_entry(&m, ME, "f1", "gone").err(), Some(Reason::NotFound));
        assert_eq!(remove_entry(&m, ME, "nope", "a.txt").err(), Some(Reason::NotFound));
    }
    /// ⛔ `B-193` R2: a file bound by another tab, or by folder sync, after this
    /// tab's snapshot — the mirror has not caught up — is never written over.
    #[tokio::test]
    async fn a_file_bound_after_the_snapshot_is_never_written_over() {
        let theirs = rec(b"theirs").entry().to_entity().unwrap();
        let notes = crate::domain::files::person_files::file_path(ME, "f1", "notes.md");

        let m = mem(&[("f1", "draft.md")]);
        let (_, change) = move_entry(&m, ME, "f1", "draft.md", "f1", "notes.md").unwrap();
        m.put_detached(notes.clone(), theirs.clone());
        assert_eq!(apply(&m, change).await, Err(Reason::Exists));
        assert_eq!(m.get(&notes), Some(theirs.clone()), "the other tab's file is still bound");
        assert_eq!(paths(&m, "f1"), vec!["draft.md", "notes.md"], "and nothing moved");

        let m = mem(&[("f1", "a.txt")]);
        let change = make_directory(&m, ME, "f1", "notes.md").unwrap();
        m.put_detached(notes.clone(), theirs.clone());
        assert_eq!(apply(&m, change).await, Err(Reason::Exists));
        assert_eq!(m.get(&notes), Some(theirs), "a directory record never goes over a file");
    }

    /// ⭐ `B-232` item 8: **a directory at the top becomes a folder of its
    /// own** — its files at the new folder's top, its subdirectories with them,
    /// nothing left where it was (no emptied-directory record), the rest of the
    /// old folder untouched, every record the same record, and an app's grant
    /// on the directory now on the whole new folder.
    #[tokio::test]
    async fn a_directory_at_the_top_becomes_a_folder_of_its_own_and_leaves_nothing_behind() {
        let m = mem(&[("hub", "Pictures/a.jpg"), ("hub", "Pictures/2024/b.jpg"), ("hub", "notes.md"), ("pics", ".folder")]);
        let dir_record = crate::domain::files::person_files::file_path(ME, "hub", "Pictures");
        m.put_detached(dir_record.clone(), crate::domain::files::person_files::directory_entity().unwrap());
        let a = m.get(&crate::domain::files::person_files::file_path(ME, "hub", "Pictures/a.jpg")).unwrap();
        let g = Grant { handle: "h9".into(), folder: "hub".into(), root: "Pictures".into(), kind: Kind::Folder, mode: Mode::Write, granted_at: 1 };
        let gpath = grant_path(ME, "viewer-0123", "h9");
        m.put_detached(gpath.clone(), g.to_entity().unwrap());

        apply(&m, lift_directory(&m, ME, "hub", "Pictures", "pics").unwrap()).await.unwrap();

        assert_eq!(paths(&m, "hub"), vec!["notes.md"], "nothing left where it was, and the rest untouched");
        assert_eq!(paths(&m, "pics"), vec![".folder", "2024/b.jpg", "a.jpg"]);
        assert_eq!(m.get(&crate::domain::files::person_files::file_path(ME, "pics", "a.jpg")), Some(a), "the same record, so the same version");
        let followed = Grant::from_entity(&m.get(&gpath).unwrap()).unwrap();
        assert_eq!((followed.folder.as_str(), followed.root.as_str()), ("pics", ""), "the app's grant is on the whole new folder");

        let m = mem(&[("hub", "notes.md"), ("pics", ".folder")]);
        assert_eq!(lift_directory(&m, ME, "hub", "notes.md", "pics").err(), Some(Reason::NotFolder));
        assert_eq!(lift_directory(&m, ME, "hub", "gone", "pics").err(), Some(Reason::NotFound));
        assert_eq!(lift_directory(&m, ME, "hub", "a/b", "pics").err(), Some(Reason::BadPath), "only a directory at the top");
    }

    /// A directory move that meets a taken path part-way takes back what it
    /// had already created: all of it moves, or none of it does.
    #[tokio::test]
    async fn a_move_that_meets_a_taken_path_part_way_moves_nothing() {
        let m = mem(&[("f1", "trip/a.txt"), ("f1", "trip/b.txt")]);
        let (_, change) = move_entry(&m, ME, "f1", "trip", "f1", "holiday").unwrap();
        m.put_detached(crate::domain::files::person_files::file_path(ME, "f1", "holiday/b.txt"), rec(b"theirs").entry().to_entity().unwrap());
        assert_eq!(apply(&m, change).await, Err(Reason::Exists));
        assert_eq!(paths(&m, "f1"), vec!["holiday/b.txt", "trip/a.txt", "trip/b.txt"]);
    }

    /// ⛔ **`B-198`, red first:** folder sync lands a newer version of the file
    /// after the person pressed Move. It stays where it is, the move takes back
    /// its copy of the older one, and the change answers what is there now.
    #[tokio::test]
    async fn a_move_never_unbinds_a_version_that_landed_after_the_press() {
        let draft = crate::domain::files::person_files::file_path(ME, "f1", "draft.md");
        let m = mem(&[("f1", "draft.md")]);
        let (_, change) = move_entry(&m, ME, "f1", "draft.md", "f1", "notes.md").unwrap();
        let newer = rec(b"newer, from the other end");
        m.put_detached(draft.clone(), newer.entry().to_entity().unwrap());
        assert_eq!(apply(&m, change).await, Err(Reason::Conflict(Some(version_of(&newer)))));
        assert_eq!(m.get(&draft), Some(newer.entry().to_entity().unwrap()), "the newer version is still bound");
        assert_eq!(paths(&m, "f1"), vec!["draft.md"], "and the older copy was taken back");
    }

    /// ⛔ `B-198`: a directory move where one file changed part-way moves the
    /// rest, leaves the changed one where it is, and says so.
    #[tokio::test]
    async fn a_directory_move_leaves_a_file_that_changed_where_it_is() {
        let b = crate::domain::files::person_files::file_path(ME, "f1", "trip/b.txt");
        let m = mem(&[("f1", "trip/a.txt"), ("f1", "trip/b.txt")]);
        let (_, change) = move_entry(&m, ME, "f1", "trip", "f1", "holiday").unwrap();
        let newer = rec(b"b, edited at the other end");
        m.put_detached(b.clone(), newer.entry().to_entity().unwrap());
        assert_eq!(apply(&m, change).await, Err(Reason::Conflict(Some(version_of(&newer)))));
        assert_eq!(paths(&m, "f1"), vec!["holiday/a.txt", "trip/b.txt"]);
        assert_eq!(m.get(&b), Some(newer.entry().to_entity().unwrap()));
    }

    /// ⛔ `B-198`: removing a file, or a directory, unbinds only what the
    /// person saw. A version that landed since is kept.
    #[tokio::test]
    async fn a_remove_never_unbinds_a_version_that_landed_after_the_press() {
        let a = crate::domain::files::person_files::file_path(ME, "f1", "a.txt");
        let m = mem(&[("f1", "a.txt"), ("f1", "keep.txt")]);
        let change = remove_entry(&m, ME, "f1", "a.txt").unwrap();
        let newer = rec(b"a, newer");
        m.put_detached(a.clone(), newer.entry().to_entity().unwrap());
        assert_eq!(apply(&m, change).await, Err(Reason::Conflict(Some(version_of(&newer)))));
        assert_eq!(m.get(&a), Some(newer.entry().to_entity().unwrap()), "the newer version is still bound");

        let b = crate::domain::files::person_files::file_path(ME, "f1", "dir/b.txt");
        let m = mem(&[("f1", "dir/a.txt"), ("f1", "dir/b.txt"), ("f1", "keep.txt")]);
        let change = remove_entry(&m, ME, "f1", "dir").unwrap();
        m.put_detached(b.clone(), rec(b"b, newer").entry().to_entity().unwrap());
        assert!(matches!(apply(&m, change).await, Err(Reason::Conflict(Some(_)))));
        assert_eq!(paths(&m, "f1"), vec!["dir/b.txt", "keep.txt"], "the rest went, the newer file stayed");
    }
}
