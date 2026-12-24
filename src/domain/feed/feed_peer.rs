//! The live leg's source moved to `feed-host::peer` (B-324 slice 4c) and is re-exported here; its
//! live tests stay, because they drive two of this crate's peers.

#[cfg(not(target_arch = "wasm32"))] // its readers here are the native publish path and tests (the page reads the held copy, B-324 4e)
pub use entity_sdk_exchange::tree::PeerTreeSource;

// ---------------------------------------------------------------------------
// The live gates — two real peers, one real connection, no HTTP anywhere.
// ---------------------------------------------------------------------------
//
// These are the only gates in this crate that read a feed the way the operator
// asked about: *"if I connect to a peer, I should be able to do these same
// operations."* Everything else in the feed arc points a directory-backed
// `BinSource` at a temp dir, which is an origin publish with the web server
// left out — a population that cannot contain a permission, a handshake or a
// dispatch.
//
// The harness is `peers::memory_transport_tests::spawn_peer_on_registry`: two
// `Peers` over one in-process `MemoryTransportRegistry`, each running
// `entity_peer::server::run`, with `connect_peer` completing the real
// entity-protocol handshake. No networking, no ports, no browser — and the
// dispatch path under test is the same one a WebRTC data channel uses, because
// nothing below `DispatchHandle` knows which transport it got.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod live_tests {
    use super::*;
    use crate::domain::feed::{
        entry_key, index_head_key, index_page_key, FeedEntry, IndexHead, IndexPage,
    };
    use crate::base::embed::{EmbedData, EmbedNode, EmbedPayload};
    use crate::base::entity_ref::EntityRef;
    use crate::domain::feed::feed_read::{read_feed, Attribution, FeedReadError};
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use crate::adapters::entity::peers::Peers;
    use crate::domain::share::{Audience, Share, ShareTarget};
    use entity_hash::Hash;
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_757_000_000_000;

    fn body(s: &str) -> EmbedNode {
        EmbedNode::new("text/plain", EmbedData::new(EmbedPayload::Inline(s.as_bytes().to_vec()), s))
    }

    /// Write one entry into `peer_id`'s tree at the key the publisher binds it
    /// at — `feed_tree`'s own `seed_entry`, awaited, because this one has to be
    /// durable before another peer dispatches at it.
    async fn seed_entry(peers: &Peers, peer_id: &str, entry: &FeedEntry) -> Hash {
        let e = entry.to_entity().unwrap();
        let hash = e.content_hash;
        peers
            .put_and_wait(peer_id, format!("/{peer_id}/{}", entry_key(&hash)), e, 2_000)
            .await
            .expect("the entry lands in the author's tree");
        hash
    }

    /// Three posts, oldest first, returning their hashes in authored order.
    async fn seed_three_posts(peers: &Peers, pid: &str) -> Vec<Hash> {
        let mut hashes = Vec::new();
        for i in 0..3u64 {
            let entry = FeedEntry::new(pid, NOW + i * 1000, body(&format!("post {i}")));
            hashes.push(seed_entry(peers, pid, &entry).await);
        }
        hashes
    }

    /// Write the §4.2 index the *publisher* would have projected — head plus one
    /// page, newest-first within the page.
    ///
    /// **This is the shape a live tree does NOT have today**, and writing it by
    /// hand here is what separates the two arms: this gate exercises key
    /// resolution, and [`a_peer_whose_tree_holds_only_entries_is_still_readable`]
    /// exercises the enumeration fallback against the tree a real author has.
    async fn seed_index(peers: &Peers, pid: &str, hashes: &[Hash]) {
        let mut refs: Vec<EntityRef> = hashes.iter().map(|h| EntityRef::pin(pid, *h)).collect();
        refs.reverse(); // §4.5 — newest first WITHIN the page.
        let page = IndexPage::new(0, refs, NOW + 2000).to_entity().unwrap();
        peers
            .put_and_wait(pid, format!("/{pid}/{}", index_page_key(0)), page, 2_000)
            .await
            .expect("page 0 lands");
        let head = IndexHead::new(0, NOW + 2000).to_entity().unwrap();
        peers
            .put_and_wait(pid, format!("/{pid}/{}", index_head_key()), head, 2_000)
            .await
            .expect("the head lands");
    }

    /// Author the policy entry that grants `reader` `owner`'s feed subtree —
    /// **through the product mechanism, not a hand-rolled `GrantEntry`.**
    ///
    /// A `ShareTarget::Prefix` share over `/{owner}/app/feed/` is exactly the
    /// authorization a live feed read will need. Hand-writing the grant here
    /// would prove the reader works against a grant nothing in the product
    /// produces.
    ///
    /// ⭐⭐ **IT IS NOW THE THING THAT MAKES THE READ WORK** — the cutover this
    /// function's own doc comment was written in anticipation of has happened.
    ///
    /// `entity-core-rust` `a46471c` (**`I-1`**, their
    /// `ROUTING-2026-11-07-b`) removed `debug_open_grants: true` from all four
    /// `PeerManager` constructors: *"Core §4.4 makes a debug posture the
    /// operator's choice, never an SDK default."* A connected peer now gets
    /// `default_connection_grants` and nothing else.
    ///
    /// **So the sentence that used to be here — *"it does not authorize
    /// anything, and no gate in this module may claim it does"* — is retired.**
    /// Every live read in this module is authorized by this call, and deleting
    /// it turns the read gates red. That is the inversion their packet
    /// predicted, and it was predicted from *this module's own doc comment*
    /// rather than measured, which is why both directions are now gated:
    /// [`a_connected_peer_reads_a_feed_over_the_live_transport`] is the positive
    /// arm and [`a_path_nothing_shared_is_refused_not_reported_absent`] is the
    /// negative one.
    ///
    /// ⚠ **The ordering is load-bearing and always was:**
    /// `assemble_inbound_grants` unions the matched policy entry **at
    /// authenticate time**, so this MUST be called before the handshake. A
    /// policy authored after the dial does not reach an already-open
    /// connection — which under the old posture was an invisible
    /// no-consequence and is now the difference between a 200 and a 403.
    async fn share_feed_with(peers: &Peers, owner: &str, reader: &str) {
        let share = Share {
            title: "my feed".into(),
            target: ShareTarget::Prefix(format!("/{owner}/app/feed/")),
            // One named peer — an `app/share/record`, not a publication. The
            // reader is granted by name, so the policy key this authors is the
            // reader's peer id and nothing is written under `default`. That
            // keeps `SHARE-10` out of the gate: authoring a `default` entry
            // where a deployment had none converts *no request-time ceiling*
            // into *this request-time ceiling*, which is a side effect a test
            // has no business having.
            audience: Audience::peer(reader.to_string(), NOW),
            note: None,
            created_at: NOW,
            size: None,
            from: owner.to_string(),
            unsettled: false,
            settled_at: None,
        };
        for (key, grants) in crate::domain::share::policy_entries(&[share], owner, &[]) {
            let params = crate::domain::share::build_configure_params(&key, &grants)
                .expect("the configure params encode");
            let result = peers
                .execute(
                    owner,
                    "system/capability".to_string(),
                    "configure".to_string(),
                    params,
                    Default::default(),
                )
                .await
                .expect("configure dispatches");
            assert!(result.status < 300, "policy write refused: {}", result.status);
        }
    }

    /// Stand up author + reader, seed the author, optionally share, connect.
    ///
    /// ⚠ **`share` is authored BEFORE the dial, and that is not a style
    /// choice** — see [`share_feed_with`]. Since `I-1` a reader that handshakes
    /// first and is granted second reads 403 until it re-handshakes, so a
    /// helper that shared after connecting would produce a red nobody could
    /// attribute.
    async fn two_peers(
        index: bool,
        share: bool,
    ) -> (Peers, String, Peers, String, Vec<Hash>, Vec<tokio::task::JoinHandle<()>>) {
        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let hashes = seed_three_posts(&author, &pid_author).await;
        if index {
            seed_index(&author, &pid_author, &hashes).await;
        }
        if share {
            share_feed_with(&author, &pid_author, &pid_reader).await;
        }
        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_author}"));
        let remote = tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        assert_eq!(remote, pid_author);

        (author, pid_author, reader, pid_reader, hashes, vec![h_a, h_b])
    }

    /// ⭐⭐⭐ **`B-110` — THE PRODUCT'S OWN ACT AUTHORIZES THE READ, AND THIS IS
    /// THE GATE THAT SAYS SO.**
    ///
    /// Every other gate in this module shares through [`share_feed_with`], whose
    /// own note admits what it costs: *"hand-writing the grant here would prove
    /// the reader works against a grant nothing in the product produces."* It
    /// authors a per-peer `Share` by hand and calls `configure` itself. So until
    /// now the population was *the reader works, given a grant* — and the thing
    /// `B-110` was about is that **no product act authored one**, so a peer
    /// following another peer's feed got 403.
    ///
    /// This gate removes both hands from the wheel:
    ///
    /// 1. **The share is the product's** — `feed_disclosure::apply_default`, the
    ///    function the composer calls on a post, which publishes
    ///    `Share::feed` (`Audience::Public`, the operator's ruling).
    /// 2. **The policy write is the product's** — `share::ShareSync`, the
    ///    app-lifetime reconcile `app.rs` runs every frame. Nothing here builds
    ///    a `GrantEntry` or calls `configure`.
    ///
    /// ⚠ **Two passes, and the second is not belt-and-braces** — `sync_awaited`'s
    /// own note: a pass immediately after a write can see a clean watch and
    /// write nothing, on *both* arms, because the subscription notification that
    /// marks it dirty is delivered by the engine's broadcast loop. A gate that
    /// ran one pass would be measuring that lateness, not the grant.
    ///
    /// ⚠⚠ **The share is authored BEFORE the dial**, as everywhere in this
    /// module: `assemble_inbound_grants` unions the matched policy entry at
    /// **authenticate** time, so a reader that handshakes first and is granted
    /// second reads 403 until it re-handshakes (`B-104`).
    ///
    /// **Falsify** by not calling `apply_default`: the read reds with
    /// `NotShared`, which is what makes the product's act part of this gate's
    /// population rather than scenery.
    #[tokio::test]
    async fn the_products_own_feed_share_authorizes_a_strangers_live_read() {
        use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;

        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let hashes = seed_three_posts(&author, &pid_author).await;
        seed_index(&author, &pid_author, &hashes).await;

        // ⭐ The product's act — what the composer runs on the first post.
        let writer = author.dispatch_handle(&pid_author).expect("the author can write");
        assert!(
            crate::domain::feed::feed_disclosure::apply_default(&author, &writer, &pid_author, NOW),
            "the disclosure default did not run"
        );
        assert!(crate::domain::feed::feed_disclosure::is_public(&author, &pid_author), "the feed is not public");

        // ⭐ The product's reconcile — the same `ShareSync` the frame loop holds.
        let mut sync = crate::domain::share::ShareSync::new(&author, &pid_author);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..4 {
            wrote.extend(sync.sync_awaited(&author).await.wrote);
            if !wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(!wrote.is_empty(), "the reconcile authored no policy entry at all");
        for (key, status) in &wrote {
            assert!(*status < 300, "the policy write for {key} was refused: {status}");
        }

        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_author}"));
        let remote = tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        assert_eq!(remote, pid_author);

        let dispatch = reader.dispatch_handle(&pid_reader).expect("the reader has a handle");
        let src = PeerTreeSource::new(dispatch, &pid_author);
        let read = read_feed(&src, &pid_author, 10)
            .await
            .expect("a stranger reads a public feed — this is what B-110 is");
        assert_eq!(read.len(), 3, "all three posts came back through the product's own grant");
        assert_eq!(
            read.iter().map(|r| r.hash).collect::<Vec<_>>(),
            hashes.iter().rev().copied().collect::<Vec<_>>(),
            "newest first, as published"
        );

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⭐⭐ **A stranger's live read of a public feed is ATTRIBUTED — `FEED-R2`
    /// over the product's own share** (`e2e-webrtc-feed`'s red, reduced).
    ///
    /// The posts are signed as the composer signs them (`plan_add_entry`, the
    /// author's own keypair), the share and its policy are the product's
    /// (`apply_default`, `ShareSync`), and the read is the Feed window's. Every
    /// entry must come back `Signed`: the signature sits at
    /// `/{author}/system/signature/{hex}`, outside the feed prefix, so a share
    /// that grants only the prefix serves the posts and refuses their
    /// signatures — and `FEED-R4` then shows every post as by nobody.
    #[tokio::test]
    async fn a_strangers_live_read_of_a_public_feed_is_attributed() {
        use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;

        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let keypair = crate::adapters::entity::peers::memory_transport_tests::keypair_of(&author, &pid_author);
        let mut hashes = Vec::new();
        for i in 0..3u64 {
            let entry = FeedEntry::new(pid_author.clone(), NOW + i * 1000, body(&format!("post {i}")));
            let minted = crate::domain::feed::feed_compose::plan_add_entry(&keypair, &entry).expect("minted");
            for (key, entity) in minted.plan.writes {
                author
                    .put_and_wait(&pid_author, format!("/{pid_author}/{key}"), entity, 2_000)
                    .await
                    .expect("the composer's write lands");
            }
            hashes.push(minted.hash);
        }
        seed_index(&author, &pid_author, &hashes).await;

        let writer = author.dispatch_handle(&pid_author).expect("the author can write");
        assert!(crate::domain::feed::feed_disclosure::apply_default(&author, &writer, &pid_author, NOW));
        let mut sync = crate::domain::share::ShareSync::new(&author, &pid_author);
        let mut wrote = 0;
        for _ in 0..4 {
            wrote += sync.sync_awaited(&author).await.wrote.len();
            if wrote > 0 {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(wrote > 0, "the reconcile authored no policy entry");

        let local = PeerTreeSource::new(author.dispatch_handle(&pid_author).unwrap(), &pid_author);
        let own = read_feed(&local, &pid_author, 10).await.expect("the author reads its own feed");
        assert!(
            own.iter().all(|r| matches!(r.attribution, Attribution::Signed)),
            "premise: the author's own read is signed — else this measures the composer: {:?}",
            own.iter().map(|r| &r.attribution).collect::<Vec<_>>()
        );

        tokio::time::timeout(Duration::from_secs(2), reader.connect_peer(&pid_reader, format!("memory://{pid_author}")))
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let src = PeerTreeSource::new(reader.dispatch_handle(&pid_reader).unwrap(), &pid_author);
        let read = read_feed(&src, &pid_author, 10).await.expect("a stranger reads a public feed");
        assert_eq!(read.len(), 3);
        for row in &read {
            assert!(
                matches!(row.attribution, Attribution::Signed),
                "FEED-R2: the stranger holds the author's signature: {:?}",
                row.attribution
            );
        }

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⭐ **Meet first, post second — the order a person does it in** (B-132).
    ///
    /// The reader connects BEFORE the author's first post, so the handshake's
    /// grant predates `feed_disclosure::apply_default`'s share. A plain source
    /// is refused `NotShared` — the browser's *"this peer has not shared … with
    /// you"* — and a source holding one renew reads all three posts. Every other
    /// gate here authored the share before the dial, which is why none saw it.
    ///
    /// **The first half is the falsifier:** the handshake's grant must still refuse the feed's
    /// head (a raw read); since `B-421` the plain source renews on it and reads all three.
    #[tokio::test]
    async fn a_feed_shared_after_connecting_is_read_after_one_renew() {
        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // ⭐ Connect FIRST.
        let connect = reader.connect_peer(&pid_reader, format!("memory://{pid_author}"));
        tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");

        // Then the author posts — the product's share and the product's reconcile.
        let hashes = seed_three_posts(&author, &pid_author).await;
        seed_index(&author, &pid_author, &hashes).await;
        let writer = author.dispatch_handle(&pid_author).expect("the author can write");
        assert!(crate::domain::feed::feed_disclosure::apply_default(&author, &writer, &pid_author, NOW));
        let mut sync = crate::domain::share::ShareSync::new(&author, &pid_author);
        let mut wrote: Vec<(String, u32)> = Vec::new();
        for _ in 0..4 {
            wrote.extend(sync.sync_awaited(&author).await.wrote);
            if !wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(!wrote.is_empty(), "the reconcile authored no policy entry at all");

        let dispatch = reader.dispatch_handle(&pid_reader).expect("the reader has a handle");
        let head = format!("/{pid_author}/{}", crate::domain::feed::index_head_key());
        let stale = crate::adapters::entity::peers::memory_transport_tests::refused_on_the_held_grant(&reader, &pid_reader, &pid_author, &head);
        assert!(stale.await, "the handshake's grant already covers the feed: this no longer measures a late grant");
        let plain = read_feed(&PeerTreeSource::new(dispatch.clone(), &pid_author), &pid_author, 10).await;
        assert_eq!(plain.expect("B-421: the plain source renews and reads").len(), 3, "all three posts, plain");

        let src = PeerTreeSource::with_renew(dispatch, &pid_author, reader.renew_peer(&pid_reader, &pid_author));
        let read = read_feed(&src, &pid_author, 10)
            .await
            .expect("one renew picks up the share authored after the handshake");
        assert_eq!(read.len(), 3, "all three posts came back after the renew");

        for h in [h_a, h_b] {
            h.abort();
        }
    }

    /// ⭐ **THE GATE THE OPERATOR ASKED FOR.** A peer I am connected to serves
    /// me their feed, over the live transport, with no origin and no web server
    /// in the picture — and `read_feed` is the *same function* the published
    /// path calls, with only the source swapped.
    ///
    /// ⭐⭐ **It SHARES, and since `I-1` the share is what makes it pass.** The
    /// sentence that used to be here said the opposite — *"it shares nothing,
    /// on purpose… calling `share_feed_with` would be dishonest"* — and it was
    /// right for the posture it was written under: with `debug_open_grants` the
    /// read succeeded either way, so sharing first would have read as *"the
    /// grant is what made this work"* while measuring nothing of the kind.
    ///
    /// **That is no longer true.** `entity-core-rust` `a46471c` removed the SDK
    /// default, so this gate now covers the transport, the walk **and** the
    /// authorization — and the three are separable because
    /// [`a_path_nothing_shared_is_refused_not_reported_absent`] holds the
    /// negative arm on a path no share covers. ⚠ **Falsify by passing `false`
    /// for `share`:** the read reds with `NotShared`, which is the measurement
    /// that makes the grant part of this gate's population rather than
    /// scenery.
    #[tokio::test]
    async fn a_connected_peer_reads_a_feed_over_the_live_transport() {
        let (_author, pid_author, reader, pid_reader, hashes, handles) =
            two_peers(true, true).await;

        let dispatch = reader.dispatch_handle(&pid_reader).expect("the reader has a handle");
        let src = PeerTreeSource::new(dispatch, &pid_author);
        let read = read_feed(&src, &pid_author, 10).await.expect("the feed reads over the link");

        assert_eq!(read.len(), 3, "all three posts came back over the connection");
        // §4.5 — newest first. The authored order is `hashes` oldest-first.
        assert_eq!(
            read.iter().map(|r| r.hash).collect::<Vec<_>>(),
            hashes.iter().rev().copied().collect::<Vec<_>>(),
            "newest first, as published"
        );

        // **Attribution ran, and it told the truth.** These entries carry no
        // `FEED-R2` signature (nothing signed them — this fixture writes the
        // tree, not a publish), so the honest verdict is *we hold no
        // signature*, never *attributed*. A live read must not become an
        // attribution shortcut just because the bytes arrived over an
        // authenticated connection: the connection says who sent them, the
        // signature says who wrote them, and those are different claims.
        for row in &read {
            assert!(
                matches!(row.attribution, Attribution::Unattributed(_)),
                "an unsigned entry must not read as attributed just because the \
                 transport was authenticated: {:?}",
                row.attribution
            );
        }

        for h in handles {
            h.abort();
        }
    }

    /// Every `resources.include` pattern in an echoed `capability:configure`
    /// result, in order. Walks the map rather than matching on the wire bytes —
    /// see the caller for why a substring check is not good enough here.
    fn find_resource_patterns(v: &ciborium::Value) -> Vec<String> {
        fn key<'a>(m: &'a [(ciborium::Value, ciborium::Value)], k: &str) -> Option<&'a ciborium::Value> {
            m.iter().find(|(kk, _)| kk.as_text() == Some(k)).map(|(_, vv)| vv)
        }
        let Some(map) = v.as_map() else { return Vec::new() };
        let Some(grants) = key(map, "grants").and_then(|g| g.as_array()) else { return Vec::new() };
        let mut out = Vec::new();
        for g in grants {
            let Some(gm) = g.as_map() else { continue };
            let Some(res) = key(gm, "resources").and_then(|r| r.as_map()) else { continue };
            let Some(inc) = key(res, "include").and_then(|i| i.as_array()) else { continue };
            out.extend(inc.iter().filter_map(|p| p.as_text().map(str::to_string)));
        }
        out
    }

    /// ⭐ **Arch's §6 experiment, run — a grant over ANOTHER peer's namespace is
    /// accepted, and its peer-relative sibling is accepted too.**
    ///
    /// `ROUTING-2026-09-17-a` §1.3 settles `entity-workbench-go`'s report that
    /// B's grant to C naming a signature path *"canonicalizes peer-locally to
    /// B's own namespace"*: it does, correctly, because a bare pattern **is**
    /// peer-relative — and `ENTITY-CORE-PROTOCOL` §5.2's table says the
    /// universal form is the same pattern with a leading `/`. Arch asked both
    /// seats to confirm a conformant peer accepts it, naming it *"the one
    /// falsifier we could not run ourselves, because we do not run code"*.
    ///
    /// **It is accepted — five patterns, all 200, and each stored VERBATIM.**
    /// `/{A}/system/signature/*` (a third peer's segment, not the granter's),
    /// `/*/system/signature/*` (every author), the peer-relative sibling, a
    /// foreign prefix, and the granter's own. Nothing is rewritten on the way
    /// in, which is the half worth having: canonicalization happens at **check**
    /// time, exactly as §1.3 reads it, so a stored grant means what it says.
    ///
    /// ⛔ **What this does NOT establish, and the bound is the whole value of
    /// running it.** Acceptance is *the pattern is expressible and storable*,
    /// never *a read under it resolves* — **because this test never issues a
    /// read.** It calls `configure` and checks what was stored; resolution is a
    /// different mechanism and nothing here exercises it. The peer-relative arm
    /// is carried beside it precisely so nobody reads the 2xx as discrimination:
    /// **both** spellings configure, and what separates them is resolution.
    ///
    /// ⚠ **The bound is unchanged; the REASON recorded for it was retired.** It
    /// used to read *"enforcement here is `debug_open_grants: true`, so no read
    /// can distinguish a grant that covers it from one that does not"* — and
    /// since `I-1` these peers enforce, so a read **would** now discriminate.
    /// That makes a resolution arm newly *possible* rather than newly needed:
    /// it belongs in a test that dispatches, not in this one (`AP89` — the
    /// sentence goes when the posture does).
    ///
    /// ⚠⚠ **THE FIRST RUN CAME BACK 400 AND THE REFUSAL WAS THE RIG'S.**
    /// `peer_pattern` was a hand-typed `"2KSOMEREADER"`, and `configure`
    /// validates it — *"must be the literal `default`, a §3.5 invariant-pointer
    /// peer hash, or a Base58 PeerID"* — so every arm was refused for a reason
    /// that had nothing to do with the resource under test. One arm alone would
    /// have been reported to arch as **"§1.3 is wrong, a conformant peer
    /// refuses a foreign-namespace grant"**, into an open ruling, on a
    /// measurement of my own typo. What caught it was running the controls in
    /// the same loop: *the granter's own namespace* and *an ordinary feed
    /// prefix* are patterns the shipped `share_feed_with` authors every day, and
    /// they failed **identically**. ⇒ **when a probe refuses, put a pattern you
    /// already know is accepted through the same call before you believe the
    /// refusal is about your subject.** They are still in the loop.
    ///
    /// ⭐ **And it found an asymmetry nobody asked about: `peer_pattern` is
    /// validated and the resource pattern is not.** `/2KTHIRDPARTYAUTHOR/…` is
    /// not a peer id at all and is stored without complaint. That is defensible
    /// — a resource pattern is a pattern, and `/*/…` has to be legal — but it
    /// means a mistyped author in a grant is accepted and then matches nothing,
    /// which is the *correct, complete, empty answer* shape: no error anywhere,
    /// at either end. Routed rather than worked around.
    #[tokio::test]
    async fn a_grant_over_another_peers_namespace_is_accepted_by_configure() {
        use entity_capability::{GrantEntry, IdScope, PathScope};

        let registry = MemoryTransportRegistry::new();
        let (granter, pid_granter, h) = spawn_peer_on_registry(registry.clone());
        let (_reader, pid_reader, h2) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // Some third peer, neither the granter nor the grantee. Deliberately a
        // literal: what is under test is the SHAPE of the pattern, and a real
        // peer id would invite the reading that acceptance depended on the peer
        // existing. It does not — a grant is a pattern, not a resolution.
        let author = "2KTHIRDPARTYAUTHOR";

        for pattern in [
            // THE SUBJECT — §5.2's universal form over a third peer's segment.
            format!("/{author}/system/signature/*"),
            // Its peer-relative sibling, which is what `entity-workbench-go`
            // reported canonicalizing locally. Also accepted; see the doc.
            "system/signature/*".to_string(),
            // Every author at once — the wider row in §1.3's table.
            "/*/system/signature/*".to_string(),
            // CONTROLS. Both are patterns the shipped `share_feed_with` writes,
            // so a run in which these are refused is a run measuring the rig.
            // Keeping them in the loop is what caught the `peer_pattern` typo.
            format!("/{pid_granter}/system/signature/*"),
            format!("/{author}/app/feed/"),
        ] {
            let grants = vec![GrantEntry {
                readable: true,
                handlers: PathScope::new(vec!["system/tree".to_string()]),
                resources: PathScope::new(vec![pattern.clone()]),
                operations: IdScope::new(vec!["get".to_string()]),
                peers: None,
                constraints: None,
                allowances: None,
            }];
            let params = crate::domain::share::build_configure_params(&pid_reader, &grants)
                .expect("the configure params encode");
            let result = granter
                .execute(
                    &pid_granter,
                    "system/capability".to_string(),
                    "configure".to_string(),
                    params,
                    Default::default(),
                )
                .await
                .expect("configure dispatches");
            assert!(
                result.status < 300,
                "a conformant peer refused the grant pattern {pattern:?} \
                 (status {}) — arch's §1.3 rests on this being accepted",
                result.status
            );

            // …and it is stored VERBATIM. The echoed entry is decoded rather
            // than substring-matched: the peer-relative arm is a suffix of the
            // universal one, so `contains` would pass for that arm even if the
            // pattern had been rewritten under the granter — which is the one
            // rewrite `entity-workbench-go` reported and the one this is here
            // to look for.
            let echoed: ciborium::Value = ciborium::from_reader(result.result.data.as_slice())
                .expect("the echoed policy entry decodes");
            let resources = find_resource_patterns(&echoed);
            assert_eq!(
                resources,
                vec![pattern.clone()],
                "the pattern was rewritten on the way in: {pattern:?} -> {resources:?}"
            );
        }

        h.abort();
        h2.abort();
    }

    /// The share half, asserted for **what it establishes and nothing more**:
    /// the policy entry an author would write to share their feed with one named
    /// reader is accepted by `system/capability:configure`.
    ///
    /// It is **not** evidence the read is authorized — nothing is, today. This
    /// is the piece that becomes load-bearing at cutover, and gating it now is
    /// what stops it rotting in the meantime: a `GrantEntry` shape that stopped
    /// encoding, or a `policy_entries` that stopped producing a key for a named
    /// audience, would be found here rather than on the day enforcement flips.
    #[tokio::test]
    async fn the_feed_share_policy_is_authored_even_though_nothing_enforces_it_yet() {
        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (_reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        // Panics inside on a non-2xx, which is the assertion.
        share_feed_with(&author, &pid_author, &pid_reader).await;

        h_a.abort();
        h_b.abort();
    }

    /// ⭐⭐ **THE TRIPWIRE FIRED, AND THIS IS IT INVERTED — not deleted.**
    ///
    /// Until `entity-core-rust` `a46471c` this test was named
    /// `the_live_read_needs_no_grant_today` and asserted `Ok(Some(_))`: a
    /// connected peer could read a path in our tree that **nothing had shared
    /// with them and no grant covered**, because
    /// `PeerManager::with_keypair_and_optional_connector` overrode
    /// `PeerConfig::default()` with `debug_open_grants: true`. Its doc comment
    /// said *"when enforcement flips, this test goes RED, and that is the
    /// design… do not 'fix' it by deleting it — invert it."*
    ///
    /// **It flipped** (`I-1`, their `ROUTING-2026-11-07-b`: *"Core §4.4 makes a
    /// debug posture the operator's choice, never an SDK default"*), it went
    /// red, and this is the inversion. ⭐ **It cost one line of code and the
    /// whole value was in the doc comment** — the gate did not tell us what
    /// broke, it told us what to do about it, from a session that had not
    /// happened yet.
    ///
    /// **What it now establishes:** `RemoteReadError::NotShared` is reachable,
    /// and a 403 arrives as a **refusal** rather than as `Ok(None)`. That
    /// second half is the one `remote_read`'s own module table calls *"the
    /// defect this table exists to refuse"* (`AP54`'s shape): a reader told
    /// *"this publisher has posted nothing"* about a publisher who has posted
    /// plenty goes and looks at the publisher, which is the one place the
    /// problem is not. Until now that mapping was **unreachable code**, and an
    /// unreachable arm is an untested arm.
    ///
    /// **The path is deliberately not a feed path.** `app/secret/` is not
    /// something any share, any grant or any convention makes readable, so the
    /// refusal cannot be an artefact of the feed subtree's own authorization —
    /// it isolates the posture from the feature, in both directions.
    #[tokio::test]
    async fn a_path_nothing_shared_is_refused_not_reported_absent() {
        // No share — that is the subject.
        let (author, pid_author, reader, pid_reader, _hashes, handles) =
            two_peers(false, false).await;

        let private = entity_entity::Entity::new(
            "app/probe/private",
            entity_ecf::to_ecf(&entity_ecf::Value::Null),
        )
        .unwrap();
        let path = format!("/{pid_author}/app/secret/not-shared-with-anybody");
        author
            .put_and_wait(&pid_author, path.clone(), private, 2_000)
            .await
            .expect("the private entity lands");

        let dispatch = reader.dispatch_handle(&pid_reader).expect("the reader has a handle");
        let seen = crate::adapters::entity::remote_read::read_entity_at(&dispatch, &pid_author, &path).await;

        // ⛔ Asserted on `kind()`, not on the sentence: the sentence is
        // user-facing prose a translator may move, and the whole point of
        // `RemoteReadError::kind` is that a gate can name the outcome without
        // pinning the copy.
        match &seen {
            Err(e) => assert_eq!(
                e.kind(),
                "not-shared",
                "an ungranted app-tier path must refuse as `not-shared`. `faulted` means the \
                 status was not 403 and the mapping needs re-reading; `unreachable` means the \
                 dispatch never landed and this measured the transport, not the posture. \
                 Got: {e}"
            ),
            // ⛔⛔ The two wrong answers, named apart, because they fail for
            // opposite reasons and a single `assert!(matches!(…))` would blur
            // them into one red.
            Ok(Some(_)) => panic!(
                "a connected peer read a path nothing shared with it. EITHER the open posture \
                 is back — check `PeerConfig` at every `PeerManager` constructor and at \
                 `spawn_peer_on_registry` — OR something now grants `app/secret/*`, which \
                 nothing may"
            ),
            Ok(None) => panic!(
                "a 403 arrived as `Ok(None)` — *they have not shared it* folded into *they \
                 have nothing*. This is `remote_read`'s AP54 case and it is now reachable \
                 code: re-read `classify` and keep 403 on the refusal arm"
            ),
        }

        for h in handles {
            h.abort();
        }
    }

    /// ⭐ **THE SHAPE A REAL AUTHOR'S TREE ACTUALLY HAS** — entries and no index,
    /// because the index is a publish artifact (`index_head_path` is referenced
    /// by nothing in this crate but its own unit test).
    ///
    /// This is §4.3 rule 6's fallback — *"a reader that cannot fetch \[the
    /// index] falls back to enumerating the prefix — slower, same answer"* — and
    /// it is the arm that makes this module usable against a peer rather than
    /// against a fixture. Without it the live reader asks a peer with three
    /// posts for `app/feed/index`, gets a 404, and reports that they have no
    /// feed.
    ///
    /// **Falsify by deleting `TreeSource::list`'s override on
    /// [`PeerTreeSource`]** — the default returns `Ok(None)` (*this source
    /// cannot enumerate*) and the read reds with `NoIndex`, which is exactly the
    /// production symptom.
    #[tokio::test]
    async fn a_peer_whose_tree_holds_only_entries_is_still_readable() {
        // Shared: since `I-1` the enumeration fallback is a *listing* of the
        // author's feed prefix, which is as authorized as a read of it.
        let (_author, pid_author, reader, pid_reader, hashes, handles) =
            two_peers(false, true).await;

        let dispatch = reader.dispatch_handle(&pid_reader).expect("the reader has a handle");
        let src = PeerTreeSource::new(dispatch, &pid_author);
        let read = read_feed(&src, &pid_author, 10)
            .await
            .expect("a tree with entries and no index is still a feed");

        assert_eq!(read.len(), 3, "every entry under the prefix came back");
        // **Reconstructed, not authored** — the index is what carries §4.5's
        // order and there is none, so this is `feed_tree::sort_key`'s
        // `(created_at, content_hash)` reversed. It agrees with the authored
        // order here because these posts were authored in clock order, which is
        // the ordinary case and not a guarantee; the module doc states the
        // bound.
        assert_eq!(
            read.iter().map(|r| r.hash).collect::<Vec<_>>(),
            hashes.iter().rev().copied().collect::<Vec<_>>(),
            "newest first by the reconstructed total order"
        );

        for h in handles {
            h.abort();
        }
    }

    /// ⭐ **`B-364`, the live half: a long post read over a live link is its body, not its title.**
    /// EMBED §3 sends every post over 16 KiB to the pointer arm, so the entry names a blob and
    /// carries no bytes. The reader asks its source for the blob's closure
    /// (`TreeSource::blob_closure`), and before `B-364` the live source answered *cannot*: the Feed
    /// window drew the authored fallback, held or not. The share and its policy are the product's
    /// (`apply_default`, `ShareSync`), as in [`a_strangers_live_read_of_a_public_feed_is_attributed`].
    ///
    /// **Falsify by dropping `.reading_bytes_through`** (the source answers *cannot*), or by not
    /// installing `app/feed` on the author (the read is refused and answers *failed*).
    #[tokio::test]
    async fn a_long_post_read_live_is_its_body_not_its_title() {
        use crate::domain::feed::feed_body::BodyBlob;
        let registry = MemoryTransportRegistry::new();
        let (author, pid_author, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;

        let mut long = String::from("# The long one\n\n");
        long.push_str(&"read over the link\n".repeat(1500));
        assert!(long.len() > crate::base::embed::INLINE_PAYLOAD_MAX, "the control: over the inline ceiling");
        let scratch: std::sync::Arc<dyn entity_store::ContentStore> = std::sync::Arc::new(entity_store::MemoryContentStore::new());
        let staged = crate::adapters::storage::asset_store::stage("text/plain", long.into_bytes(), &scratch).unwrap();
        let pointer = staged.asset.pointer().expect("oversized bytes take the pointer arm");
        for e in &staged.content {
            author.seed_content_kept(&pid_author, e.clone()).await.expect("the author holds its post's bytes");
        }
        let node = EmbedNode::new("text/plain", EmbedData::new(EmbedPayload::Pointer(pointer), "FALLBACK-ONLY-SENTINEL"));
        let hashes = vec![
            seed_entry(&author, &pid_author, &FeedEntry::new(pid_author.clone(), NOW, body("short"))).await,
            seed_entry(&author, &pid_author, &FeedEntry::new(pid_author.clone(), NOW + 1000, node)).await,
        ];
        seed_index(&author, &pid_author, &hashes).await;

        let writer = author.dispatch_handle(&pid_author).expect("the author can write");
        assert!(crate::domain::feed::feed_disclosure::apply_default(&author, &writer, &pid_author, NOW));
        let mut sync = crate::domain::share::ShareSync::new(&author, &pid_author);
        let mut wrote = 0;
        for _ in 0..4 {
            wrote += sync.sync_awaited(&author).await.wrote.len();
            if wrote > 0 {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(wrote > 0, "the reconcile authored no policy entry");

        tokio::time::timeout(Duration::from_secs(2), reader.connect_peer(&pid_reader, format!("memory://{pid_author}")))
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        let dispatch = reader.dispatch_handle(&pid_reader).unwrap();
        let src = PeerTreeSource::new(dispatch.clone(), &pid_author).reading_bytes_through(entity_sdk_feed_handler::PATTERN);
        let read = read_feed(&src, &pid_author, 10).await.expect("a stranger reads a public feed");
        assert_eq!(read.len(), 2);
        let row = read.iter().find(|r| r.hash == hashes[1]).expect("the long post came back");
        let BodyBlob::Resolved(bytes) = &row.body_blob else {
            panic!(
                "the long post read live is not its body: {:?} (reader holds the blob: {:?})",
                row.body_blob,
                dispatch.content_held(&pointer).await
            );
        };
        assert!(String::from_utf8_lossy(bytes).contains("read over the link"), "the body is what a person reads");
        assert!(
            row.obtained.body.iter().any(|e| e.content_hash == pointer),
            "the closure is carried as served, so a pass can keep it (B-338)"
        );
        // CONTENT §4.4 step 1: asked through a post that does not name it, the same blob is not
        // served, and the answer is the one a blob not held gets.
        let short = format!("/{pid_author}/app/feed/entries/{}", hashes[0].to_hex());
        let through_the_wrong_post = entity_sdk_content_handler::client::closure_through(
            &dispatch,
            &pid_author,
            entity_sdk_feed_handler::PATTERN,
            &short,
            &pointer,
        )
        .await;
        assert_eq!(
            through_the_wrong_post,
            Err(entity_sdk_content_handler::client::ClosureMiss::NotServed),
            "a post served a blob it does not name"
        );
        // ...and with no entry at the path, `404 not_found`, as a tree `get` answers it (arch
        // BR-12b-2, FEED P-1). The caller may read the path, so the `404` discloses nothing.
        let nothing_there = format!("/{pid_author}/app/feed/entries/{}", "00".repeat(33));
        let no_post = entity_sdk_content_handler::client::closure_through(
            &dispatch,
            &pid_author,
            entity_sdk_feed_handler::PATTERN,
            &nothing_there,
            &pointer,
        )
        .await;
        assert!(
            matches!(&no_post, Err(entity_sdk_content_handler::client::ClosureMiss::Refused { status: 404, detail }) if detail.starts_with("not_found")),
            "no post at the path: {no_post:?}"
        );

        for h in [h_a, h_b] {
            h.abort();
        }
    }
}
