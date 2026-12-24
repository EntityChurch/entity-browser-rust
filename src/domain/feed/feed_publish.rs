//! `APP-CONVENTION-FEED` §1.1 and §4 — **publishing a feed.** Phase 2b.
//!
//! [`crate::domain::feed`] is the codec and [`crate::domain::feed::feed_read`] is the consumer. This
//! is the emitter: entries and their detached signatures and the index,
//! projected through the same [`RootProjector`] a site publish uses.
//!
//! **The reader half used to live here** and moved out once it had somewhere to
//! go. Keeping it beside the publisher was right while it had no other consumer
//! — a reader with no publisher to test it against is the shape this module
//! exists to argue against — and it stopped being right the moment a window
//! needed it, because this module is `cfg(not(wasm32))` and that gate was
//! **hiding a synchronous [`TreeSource`](crate::domain::feed::feed_read::TreeSource) in a
//! codebase where every real source of a foreign entity is `async`.* See
//! [`crate::domain::feed::feed_read`]'s module doc: the seam built to make the reader testable
//! had made it unshippable, and only a module nothing could import kept it out
//! of sight.
//!
//! ## Why this is the slice rather than `FEED-R2` alone
//!
//! The handoff scoped 2b as *"mint the signature entity"*, which is two dozen
//! lines and would have left **three consecutive phases of codec with no
//! consumer**. That is the population problem this repo has been bitten by
//! twice — *green because the failing configuration was not in the test
//! population, not green by inheritance* — and a format module's round-trip test
//! cannot see anything that lives between the modules. Everything in §6 below
//! was found by closing the loop and none of it by reading.
//!
//! **Nothing here is user-facing and nothing is on the wire.** No CLI verb
//! publishes a feed; the gate is a native test that publishes into a temp dir
//! and reads it back. That is deliberate — the point is to exercise the design,
//! not to ship a surface.
//!
//! ## 1. Where an entry lives, and why the convention does not say
//!
//! §2: ***"The cross-impl contract is the type tag, not the path."*** Aggregation
//! is a `type_filter` query over the universal tree, so the tag is the index key
//! and the tree path is a local choice. We bind an entry at
//! [`entry_key`] — `app/feed/entries/{hex(entry_hash)}` — **keyed by its own
//! content hash**, for a reason worth keeping: §2.2.1 makes every reference to an
//! entry a **pin**, so the entry's identity *is* its hash, and a mutable key
//! would let a publisher move different bytes under the address a `via: path`
//! hint names. A key that is the identity cannot drift from it.
//!
//! **A consumer does not need to know this key.** A pin resolves by hash out of
//! the projected closure, and [`read_feed`] reaches every entry through the
//! index. The key exists so the publisher can bind, and so that §4.3 rule 6's
//! fallback has something to enumerate.
//!
//! ## 2. Pages fill oldest-first and are read newest-first, and getting that
//! backwards rewrites the archive on every post
//!
//! §4.3 rule 1 makes pages **key-addressed, never hash-chained**, so that
//! *"rewriting page 12 changes page 12's binding and nothing else"*. That
//! property only holds if a **new entry lands on the LAST page** — page 0 is the
//! oldest. Fill newest-first instead and every publish shifts every entry one
//! slot, so every page is rewritten, every reader's cursor is invalidated, and
//! §4.3 rule 3's *never renumber* is violated by the ordinary act of posting.
//!
//! **Within** a page the order is newest-first (§4.5), and it is **authored**,
//! not derived. So the two orders run opposite to each other by design:
//! [`plan_index`] takes entries oldest-first, chunks them in that order, and
//! reverses inside each chunk.
//!
//! **And the ordering is only half of rule 1's property — the other half is the
//! CLOCK, which the first cut of this module got wrong and its own gate could
//! not see.** Every page was stamped with the instant of the publish, so a
//! publisher posting tomorrow rewrote every page's bytes, re-projected the whole
//! archive and invalidated every page a reader had cached — rule 1's cost
//! argument defeated by the ordinary act of posting, which is the same sentence
//! §2 opens with about the ordering. It passed because
//! `posting_again_rewrites_only_the_last_page` publishes twice at one instant,
//! which is not a republish but one publish run twice. ***Ask what your gate's
//! expected value depends on***: that one depended on time not passing. A page's
//! `updated_at` is a **witness of its own entries** now — see [`plan_index`].
//!
//! ## 3. `signer = author` is FEED's shorthand for a field in somebody else's
//! type, and the naive reading produces something no verifier can use
//!
//! §1.1 says the signature entity carries *"`target = entry_hash` and
//! `signer = author`"*. `system/signature` is the **core protocol's** type, and
//! its `signer` field is *"content hash of the signer's identity entity (**NOT**
//! peer_id string)"* — the kernel shouts that parenthesis. So *"signer = author"*
//! means *the signer is the author*, expressed in the field's own type, and an
//! implementer reading FEED alone puts a peer id in a `bstr` slot that wants a
//! hash. Routed; we emit the identity hash [`RootProjector::sign_detached`]
//! hands back, which is the same field `registry_publish` fills.
//!
//! ## 4. Attribution, `FEED-R4` and the six ways it can fail are the READER's
//! — [`crate::domain::feed::feed_read`].
//!
//! ## 6. What closing the loop found, and none of it was visible from the codec
//!
//! - **§4.3 rule 6's fallback names a prefix the convention never defines** —
//!   `A-38`. The finding moved with the reader; see
//!   [`crate::domain::feed::feed_read::read_feed`].
//! - **An empty feed still needs a head**, or a reader cannot tell *"this author
//!   has posted nothing"* from *"this author has no feed"*. [`publish_feed`]
//!   emits `current: 0` with an empty page 0.
//! - **The index and the entries are one publish or the index is a liar.** A
//!   `finish` between them would sign a root naming pages whose entries are not
//!   in the closure yet.

// **Native only, and this was found by `make wasm` rather than by reading.**
// `RootProjector` and `publish_writer` are both `cfg(not(wasm32))` — a
// publisher writes a directory, and the browser has none — so a module that
// imports them unconditionally breaks the WASM build while `make test` and
// `make lint` stay green, because neither compiles that target. That is the
// charter's *"always run `make wasm` after changes"* earning its keep on the
// first module it could apply to.
//
// The READER half (`attribute`, `read_feed`, `TreeSource`) has no such
// dependency and would compile anywhere; it lives here rather than in `feed`
// because a reader with no publisher to test it against is the shape this
// module exists to argue against. When a window follows a feed, that half moves
// and this gate narrows to the emitter.
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::content_site::signed_root::RootProjector;
use crate::base::embed::EmbedPayload;
use crate::base::entity_ref::EntityRef;
use crate::domain::feed::{
    entry_key, index_head_key, index_page_key, signature_key, FeedEntry, IndexHead, IndexPage,
};

/// How many entries we put on a page.
///
/// §4.3 rule 5 declines to name a number **on purpose** (*"what is normative is
/// the shape, not the arithmetic"*), and `FEED-R12` forbids a reader assuming
/// one — so this is a publisher-side choice with no wire meaning, and no reader
/// in this crate reads it. Small enough that a reader fetching one page to see
/// three new posts is not paying for a hundred.
pub const DEFAULT_PAGE_SIZE: usize = 32;

// ---------------------------------------------------------------------------
// FEED-R2 — the detached signature
// ---------------------------------------------------------------------------

/// Lives in [`crate::domain::content_site::signed_root`], beside the projector it signs with — the site
/// publish needs it too, and a second copy is what C15 exists to stop.
pub use crate::domain::content_site::signed_root::signature_entity;

// ---------------------------------------------------------------------------
// §4 — the index
// ---------------------------------------------------------------------------

/// A feed's index, planned but not yet projected.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexPlan {
    /// Page *n* is `pages[n]`. Page 0 is the **oldest**; see the module doc's §2.
    pub pages: Vec<IndexPage>,
    pub head: IndexHead,
}

/// One entry, as the index needs it: where it lives and when it was authored.
///
/// The second half is here because **a page's `updated_at` is derived from its
/// own contents** — see [`plan_index`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PagedEntry {
    pub hash: Hash,
    /// The entry's own `created_at`.
    pub created_at: u64,
}

/// Chunk entries into §4's pages.
///
/// `entries` is **oldest-first** — the order they were authored. Pages fill
/// in that order so that posting touches only the last page; within a page the
/// order is reversed, because §4.5's one ordering contract is newest-first
/// *within* a page. See the module doc's §2 for what filling the other way
/// costs.
///
/// ## A page's `updated_at` is a WITNESS of its contents, not the publish clock
///
/// §4.3 rule 1's [MUST] buys one property: *"rewriting page 12 changes page 12's
/// binding and nothing else — `O(tree depth)`, the same cost as posting."*
/// Stamping every page with the instant of the publish **defeats that property
/// through the ordinary act of posting**: page 0 holds the same three entries it
/// held yesterday, and its bytes move anyway, so every publish re-projects the
/// whole archive and invalidates every cached page a reader holds. Measured, not
/// reasoned — [`tests::a_page_nobody_touched_keeps_its_bytes_when_the_publisher_posts_later`]
/// was seen red, with page 0's content hash moving on nothing but the clock.
///
/// **§4.2 gives `updated_at` no semantics at all** — three CDDL lines in the
/// whole convention and no prose — so the reading is ours to make and this is
/// the one that keeps the [MUST]'s property. A page's stamp is the newest
/// `created_at` it carries: *this page last changed when its newest entry was
/// written*, which is true, and which an unchanged page reproduces for free
/// forever.
///
/// **Deliberately a witness rather than a prior-state read (AP44).** The
/// alternative — carry the previous publish's stamp forward for pages that did
/// not change — keeps *publish time* as the meaning, and it holds only as long
/// as the publisher still has the out-dir that publish wrote. `C-2` measured
/// exactly that: continuity here is recovered from the output directory, so a
/// second device publishing the same feed has no prior stamps to carry and would
/// rewrite the whole archive. A derived stamp needs nothing carried and is
/// therefore the same on every device. **Routed to arch**, because two readings
/// of an undefined field differ observably on the wire.
///
/// The **head** keeps the publish instant: it is one small mutable pointer that
/// genuinely changes on every publish, and it is what a reader polls.
pub fn plan_index(
    author: &str,
    entries: &[PagedEntry],
    page_size: usize,
    updated_at: u64,
) -> Result<IndexPlan, String> {
    if page_size == 0 {
        return Err("a page size of zero would publish an unbounded head".into());
    }
    let mut pages: Vec<IndexPage> = Vec::new();
    for (n, chunk) in entries.chunks(page_size).enumerate() {
        let mut refs: Vec<EntityRef> =
            chunk.iter().map(|e| EntityRef::pin(author, e.hash)).collect();
        // §4.5 — newest first WITHIN the page. The chunk arrived oldest-first.
        refs.reverse();
        // The witness. `max`, not `last`: §4.5 makes the order authored, so the
        // newest entry is not necessarily the one at the end.
        let stamp = chunk.iter().map(|e| e.created_at).max().unwrap_or(updated_at);
        pages.push(IndexPage::new(n as u64, refs, stamp));
    }
    if pages.is_empty() {
        // An author who has posted nothing still has a feed, and a reader must
        // be able to tell that from an author who has no feed at all. There is
        // no content to witness, so this one carries the publish instant.
        pages.push(IndexPage::new(0, Vec::new(), updated_at));
    }
    let current = pages.len() as u64 - 1;
    Ok(IndexPlan { pages, head: IndexHead::new(current, updated_at) })
}

