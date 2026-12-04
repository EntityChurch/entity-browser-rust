//! ⭐⭐ **B keeps a folder by running its own loop** — `DESIGN-2026-11-27-j`
//! §6.1, slice S4.2, through B's own start path.
//!
//! A is an SDK peer with grants enforced, and it **dials B** over B's real
//! listener, because that is the product's topology: a browser reaches B, B has
//! no address for a browser. So every call B's loop makes to A (`renew`, the
//! `pull`, each file's `get-request`) rides the connection A opened.
//!
//! ⚠ **The S4.2 gates play the window's part, and only that**: they write the
//! whole keep into B's tree through `Backend::peer_context_for_test` — the app's
//! `keep` step for step, minus `relabel`'s rewrite (a new folder has no record
//! to rewrite). After them the test only WAITS: nothing it does moves a byte.
//! The S4.3 gate takes the product's road instead: the window writes one
//! record over the wire and B finishes the keep itself.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_files_host::folder_sync::{self, share_back, Kept};
use entity_browser_files_host::person_files::SharedFolder;
use entity_browser_files_host::person_files;
use entity_browser_files_host::share::{self, AudienceMember, Share};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// Long enough for B's first-sync delay (3 s) plus a pull and a byte pass over
/// loopback; a run that needs more than this is a finding, not a slow machine.
const BUDGET: Duration = Duration::from_secs(30);

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn now_ms() -> u64 {
    share::now_epoch_ms()
}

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

/// The owner: an enforcing SDK peer with a folder.
struct Owner {
    ctx: Arc<PeerContext>,
    pid: String,
    d: DispatchHandle,
    folder: String,
    files: Option<entity_sdk::register_handler::RegisteredHandler>,
}

async fn owner(seed: u8, files: &[(&str, &[u8])], serve_files: bool) -> Owner {
    let ctx = Arc::new(
        PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
            .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
            .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
            .build()
            .expect("the owner builds"),
    );
    ctx.start_engines();
    let pid = ctx.peer_id().to_string();
    let files_handler = if serve_files { Some(install_files(&ctx).await) } else { None };
    let d = DispatchHandle::Direct(ctx.clone());
    let made = person_files::create_folder(&d, "Notes").await.expect("a folder");
    for (rel, bytes) in files {
        person_files::place_bytes(&d, &made.id, rel, bytes, None, None, None).await.expect("placed");
    }
    Owner { ctx, pid, d, folder: made.id, files: files_handler }
}

async fn install_files(ctx: &Arc<PeerContext>) -> entity_sdk::register_handler::RegisteredHandler {
    entity_browser_files_handler::install_on(ctx, ctx.peer_id()).await.expect("app/files registers")
}

/// A shares its folder with `with`, versions on, and runs its own passes so
/// the grant exists before anyone asks.
async fn share_folder(a: &Owner, with: &str) {
    let now = now_ms();
    let s = Share::folder(&a.pid, &a.folder, "Notes", vec![AudienceMember::direct(with, now)], now).with_versions(true);
    a.d.put(app_paths::share_path(APP_ID, &a.pid, &s.id()), share::share_entity(&s).expect("encodes"))
        .await
        .expect("the share is written");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&a.d, &a.pid).await;
    }
}

/// ⚠ **The window's act (S4.3), by hand**: the app's `keep`, on B's tree.
async fn keep_on_b(b: &DispatchHandle, a: &Owner) -> String {
    let me = b.local_peer_id();
    let ours = person_files::mint_folder_id();
    assert!(
        matches!(person_files::enable_versioning(b, &ours).await, person_files::VersioningState::On),
        "B could not version a new folder"
    );
    b.put(person_files::folder_record_path(&me, &ours), person_files::Folder::labelled("Notes").to_entity().unwrap())
        .await
        .expect("label");
    let kept = Kept { from: a.pid.clone(), folder: a.folder.clone() };
    b.put(app_paths::kept_folder_path(APP_ID, &me, &ours), kept.to_entity().unwrap()).await.expect("keep record");
    let back = share_back(&me, &ours, "Notes", &a.pid, &a.folder, now_ms());
    b.put(app_paths::share_path(APP_ID, &me, &back.id()), share::share_entity(&back).unwrap())
        .await
        .expect("share-back");
    ours
}

