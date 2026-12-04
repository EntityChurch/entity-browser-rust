//! `file_offer` — a browser peer as the **serving** side of a file transfer.
//!
//! Everything else in the transfer path already exists and is transport-
//! agnostic: upload (`dom/file_transfer.rs` → `Action::UploadFile` → op
//! `write`), browse (`list`), download-to-device (`ops::download`). What a
//! browser could not do is *be the counterpart* — all three target
//! `entity://{peer}/local/files`, and `entity-local-files` is
//! `#![cfg(not(target_arch = "wasm32"))]`, mounted by the Tauri backend. Two
//! browsers had nobody to receive.
//!
//! The receiving surface is a different handler, not new code: `system/content`
//! (`ingest` §6.3 / `get` §6.2) is registered on **every** peer — it rides the
//! `content` feature, which we enable for the native peer and the wasm SDK
//! alike. It is chunked, hash-addressed and frame-budgeted. So this module is a
//! swap and a name:
//!
//! - **Offer (sender).** Chunk the bytes locally (`entity_content`, §3.2 fixed),
//!   `ingest` the blob + chunks into our own `system/content` namespace, then
//!   publish a small **manifest** entity in *our* app namespace
//!   (`app/entity-browser/offers/{blob-hex}`) carrying name/size/blob/from.
//!   Content is hash-addressed; the manifest is what gives a hash a filename.
//! - **Pull (receiver).** List the sender's offers over `system/tree`, then walk
//!   the blob's closure with `system/content:get` and `reassemble` the bytes.
//!
//! **Pull, not push** (`PLAN-2026-08-16` §2b decision 1): the sender ingests
//! into its *own* store and advertises; the receiver fetches. It needs only a
//! **read** grant rather than letting a stranger write into your tree, reuses
//! the reassembly `ops::download` already does, and the accept/decline moment
//! comes for free.
//!
//! **Transport-immaterial by construction.** Every call here goes through
//! `Peers::execute`, which dispatches over whatever pooled connection reaches
//! the target — a WebRTC data channel exactly as readily as a WebSocket. There
//! is no branch on transport in this file, and there must never be one.
//!
//! **Arm-agnostic by construction.** Every call goes through
//! [`DispatchHandle`], which branches on the arm exactly once, in one file —
//! there is no `store()`, no `PeerContext`, no `ContentStore` off the peer
//! here, so a Worker-arm peer offers files the same way a Direct-arm one does.
//! The only `ContentStore` in this module is a private in-memory scratch store
//! used to chunk and to reassemble. The handle is also what makes these flows
//! *spawnable*: they are sequential (list → read each, blob → its chunks), so
//! they keep dispatching after their first `.await`, which a borrowed `&Peers`
//! cannot survive.
//!
//! ## The closure walk (why `pull` is two round-trips, not one)
//!
//! `system/content:get` returns exactly the hashes you ask for. The blob
//! manifest names its chunks, so the receiver must fetch the blob first, decode
//! its chunk list, then fetch the chunks — in batches, because the response has
//! a frame budget (16 MiB default) and the handler moves the overflow to
//! `missing` for the requester to re-ask. Upstream has this sequencer
//! (`entity_content::ensure_closure`), but it takes a `&dyn Dispatcher`, which
//! only the Direct arm can produce; [`pull_offer`] is the same walk over
//! `Peers::execute` so both arms are served. `ops::download`'s "chunks may not
//! be inlined — the follow-up is a `system/content:get` round-trip" note names
//! exactly this loop.

use std::sync::Arc;

use entity_content::{blob_chunk_hashes_async, create_blob_fastcdc};
use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, Value};
use entity_entity::Entity;
use entity_hash::Hash;
use entity_store::{ContentStore, MemoryContentStore};

use crate::app_paths::{offer_path, offers_prefix, APP_ID};
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::remote_read::{empty_params, remote_execute, resource_opts};

/// Entity type of an offer manifest — our namespace, our shape
/// (`AGENTS.md`: path namespaces stay app-tier, not SDK).
pub const OFFER_TYPE: &str = "app/entity-browser/file-offer";

/// The `system/content` namespace offered files are ingested into. One
/// namespace for all offers: the manifest, not the namespace, is what
/// distinguishes files.
pub const NAMESPACE: &str = "files";

/// FastCDC target chunk size (CONTENT §3.6) — **the same chunker as sites, app
/// assets and the native `local/files` node** (1 MiB average, 256 KiB min, 2 MiB
/// max), so identical bytes are identical chunks on every road
/// (`DOMAIN-LOCAL-FILES` §6, `B-60`). Until 2026-11-11 this was a *fixed*
/// 256 KiB, chosen for one-shot transfer and inherited by the Files hub through
/// [`ingest_into`]: a person's files shared no chunk with anything else, and an
/// edit in the middle of a file moved every chunk after it.
pub const CHUNK_TARGET: usize = crate::base::site_format::CANONICAL_CHUNK_SIZE;

/// Chunks asked for per `system/content:get`. Four at the 1 MiB target keeps a
/// reply near ~4 MiB (8 MiB at the 2 MiB max), well inside the 16 MiB frame
/// budget and gentle on wasm memory. Not load-bearing for correctness: the
/// handler packs a reply to its frame budget and [`walk_closure`] re-asks for
/// whatever did not fit.
pub const FETCH_BATCH: usize = 4;

/// In [`crate::base::bytes`], below every module that checks it; re-exported so `file_offer::` callers
/// are unchanged.
pub use crate::base::bytes::{human_bytes, MAX_OFFER_BYTES};

/// One advertised file. `blob` is the content hash of its `system/content/blob`
/// manifest — the id under which the offer is published, so re-offering the
/// same bytes is an idempotent overwrite rather than a second row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOffer {
    pub name: String,
    pub size: u64,
    pub blob: Hash,
    /// The peer that offered it — carried in the manifest so a pulled file
    /// remembers where it came from even after the listing is gone.
    pub from: String,
    /// The app that handed this file to the host (`x-file`, [`crate::domain::apps::app_files`]),
    /// or `None` for a file a person offered themselves. See [`OfferSource`].
    pub source: Option<OfferSource>,
}

/// Which app produced an offered file.
///
/// **Encoded only when present**, under the manifest key [`SOURCE_KEY`]: a
/// file a person offered carries no such key, so every manifest written before
/// this field existed — and every one written without an app — keeps its exact
/// bytes and content hash. An older decoder ignores the key (unknown keys are
/// skipped), so a peer on an earlier build still lists the file.
///
/// `set` + `app` are the stable identity (the catalog's set and app id, the
/// same pair that keys the app's saves); `name` is the display name **as it
/// was when the file was kept**, carried so a reader on another peer — who may
/// not have that app installed at all — can still say where the file came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferSource {
    pub set: String,
    pub app: String,
    pub name: String,
}

/// The manifest key an [`OfferSource`] is encoded under.
pub const SOURCE_KEY: &str = "app";

impl FileOffer {
    /// The path segment this offer is published under (hex of the blob hash,
    /// which is already a safe single segment).
    pub fn id(&self) -> String {
        self.blob.to_hex()
    }
}

/// The inverse of [`FileOffer::id`] — an offer id back to its blob hash.
///
/// `to_hex` encodes the **whole wire form** (`[format varint || digest]`), so
/// this decodes to bytes and hands them to `Hash::from_bytes`, which is what
/// validates the format code. Lives beside `id()` so the pair cannot drift.
pub fn hash_from_id(id: &str) -> Result<Hash, String> {
    if !id.len().is_multiple_of(2) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("offer id is not hex: {id:?}"));
    }
    let bytes: Vec<u8> = (0..id.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&id[i..i + 2], 16).expect("validated as hex above"))
        .collect();
    Hash::from_bytes(&bytes).map_err(|e| format!("offer id is not a hash: {e}"))
}

// ---------------------------------------------------------------------------
// Manifest codec
// ---------------------------------------------------------------------------

/// Encode an offer as its manifest entity.
pub fn manifest_entity(offer: &FileOffer) -> Result<Entity, String> {
    manifest_entity_as(offer, OFFER_TYPE)
}

/// [`manifest_entity`] under another entity type. The body is shared with a file
/// an app kept privately (`crate::domain::files::kept_files`); the TYPE is what keeps the two
/// apart, so a private file can never decode as something we offer.
pub fn manifest_entity_as(offer: &FileOffer, entity_type: &str) -> Result<Entity, String> {
    let mut fields = vec![
        (text("name"), text(offer.name.clone())),
        (text("size"), integer(offer.size as i64)),
        (text("blob"), ecf_bytes(offer.blob.to_bytes())),
        (text("from"), text(offer.from.clone())),
    ];
    // Absent, not empty, for a person's own file: see [`OfferSource`].
    if let Some(src) = &offer.source {
        fields.push((
            text(SOURCE_KEY),
            Value::Map(vec![
                (text("set"), text(src.set.clone())),
                (text("id"), text(src.app.clone())),
                (text("name"), text(src.name.clone())),
            ]),
        ));
    }
    let data = to_ecf(&Value::Map(fields));
    Entity::new(entity_type, data).map_err(|e| format!("file manifest: {e}"))
}

/// Decode a manifest entity. `None` for a wrong type or any malformed body —
/// a stranger's tree is untrusted input, so this never panics and never
/// half-fills an offer.
pub fn decode_manifest(entity: &Entity) -> Option<FileOffer> {
    decode_manifest_as(entity, OFFER_TYPE)
}

/// [`decode_manifest`] for another entity type; `None` for any other type.
pub fn decode_manifest_as(entity: &Entity, entity_type: &str) -> Option<FileOffer> {
    if entity.entity_type != entity_type {
        return None;
    }
    let value: Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let map = value.as_map()?;
    let (mut name, mut size, mut blob, mut from, mut source) = (None, None, None, None, None);
    for (k, v) in map {
        match k.as_text() {
            Some("name") => name = v.as_text().map(str::to_string),
            Some("size") => size = v.as_integer().and_then(|i| u64::try_from(i128::from(i)).ok()),
            Some("blob") => blob = v.as_bytes().and_then(|b| Hash::from_bytes(b).ok()),
            Some("from") => from = v.as_text().map(str::to_string),
            Some(SOURCE_KEY) => source = decode_source(v),
            _ => {}
        }
    }
    Some(FileOffer {
        name: name?,
        size: size?,
        blob: blob?,
        from: from.unwrap_or_default(),
        source,
    })
}

/// The `app` field of a manifest. **An unreadable one drops to `None` and keeps
/// the offer**: the source is a label about the file, and a stranger's malformed
/// label must not hide a file whose name, size and bytes are all fine. The cost
/// is stated — a malformed source reads as "a person offered this" — and it is
/// the cheaper mistake, since nothing branches on it but the words beside a row.
fn decode_source(v: &Value) -> Option<OfferSource> {
    let (mut set, mut app, mut name) = (None, None, None);
    for (k, v) in v.as_map()? {
        match k.as_text() {
            Some("set") => set = v.as_text().map(str::to_string),
            Some("id") => app = v.as_text().map(str::to_string),
            Some("name") => name = v.as_text().map(str::to_string),
            _ => {}
        }
    }
    let (set, app) = (set?, app?);
    if set.is_empty() || app.is_empty() {
        return None;
    }
    // A missing display name is recoverable: the id is still a name.
    let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| app.clone());
    Some(OfferSource { set, app, name })
}

