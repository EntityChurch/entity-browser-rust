//! ⭐⭐ **The teardown leg, driven: does a stop reach the GRANTER?**
//! (`HANDOFF-2026-11-28-c` §2 item 5; workbench-go's `-28-c` §3 lesson: *a gate
//! for a silent failure is itself the most likely thing to be silently broken*.)
//!
//! Nothing about a convergence suite exercises teardown, and a cancel that never
//! arrives costs nothing visible until the granter's subscription table is the
//! thing you look at. So these look at it:
//!
//! - **(a) the member stops.** B joins A's folder by its own loop, and its
//!   doorbell is a subscription held **at A**. B's person stops syncing; the
//!   entry must leave A's table, by B's handle's `Drop` alone.
//! - **(b) the granter takes it back.** A probe subscription from B at A's head
//!   fires on an edit at A (the control). A's person takes the share back; an
//!   edit at A afterwards must not reach B.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_files_host::members;
use entity_browser_files_host::person_files;
use entity_browser_files_host::share::{self, AudienceMember, Share};
use entity_sdk::PeerContext;

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The loop's first run is 3 s after start and its timer 30 s.
const BUDGET: Duration = Duration::from_secs(90);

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

struct Node {
    pid: String,
    ctx: Arc<PeerContext>,
    d: DispatchHandle,
    ws: String,
}

async fn node(backend: &Backend, label: &str) -> Node {
    let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(pid.clone(), String::new()).await.expect("starts");
    let ctx = backend.peer_context_for_test(&pid).expect("running");
    Node { d: DispatchHandle::Direct(ctx.clone()), ws: field(&started, "ws_addr"), pid, ctx }
}