/// ⭐⭐ **A window asks, closes, and B keeps the folder.** The window is an
/// enforcing SDK peer named as B's manager, so it holds the product's own
/// seeded grant; it makes ONE call, `app/folder-sync:keep`
/// ([`folder_sync::ask_to_keep`]), B's handler writes B's own record, and the
/// window disconnects. Everything after that is
/// B's: versioning, the label (the OWNER's, read after B's renew), the
/// share-back and its grant, the bytes — measured both ways, as S4.2 does.
///
/// Three control arms make the 200 evidence: a stranger's ask is refused; the
/// manager may not write the keep record, the folder or B's shares in B's tree; and the
/// record alone moves no byte (checked before the wait).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_asks_b_to_keep_a_folder_closes_and_b_keeps_it_both_ways() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let window = enforcing_peer(81);
    let window_pid = window.peer_id().to_string();
    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("ask-test".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b_pid.clone(), window_pid.clone()).await.expect("B starts with a manager");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let ws = field(&started, "ws_addr");
    let db = DispatchHandle::Direct(b.clone());

    let a = owner(82, &[("notes.md", b"from A")], true).await;
    share_folder(&a, &b_pid).await;
    assert_eq!(a.ctx.connect_to(&ws).await.expect("A reaches B"), b_pid);
    let shared = SharedFolder {
        owner: a.pid.clone(),
        folder_id: a.folder.clone(),
        label: "Notes".into(),
        versions: true,
        copy_of: None,
        unsettled: false,
    };

    // ── Control: a peer B never named may not ask.
    let stranger = enforcing_peer(83);
    assert_eq!(stranger.connect_to(&ws).await.expect("the stranger reaches B"), b_pid);
    let refused = folder_sync::ask_to_keep(&DispatchHandle::Direct(stranger.clone()), &b_pid, &shared).await;
    eprintln!("[measure] a stranger's ask => {refused:?}");
    assert!(matches!(refused, Err(folder_sync::AskRefused::Refused(403))), "a stranger asked B to keep a folder: {refused:?}");

    // ── The window's act: one record, then gone.
    assert_eq!(window.connect_to(&ws).await.expect("the window reaches B"), b_pid);
    let wd = DispatchHandle::Direct(window.clone());
    let asked = Instant::now();
    let ours = folder_sync::ask_to_keep(&wd, &b_pid, &shared).await.expect("the manager may ask B to keep a folder");
    eprintln!("[measure] the keep call answered in {:?}", asked.elapsed());

    // ── Asking again is harmless: B answers the folder it already keeps.
    let again = folder_sync::ask_to_keep(&wd, &b_pid, &shared).await.expect("a second ask is answered");
    assert_eq!(again, ours, "a second ask made a second copy on B");

    // ── Control: the grant is the CALL. The window writes nothing in B's tree,
    // not even the keep record itself (S4.3's road is closed).
    let beside = [
        app_paths::kept_folder_path(APP_ID, &b_pid, &person_files::mint_folder_id()),
        person_files::folder_record_path(&b_pid, &ours),
        app_paths::share_path(APP_ID, &b_pid, "anything"),
    ];
    for path in &beside {
        let status = remote_put(&window, &b_pid, path).await;
        eprintln!("[measure] the window writing {path} on B => {status}");
        assert_eq!(status, 403, "the manager holds a tree write on B: {path}");
    }
    assert!(bytes_on(&db, &ours, "notes.md").await.is_none(), "the ask alone brought the bytes; nothing below measures B");
    window.disconnect(&b_pid);
    drop(wd);
    drop(window);

    let took = within(BUDGET, || bytes_on(&db, &ours, "notes.md").map(|b| b.as_deref() == Some(&b"from A"[..]))).await;
    assert!(took.is_some(), "B did not keep the folder the window asked for within {BUDGET:?}");
    eprintln!("[measure] asked -> notes.md on B, window closed: {:?}", asked.elapsed());

    let label = person_files::read_own_entity(&db, &person_files::folder_record_path(&b_pid, &ours))
        .await
        .ok()
        .flatten()
        .and_then(|e| person_files::Folder::from_entity(&e).ok())
        .map(|f| f.label);
    assert_eq!(label.as_deref(), Some("Notes"), "B labelled its copy with something other than the owner's label");

    let back = within(BUDGET, || async {
        let _ = a.ctx.renew(&b_pid).await;
        person_files::read_peer_folder(&a.d, &b_pid, &ours).await.is_ok_and(|l| l.files.iter().any(|f| f.rel == "notes.md"))
    })
    .await;
    assert!(back.is_some(), "A cannot read B's copy: B did not share back the keep it finished");
    eprintln!("[measure] B's share-back readable by A after a further {:?}", back.unwrap());

    drop(a.files);
    backend.stop_backend_peer(b_pid).expect("stop");
}