// ---------------------------------------------------------------------------
// Wire shapes (`system/content` §6.2 / §6.3)
// ---------------------------------------------------------------------------

/// The namespace path both ops name in their `resource`. Fully qualified,
/// because the handler writes the §6.4.2 presence binding at
/// `{namespace}/{hex(H)}` — a bare `system/content/files` would bind outside
/// any peer's tree.
pub fn namespace_resource(peer_id: &str) -> String {
    namespace_resource_for(peer_id, NAMESPACE)
}

/// [`namespace_resource`] for another `system/content` namespace.
pub fn namespace_resource_for(peer_id: &str, namespace: &str) -> String {
    format!("/{peer_id}/system/content/{namespace}")
}

// `resource_opts`, `empty_params` and `remote_execute` used to live here, and
// every line of them was about a **remote read** rather than about a file. They
// moved to [`crate::adapters::entity::remote_read`] the moment a second consumer appeared
// (`feed_peer`, reading a followed publisher's feed off their live tree) — C15's
// rule, applied at the point a second caller proved the boundary rather than as
// a standalone rename.

/// An entity in the inline `core/entity` shape the content handler decodes
/// (`{type, data}`). The handler re-encodes `data` through ECF and re-hashes,
/// so the value we hand it must be the entity's own canonical body decoded —
/// not a re-serialization of something else.
#[cfg(test)]
fn inline_entity(entity: &Entity) -> Result<Value, String> {
    let data: Value = ciborium::from_reader(entity.data.as_slice())
        .map_err(|e| format!("entity body is not CBOR: {e}"))?;
    Ok(Value::Map(vec![
        (text("type"), text(entity.entity_type.clone())),
        (text("data"), data),
    ]))
}

/// `ingest` params in **envelope** mode: `root` is the blob manifest, `included`
/// carries every chunk keyed by its own content hash (the handler validates
/// `content_hash(entity) == key` and rejects a mismatch).
pub fn ingest_params(blob: &Entity, chunks: &[Entity]) -> Result<Entity, String> {
    ingest_batch_params(Some(blob), chunks)
}

/// [`ingest_params`] for one batch of a file: chunks only, until the last batch
/// carries the manifest as `root`.
///
/// ⭐ **Written as bytes, never as a `Value`** (`B-153` P3): each body is
/// spliced in as the ECF item it already is, so a batch costs its params and
/// nothing more. Decoding every chunk into a `Value` and encoding the envelope
/// back was two more copies of the batch at the upload's peak. The bytes are the
/// ones `to_ecf` would write for the same envelope (map keys in ECF order:
/// length first, then bytewise), which a test holds.
pub fn ingest_batch_params(root: Option<&Entity>, chunks: &[Entity]) -> Result<Entity, String> {
    const MAP: u8 = 5 << 5;
    let mut included: Vec<(Vec<u8>, &Entity)> = chunks.iter().map(|c| (c.content_hash.to_bytes(), c)).collect();
    included.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));
    included.dedup_by(|a, b| a.0 == b.0);
    let bodies: usize = root.map_or(0, |r| r.data.len()) + included.iter().map(|(_, c)| c.data.len()).sum::<usize>();
    let mut out = Vec::with_capacity(bodies + 128 * (included.len() + 2));
    let inline = |out: &mut Vec<u8>, e: &Entity| {
        entity_ecf::encode_head(out, MAP, 2);
        entity_ecf::encode_cbor_text(out, "data");
        out.extend_from_slice(&e.data);
        entity_ecf::encode_cbor_text(out, "type");
        entity_ecf::encode_cbor_text(out, &e.entity_type);
    };
    entity_ecf::encode_head(&mut out, MAP, 1);
    entity_ecf::encode_cbor_text(&mut out, "envelope");
    entity_ecf::encode_head(&mut out, MAP, if root.is_some() { 2 } else { 1 });
    if let Some(blob) = root {
        entity_ecf::encode_cbor_text(&mut out, "root");
        inline(&mut out, blob);
    }
    entity_ecf::encode_cbor_text(&mut out, "included");
    entity_ecf::encode_head(&mut out, MAP, included.len() as u64);
    for (key, chunk) in &included {
        entity_ecf::encode_cbor_bstr(&mut out, key);
        inline(&mut out, chunk);
    }
    Entity::new("system/content/ingest-request", out).map_err(|e| format!("ingest params: {e}"))
}

/// `get` params: the hashes to fetch, each as a bstr hash record.
pub fn get_params(hashes: &[Hash]) -> Result<Entity, String> {
    let data = to_ecf(&Value::Map(vec![(
        text("hashes"),
        Value::Array(hashes.iter().map(|h| ecf_bytes(h.to_bytes())).collect()),
    )]));
    Entity::new("system/content/get-request", data).map_err(|e| format!("get params: {e}"))
}

// ---------------------------------------------------------------------------
// Chunking
// ---------------------------------------------------------------------------

/// Why a file of `size` bytes is too big to offer — **one expression of the
/// refusal**, for the same reason `human_bytes` lives here: the wording a
/// window shows must read identically to the wording the model produces.
///
/// It has two callers on purpose. [`offer_file`] refuses at the point of work,
/// which is the authority; the file picker refuses at the point of *choice*,
/// **before** `array_buffer()` — a 200 MB video should not be pulled into wasm
/// memory (where it costs roughly four copies) just to be turned down, and on a
/// phone that read is exactly where the tab dies. Neither refusal is redundant:
/// the picker's is a courtesy the Shell verb does not get, and the model's is
/// the one that cannot be bypassed.
/// Below this, a file chooser's `cancel` cannot have come from a human hand —
/// nobody opens and dismisses a dialog in a quarter of a second. Above it, a
/// cancel is an ordinary "changed my mind" and deserves no message at all.
pub const PICKER_AUTO_DISMISS_MS: f64 = 300.0;

/// A file chooser that the engine opened **and closed itself**, in `ms`.
///
/// **Why this is a message and a plain cancel is not.** A `cancel` event means
/// "no file was chosen", and it covers two completely different situations: a
/// person backing out of a chooser, and an engine that accepted the request and
/// then dismissed it without ever showing anything. The first needs no comment;
/// the second is a failure, and it is **the exact shape of the Android/Firefox
/// report that this offer button "just doesn't do anything"** — no dialog, no
/// error, nothing in the console, because the app listened only for `change`
/// and `cancel` went nowhere.
///
/// The elapsed time is the only discriminator available: nothing in the event
/// says whether a chooser was ever painted. So the number is quoted rather than
/// hidden — if this message ever appears with a plausible human interval, the
/// threshold is wrong and the reader can see that for themselves.
///
/// **It names no cause, and that is deliberate — it hands over a TEST instead.**
/// The first version said "the browser has no permission to reach files", which
/// is very likely wrong: on Android the chooser is the Storage Access Framework,
/// which requires no permission at all. A confident wrong cause sends someone
/// into the wrong settings screen, which is worse than saying less — the same
/// rule this repo applies to the WebRTC banner and the insecure-origin row.
///
/// What the page genuinely knows is: the request was accepted, no chooser was
/// shown, and nothing here can retry it.
///
/// **Measured 2026-08-24 on one Android device: Firefox auto-dismisses, Chrome
/// opens the chooser normally — same page, same phone, same file.** So the
/// message names the workaround that was actually observed to work rather than
/// a settings screen nobody has confirmed matters. It stays hedged about the
/// cause (one device is not a survey) while being concrete about the remedy,
/// which is the split this repo keeps re-learning: state the consequence you
/// measured, not the explanation you inferred.
pub fn picker_auto_dismissed_message(ms: f64) -> String {
    format!(
        "the browser closed the file chooser itself after {ms:.0}ms, without showing it — \
         so no file could be picked, and this is not something the page can retry. \
         The cause is in the browser, not this app: the same page can open a file \
         chooser in a different browser on the same device. If you are on Firefox for \
         Android, try Chrome."
    )
}

pub fn too_large_message(name: &str, size: u64) -> String {
    format!(
        "{name} is {} — this browser offers files up to {} \
         (it holds the whole file, its chunks and one CBOR envelope in memory \
         at once; larger files need a streaming ingest, not a larger limit)",
        human_bytes(size),
        human_bytes(MAX_OFFER_BYTES),
    )
}

/// Why a file of `size` bytes is **not received** here — pulled from another
/// peer, kept from a shared folder, or read whole out of our own store. The
/// receiving twin of [`too_large_message`], for the same one-home reason, and
/// it names no file because the walk that refuses it has only a hash.
///
/// ⛔ `B-153` H6: the produce side always refused past [`MAX_OFFER_BYTES`], and
/// nothing refused on the way in, so a peer that offered more (native, Go, a
/// modified build) killed this tab on *Pull*. The size is the manifest's
/// declared `total_size`, read **before any chunk is fetched**; a manifest that
/// declares less than its chunks carry is caught by the walk's running total.
pub fn too_large_to_receive_message(size: u64) -> String {
    format!(
        "this file is {}; files up to {} are supported here \
         (it would be held whole in this tab's memory)",
        human_bytes(size),
        human_bytes(MAX_OFFER_BYTES),
    )
}

/// `Err` with [`too_large_to_receive_message`] when a declared `size` is over
/// [`MAX_OFFER_BYTES`]: the one check every inbound whole-file path makes.
pub fn admit_received(size: u64) -> Result<(), String> {
    if size > MAX_OFFER_BYTES {
        return Err(too_large_to_receive_message(size));
    }
    Ok(())
}

/// Why an offer could not start at all: this device's own peer has no dispatch
/// route, so there is nothing to ingest into.
///
/// Lives beside [`too_large_message`] for the same reason — the refusal wording
/// has one home in the model tier — and because that keeps the whole
/// `OfferOutcome::Failed` channel a single, consistent class of message. (Model
/// English inside a localized frame is a known, recorded shape; a translated
/// "it failed" with the reason dropped would be worse.)
pub fn not_routed_message(local_pid: &str) -> String {
    format!("this device's peer ({local_pid}) is not routed — reload and try again")
}

/// About how many chunks a file of `size` bytes becomes. The window states this
/// *before* the work starts — a count is the only honest progress an ingest can
/// offer, since chunking is one synchronous pass with nothing to report from
/// inside it. ⚠ **An estimate**: content-defined boundaries are only known
/// after the pass, so the window prints it with a `~`.
pub fn chunk_estimate(size: u64) -> u64 {
    size.div_ceil(CHUNK_TARGET as u64).max(1)
}

