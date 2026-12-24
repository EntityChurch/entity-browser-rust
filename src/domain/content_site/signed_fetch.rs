//! **B15 — consume a signed published root.** The body moved to `published-host::signed_fetch`
//! (`DESIGN-2026-12-07-g` §13, B-324 slice 4b) and is re-exported here; its tests stay, because
//! they publish with this crate's projector.

pub use entity_sdk_published::signed_fetch::*;

// What the tests read beside the re-export: the body's own imports came with it to the package.
#[cfg(test)]
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use entity_peer::published_root::PublishedRootError;
#[cfg(test)]
use super::http_poll::{crack_pointer, BinSource, Freshness};
#[cfg(test)]
use super::publish_layout::PublishLayout;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// `EXTENSION-TREE` §3.3's three prefix shapes, each to the trie key it
    /// yields (DX §20-3's scope rests on this). Red if the universal `"/"` is
    /// read as *no prefix* with peer-relative keys, or the peer-qualified form
    /// as peer-relative (`B-326`'s first build did, and covered nothing we emit).
    #[test]
    fn a_root_covers_a_key_by_tree_s_three_prefix_shapes() {
        let p = "PEER";
        assert_eq!(key_in_root("/PEER/", p, "apps/apps/catalog").as_deref(), Some("apps/apps/catalog"));
        assert_eq!(key_in_root("/", p, "apps/apps/catalog").as_deref(), Some("/PEER/apps/apps/catalog"));
        assert_eq!(key_in_root("apps/", p, "apps/apps/catalog").as_deref(), Some("apps/catalog"));
        assert_eq!(key_in_root("sites/", p, "apps/apps/catalog"), None);
        assert_eq!(key_in_root("/OTHER/", p, "apps/apps/catalog"), None);
        assert!(prefix_covers("sites", p, "sites/blog/manifest"), "a prefix without its slash still covers");
    }
    use crate::base::site_format::{NavItem, SiteManifest, SitePage};
    use crate::domain::content_site::http_poll::{content_url, PollError};
    use crate::domain::content_site::publish_writer::emit_owned_sites;
    use crate::domain::content_site::read::OwnedSite;
    use crate::domain::content_site::signed_root::RootProjector;
    use std::cell::RefCell;
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::pin::Pin;

    const KEY: &str = "sites/home/pages/index";
    const BODY: &str = "# the bytes a pinned consumer gets";

    /// A [`BinSource`] over an emitted publish directory — the real transport
    /// with the network taken out, which is the only part of B15 a native test
    /// cannot exercise. It **counts fetches**, because the pump's cost is one of
    /// the things worth pinning.
    struct DirSource {
        root: PathBuf,
        fetched: RefCell<Vec<String>>,
        /// URLs to answer with the bytes of a DIFFERENT (validly authored) blob.
        substitute: RefCell<BTreeMap<String, Vec<u8>>>,
        /// Substrings whose URLs fail as a **transport fault** rather than a
        /// 404 — a 5xx or a dead socket. The origin never says "absent", so a
        /// blob that is genuinely present is simply unreachable this attempt.
        unreachable: RefCell<Vec<String>>,
    }

    impl DirSource {
        fn new(root: &Path) -> Self {
            Self {
                root: root.to_path_buf(),
                fetched: RefCell::new(Vec::new()),
                substitute: RefCell::new(BTreeMap::new()),
                unreachable: RefCell::new(Vec::new()),
            }
        }
        /// Make every URL containing `needle` fail the way an overloaded origin
        /// fails: an answer that is not "absent".
        fn make_unreachable(&self, needle: &str) {
            self.unreachable.borrow_mut().push(needle.to_string());
        }
        fn count(&self) -> usize {
            self.fetched.borrow().len()
        }
    }

    impl BinSource for DirSource {
        fn get(
            &self,
            url: String,
            _freshness: Freshness,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, PollError>>>> {
            self.fetched.borrow_mut().push(url.clone());
            if let Some(bytes) = self.substitute.borrow().get(&url) {
                return Box::pin(std::future::ready(Ok(bytes.clone())));
            }
            if self.unreachable.borrow().iter().any(|n| url.contains(n.as_str())) {
                return Box::pin(std::future::ready(Err(PollError::Decode(
                    "HTTP 503 (origin unreachable)".into(),
                ))));
            }
            let rel = url.trim_start_matches('/');
            let r = std::fs::read(self.root.join(rel))
                .map_err(|e| crate::domain::content_site::http_poll::poll_error_for_io(rel, &e));
            Box::pin(std::future::ready(r))
        }
    }

    /// Minimal executor — these futures are `!Send` by design (a wasm
    /// `JsFuture` is), so no runtime is involved. Mirrors the one
    /// `publish_writer`'s tests use.
    fn block_on<F: Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn raw() -> RawWaker {
            fn noop(_: *const ()) {}
            fn clone(_: *const ()) -> RawWaker {
                raw()
            }
            RawWaker::new(std::ptr::null(), &RawWakerVTable::new(clone, noop, noop, noop))
        }
        let waker = unsafe { Waker::from_raw(raw()) };
        let mut cx = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn publish_into(dir: &Path, seed: u8, body: &str) -> PinnedPublisher {
        let kp = entity_crypto::Keypair::from_seed([seed; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let key_type = kp.key_type();
        let mut root = RootProjector::new(kp).unwrap();
        let peer_id = root.peer_id().to_string();
        let site = OwnedSite {
            peer_id: peer_id.clone(),
            site_id: "home".into(),
            manifest: SiteManifest::new("home", "Home", "index", vec![NavItem::new("Home", "/index")]),
            pages: vec![
                ("index".into(), SitePage::markdown("Home", body)),
                ("other".into(), SitePage::markdown("Other", "# a different authored page")),
            ],
            assets: vec![],
            content: Vec::new(),
            theme: None,
        };
        emit_owned_sites(dir, std::slice::from_ref(&site), "", Some(&mut root)).unwrap();
        root.finish(dir).unwrap();
        let layout = PublishLayout::conventional("", &peer_id);
        PinnedPublisher { origin: String::new(), peer_id, pubkey, key_type, layout }
    }

    /// **The B15 gate.** The sync walk driven to completion over an async
    /// transport: a pinned consumer fetches a page from a published tree it has
    /// never seen, and gets the authored bytes.
    #[test]
    fn a_pinned_consumer_resolves_a_page_over_the_async_pump() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x15, BODY);
        let src = DirSource::new(dir.path());

        let entity = block_on(resolve_signed(&src, &pin, KEY)).expect("resolves");
        let authored = SitePage::markdown("Home", BODY).to_entity();
        assert_eq!(entity.content_hash, authored.content_hash);
        assert_eq!(entity.data, authored.data);
        eprintln!("B15 pump: {} fetch(es) to resolve one page", src.count());
    }

    /// **The property the whole chain exists for.** The origin answers the
    /// content URL with a *different, validly authored* page — no forgery, the
    /// signature untouched. The walk refuses it. The plain two-hop pointer path
    /// cannot do this, because there the host picks the hash.
    #[test]
    fn a_substituted_page_is_refused_even_though_it_is_validly_authored() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x16, BODY);
        let src = DirSource::new(dir.path());

        let index = SitePage::markdown("Home", BODY).to_entity();
        let other = SitePage::markdown("Other", "# a different authored page").to_entity();
        src.substitute.borrow_mut().insert(
            content_url(&pin.origin, &index.content_hash),
            entity_ecf::ecf_for_hash(&other.entity_type, &other.data),
        );

        let got = block_on(resolve_signed(&src, &pin, KEY));
        assert!(
            !matches!(&got, Ok(e) if e.data == other.data),
            "a substituted page must never be served as the authored one: {got:?}"
        );
    }

    /// A key that is not in the signed tree is [`SignedFetchError::Absent`] —
    /// **not** a transport error and not a hang. This is the half of trap 1 that
    /// looks like a cache miss: `Ok(None)` with nothing outstanding.
    #[test]
    fn a_key_absent_from_the_signed_tree_is_absent_not_a_transport_error() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x17, BODY);
        let src = DirSource::new(dir.path());

        let got = block_on(resolve_signed(&src, &pin, "sites/home/pages/nope"));
        assert_eq!(got, Err(SignedFetchError::Absent), "got {got:?}");
    }

    /// A root signed by a key we did not pin is **terminal**, and the pump must
    /// not retry it — retrying a verification failure hands a hostile origin
    /// unbounded attempts. Checked by fetch count, not just by the error: a pump
    /// that spun would fetch the manifest once but re-verify 32 times.
    #[test]
    fn a_root_signed_by_another_key_fails_terminally_without_retrying() {
        let dir = tempfile::tempdir().unwrap();
        let mut pin = publish_into(dir.path(), 0x18, BODY);
        let impostor = entity_crypto::Keypair::from_seed([0x99; 32]);
        pin.pubkey = impostor.public_key_bytes().to_vec();

        let src = DirSource::new(dir.path());
        let got = block_on(resolve_signed(&src, &pin, KEY));
        assert!(matches!(got, Err(SignedFetchError::Verify(_))), "got {got:?}");
        assert!(
            src.count() <= 3,
            "a terminal failure must not be pumped: {} fetches",
            src.count()
        );
    }

    /// **The mutation check for trap 2.** `signature_for` returns `Err` on a
    /// miss precisely so the pump can fetch it; if it returned `Ok(None)` the
    /// client would see `SignatureMissing` — terminal — on the very first round,
    /// and every page on a correctly signed origin would fail. Proven by
    /// observing that the signature IS fetched, and that removing it from the
    /// origin surfaces as the origin's failure rather than as "unsigned".
    ///
    /// **The failure it surfaces as tightened when the 404 discriminator
    /// landed**: a deleted signature is an artifact the root *declares*, so it
    /// is [`SignedFetchError::IncompleteWalk`] — terminal — not the retryable
    /// `Transport` this asserted while every origin failure shared one variant.
    /// The property under test is unchanged and is the `assert_ne` below: it
    /// must never be `Verify`, because that would mean the pump concluded
    /// "unsigned" from a file it had not fetched yet.
    #[test]
    fn the_signature_is_fetched_by_the_pump_not_assumed_absent() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x19, BODY);
        let src = DirSource::new(dir.path());
        block_on(resolve_signed(&src, &pin, KEY)).expect("resolves");
        assert!(
            src.fetched.borrow().iter().any(|u| u.contains("system/signature/")),
            "the pump must fetch the signature: {:?}",
            src.fetched.borrow()
        );

        // With the signature gone, this is the ORIGIN withholding an artifact
        // its own root declares — not a claim that the publisher never signed.
        let sig_dir = dir.path().join(&pin.peer_id).join("system/signature");
        std::fs::remove_dir_all(&sig_dir).unwrap();
        let src2 = DirSource::new(dir.path());
        let got = block_on(resolve_signed(&src2, &pin, KEY));
        assert!(matches!(got, Err(SignedFetchError::IncompleteWalk(_))), "got {got:?}");
        assert!(
            !matches!(got, Err(SignedFetchError::Verify(_))),
            "a signature that was never fetched must not be read as unsigned: {got:?}"
        );
    }

    /// **The discriminator itself: the SAME declared blob, failing two ways,
    /// must classify two ways.** `EXTENSION-TREE` §3.3a (arch
    /// `ROUTING-2026-08-18-l` §5) rules an incomplete walk **terminal** and a
    /// transport failure **retryable**, and before this the two were one
    /// variant — a withheld blob and an unreachable origin both arrived as
    /// `Transport`.
    ///
    /// That collapse is the fourth appearance of one seam in this arc: *"absent"
    /// and "withheld" keep reaching the caller as the same value.* The signal
    /// was never missing — an origin that answers 404 has **chosen**, and an
    /// origin that drops the connection has not — it was being discarded one
    /// layer below `SignedFetchError`.
    ///
    /// **Mutation-checked both ways**, which is the only reason this is a gate
    /// and not a restatement: collapse `declared_fetch_error` to always-
    /// `Transport` and the first half fails; to always-`IncompleteWalk` and the
    /// second half fails. A single-arm version of this test passes under one of
    /// those mutations, which is how the collapse survived in the first place.
    #[test]
    fn a_withheld_blob_is_terminal_while_an_unreachable_origin_stays_retryable() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x2b, BODY);

        // A clean resolve first, to learn which content blobs this walk
        // actually declares — picking one by position would be guessing at the
        // HAMT shape, and the shape is hash-keyed.
        let warm = DirSource::new(dir.path());
        block_on(resolve_signed(&warm, &pin, KEY)).expect("resolves clean");
        let declared: Vec<String> = warm
            .fetched
            .borrow()
            .iter()
            .filter(|u| u.contains("/content/"))
            .cloned()
            .collect();
        assert!(!declared.is_empty(), "the walk must fetch content blobs to withhold one");
        // (a) WITHHELD — EVERY declared blob in turn, not one. The walk fetches
        // a trie node, a page body and the signature body through the same
        // classifier, and picking one victim covers whichever the HAMT happened
        // to order first: the first draft of this test picked `declared[0]` and
        // silently only ever exercised the signature path.
        for victim_url in &declared {
            let victim_path = dir.path().join(victim_url.trim_start_matches('/'));
            assert!(victim_path.exists(), "victim must exist: {victim_path:?}");
            let withheld = std::fs::read(&victim_path).unwrap();
            std::fs::remove_file(&victim_path).unwrap();

            let src = DirSource::new(dir.path());
            let got = block_on(resolve_signed(&src, &pin, KEY));
            assert!(
                matches!(got, Err(SignedFetchError::IncompleteWalk(_))),
                "withholding {victim_url} must be tree/incomplete-walk — got {got:?}"
            );

            // (b) UNREACHABLE — that same blob, restored and correct, behind an
            // origin that is merely failing. Nothing was withheld; retrying is
            // legitimate. Same blob, same walk, opposite classification.
            std::fs::write(&victim_path, &withheld).unwrap();
            let src = DirSource::new(dir.path());
            src.make_unreachable(victim_url.trim_start_matches('/'));
            let got = block_on(resolve_signed(&src, &pin, KEY));
            assert!(
                matches!(got, Err(SignedFetchError::Transport(_))),
                "an unreachable origin serving {victim_url} must stay retryable — got {got:?}"
            );
        }
        println!("discriminator: {} declared blob(s), each terminal when withheld and retryable when unreachable", declared.len());
    }

    /// ⛔ **A withheld entity names the node that declared it** (`B-340`;
    /// `EXTENSION-TREE` §3.8 R3, arch `-08-t` BR-08t-1: a consumer holding only
    /// the child cannot locate the cut). Every blob the walk fetches is
    /// withheld in turn, and each `declared_by` must be the signed root or a
    /// node this walk read, and its bytes must NAME the missing hash, except the
    /// signature's body, whose cut point is the root it signs. Red when
    /// `PumpFetcher` drops the kernel's declarer (every miss then names the
    /// root, and the leaf's parent is a trie node).
    #[test]
    fn a_withheld_entity_names_the_node_that_declared_it() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x3c, BODY);
        let warm = DirSource::new(dir.path());
        block_on(resolve_signed(&warm, &pin, KEY)).expect("resolves clean");
        let fetched = warm.fetched.borrow().clone();
        let hex_of = |u: &str| u.rsplit('/').next().unwrap().trim_end_matches(".bin").to_string();
        let root_hex = fetched
            .iter()
            .find(|u| u.contains("system/signature/"))
            .map(|u| hex_of(u))
            .expect("the walk asks for the root's signature");
        let blobs: BTreeMap<String, String> =
            fetched.iter().filter(|u| u.contains("/content/")).map(|u| (hex_of(u), u.clone())).collect();
        let read = |url: &str| std::fs::read(dir.path().join(url.trim_start_matches('/'))).unwrap();
        let mut by_a_node = 0;
        for (missing_hex, url) in &blobs {
            let path = dir.path().join(url.trim_start_matches('/'));
            let kept = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            let got = block_on(resolve_signed(&DirSource::new(dir.path()), &pin, KEY));
            std::fs::write(&path, &kept).unwrap();
            let Err(SignedFetchError::IncompleteWalk(w)) = got else { panic!("withholding {url}: {got:?}") };
            assert_eq!(&w.missing, missing_hex, "the cut names what was withheld");
            assert_ne!(w.declared_by, w.missing, "{url}: an entity does not declare itself");
            let declarer = if w.declared_by == root_hex {
                read(&pin.layout.manifest_url)
            } else {
                by_a_node += 1;
                read(blobs.get(&w.declared_by).unwrap_or_else(|| {
                    panic!("{url}: declared by {}, neither the root nor a node this walk read", w.declared_by)
                }))
            };
            // The digest, past the one-byte format code (`Hash::to_hex`).
            let digest: Vec<u8> = (2..missing_hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&missing_hex[i..i + 2], 16).unwrap())
                .collect();
            let names = declarer.windows(digest.len()).any(|x| x == digest.as_slice());
            let signature_body = w.declared_by == root_hex && !names;
            assert!(
                names || signature_body,
                "{url}: its declarer {} does not name it", w.declared_by
            );
        }
        assert!(by_a_node > 0, "the leaf's declarer is the trie node above it, not the root: {blobs:?}");
    }

    /// A tree with its trie closure stripped resolves nothing, and does so
    /// **without spinning** — the miss log empties and the pump stops. This is
    /// the pre-B14 projection.
    ///
    /// **This assertion used to accept `Transport(_) | Absent` and its doc said
    /// the two were "the same observable".** That is arch's §4 invariant stated
    /// backwards (`ROUTING-2026-08-18-j`): *the absence of a node is never an
    /// answer.* Tightened to `Transport` alone and **it passed unchanged**, so
    /// the tolerance was never describing our behaviour — it was describing the
    /// emitter-side ambiguity and quietly generalising it to the consumer.
    ///
    /// Why we already satisfy it: a miss inside the walk is recorded by
    /// `PumpFetcher`, the pump then *fetches* it, and a withheld blob makes that
    /// fetch fail → `Transport`. [`SignedFetchError::Absent`] is reachable only
    /// when the walk completes with **nothing outstanding** — every node on the
    /// path resolved and none held the key. Paired with
    /// `a_key_absent_from_the_signed_tree_is_absent_not_a_transport_error`,
    /// which pins the other half; neither test means much without the other.
    #[test]
    fn an_unwalkable_tree_terminates_rather_than_spinning() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x1a, BODY);
        // Delete every blob the pointer mirror does NOT name — the interior
        // nodes plus the head/signature bodies.
        let named: BTreeSet<String> = walk(&dir.path().join(&pin.peer_id))
            .into_iter()
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("bin"))
            .filter_map(|p| std::fs::read(&p).ok())
            .filter_map(|b| crack_pointer(&b).ok())
            .map(|h| h.to_hex())
            .collect();
        for blob in walk(&dir.path().join("content")) {
            let name = blob.file_name().unwrap().to_string_lossy().to_string();
            if !named.contains(&name) {
                let _ = std::fs::remove_file(&blob);
            }
        }

        let src = DirSource::new(dir.path());
        let got = block_on(resolve_signed(&src, &pin, KEY));
        // Tightened a second time. It first accepted `Transport | Absent`
        // (arch's invariant stated backwards); then `Transport` alone, which
        // passed unchanged and proved the tolerance never described us. Now the
        // withheld blob has its own terminal variant, so the assertion says the
        // specific true thing: the ORIGIN failed to produce its committed
        // closure. `Absent` remains unreachable here, which is the invariant.
        assert!(
            matches!(got, Err(SignedFetchError::IncompleteWalk(_))),
            "an unwalkable tree must be a FAILURE, never an absence — got {got:?}"
        );
        assert!(src.count() < 32, "the pump must not spin: {} fetches", src.count());
    }


    /// **The reason [`SignedSession`] exists.** A session refuses a root whose
    /// `seq` went backwards — an origin rolling a site back to a previous
    /// publish while every signature and every hash still checks out. A
    /// per-call client cannot see it: the floor lives for the lifetime of the
    /// client, so a fresh one has nothing to compare against.
    ///
    /// Mutation-checked in the direction that matters: driven through the
    /// one-shot `resolve_signed`, the same rollback is **accepted**. That is the
    /// hole, demonstrated rather than asserted.
    #[test]
    fn a_session_refuses_a_seq_rollback_that_a_per_call_client_accepts() {
        let v1 = tempfile::tempdir().unwrap();
        let v2 = tempfile::tempdir().unwrap();

        // ONE publisher, two publishes — which is the only way to get a real
        // `seq` ordering. A second `RootProjector` would be a fresh peer with no
        // prior head, and both publishes would be seq 0.
        let kp = entity_crypto::Keypair::from_seed([0x2b; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let key_type = kp.key_type();
        let mut root = RootProjector::new(kp).unwrap();
        let peer_id = root.peer_id().to_string();

        let s1 = site(&peer_id, "# v1 bytes");
        emit_owned_sites(v1.path(), std::slice::from_ref(&s1), "", Some(&mut root)).unwrap();
        let r1 = root.finish(v1.path()).unwrap();

        let s2 = site(&peer_id, "# v2 bytes");
        emit_owned_sites(v2.path(), std::slice::from_ref(&s2), "", Some(&mut root)).unwrap();
        let r2 = root.finish(v2.path()).unwrap();
        assert!(r2.seq > r1.seq, "the republish must advance seq: {} then {}", r1.seq, r2.seq);

        let pin = PinnedPublisher {
            origin: String::new(),
            layout: PublishLayout::conventional("", &peer_id),
            peer_id,
            pubkey,
            key_type,
        };

        // A session that has seen v2 refuses v1 — same key, same peer-id, valid
        // signature, older `seq`.
        let session = SignedSession::new(pin.clone());
        let newer = DirSource::new(v2.path());
        let got_v2 = block_on(session.resolve(&newer, KEY)).expect("v2 resolves");
        assert!(String::from_utf8_lossy(&got_v2.data).contains("v2 bytes"));

        let older = DirSource::new(v1.path());
        let rolled_back = block_on(session.resolve(&older, KEY));
        // ⭐ **`Declined`, NOT `Verify`** — and the change of variant is the
        // whole point rather than a rename. Everything about v1 is correct: the
        // key is right, the signature verifies, every body hashes to its
        // address. What refused it is **this reader's** monotonicity floor, and
        // it necessarily runs *after* verification because a rollback is a
        // correctly-signed root being replayed. Reporting it as *"verification
        // failed"* hands a publisher's defect to a publisher who has none — and
        // the case that produces it in the field is their **own second machine**
        // (`multi_device_sequence`).
        assert!(
            matches!(&rolled_back, Err(SignedFetchError::Declined(e)) if e.contains("rollback")),
            "a session must refuse an older seq, and must not blame the publisher \
             for it: {rolled_back:?}"
        );

        // And a genuinely bad chain still lands on `Verify`, so the split is a
        // discrimination and not a relabelling of everything terminal.
        assert!(
            matches!(
                classify_root_error(PublishedRootError::SignatureInvalid),
                SignedFetchError::Verify(_)
            ),
            "every terminal outcome became the reader's own — then nothing was split"
        );

        // The mutation: the one-shot path has no floor, so it takes v1 happily.
        // This is what a per-page client would do on every navigation.
        let fresh = DirSource::new(v1.path());
        let accepted = block_on(resolve_signed(&fresh, &pin, KEY))
            .expect("the one-shot path accepts the rollback — which is the hole");
        assert!(
            String::from_utf8_lossy(&accepted.data).contains("v1 bytes"),
            "the demonstration only holds if the older tree really was served"
        );
    }

    /// The cache is what makes a second page cheap — trie interior nodes are
    /// shared by every key in the tree.
    #[test]
    fn a_second_page_from_the_same_session_costs_far_less_than_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x2c, BODY);
        let src = DirSource::new(dir.path());
        let session = SignedSession::new(pin);

        block_on(session.resolve(&src, KEY)).expect("first page");
        let first = src.count();
        block_on(session.resolve(&src, "sites/home/pages/other")).expect("second page");
        let second = src.count() - first;

        assert!(
            second < first,
            "the cache must make the second page cheaper: {first} then {second}"
        );
        eprintln!("B15 session: {first} fetch(es) for the first page, {second} for the second");
    }

    fn site(peer_id: &str, body: &str) -> OwnedSite {
        OwnedSite {
            peer_id: peer_id.to_string(),
            site_id: "home".into(),
            manifest: SiteManifest::new("home", "Home", "index", vec![NavItem::new("Home", "/index")]),
            pages: vec![
                ("index".into(), SitePage::markdown("Home", body)),
                ("other".into(), SitePage::markdown("Other", "# a different authored page")),
            ],
            assets: vec![],
            content: Vec::new(),
            theme: None,
        }
    }

    /// **Enumeration is safe now: a withheld interior node FAILS the walk
    /// instead of shortening it.**
    ///
    /// This is the consumer half of arch's D9 (*the absence of a node is never an
    /// answer*) for the one operation that did not satisfy it. Resolution has
    /// been conformant for a while — a miss re-drives the pump and a withheld
    /// blob becomes `IncompleteWalk`. **Enumeration was the genuinely open half**,
    /// because the obvious implementation is upstream `collect_all_bindings`,
    /// which skips a missing `Entry::Link` with a bare `if let Some(..)` and
    /// returns a `BTreeMap` with nowhere to report the miss. Measured next door
    /// in `registry_publish`: 1 name of 24 hidden, silently, root hash still
    /// verifying.
    ///
    /// So a browse panel built on that walk shows a short list that is
    /// indistinguishable from a small registry, while the hidden name stays
    /// resolvable for anyone who already knows it — the browse and the resolve
    /// disagree and neither complains.
    ///
    /// Both directions, and the control is the half that keeps it honest:
    /// - **complete** — every key the root commits to comes back;
    /// - **withheld** — removing any single blob the enumeration declared makes
    ///   it fail, rather than return fewer keys.
    ///
    /// The victim is taken from *this* walk's own fetch log, one at a time, for
    /// the reason the sibling test records: under hash-keyed addressing "the
    /// first node" is not a stable referent, and a victim picked by position
    /// proves one path while reporting on all of them.
    #[test]
    fn enumerating_a_signed_root_fails_on_a_withheld_node_rather_than_shortening() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x3c, BODY);

        // (a) COMPLETE — the keys the signed root commits to.
        let warm = DirSource::new(dir.path());
        let session = SignedSession::new(pin.clone());
        let keys = block_on(session.enumerate(&warm, "sites/")).expect("a clean tree enumerates");
        assert!(
            keys.iter().any(|k| k.contains("pages/index")),
            "the enumeration must recover real page keys, got {keys:?}"
        );
        let complete = keys.len();
        assert!(complete >= 2, "the fixture publishes more than one page, got {keys:?}");

        // Which blobs did the enumeration actually declare? Ask the walk, don't
        // guess at the HAMT.
        let declared: Vec<String> = warm
            .fetched
            .borrow()
            .iter()
            .filter(|u| u.contains("/content/"))
            .cloned()
            .collect();
        assert!(!declared.is_empty(), "the walk must fetch content blobs to withhold one");

        // (b) WITHHELD — each declared blob in turn. None may produce a shorter
        // list; every one must produce an error.
        for victim_url in &declared {
            let victim_path = dir.path().join(victim_url.trim_start_matches('/'));
            if !victim_path.exists() {
                continue;
            }
            let withheld = std::fs::read(&victim_path).unwrap();
            std::fs::remove_file(&victim_path).unwrap();

            let src = DirSource::new(dir.path());
            let starved = SignedSession::new(pin.clone());
            let got = block_on(starved.enumerate(&src, "sites/"));

            std::fs::write(&victim_path, &withheld).unwrap();

            match got {
                Err(_) => {}
                Ok(short) => panic!(
                    "withholding {victim_url} returned {} of {} keys instead of failing — this is \
                     exactly the silent shortening the walk exists to prevent",
                    short.len(),
                    complete
                ),
            }
        }

        // Control: with everything restored it enumerates the same set again, so
        // the failures above were the withholding and not the loop.
        let again = SignedSession::new(pin);
        let re = block_on(again.enumerate(&DirSource::new(dir.path()), "sites/"))
            .expect("restored tree enumerates");
        assert_eq!(re.len(), complete, "the control must recover the original key set");
    }

    /// **A bounded walk says it was bounded.**
    ///
    /// Registries are allowed to be big, and a browser must not download one to
    /// discover that. The bound is the easy half; the half that matters is that
    /// truncation is *reported*, because a short list returned as a plain `Vec`
    /// is the same defect as the silently-short walk next door — the caller
    /// cannot tell "40 names" from "40,000, and I stopped at 40".
    ///
    /// Also pins that truncation is **not** an error: a partial listing is a real
    /// prefix of a real key set and is useful, where failing would make a large
    /// registry entirely unbrowsable. Errors stay reserved for the origin failing
    /// to produce what its root declares.
    #[test]
    fn a_bounded_enumeration_reports_that_it_was_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let pin = publish_into(dir.path(), 0x4d, BODY);

        // Unbounded: the honest full answer, and the baseline to compare against.
        let full = block_on(
            SignedSession::new(pin.clone())
                .enumerate_bounded(&DirSource::new(dir.path()), "sites/", DEFAULT_ENUMERATION_BUDGET),
        )
        .expect("a clean tree enumerates");
        assert!(full.complete, "the default budget must cover the fixture");
        assert!(full.keys.len() >= 2, "fixture must publish enough keys to truncate, got {:?}", full.keys);

        // Bounded to one key: fewer keys, and `complete` must say so.
        let tight = EnumerationBudget { max_nodes: 256, max_keys: 1 };
        let cut = block_on(
            SignedSession::new(pin.clone())
                .enumerate_bounded(&DirSource::new(dir.path()), "sites/", tight),
        )
        .expect("truncation is not an error — a partial listing is still useful");
        assert!(
            !cut.complete,
            "a walk stopped by its budget MUST report complete=false, or a surface renders a \
             partial list as if it were the whole registry"
        );
        assert!(
            cut.keys.len() < full.keys.len(),
            "the bound must actually bind: got {} of {}",
            cut.keys.len(),
            full.keys.len()
        );

        // Bounding NODES stops the fetching, which is the point — the cost a big
        // registry imposes is one fetch per interior node.
        let one_node = EnumerationBudget { max_nodes: 1, max_keys: 2048 };
        let shallow = block_on(
            SignedSession::new(pin)
                .enumerate_bounded(&DirSource::new(dir.path()), "sites/", one_node),
        )
        .expect("a node-bounded walk still returns what it saw");
        assert!(
            shallow.nodes_walked <= 1,
            "the node bound must stop the walk asking for more, walked {}",
            shallow.nodes_walked
        );
        // **`complete` is asserted against the fixture's real shape, not assumed.**
        // This fixture's trie fits in ONE node, so a 1-node budget genuinely IS a
        // complete walk and demanding `complete == false` would be asserting a
        // lie — the first draft did exactly that and this caught it. The bound is
        // only observable as incomplete when there was a second node to refuse.
        if full.nodes_walked > 1 {
            assert!(
                !shallow.complete,
                "with {} nodes in the tree, a 1-node budget must report incomplete",
                full.nodes_walked
            );
        } else {
            assert!(
                shallow.complete,
                "a single-node trie walked within budget is complete — reporting otherwise \
                 would cry wolf on every small registry"
            );
        }
    }

    /// ⭐⭐ **A cold walk must not spend its node budget on cache misses** — the
    /// defect that withheld *Open in Site Browser* from a live publisher,
    /// pinned here at the walk rather than at the surface that noticed it.
    ///
    /// `walk_keys` converges by re-descending: `seen` resets every round while
    /// the content cache only grows, so each pass reads one level deeper. The
    /// bound was checked against `seen.len()`, which counts nodes **popped** —
    /// including the ones that were not in the cache and had therefore not been
    /// *read*. On a cold start that is fatal in one step: the root decodes, its
    /// ~32 children all miss, `seen` hits the cap, `truncated` is set, and
    /// `truncated` short-circuits `needs_fetch` — so the walk reports itself
    /// **finished** having decoded exactly one node, with no keys and
    /// `complete: false`. A prefix probe reads that as *"could not tell"* and a
    /// browse surface renders an empty list for a publisher with thousands.
    ///
    /// **The budget is deliberately explicit and tight rather than
    /// `PROBE_BUDGET`.** This is a property of the walk at *any* bound; tying it
    /// to a constant that lives in another module would make this gate go quiet
    /// the day that constant is raised for an unrelated reason — which is
    /// exactly what happened to the first version of it.
    ///
    /// The fixture's node count is **asserted**, because a tree that fits inside
    /// the budget cannot exhibit the bug and would pass for the wrong reason.
    #[test]
    fn a_cold_walk_does_not_spend_its_node_budget_on_cache_misses() {
        let dir = tempfile::tempdir().unwrap();
        let mut root = RootProjector::new(
            entity_crypto::Keypair::from_seed([0x5e; 32]),
        )
        .unwrap();
        let peer_id = root.peer_id().to_string();
        let site = OwnedSite {
            peer_id: peer_id.clone(),
            site_id: "wide".into(),
            manifest: SiteManifest::new("wide", "Wide", "index", vec![NavItem::new("Home", "/index")]),
            pages: (0..900)
                .map(|i| (format!("p{i}"), SitePage::markdown("Page", "# a page")))
                .collect(),
            assets: Vec::new(),
            content: Vec::new(),
            theme: None,
        };
        emit_owned_sites(dir.path(), std::slice::from_ref(&site), "", Some(&mut root)).unwrap();
        let nodes = root.finish(dir.path()).unwrap().trie_nodes;

        let budget = EnumerationBudget { max_nodes: 32, max_keys: 64 };
        assert!(
            nodes > budget.max_nodes,
            "a {nodes}-node trie fits inside a {}-node budget and cannot exhibit the defect",
            budget.max_nodes
        );

        let pin = PublishLayout::conventional("", &peer_id);
        let kp = entity_crypto::Keypair::from_seed([0x5e; 32]);
        let pin = PinnedPublisher {
            origin: String::new(),
            peer_id,
            pubkey: kp.public_key_bytes().to_vec(),
            key_type: kp.key_type(),
            layout: pin,
        };
        let got = block_on(
            SignedSession::new(pin).enumerate_bounded(&DirSource::new(dir.path()), "sites/", budget),
        )
        .expect("a clean tree enumerates");

        assert!(
            !got.keys.is_empty(),
            "a {nodes}-node trie with 900 keys under `sites/` returned NOTHING at a {}-node \
             budget after walking {} node(s) — the budget was spent on nodes that were never \
             read, and the caller cannot tell this from a publisher who has none",
            budget.max_nodes,
            got.nodes_walked
        );
        // `nodes_walked` must mean *read*, not *touched*: a surface renders it
        // as how much of the tree we saw. Finding 64 keys takes a handful of
        // nodes, so a figure at the cap is the miss-accounting coming back.
        assert!(
            got.nodes_walked < budget.max_nodes,
            "walked {} of a {}-node budget to find {} key(s) — reads should be far under the \
             ceiling once misses stop consuming it",
            got.nodes_walked,
            budget.max_nodes,
            got.keys.len()
        );
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else { return out };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }
}
