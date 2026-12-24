//! ⭐⭐ **B-324 slice 4d, end to end: a feed made current through the one entry point and held in the
//! tree** (`feed-host::current`, `DESIGN-2026-12-07-g` §13).
//!
//! Nothing here is a double for the part under test: a real projector publishes and signs the
//! author's feed on disk, the published leg reads it through the signed root, and a real peer holds
//! what it read. Each gate is one claim the design makes, falsified where it can be.

use std::cell::Cell;
use std::pin::Pin;
use std::rc::Rc;

use entity_sdk_feed::current::{ensure_feed_current, held_feed_path, read_held, Legs, PassOutcome, PassReport, PublishedLeg};
use entity_sdk_published::http::{BinSource, Freshness, PollError};
use entity_sdk::exchange::{Intent, Trigger, Unlimited};

use crate::adapters::entity::peers::Peers;
use crate::domain::feed::feed_publish::tests::{published_origin, republish, Origin};
use crate::domain::feed::feed_read::block_on;

/// The fixture origin, counting what it is asked: a timer pass must ask nothing.
struct Counting {
    inner: Origin,
    asked: Rc<Cell<usize>>,
}

impl BinSource for Counting {
    fn get(&self, url: String, freshness: Freshness) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
        self.asked.set(self.asked.get() + 1);
        self.inner.get(url, freshness)
    }
}

fn published(dir: &std::path::Path, author: &str) -> Legs<Origin> {
    Legs { live: None, published: Some(PublishedLeg::new("", author, Rc::new(Origin(dir.into())))), mirrors: Vec::new() }
}

fn pass<B: BinSource + 'static>(peers: &Peers, author: &str, legs: Legs<B>, trigger: Trigger) -> PassReport {
    let dispatch = peers.dispatch_handle(peers.primary_peer_id()).expect("a direct peer dispatches");
    block_on(ensure_feed_current(&dispatch, author, legs, &Intent::None, trigger, &Unlimited, 1_000.0))
}

fn held_count(port: &dyn entity_sdk_port::port::HostPeer, author: &str) -> usize {
    read_held(port, author).entries.len()
}

/// ⭐ **`B-338`: a held long post reads back AS ITS BODY with its origin gone.** EMBED §3 sends every
/// post over 16 KiB to the pointer arm, so its bytes are a blob and chunks, not part of the entry.
/// The pass keeps the closure the published leg served, by hash, and `read_held` reassembles it from
/// this peer's own store. Before `B-338` the closure was dropped after the read and `HeldSource` could
/// not resolve a blob, so the Feed window drew the post's title (`B-350`'s published-feed red).
/// Falsify: drop `hold_body`'s call in `hold` (the body reads as `SourceCannot`).
#[test]
fn a_held_long_post_reads_back_as_its_body_with_its_origin_gone() {
    use crate::domain::feed::feed_body::{decide_with, BodyBlob, BodyRender};
    use crate::domain::feed::feed_publish::tests::published_origin_with_a_long_post;
    let (dir, author, text) = published_origin_with_a_long_post();
    let peers = Peers::new_direct();

    let report = pass(&peers, &author, published(dir.path(), &author), Trigger::Need);
    assert_eq!(report.outcome, PassOutcome::Updated, "{report:?}");
    drop(dir); // the origin is gone

    let held = read_held(&peers.folder_peer(peers.primary_peer_id()), &author);
    assert_eq!(held.entries.len(), 3, "every entry reads back from this peer's own tree");
    let long: Vec<_> = held
        .entries
        .iter()
        .filter(|e| matches!(e.entry.body.data.payload, crate::base::embed::EmbedPayload::Pointer(_)))
        .collect();
    assert_eq!(long.len(), 1, "the control: exactly one held entry took the pointer arm");
    assert!(matches!(long[0].body_blob, BodyBlob::Resolved(_)), "the held body did not resolve: {:?}", long[0].body_blob);
    let BodyRender::Markup(html) = decide_with(&long[0].entry.body, &long[0].body_blob) else {
        panic!("the held long post is not drawn as markup");
    };
    assert!(html.contains(&text), "the body is what a person reads");
    assert!(!html.contains("FALLBACK-ONLY-SENTINEL"), "the title reached the screen instead of the body");
}