fn enforcing_peer(seed: u8) -> Arc<PeerContext> {
    let ctx = Arc::new(
        PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
            .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
            .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
            .build()
            .expect("the peer builds"),
    );
    ctx.start_engines();
    ctx
}

/// One `system/tree:put` at `host`'s `path`, as the window would write it; the status.
async fn remote_put(caller: &Arc<PeerContext>, host: &str, path: &str) -> u32 {
    let e = person_files::Folder::labelled("x").to_entity().unwrap();
    let opts = entity_handler::ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![path.to_string()], exclude: vec![] }),
        ..Default::default()
    };
    caller
        .execute(format!("entity://{host}/system/tree"), "put", entity_sdk::sdk::build_put_params(&e).unwrap(), opts)
        .await
        .expect("the dispatch lands")
        .status
}

/// `rel`'s bytes in B's copy, read from B's own store: `None` until the
/// record AND every chunk are here.
async fn bytes_on(d: &DispatchHandle, folder: &str, rel: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
    person_files::read_bytes(d, folder, &record).await.ok()
}

/// Poll `done` every 50 ms until it answers `true` or `budget` runs out;
/// `Some(elapsed)` on success.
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
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

async fn start_b(backend: &Backend, b_pid: &str) -> (Arc<PeerContext>, String) {
    let started = backend.start_backend_peer(b_pid.to_string(), String::new()).await.expect("B starts");
    let ctx = backend.peer_context_for_test(b_pid).expect("B is running");
    (ctx, field(&started, "ws_addr"))
}

/// ⭐ **The core of S4.2: B keeps a folder, both ways, with no window.**
/// Bytes arrive at B from A by B's loop alone, and B's own share pass authors
/// the grant on its copy, which A then reads over the wire. Without B's
/// `ShareSync` the second half fails: the share-back is a record nobody
/// authored a grant for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_keeps_a_folder_both_ways_by_its_own_loop() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("keep-test".into())).expect("create"), "peer_id");
    let (b, ws) = start_b(&backend, &b_pid).await;
    let db = DispatchHandle::Direct(b.clone());

    let a = owner(71, &[("notes.md", b"from A")], true).await;
    share_folder(&a, &b_pid).await;
    assert_eq!(a.ctx.connect_to(&ws).await.expect("A reaches B"), b_pid);

    let ours = keep_on_b(&db, &a).await;
    assert!(bytes_on(&db, &ours, "notes.md").await.is_none(), "the keep alone brought the bytes; nothing below measures the loop");

    let took = within(BUDGET, || bytes_on(&db, &ours, "notes.md").map(|b| b.as_deref() == Some(&b"from A"[..]))).await;
    assert!(took.is_some(), "B's loop did not bring A's file over within {BUDGET:?}");
    eprintln!("[measure] A -> B: notes.md on B after {:?}", took.unwrap());

    // ── The other direction: B's pass authored the grant on its copy. Read
    // in B's tree first (did the pass run?), then over the wire after A
    // renews — A's connection predates the grant, which is `B-104`'s shape,
    // and the product's follow-back renews for the same reason.
    let ledger = app_paths::share_policy_ledger_prefix(APP_ID, &b_pid);
    let authored = within(BUDGET, || {
        let n = b.store().list(&ledger).len();
        async move { n > 0 }
    })
    .await;
    assert!(authored.is_some(), "B's ledger is empty: B's share pass never authored the share-back's grant");
    eprintln!("[measure] B's share pass authored the share-back after {:?}", authored.unwrap());
    let back = within(BUDGET, || async {
        let renewed = a.ctx.renew(&b_pid).await;
        let read = person_files::read_peer_folder(&a.d, &b_pid, &ours).await;
        let ok = read.as_ref().is_ok_and(|l| l.files.iter().any(|f| f.rel == "notes.md"));
        if !ok {
            eprintln!("[probe] renew: {:?}; read: {:?}", renewed.map(|h| h.to_hex()), read.map(|l| l.files.len()));
        }
        ok
    })
    .await;
    assert!(back.is_some(), "A cannot read B's copy: B did not authorize its share-back (ShareSync on B)");
    eprintln!("[measure] B's share-back readable by A after {:?}", back.unwrap());

    drop(a.files);
    backend.stop_backend_peer(b_pid).expect("stop");
}