/// Chunk `raw` with FastCDC (§3.6) into blob + chunk entities. Returns the blob
/// manifest entity plus its chunk entities, in blob-declared order.
///
/// The scratch store is local and private: chunking is a pure function of the
/// bytes, and routing it through the peer would need a `ContentStore` the
/// Worker arm cannot hand out.
pub fn chunk_bytes(raw: &[u8]) -> Result<(Entity, Vec<Entity>), String> {
    let scratch = Arc::new(MemoryContentStore::new());
    let store: Arc<dyn ContentStore> = scratch.clone();
    let blob_hash =
        create_blob_fastcdc(&store, raw, CHUNK_TARGET).map_err(|e| format!("chunking failed: {e}"))?;
    // The scratch store is memory: read its entries directly, not through the
    // trait's synchronous `get` (K-57; step 5 deletes it).
    let held: std::collections::HashMap<Hash, Entity> = scratch.entries().into_iter().collect();
    let blob = held
        .get(&blob_hash)
        .cloned()
        .ok_or_else(|| "chunker did not store its own blob".to_string())?;
    let (_total, chunk_hashes) = crate::adapters::storage::blob::poll_now(blob_chunk_hashes_async(&store, &blob_hash))
        .ok_or_else(|| "blob decode over a scratch store would wait".to_string())?
        .map_err(|e| format!("blob decode: {e}"))?;
    let chunks = chunk_hashes
        .into_iter()
        .map(|h| {
            held.get(&h)
                .cloned()
                .ok_or_else(|| format!("chunker did not store chunk {}", h.to_hex()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((blob, chunks))
}

// ---------------------------------------------------------------------------
// Offer (sender side)
// ---------------------------------------------------------------------------

/// Ingest `raw` into our own content namespace and publish its manifest.
///
/// Both halves are dispatched (L1), so this is one code path on both arms. The
/// manifest write is awaited rather than fire-and-forget: an offer whose bytes
/// are ingested but whose manifest never lands is a file nobody can name.
pub async fn offer_file(
    dispatch: &DispatchHandle,
    name: &str,
    raw: &[u8],
) -> Result<FileOffer, String> {
    offer_file_from(dispatch, name, raw, None).await
}

/// [`offer_file`], recording the app the file came from (see [`OfferSource`]).
pub async fn offer_file_from(
    dispatch: &DispatchHandle,
    name: &str,
    raw: &[u8],
    source: Option<OfferSource>,
) -> Result<FileOffer, String> {
    let local_pid = dispatch.local_peer_id();
    // Refuse **before** allocating anything: the whole point of a stated limit
    // is that the user is told, in a sentence, instead of watching the tab die
    // partway through an ingest they cannot see. See [`MAX_OFFER_BYTES`].
    if raw.len() as u64 > MAX_OFFER_BYTES {
        return Err(too_large_message(name, raw.len() as u64));
    }
    let blob = ingest_into(dispatch, NAMESPACE, raw).await?;

    let offer = FileOffer {
        name: name.to_string(),
        size: raw.len() as u64,
        blob: blob.content_hash,
        from: local_pid.clone(),
        source,
    };
    dispatch
        .put(
            offer_path(APP_ID, &local_pid, &offer.id()),
            manifest_entity(&offer)?,
        )
        .await?;
    Ok(offer)
}

/// Chunk `raw` and ingest it into this peer's own `system/content` `namespace`;
/// returns the blob manifest (its content hash is the file's id). No size check:
/// callers state their own ceiling first. [`ingest_stream`] over bytes already
/// in memory, so it costs a chunk at a time on top of `raw`, not a copy per stage.
pub async fn ingest_into(dispatch: &DispatchHandle, namespace: &str, raw: &[u8]) -> Result<Entity, String> {
    ingest_stream(dispatch, namespace, raw.len() as u64, |start, end| {
        std::future::ready(Ok(raw[start as usize..end as usize].to_vec()))
    })
    .await
}

/// How much of a file is read at once. With FastCDC's 2 MiB max chunk, the
/// chunker holds at most ~3 MiB of it.
pub const READ_PIECE_BYTES: u64 = 1 << 20;

/// ⭐ **Ingest a file of `size` bytes a chunk at a time**, reading it through
/// `read(start, end)` (`end` exclusive, never past `size`). Returns the blob
/// manifest, as [`ingest_into`] does.
///
/// `B-153` P3: the whole-file path held the file, a scratch store of its chunks,
/// the chunks again, the envelope as a value and as bytes, and the handler's
/// decoded copies, ~10× the file at the peak, kept by wasm for the session.
/// Here the chunks go in batches of at most [`CHUNK_TARGET`] (or one chunk
/// larger than it) and the manifest goes in the last batch, so a small file is still one `ingest` and the
/// file is never named before all its chunks are held. The cut is
/// [`entity_content::FastCdcChunker`]'s, byte-identical to [`chunk_bytes`]'s, so
/// the same file has the same id however it was read. Each batch's `ingest` is
/// committed before it answers, so an upload faster than the disk waits on the
/// disk instead of holding the whole file in memory.
pub async fn ingest_stream<F, R>(dispatch: &DispatchHandle, namespace: &str, size: u64, mut read: F) -> Result<Entity, String>
where
    F: FnMut(u64, u64) -> R,
    R: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    let resource = namespace_resource_for(&dispatch.local_peer_id(), namespace);
    let mut chunker = entity_content::FastCdcChunker::new(CHUNK_TARGET).map_err(|e| format!("chunking failed: {e}"))?;
    let mut batch: Vec<Entity> = Vec::new();
    let mut batch_bytes = 0usize;
    let mut at = 0u64;
    loop {
        while at < size && chunker.wants_more() {
            let end = (at + READ_PIECE_BYTES).min(size);
            let piece = read(at, end).await?;
            if piece.len() as u64 != end - at {
                return Err(format!(
                    "the file changed while it was read ({} bytes at {at}, expected {})",
                    piece.len(),
                    end - at
                ));
            }
            chunker.push(&piece);
            at = end;
        }
        let eof = at == size;
        match chunker.next_chunk(eof).map_err(|e| format!("chunking failed: {e}"))? {
            Some(chunk) => {
                // A batch is at most CHUNK_TARGET, or one larger chunk: a
                // dispatch holds several copies of what it carries. The last
                // batch is held back for the manifest, below.
                if !batch.is_empty() && batch_bytes + chunk.data.len() > CHUNK_TARGET {
                    ingest_batch(dispatch, &resource, None, std::mem::take(&mut batch)).await?;
                    batch_bytes = 0;
                }
                batch_bytes += chunk.data.len();
                batch.push(chunk);
            }
            None if eof => break,
            None => {}
        }
    }
    let blob = chunker.blob().map_err(|e| format!("chunking failed: {e}"))?;
    // ⛔ `B-153` H5: a failed commit is this file's `Err`, never an *added*.
    ingest_batch(dispatch, &resource, Some(&blob), batch).await?;
    Ok(blob)
}

/// One `ingest` of `chunks`, and of the manifest `root` when it is the last.
pub(crate) async fn ingest_batch(
    dispatch: &DispatchHandle,
    resource: &str,
    root: Option<&Entity>,
    chunks: Vec<Entity>,
) -> Result<(), String> {
    let params = ingest_batch_params(root, &chunks)?;
    // The params carry the bytes now; the chunks are not held through the dispatch.
    drop(chunks);
    let result = dispatch
        .execute("system/content".to_string(), "ingest".to_string(), params, resource_opts(resource))
        .await?;
    if result.status != 200 {
        return Err(format!("ingest refused: status {}", result.status));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pull (receiver side)
// ---------------------------------------------------------------------------

/// List what `remote_pid` is offering, newest-listing-order irrelevant (the
/// caller sorts). One `system/tree` listing plus one read per manifest — the
/// same cross-peer read shape chat's delivery uses, so it works over any
/// transport and on either arm.
///
/// A manifest that fails to decode is **skipped, not fatal**: one bad row in a
/// stranger's tree must not hide the rest of their offers.
pub async fn list_offers(
    dispatch: &DispatchHandle,
    remote_pid: &str,
) -> Result<Vec<FileOffer>, String> {
    list_offers_classified(dispatch, remote_pid).await.map_err(|f| f.to_string())
}

/// [`list_offers`], renewing the connection once on a `not-shared` and asking
/// again — the same shape as `person_files::folders_shared_with_renewing`
/// (`B-104`, `connect:renew`).
///
/// ⛔ **Why the plain listing is not enough:** the offer list's grant is a
/// share written on the FIRST offer (`Share::offer_list`, `B-102`). A peer that
/// connected before that offer holds the handshake's grant, which predates it,
/// so it is refused until its connection is renewed — exactly the order a
/// person does it in (meet, then offer). Found by `make e2e-webrtc-file`, red
/// since `B-102` closed. One renew, never a loop: a second refusal is the
/// answer.
pub async fn list_offers_renewing<R>(
    dispatch: &DispatchHandle,
    remote_pid: &str,
    renew: R,
) -> Result<Vec<FileOffer>, String>
where
    R: std::future::Future<Output = Result<String, String>>,
{
    match list_offers_classified(dispatch, remote_pid).await {
        Err(ListFailure::Refused(refused @ crate::adapters::entity::remote_read::RemoteReadError::NotShared { .. })) => {
            match renew.await {
                Ok(_) => list_offers(dispatch, remote_pid).await,
                Err(why) => {
                    tracing::debug!(remote_pid, %why, "offers: renew did not run; keeping the refusal");
                    Err(refused.to_string())
                }
            }
        }
        other => other.map_err(|f| f.to_string()),
    }
}

/// Why a listing failed, kept typed long enough for
/// [`list_offers_renewing`] to tell a refusal from everything else.
enum ListFailure {
    Refused(crate::adapters::entity::remote_read::RemoteReadError),
    Other(String),
}

impl std::fmt::Display for ListFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ListFailure::Refused(e) => e.fmt(f),
            ListFailure::Other(e) => f.write_str(e),
        }
    }
}

async fn list_offers_classified(
    dispatch: &DispatchHandle,
    remote_pid: &str,
) -> Result<Vec<FileOffer>, ListFailure> {
    let prefix = offers_prefix(APP_ID, remote_pid);
    let listing = remote_execute(
        dispatch,
        format!("entity://{remote_pid}/system/tree"),
        "get".to_string(),
        empty_params(),
        resource_opts(&prefix),
    )
    .await
    .map_err(ListFailure::Other)?;
    // ⭐ **Through the ONE classifier, so a refusal is not reported as a
    // status code.** This read has three outcomes a person acts on differently
    // — *they have nothing offered* (404, an ordinary fact), *they have not
    // granted me* (403, a permission, and under enforcement the common case),
    // *their peer faulted* — and until now the second and third were one
    // string: `offer listing refused: status 403`. `remote_read::classify` is
    // the single expression of that mapping and `RemoteReadError`'s `Display`
    // is the sentence; the unreachable arm is `remote_execute`'s, above.
    match crate::adapters::entity::remote_read::classify(listing.status, &prefix) {
        crate::adapters::entity::remote_read::ReadOutcome::Served => {}
        // Nothing offered yet — not an error.
        crate::adapters::entity::remote_read::ReadOutcome::Absent => return Ok(Vec::new()),
        crate::adapters::entity::remote_read::ReadOutcome::Refused(e) => return Err(ListFailure::Refused(e)),
    }

    // ⛔ Strict: a listing that does not decode is a refusal to report, never
    // "nothing offered" — the browse cache applies an empty answer as a
    // withdrawal of everything they offered.
    let ids = crate::adapters::entity::remote_read::listing_keys(&listing.result, &prefix).map_err(ListFailure::Refused)?;
    let mut out = Vec::new();
    for id in ids {
        let leaf = remote_execute(
            dispatch,
            format!("entity://{remote_pid}/system/tree"),
            "get".to_string(),
            empty_params(),
            resource_opts(&format!("{prefix}{id}")),
        )
        .await
        .map_err(ListFailure::Other)?;
        if leaf.status == 200 {
            if let Some(offer) = decode_manifest(&leaf.result) {
                out.push(offer);
            }
        }
    }
    Ok(out)
}

/// Pull an offered file's bytes from `remote_pid` — the closure walk.
///
/// Blob first, then its chunks in [`FETCH_BATCH`] batches, each response's
/// `included` map folded into a local scratch store until `reassemble` can
/// resolve the whole blob. A batch that returns **nothing new** is fatal rather
/// than an infinite loop: the two ways that happens (the peer does not hold the
/// chunk, or the frame budget cannot fit even one) are both the caller's
/// problem to see, and a silent spin would present as a hang.
///
/// The bytes are verified by construction — `reassemble` walks content hashes,
/// so a corrupted or substituted chunk cannot reassemble into the named blob.
pub async fn pull_offer(
    dispatch: &DispatchHandle,
    remote_pid: &str,
    blob: &Hash,
) -> Result<Vec<u8>, String> {
    pull_offer_with(dispatch, remote_pid, blob, |_, _| {}).await
}

/// [`pull_offer`] **in a named namespace** — the same closure walk against a
/// peer, for bytes that are not an offer.
///
/// ⛔ **The namespace is the capability RESOURCE**, not a label: it becomes the
/// `resource` on the `system/content:get`, so a caller asking in the wrong one
/// gets a 403 whatever the peer holds. One of the person's folders keeps its
/// bytes in [`crate::domain::files::person_files::NAMESPACE`], which is why this exists —
/// [`pull_offer`] hardcodes the offers namespace and would refuse every file in
/// a shared folder.
pub async fn pull_in(
    dispatch: &DispatchHandle,
    remote_pid: &str,
    namespace: &str,
    blob: &Hash,
) -> Result<Vec<u8>, String> {
    walk_closure(dispatch, Holder::Peer(remote_pid), namespace, blob, |_, _| {}).await
}

/// ⭐ **A file's bytes, read through its folder** at `peer` (`B-189`): the
/// file at `path` must hold `blob`, and the grant on `path` is the whole of
/// the authority. Into a scratch store, kept nowhere — see [`hold_into`] with
/// [`Holder::File`] to keep them.
pub async fn pull_file(dispatch: &DispatchHandle, peer: &str, path: &str, blob: &Hash) -> Result<Vec<u8>, String> {
    walk_closure(dispatch, Holder::File { peer, path, blob: *blob }, "", blob, |_, _| {}).await
}

/// [`pull_offer`], reporting progress as `(chunks_held, chunks_total)` after
/// every batch.
///
/// The callback exists because a pull is the one part of a transfer with a
/// **genuinely reportable** interior: the closure walk is N round trips, and on
/// a slow link the whole of it happens between "↓ pulling" and "✓ saved" with
/// nothing in between — which is indistinguishable from a hang. It fires per
/// *batch* ([`FETCH_BATCH`] chunks ≈ 4 MiB), not per chunk: a per-chunk callback would write
/// more event-log lines than there are bytes worth reporting.
///
/// The first call is `(held, total)` as soon as the blob is decoded, so a caller
/// can state the size of the job before the first chunk arrives.
///
/// **Generic, not `&dyn Fn`, and that is load-bearing on native.** The future
/// this returns captures the callback, so a trait object would make the future
/// `!Send` for every caller — including the Shell's `spawn_task`, which requires
/// `Send`. Monomorphizing keeps the no-op case exactly as `Send` as it was.
pub async fn pull_offer_with<P: Fn(usize, usize)>(
    dispatch: &DispatchHandle,
    remote_pid: &str,
    blob: &Hash,
    progress: P,
) -> Result<Vec<u8>, String> {
    walk_closure(dispatch, Holder::Peer(remote_pid), NAMESPACE, blob, progress).await
}

/// The bytes of one of **our own** offers, read out of our own `system/content`.
///
/// This is what "save to this device" needs for a file an app handed the host:
/// the bytes are already here, so the walk is local — a bare `system/content`
/// dispatch, not `entity://{self}/…`, for the reason [`read_own_offers`] gives
/// (the remote shape's failure path is ten one-second retries against ourselves).
/// Same walk as [`pull_offer`], so a large file is reassembled from its chunks
/// exactly as a pulled one is, and verified by the same hash walk.
pub async fn read_own_offer(dispatch: &DispatchHandle, blob: &Hash) -> Result<Vec<u8>, String> {
    read_own_in(dispatch, NAMESPACE, blob).await
}

/// [`read_own_offer`] from another of our own `system/content` namespaces.
pub async fn read_own_in(dispatch: &DispatchHandle, namespace: &str, blob: &Hash) -> Result<Vec<u8>, String> {
    walk_closure(dispatch, Holder::Local, namespace, blob, |_, _| {}).await
}

/// What a ranged read has learned about one blob: the payload length of each of
/// its first `lens.len()` chunks, in order. Kept by the caller between reads of
/// the same file, so a sequence of ranges costs the chunks each one covers and
/// not a walk from the start every time. Content-addressed: it is never stale.
///
/// ⚠ **Why a walk at all.** A `system/content/blob` manifest lists chunk hashes
/// and a `total_size`, not chunk sizes; a FastCDC chunk's length is known only
/// from the chunk itself. So the first read past a point learns the lengths up
/// to it, a batch at a time and dropped; every later read jumps straight to the
/// chunks it covers. (A store header by hash would make even the first read
/// free; this tier has none through a dispatch.)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChunkLengths {
    lens: Vec<u64>,
}

/// ⭐ **Bytes `start..end` of one of our own files, reading only the chunks
/// that cover them** (`B-153` H8). The range is clamped to the file, as a
/// `slice` would be; returns the bytes and the file's size. Never holds more
/// than one batch of chunks plus the range.
pub async fn read_range_in(
    dispatch: &DispatchHandle,
    namespace: &str,
    blob: &Hash,
    start: u64,
    end: u64,
    known: &mut ChunkLengths,
) -> Result<(Vec<u8>, u64), String> {
    let ns = namespace_resource_for(&dispatch.local_peer_id(), namespace);
    let head: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
    fetch_into(dispatch, Holder::Local, &ns, &head, &[*blob]).await?;
    if !head.has(blob) {
        return Err(format!("this browser no longer holds the file's contents ({})", blob.to_hex()));
    }
    let (size, chunks) = blob_chunk_hashes_async(&head, blob).await.map_err(|e| format!("blob decode: {e}"))?;
    if known.lens.len() > chunks.len() {
        known.lens.clear();
    }
    let end = end.min(size);
    let start = start.min(end);
    if start == end {
        return Ok((Vec::new(), size));
    }
    let mut out = Vec::with_capacity((end - start) as usize);
    // Skip what is known to lie wholly before the range.
    let (mut i, mut at) = (0usize, 0u64);
    while i < known.lens.len() && at + known.lens[i] <= start {
        at += known.lens[i];
        i += 1;
    }
    while i < chunks.len() && at < end {
        let batch = &chunks[i..(i + FETCH_BATCH).min(chunks.len())];
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let mut missing: Vec<Hash> = batch.to_vec();
        missing.dedup();
        while !missing.is_empty() {
            let before = missing.len();
            fetch_into(dispatch, Holder::Local, &ns, &store, &missing).await?;
            missing.retain(|h| !store.has(h));
            if missing.len() == before {
                return Err(format!("{} chunk(s) of {} are not held here", missing.len(), blob.to_hex()));
            }
        }
        for h in batch {
            let chunk = store
                .load(h)
                .await
                .map_err(|e| format!("chunk {} could not be read: {e}", h.to_hex()))?
                .ok_or_else(|| format!("chunk {} left the scratch store", h.to_hex()))?;
            let payload = chunk_payload(&chunk)?;
            let n = payload.len() as u64;
            if i == known.lens.len() {
                known.lens.push(n);
            }
            if at + n > start && at < end {
                let from = start.saturating_sub(at) as usize;
                let to = (end.min(at + n) - at) as usize;
                out.extend_from_slice(&payload[from..to]);
            }
            at += n;
            i += 1;
            if at > size {
                return Err(more_than_declared(blob, size));
            }
            if at >= end {
                break;
            }
        }
    }
    if out.len() as u64 != end - start {
        return Err(format!(
            "the chunks of {} add up to less than its manifest says ({} of {} bytes read)",
            blob.to_hex(),
            out.len(),
            end - start
        ));
    }
    Ok((out, size))
}

/// The payload of a `system/content/chunk`, or why it is not one.
fn chunk_payload(chunk: &Entity) -> Result<Vec<u8>, String> {
    use entity_ecf::ValueExt;
    if chunk.entity_type != entity_types::TYPE_CONTENT_CHUNK {
        return Err(format!("{} is a {}, not a chunk", chunk.content_hash.to_hex(), chunk.entity_type));
    }
    let v: Value = ciborium::from_reader(chunk.data.as_slice()).map_err(|e| format!("chunk body: {e}"))?;
    match v.get("payload") {
        Some(Value::Bytes(b)) => Ok(b.clone()),
        _ => Err(format!("chunk {} has no payload", chunk.content_hash.to_hex())),
    }
}

/// One entity from this peer's own store, by hash — through `system/content:get`
/// under `namespace`, so it answers on either arm. `Ok(None)`: not held here.
pub async fn get_own_entity(dispatch: &DispatchHandle, namespace: &str, hash: &Hash) -> Result<Option<Entity>, String> {
    let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
    let ns = namespace_resource_for(&dispatch.local_peer_id(), namespace);
    fetch_into(dispatch, Holder::Local, &ns, &store, &[*hash]).await?;
    store.load(hash).await.map_err(|e| format!("{} could not be read: {e}", hash.to_hex()))
}

/// What [`hold_from`] had to move: `fetched` of the blob's `total` chunks came
/// from the other peer; the rest were already here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub fetched: usize,
    pub total: usize,
}

