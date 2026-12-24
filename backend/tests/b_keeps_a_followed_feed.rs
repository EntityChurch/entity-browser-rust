//! ⭐⭐ **B keeps a followed feed with no page at all** (B-324 4f, B-323 3c, `DESIGN-2026-12-07-g` §13).
//!
//! A real B (`start_backend_peer`); the person's follow and the author's origin written into **B's**
//! tree, as a window bound to B writes them; the author's feed published and signed
//! (`tests/fixtures/feed-published`, this crate's own reader's fixture) and served over real HTTP.
//! Nothing else runs: B's duty loop (`KeptCurrent` with `FeedKeeper`) reads the feed through the signed
//! root and holds it in B's tree. When the author publishes a fourth post, B's next start holds it.
//!
//! ⚠ **Why the next START and not the next timer** (DX §20-4): a timer pass never dials, and an HTTP
//! fetch holds no link to be open, so a feed followed over HTTP is re-read at start-up, on a changed
//! declaration, or when a person asks. A feed followed live is kept on every timer pass.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_sdk_convention::app_paths::{self, CONVENTION_NS};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_feed::current::{held_feed_path, read_held, HeldFeed, PassOutcome};
use entity_sdk_feed::records::Follow;
use entity_sdk_port::port::DirectPeer;
use entity_sdk_published::origins::origin_record;

/// B's tick, one dial attempt to the author's absent peer (a follow is a declaration, and a declared
/// trigger may dial; no link open makes it one attempt), and the signed walk over loopback.
const BUDGET: Duration = Duration::from_secs(30);

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn isolate(tmp: &tempfile::TempDir) {
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");
}

/// A static origin over `root`, which the test can point at another publication.
fn serve(root: Arc<Mutex<PathBuf>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let root = root.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                let file = root.lock().unwrap().join(&path);
                let (status, body) = match std::fs::read(&file) {
                    Ok(b) => ("200 OK", b),
                    Err(_) => ("404 Not Found", b"not found".to_vec()),
                };
                let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    origin
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/feed-published").join(name)
}

/// The fixture's author: the one peer-id directory in it.
fn author_of(dir: &std::path::Path) -> String {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n != "content")
        .expect("the fixture names its author")
}

async fn held_reaches(port: &DirectPeer, author: &str, n: usize) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < BUDGET {
        if read_held(port, author).entries.len() == n {
            return Some(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_keeps_a_followed_feed_with_no_page_and_its_next_start_holds_a_new_post() {
    let _env = ENV_LOCK.lock().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let root = Arc::new(Mutex::new(fixture("three")));
    let origin = serve(root.clone());
    let author = author_of(&fixture("three"));

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("feed-test".into())).expect("create"), "peer_id");
    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let db = DispatchHandle::Direct(b.clone());

    // What a window bound to B writes: where the author is served, and the follow.
    db.put(app_paths::site_origin_path(CONVENTION_NS, &b_pid, &author), origin_record(&origin, "deployment", false)).await.expect("origin");
    db.put(app_paths::feed_follow_path(CONVENTION_NS, &b_pid, &author), Follow::new(&author, 1).to_entity().expect("follow")).await.expect("follow");

    let port = DirectPeer::new(b.clone());
    let took = held_reaches(&port, &author, 3).await;
    assert!(took.is_some(), "B's loop did not hold the followed feed within {BUDGET:?}: {:?}", read_held(&port, &author));
    eprintln!("[measure] B held 3 entries {:?} after the follow", took.unwrap());
    let held = read_held(&port, &author);
    eprintln!("[measure] the pass's legs said: {:?}", held.last.as_ref().map(|l| &l.attempts));
    assert_eq!(held.last.map(|l| l.outcome), Some(PassOutcome::Updated));

    // The author publishes a fourth; B's next start holds it.
    *root.lock().unwrap() = fixture("four");
    backend.stop_backend_peer(b_pid.clone()).expect("stop");
    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts again");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let port = DirectPeer::new(b.clone());
    let took = held_reaches(&port, &author, 4).await;
    assert!(took.is_some(), "B's start-up pass did not hold the new post within {BUDGET:?}: {:?}", read_held(&port, &author));
    eprintln!("[measure] B held 4 entries {:?} after its restart", took.unwrap());

    backend.stop_backend_peer(b_pid).expect("stop");
}

/// ⭐ **`B-341` 1b: B finds a re-keyed author's origin, as the page does.** The registry names the
/// author's RETIRED peer only, and a re-key record says the author replaced it: the one lookup
/// (`published-host::origins::origin_of`) carries the retired row's origin forward to the successor,
/// and B holds the followed feed from it. Until 1b B read the row as written and found no origin.
/// Falsifier: `DirectPeer::resolve_peer` answering the peer itself (no origin, nothing held).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_finds_a_rekeyed_authors_origin_through_the_re_key_record() {
    use entity_sdk_port::port::HostPeer;
    use entity_sdk_port::supersession::supersession_entity;
    use entity_sdk_published::origins::origin_of;

    let _env = ENV_LOCK.lock().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let root = Arc::new(Mutex::new(fixture("three")));
    let origin = serve(root.clone());
    let author = author_of(&fixture("three"));
    let retired = "2KRetiredPublisherOfThisFeed";

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("rekey-test".into())).expect("create"), "peer_id");
    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let db = DispatchHandle::Direct(b.clone());

    // The registry knows the retired peer; the re-key record names the author as its successor.
    db.put(app_paths::site_origin_path(CONVENTION_NS, &b_pid, retired), origin_record(&origin, "deployment", false)).await.expect("origin");
    db.put(app_paths::peer_supersession_path(CONVENTION_NS, &b_pid, retired), supersession_entity(&author)).await.expect("re-key");
    let port = DirectPeer::new(b.clone());
    assert_eq!(port.resolve_peer(retired), author, "B reads the re-key record from its own tree");
    assert_eq!(origin_of(&port, &author), Some(origin.clone()), "the retired row's origin is carried forward to the successor");

    db.put(app_paths::feed_follow_path(CONVENTION_NS, &b_pid, &author), Follow::new(&author, 1).to_entity().expect("follow")).await.expect("follow");
    let took = held_reaches(&port, &author, 3).await;
    assert!(took.is_some(), "B did not hold the re-keyed author's feed within {BUDGET:?}: {:?}", read_held(&port, &author));

    backend.stop_backend_peer(b_pid).expect("stop");
}