/// Deterministic noise, so a file's chunks are its own.
fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

/// How many of `rels` have their bytes whole in B's copy.
async fn held_on(d: &DispatchHandle, folder: &str, rels: &[String]) -> usize {
    let mut n = 0;
    for rel in rels {
        if bytes_on(d, folder, rel).await.is_some() {
            n += 1;
        }
    }
    n
}

/// ⭐ **`FILES-RESTART-MID-SYNC`** (`APP-CONVENTION-FILES` Am. 10): *a follower
/// restarted part-way through a sweep resumes and completes it, and the
/// folder's head hash is unchanged at both ends.*
///
/// **Part-way, established rather than hoped for:** B is stopped once its
/// records leg has every name and at least one file's bytes are here, and the
/// test then counts them again. Fewer than all, or the run did not catch a
/// sweep in progress and says so (a fast machine needs bigger files, not a
/// pass).
///
/// ⚠ **The stop is B's clean stop**, which cancels the duty thread's tasks at
/// their next `.await` (`duty.rs`: cancelled, not drained). A SIGKILL is the
/// harder case and `app_files_on_b.rs` has the child-process rig for it; the
/// resume path after either is the same boot pass over the same SQLite tree.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_restart_mid_sync_b_resumes_and_completes_the_sweep() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    const N: usize = 24;
    const SIZE: usize = 256 * 1024;
    let bodies: Vec<(String, Vec<u8>)> = (0..N).map(|i| (format!("f{i:02}.bin"), noise(SIZE, i as u32 + 1))).collect();
    let rels: Vec<String> = bodies.iter().map(|(r, _)| r.clone()).collect();
    let files: Vec<(&str, &[u8])> = bodies.iter().map(|(r, b)| (r.as_str(), b.as_slice())).collect();

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("restart-test".into())).expect("create"), "peer_id");
    let (b, ws) = start_b(&backend, &b_pid).await;
    let db = DispatchHandle::Direct(b.clone());

    let a = owner(72, &files, true).await;
    let head_a = person_files::folder_head(&a.d, &a.folder).await.expect("A's folder is versioned");
    share_folder(&a, &b_pid).await;
    assert_eq!(a.ctx.connect_to(&ws).await.expect("A reaches B"), b_pid);
    let ours = keep_on_b(&db, &a).await;

    // ── Stop B inside the byte pass: every name here, some bytes, not all.
    let named = within(BUDGET, || async {
        person_files::read_own_folder(&db, &ours).await.is_ok_and(|l| l.files.len() == N)
            && held_on(&db, &ours, &rels).await > 0
    })
    .await;
    assert!(named.is_some(), "B's pull never listed the {N} files, or no file's bytes arrived");
    backend.stop_backend_peer(b_pid.clone()).expect("stop");
    let held_at_stop = held_on(&db, &ours, &rels).await;
    let head_b = person_files::folder_head(&db, &ours).await.expect("B's copy has a head after the pull");
    eprintln!("[measure] stopped B {:?} after keeping: {held_at_stop}/{N} files' bytes held", named.unwrap());
    assert!(
        held_at_stop < N,
        "INCONCLUSIVE: the byte pass finished before the stop ({held_at_stop}/{N}); this run did not restart B mid-sweep"
    );
    drop(db);
    drop(b);

    // ── B again, on the same SQLite tree. A redials: the port is new.
    let (b, ws) = start_b(&backend, &b_pid).await;
    let db = DispatchHandle::Direct(b.clone());
    assert_eq!(a.ctx.connect_to(&ws).await.expect("A reaches B again"), b_pid);
    let done = within(BUDGET, || held_on(&db, &ours, &rels).map(|n| n == N)).await;
    assert!(done.is_some(), "B restarted mid-sweep did not complete it: {}/{N}", held_on(&db, &ours, &rels).await);
    eprintln!("[measure] after the restart, every file held in {:?}", done.unwrap());

    for (rel, body) in &bodies {
        assert_eq!(bytes_on(&db, &ours, rel).await.as_deref(), Some(body.as_slice()), "{rel}: the bytes B holds are not A's");
    }
    assert_eq!(person_files::folder_head(&a.d, &a.folder).await.as_deref(), Some(head_a.as_str()), "A's head moved");
    assert_eq!(person_files::folder_head(&db, &ours).await.as_deref(), Some(head_b.as_str()), "B's head moved: the resume wrote a version, it did not just hold bytes");

    drop(a.files);
    backend.stop_backend_peer(b_pid).expect("stop");
}

