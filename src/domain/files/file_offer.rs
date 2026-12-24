//! `file_offer` — a browser peer as the **serving** side of a file transfer.
//!
//! ⭐ **Its portable half is `files-host`'s** (`entity_sdk_files::file_offer`,
//! `DESIGN-2026-11-27-a` slice 5), re-exported below, **with this module's full
//! doc**. What stays here takes the app's `Peers` façade, a `DispatchHandle`, a
//! window watch, or the app's words.

pub use entity_sdk_files::file_offer::*;
use crate::adapters::entity::dispatch_ext::DispatchExt;

#[cfg(test)] // used only by this file's tests, through `use super::*`
use std::sync::Arc;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_content::blob_chunk_hashes_async;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_ecf::{bytes as ecf_bytes, integer, text, to_ecf, Value};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_entity::Entity;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_hash::Hash;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_store::ContentStore;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use entity_store::MemoryContentStore;

use crate::app_paths::{offer_path, offers_prefix, APP_ID};
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::dispatch_handle::DispatchHandle;
#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::remote_read::{empty_params, remote_execute, resource_opts};

/// In [`crate::base::bytes`], below every module that checks it; re-exported so `file_offer::` callers
/// are unchanged.
#[cfg(test)] // used only by this file's tests, through `use super::*`
pub use crate::base::bytes::{human_bytes, MAX_OFFER_BYTES};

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
/// (`DispatchHandle::content_remove` refuses while a live path binds the blob, and
/// the presence binding is exactly such a path), so the honest surface says
/// "stop offering", never "delete".
pub fn withdraw_offer(writer: &crate::adapters::entity::dispatch_handle::DispatchHandle, peer_id: &str, offer_id: &str) {
    writer.remove_detached(offer_path(APP_ID, peer_id, offer_id));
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
/// [`write_now`]: crate::adapters::entity::dispatch_ext::write_now
///
/// **What none of it does is delete bytes.** Content is hash-addressed and
/// `handle_get` serves by hash, so a peer holding the content id can still
/// fetch it. Every surface reaching this says *stop offering*, never *delete*.
pub fn withdraw_offer_fully(
    peers: &crate::adapters::entity::peers::Peers,
    writer: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    peer_id: &str,
    offer_id: &str,
) {
    withdraw_offer(writer, peer_id, offer_id);
    crate::domain::share::withdraw_share(writer, peer_id, offer_id);
    let listing = peers.tree_children_async(peer_id, &offers_prefix(APP_ID, peer_id));
    let (writer, peer_id, offer_id) = (writer.clone(), peer_id.to_string(), offer_id.to_string());
    crate::adapters::entity::dispatch_ext::write_now(async move {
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
    writer: &crate::adapters::entity::dispatch_handle::DispatchHandle,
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

/// A `system/content/blob` that DECLARES `sizes` (one per chunk, summing to its
/// `total_size`) over `chunks` — whatever they really hold. What a modified build
/// or a careless implementation can send; the receiving walks must not take it at
/// its word. ⛔ **Well-formed on purpose** (CONTENT v3.9): a blob without `sizes`,
/// or whose sizes do not add up to its total, is refused by the kernel's one decode
/// before any walk of ours runs, so a lie a walk must catch is a lie about the
/// chunks, never about the arithmetic.
#[cfg(test)]
pub(crate) fn declared_manifest(sizes: &[u64], chunks: &[Hash]) -> Entity {
    assert_eq!(sizes.len(), chunks.len(), "fixture: one declared size per chunk");
    Entity::new(
        entity_types::TYPE_CONTENT_BLOB,
        to_ecf(&Value::Map(vec![
            (text("total_size"), integer(sizes.iter().sum::<u64>() as i64)),
            (text("chunk_size"), integer(CHUNK_TARGET as i64)),
            (text("chunking"), integer(entity_types::CONTENT_CHUNKING_FASTCDC as i64)),
            (text("chunks"), Value::Array(chunks.iter().map(|c| ecf_bytes(c.to_bytes())).collect())),
            (text("sizes"), Value::Array(sizes.iter().map(|n| integer(*n as i64)).collect())),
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
        let big = declared_manifest(&[MAX_OFFER_BYTES + 1], &[ghost.content_hash]);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&big), Vec::new()).await.unwrap();

        let err = read_own_offer(&dispatch, &big.content_hash).await.expect_err("over the limit");
        assert!(err.contains("files up to 16.0 MB are supported"), "refused for its size, before a chunk: {err}");
        assert!(err.contains("16.0 MB"), "{err}");

        let at_limit = declared_manifest(&[MAX_OFFER_BYTES], &[ghost.content_hash]);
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
        let lie = declared_manifest(&[8, 1, 1], &hashes);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&lie), Vec::new()).await.unwrap();

        let mut fed = 0usize;
        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &lie.content_hash, |_, _| {}, |p| fed += p.len())
            .await
            .expect_err("more than it declared");
        assert!(err.contains("the blob's sizes[0] is 8"), "{err}");
        assert!(fed <= 10, "the sink was fed {fed} bytes of a file that declared 10");
        assert!(read_own_offer(&dispatch, &lie.content_hash).await.is_err());
        // Keeping it stops at the same byte (everything is here, so no peer is asked).
        let err = hold_from(&dispatch, "nobody", NAMESPACE, &lie.content_hash).await.expect_err("more than it declared");
        assert!(err.text().contains("the blob's sizes[0] is 8"), "{err}");
    }

    /// ⛔ **`B-349`, red first — CONTENT v3.9 R1 on every walk**: a manifest
    /// whose sizes add up to its total, over its real chunks, but which puts a
    /// byte in the wrong chunk. A walk that kept only a running sum fed every
    /// byte and answered *ok*; v3.9 says a chunk is the length its `sizes[i]`
    /// names or it is refused — the whole read, the stream, a keep and a range
    /// read alike, before a byte of it is used.
    #[tokio::test]
    async fn a_chunk_that_is_not_its_declared_size_is_refused_by_every_walk() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let raw = noise(CHUNK_TARGET * 3, 0x5123);
        ingest_into(&dispatch, NAMESPACE, &raw).await.unwrap();
        let (_, chunks) = chunk_bytes(&raw).unwrap();
        assert!(chunks.len() >= 2, "fixture: two chunks at least, got {}", chunks.len());
        let mut sizes: Vec<u64> = chunks.iter().map(|c| entity_content::chunk_payload_size(c).unwrap()).collect();
        sizes[0] += 1;
        sizes[1] -= 1;
        let hashes: Vec<Hash> = chunks.iter().map(|c| c.content_hash).collect();
        let lie = declared_manifest(&sizes, &hashes);
        assert_eq!(sizes.iter().sum::<u64>(), raw.len() as u64, "fixture: the sum is honest");
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&lie), Vec::new()).await.unwrap();

        let mut fed = 0usize;
        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &lie.content_hash, |_, _| {}, |p| fed += p.len())
            .await
            .expect_err("chunk 0 is not its declared size");
        assert!(err.contains("sizes[0]"), "{err}");
        assert_eq!(fed, 0, "a chunk of the wrong size fed the sink");
        let err = read_own_offer(&dispatch, &lie.content_hash).await.expect_err("the whole read");
        assert!(err.contains("sizes[0]"), "{err}");
        let err = hold_from(&dispatch, "nobody", NAMESPACE, &lie.content_hash).await.expect_err("a keep");
        assert!(err.text().contains("sizes[0]"), "{err}");
        let err = read_range_in(&dispatch, NAMESPACE, &lie.content_hash, 0, 10).await.expect_err("a range read");
        assert!(err.contains("sizes[0]"), "{err}");
    }

    /// ⭐ `B-153` H8: **a ranged read reads only the chunks that cover it** —
    /// the bytes are `raw[start..end]` for every range, clamped like a slice,
    /// and a range inside one chunk asks for that chunk and the manifest, not
    /// the file. (It reassembled the whole file per range: an app reading 64 KiB
    /// at a time was O(n²).) ⭐ **On the first read of a file too**: the
    /// manifest's `sizes` (CONTENT v3.9) say where each chunk starts, so nothing
    /// before the range is read to learn it.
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

        // The last chunk alone, before anything else is read: one chunk and the
        // manifest, not the file.
        let last = len - 1;
        let before = FETCHED.with(|f| f.get());
        let (got, _) = read_range_in(&dispatch, NAMESPACE, &blob, last, len).await.unwrap();
        assert_eq!(got, raw[last as usize..]);
        let asked = FETCHED.with(|f| f.get()) - before;
        assert_eq!(asked, 2, "a cold range in the last chunk asked for {asked} hashes of a {}-chunk file", chunks.len());

        for (start, end) in [(0, 10), (len - 5, len), (len - 5, len + 100), (len + 1, len + 9), (77, 77), (1000, 3 * CHUNK_TARGET as u64 + 17), (0, len)] {
            let (got, size) = read_range_in(&dispatch, NAMESPACE, &blob, start, end).await.unwrap();
            let (s, e) = (start.min(len) as usize, end.min(len) as usize);
            assert_eq!(size, len);
            assert!(got == raw[s.min(e)..e], "bytes {start}..{end}");
        }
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
        let writer = peers.dispatch_handle(&pid).expect("writer");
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
        // Its real sizes, the last one byte longer: one byte more than its chunks hold.
        let mut sizes: Vec<u64> = chunks.iter().map(|c| entity_content::chunk_payload_size(c).unwrap()).collect();
        *sizes.last_mut().unwrap() += 1;
        let hashes: Vec<Hash> = chunks.iter().map(|c| c.content_hash).collect();
        let lie = declared_manifest(&sizes, &hashes);
        ingest_batch(&dispatch, &namespace_resource_for(&pid, NAMESPACE), Some(&lie), Vec::new()).await.unwrap();
        let err = walk_closure_into(&dispatch, Holder::Local, NAMESPACE, &lie.content_hash, |_, _| {}, |_| {})
            .await
            .expect_err("a manifest one byte longer than its chunks");
        assert!(err.contains(&format!("the blob's sizes[{}]", sizes.len() - 1)), "the last chunk is one byte short: {err}");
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