/// ⭐ **A feed read once is held in the tree, signed, and reads back with its origin gone.**
#[test]
fn a_feed_is_held_in_the_tree_and_reads_back_with_its_origin_gone() {
    let (dir, author) = published_origin(5);
    let peers = Peers::new_direct();

    let report = pass(&peers, &author, published(dir.path(), &author), Trigger::Need);
    assert_eq!(report.outcome, PassOutcome::Updated);
    assert!(report.changed && report.looked);

    drop(dir); // the origin is gone
    let held = read_held(&peers.folder_peer(peers.primary_peer_id()), &author);
    assert!(held.held, "the record is in the tree");
    assert_eq!(held.entries.len(), 5, "every entry reads back from this peer's own tree");
    assert!(
        held.entries.iter().all(|e| e.attribution == crate::domain::feed::feed_read::Attribution::Signed),
        "the author's detached signatures were held with the entries"
    );
    assert_eq!(held.last.map(|l| l.outcome), Some(PassOutcome::Updated), "the pass wrote what it found beside the copy");
}

/// ⭐ **Only the author's legs replace the window: what the author dropped is dropped here**, and
/// its entity leaves the tree.
#[test]
fn what_the_author_drops_is_dropped_from_the_held_copy() {
    let (dir, author) = published_origin(4);
    let peers = Peers::new_direct();
    assert_eq!(pass(&peers, &author, published(dir.path(), &author), Trigger::Need).outcome, PassOutcome::Updated);
    let before = read_held(&peers.folder_peer(peers.primary_peer_id()), &author);
    assert_eq!(before.entries.len(), 4);

    republish(dir.path(), 3);
    let report = pass(&peers, &author, published(dir.path(), &author), Trigger::Need);
    assert_eq!(report.outcome, PassOutcome::Updated);
    let after = read_held(&peers.folder_peer(peers.primary_peer_id()), &author);
    assert_eq!(after.entries.len(), 3, "the window follows the author");
    let dropped: Vec<_> = before.entries.iter().filter(|b| !after.entries.iter().any(|a| a.hash == b.hash)).collect();
    assert_eq!(dropped.len(), 1, "exactly the entry the author dropped");
    let me = peers.primary_peer_id().to_string();
    let path = format!("/{me}/{author}/{}", crate::domain::feed::entry_key(&dropped[0].hash));
    assert!(peers.get_entity(&me, &path).is_none(), "its held entity left the tree: {path}");
}

/// ⭐⭐ **A rolled-back root is refused, and the held copy stands — on a later pass too**, because
/// the floor is read from the tree on every pass (DX §20-3): there is no session to lose.
#[test]
fn a_rolled_back_root_is_refused_and_the_held_copy_stands_on_every_later_pass() {
    let (dir, author) = published_origin(3);
    let old = tempfile::tempdir().unwrap();
    copy_tree(dir.path(), old.path());
    republish(dir.path(), 4); // seq advances

    let peers = Peers::new_direct();
    assert_eq!(pass(&peers, &author, published(dir.path(), &author), Trigger::Need).outcome, PassOutcome::Updated);
    assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 4);
    let me = peers.primary_peer_id().to_string();
    let floor = peers
        .get_entity(&me, &crate::domain::content_site::cache::published_root_floor_path(&me, &author))
        .and_then(|e| crate::domain::content_site::cache::PublishedRootFloor::from_entity(&e))
        .expect("the accepted root raised the floor, in the tree");

    for _ in 0..2 {
        let report = pass(&peers, &author, published(old.path(), &author), Trigger::Need);
        assert_eq!(report.outcome, PassOutcome::Current, "an older root is behind, never newer: {report:?}");
        assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 4, "the held copy stands");
    }
    let after = peers
        .get_entity(&me, &crate::domain::content_site::cache::published_root_floor_path(&me, &author))
        .and_then(|e| crate::domain::content_site::cache::PublishedRootFloor::from_entity(&e))
        .unwrap();
    assert_eq!(after.seq, floor.seq, "the floor never lowers");
}