/// ⭐⭐ **`B-343` (2), arch's `BR-09a-2`, on B: a re-key record moves where B looks, and never whose
/// posts B holds** (DX §6.5.3). B follows X and Y; B's tree says X was replaced by Y; the only origin
/// registered is Y's, and it serves Y's signed tree at **X's path too**, so every read under X resolves
/// to real entities signed by Y. X holds none, refused by X's pin (`mismatch`, not `404`); Y's are held
/// under Y (the control). The page's half is `feed_current_tests`' `a_re_key_record_moves_where_the_
/// page_looks_and_never_whose_posts_it_holds`, with the mutant that turns it red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_re_key_record_moves_where_b_looks_and_never_whose_posts_it_holds() {
    use entity_sdk_port::port::HostPeer;
    use entity_sdk_port::supersession::supersession_entity;
    use entity_sdk_published::origins::origin_of;

    let _env = ENV_LOCK.lock().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("rekey-writer-test".into())).expect("create"), "peer_id");
    // X: a real peer id that carries its own key (never started), so X's pin is built and does the work.
    let retired = field(&backend.create_backend_peer(Some("retired".into())).expect("create"), "peer_id");
    let successor = author_of(&fixture("three"));
    let served = tmp.path().join("origin");
    copy_tree(&fixture("three"), &served);
    copy_tree(&served.join(&successor), &served.join(&retired));
    let origin = serve(Arc::new(Mutex::new(served)));

    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let db = DispatchHandle::Direct(b.clone());
    db.put(app_paths::site_origin_path(CONVENTION_NS, &b_pid, &successor), origin_record(&origin, "deployment", false)).await.expect("origin");
    db.put(app_paths::peer_supersession_path(CONVENTION_NS, &b_pid, &retired), supersession_entity(&successor)).await.expect("re-key");
    let port = DirectPeer::new(b.clone());
    assert_eq!(origin_of(&port, &retired), Some(origin.clone()), "the record moves where B looks: X's reads go to Y's origin");
    assert_eq!(port.resolve_peer(&retired), successor);

    for author in [&retired, &successor] {
        db.put(app_paths::feed_follow_path(CONVENTION_NS, &b_pid, author), Follow::new(author, 1).to_entity().expect("follow")).await.expect("follow");
    }
    assert!(held_reaches(&port, &successor, 3).await.is_some(), "the control: Y's feed is held from that origin: {:?}", read_held(&port, &successor));
    let start = Instant::now();
    while read_held(&port, &retired).last.is_none() && start.elapsed() < BUDGET {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let x = read_held(&port, &retired);
    let named = match port.read(&held_feed_path(&b_pid, &retired)) {
        entity_sdk::body_copy::HeldRead::Ready(e) => HeldFeed::from_entity(&e).map(|r| r.entries.len()),
        _ => None,
    };
    let said = format!("{:?}", x.last.as_ref().map(|l| &l.attempts));
    eprintln!("[measure] X's pass over Y's origin: {:?}, its record names {named:?}, legs said {said}", x.last.as_ref().map(|l| &l.outcome));
    assert!(x.last.is_some(), "the measure is void: B never ran X's pass within {BUDGET:?}");
    // The RECORD, not only the view: `read_held` hides a named entry that fails the author check.
    assert_eq!(named, Some(0), "a re-key record moved X's writer: X's held record names Y's posts");
    assert_eq!(x.entries.len(), 0, "a re-key record moved X's writer: Y's posts read back as X's");
    assert!(said.contains("mismatch"), "X's leg must be refused by X's pin, not miss: {said}");
    // The NotFound form (`PollError`'s Display), never a bare "404": a random hash in a leg's message
    // can carry those digits (12-09 (f): a transport-profile prefix held `…6214048e…`).
    assert!(!said.contains("served no such entity"), "a 404 means the substituted tree was never read: {said}");
    // `B-344`: the origin was asked and answered with a root that does not verify. That is *nothing
    // usable was heard*, never *no leg was asked*.
    assert_eq!(x.last.as_ref().map(|l| l.outcome.clone()), Some(PassOutcome::Unavailable), "X's pass must say it looked: {said}");

    backend.stop_backend_peer(b_pid).expect("stop");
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

/// ⭐ **`B-341` 1c: B's roster is the standard one, and B names no kind.** The page adds exactly one
/// named extra (`domain::peer_duties`' `the_page_and_b_run_the_same_standard_kinds`); B adds none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bs_roster_is_the_standard_kinds_and_nothing_else() {
    let _env = ENV_LOCK.lock().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("roster-test".into())).expect("create"), "peer_id");
    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let standard: Vec<&str> = entity_sdk_duties::standard_kinds().iter().map(|k| k.kind()).collect();
    // The roster `native::start` runs (`entity_sdk_duties::native::roster`), never a copy of it (12-10 (e) review).
    assert_eq!(entity_sdk_duties::native::roster(&DirectPeer::new(b)).kinds(), standard);
    backend.stop_backend_peer(b_pid).expect("stop");
}