async fn within<F, Fut>(budget: Duration, mut done: F) -> Option<Duration>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = Instant::now();
    while start.elapsed() < budget {
        if done().await {
            return Some(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}

/// The folder's head at its holder: what the doorbell subscribes to.
fn head_pattern(holder: &str, folder: &str) -> String {
    person_files::revision_head_path(holder, &person_files::folder_prefix(holder, folder))
}

/// How many subscriptions `at` holds on `pattern`, as its own table says.
async fn held_at(at: &Node, pattern: &str) -> usize {
    at.ctx.list_subscriptions().await.expect("the table reads").iter().filter(|s| s.pattern == pattern).count()
}

/// A shares a folder with B, B's person joins it, and B dials A. Returns once
/// B's loop has joined (the file's bytes are at B) and its doorbell is at A.
async fn joined_pair(backend: &Backend) -> (Node, Node, String, String) {
    let a = node(backend, "A").await;
    let b = node(backend, "B").await;
    let folder = person_files::create_folder(&a.d, "Notes").await.expect("a folder").id;
    person_files::place_bytes(&a.d, &folder, "start.md", b"from A", None, None, None).await.expect("placed");
    let now = share::now_epoch_ms();
    let s = Share::folder(&a.pid, &folder, "Notes", vec![AudienceMember::direct(&b.pid, now)], now).with_versions(true);
    a.d.put(app_paths::share_path(APP_ID, &a.pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("shared");
    b.d.put(members::member_path(&b.pid, &folder, &a.pid), members::member_entity()).await.expect("joined");
    assert_eq!(b.ctx.connect_to(&a.ws).await.expect("B dials A"), a.pid);

    let pattern = head_pattern(&a.pid, &folder);
    let ready = within(BUDGET, || async {
        let listing = person_files::read_own_folder(&b.d, &folder).await;
        listing.is_ok_and(|l| l.files.iter().any(|f| f.rel == "start.md")) && held_at(&a, &pattern).await >= 1
    })
    .await;
    eprintln!("[measure] joined, doorbell held at A: {ready:?}");
    assert!(ready.is_some(), "control: B never joined, or its doorbell never reached A ({} held)", held_at(&a, &pattern).await);
    (a, b, folder, s.id())
}

/// ✅ (a) A member that stops syncing cancels its doorbell **at the granter**.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_teardown_a_member_that_stops_leaves_nothing_subscribed_at_the_granter() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let (a, b, folder, _) = joined_pair(&backend).await;
    let pattern = head_pattern(&a.pid, &folder);

    members::stop_syncing(&b.d, std::slice::from_ref(&a.pid), &folder).await.expect("the person's stop is written");
    let gone = within(BUDGET, || async { held_at(&a, &pattern).await == 0 }).await;
    eprintln!("[measure] after B stops, A's table empties on the head: {gone:?} ({} left)", held_at(&a, &pattern).await);
    assert!(gone.is_some(), "B stopped syncing and A still holds its doorbell: the cancel never reached the granter");

    for n in [a, b] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}

/// ✅ (b) A granter that takes its share back delivers nothing more to the
/// peer it took it from, and the subscription ENDS at that delivery. Red at
/// core-rust `1ec06c9` (the revoke landed, B's read was `403`, and A still rang
/// B on the next edit, `B-217`); green from `3e1244e`, which checks the stored
/// subscriber capability live at every delivery (A-67 DRAFT 3 Am. 1 §13.1,
/// Am. 2 §14.1; arch `-28-h` §1 ruled it normative, `SPEC-AMBIGUITIES` §7).
/// ⚠ Only because A's take-back REVOKES: a host that only rewrote a policy row
/// would see every kernel keep delivering.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_teardown_a_share_taken_back_delivers_nothing_more_to_the_member() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let (a, b, folder, share_id) = joined_pair(&backend).await;
    let pattern = head_pattern(&a.pid, &folder);

    // The probe: B's own subscription at A's head, under the share's grant.
    let rings = Arc::new(AtomicUsize::new(0));
    let r = rings.clone();
    let _probe = b
        .ctx
        .subscribe_at(a.pid.clone(), pattern.clone(), move |_| {
            r.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .expect("control: B may subscribe to A's head while shared");

    // Control: an edit at A moves the head, and the probe hears it.
    person_files::place_bytes(&a.d, &folder, "while-shared.md", b"1", None, None, None).await.expect("edit");
    let heard = within(Duration::from_secs(20), || async { rings.load(Ordering::SeqCst) >= 1 }).await;
    assert!(heard.is_some(), "control: the probe never heard an edit made while the folder was shared");
    let record = person_files::folder_record_path(&a.pid, &folder);
    let read = entity_browser_dispatch::remote_read::read_entity_once(&b.d, &a.pid, &record).await;
    assert!(matches!(read, Ok(Some(_))), "control: B reads A's folder while shared: {read:?}");

    // A's person takes it back: the share goes, and A's reconciler revokes.
    a.d.remove(app_paths::share_path(APP_ID, &a.pid, &share_id)).await.expect("taken back");
    let revoked_by = Instant::now();
    // Revocation is the reconciler's, so give it the loop's own timer to run.
    tokio::time::sleep(Duration::from_secs(35)).await;
    eprintln!(
        "[measure] {:?} after the take-back: A holds {} on the head",
        revoked_by.elapsed(),
        held_at(&a, &pattern).await
    );

    let read = entity_browser_dispatch::remote_read::read_entity_once(&b.d, &a.pid, &record).await;
    eprintln!("[measure] B reads A's folder record after the take-back: {:?}", read.as_ref().map(|e| e.is_some()).map_err(|e| e.kind()));
    let issued = a.ctx.store().list(&entity_sdk::capability::issued_prefix(&a.pid)).len();
    eprintln!("[measure] A's issued records: {issued}");

    let before = rings.load(Ordering::SeqCst);
    person_files::place_bytes(&a.d, &folder, "after-taken-back.md", b"2", None, None, None).await.expect("edit");
    tokio::time::sleep(Duration::from_secs(10)).await;
    let after = rings.load(Ordering::SeqCst);
    eprintln!("[measure] rings at B after the take-back's edit: {} (before {before})", after - before);
    assert_eq!(after, before, "A took its share back and still told B its folder changed");
    // §13.1: a subscription whose capability is not live delivers nothing and
    // ends, so the edit that found it dead leaves A holding none on the head.
    let ended = within(Duration::from_secs(10), || async { held_at(&a, &pattern).await == 0 }).await;
    eprintln!("[measure] A's head subscriptions after that edit: {} ({ended:?})", held_at(&a, &pattern).await);
    assert!(ended.is_some(), "the revoked reader's subscriptions outlived the delivery that found them not live");

    for n in [a, b] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}
