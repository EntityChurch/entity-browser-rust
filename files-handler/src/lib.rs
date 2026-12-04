//! **The person's files serve their own bytes** — a handler at [`PATTERN`]
//! that answers `get-request` on a file's tree path (`B-189`,
//! `DESIGN-2026-11-22-a-…`).
//!
//! ## What it is
//!
//! `EXTENSION-CONTENT` §4.1: *"A client that has a capability for a handler's
//! path can access the content that handler manages — no additional
//! content-specific capabilities are needed."* §4.2 names the operation,
//! `<handler>:get-request {blob_hash, hashes}` → `system/content/content-response`.
//! LOCAL-FILES v1.6 R2 §3.2 builds the same road for a mounted folder; this is
//! that road for a folder whose home is the tree (`APP-CONVENTION-FILES`).
//!
//! ⇒ **The permission is the tree's.** The request's resource is the file's
//! path, `/{owner}/files/{id}/{rel}`, and the dispatcher checks the caller's
//! grant on that path **before this body runs**. A share of one folder grants
//! this handler's `get-request` on that folder's prefix and nothing in
//! `system/content`, so knowing a hash grants nothing: a path in another folder
//! is refused at dispatch, and another folder's blob asked through a path you
//! hold is `missing`.
//!
//! ## What the body checks, and only this
//!
//! 1. The entity bound at the path is an `app/files/file` record — else `404`.
//! 2. The record's `content` is the `blob_hash` asked — else every hash asked
//!    is `missing`.
//! 3. Every requested hash is that blob or one of its chunks — else that hash
//!    is `missing`.
//!
//! Held, admissible entities are `included`; the rest are `missing` (CONTENT
//! §4.2). ⛔ **An inadmissible hash is answered exactly as a hash not held**
//! (core `-L` L2; `APP-CONVENTION-FILES` A5-1, arch's `A-23b-1`): not `409`, not
//! `400`, and a record whose blob is not held here is `missing` too, not `404`,
//! so the answer never tells *not yours* from *not here*. Only *no file at
//! that path* is `404`: the caller can read the path, so it discloses nothing.
//!
//! ⛔ **F-6 — the membership check trusts the record bound at the path**
//! (LOCAL-FILES v1.6 §3.2 item 3 asks for the handler's OWN record instead).
//! That holds while only this host binds under `files/`, with the bytes
//! delivered: placement, `x-fs` through the host, and `pull` from a peer the
//! person chose to sync with — see `person_files`' module doc, *F-6*. **The day
//! a grant carries a write under `files/`, someone could bind a record naming
//! another folder's blob and read it through this handler.** The gate is
//! `share`'s `a_grant_is_read_only_and_the_set_names_every_handler_it_needs`,
//! which allow-lists a folder share's operations; the lasting answer is writes
//! through this handler (`B-189` S6).
//!
//! ⚠ **Registered at boot, asynchronously** on the Direct arm (`shell/app`): a peer that
//! authenticates in the moment before it lands has the byte grant dropped by the
//! kernel's advertisement filter until it re-handshakes.
//!
//! ## Both arms, one body
//!
//! This is its own package so the two arms register the **same** handler: the
//! app installs it on a Direct peer with [`install_on`], and the Worker binary
//! (`worker/`) hands [`install_on`] to `entity-wasm-worker-host` as a
//! `HandlerFactory`, which runs it on the Worker's Init primary before `Ready`
//! when the main thread names [`PATTERN`] in `InitParams.handlers`. Nothing
//! here names the app, so the Worker does not link the app library (P8).

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use entity_capability::{GrantEntry, IdScope, PathScope};
use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, Value};
use entity_entity::Entity;
use entity_handler::{
    error_entity, require_single_resource_path, HandlerContext, HandlerResult, STATUS_BAD_REQUEST,
    STATUS_INTERNAL_ERROR, STATUS_NOT_FOUND,
};
use entity_hash::Hash;
use entity_sdk::register_handler::{HandlerBody, HandlerSpec, OperationSpec, RegisteredHandler};

use entity_sdk::PeerContext;

/// Where the handler is bound: `/{owner}/app/files`. ⚠ **A prototype name** —
/// `APP-CONVENTION-FILES` names no handler yet, and a second host reads our
/// folders only if it asks the same one (`-22-c` to arch).
pub const PATTERN: &str = "app/files";

/// The operation — CONTENT §4.2's convention, LOCAL-FILES v1.6's name.
pub const GET_REQUEST: &str = "get-request";

