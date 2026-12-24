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
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_feed_host::current::{read_held, PassOutcome};
use entity_browser_feed_host::records::Follow;
use entity_browser_host_port::port::DirectPeer;
use entity_browser_published_host::origins::origin_record;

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
    db.put(app_paths::site_origin_path(APP_ID, &b_pid, &author), origin_record(&origin, "deployment", false)).await.expect("origin");
    db.put(app_paths::feed_follow_path(APP_ID, &b_pid, &author), Follow::new(&author, 1).to_entity().expect("follow")).await.expect("follow");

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
    use entity_browser_host_port::port::HostPeer;
    use entity_browser_host_port::supersession::supersession_entity;
    use entity_browser_published_host::origins::origin_of;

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
    db.put(app_paths::site_origin_path(APP_ID, &b_pid, retired), origin_record(&origin, "deployment", false)).await.expect("origin");
    db.put(app_paths::peer_supersession_path(APP_ID, &b_pid, retired), supersession_entity(&author)).await.expect("re-key");
    let port = DirectPeer::new(b.clone());
    assert_eq!(port.resolve_peer(retired), author, "B reads the re-key record from its own tree");
    assert_eq!(origin_of(&port, &author), Some(origin.clone()), "the retired row's origin is carried forward to the successor");

    db.put(app_paths::feed_follow_path(APP_ID, &b_pid, &author), Follow::new(&author, 1).to_entity().expect("follow")).await.expect("follow");
    let took = held_reaches(&port, &author, 3).await;
    assert!(took.is_some(), "B did not hold the re-keyed author's feed within {BUDGET:?}: {:?}", read_held(&port, &author));

    backend.stop_backend_peer(b_pid).expect("stop");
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
    let standard: Vec<&str> = entity_browser_peer_duties::standard_kinds().iter().map(|k| k.kind()).collect();
    assert_eq!(entity_browser_backend::duties_for(&DirectPeer::new(b)).kinds(), standard);
    backend.stop_backend_peer(b_pid).expect("stop");
}