/// ⭐ **`FILES-SWEEP-RETRIES`** (`APP-CONVENTION-FILES` Am. 10, *the falsifier
/// for A10-1's timer*): *the holder refuses or drops one file's `get-request`;
/// with no further write to the folder, the follower's next run fetches it.*
///
/// ⚠ **Refused here is EVERY file's request, not one file's**: A serves no
/// `app/files` at first, so the byte road answers no handler. `files-handler`
/// has no seam to refuse one path, and planting one in it for a test would
/// gate a handler nobody ships. What this falsifies is the same: B's first run
/// ends with the records and none of the bytes, nothing is written to A's
/// folder afterwards, and the bytes arrive on a LATER run, which only B's
/// 30 s timer can start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_sweep_retries_a_refused_file_arrives_on_a_later_run_with_no_new_write() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("retry-test".into())).expect("create"), "peer_id");
    let (b, ws) = start_b(&backend, &b_pid).await;
    let db = DispatchHandle::Direct(b.clone());

    let mut a = owner(73, &[("notes.md", b"refused once")], false).await;
    share_folder(&a, &b_pid).await;
    assert_eq!(a.ctx.connect_to(&ws).await.expect("A reaches B"), b_pid);
    let ours = keep_on_b(&db, &a).await;

    // ── Run 1: the records arrive, the bytes are refused, and B says so.
    let status_path = app_paths::folder_sync_status_path(APP_ID, &b_pid, &ours);
    let first = within(BUDGET, || {
        let s = b.store().get(&status_path).and_then(|e| entity_browser_files_host::folder_sync::Status::from_entity(&e));
        async move { s.is_some_and(|s| s.files == 1 && !s.kept) }
    })
    .await;
    assert!(first.is_some(), "B's first run did not record a folder with its file missing");
    assert!(bytes_on(&db, &ours, "notes.md").await.is_none(), "the bytes arrived with no handler at A: nothing was refused");
    let head_a = person_files::folder_head(&a.d, &a.folder).await.expect("A's head");
    eprintln!("[measure] run 1 ended {:?} after keeping, bytes refused", first.unwrap());

    // ── A starts serving its files. No write to the folder.
    a.files = Some(install_files(&a.ctx).await);
    let served_at = Instant::now();

    let later = within(Duration::from_secs(45), || bytes_on(&db, &ours, "notes.md").map(|b| b.as_deref() == Some(&b"refused once"[..]))).await;
    assert!(later.is_some(), "the refused file never arrived on a later run");
    eprintln!("[measure] the refused file arrived {:?} after A started serving", served_at.elapsed());
    assert_eq!(person_files::folder_head(&a.d, &a.folder).await.as_deref(), Some(head_a.as_str()), "A's folder was written to: this run was started by a write, not the timer");

    drop(a.files);
    backend.stop_backend_peer(b_pid).expect("stop");
}

trait MapFut: std::future::Future + Sized {
    fn map<T>(self, f: impl FnOnce(Self::Output) -> T) -> impl std::future::Future<Output = T> {
        async move { f(self.await) }
    }
}
impl<F: std::future::Future> MapFut for F {}