/// ⭐ **B-17 kept: an author with no feed here is an answer (*no feed*), and it removes nothing held.**
#[test]
fn no_feed_is_an_answer_and_it_removes_nothing_held() {
    let (dir, author) = published_origin(3);
    let peers = Peers::new_direct();
    assert_eq!(pass(&peers, &author, published(dir.path(), &author), Trigger::Need).outcome, PassOutcome::Updated);

    let empty = tempfile::tempdir().unwrap();
    let report = pass(&peers, &author, published(empty.path(), &author), Trigger::Need);
    assert_eq!(
        report.outcome,
        PassOutcome::NoFeed,
        "an origin that carries no feed for this author ANSWERED: B-17's *publishes no feed here*, \
         which is neither an outage nor a claim that they have posted nothing"
    );
    assert!(report.looked, "and it looked");
    assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 3, "and it removes nothing");
}

/// ⭐ **A timer pass never dials** (DX §6.0): an HTTP leg is not asked, and the pass says it did
/// not look rather than calling the held copy current.
#[test]
fn a_timer_pass_asks_nothing_and_says_it_did_not_look() {
    let (dir, author) = published_origin(2);
    let peers = Peers::new_direct();
    let asked = Rc::new(Cell::new(0));
    let legs = Legs {
        live: None,
        published: Some(PublishedLeg::new("", &author, Rc::new(Counting { inner: Origin(dir.path().into()), asked: asked.clone() }))),
        mirrors: Vec::new(),
    };
    let report = pass(&peers, &author, legs, Trigger::Timer);
    assert_eq!(report.outcome, PassOutcome::NotLooked);
    assert!(!report.looked);
    assert_eq!(asked.get(), 0, "the origin was not asked");
    let me = peers.primary_peer_id().to_string();
    assert!(peers.get_entity(&me, &held_feed_path(&me, &author)).is_some(), "the pass still recorded that it did not look");
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

/// The fixture directory, answering under a real-looking origin (the page's origin registry holds
/// URLs; `Origin` serves paths relative to a directory).
struct AtOrigin {
    origin: &'static str,
    dir: Origin,
}

impl BinSource for AtOrigin {
    fn get(&self, url: String, freshness: Freshness) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
        let rel = url.strip_prefix(self.origin).unwrap_or(&url).to_string();
        self.dir.get(rel, freshness)
    }
}

/// ⭐⭐ **B-324 4e's gate: a followed feed is current with NO Feed window open.** The page's duty
/// (`KeptCurrent` with the page's kinds) runs the start-up pass from the follow alone; the author's posts
/// are held in the tree, the pass's outcome beside them; a timer pass fetches nothing and says so.
#[tokio::test]
async fn a_followed_feed_is_kept_current_with_no_feed_window_open() {
    use crate::domain::kept::{page_kinds, KeptCurrent};
    use entity_sdk_feed::kept::kept_subject;
    let (dir, author) = published_origin(3);
    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let origin = "http://author.example";
    crate::domain::content_site::origins::set_origin(&peers, &me, &author, origin);
    crate::adapters::entity::dispatch_ext::deferred::spawn_after(|| {
        crate::domain::feed::feed_follows::follow(&peers, &me, &author, 1)
    });

    let inner = peers.folder_peer(&me);
    let port = entity_sdk_port::port::WithBytes { inner: &inner, bytes: Some(Rc::new(AtOrigin { origin, dir: Origin(dir.path().into()) })) };
    let mut duty = KeptCurrent::new(&port, page_kinds());
    assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 0, "nothing is held before the duty runs");

    duty.plan(&port, 0.0).expect("the start-up pass is due").await;
    let held = read_held(&peers.folder_peer(&me), &author);
    assert_eq!(held.entries.len(), 3, "the followed author's posts are held, with no window open");
    assert_eq!(held.last.map(|l| l.outcome), Some(PassOutcome::Updated));
    let s = duty.status()[&kept_subject(&author)].clone();
    assert!(s.trigger == Trigger::Startup && s.looked && s.changed, "{s:?}");

    assert!(duty.plan(&port, 1.0).is_none(), "nothing is due before the timer");
    let at = duty.next_timer_at().expect("the timer is set when a pass ends");
    duty.plan(&port, at).expect("the timer is due").await;
    let s = duty.status()[&kept_subject(&author)].clone();
    assert!(s.trigger == Trigger::Timer && !s.looked, "a timer pass fetches nothing over HTTP and says so: {s:?}");
    assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 3, "and the held copy stands");
}