/// ⭐⭐ **Make a blob's bytes HELD here** — into this peer's own `system/content`
/// `namespace`, fetching from `remote_pid` only the chunks this peer does not
/// already hold (`B-122`'s second leg).
///
/// [`pull_in`] reads a blob into a scratch store and keeps nothing, which is
/// right for *save a copy* and wrong for *keep*: a record pulled into our tree
/// names a hash our store must then answer for. This walk asks our own store
/// first, so an edit in the middle of a large file moves only the chunks
/// FastCDC re-cut (`B-60`), and an unchanged file moves nothing.
///
/// ⛔ **The author's entities are ingested as they arrived, never re-chunked.**
/// The record names *their* blob hash; re-chunking the reassembled bytes here
/// would produce our hash for the same bytes the day the two chunkers differ
/// (a 256 KiB blob from before `S-3`), and the record would then name bytes we
/// do not hold. The reassembly is the verification, not the source.
pub async fn hold_from(
    dispatch: &DispatchHandle,
    remote_pid: &str,
    namespace: &str,
    blob: &Hash,
) -> Result<Held, String> {
    hold_into(dispatch, Holder::Peer(remote_pid), namespace, namespace, blob).await
}

/// [`hold_from`] with the two namespaces named apart: read from `source`'s
/// `source_ns`, bind into OUR `target_ns`. A folder kept from another peer
/// lives under their folder id there and ours here (`B-187`); and
/// `Holder::Local` is a **rebind** — bytes this peer holds in one namespace,
/// bound into another, every batch read here and none fetched.
/// ⛔ **The phrase every *the holder did not serve this blob* error carries** —
/// a `content-response` that lists it in `missing`. Since `A-23b-1` that is also
/// how a holder answers a blob it holds and may not give you (another folder's
/// blob through your path, a version it has moved past), so a reader cannot
/// tell the two apart, and must not try. Read it through [`is_not_served`].
pub const NOT_SERVED: &str = "does not hold this file's contents";