// ---------------------------------------------------------------------------
// Publishing
// ---------------------------------------------------------------------------

/// What one feed publish emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedFeed {
    pub entry_count: usize,
    pub page_count: usize,
    /// Every entry's hash, oldest-first — the order they were handed in.
    pub entry_hashes: Vec<Hash>,
}

/// Project a whole feed into `dir` through `root`: every entry, every entry's
/// detached signature, every index page, the head, and the `system/content`
/// closure any pointer body depends on.
///
/// **This records; it does not [`RootProjector::finish`].** The caller signs the
/// root once, after — a `finish` between the entries and the index would sign a
/// root whose pages name entries that are not in its own closure, which is an
/// index that lies about its author's tree. One publish or none.
///
/// `entries` is **oldest-first**. `content` is the blob + chunk closure behind
/// every entry body that took EMBED §3's **pointer** arm
/// ([`crate::domain::feed::feed_tree::OwnedFeed::content`]); an empty slice is the ordinary
/// all-inline case.
pub fn publish_feed(
    dir: &Path,
    root: &mut RootProjector,
    entries: &[FeedEntry],
    content: &[Entity],
    page_size: usize,
    updated_at: u64,
) -> Result<PublishedFeed, String> {
    let author = root.peer_id().to_string();

    let mut hashes: Vec<Hash> = Vec::with_capacity(entries.len());
    let mut paged: Vec<PagedEntry> = Vec::with_capacity(entries.len());
    for entry in entries {
        // `FEED-R1` from the emitting side. The decoder refuses a mismatch; a
        // publisher that could still WRITE one would be publishing entities its
        // own reader is obliged to reject.
        if entry.author != author {
            return Err(format!(
                "entry claims author {} but this publisher is {author}",
                entry.author
            ));
        }
        check_body_is_publishable(entry)?;

        let entity = entry.to_entity()?;
        let hash = entity.content_hash;
        write_entity(dir, &author, &entry_key(&hash), &entity, root)?;

        // `FEED-R2`. Bound at the kernel's invariant pointer, so a consumer that
        // already knows how to fetch a root's signature fetches this one the
        // same way.
        let sig = signature_entity(root, &hash)?;
        write_entity(dir, &author, &signature_key(&author, &hash), &sig, root)?;

        hashes.push(hash);
        paged.push(PagedEntry { hash, created_at: entry.created_at });
    }

    // The `system/content` closure behind every pointer body. **Hash-addressed,
    // so `put_only` and not `write_entity`** — a pointer names its blob by hash,
    // and binding it under a second tree address would make the root commit to
    // something the consumer already reaches, and publish the same bytes twice.
    // Same door, same reason, as an oversized site figure's blob
    // (`publish_writer::emit_owned_sites`).
    //
    // **Without this an entry over EMBED §3's 16 KiB ceiling publishes a
    // dangling reference**: the post renders as an empty body and nothing says
    // why. `check_body_is_publishable` refuses an oversized *inline* payload, so
    // the pointer arm is the only conformant way to carry one — which makes the
    // closure a requirement of that arm, not a nicety.
    for entity in content {
        root.put_only(entity);
    }

    let plan = plan_index(&author, &paged, page_size, updated_at)?;
    for page in &plan.pages {
        let entity = page.to_entity()?;
        write_entity(dir, &author, &index_page_key(page.page), &entity, root)?;
    }
    let head = plan.head.to_entity()?;
    write_entity(dir, &author, index_head_key(), &head, root)?;

    Ok(PublishedFeed {
        entry_count: entries.len(),
        page_count: plan.pages.len(),
        entry_hashes: hashes,
    })
}

/// The one conformance check a feed publisher owes that the codec cannot make.
///
/// EMBED §3's `inline-payload` is `bstr .size (1..16384)`, and the codec cannot
/// enforce it because **authoring and transcribing are different acts** — a
/// decoder that refused an oversized inline payload would make the site cache's
/// legacy write-through unreadable (see
/// [`EmbedPayload::inline_is_conformant`]). Authoring is where the range is
/// ours to keep, and this is the feed's authoring boundary.
fn check_body_is_publishable(entry: &FeedEntry) -> Result<(), String> {
    if let EmbedPayload::Inline(bytes) = &entry.body.data.payload {
        if !EmbedPayload::inline_is_conformant(bytes.len()) {
            return Err(format!(
                "entry body carries {} inline bytes, outside EMBED §3's 1..=16384 — \
                 it owes a pointer payload",
                bytes.len()
            ));
        }
    }
    Ok(())
}

