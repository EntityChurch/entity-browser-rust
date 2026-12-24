//! ⭐⭐ **B-324 slice 4d, end to end: a feed made current through the one entry point and held in the
//! tree** (`feed-host::current`, `DESIGN-2026-12-07-g` §13).
//!
//! Nothing here is a double for the part under test: a real projector publishes and signs the
//! author's feed on disk, the published leg reads it through the signed root, and a real peer holds
//! what it read. Each gate is one claim the design makes, falsified where it can be.

use std::cell::Cell;
use std::pin::Pin;
use std::rc::Rc;

use entity_browser_feed_host::current::{ensure_feed_current, held_feed_path, read_held, Legs, PassOutcome, PassReport, PublishedLeg};
use entity_browser_published_host::http::{BinSource, Freshness, PollError};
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

fn held_count(peers: &Peers, author: &str) -> usize {
    read_held(&peers.folder_peer(peers.primary_peer_id()), author).entries.len()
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
    assert_eq!(held_count(&peers, &author), 4);
    let me = peers.primary_peer_id().to_string();
    let floor = peers
        .get_entity(&me, &crate::domain::content_site::cache::published_root_floor_path(&me, &author))
        .and_then(|e| crate::domain::content_site::cache::PublishedRootFloor::from_entity(&e))
        .expect("the accepted root raised the floor, in the tree");

    for _ in 0..2 {
        let report = pass(&peers, &author, published(old.path(), &author), Trigger::Need);
        assert_eq!(report.outcome, PassOutcome::Current, "an older root is behind, never newer: {report:?}");
        assert_eq!(held_count(&peers, &author), 4, "the held copy stands");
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
    assert_eq!(held_count(&peers, &author), 3, "and it removes nothing");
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
    use entity_browser_feed_host::kept::kept_subject;
    let (dir, author) = published_origin(3);
    let peers = Peers::new_direct();
    let me = peers.primary_peer_id().to_string();
    let origin = "http://author.example";
    crate::domain::content_site::origins::set_origin(&peers, &me, &author, origin);
    crate::adapters::entity::writer_handle::deferred::spawn_after(|| {
        crate::domain::feed::feed_follows::follow(&peers, &me, &author, 1)
    });

    let inner = peers.folder_peer(&me);
    let port = entity_browser_host_port::port::WithBytes { inner: &inner, bytes: Some(Rc::new(AtOrigin { origin, dir: Origin(dir.path().into()) })) };
    let mut duty = KeptCurrent::new(&port, page_kinds());
    assert_eq!(held_count(&peers, &author), 0, "nothing is held before the duty runs");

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
    assert_eq!(held_count(&peers, &author), 3, "and the held copy stands");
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
    let legs = entity_browser_feed_host::current::legs_over(&peers.folder_peer(&me), &author, Some(String::new()), Vec::new(), Some(Rc::new(Origin(dir.path().into()))));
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
    crate::adapters::entity::writer_handle::deferred::spawn_after(|| {
        crate::domain::feed::feed_follows::follow(&peers, &me, &slow_author, 1);
        crate::domain::feed::feed_follows::follow(&peers, &me, &author, 1)
    });
    let src = TwoOrigins { fast: AtOrigin { origin: fast, dir: Origin(dir.path().into()) }, slow };
    let inner = peers.folder_peer(&me);
    let port = entity_browser_host_port::port::WithBytes { inner: &inner, bytes: Some(Rc::new(src)) };
    let mut duty = KeptCurrent::new(&port, page_kinds());
    let pass = duty.plan(&port, 0.0).expect("the start-up pass is due");
    tokio::task::LocalSet::new()
        .run_until(async {
            let started = std::time::Instant::now();
            let running = tokio::task::spawn_local(pass);
            while held_count(&peers, &author) < 2 && started.elapsed() < std::time::Duration::from_secs(5) {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let at = started.elapsed();
            assert_eq!(held_count(&peers, &author), 2, "the fast author was never held");
            assert!(at < std::time::Duration::from_secs(1), "the fast author was held behind the slow one: {at:?}");
            assert!(!running.is_finished(), "the measure is void: the slow author's pass was not still running");
            eprintln!("[measure] the fast author held after {at:?}, the slow one still being asked");
            running.await.unwrap();
        })
        .await;
}