/// Did the holder decline this blob at this path — no file there (`404`), or
/// the blob in `missing`? The one test a caller with another road to try (a
/// keep-both copy, a renamed file: `folder_sync::hold`) asks.
pub fn is_not_served(why: &str) -> bool {
    why.contains("status 404") || why.contains(NOT_SERVED)
}

pub async fn hold_into(
    dispatch: &DispatchHandle,
    source: Holder<'_>,
    source_ns: &str,
    target_ns: &str,
    blob: &Hash,
) -> Result<Held, String> {
    let local_pid = dispatch.local_peer_id();
    let local_ns = namespace_resource_for(&local_pid, target_ns);
    let remote_pid = source.pid(dispatch);
    let remote_ns = namespace_resource_for(&remote_pid, source_ns);

    // The manifest: small, read whole. A local refusal is read as *not held*:
    // the worst it costs is a fetch, never a wrong answer.
    let head: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
    let _ = fetch_into(dispatch, Holder::Local, &local_ns, &head, &[*blob]).await;
    let blob_was_held = head.has(blob);
    if !blob_was_held {
        fetch_into(dispatch, source, &remote_ns, &head, &[*blob]).await?;
        if !head.has(blob) {
            return Err(format!("peer {remote_pid} {NOT_SERVED} ({})", blob.to_hex()));
        }
    }
    let (size, chunk_hashes) = blob_chunk_hashes_async(&head, blob).await.map_err(|e| format!("blob decode: {e}"))?;
    // ⛔ `B-153` H6: **before any chunk is read or fetched.** A kept file over the
    // limit lands in a folder whose whole-file readers die on it later.
    admit_received(size)?;
    let blob_entity = head
        .load(blob)
        .await
        .map_err(|e| format!("the blob could not be read: {e}"))?
        .ok_or("the blob left the scratch store")?;
    let total = chunk_hashes.len();

    // ⭐ `B-153` P3b: **a batch at a time, never the file.** Each batch is read
    // from here, the rest fetched from the peer, ingested, and dropped; the
    // manifest goes last, so this peer never names a file whose chunks it does
    // not hold. (The whole closure in a scratch store and one envelope was the
    // file, twice over, at the peak.)
    let mut fetched = 0usize;
    let mut bytes = 0u64;
    for batch in chunk_hashes.chunks(FETCH_BATCH) {
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let _ = fetch_into(dispatch, Holder::Local, &local_ns, &store, batch).await;
        let mut missing: Vec<Hash> = batch.iter().filter(|h| !store.has(h)).copied().collect();
        let from_peer = missing.len();
        while !missing.is_empty() {
            let before = missing.len();
            fetch_into(dispatch, source, &remote_ns, &store, &missing).await?;
            missing.retain(|h| !store.has(h));
            if missing.len() == before {
                return Err(format!(
                    "closure stalled: {} chunk(s) still missing from peer {remote_pid} after a full batch",
                    missing.len()
                ));
            }
        }
        let mut chunks = Vec::with_capacity(batch.len());
        for h in batch.iter() {
            chunks.push(
                store
                    .load(h)
                    .await
                    .map_err(|e| format!("chunk {} could not be read: {e}", h.to_hex()))?
                    .ok_or_else(|| format!("chunk {} left the scratch store", h.to_hex()))?,
            );
        }
        for chunk in &chunks {
            bytes += chunk_payload_len(chunk)?;
            // A manifest that declares less than its chunks carry is refused at
            // the first byte over, never ingested on its word.
            if bytes > size {
                return Err(more_than_declared(blob, size));
            }
        }
        // Held here already, and the manifest too: nothing to write. Otherwise the
        // whole batch, held chunks included, so each is bound in this namespace.
        if blob_was_held && from_peer == 0 {
            continue;
        }
        fetched += from_peer;
        ingest_batch(dispatch, &local_ns, None, chunks).await?;
    }
    // What the whole-file reassembly checked, without the whole file: every
    // chunk is a chunk, and together they are the size the manifest says.
    if bytes != size {
        return Err(format!(
            "the chunks of {} add up to {bytes} bytes, and its manifest says {size}",
            blob.to_hex()
        ));
    }
    if !blob_was_held || fetched > 0 {
        ingest_batch(dispatch, &local_ns, Some(&blob_entity), Vec::new()).await?;
    }
    Ok(Held { fetched, total })
}

/// The payload length of a `system/content/chunk`, or why it is not one.
fn chunk_payload_len(chunk: &Entity) -> Result<u64, String> {
    use entity_ecf::ValueExt;
    if chunk.entity_type != entity_types::TYPE_CONTENT_CHUNK {
        return Err(format!("{} is a {}, not a chunk", chunk.content_hash.to_hex(), chunk.entity_type));
    }
    let v: Value = ciborium::from_reader(chunk.data.as_slice()).map_err(|e| format!("chunk body: {e}"))?;
    match v.get("payload") {
        Some(Value::Bytes(b)) => Ok(b.len() as u64),
        _ => Err(format!("chunk {} has no payload", chunk.content_hash.to_hex())),
    }
}

/// Whose `system/content` a closure walk reads.
#[derive(Clone, Copy)]
pub enum Holder<'a> {
    /// This peer's own store, dispatched locally.
    Local,
    /// A remote peer, dispatched through the connection pool.
    Peer(&'a str),
    /// ⭐ **A file in one of a remote peer's folders, read through the folder**
    /// (`B-189`): `get-request` on the file's own `path` at that peer's
    /// [`crate::domain::files::person_files::handler`], under the grant on the path. No content
    /// namespace is asked or granted; `blob` is the one the record names.
    File { peer: &'a str, path: &'a str, blob: Hash },
}

impl Holder<'_> {
    /// The peer that answers this walk's reads.
    fn pid(&self, dispatch: &DispatchHandle) -> String {
        match self {
            Holder::Local => dispatch.local_peer_id(),
            Holder::Peer(pid) | Holder::File { peer: pid, .. } => pid.to_string(),
        }
    }
}

/// The whole file as one `Vec`. ⛔ **Refuses a manifest over
/// [`MAX_OFFER_BYTES`] before reading a chunk** (`B-153` H6): this form holds
/// the file, so the size a remote manifest *claims* is the allocation it asks
/// for. Every pull, every read-through and every `read_own_*` comes here.
async fn walk_closure<P: Fn(usize, usize)>(
    dispatch: &DispatchHandle,
    holder: Holder<'_>,
    namespace: &str,
    blob: &Hash,
    progress: P,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    walk_closure_bounded(dispatch, holder, namespace, blob, Some(MAX_OFFER_BYTES), progress, |payload| {
        bytes.extend_from_slice(payload)
    })
    .await?;
    Ok(bytes)
}

/// The chunks of `blob` carry more than its manifest's `size` says.
fn more_than_declared(blob: &Hash, size: u64) -> String {
    format!("the chunks of {} carry more than the {size} bytes its manifest says", blob.to_hex())
}

/// ⭐ **A blob's bytes, in order, a batch at a time, into `sink`** (`B-153`
/// P3b-2). Nothing here holds more than one batch ([`FETCH_BATCH`] chunks): a
/// sink that moves each payload out of wasm (a download's `Blob` parts,
/// [`crate::adapters::entity::ops::download::Parts`]) makes reading a file cost a batch, not the
/// file. ⛔ **`Err` after the sink has been fed** (a chunk that is not one, a
/// manifest whose size the chunks do not add up to): the caller must throw away
/// what it was given, never save it. Returns the bytes fed.
///
/// The sink is generic, not `&mut dyn FnMut`, for the reason
/// [`pull_offer_with`]'s callback is: a trait object makes the future `!Send`,
/// and the Shell's native `spawn_task` needs `Send`.
///
/// ⭐ **No size limit here, and that is a decision** (`B-153` H6): this form
/// never holds the file in wasm (a batch at a time), so [`MAX_OFFER_BYTES`] —
/// a ceiling on what one tab holds WHOLE — is not its bound. Its one product
/// sink, *Save to this device* ([`save_to_device`]), moves each payload into a
/// download's `Blob` parts. ⚠ Those live in the JS heap, which is not paged in
/// every engine (`M13`/`S4`), so a save is bounded by the browser, not by us.
/// What it does bound: **a lying manifest feeds nothing past its declared
/// size** — the walk stops at the first chunk that would go over, so the
/// declared size the person was shown is the most a sink is ever fed.
pub async fn walk_closure_into<P: Fn(usize, usize), S: FnMut(&[u8])>(
    dispatch: &DispatchHandle,
    holder: Holder<'_>,
    namespace: &str,
    blob: &Hash,
    progress: P,
    sink: S,
) -> Result<u64, String> {
    walk_closure_bounded(dispatch, holder, namespace, blob, None, progress, sink).await
}