fn write_entity(
    dir: &Path,
    peer_id: &str,
    key: &str,
    ent: &Entity,
    root: &mut RootProjector,
) -> Result<(), String> {
    crate::domain::content_site::publish_writer::write_entity(dir, peer_id, key, ent, Some(root))
        .map_err(|e| format!("write {key}: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::base::embed::{EmbedData, EmbedNode};
    // The consumer half, exercised here because this is where a real projection
    // exists to read back. The `Tree` double and the executor are its.
    use crate::domain::feed::feed_read::{
        attribute, block_on, read_feed, read_feed_from, Attribution, Cursor, FeedReadError,
        TreeSource, Resumed, Tree, Unattributed,
    };

    /// **A fixed clock, and holding it still is a rig property a gate must ask
    /// about before it leans on it** — `posting_again_rewrites_only_the_last_page`
    /// passed for weeks while every page carried the publish instant, because
    /// the fixture published twice at one `NOW`.
    ///
    /// `pub(crate)` so a fixture in another module that publishes a feed *and*
    /// something else through one projector uses one clock rather than
    /// inventing a second (`publication_probe::published`).
    pub(crate) const NOW: u64 = 1_757_000_000_000;

    /// The fixture keypair. `pub(crate)` for the same reason as [`NOW`]: a
    /// multi-axis fixture needs **one** identity, because one publish is one
    /// signed root and a second keypair would make it two publishers.
    pub(crate) fn identity() -> entity_crypto::Keypair {
        entity_crypto::Keypair::from_seed([7u8; 32])
    }

    fn other_identity() -> entity_crypto::Keypair {
        entity_crypto::Keypair::from_seed([9u8; 32])
    }

    fn body(s: &str) -> EmbedNode {
        EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Inline(s.as_bytes().to_vec()), s),
        )
    }

    // A whole tree in a map — the seam the module doc's §6 credits, and what
    // every *decision* test below runs against.

    /// A published directory, served the way an origin serves one.
    ///
    /// **The production type**, not a copy of it: this was a `BinSource` spelled
    /// out here until [`crate::domain::feed::feed_gather`] needed the same thing for a real
    /// verb. A second spelling beside it would be C15's defect on a path this
    /// module's own gates depend on.
    ///
    /// `pub(crate)` so [`crate::domain::feed::feed_fetch`]'s gates can point the real
    /// `OriginFeedSource` at a real published tree — the only place in this
    /// crate that a projector exists to make one.
    pub(crate) use crate::domain::feed::feed_gather::DirOrigin as Origin;

    /// **A feed read through the REAL consumer** — the signed-root client, the
    /// manifest, the trie walk, the two-hop pointer/blob fetch and the signature
    /// verification the product uses for a site.
    ///
    /// Written this way after the first cut hand-decoded the projection's `.bin`
    /// pointers. That version measured *a decoder I wrote in the same file as
    /// the encoder*, which is the mistake `make crossimpl-site` names: the day
    /// the test mirrors the thing under test, the gate measures nothing.
    /// ⚠ **The `Rc` and the owned `PathBuf` are the async trait doing its job.**
    /// A boxed future cannot borrow `self`, so an implementor must own what it
    /// needs — which is exactly what the production implementation has to do
    /// anyway, since a `JsFuture` outlives the call that created it. The old
    /// synchronous trait let this struct hold plain borrows and `block_on`
    /// inside the method, which compiled, passed, and could never have been
    /// wired to a browser.
    struct SignedOrigin {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
        session: std::rc::Rc<crate::domain::content_site::signed_fetch::SignedSession>,
    }

    impl TreeSource for SignedOrigin {
        fn get(
            &self,
            relative_key: String,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Option<Entity>, crate::domain::feed::feed_read::SourceError>>>,
        > {
            use crate::domain::content_site::signed_fetch::SignedFetchError;
            let session = std::rc::Rc::clone(&self.session);
            let path = self.path.clone();
            Box::pin(async move {
                match session.resolve(&Origin(path), &relative_key).await {
                    Ok(e) => Ok(Some(e)),
                    Err(SignedFetchError::Absent) => Ok(None),
                    Err(e) => Err(format!("{e:?}").into()),
                }
            })
        }

        /// The same walk [`crate::domain::feed::feed_fetch::OriginFeedSource`] makes, over a
        /// directory instead of `fetch`.
        ///
        /// ⭐ **A test source that cannot do what the production source does
        /// makes the gate above it meaningless.** Before this existed, every
        /// `TreeSource` in this crate answered the defaulted *cannot resolve
        /// blobs* — so a gate could publish an oversized post, verify its blob
        /// was served, and still never once read one back through a reader.
        /// That is exactly how the defect shipped: *a test double that supplies
        /// the thing you forgot to ask for cannot notice that you forgot*, in
        /// the direction where the double supplies **nothing** and the
        /// production gap is invisible.
        fn blob_closure(
            &self,
            _relative_key: String,
            blob: entity_hash::Hash,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Option<Vec<Entity>>, crate::domain::feed::feed_body::BlobMiss>>>,
        > {
            let path = self.path.clone();
            // **The production classifier, called — not a second copy of it.**
            // See `feed_fetch::fetch_closure_over`: a gate that measured its own
            // re-implementation of *which failure is whose* would go green while
            // the shipped one drifted.
            Box::pin(async move {
                entity_sdk_feed::origin::fetch_closure_over(&Origin(path), "", blob).await.map(Some)
            })
        }
    }

    /// Publish into a temp dir with a real projector and sign the root.
    fn publish_signed(entries: &[FeedEntry], page_size: usize) -> (SignedOrigin, PublishedFeed) {
        publish_signed_at(entries, page_size, NOW)
    }

    /// …at a stated instant. **Separate because the clock is a variable in this
    /// module, not a constant** — see
    /// [`a_page_nobody_touched_keeps_its_bytes_when_the_publisher_posts_later`].
    fn publish_signed_at(
        entries: &[FeedEntry],
        page_size: usize,
        updated_at: u64,
    ) -> (SignedOrigin, PublishedFeed) {
        publish_signed_with_content(entries, &[], page_size, updated_at)
    }

    /// …carrying a pointer body's blob closure. Separate because every other
    /// gate here is all-inline, and an empty closure is the case that cannot
    /// exhibit the defect it guards.
    fn publish_signed_with_content(
        entries: &[FeedEntry],
        content: &[Entity],
        page_size: usize,
        updated_at: u64,
    ) -> (SignedOrigin, PublishedFeed) {
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap();
        let author = root.peer_id().to_string();
        let report =
            publish_feed(dir.path(), &mut root, entries, content, page_size, updated_at).unwrap();
        root.finish(dir.path()).expect("the root signs over the whole feed");
        let pin = crate::domain::content_site::signed_fetch::PinnedPublisher::from_peer_id("", &author)
            .expect("a canonical peer-id carries its key");
        let session =
            std::rc::Rc::new(crate::domain::content_site::signed_fetch::SignedSession::new(pin));
        let path = dir.path().to_path_buf();
        (SignedOrigin { _dir: dir, path, session }, report)
    }

    /// Harvest a published feed into a plain map **through the signed
    /// consumer**, so the decision tests below start from bytes that really
    /// travelled and can then delete one thing.
    fn publish(entries: &[FeedEntry], page_size: usize) -> (Tree, PublishedFeed, String) {
        publish_at(entries, page_size, NOW)
    }

    fn publish_at(
        entries: &[FeedEntry],
        page_size: usize,
        updated_at: u64,
    ) -> (Tree, PublishedFeed, String) {
        let (origin, report) = publish_signed_at(entries, page_size, updated_at);
        let author = author_id();
        let mut tree = Tree::default();
        let take = |tree: &mut Tree, key: String| {
            if let Ok(Some(e)) = block_on(origin.get(key.clone())) {
                tree.0.insert(key, e);
            }
        };
        take(&mut tree, index_head_key().to_string());
        // Pages: the head is authoritative about which numbers are in use.
        if let Ok(Some(h)) = block_on(origin.get(index_head_key().to_string())) {
            let head = IndexHead::from_entity(&h).unwrap();
            for n in head.oldest..=head.current {
                take(&mut tree, index_page_key(n));
            }
        }
        for hash in &report.entry_hashes {
            take(&mut tree, entry_key(hash));
            take(&mut tree, signature_key(&author, hash));
        }
        (tree, report, author)
    }

    /// A published, signed feed on disk, for gates in **other** modules that
    /// need a real origin rather than a map.
    pub(crate) fn published_origin(n: usize) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap();
        let author = root.peer_id().to_string();
        publish_feed(dir.path(), &mut root, &entries(&author, n), &[], 3, NOW).unwrap();
        root.finish(dir.path()).expect("the root signs over the whole feed");
        (dir, author)
    }

    /// [`published_origin`] with one more entry whose body is over EMBED §3's inline ceiling, so it
    /// takes the pointer arm (`B-338`). Answers the dir, the author and the long post's own text.
    pub(crate) fn published_origin_with_a_long_post() -> (tempfile::TempDir, String, String) {
        use entity_store::{ContentStore, MemoryContentStore};
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap();
        let author = root.peer_id().to_string();
        let mut long_md = String::from("# The long one\n\n");
        long_md.push_str(&"held by hash\n".repeat(2000));
        assert!(long_md.len() > crate::base::embed::INLINE_PAYLOAD_MAX, "the control: over the inline ceiling");
        let scratch: std::sync::Arc<dyn ContentStore> = std::sync::Arc::new(MemoryContentStore::new());
        let staged = crate::adapters::storage::asset_store::stage(
            crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE,
            long_md.into_bytes(),
            &scratch,
        )
        .unwrap();
        let pointer = staged.asset.pointer().expect("oversized bytes take the pointer arm");
        let node = EmbedNode::new(
            crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE,
            EmbedData::new(EmbedPayload::Pointer(pointer), "FALLBACK-ONLY-SENTINEL"),
        );
        let mut all = entries(&author, 2);
        all.push(FeedEntry::new(&author, NOW + 1, node));
        publish_feed(dir.path(), &mut root, &all, &staged.content, 3, NOW).unwrap();
        root.finish(dir.path()).expect("the root signs over the whole feed");
        (dir, author, "held by hash".to_string())
    }

    /// Publish the first `n` fixture entries into `dir` again, as the same author. A second publish
    /// into one directory advances the signed root's `seq`, and the root binds only these `n`
    /// (B-324 4d: the removal and rollback gates).
    pub(crate) fn republish(dir: &std::path::Path, n: usize) {
        let mut root = RootProjector::new(identity()).unwrap();
        let author = root.peer_id().to_string();
        publish_feed(dir, &mut root, &entries(&author, n), &[], 3, NOW).unwrap();
        root.finish(dir).expect("the root signs over the whole feed");
    }

    /// ⭐ **The published feed the backend's gates serve to B** (B-324 4f): one author's feed published
    /// with three entries (`three/`), then again with four (`four/`, `seq` advanced). The backend cannot
    /// link this crate's publisher, so it reads these. ⚠ **A byte comparison cannot hold**: the signed
    /// root carries `published_at`, a wall-clock time. So the check is the property the backend needs:
    /// **this crate's own reader accepts each one**, signed and attributed, three then four. Regenerate
    /// with `make test-one T=the_backend_feed_fixture EXTRA_RUN_ENV="-e ENTITY_REGEN_FIXTURES=1"`.
    #[test]
    fn the_backend_feed_fixture_is_a_feed_this_reader_accepts() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/feed-published");
        if std::env::var("ENTITY_REGEN_FIXTURES").is_ok() {
            let (dir, _author) = published_origin(3);
            let _ = std::fs::remove_dir_all(&fixture);
            copy_into(dir.path(), &fixture.join("three"));
            republish(dir.path(), 4);
            copy_into(dir.path(), &fixture.join("four"));
        }
        let author = RootProjector::new(identity()).unwrap().peer_id().to_string();
        for (name, n) in [("three", 3), ("four", 4)] {
            let src = crate::domain::feed::feed_fetch::OriginFeedSource::new("", &author, std::rc::Rc::new(Origin(fixture.join(name))))
                .expect("the fixture's author pins its own tree");
            let read = crate::domain::feed::feed_read::block_on(crate::domain::feed::feed_read::read_feed(&src, &author, 50))
                .unwrap_or_else(|e| panic!("{name}: the fixture is not a feed this reader accepts: {e}"));
            assert_eq!(read.len(), n, "{name}");
            assert!(read.iter().all(|r| r.attribution == crate::domain::feed::feed_read::Attribution::Signed), "{name}: signed");
        }
    }

    fn copy_into(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let dest = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_into(&e.path(), &dest);
            } else {
                std::fs::copy(e.path(), dest).unwrap();
            }
        }
    }

    /// A second publisher's identity, for gates that need a peer id which is
    /// canonical but is **not** the author of the tree in hand.
    pub(crate) fn other_author_id() -> String {
        RootProjector::new(other_identity()).unwrap().peer_id().to_string()
    }

    /// A published feed harvested into a map, for gates in **other** modules
    /// that need real published bytes and have no projector.
    pub(crate) fn published_tree(n: usize) -> (crate::domain::feed::feed_read::Tree, String, PublishedFeed)
    {
        let author = author_id();
        let (tree, report, author) = publish(&entries(&author, n), 10);
        (tree, author, report)
    }

    /// A published feed **left on disk**, for a consumer that needs a directory
    /// rather than a harvested map.
    ///
    /// `published_tree` harvests into a `Tree` and drops the temp dir, which is
    /// right for every decision gate here and useless to [`crate::domain::feed::feed_gather`],
    /// whose whole subject is reading a real projection. The `TempDir` is
    /// returned rather than leaked so the caller's scope owns the lifetime.
    pub(crate) fn published_dir(n: usize) -> (tempfile::TempDir, String) {
        let author = author_id();
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap();
        publish_feed(dir.path(), &mut root, &entries(&author, n), &[], 10, NOW)
            .expect("the fixture publishes");
        root.finish(dir.path()).expect("the root signs over the whole feed");
        (dir, author)
    }

    /// [`published_dir`] signed as the §3.3 **universal** tree (prefix `"/"`,
    /// keys fully qualified): a publisher that is not shaped as we are (`B-334`).
    pub(crate) fn published_dir_universal(n: usize) -> (tempfile::TempDir, String) {
        let author = author_id();
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap().universal();
        publish_feed(dir.path(), &mut root, &entries(&author, n), &[], 10, NOW)
            .expect("the fixture publishes");
        root.finish(dir.path()).expect("the root signs over the whole feed");
        (dir, author)
    }

    /// The newest `created_at` [`published_dir`] would carry at `n` posts — so a
    /// gate about the stamp can name the value without recomputing the fixture's
    /// arithmetic beside it.
    pub(crate) fn newest_created_at(n: usize) -> u64 {
        entries(&author_id(), n).iter().map(|e| e.created_at).max().unwrap_or(0)
    }

    fn entries(author: &str, n: usize) -> Vec<FeedEntry> {
        entries_for(author, n)
    }

    /// `n` posts by `author`, on [`NOW`]'s clock — the same entries every gate
    /// here publishes, exposed so a cross-module fixture does not grow a second
    /// definition of *what a test post looks like*.
    pub(crate) fn entries_for(author: &str, n: usize) -> Vec<FeedEntry> {
        (0..n)
            .map(|i| FeedEntry::new(author, NOW + i as u64, body(&format!("post {i}"))))
            .collect()
    }

    fn author_id() -> String {
        RootProjector::new(identity()).unwrap().peer_id().to_string()
    }

    // -- the scale probe ---------------------------------------------------

    /// **A MEASUREMENT, NOT A GATE** — `#[ignore]`d, run by hand:
    /// `make test-one T="the_cost_of_a_large_feed --ignored"`.
    ///
    /// Every number in this module's design argument (§4.3 rule 1's *"the same
    /// cost as posting"*, `FEED-R12`'s page bound) is about **a feed at scale**,
    /// and every fixture here is 3–34 entries. This prints what a publish
    /// actually costs so the answer to *"does it work at 5,000 posts"* is a
    /// table rather than an inference.
    ///
    /// It asserts nothing about the numbers on purpose — a threshold nobody has
    /// earned is a flake, and the point is the shape of the curve.
    #[test]
    #[ignore]
    fn the_cost_of_a_large_feed() {
        fn tree_size(dir: &Path) -> (usize, u64) {
            let mut files = 0usize;
            let mut bytes = 0u64;
            let mut stack = vec![dir.to_path_buf()];
            while let Some(d) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                for e in rd.flatten() {
                    let Ok(md) = e.metadata() else { continue };
                    if md.is_dir() {
                        stack.push(e.path());
                    } else {
                        files += 1;
                        bytes += md.len();
                    }
                }
            }
            (files, bytes)
        }

        println!(
            "\n{:>7} {:>7} {:>8} {:>9} {:>12} {:>10} {:>10} {:>10}",
            "n", "pages", "keys", "files", "bytes", "project", "finish", "total"
        );
        for n in [100usize, 500, 1000, 2000, 4000, 8000, 16000] {
            let author = author_id();
            let posted = entries(&author, n);
            let dir = tempfile::tempdir().unwrap();
            let mut root = RootProjector::new(identity()).unwrap();

            let t0 = std::time::Instant::now();
            let report =
                publish_feed(dir.path(), &mut root, &posted, &[], DEFAULT_PAGE_SIZE, NOW).unwrap();
            let project = t0.elapsed();

            let t1 = std::time::Instant::now();
            let signed = root.finish(dir.path()).unwrap();
            let finish = t1.elapsed();

            let (files, bytes) = tree_size(dir.path());
            println!(
                "{n:>7} {:>7} {:>8} {files:>9} {bytes:>12} {:>10.2?} {:>10.2?} {:>10.2?}",
                report.page_count,
                signed.keys,
                project,
                finish,
                project + finish
            );
        }
    }

    /// **The OTHER half of the cost question: what does posting ONE more cost?**
    ///
    /// §4.3 rule 1's `[MUST]` buys *"rewriting page 12 changes page 12's binding
    /// and nothing else — `O(tree depth)`, the same cost as posting"*. That is a
    /// claim about **bindings that move**, and this prints it beside the claim
    /// nobody states: what the *publisher* pays to emit the archive again.
    #[test]
    #[ignore]
    fn the_cost_of_posting_one_more() {
        println!("\n{:>7} {:>12} {:>12} {:>10}", "n", "keys moved", "of total", "republish");
        for n in [100usize, 1000, 4000] {
            let author = author_id();

            let before = {
                let dir = tempfile::tempdir().unwrap();
                let mut root = RootProjector::new(identity()).unwrap();
                publish_feed(dir.path(), &mut root, &entries(&author, n), &[], DEFAULT_PAGE_SIZE, NOW)
                    .unwrap();
                root.bindings_for_measurement()
            };
            let (after, republish) = {
                let dir = tempfile::tempdir().unwrap();
                let mut root = RootProjector::new(identity()).unwrap();
                let t0 = std::time::Instant::now();
                publish_feed(
                    dir.path(),
                    &mut root,
                    &entries(&author, n + 1),
                    &[],
                    DEFAULT_PAGE_SIZE,
                    NOW,
                )
                .unwrap();
                root.finish(dir.path()).unwrap();
                (root.bindings_for_measurement(), t0.elapsed())
            };

            let moved = after
                .iter()
                .filter(|(k, v)| before.get(*k).map(|b| b != *v).unwrap_or(true))
                .count();
            println!("{n:>7} {moved:>12} {:>12} {republish:>10.2?}", after.len());
        }
    }

    // -- the end-to-end loop ----------------------------------------------

    /// **THE GATE THIS WHOLE MODULE EXISTS FOR: publish a feed and read it
    /// back.**
    ///
    /// Three phases of codec had no consumer, and a round-trip test inside one
    /// module cannot see anything that lives between them. This one crosses
    /// `feed` → `entity_ref` → `embed` → `RootProjector` → the on-disk
    /// projection → back, and every assertion is about a fact a person would
    /// notice: the posts are all there, they are in the order they were
    /// published, and each one is attributable to the person who wrote it.
    #[test]
    fn a_published_feed_reads_back_in_order_and_every_entry_is_attributable() {
        let author = author_id();
        let posted = entries(&author, 7);
        // The REAL consumer: manifest, root signature, trie walk, two-hop fetch.
        let (origin, report) = publish_signed(&posted, 3);

        assert_eq!(report.entry_count, 7);
        assert_eq!(report.page_count, 3, "7 entries at 3 a page is pages 0,1,2");

        let read = block_on(read_feed(&origin, &author, 100)).expect("the feed reads");
        assert_eq!(read.len(), 7, "every entry the index names came back");

        // §4.5: newest first, pages walked down from `current`. So the read
        // order is the reverse of the authoring order.
        let fallbacks: Vec<&str> = read.iter().map(|r| r.entry.body.data.fallback.as_str()).collect();
        assert_eq!(
            fallbacks,
            vec!["post 6", "post 5", "post 4", "post 3", "post 2", "post 1", "post 0"],
            "newest first, within pages and across them"
        );

        for r in &read {
            assert_eq!(r.attribution, Attribution::Signed, "FEED-R2 covers every entry");
            assert!(r.attribution.may_name_the_author());
            assert_eq!(r.entry.author, author, "FEED-R1 held through the round trip");
        }
    }

    /// **THE ANTI-VACUITY GUARD FOR THE GATE ABOVE.** *"The feed read back"* is
    /// true of any rig that reads files out of a directory, and the claim being
    /// made is much stronger: that it came through a **verified** signed root.
    ///
    /// So: move one byte of the published root manifest and require the read to
    /// fail. Without this, a `SignedOrigin` that had quietly degraded to
    /// plain file reads would carry every other test in this module.
    #[test]
    fn the_round_trip_really_goes_through_the_signed_root_and_not_past_it() {
        let author = author_id();
        let (origin, _) = publish_signed(&entries(&author, 3), 10);
        assert_eq!(
            block_on(read_feed(&origin, &author, 10)).map(|r| r.len()),
            Ok(3),
            "the control: this origin serves a feed"
        );

        // The manifest is the signed head. Corrupt it in place.
        let manifest = origin
            .path
            .join(&author)
            .join(crate::domain::content_site::paths::PUBLISHED_ROOT_REL);
        let mut bytes = std::fs::read(&manifest).expect("the projection wrote a published root");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&manifest, &bytes).unwrap();

        let after = block_on(read_feed(&origin, &author, 10));
        assert!(
            after.is_err(),
            "a tampered root must not still serve a feed — got {after:?}"
        );
    }

    /// **The falsifier for the ordering claim, and it is not a restatement of
    /// it.** Publishing again with one more entry must touch only the LAST page
    /// — §4.3 rule 1's whole property. Fill pages newest-first instead and every
    /// page's bytes move, which is `FEED-R11`'s renumbering hazard arriving
    /// through the publisher.
    #[test]
    fn posting_again_rewrites_only_the_last_page() {
        let author = author_id();
        let first = entries(&author, 6);
        let (before, _, _) = publish(&first, 3);

        let mut second = first.clone();
        second.push(FeedEntry::new(&author, NOW + 99, body("post 6")));
        let (after, _, _) = publish(&second, 3);

        let page_hash = |t: &Tree, n: u64| {
            t.0.get(&index_page_key(n)).map(|e| e.content_hash)
        };
        assert_eq!(
            page_hash(&before, 0),
            page_hash(&after, 0),
            "page 0 is byte-identical across the two publishes"
        );
        assert_eq!(page_hash(&before, 1), page_hash(&after, 1), "and so is page 1");
        assert!(
            page_hash(&after, 2).is_some() && page_hash(&before, 2).is_none(),
            "the new entry opened page 2 and left the archive alone"
        );
    }

    /// **The same claim as above, with the one variable the rig above holds
    /// still: the CLOCK.**
    ///
    /// `posting_again_rewrites_only_the_last_page` publishes twice at `NOW`,
    /// which is not a republish — it is one publish run twice. A publisher
    /// posting tomorrow passes tomorrow's clock, and if that clock reaches every
    /// page then every page's bytes move, the whole archive is re-projected, and
    /// §4.3 rule 1's *"rewriting page 12 changes page 12's binding and nothing
    /// else — `O(tree depth)`, the same cost as posting"* is defeated by the
    /// ordinary act of posting.
    ///
    /// ***Ask what your gate's expected value depends on.*** That one depended
    /// on time not passing.
    #[test]
    fn a_page_nobody_touched_keeps_its_bytes_when_the_publisher_posts_later() {
        let author = author_id();
        let first = entries(&author, 6);
        let (before, _, _) = publish_at(&first, 3, NOW);

        // A day later, one new post.
        let tomorrow = NOW + 86_400_000;
        let mut second = first.clone();
        second.push(FeedEntry::new(&author, tomorrow, body("post 6")));
        let (after, _, _) = publish_at(&second, 3, tomorrow);

        let page_hash = |t: &Tree, n: u64| t.0.get(&index_page_key(n)).map(|e| e.content_hash);
        assert_eq!(
            page_hash(&before, 0),
            page_hash(&after, 0),
            "page 0 holds the same three entries it held yesterday, so its bytes \
             must not move — a page that did not change was not updated"
        );
        assert_eq!(page_hash(&before, 1), page_hash(&after, 1), "and so is page 1");
        assert!(
            page_hash(&after, 2).is_some(),
            "the control: the new post really did open a third page"
        );
    }

    /// **§4.2's `page MUST equal its key`, measured through the PROJECTION.**
    /// The codec's version of this test builds an entity and hands it a
    /// disagreeing key; this one asserts the publisher never creates the
    /// disagreement in the first place.
    #[test]
    fn every_projected_page_answers_to_the_key_it_was_written_at() {
        let author = author_id();
        let (tree, report, _) = publish(&entries(&author, 10), 4);
        for n in 0..report.page_count as u64 {
            let entity = tree.0.get(&index_page_key(n)).expect("the page is projected");
            IndexPage::from_entity(entity, n).expect("its body agrees with its key");
        }
    }

    /// An author who has posted nothing still has a feed, and a reader must be
    /// able to tell that from an author who has none. Absent that, *"no posts
    /// yet"* and *"this is not a feed publisher"* are one screen.
    #[test]
    fn an_author_with_no_posts_publishes_a_head_and_an_empty_page() {
        let (tree, report, author) = publish(&[], DEFAULT_PAGE_SIZE);
        assert_eq!(report.page_count, 1);
        assert!(tree.0.contains_key(index_head_key()), "there is a head");
        assert_eq!(block_on(read_feed(&tree, &author, 10)).unwrap(), vec![], "and it is empty");

        let nothing = Tree::default();
        assert!(
            matches!(
                block_on(read_feed(&nothing, &author, 10)),
                Err(FeedReadError::NoFeedPublished { .. })
            ),
            "where an author with NO feed is a different answer"
        );
    }

    // -- FEED-R2 / FEED-R4 -------------------------------------------------

    /// `FEED-R2`'s signature lands at the kernel's invariant pointer, so a
    /// consumer that can already fetch a root's signature fetches this one the
    /// same way.
    #[test]
    fn every_entry_carries_a_signature_at_the_invariant_pointer() {
        let author = author_id();
        let (tree, report, author) = publish(&entries(&author, 3), 10);
        for hash in &report.entry_hashes {
            let key = signature_key(&author, hash);
            let sig = tree.0.get(&key).unwrap_or_else(|| panic!("no signature at {key}"));
            let decoded = entity_types::SignatureData::from_entity(sig).unwrap();
            assert_eq!(decoded.target, *hash, "it covers the entry it is filed under");
            assert_eq!(
                attribute(&author, hash, Some(sig)),
                Attribution::Signed
            );
        }
    }

    /// **`FEED-R4`, and the reason it is a type rather than a flag.** An entry
    /// whose signature is absent is presented as unattributed — never as by the
    /// author, whose name is right there in the entry body.
    #[test]
    fn an_entry_with_no_signature_is_unattributed_and_never_attributed_to_its_author() {
        let author = author_id();
        let (mut tree, report, author) = publish(&entries(&author, 2), 10);
        let orphan = report.entry_hashes[0];
        tree.0.remove(&signature_key(&author, &orphan));

        let read = block_on(read_feed(&tree, &author, 10)).unwrap();
        let target = read.iter().find(|r| r.hash == orphan).expect("the entry is still there");
        assert_eq!(
            target.attribution,
            Attribution::Unattributed(Unattributed::NoSignature),
            "the entry survives — FEED-R4 is about what we SAY, not about refusing it"
        );
        assert!(
            !target.attribution.may_name_the_author(),
            "and its author field must not be enough to name anyone"
        );
        // The control: the other entry is unaffected, so this is not a rig that
        // fails to attribute anything.
        assert!(read.iter().any(|r| r.attribution == Attribution::Signed));
    }

    /// Publish into a temp dir, then sign a root that commits **only to the keys
    /// outside `excluded`** — a publisher whose publish scope is narrower than
    /// what it wrote.
    ///
    /// ⭐ **Every `.bin` and every blob is on disk either way.**
    /// [`crate::domain::content_site::publish_writer::write_entity`] writes the pointer
    /// and the body whatever the projector records, so the *only* thing this
    /// changes is the committed key set. That is the shape `entity-workbench-go`
    /// measured on a real publisher — *"absent from the committed key set of a
    /// real signed root"* — and it is what makes the gate below a gate: a reader
    /// that fetched by path would sail through it.
    fn publish_signed_scoped_without(
        entries: &[FeedEntry],
        page_size: usize,
        excluded: &str,
    ) -> (SignedOrigin, PublishedFeed) {
        let dir = tempfile::tempdir().unwrap();
        let mut full = RootProjector::new(identity()).unwrap();
        let author = full.peer_id().to_string();
        let report =
            publish_feed(dir.path(), &mut full, entries, &[], page_size, NOW).unwrap();

        let mut scoped = RootProjector::new(identity()).unwrap();
        let (mut kept, mut dropped) = (0usize, 0usize);
        for (key, hash) in full.bindings_for_measurement() {
            if key.starts_with(excluded) {
                dropped += 1;
                continue;
            }
            scoped.record_hash(&author, &key, hash);
            kept += 1;
        }
        assert!(
            dropped > 0,
            "the fixture excluded nothing under '{excluded}', so it is not the narrowed \
             publish it claims to be"
        );
        assert!(kept > 0, "the fixture excluded everything, so there is no feed to read");
        scoped.finish(dir.path()).expect("the narrower root signs");

        let pin = crate::domain::content_site::signed_fetch::PinnedPublisher::from_peer_id("", &author)
            .expect("a canonical peer-id carries its key");
        let session =
            std::rc::Rc::new(crate::domain::content_site::signed_fetch::SignedSession::new(pin));
        let path = dir.path().to_path_buf();
        (SignedOrigin { _dir: dir, path, session }, report)
    }

    /// ⭐⭐ **`FEED-14` — a feed published over a scope that excludes the
    /// signature location is read as ZERO attributed entries.**
    ///
    /// The reader half of arch's `A-36` ruling (*the publisher commits to the
    /// evidence, or the subject is not attributable*). Three obligations make an
    /// entry attributable end to end and the corpus named two: the signature is
    /// **minted** (`FEED-R2`, ours, done) and it is **reachable by an authorized
    /// reader** (`SITE` §7's grant). The third — it is **present in the
    /// published artifact** — was unspecified, and a static reader has no second
    /// channel to make up the difference.
    ///
    /// ## Why this is not [`an_entry_with_no_signature_is_unattributed…`] again
    ///
    /// That gate **deletes the bytes**. This one leaves every byte where the
    /// publisher wrote it and narrows only the **committed key set** — so the
    /// signature is sitting on disk, at the path the convention pins, and the
    /// entry still reads as unattributed because no signed root names it. The
    /// distinction is the whole finding: this is a fault a publisher can commit
    /// while every file it emitted is present and correct.
    ///
    /// ## ⛔ The two causes are indistinguishable, and that is the argument
    ///
    /// `FEED-R4` says present an unsigned entry as unattributed. Asserted below:
    /// *the author never signed* and *the publisher did not commit the
    /// signature* produce the **identical verdict**, byte for byte. So a fully
    /// conformant reader, behaving correctly, publishes **a false statement
    /// about an author** — manufactured by a third party's scoping choice. That
    /// is why obligation 3 is a MUST on the publisher rather than something a
    /// reader could be asked to detect: there is nothing here to detect with.
    ///
    /// The anti-vacuity arm is the same feed over the peer root ⇒ every entry
    /// attributed. ⭐ *A single-prefix fixture passes against both rules and
    /// measures neither* — the same observation as one-page feed fixtures making
    /// `FEED-R12` unfalsifiable, one axis over.
    #[test]
    fn a_feed_published_over_a_scope_that_excludes_the_signatures_is_read_as_unattributed() {
        let author = author_id();
        let posts = entries(&author, 3);

        // ── The anti-vacuity arm, first: the peer-root scope the ruling
        //    requires, which is what our publisher already does.
        let (whole, _) = publish_signed(&posts, 10);
        let attributed = block_on(read_feed(&whole, &author, 10)).unwrap();
        assert_eq!(attributed.len(), 3, "the control arm did not read the feed at all");
        assert!(
            attributed.iter().all(|r| r.attribution == Attribution::Signed),
            "a publish over the peer root commits to the signatures, so every entry is \
             attributable: {:?}",
            attributed.iter().map(|r| &r.attribution).collect::<Vec<_>>()
        );

        // ── The subject: identical bytes, a narrower committed key set.
        let (scoped, report) = publish_signed_scoped_without(&posts, 10, "system/signature/");

        // The discriminating precondition — the bytes really are there. Without
        // this the gate cannot be told from deleting them, and the finding is
        // precisely that a publisher can strand a signature it emitted.
        for hash in &report.entry_hashes {
            let on_disk = scoped
                .path
                .join(&author)
                .join(format!("{}.bin", signature_key(&author, hash)));
            assert!(
                on_disk.exists(),
                "the fixture did not write the signature it is about to fail to commit to: \
                 {}",
                on_disk.display()
            );
        }

        let read = block_on(read_feed(&scoped, &author, 10)).unwrap();
        assert_eq!(
            read.len(),
            3,
            "every entry still arrives — the entries are inside the scope; it is only the \
             evidence that is outside it"
        );
        assert!(
            read.iter().all(|r| r.attribution
                == Attribution::Unattributed(Unattributed::NoSignature)),
            "FEED-14: zero attributed, and each for the reason the reader can actually \
             see: {:?}",
            read.iter().map(|r| &r.attribution).collect::<Vec<_>>()
        );
        assert_eq!(
            read.iter().filter(|r| r.attribution.may_name_the_author()).count(),
            0,
            "and not one of them may be rendered as by its author"
        );
        assert!(
            read.iter().all(|r| r.obtained.signature.is_none()),
            "a republisher carrying these forward would carry no evidence either — §6.1 \
             rule 3's may-carry-never-supply, with nothing to carry"
        );

        // ⛔ The two causes, side by side, producing one verdict.
        let (mut deleted, del_report, _) = publish(&posts, 10);
        for hash in &del_report.entry_hashes {
            deleted.0.remove(&signature_key(&author, hash));
        }
        let never_signed = block_on(read_feed(&deleted, &author, 10)).unwrap();
        assert_eq!(
            never_signed.iter().map(|r| r.attribution.clone()).collect::<Vec<_>>(),
            read.iter().map(|r| r.attribution.clone()).collect::<Vec<_>>(),
            "an author who never signed and a publisher who did not commit the signature \
             are the SAME verdict to a static reader — which is why the obligation has to \
             land on the publisher"
        );
    }

    /// **Every way an attribution can fail, each with its own word.** A copied
    /// signature, a forged one, one by a different author and one we simply
    /// cannot check are four different reports going to four different people
    /// — collapsing any pair loses the only distinction that decides what to do.
    #[test]
    fn each_way_an_entry_fails_to_be_attributable_has_its_own_outcome() {
        let root = RootProjector::new(identity()).unwrap();
        let author = root.peer_id().to_string();
        let entry = FeedEntry::new(&author, NOW, body("mine")).to_entity().unwrap();
        let other_entry = FeedEntry::new(&author, NOW + 1, body("also mine")).to_entity().unwrap();
        let good = signature_entity(&root, &entry.content_hash).unwrap();

        assert_eq!(attribute(&author, &entry.content_hash, Some(&good)), Attribution::Signed);
        assert_eq!(
            attribute(&author, &entry.content_hash, None),
            Attribution::Unattributed(Unattributed::NoSignature)
        );

        // A signature lifted from the author's OTHER entry. It verifies
        // perfectly — against the wrong target.
        let lifted = signature_entity(&root, &other_entry.content_hash).unwrap();
        assert_eq!(
            attribute(&author, &entry.content_hash, Some(&lifted)),
            Attribution::Unattributed(Unattributed::WrongTarget {
                target: other_entry.content_hash,
                entry: entry.content_hash,
            })
        );

        // A different peer signing this author's entry, correctly, with their
        // own key. Nothing is malformed and nothing is forged; it is simply not
        // the author's signature.
        let stranger = RootProjector::new(other_identity()).unwrap();
        let theirs = signature_entity(&stranger, &entry.content_hash).unwrap();
        assert_eq!(
            attribute(&author, &entry.content_hash, Some(&theirs)),
            Attribution::Unattributed(Unattributed::SignerIsNotTheAuthor)
        );

        // The author's signer field with somebody else's bytes — the forgery
        // case, and the only one that reaches `verify`.
        let mut forged = entity_types::SignatureData::from_entity(&good).unwrap();
        forged.signature[0] ^= 0xff;
        assert_eq!(
            attribute(&author, &entry.content_hash, Some(&forged.to_entity().unwrap())),
            Attribution::Unattributed(Unattributed::BadSignature)
        );

        // Not a signature at all.
        assert!(matches!(
            attribute(&author, &entry.content_hash, Some(&entry)),
            Attribution::Unattributed(Unattributed::SignatureUnreadable { .. })
        ));

        // A peer id that does not carry its key is OUR limit, not a verdict on
        // the entry — "we could not check" must never render as "not theirs".
        assert!(matches!(
            attribute("not-a-peer-id", &entry.content_hash, Some(&good)),
            Attribution::Unattributed(Unattributed::KeyNotInPeerId { .. })
        ));

        // Ensure the roster above is the whole roster: a seventh reason must
        // fail this, not quietly render as attributed.
        let _exhaustive = |u: Unattributed| match u {
            Unattributed::NoSignature
            | Unattributed::KeyNotInPeerId { .. }
            | Unattributed::SignatureUnreadable { .. }
            | Unattributed::WrongTarget { .. }
            | Unattributed::SignerIsNotTheAuthor
            | Unattributed::BadSignature => (),
        };
    }

    /// `FEED-R1` from the emitting side. A publisher that could write an entry
    /// its own reader is obliged to reject is a publisher shipping garbage into
    /// a signed root.
    #[test]
    fn a_publisher_refuses_to_sign_an_entry_by_somebody_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(identity()).unwrap();
        let forged = FeedEntry::new("QmSomebodyElse", NOW, body("not mine"));
        let err = publish_feed(dir.path(), &mut root, &[forged], &[], 4, NOW).unwrap_err();
        assert!(err.contains("QmSomebodyElse"), "and it says whose name it refused: {err}");
    }

    /// **A POST TOO BIG TO INLINE PUBLISHES ITS BYTES, OR IT PUBLISHES A
    /// DANGLING REFERENCE.**
    ///
    /// `check_body_is_publishable` refuses an oversized *inline* payload, so
    /// EMBED §3's **pointer** arm is the only conformant way to carry a long
    /// post — and until this landed, `publish_feed` wrote the entry entity and
    /// nothing else. The entry resolves, the index names it, the signature
    /// verifies, and the body is a hash naming bytes that are not in the
    /// projection: **a post that renders empty with nothing anywhere saying
    /// why.** The same obligation an oversized figure puts on a site publish,
    /// missed here because every fixture in this module was all-inline — *a
    /// test population you generated cannot contain the shape you are missing.*
    ///
    /// Asserted as the **consequence** — the bytes come back — rather than as
    /// "a blob file exists": reassembled through `entity_content::reassemble`,
    /// the same kernel call the production resolver makes, out of what the
    /// published origin actually serves.
    #[test]
    fn a_post_whose_body_is_a_pointer_publishes_the_bytes_it_points_at() {
        use crate::domain::content_site::http_poll::fetch_content;
        use entity_store::{ContentStore, MemoryContentStore};
        use std::sync::Arc;

        let author = author_id();
        // Over the inline range, so `stage` takes the pointer arm and the body
        // holds no bytes of its own.
        let long_post = vec![b'p'; crate::base::embed::INLINE_PAYLOAD_MAX + 4096];
        let scratch: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let staged =
            crate::adapters::storage::asset_store::stage("text/plain", long_post.clone(), &scratch)
                .unwrap();
        let pointer = staged.asset.pointer().expect("oversized bytes take the pointer arm");

        let node = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Pointer(pointer), "a very long post"),
        );
        let (origin, _) = publish_signed_with_content(
            &[FeedEntry::new(&author, NOW, node)],
            &staged.content,
            4,
            NOW,
        );

        // The post is there and still says it is a pointer.
        let read = block_on(read_feed(&origin, &author, 10)).expect("the feed reads");
        assert_eq!(read.len(), 1);
        assert_eq!(
            read[0].entry.body.data.payload,
            EmbedPayload::Pointer(pointer),
            "the body travelled as a pointer, which is what makes the closure load-bearing"
        );

        // …and the bytes it points at are served by the origin. Fetch the blob
        // and every chunk it names, then reassemble.
        //
        // **D24 / `foreign-cache-lint`: these two `fetch_content` calls are
        // counted and baselined, and they produce NO durable copy.** They read a
        // directory this test published three lines up, into a scratch
        // `MemoryContentStore` that is dropped at the end of the function —
        // there is no store to go stale and no currency question to answer.
        // Going through `fetch_content` rather than `std::fs::read` is what
        // makes the assertion strong: it is the consumer's own two-hop, so it
        // verifies the served bytes hash to the pointer the body carries. Same
        // shape and same justification as the four rows already baselined for
        // `publish_writer.rs`, which are also test-only.
        let src = Origin(origin.path.clone());
        let blob = block_on(fetch_content(&src, "", &pointer))
            .expect("the blob the body points at is in the projection");
        let chunks = crate::adapters::storage::blob::chunk_hashes_of(&blob).unwrap();
        assert!(!chunks.is_empty(), "the control: an oversized body really did chunk");
        let held = MemoryContentStore::new();
        held.put(blob).unwrap();
        for ch in &chunks {
            held.put(
                block_on(fetch_content(&src, "", ch))
                    .unwrap_or_else(|e| panic!("chunk {} is missing from the projection: {e:?}", ch.to_hex())),
            )
            .unwrap();
        }
        let held: Arc<dyn ContentStore> = Arc::new(held);
        assert_eq!(
            block_on(entity_content::reassemble_async(&held, &pointer)).expect("the closure reassembles"),
            long_post,
            "the post's own bytes came back out of the published origin"
        );
    }

    /// ⭐⭐ **A long post REACHES A READER — the half the gate above could not
    /// see, and the one a real corpus broke on.**
    ///
    /// The test above proves the publisher's side: the blob and its chunks are
    /// in the projection and reassemble. It then hand-assembles them, with a
    /// `MemoryContentStore` and three kernel calls — which is precisely what a
    /// reader was *not* doing. `read_feed` returned the entry, `feed_body`
    /// found a `Pointer`, and the ladder bottomed out on the authored fallback:
    /// **an 18 KB post arrived on screen as its title**, bytes published,
    /// verified, and never fetched.
    ///
    /// ⇒ **The population argument, one turn further than usual.** Every feed
    /// fixture on either seat was a short post, so the pointer arm was reachable
    /// only by a test that constructed it deliberately — and the one that did
    /// asserted the *publisher's* obligation. Pointed at `entity-core-papers`'
    /// real corpus the defect is immediate: **2 of 58 posts** are over EMBED
    /// §3's 16 KiB ceiling (18,219 B and 17,109 B), and they are the two
    /// longest. *A bound stated honestly is not a bound measured; what makes it
    /// real is the traffic in the governed case.*
    ///
    /// Asserted as **markup on screen**, not as `Resolved`: the subject is what
    /// a person reads, and a `BodyBlob` that resolved into a renderer nobody
    /// called would pass a structural assertion and fail the claim.
    #[test]
    fn a_post_too_long_to_inline_is_read_back_as_markup_and_not_as_its_title() {
        use crate::domain::feed::feed_body::{decide_with, BodyRender};
        use entity_store::{ContentStore, MemoryContentStore};
        use std::sync::Arc;

        let author = author_id();
        // Markdown, over the ceiling, with a heading — so the assertion can tell
        // "the renderer ran" from "some text arrived".
        let mut long_md = String::from("# The long one\n\nBody **emphasis** here.\n\n");
        long_md.push_str(&"filler filler filler\n".repeat(1200));
        assert!(
            long_md.len() > crate::base::embed::INLINE_PAYLOAD_MAX,
            "the control: this post must be over the inline ceiling, else the \
             pointer arm is never taken and this gate measures nothing"
        );

        let scratch: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let staged = crate::adapters::storage::asset_store::stage(
            crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE,
            long_md.clone().into_bytes(),
            &scratch,
        )
        .unwrap();
        let pointer = staged.asset.pointer().expect("oversized bytes take the pointer arm");

        let node = EmbedNode::new(
            crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE,
            // ⚠ **The fallback must share NO text with the body.** The first
            // cut used the body's own `# The long one` heading here and then
            // asserted the rendered HTML did not contain it — which the
            // heading satisfies, so the check could not tell "we drew the
            // fallback" from "we drew the body". A gate whose two outcomes
            // produce the same string is not a gate. It failed honestly.
            EmbedData::new(EmbedPayload::Pointer(pointer), "FALLBACK-ONLY-SENTINEL"),
        );
        let (origin, _) = publish_signed_with_content(
            &[FeedEntry::new(&author, NOW, node)],
            &staged.content,
            4,
            NOW,
        );

        let read = block_on(read_feed(&origin, &author, 10)).expect("the feed reads");
        assert_eq!(read.len(), 1);

        // The reader resolved it, through the source, during the walk.
        assert!(
            matches!(read[0].body_blob, crate::domain::feed::feed_body::BodyBlob::Resolved(_)),
            "the pointer body was not resolved by the read: {:?}",
            read[0].body_blob
        );

        // …and that is what a person gets.
        let out = decide_with(&read[0].entry.body, &read[0].body_blob);
        let BodyRender::Markup(html) = &out else {
            panic!(
                "an 18 KB markdown post must reach a person as markup, not as its \
                 fallback — got {out:?}"
            );
        };
        assert!(html.contains("<h1"), "the heading survived: {}", &html[..200.min(html.len())]);
        assert!(html.contains("<strong>"), "the emphasis survived");
        assert!(
            !html.contains("FALLBACK-ONLY-SENTINEL"),
            "the authored fallback reached the screen instead of the body — the defect"
        );
        assert!(
            html.contains("filler filler filler"),
            "the body's own bulk is what a person reads, not a one-line degradation"
        );
    }

    /// The same post, read by a source that does not resolve blobs at all —
    /// which is every `TreeSource` that has not overridden the default.
    ///
    /// **The distinction is load-bearing and is the reason `BlobMiss` exists.**
    /// *Nobody looked* is ours to fix; a publisher whose signed closure names a
    /// blob the origin will not serve is theirs; and a reader that renders both
    /// as *"could not show this"* sends the wrong person to look.
    #[test]
    fn a_source_that_cannot_resolve_blobs_says_so_rather_than_blaming_the_publisher() {
        use crate::domain::feed::feed_body::{BlobMiss, BodyBlob, FallbackReason};

        // The defaulted arm, reached through the trait rather than constructed.
        struct NoBlobs(std::path::PathBuf, std::rc::Rc<crate::domain::content_site::signed_fetch::SignedSession>);
        impl TreeSource for NoBlobs {
            fn get(
                &self,
                relative_key: String,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Entity>, crate::domain::feed::feed_read::SourceError>>>>
            {
                use crate::domain::content_site::signed_fetch::SignedFetchError;
                let (path, session) = (self.0.clone(), std::rc::Rc::clone(&self.1));
                Box::pin(async move {
                    match session.resolve(&Origin(path), &relative_key).await {
                        Ok(e) => Ok(Some(e)),
                        Err(SignedFetchError::Absent) => Ok(None),
                        Err(e) => Err(format!("{e:?}").into()),
                    }
                })
            }
            // `blob` deliberately NOT overridden.
        }

        use entity_store::{ContentStore, MemoryContentStore};
        use std::sync::Arc;
        let author = author_id();
        let long = vec![b'z'; crate::base::embed::INLINE_PAYLOAD_MAX + 64];
        let scratch: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let staged =
            crate::adapters::storage::asset_store::stage("text/plain", long, &scratch).unwrap();
        let pointer = staged.asset.pointer().unwrap();
        let node = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Pointer(pointer), "a long post"),
        );
        let (origin, _) = publish_signed_with_content(
            &[FeedEntry::new(&author, NOW, node)],
            &staged.content,
            4,
            NOW,
        );

        let plain = NoBlobs(origin.path.clone(), std::rc::Rc::clone(&origin.session));
        let read = block_on(read_feed(&plain, &author, 10)).expect("the feed reads");
        assert_eq!(
            read[0].body_blob,
            BodyBlob::Unresolved(BlobMiss::SourceCannot),
            "a source that does not resolve blobs must say NOBODY LOOKED, never \
             that the origin has none"
        );

        let out = crate::domain::feed::feed_body::decide_with(&read[0].entry.body, &read[0].body_blob);
        let crate::domain::feed::feed_body::BodyRender::Fallback { reason, .. } = out else {
            panic!("with no bytes in hand the ladder must bottom out");
        };
        assert_eq!(
            reason,
            FallbackReason::PayloadNotInHand { miss: BlobMiss::SourceCannot },
            "the miss travels to the renderer, so the surface can say whose it is"
        );
    }

    /// The **theirs** arm: a publisher whose signed closure names a blob the
    /// origin does not serve.
    ///
    /// ⭐ **This is the arm a tidy implementation loses**, and losing it is worse
    /// than the defect it replaces. `Ok(None)` is *"this source cannot resolve
    /// blobs"* — ours — and folding a 404 into it would report a broken publish
    /// as a missing capability of ours, so nobody would ever go and look at the
    /// origin. `--verify` catches this before a publish leaves the building; a
    /// reader that meets it anyway should say whose it is.
    ///
    /// Built by publishing the entry and **withholding the content** — the same
    /// shape `plan_mirror`'s closure check uses, one layer out.
    #[test]
    fn a_blob_the_origin_will_not_serve_is_reported_as_theirs_not_as_our_missing_resolver() {
        use crate::domain::feed::feed_body::{BlobMiss, BodyBlob};
        use entity_store::{ContentStore, MemoryContentStore};
        use std::sync::Arc;

        let author = author_id();
        let long = vec![b'q'; crate::base::embed::INLINE_PAYLOAD_MAX + 128];
        let scratch: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let staged =
            crate::adapters::storage::asset_store::stage("text/plain", long, &scratch).unwrap();
        let pointer = staged.asset.pointer().unwrap();
        let node = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Pointer(pointer), "a long post"),
        );

        // **The entry is published; its closure is NOT.** `&[]` rather than
        // `&staged.content` is the whole fixture.
        let (origin, _) =
            publish_signed_with_content(&[FeedEntry::new(&author, NOW, node)], &[], 4, NOW);

        let read = block_on(read_feed(&origin, &author, 10)).expect("the feed still reads");
        assert_eq!(
            read.len(),
            1,
            "an unresolvable body must not shorten the feed — the post is there,              §4.3's walk is unaffected, and only the body is missing"
        );
        assert!(
            read[0].attribution.may_name_the_author(),
            "the entry still verifies: a body we cannot fetch says nothing about              whether the author signed it"
        );
        assert_eq!(
            read[0].body_blob,
            BodyBlob::Unresolved(BlobMiss::Absent),
            "the origin answered and has no such blob — theirs, and it must not              read as our source being unable to resolve blobs at all"
        );
    }

    /// The authoring bound EMBED §3 sets and the codec deliberately does not
    /// enforce — see [`check_body_is_publishable`]. Asserted from **both sides**
    /// of the range, because each end has a different wrong implementation.
    #[test]
    fn a_body_outside_the_inline_range_is_refused_at_the_authoring_boundary() {
        let author = author_id();
        let at_the_ceiling = vec![b'x'; crate::base::embed::INLINE_PAYLOAD_MAX];
        let over = vec![b'x'; crate::base::embed::INLINE_PAYLOAD_MAX + 1];

        let node = |bytes: Vec<u8>| {
            EmbedNode::new("text/plain", EmbedData::new(EmbedPayload::Inline(bytes), "big"))
        };
        let publish_one = |n: EmbedNode| {
            let dir = tempfile::tempdir().unwrap();
            let mut root = RootProjector::new(identity()).unwrap();
            let e = FeedEntry::new(&author, NOW, n);
            publish_feed(dir.path(), &mut root, &[e], &[], 4, NOW).map(|_| ())
        };
        assert!(publish_one(node(at_the_ceiling)).is_ok(), "16384 is the last legal inline body");
        let err = publish_one(node(over)).unwrap_err();
        assert!(err.contains("16384"), "and 16385 is refused, saying why: {err}");
    }

    // -- the index -----------------------------------------------------------

    /// `plan_index`'s two orders run opposite to each other and both are the
    /// convention's. Pinned here rather than only through the round trip,
    /// because the round trip would pass if BOTH were reversed.
    #[test]
    fn pages_fill_oldest_first_and_read_newest_first_within_a_page() {
        let author = "QmAuthor";
        let hashes: Vec<Hash> = (0..5)
            .map(|i| Hash::compute("test/note", format!("e{i}").as_bytes()))
            .collect();
        let plan = plan_index(author, &paged(&hashes), 2, NOW).unwrap();

        assert_eq!(plan.pages.len(), 3);
        assert_eq!(plan.head.current, 2, "the newest page is the highest number");
        assert_eq!(plan.head.oldest, 0);

        // Page 0 holds the two OLDEST, newest-of-those first.
        let page0: Vec<Hash> = plan.pages[0]
            .entries
            .iter()
            .map(|r| match r {
                EntityRef::Pinned { hash, .. } => *hash,
                _ => panic!("§2.2.1 types index entries as pinned"),
            })
            .collect();
        assert_eq!(page0, vec![hashes[1], hashes[0]]);
        assert_eq!(plan.pages[2].entries.len(), 1, "the last page is the short one");
    }

    #[test]
    fn a_page_size_of_zero_is_refused_rather_than_publishing_one_unbounded_page() {
        assert!(plan_index("QmAuthor", &[], 0, NOW).is_err());
    }

    /// Synthetic entries for the pure planner: stamps ascending with the index,
    /// so `max` and `last` agree — which is why the test below deliberately
    /// hands it a page where they do **not**.
    fn paged(hashes: &[Hash]) -> Vec<PagedEntry> {
        hashes
            .iter()
            .enumerate()
            .map(|(i, h)| PagedEntry { hash: *h, created_at: NOW + i as u64 })
            .collect()
    }

    /// **The page stamp is a witness of the page, and the publish clock does not
    /// reach it.** The unit-level statement of
    /// [`a_page_nobody_touched_keeps_its_bytes_when_the_publisher_posts_later`],
    /// which measures the same rule through a whole projection.
    ///
    /// The last page is the one entitled to move, and the head always is.
    #[test]
    fn a_pages_stamp_comes_from_its_own_entries_and_the_head_carries_the_publish_clock() {
        let author = "QmAuthor";
        let hashes: Vec<Hash> = (0..3)
            .map(|i| Hash::compute("test/note", format!("e{i}").as_bytes()))
            .collect();
        // §4.5 makes the order AUTHORED, so the newest entry need not be last.
        // `max`, not `last` — a backdated post at the end must not drag the
        // page's stamp backwards.
        let out_of_order = vec![
            PagedEntry { hash: hashes[0], created_at: NOW + 500 },
            PagedEntry { hash: hashes[1], created_at: NOW + 9_000 },
            PagedEntry { hash: hashes[2], created_at: NOW + 20 },
        ];
        let plan = plan_index(author, &out_of_order, 3, NOW + 1_000_000).unwrap();
        assert_eq!(
            plan.pages[0].updated_at,
            NOW + 9_000,
            "the newest entry on the page, not the last one and not the clock"
        );
        assert_eq!(
            plan.head.updated_at,
            NOW + 1_000_000,
            "the head is the mutable pointer and it does carry the publish instant"
        );

        // An empty feed has no content to witness, so page 0 falls back to the
        // publish instant — the one page the clock legitimately reaches.
        let empty = plan_index(author, &[], 4, NOW + 77).unwrap();
        assert_eq!(empty.pages[0].updated_at, NOW + 77);
    }

    /// **§4.3 rule 6's other direction: the index is not the authority.** An
    /// entry the index names that does not resolve makes the view *short*, never
    /// corrupt — a publisher who unpublished an entry has not broken their feed.
    #[test]
    fn an_index_naming_an_entry_that_does_not_resolve_yields_a_short_view() {
        let author = author_id();
        let (mut tree, report, author) = publish(&entries(&author, 3), 10);
        tree.0.remove(&entry_key(&report.entry_hashes[1]));

        let read = block_on(read_feed(&tree, &author, 10)).expect("the read still succeeds");
        assert_eq!(read.len(), 2, "a partial view is never a wrong view, only a short one");
        assert!(read.iter().all(|r| r.attribution == Attribution::Signed));
    }

    /// **An entry we could not FETCH is not an entry the publisher withdrew.**
    /// The two arrive at the same place — an entry the index names that is not
    /// in hand — and they are opposite facts: one is the author's edit, the
    /// other is an outage. A reader that shortened the feed on the second would
    /// render someone's unreachable posts as posts they deleted.
    ///
    /// It also pins the sentence. Before the review this landed on
    /// `PageMissing { page: 0 }`, which reads *"the head names page 0 and it
    /// does not resolve"* — a report about the index, for a fault in an entry.
    #[test]
    fn an_entry_we_could_not_fetch_is_a_different_report_from_one_that_is_gone() {
        let author = author_id();
        let (tree, report, author) = publish(&entries(&author, 3), 10);
        let victim = report.entry_hashes[1];

        /// The same tree, with one key that answers *"I could not look"* rather
        /// than *"it is not here"*.
        struct Flaky(Tree, String);
        impl TreeSource for Flaky {
            fn get(
                &self,
                relative_key: String,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<Option<Entity>, crate::domain::feed::feed_read::SourceError>>>,
            > {
                if relative_key == self.1 {
                    return Box::pin(std::future::ready(Err(
                        "the origin dropped the connection".into()
                    )));
                }
                self.0.get(relative_key)
            }
        }

        let err = block_on(read_feed(&Flaky(tree, entry_key(&victim)), &author, 10))
            .expect_err("a fault we could not see past is not a short view");
        assert_eq!(
            err,
            FeedReadError::EntryUnreachable {
                entry: victim,
                detail: "the origin dropped the connection".into(),
            }
        );
        assert!(
            err.to_string().contains(&victim.to_hex()),
            "and it names the entry, not a page: {err}"
        );
    }

    // A head naming a page the publisher does not serve is **not** the same as
    // an entry going missing: the publisher committed to that page number in a
    // signed root. Different fact, different outcome.
    // -----------------------------------------------------------------------
    // §4.4 — the reader's cursor. Local state, and the thing that makes §4.3
    // rule 4's `O(new)` real rather than a sentence.
    // -----------------------------------------------------------------------

    /// **A poll that holds a position returns only what is newer than it** —
    /// §4.3 rule 4, *read down from `current` to your cursor and stop.*
    ///
    /// The control is the same feed read with no position, which returns the
    /// whole window: without it this gate would pass against a reader that
    /// simply returned nothing.
    #[test]
    fn a_poll_that_holds_a_position_returns_only_what_is_newer() {
        let author = author_id();
        let (tree, report, author) = publish(&entries(&author, 6), 2);
        let h = &report.entry_hashes; // oldest-first, as handed in

        // Pages fill oldest-first, two to a page: entry 3 is on page 1.
        let held = Cursor { page: 1, applied: h[3] };
        let w = block_on(read_feed_from(&tree, &author, 10, Some(&held))).unwrap();
        assert_eq!(w.resumed, Resumed::AtCursor);
        assert_eq!(
            w.entries.iter().map(|r| r.hash).collect::<Vec<_>>(),
            vec![h[5], h[4]],
            "only the two entries newer than the position, newest-first"
        );
        assert_eq!(w.next, Some(Cursor { page: 2, applied: h[5] }));

        // The control: no position ⇒ the whole window.
        let all = block_on(read_feed_from(&tree, &author, 10, None)).unwrap();
        assert_eq!(all.entries.len(), 6);
        assert_eq!(all.resumed, Resumed::FromNewest);
        assert_eq!(all.next, Some(Cursor { page: 2, applied: h[5] }));

        // And an unchanged feed polled at a fresh position costs nothing and
        // moves nothing — which is the whole point of holding one.
        let idle = block_on(read_feed_from(&tree, &author, 10, all.next.as_ref())).unwrap();
        assert!(idle.entries.is_empty(), "nothing is newer than the newest");
        assert_eq!(idle.resumed, Resumed::AtCursor);
        assert_eq!(idle.next, all.next, "and the position stands");
    }

    /// ⭐ **`FEED-R14` — an entry deleted under a reader resumes from its page.**
    ///
    /// §4.4: *"an author may remove the very entry a reader was holding as its
    /// position, and **a cursor that cannot survive that is a cursor that breaks
    /// on edit**."* This is the whole reason the position carries a page number
    /// and not only a hash, and it is what we told arch we could not implement
    /// against §2.4's v0.2 field.
    ///
    /// The author's edit is modelled the way §4.3 rule 3 specifies it — *"a page
    /// that loses an entry is a page with fewer entries"*, rewritten in place,
    /// never renumbered — because a fixture that renumbered would be testing a
    /// publisher the convention forbids.
    ///
    /// **The bound is asserted, not just the recovery**: resuming costs ONE page
    /// of re-delivery, not a walk back to the beginning of the feed. A reader
    /// that started over would also "survive" the edit, so without the second
    /// assertion this gate cannot tell the two apart.
    #[test]
    fn an_entry_deleted_under_a_reader_resumes_from_its_page_and_costs_one_page() {
        let author = author_id();
        let (mut tree, report, author) = publish(&entries(&author, 6), 2);
        let h = &report.entry_hashes;
        let held = Cursor { page: 1, applied: h[3] };

        let page_key = index_page_key(1);
        let before = IndexPage::from_entity(tree.0.get(&page_key).unwrap(), 1).unwrap();
        let kept: Vec<EntityRef> = before
            .entries
            .iter()
            .filter(|r| !matches!(r, EntityRef::Pinned { hash, .. } if *hash == held.applied))
            .cloned()
            .collect();
        assert_eq!(kept.len(), before.entries.len() - 1, "the fixture removed nothing");
        tree.0.insert(page_key, IndexPage::new(1, kept, NOW).to_entity().unwrap());

        let w = block_on(read_feed_from(&tree, &author, 10, Some(&held))).unwrap();
        assert_eq!(w.resumed, Resumed::FromPage { page: 1 }, "§4.4's MUST");
        assert_eq!(
            w.entries.iter().map(|r| r.hash).collect::<Vec<_>>(),
            vec![h[5], h[4], h[2]],
            "page 1 comes back whole — entry 2 again, which is what FromPage warns about"
        );
        assert!(
            !w.entries.iter().any(|r| r.hash == h[0] || r.hash == h[1]),
            "resuming from `page` must not walk back to the start of the archive"
        );
        assert_eq!(w.next, Some(Cursor { page: 2, applied: h[5] }));
    }

    /// **A position outside the publisher's range names which side it fell off.**
    ///
    /// Below `oldest` is §4.3 rule 3 working as designed — a publisher may drop
    /// old pages — and the reader has lost history through nobody's fault. Above
    /// `current` is a publisher anomaly: rule 1 rewrites only the last page, so
    /// an index that no longer reaches a page we already read is not something a
    /// conformant publisher produces. Both would be a silent full re-read if
    /// they were collapsed into *"no position"*, and only one of them is normal.
    #[test]
    fn a_position_outside_the_publishers_range_names_which_side_it_fell_off() {
        let author = author_id();
        let (mut tree, report, author) = publish(&entries(&author, 6), 2);
        let h = &report.entry_hashes;

        let head_key = index_head_key().to_string();
        let mut head = IndexHead::from_entity(tree.0.get(&head_key).unwrap()).unwrap();
        head.oldest = 1;
        tree.0.insert(head_key, head.to_entity().unwrap());

        let dropped = Cursor { page: 0, applied: h[1] };
        let w = block_on(read_feed_from(&tree, &author, 10, Some(&dropped))).unwrap();
        assert_eq!(w.resumed, Resumed::ArchiveMovedOn { held: 0, oldest: 1 });
        assert_eq!(w.entries.len(), 4, "everything still kept is new to this reader");
        assert_eq!(w.next, Some(Cursor { page: 2, applied: h[5] }));

        let ahead = Cursor { page: 99, applied: h[5] };
        let w = block_on(read_feed_from(&tree, &author, 10, Some(&ahead))).unwrap();
        assert_eq!(w.resumed, Resumed::PositionAhead { held: 99, current: 2 });
        assert_eq!(w.entries.len(), 4);
    }

    /// ⛔ **The gap rule — a catch-up cut short by the limit does not advance.**
    ///
    /// The entries returned are the newest, so between the oldest of them and
    /// the held position there is a stretch the reader has never seen.
    /// Advancing would put the next poll's stopping point *above* that stretch
    /// and skip it permanently — a silent loss, on the path a reader takes after
    /// being away.
    ///
    /// ⭐ **And a FRESH truncated read is the opposite call.** A reader with no
    /// position never claimed the older entries, so the newest `limit` are its
    /// position and the backlog below is a backfill question. Collapsing the two
    /// either loses entries or leaves a first read unable to establish a cursor
    /// at all — and that second failure is the one this whole mechanism exists
    /// to remove, so it would be a quiet way to ship nothing.
    #[test]
    fn a_catch_up_cut_short_by_the_limit_does_not_advance_the_position() {
        let author = author_id();
        let (tree, report, author) = publish(&entries(&author, 6), 2);
        let h = &report.entry_hashes;

        let held = Cursor { page: 0, applied: h[0] };
        let w = block_on(read_feed_from(&tree, &author, 2, Some(&held))).unwrap();
        assert_eq!(w.entries.len(), 2);
        assert_eq!(w.resumed, Resumed::Behind { held: 0 });
        assert_eq!(
            w.next, None,
            "advancing here would skip entries 1..3 forever — the caller keeps what it has"
        );

        let fresh = block_on(read_feed_from(&tree, &author, 2, None)).unwrap();
        assert_eq!(fresh.entries.len(), 2);
        assert_eq!(fresh.resumed, Resumed::FromNewest);
        assert_eq!(
            fresh.next,
            Some(Cursor { page: 2, applied: h[5] }),
            "a first read establishes a position even when the limit truncates it"
        );
    }

    #[test]
    fn a_head_naming_a_page_that_does_not_resolve_is_its_own_outcome() {
        let author = author_id();
        let (mut tree, _, author) = publish(&entries(&author, 5), 2);
        tree.0.remove(&index_page_key(1));
        assert!(matches!(
            block_on(read_feed(&tree, &author, 10)),
            Err(FeedReadError::PageMissing { page: 1, .. })
        ));
    }

    // -----------------------------------------------------------------------
    // Two axes, one directory — the constraint any publish verb must satisfy.
    // -----------------------------------------------------------------------

    /// Emit a one-page site into `dir` under `author`, signed, the way `publish`
    /// does. Returns the site-relative manifest key.
    fn emit_signed_site(dir: &Path, site_id: &str) -> String {
        use crate::base::site_format::{SiteManifest, SitePage};
        use crate::domain::content_site::read::OwnedSite;

        let site = OwnedSite {
            peer_id: author_id(),
            site_id: site_id.into(),
            manifest: SiteManifest::new(site_id, "Demo", "index", vec![]),
            pages: vec![("index".to_string(), SitePage::markdown("Index", "hello"))],
            assets: vec![],
            content: Default::default(),
            theme: None,
        };
        let mut site_root = RootProjector::new(identity()).unwrap();
        crate::domain::content_site::publish_writer::emit_owned_sites(
            dir,
            std::slice::from_ref(&site),
            "",
            Some(&mut site_root),
        )
        .expect("the site emits");
        site_root.finish(dir).expect("the site root signs");
        format!("sites/{site_id}/manifest")
    }

    /// Resolve `key` out of `dir` through the real signed consumer.
    fn resolve_at(dir: &Path, key: &str) -> Result<Entity, String> {
        let pin =
            crate::domain::content_site::signed_fetch::PinnedPublisher::from_peer_id("", &author_id())
                .unwrap();
        let session = std::rc::Rc::new(crate::domain::content_site::signed_fetch::SignedSession::new(pin));
        let path = dir.to_path_buf();
        let k = key.to_string();
        block_on(async move {
            session.resolve(&Origin(path), &k).await.map_err(|e| format!("{e:?}"))
        })
    }

    /// ⚠ **THE CONSTRAINT ON ANY FEED PUBLISH VERB, MEASURED — a second axis
    /// signed by its own projector UN-NAMES the first, silently.**
    ///
    /// [`RootProjector::finish`] builds the trie over **`self.bindings`** — the
    /// keys *that projector* recorded — and the module's own doc says so: *"the
    /// root commits to the bytes we projected, not to the tree we read from."*
    /// So two projectors over one directory do not compose: the second `finish`
    /// signs a root naming only its own axis, and everything the first published
    /// stops being reachable through the signed root.
    ///
    /// **The bytes are still on disk.** This is not a delete — it is an
    /// un-naming, and the consumer reports **`Absent`**, i.e. *the publisher
    /// withdrew this site*, about a site that is right there. Same wrong
    /// sentence as `AP54`'s retired-publisher arm, from the opposite direction.
    ///
    /// **What this rules out is a SECOND, INDEPENDENT WRITER putting bytes into
    /// a directory `publish` owns** — i.e. a standalone `feed OUT_DIR` verb.
    ///
    /// ⚠ **It does NOT say `publish` is destructive, and the first write-up of
    /// this test did.** `resolve_publish_source` is
    /// `ingest_path(disk) → tree → read_all_sites(tree) → project`: publish
    /// **translates an input into the tree and then projects the tree**, so the
    /// clean is what a *snapshot* means, and the tree is the authority. The
    /// right shape is **one projection with a third axis read out of the tree**
    /// — a `read_all_feeds` beside `read_all_sites`, through this same
    /// projector. `AGENTS.md` already prescribed it (*what ENTERS the projection
    /// is a hardcoded enumeration of two L5 conventions, not a policy over the
    /// tree*); this is the measurement that makes it binding rather than a
    /// preference.
    #[test]
    fn a_second_axis_signed_by_its_own_projector_un_names_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_key = emit_signed_site(dir.path(), "demo");

        // Anti-vacuity: the site must resolve BEFORE the feed publish, or this
        // test measures a site that was never there.
        assert!(
            resolve_at(dir.path(), &manifest_key).is_ok(),
            "precondition: the site resolves after its own publish"
        );

        let mut feed_root = RootProjector::new(identity()).unwrap();
        publish_feed(dir.path(), &mut feed_root, &entries(&author_id(), 3), &[], 2, NOW)
            .expect("the feed publishes");
        feed_root.finish(dir.path()).expect("the feed root signs");

        // The feed arrived…
        assert!(
            resolve_at(dir.path(), index_head_key()).is_ok(),
            "the feed head resolves after the feed publish"
        );
        // …and took the site's name with it.
        assert_eq!(
            resolve_at(dir.path(), &manifest_key).map(|_| "resolves"),
            Err("Absent".to_string()),
            "the site should have been un-named by the second root — if this now \
             RESOLVES, the projection composes and the standalone-verb constraint \
             this test records has been lifted"
        );
        // And the un-naming is not a delete: the bytes are untouched on disk,
        // which is what makes the `Absent` report wrong rather than merely bad.
        assert!(
            dir.path().join(author_id()).join("sites/demo/manifest.bin").exists(),
            "the site's bytes are still on disk — this is an un-naming, not a delete"
        );
    }

    /// **The other direction — and this one is NOT a defect. It is the cheapest
    /// statement of why the second writer is the mistake.**
    ///
    /// A site publish cleans `{base}/{peer_id}/` wholesale
    /// (`content_site::publish`, the `clean` list) and a feed's entities live at
    /// `{base}/{peer_id}/app/feed/…`, inside it. Read as *"publish deletes the
    /// feed"* that sounds destructive; it is not. **A projection carries what is
    /// in the tree it read**, and a feed written into the out-dir behind
    /// publish's back was never in that tree. Re-projecting is the point — the
    /// alternative is an output that has drifted from the tree it claims to
    /// snapshot.
    ///
    /// So the pair says one thing, not two: **the out-dir is publish's to
    /// write, and anything that wants to be in the signed root has to be in the
    /// tree publish projects.**
    ///
    /// Pinned as a **path fact** rather than by driving the CLI, because the
    /// clean is inside `run()` behind full argument parsing — and the fact that
    /// decides it is only *where the bytes are*.
    #[test]
    fn a_feeds_bytes_live_inside_the_subtree_a_site_publish_cleans() {
        let dir = tempfile::tempdir().unwrap();
        let author = author_id();
        let mut root = RootProjector::new(identity()).unwrap();
        publish_feed(dir.path(), &mut root, &entries(&author, 3), &[], 2, NOW).unwrap();
        root.finish(dir.path()).unwrap();

        // `publish`'s clean is `clean.push(base.join(peer_id))`.
        let cleaned = dir.path().join(&author);
        let head = cleaned.join(format!("{}.bin", index_head_key()));
        assert!(head.exists(), "precondition: the head is where we think it is ({})", head.display());
        assert!(
            head.starts_with(&cleaned),
            "a feed's head is inside the subtree a site publish removes wholesale"
        );
    }
}