/// A peer id that sorts before `than`, so a serial pass would reach it first.
fn sorting_before(than: &str) -> String {
    (1u8..=255)
        .map(|seed| entity_crypto::PeerId::from_public_key(&entity_crypto::Keypair::from_seed([seed; 32]).public_key_bytes()).to_string())
        .find(|id| id.as_str() < than)
        .expect("some seed sorts first")
}

/// The fixture at one origin, and an origin that answers nothing for 3 s and then *not found*.
struct TwoOrigins {
    fast: AtOrigin,
    slow: &'static str,
}

impl BinSource for TwoOrigins {
    fn get(&self, url: String, freshness: Freshness) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
        if url.starts_with(self.slow) {
            return Box::pin(async {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                Err(PollError::NotFound(404))
            });
        }
        self.fast.get(url, freshness)
    }
}

/// ⭐ **A followed peer with no address costs one attempt, not the ladder** (B-324 4f). Measured
/// before the fix: ~9 s per pass, ten 1 s retries of an instant *no transport profile*
/// (`remote_read`'s establish ladder, which is for a peer met by name). With no link open the live
/// read is a dial, and a dial is one attempt; the walk moves on.
#[tokio::test]
async fn an_unreachable_author_costs_one_attempt_not_the_ladder() {
    let (dir, author) = published_origin(2);
    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let dispatch = peers.dispatch_handle(&me).unwrap();
    let legs = entity_sdk_feed::current::legs_over(&peers.folder_peer(&me), &author, Some(String::new()), Vec::new(), Some(Rc::new(Origin(dir.path().into()))));
    let started = std::time::Instant::now();
    let report = ensure_feed_current(&dispatch, &author, legs, &Intent::Declared("follow".into()), Trigger::Startup, &Unlimited, 1.0).await;
    let took = started.elapsed();
    eprintln!("[measure] a pass whose live leg has no address took {took:?}: {report:?}");
    assert_eq!(report.outcome, PassOutcome::Updated, "the published leg served after the live leg's one attempt");
    assert!(took < std::time::Duration::from_secs(3), "the live leg ran the establish ladder: {took:?}");
}