/// [`walk_closure_into`], refusing a declared size over `limit` before the
/// first chunk is fetched.
#[allow(clippy::too_many_arguments)]
async fn walk_closure_bounded<P: Fn(usize, usize), S: FnMut(&[u8])>(
    dispatch: &DispatchHandle,
    holder: Holder<'_>,
    namespace: &str,
    blob: &Hash,
    limit: Option<u64>,
    progress: P,
    mut sink: S,
) -> Result<u64, String> {
    use entity_ecf::ValueExt;
    let head: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
    let namespace = namespace_resource_for(&holder.pid(dispatch), namespace);

    fetch_into(dispatch, holder, &namespace, &head, &[*blob]).await?;
    if !head.has(blob) {
        return Err(match holder {
            Holder::Peer(pid) => format!(
                "peer {pid} did not return the offered blob {} — the offer is stale",
                blob.to_hex()
            ),
            Holder::File { peer, path, .. } => format!(
                "peer {peer} {NOT_SERVED} at {path} ({}) — it may have changed",
                blob.to_hex()
            ),
            Holder::Local => format!(
                "this browser no longer holds the file's contents ({})",
                blob.to_hex()
            ),
        });
    }
    let (size, chunk_hashes) = blob_chunk_hashes_async(&head, blob).await.map_err(|e| format!("blob decode: {e}"))?;
    if limit.is_some_and(|limit| size > limit) {
        return Err(too_large_to_receive_message(size));
    }
    let total = chunk_hashes.len();
    progress(0, total);
    let mut fed = 0u64;
    let mut held = 0usize;
    for batch in chunk_hashes.chunks(FETCH_BATCH) {
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let mut missing: Vec<Hash> = batch.to_vec();
        missing.dedup();
        while !missing.is_empty() {
            let before = missing.len();
            fetch_into(dispatch, holder, &namespace, &store, &missing).await?;
            missing.retain(|h| !store.has(h));
            if missing.len() == before {
                return Err(format!(
                    "closure stalled: {} chunk(s) still missing after a full batch \
                     (the peer no longer holds them, or one chunk exceeds the frame budget)",
                    missing.len()
                ));
            }
        }
        for h in batch {
            let chunk = store
                .load(h)
                .await
                .map_err(|e| format!("chunk {} could not be read: {e}", h.to_hex()))?
                .ok_or_else(|| format!("chunk {} left the scratch store", h.to_hex()))?;
            if chunk.entity_type != entity_types::TYPE_CONTENT_CHUNK {
                return Err(format!("{} is a {}, not a chunk", h.to_hex(), chunk.entity_type));
            }
            let v: Value = ciborium::from_reader(chunk.data.as_slice()).map_err(|e| format!("chunk body: {e}"))?;
            let Some(Value::Bytes(payload)) = v.get("payload") else {
                return Err(format!("chunk {} has no payload", h.to_hex()));
            };
            // ⛔ Never past the declared size: a manifest that lists more than
            // it declares must not feed the sink on its word.
            if fed + payload.len() as u64 > size {
                return Err(more_than_declared(blob, size));
            }
            sink(payload);
            fed += payload.len() as u64;
        }
        held += batch.len();
        progress(held, total);
    }
    if fed != size {
        return Err(format!("the chunks of {} add up to {fed} bytes, and its manifest says {size}", blob.to_hex()));
    }
    Ok(fed)
}

/// ⭐ **Save a held or pulled file to this device without holding it whole**
/// (`B-153` P3b-2): the closure is walked a batch at a time into a download's
/// parts, which live in the browser, and the download starts only if every
/// chunk checked out. Returns the bytes saved.
#[cfg(target_arch = "wasm32")]
pub async fn save_to_device<P: Fn(usize, usize)>(
    dispatch: &DispatchHandle,
    holder: Holder<'_>,
    namespace: &str,
    blob: &Hash,
    filename: &str,
    progress: P,
) -> Result<u64, String> {
    let mut parts = crate::adapters::entity::ops::download::Parts::new();
    let n = walk_closure_into(dispatch, holder, namespace, blob, progress, |payload| parts.push(payload)).await?;
    parts.save(filename)?;
    Ok(n)
}