/// The request's type, `{handler}/get-request` as LOCAL-FILES spells it.
pub const GET_REQUEST_TYPE: &str = "app/files/get-request";

/// The answer's type (CONTENT §4.2).
pub const CONTENT_RESPONSE: &str = "system/content/content-response";

/// Payload bytes one answer carries before the rest are `missing` (CONTENT §4.2's
/// frame budget). The follower asks a few chunks at a time
/// (`file_offer::FETCH_BATCH`), so this binds only a caller asking for more.
const FRAME_BUDGET: usize = 8 * 1024 * 1024;

/// `entity://{owner}/app/files` — what a reader dispatches to.
pub fn handler_uri(owner: &str) -> String {
    format!("entity://{owner}/{PATTERN}")
}

/// The grant entry that lets `grantee` read the bytes of every file under
/// `prefix` (a folder's `files/{id}/`) — **the share's byte grant**, beside the
/// `system/tree` `get`/`list` it already grants on the same prefix.
pub fn read_grant(prefix: &str) -> GrantEntry {
    let p = if prefix.ends_with('/') { prefix.to_string() } else { format!("{prefix}/") };
    GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![PATTERN.to_string()]),
        resources: PathScope::new(vec![format!("{p}*")]),
        operations: IdScope::new(vec![GET_REQUEST.to_string()]),
        peers: None,
        constraints: None,
        allowances: None,
    }
}

/// `get-request` params: the blob the caller expects at the path, and the
/// hashes it wants (the blob itself, its chunks).
pub fn get_request_params(blob: &Hash, hashes: &[Hash]) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![
        (text("blob_hash"), ecf_bytes(blob.to_bytes())),
        (text("hashes"), Value::Array(hashes.iter().map(|h| ecf_bytes(h.to_bytes())).collect())),
    ]));
    Entity::new(GET_REQUEST_TYPE, data).map_err(|e| format!("get-request params: {e}"))
}

/// Register the handler on a peer's own context, on either arm. **Hold the returned
/// handle for the peer's lifetime** — dropping it unregisters.
pub async fn install_on(ctx: &Arc<PeerContext>, peer_id: &str) -> Result<RegisteredHandler, String> {
    let spec = HandlerSpec::new(
        PATTERN,
        "files",
        vec![OperationSpec::new(GET_REQUEST).with_input(GET_REQUEST_TYPE).with_output(CONTENT_RESPONSE)],
    )
    .with_description("the person's files: a file's bytes, to a caller who may read its path");
    let body = body(Arc::downgrade(ctx), peer_id.to_string());
    ctx.register_handler(spec, body).await.map_err(|e| format!("files handler: {e}"))
}

/// The body. **Weak**, because the handler lives in the peer's own registry: a
/// strong reference would keep the peer alive through its own handler.
fn body(peer: Weak<PeerContext>, local_pid: String) -> HandlerBody {
    Arc::new(move |ctx: &HandlerContext| {
        let path = require_single_resource_path(ctx.resource_target.as_ref(), &local_pid, "app/files:get-request (the file's path)");
        let params = decode_params(&ctx.params);
        let peer = peer.upgrade();
        Box::pin(async move {
            let path = match path {
                Ok(p) => p,
                Err(refused) => return Ok(refused),
            };
            let (blob_hash, hashes) = match params {
                Ok(v) => v,
                Err(why) => {
                    tracing::debug!(%why, "app/files:get-request: refused, invalid params");
                    return Ok(refuse(STATUS_BAD_REQUEST, "invalid_params", &why));
                }
            };
            let Some(peer) = peer else {
                return Ok(refuse(STATUS_INTERNAL_ERROR, "internal_error", "the peer is gone"));
            };
            Ok(serve(&peer, &path, &blob_hash, &hashes).await)
        })
    })
}