/// ⭐ **A slow origin does not hold up the others** (B-324 4f, `KeptCurrent`'s `PARALLEL`). The slow
/// author sorts FIRST, so a pass that worked on its subjects one after another would hold the fast
/// one behind it; concurrently, the fast one is held while the slow one is still being asked.
#[tokio::test]
async fn a_slow_origin_does_not_hold_up_the_others() {
    use crate::domain::kept::{page_kinds, KeptCurrent};
    let (dir, author) = published_origin(2);
    let slow_author = sorting_before(&author);
    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let (fast, slow) = ("http://author.example", "http://slow.example");
    crate::domain::content_site::origins::set_origin(&peers, &me, &author, fast);
    crate::domain::content_site::origins::set_origin(&peers, &me, &slow_author, slow);
    crate::adapters::entity::dispatch_ext::deferred::spawn_after(|| {
        crate::domain::feed::feed_follows::follow(&peers, &me, &slow_author, 1);
        crate::domain::feed::feed_follows::follow(&peers, &me, &author, 1)
    });
    let src = TwoOrigins { fast: AtOrigin { origin: fast, dir: Origin(dir.path().into()) }, slow };
    let inner = peers.folder_peer(&me);
    let port = entity_sdk_port::port::WithBytes { inner: &inner, bytes: Some(Rc::new(src)) };
    let mut duty = KeptCurrent::new(&port, page_kinds());
    let pass = duty.plan(&port, 0.0).expect("the start-up pass is due");
    tokio::task::LocalSet::new()
        .run_until(async {
            let started = std::time::Instant::now();
            let running = tokio::task::spawn_local(pass);
            while held_count(&peers.folder_peer(peers.primary_peer_id()), &author) < 2 && started.elapsed() < std::time::Duration::from_secs(5) {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let at = started.elapsed();
            assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &author), 2, "the fast author was never held");
            assert!(at < std::time::Duration::from_secs(1), "the fast author was held behind the slow one: {at:?}");
            assert!(!running.is_finished(), "the measure is void: the slow author's pass was not still running");
            eprintln!("[measure] the fast author held after {at:?}, the slow one still being asked");
            running.await.unwrap();
        })
        .await;
}

/// ⭐⭐ **`B-343` (2), arch's `BR-09a-2`, on the page: a re-key record moves where the page looks, and
/// never whose posts it holds** (DX §6.5.3). The person follows X and Y; the page's map says X was
/// replaced by Y; the only origin registered is Y's, and it serves Y's signed tree at **X's path too**
/// (a mistaken or hostile origin), so every path the reader asks for under X resolves to real,
/// correctly-hashed entities signed by Y. The page's duty runs its start-up pass over both.
///
/// The record did move where the page looks (`origin_of(X)` is Y's origin), Y's posts are held under
/// Y (the control: these bytes ARE a feed), and X holds **none**, refused by X's pin (`mismatch`),
/// not missing (`404`). Holds because `PublishedLeg` pins the subject's own key. Falsified by pinning
/// the resolved successor there instead: X's pass says `Updated` and its record names Y's 3, which
/// `read_held` then hides (it re-checks each entry against the author), so the RECORD is asserted.
#[tokio::test]
async fn a_re_key_record_moves_where_the_page_looks_and_never_whose_posts_it_holds() {
    use crate::adapters::storage::peer_supersession;
    use crate::domain::feed::feed_fetch::tests::copy_tree;
    use crate::domain::feed::feed_publish::tests::other_author_id;
    use crate::domain::kept::{page_kinds, KeptCurrent};
    let (dir, successor) = published_origin(3);
    let retired = other_author_id();
    copy_tree(&dir.path().join(&successor), &dir.path().join(&retired));
    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let origin = "http://successor.example";
    crate::domain::content_site::origins::set_origin(&peers, &me, &successor, origin);
    peer_supersession::set_all([(retired.clone(), successor.clone())].into());
    crate::adapters::entity::dispatch_ext::deferred::spawn_after(|| {
        crate::domain::feed::feed_follows::follow(&peers, &me, &retired, 1);
        crate::domain::feed::feed_follows::follow(&peers, &me, &successor, 1)
    });

    let inner = peers.folder_peer(&me);
    assert_eq!(
        entity_sdk_published::origins::origin_of(&inner, &retired).as_deref(),
        Some(origin),
        "the record moves where the page looks: X's reads go to Y's origin"
    );
    let port = entity_sdk_port::port::WithBytes { inner: &inner, bytes: Some(Rc::new(AtOrigin { origin, dir: Origin(dir.path().into()) })) };
    let mut duty = KeptCurrent::new(&port, page_kinds());
    duty.plan(&port, 0.0).expect("the start-up pass is due").await;
    peer_supersession::set_all(Default::default());

    assert_eq!(held_count(&peers.folder_peer(peers.primary_peer_id()), &successor), 3, "the control: Y's feed is held from that origin");
    let x = read_held(&peers.folder_peer(&me), &retired);
    let named = held_record(&peers.folder_peer(&me), &me, &retired).map(|r| r.entries.len());
    let said = format!("{:?}", x.last.as_ref().map(|l| &l.attempts));
    eprintln!("[measure] X's pass over Y's origin: {:?}, its record names {named:?}, legs said {said}", x.last.as_ref().map(|l| &l.outcome));
    assert!(x.last.is_some(), "the measure is void: X's pass never ran");
    // The RECORD, not only the view: `read_held` re-checks each named entry against the author and
    // skips what fails, so a record naming Y's posts under X reads back empty (measured: the mutant).
    assert_eq!(named, Some(0), "a re-key record moved X's writer: X's held record names Y's posts");
    assert_eq!(x.entries.len(), 0, "a re-key record moved X's writer: Y's posts read back as X's");
    assert!(said.contains("mismatch"), "X's leg must be refused by X's pin, not miss: {said}");
    assert!(!said.contains("404"), "a 404 means the substituted tree was never read: {said}");
    // `B-344`: the origin was asked and answered with a root that does not verify. That is *nothing
    // usable was heard*, never *no leg was asked*.
    assert_eq!(x.last.as_ref().map(|l| l.outcome.clone()), Some(PassOutcome::Unavailable), "X's pass must say it looked: {said}");
}