/// One `system/content:get` against `remote_pid`, folding every returned entity
/// into `store`. Hash-keyed, so an entity the peer sent that we did not ask for
/// is harmless — and one it withheld shows up as a still-missing hash rather
/// than as a partial file.
async fn fetch_into(
    dispatch: &DispatchHandle,
    holder: Holder<'_>,
    namespace: &str,
    store: &Arc<dyn ContentStore>,
    hashes: &[Hash],
) -> Result<(), String> {
    #[cfg(test)]
    FETCHED.with(|f| f.set(f.get() + hashes.len()));
    let result = match holder {
        Holder::File { peer, path, blob } => {
            remote_execute(
                dispatch,
                crate::domain::files::person_files::handler::handler_uri(peer),
                crate::domain::files::person_files::handler::GET_REQUEST.to_string(),
                crate::domain::files::person_files::handler::get_request_params(&blob, hashes)?,
                resource_opts(path),
            )
            .await?
        }
        Holder::Peer(pid) => {
            remote_execute(
                dispatch,
                format!("entity://{pid}/system/content"),
                "get".to_string(),
                get_params(hashes)?,
                resource_opts(namespace),
            )
            .await?
        }
        Holder::Local => {
            dispatch
                .execute("system/content".to_string(), "get".to_string(), get_params(hashes)?, resource_opts(namespace))
                .await?
        }
    };
    if result.status != 200 {
        return Err(match holder {
            Holder::File { path, .. } => format!("{path}: get-request refused: status {}", result.status),
            _ => format!("content get refused: status {}", result.status),
        });
    }
    for entity in result.included.values() {
        // A put that fails (hash mismatch, encoding) simply leaves that hash
        // missing, which the caller's loop reports — never a partial file.
        let _ = store.put(entity.clone());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// What *we* are offering (the sender's own view)
// ---------------------------------------------------------------------------

/// The offers this peer is publishing, read from its **own** tree.
///
/// Deliberately a plain local read (`tree_listing` + `get_entity`) rather than
/// [`list_offers`] against our own id: the two look interchangeable and are not.
/// `list_offers` dispatches `entity://{pid}/system/tree` — a *remote* shape
/// whose failure path is ten one-second retries — where the answer is sitting in
/// our own store. A caller must subscribe the prefix
/// ([`crate::app_paths::offers_prefix`]) for this to be populated on the Worker
/// arm, where a tree read is a cache mirror seeded only for subscribed prefixes.
///
/// Sorted by name so the list does not reshuffle under the cursor when an offer
/// is added (the tree order is by content hash, which is effectively random).
pub fn read_own_offers(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Vec<FileOffer> {
    let prefix = offers_prefix(APP_ID, peer_id);
    let mut out: Vec<FileOffer> = peers
        .tree_listing(peer_id, &prefix)
        .into_iter()
        .filter_map(|entry| {
            let id = entry.path.strip_prefix(&prefix)?;
            if id.is_empty() || id.contains('/') {
                return None; // one level; defensive — it never nests today
            }
            decode_manifest(&peers.get_entity(peer_id, &entry.path)?)
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.blob.to_hex().cmp(&b.blob.to_hex())));
    out
}

/// Stop listing an offer: remove its manifest from our tree.
///
/// **Say what this does and does not do.** It withdraws the *name* — the row
/// disappears from every peer's listing, and nobody can discover the file from
/// us again. It does **not** unpublish the bytes: content is hash-addressed, the
/// ingest left a §6.4.2 presence binding in our `system/content` namespace, and
/// a peer that already pulled (or merely saw) the content id can still `get` it.
/// Reclaiming the content itself is a separate, binding-aware operation
/// (`WriterHandle::content_remove` refuses while a live path binds the blob, and
/// the presence binding is exactly such a path), so the honest surface says
/// "stop offering", never "delete".
pub fn withdraw_offer(writer: &crate::adapters::entity::writer_handle::WriterHandle, peer_id: &str, offer_id: &str) {
    writer.remove(offer_path(APP_ID, peer_id, offer_id));
}

/// ⭐ **Stop offering one file, in all three places it is recorded** — the one
/// expression of the rule, because two surfaces reach it (the File Transfer
/// window's *stop offering*, and the Sharing window's *take it back*) and a
/// second spelling is where one of them grows a step and the other does not
/// (`C15`).
///
/// Three removals, and each has its own reason:
///
/// 1. **the offer manifest** — the row disappears from every peer's listing;
/// 2. **the generalized share row** — the removal dirties the shares prefix, so
///    the reconcile re-authors the policy without it;
/// 3. **the offer-LIST share, if this was the last offer** (`B-102`) —
///    otherwise a person who stops offering everything is left holding a public
///    grant over an empty prefix.
///
/// ⚠ **The remaining count excludes `offer_id`**, because step 1's write is
/// dispatched and this read may still see it. ⛔ **It is an awaited listing**
/// (`tree_children_async`), not the mirror: the Sharing window lists from the
/// shares prefix and never subscribed `offers_prefix`, so on a cold Worker
/// mirror the sync count read 0 and withdrew the list share while offers
/// remained, listed and unreadable (`B-193` risk 2, R4). Direct answers at the
/// call; Worker finishes in a spawned task ([`write_now`]). A listing that
/// fails keeps the list share: a grant over a prefix is the smaller wrong than
/// offers nobody can list.
///
/// [`write_now`]: crate::adapters::entity::writer_handle::write_now
///
/// **What none of it does is delete bytes.** Content is hash-addressed and
/// `handle_get` serves by hash, so a peer holding the content id can still
/// fetch it. Every surface reaching this says *stop offering*, never *delete*.
pub fn withdraw_offer_fully(
    peers: &crate::adapters::entity::peers::Peers,
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    offer_id: &str,
) {
    withdraw_offer(writer, peer_id, offer_id);
    crate::domain::share::withdraw_share(writer, peer_id, offer_id);
    let listing = peers.tree_children_async(peer_id, &offers_prefix(APP_ID, peer_id));
    let (writer, peer_id, offer_id) = (writer.clone(), peer_id.to_string(), offer_id.to_string());
    crate::adapters::entity::writer_handle::write_now(async move {
        let remaining = match listing.await {
            Ok(listing) => listing.bound().filter(|e| e.name() != offer_id).count(),
            Err(e) => {
                tracing::warn!(error = %e, "withdraw_offer_fully: the offers listing failed; the list share stays");
                return;
            }
        };
        if remaining == 0 {
            let list = crate::domain::share::Share::offer_list(&peer_id, crate::domain::share::now_epoch_ms());
            crate::domain::share::withdraw_share(&writer, &peer_id, &list.id());
        }
    });
}

/// **Start offering** — [`withdraw_offer_fully`]'s twin, and the ONE place an
/// offer's two share rows are written: the offer's own share, and the offer
/// LIST's (`Share::offer_list`, `B-102`), which is what grants a puller the
/// listing at all. Without the second, an offer is authorized to be read by
/// somebody with no authorized way to discover it.
///
/// ⛔ Earned 2026-11-11: this lived inline in the window's offer path only, so
/// the Shell's `offer` verb published offers nobody could list —
/// `make e2e-webrtc-file` (which offers from the Shell) was red from `B-102`'s
/// close until this. Every offer path calls this. Returns the failures, each
/// already a sentence; an empty vec is success.
pub fn publish_offer_shares(
    writer: &crate::adapters::entity::writer_handle::WriterHandle,
    peer_id: &str,
    offer: &FileOffer,
    now: u64,
) -> Vec<String> {
    let mut failed = Vec::new();
    let share = crate::domain::share::Share::from_file_offer(offer, now);
    if let Err(e) = crate::domain::share::publish_share(writer, peer_id, &share) {
        failed.push(format!("share publish failed: {e}"));
    }
    // Idempotent: the id is a slug of the prefix, so re-offering overwrites one
    // row rather than accumulating.
    let list = crate::domain::share::Share::offer_list(peer_id, now);
    if let Err(e) = crate::domain::share::publish_share(writer, peer_id, &list) {
        failed.push(format!("offer-list share publish failed: {e}"));
    }
    failed
}

#[cfg(test)]
thread_local! {
    /// Hashes asked for by [`fetch_into`] on this thread: what a read cost.
    static FETCHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`FETCHED`] so far, for a gate in another module on what a pass cost.
#[cfg(test)]
pub(crate) fn fetched_so_far() -> usize {
    FETCHED.with(|f| f.get())
}

/// A `system/content/blob` that DECLARES `total_size` over `chunks` — whatever
/// they really add up to. What a modified build or a careless implementation
/// can send; the receiving walks must not take it at its word.
#[cfg(test)]
pub(crate) fn declared_manifest(total_size: u64, chunks: &[Hash]) -> Entity {
    Entity::new(
        entity_types::TYPE_CONTENT_BLOB,
        to_ecf(&Value::Map(vec![
            (text("total_size"), integer(total_size as i64)),
            (text("chunk_size"), integer(CHUNK_TARGET as i64)),
            (text("chunking"), integer(1)),
            (text("chunks"), Value::Array(chunks.iter().map(|c| ecf_bytes(c.to_bytes())).collect())),
        ])),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    // `.get(field)` on a CBOR map — used only by the wire-shape assertions.
    use entity_ecf::ValueExt;

    /// ⛔ `B-153` H6: **a whole-file read refuses a manifest over the limit
    /// before it fetches a chunk.** The manifest names a chunk nobody holds, so
    /// a walk that fetched anything would say *stalled*; this one says the size.
    /// And the streaming form, which has no limit, is not refused by it.
    #[tokio::test]
    async fn a_whole_file_read_refuses_a_manifest_over_the_limit_before_a_chunk() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let (ghost, _) = chunk_bytes(b"a chunk nobody holds").unwrap();
        let big = declared_manifest(MAX_OFFER_BYTES + 1, &[ghost.content_hash]);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&big), Vec::new()).await.unwrap();

        let err = read_own_offer(&dispatch, &big.content_hash).await.expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "refused for its size, before a chunk: {err}");
        assert!(err.contains("16.0 MB"), "{err}");

        let at_limit = declared_manifest(MAX_OFFER_BYTES, &[ghost.content_hash]);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&at_limit), Vec::new()).await.unwrap();
        let err = read_own_offer(&dispatch, &at_limit.content_hash).await.expect_err("its chunk is not held");
        assert!(err.contains("stalled"), "exactly the limit is admitted, and then walked: {err}");

        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &big.content_hash, |_, _| {}, |_| {})
            .await
            .expect_err("its chunk is not held");
        assert!(err.contains("stalled"), "the streaming form has no whole-file limit: {err}");
    }

    /// ⛔ `B-153` H6: **a lying manifest feeds nothing past its declared size.**
    /// It declares 10 bytes over three real chunks: the walk stops at the first
    /// chunk that would go over, and the sink was never fed a byte of it.
    #[tokio::test]
    async fn a_lying_manifest_feeds_nothing_past_its_declared_size() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let raw = noise(CHUNK_TARGET * 3, 0x11e5);
        ingest_into(&dispatch, NAMESPACE, &raw).await.unwrap();
        let (_, chunks) = chunk_bytes(&raw).unwrap();
        let hashes: Vec<Hash> = chunks.iter().map(|c| c.content_hash).collect();
        let lie = declared_manifest(10, &hashes);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&lie), Vec::new()).await.unwrap();

        let mut fed = 0usize;
        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &lie.content_hash, |_, _| {}, |p| fed += p.len())
            .await
            .expect_err("more than it declared");
        assert!(err.contains("carry more than the 10 bytes"), "{err}");
        assert!(fed <= 10, "the sink was fed {fed} bytes of a file that declared 10");
        assert!(read_own_offer(&dispatch, &lie.content_hash).await.is_err());
        // Keeping it stops at the same byte (everything is here, so no peer is asked).
        let err = hold_from(&dispatch, "nobody", NAMESPACE, &lie.content_hash).await.expect_err("more than it declared");
        assert!(err.contains("carry more than the 10 bytes"), "{err}");
    }

    /// ⭐ `B-153` H8: **a ranged read reads only the chunks that cover it** —
    /// the bytes are `raw[start..end]` for every range, clamped like a slice,
    /// and once the lengths are known a range inside one chunk asks for that
    /// chunk and the manifest, not the file. (It reassembled the whole file per
    /// range: an app reading 64 KiB at a time was O(n²).)
    #[tokio::test]
    async fn a_ranged_read_reads_only_the_chunks_that_cover_it() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let raw = noise(CHUNK_TARGET * 6 + 333, 0x4a9e);
        let blob = ingest_into(&dispatch, NAMESPACE, &raw).await.unwrap().content_hash;
        let (_, chunks) = chunk_bytes(&raw).unwrap();
        assert!(chunks.len() >= 5, "fixture: several chunks, got {}", chunks.len());
        let len = raw.len() as u64;
        let mut known = ChunkLengths::default();
        for (start, end) in [(0, 10), (len - 5, len), (len - 5, len + 100), (len + 1, len + 9), (77, 77), (1000, 3 * CHUNK_TARGET as u64 + 17), (0, len)] {
            let (got, size) = read_range_in(&dispatch, NAMESPACE, &blob, start, end, &mut known).await.unwrap();
            let (s, e) = (start.min(len) as usize, end.min(len) as usize);
            assert_eq!(size, len);
            assert!(got == raw[s.min(e)..e], "bytes {start}..{end}");
        }
        assert_eq!(known.lens.len(), chunks.len(), "a whole read learned every length");

        // The last chunk alone: one chunk and the manifest, not the file.
        let last = len - 1;
        let before = FETCHED.with(|f| f.get());
        let (got, _) = read_range_in(&dispatch, NAMESPACE, &blob, last, len, &mut known).await.unwrap();
        assert_eq!(got, raw[last as usize..]);
        let asked = FETCHED.with(|f| f.get()) - before;
        assert_eq!(asked, 2, "a range in the last chunk asked for {asked} hashes of a {}-chunk file", chunks.len());
    }

    /// ⭐ `B-153` P3: **a file ingested a piece at a time is the same file** — the
    /// id [`chunk_bytes`] gives it, every chunk held, the bytes back exact — and
    /// it was read in order, never more than [`READ_PIECE_BYTES`] at once, and
    /// never whole.
    #[tokio::test]
    async fn a_file_ingested_a_piece_at_a_time_is_the_same_file() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let writer = peers.writer_handle_for(&pid).expect("writer");
        for len in [0usize, 5, CHUNK_TARGET * 5 + 7] {
            let raw = noise(len, 0xf11e + len as u64);
            let reads = std::cell::RefCell::new(Vec::new());
            let blob = ingest_stream(&dispatch, NAMESPACE, len as u64, |start, end| {
                reads.borrow_mut().push((start, end));
                std::future::ready(Ok(raw[start as usize..end as usize].to_vec()))
            })
            .await
            .expect("ingested");
            let (whole, chunks) = chunk_bytes(&raw).unwrap();
            assert_eq!(blob.content_hash, whole.content_hash, "len {len}: a different file id");
            for c in &chunks {
                assert!(writer.content_has(&c.content_hash), "len {len}: a chunk was not ingested");
            }
            // Read back in the namespace it was ingested in. This read went through
            // `person_files::read_bytes` (`user-files`) until core-rust `5af1adf`, and passed
            // only because `get` served any hash the store held: since then a hash answers
            // only where its namespace binds it.
            assert_eq!(read_own_in(&dispatch, NAMESPACE, &blob.content_hash).await.unwrap(), raw, "len {len}");
            let reads = reads.into_inner();
            let mut at = 0;
            for (start, end) in &reads {
                assert_eq!(*start, at, "read in order, each piece once");
                assert!(end - start <= READ_PIECE_BYTES, "a piece, never the file");
                at = *end;
            }
            assert_eq!(at, len as u64, "read to the end");
        }
    }

    /// The hand-written params are byte-for-byte the envelope `to_ecf` writes
    /// from values, with and without a manifest, and the handler takes them.
    #[test]
    fn batch_params_are_the_ecf_of_the_envelope() {
        let raw = noise(CHUNK_TARGET * 3 + 11, 0xba7c);
        let (blob, chunks) = chunk_bytes(&raw).unwrap();
        for root in [None, Some(&blob)] {
            let included: Vec<(Value, Value)> = chunks
                .iter()
                .map(|c| (ecf_bytes(c.content_hash.to_bytes()), inline_entity(c).unwrap()))
                .collect();
            let mut envelope = Vec::new();
            if let Some(b) = root {
                envelope.push((text("root"), inline_entity(b).unwrap()));
            }
            envelope.push((text("included"), Value::Map(included)));
            let want = to_ecf(&Value::Map(vec![(text("envelope"), Value::Map(envelope))]));
            assert_eq!(ingest_batch_params(root, &chunks).unwrap().data, want, "root: {}", root.is_some());
        }
    }

    /// `B-153` P3b: the pull checks a closure without reassembling it — a chunk
    /// is a chunk with a payload, and their sizes are what its manifest says.
    #[tokio::test(flavor = "current_thread")]
    async fn a_pulled_closure_is_checked_chunk_by_chunk() {
        let raw = noise(CHUNK_TARGET * 2 + 5, 0xc10e);
        let (blob, chunks) = chunk_bytes(&raw).unwrap();
        let sum: u64 = chunks.iter().map(|c| chunk_payload_len(c).unwrap()).sum();
        assert_eq!(sum, raw.len() as u64, "the payloads are the file");
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        store.put(blob.clone()).unwrap();
        assert_eq!(blob_chunk_hashes_async(&store, &blob.content_hash).await.unwrap().0, raw.len() as u64);
        let err = chunk_payload_len(&blob).expect_err("a manifest is not a chunk");
        assert!(err.contains("not a chunk"), "{err}");
        let no_payload = Entity::new(entity_types::TYPE_CONTENT_CHUNK, to_ecf(&Value::Map(vec![(text("other"), ecf_bytes(vec![1]))]))).unwrap();
        assert!(chunk_payload_len(&no_payload).unwrap_err().contains("no payload"));
    }

    /// `B-153` P3b-2: a read feeds the bytes in order, a batch at a time, and a
    /// manifest whose size its chunks do not add up to is an `Err` (the caller
    /// throws away what it was fed, and saves nothing).
    #[tokio::test]
    async fn a_closure_is_read_in_order_and_a_lying_manifest_is_refused() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let raw = noise(CHUNK_TARGET * (FETCH_BATCH + 2), 0x0de5);
        let blob = ingest_into(&dispatch, NAMESPACE, &raw).await.unwrap();
        let mut got = Vec::new();
        let n = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &blob.content_hash, |_, _| {}, |p| {
            got.extend_from_slice(p)
        })
        .await
        .unwrap();
        assert_eq!((n, got == raw), (raw.len() as u64, true), "fed in order, every byte");

        let (_, chunks) = chunk_bytes(&raw).unwrap();
        let lie = Entity::new(
            entity_types::TYPE_CONTENT_BLOB,
            to_ecf(&Value::Map(vec![
                (text("total_size"), integer(raw.len() as i64 + 1)),
                (text("chunk_size"), integer(CHUNK_TARGET as i64)),
                (text("chunking"), integer(1)),
                (text("chunks"), Value::Array(chunks.iter().map(|c| ecf_bytes(c.content_hash.to_bytes())).collect())),
            ])),
        )
        .unwrap();
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&lie), Vec::new()).await.unwrap();
        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &lie.content_hash, |_, _| {}, |_| {})
            .await
            .expect_err("a manifest one byte longer than its chunks");
        assert!(err.contains("add up to"), "{err}");
    }

    /// A file that is shorter than it said (changed on disk while being read) is
    /// refused, never stored as a different file under the old size.
    #[tokio::test]
    async fn a_file_that_changes_while_it_is_read_is_refused() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let err = ingest_stream(&dispatch, NAMESPACE, 3 * READ_PIECE_BYTES, |start, end| {
            let short = if start > 0 { (end - start) as usize - 1 } else { (end - start) as usize };
            std::future::ready(Ok(vec![7u8; short]))
        })
        .await
        .expect_err("a short piece");
        assert!(err.contains("changed while it was read"), "{err}");
    }

    #[test]
    fn a_manifest_round_trips() {
        let (blob, _) = chunk_bytes(b"hello").unwrap();
        let offer = FileOffer {
            name: "notes.txt".into(),
            size: 5,
            blob: blob.content_hash,
            from: "PEER_A".into(),
            source: None,
        };
        let decoded = decode_manifest(&manifest_entity(&offer).unwrap()).unwrap();
        assert_eq!(decoded, offer);
        assert_eq!(decoded.id(), blob.content_hash.to_hex());
    }

    #[test]
    fn a_manifest_without_an_app_keeps_the_bytes_it_had_before_the_field_existed() {
        // Built by hand in the pre-field layout, NOT through `manifest_entity`:
        // a fixture from the encoder under test would move with it.
        let (blob, _) = chunk_bytes(b"hello").unwrap();
        let legacy = Entity::new(
            OFFER_TYPE,
            to_ecf(&Value::Map(vec![
                (text("name"), text("notes.txt")),
                (text("size"), integer(5)),
                (text("blob"), ecf_bytes(blob.content_hash.to_bytes())),
                (text("from"), text("PEER_A")),
            ])),
        )
        .unwrap();
        let offer = FileOffer {
            name: "notes.txt".into(),
            size: 5,
            blob: blob.content_hash,
            from: "PEER_A".into(),
            source: None,
        };
        let now = manifest_entity(&offer).unwrap();
        assert_eq!(now.data, legacy.data, "a person's own offer must not re-encode");
        assert_eq!(now.content_hash, legacy.content_hash);
        // And the old manifest still decodes, as a person's offer.
        assert_eq!(decode_manifest(&legacy).unwrap(), offer);
    }

    #[test]
    fn an_offer_records_the_app_it_came_from() {
        let (blob, _) = chunk_bytes(b"report").unwrap();
        let offer = FileOffer {
            name: "report.txt".into(),
            size: 6,
            blob: blob.content_hash,
            from: "PEER_A".into(),
            source: Some(OfferSource {
                set: "apps".into(),
                app: "alpine".into(),
                name: "Alpine Linux".into(),
            }),
        };
        let entity = manifest_entity(&offer).unwrap();
        assert_eq!(decode_manifest(&entity).unwrap(), offer);
        // Pinned by literal: other peers read this key.
        let value: Value = ciborium::from_reader(entity.data.as_slice()).unwrap();
        let src = value.get("app").expect("the source is encoded under `app`");
        assert_eq!(src.get("id").unwrap().as_text(), Some("alpine"));
        assert_eq!(src.get("set").unwrap().as_text(), Some("apps"));
    }

    #[test]
    fn an_unreadable_app_field_keeps_the_file_and_drops_only_the_label() {
        let (blob, _) = chunk_bytes(b"x").unwrap();
        let body = |app: Value| {
            Entity::new(
                OFFER_TYPE,
                to_ecf(&Value::Map(vec![
                    (text("name"), text("x.bin")),
                    (text("size"), integer(1)),
                    (text("blob"), ecf_bytes(blob.content_hash.to_bytes())),
                    (text("from"), text("P")),
                    (text("app"), app),
                ])),
            )
            .unwrap()
        };
        for bad in [
            text("alpine"),
            Value::Map(vec![(text("id"), text("alpine"))]),
            Value::Map(vec![(text("set"), text("")), (text("id"), text("alpine"))]),
        ] {
            let offer = decode_manifest(&body(bad.clone())).expect("the file must still list");
            assert_eq!(offer.name, "x.bin");
            assert_eq!(offer.source, None, "{bad:?} is not a usable source");
        }
        // No display name: the id stands in, rather than dropping the source.
        let named = decode_manifest(&body(Value::Map(vec![
            (text("set"), text("apps")),
            (text("id"), text("alpine")),
        ])))
        .unwrap();
        assert_eq!(named.source.unwrap().name, "alpine");
    }

    #[test]
    fn a_foreign_or_malformed_manifest_decodes_to_none() {
        // Wrong type: a stranger's tree holds whatever they put there.
        let wrong = Entity::new("app/other/thing", to_ecf(&Value::Null)).unwrap();
        assert!(decode_manifest(&wrong).is_none());
        // Right type, missing fields → None rather than a half-filled offer.
        let partial = Entity::new(OFFER_TYPE, to_ecf(&Value::Map(vec![(text("name"), text("x"))])))
            .unwrap();
        assert!(decode_manifest(&partial).is_none());
    }

    /// Deterministic noise, so FastCDC finds content-defined boundaries rather
    /// than cutting a periodic pattern at its max size every time.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn chunking_is_content_addressed_and_complete() {
        // ~5 targets of bytes, so the blob really lists several chunks.
        let raw = noise(CHUNK_TARGET * 5 + 7, 0x5eed);
        let (blob, chunks) = chunk_bytes(&raw).unwrap();
        assert!(chunks.len() >= 2, "several chunks, got {}", chunks.len());

        // The blob names exactly these chunks, in order — and reassembling
        // from them alone returns the original bytes.
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        store.put(blob.clone()).unwrap();
        for c in &chunks {
            store.put(c.clone()).unwrap();
        }
        let (total, listed) = blob_chunk_hashes_async(&store, &blob.content_hash).await.unwrap();
        assert_eq!(total, raw.len() as u64);
        assert_eq!(
            listed,
            chunks.iter().map(|c| c.content_hash).collect::<Vec<_>>()
        );
        assert_eq!(entity_content::reassemble_async(&store, &blob.content_hash).await.unwrap(), raw);

        // Identical bytes chunk to an identical blob — this is what makes the
        // blob hash usable as the offer id (re-offering overwrites one row).
        let (again, _) = chunk_bytes(&raw).unwrap();
        assert_eq!(again.content_hash, blob.content_hash);
    }

    /// `B-60`: the person's files, File Transfer, sites and app assets are ONE
    /// chunker, so the same bytes are the same blob whichever road wrote them.
    #[test]
    fn a_file_chunks_to_the_same_blob_as_an_app_asset_or_a_site_asset() {
        let raw = noise(CHUNK_TARGET * 3 + 11, 0xa55e7);
        let (blob, _) = chunk_bytes(&raw).unwrap();
        let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let (asset, _) = crate::domain::apps::assets::stage_bytes(&raw, &store).unwrap();
        assert_eq!(blob.content_hash, asset.blob, "an app asset of the same bytes");
    }

    /// The property the operator asked for: an edit in the middle of a big
    /// file leaves most of its chunks alone, so a sync re-sends only what moved.
    /// A fixed chunker fails this — an insertion shifts every chunk after it.
    #[test]
    fn an_insertion_in_the_middle_keeps_the_chunks_around_it() {
        let raw = noise(CHUNK_TARGET * 8, 0xed17);
        let mut edited = raw.clone();
        let mid = raw.len() / 2;
        edited.splice(mid..mid, b"seven b".iter().copied());

        let (_, before) = chunk_bytes(&raw).unwrap();
        let (_, after) = chunk_bytes(&edited).unwrap();
        let before: std::collections::HashSet<Hash> =
            before.iter().map(|c| c.content_hash).collect();
        let changed = after.iter().filter(|c| !before.contains(&c.content_hash)).count();
        assert!(
            changed <= 2,
            "a 7-byte insertion re-chunked {changed} of {} chunks",
            after.len()
        );
        for c in &after {
            // max chunk size is 2 × the target: what bounds a FETCH_BATCH reply.
            let data = c.data.len();
            assert!(data <= CHUNK_TARGET * 2 + 64, "chunk over the max: {data} bytes");
        }
    }

    #[test]
    fn ingest_params_carry_the_blob_as_root_and_chunks_keyed_by_hash() {
        let raw = noise(CHUNK_TARGET * 2 + 1, 97);
        let (blob, chunks) = chunk_bytes(&raw).unwrap();
        let params = ingest_params(&blob, &chunks).unwrap();
        let value: Value = ciborium::from_reader(params.data.as_slice()).unwrap();
        let envelope = value.get("envelope").expect("envelope mode");

        // Root is the blob, in the `{type, data}` shape the handler decodes.
        let root = envelope.get("root").unwrap();
        assert_eq!(root.get("type").unwrap().as_text(), Some("system/content/blob"));

        // Every included key is its entity's own content hash — the handler
        // rejects a mismatch, so getting this wrong is a 400 at the far end.
        let included = envelope.get("included").unwrap().as_map().unwrap().clone();
        assert_eq!(included.len(), chunks.len());
        for (key, ent) in &included {
            let h = Hash::from_bytes(key.as_bytes().unwrap()).unwrap();
            let round = Entity::new(
                ent.get("type").unwrap().as_text().unwrap(),
                to_ecf(ent.get("data").unwrap()),
            )
            .unwrap();
            assert_eq!(round.content_hash, h, "included entity must hash to its key");
        }
    }

    /// A user can pick a 0-byte file, so the chunker has to have an answer for
    /// one. Whatever it is, it must be an answer and not a panic — and the
    /// count we *state* before the work starts has to agree with it.
    #[tokio::test(flavor = "current_thread")]
    async fn an_empty_file_chunks_without_panicking() {
        match chunk_bytes(b"") {
            Ok((blob, chunks)) => {
                // Round-trips to nothing, which is the honest result.
                let store: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
                store.put(blob.clone()).unwrap();
                for c in &chunks {
                    store.put(c.clone()).unwrap();
                }
                assert_eq!(
                    entity_content::reassemble_async(&store, &blob.content_hash).await.unwrap(),
                    Vec::<u8>::new()
                );
                assert!(
                    chunks.len() as u64 <= chunk_estimate(0),
                    "an empty file must not claim more chunks than the count the \
                     window prints ({} stated, {} produced)",
                    chunk_estimate(0),
                    chunks.len()
                );
            }
            // A refusal is equally acceptable — it reaches the user as
            // "offer failed: …" rather than as a frozen tab.
            Err(e) => assert!(!e.is_empty(), "a refusal must say something"),
        }
    }

    #[test]
    fn get_params_encode_hashes_as_bstr_records() {
        let (blob, _) = chunk_bytes(b"x").unwrap();
        let params = get_params(&[blob.content_hash]).unwrap();
        let value: Value = ciborium::from_reader(params.data.as_slice()).unwrap();
        let arr = value.get("hashes").unwrap().as_array().unwrap().clone();
        assert_eq!(arr.len(), 1);
        assert_eq!(
            Hash::from_bytes(arr[0].as_bytes().unwrap()).unwrap(),
            blob.content_hash
        );
    }

    #[test]
    fn the_namespace_resource_is_peer_qualified() {
        // The handler writes the §6.4.2 presence binding at
        // `{resource}/{hex(H)}`; an unqualified namespace would bind outside
        // any peer's tree.
        assert_eq!(
            namespace_resource("PEER_A"),
            "/PEER_A/system/content/files"
        );
    }
}