/// Steps 1–3 of the module doc, then the answer. The peer's own store: the
/// dispatcher checked the caller's grant on `path` before this body ran.
async fn serve(peer: &PeerContext, path: &str, blob_hash: &Hash, hashes: &[Hash]) -> HandlerResult {
    let not_found = || refuse(STATUS_NOT_FOUND, "file_not_found", "no file at that path");
    let unreadable = |what: &str, e: &dyn std::fmt::Display| {
        refuse(STATUS_INTERNAL_ERROR, "storage_error", &format!("{what} is held and could not be read: {e}"))
    };

    // 1. The record at the path.
    let record = match peer.store().load(path).await {
        Ok(Some(entity)) => entity,
        Ok(None) => return not_found(),
        Err(e) => return unreadable("the record", &e),
    };
    let Ok(record) = FileRecord::from_entity(&record) else {
        return not_found();
    };

    // 2. The blob is the one the record names — else nothing is admissible.
    if record.content != *blob_hash {
        return answer(Vec::new(), hashes.iter().map(|h| ecf_bytes(h.to_bytes())).collect(), HashMap::new());
    }
    let blob = match peer.store().load_by_hash(blob_hash).await {
        Ok(Some(b)) => b,
        Ok(None) => return answer(Vec::new(), hashes.iter().map(|h| ecf_bytes(h.to_bytes())).collect(), HashMap::new()),
        Err(e) => return unreadable("the blob", &e),
    };
    let chunks = match entity_content::blob_entity_chunk_hashes(&blob) {
        Ok((_, chunks)) => chunks,
        Err(e) => return unreadable("the blob", &e),
    };

    let mut found = Vec::new();
    let mut missing = Vec::new();
    let mut included: HashMap<Hash, Entity> = HashMap::new();
    let mut used = 0usize;
    for h in hashes {
        // 3. A hash that is neither the blob nor one of its chunks.
        if h != blob_hash && !chunks.contains(h) {
            missing.push(ecf_bytes(h.to_bytes()));
            continue;
        }
        let entity = if h == blob_hash {
            Some(blob.clone())
        } else {
            match peer.store().load_by_hash(h).await {
                Ok(e) => e,
                Err(e) => return unreadable("a chunk", &e),
            }
        };
        match entity {
            Some(e) if used + e.data.len() <= FRAME_BUDGET || included.is_empty() => {
                used += e.data.len();
                found.push(ecf_bytes(h.to_bytes()));
                included.insert(*h, e);
            }
            _ => missing.push(ecf_bytes(h.to_bytes())),
        }
    }
    answer(found, missing, included)
}

/// The `content-response`: `found` / `missing`, the found entities `included`.
fn answer(found: Vec<Value>, missing: Vec<Value>, included: HashMap<Hash, Entity>) -> HandlerResult {
    let data = to_ecf(&Value::Map(vec![
        (text("found"), Value::Array(found)),
        (text("missing"), Value::Array(missing)),
    ]));
    match Entity::new(CONTENT_RESPONSE, data) {
        Ok(result) => HandlerResult::ok_with_included(result, included),
        Err(e) => refuse(STATUS_INTERNAL_ERROR, "internal_error", &e.to_string()),
    }
}

fn refuse(status: u32, code: &str, message: &str) -> HandlerResult {
    HandlerResult::error(status, error_entity(code, message))
}

fn decode_params(params: &Entity) -> Result<(Hash, Vec<Hash>), String> {
    if params.entity_type != GET_REQUEST_TYPE {
        return Err(format!("expected {GET_REQUEST_TYPE}, got {}", params.entity_type));
    }
    let value: Value = ciborium::from_reader(params.data.as_slice()).map_err(|e| format!("params: {e}"))?;
    let field = |key: &str| value.as_map().and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v));
    let hash = |v: &Value| v.as_bytes().ok_or("a hash is not a bstr").and_then(|b| Hash::from_bytes(b).map_err(|_| "a hash does not decode"));
    let blob = hash(field("blob_hash").ok_or("blob_hash required")?)?;
    let hashes = field("hashes")
        .and_then(Value::as_array)
        .ok_or("hashes required")?
        .iter()
        .map(hash)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((blob, hashes))
}

// ---------------------------------------------------------------------------
// F-2 — the file record (`APP-CONVENTION-FILES`), which the body reads at the
// path. Here, not in the app, so both arms decode it with one decoder; the app's
// `person_files` re-exports it.
// ---------------------------------------------------------------------------

/// `app/files/file` — a file record, bound at the file's path (F-2).
pub const FILE_TYPE: &str = "app/files/file";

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
    /// *decode* calls theirs ([`Self::from_entity`]).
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

/// The CBOR body of an entity whose type must be `expected` (F-8).
pub fn body_of(entity: &Entity, expected: &str) -> Result<Value, String> {
    if entity.entity_type != expected {
        return Err(format!("not a {expected}: {}", entity.entity_type));
    }
    ciborium::from_reader(entity.data.as_slice()).map_err(|e| format!("cbor: {e}"))
}

pub fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_map()?.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v)
}