/// What `author`'s held record NAMES, read past `read_held`'s per-entry check.
fn held_record(port: &dyn entity_sdk_port::port::HostPeer, me: &str, author: &str) -> Option<entity_sdk_feed::current::HeldFeed> {
    match port.read(&held_feed_path(me, author)) {
        entity_sdk::body_copy::HeldRead::Ready(e) => entity_sdk_feed::current::HeldFeed::from_entity(&e),
        _ => None,
    }
}

/// ⭐ **`B-344`, the mirror leg: a gatherer's origin serving somebody else's root is unreadable, not
/// unasked.** The author's signed tree sits at the gatherer's path, so the gatherer's pin reads a root
/// that verifies under another key. The pass looked and heard nothing usable (`Unavailable`), holds
/// nothing, and says why; before `B-344` it said `NotLooked`, *no leg was asked*.
#[test]
fn a_gatherers_origin_serving_somebody_elses_root_is_unreadable_not_unasked() {
    use crate::domain::feed::feed_fetch::tests::copy_tree;
    use crate::domain::feed::feed_publish::tests::other_author_id;
    use entity_sdk_feed::current::MirrorLeg;
    let (dir, author) = published_origin(3);
    let gatherer = other_author_id();
    copy_tree(&dir.path().join(&author), &dir.path().join(&gatherer));
    let peers = Peers::new_direct();
    let legs = Legs {
        live: None,
        published: None,
        mirrors: vec![MirrorLeg::new(gatherer, String::new(), author.clone(), Rc::new(Origin(dir.path().into())))],
    };

    let report = pass(&peers, &author, legs, Trigger::Need);
    let held = read_held(&peers.folder_peer(peers.primary_peer_id()), &author);
    let said = format!("{:?}", held.last.as_ref().map(|l| &l.attempts));
    eprintln!("[measure] the mirror pass: {report:?}, legs said {said}");
    assert!(said.contains("mismatch"), "the gatherer's pin refused the root: {said}");
    assert_eq!(held.entries.len(), 0, "nothing is held from a root that did not verify");
    assert!(report.looked, "the leg was asked and answered: {report:?}");
    assert_eq!(report.outcome, PassOutcome::Unavailable, "looked, nothing usable heard: {report:?}");
}
