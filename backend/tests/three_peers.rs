//! ⭐⭐ **`FILES-THREE-PEERS`, all three ours** (`PROPOSAL-APP-CONVENTION-FILES`
//! §gates: *"one folder kept across three peers in a chain, the middle one
//! keeping it with no application loaded; an edit at each end reaches the other
//! end, records and bytes"*). The joint run puts workbench-go at C. This is
//! the same chain with C a second native peer of ours, so the joint run starts
//! from a measured baseline and not a guess.
//!
//! The chain: **A owns the folder → B keeps A's → C keeps B's copy.** Each is
//! a backend peer running its own loop on its own duty thread. A and C both
//! **dial B**, the product's shape: B is the one with an address. A window (an
//! enforcing SDK peer, manager of B and C) asks B and then C to keep, through
//! `app/folder-sync:keep`, and leaves. B's share of its copy to C is written in
//! B's own tree, the person's act on B; no surface makes it yet.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_files_host::folder_sync;
use entity_browser_files_host::person_files::{self, SharedFolder};
use entity_browser_files_host::share::{self, AudienceMember, Share};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// One hop is ~3 s (B's first-sync delay plus a pull and a byte pass); two
/// hops and the discovery between them fit well inside this.
const BUDGET: Duration = Duration::from_secs(60);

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

struct Node {
    pid: String,
    ctx: Arc<PeerContext>,
    d: DispatchHandle,
    ws: String,
}

async fn node(backend: &Backend, label: &str, manager: &str) -> Node {
    let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(pid.clone(), manager.to_string()).await.expect("starts");
    let ctx = backend.peer_context_for_test(&pid).expect("running");
    Node { d: DispatchHandle::Direct(ctx.clone()), ws: field(&started, "ws_addr"), pid, ctx }
}

/// `owner` shares `folder` with `with`, versions on: the person's act on `owner`.
async fn share_to(owner: &Node, folder: &str, with: &str) {
    let now = share::now_epoch_ms();
    let s = Share::folder(&owner.pid, folder, "Notes", vec![AudienceMember::direct(with, now)], now).with_versions(true);
    owner
        .d
        .put(app_paths::share_path(APP_ID, &owner.pid, &s.id()), share::share_entity(&s).expect("encodes"))
        .await
        .expect("the share is written");
}

/// `owner`'s existing share of `folder` gains `who`: the person's act on `owner`.
async fn add_member(owner: &Node, folder: &str, who: &str) {
    let now = share::now_epoch_ms();
    let id = Share::folder(&owner.pid, folder, "x", vec![], now).id();
    let path = app_paths::share_path(APP_ID, &owner.pid, &id);
    let existing = person_files::read_own_entity(&owner.d, &path).await.expect("read").expect("a share-back is there");
    let s = share::codec::decode_share(&existing, &owner.pid).expect("decodes").with_member(who, now).expect("a member is added");
    owner.d.put(path, share::share_entity(&s).expect("encodes")).await.expect("the share is written");
}

async fn bytes_on(d: &DispatchHandle, folder: &str, rel: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
    person_files::read_bytes(d, folder, &record).await.ok()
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
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

fn kept_list(n: &Node) -> Vec<(String, folder_sync::Kept)> {
    folder_sync::list_kept(&entity_browser_files_host::port::DirectPeer::new(n.ctx.clone()), &n.pid)
}

/// ✅ **Green today:** both first keeps, and an edit at A reaches C through B.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_three_peers_an_edit_at_a_reaches_c() {
    chain(false).await;
}

/// ⛔ **RED today, and it is the Q-B finding** (`DESIGN-2026-11-27-j` §7b):
/// a folder follows ONE peer. B's copy is kept from A, so when B discovers C's
/// copy of it (`copies_of_ours=1`) it skips it as occupied, and an edit at C
/// stops at C. Un-ignore when a folder may follow more than one peer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Q-B: a kept folder follows one peer; an edit at C never reaches B"]
async fn files_three_peers_an_edit_at_c_reaches_a() {
    chain(true).await;
}

async fn chain(c_to_a_gate: bool) {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let window = enforcing_peer(91);
    let wpid = window.peer_id().to_string();
    let backend = Backend::load();
    let a = node(&backend, "A", "").await;
    let b = node(&backend, "B", &wpid).await;
    let c = node(&backend, "C", &wpid).await;

    // ── A's folder, shared with B.
    let folder = person_files::create_folder(&a.d, "Notes").await.expect("a folder").id;
    person_files::place_bytes(&a.d, &folder, "start.md", b"from A at the start", None, None, None).await.expect("placed");
    share_to(&a, &folder, &b.pid).await;
    assert_eq!(a.ctx.connect_to(&b.ws).await.expect("A reaches B"), b.pid);
    assert_eq!(c.ctx.connect_to(&b.ws).await.expect("C reaches B"), b.pid);

    // ── The window asks B to keep A's folder.
    assert_eq!(window.connect_to(&b.ws).await.expect("window reaches B"), b.pid);
    let wd = DispatchHandle::Direct(window.clone());
    let shared = |owner: &str, id: &str| SharedFolder {
        owner: owner.into(),
        folder_id: id.into(),
        label: "Notes".into(),
        versions: true,
        copy_of: None,
        unsettled: false,
    };
    let t0 = Instant::now();
    let on_b = folder_sync::ask_to_keep(&wd, &b.pid, &shared(&a.pid, &folder)).await.expect("B is asked");
    let hop1 = within(BUDGET, || async { let x = bytes_on(&b.d, &on_b, "start.md").await; x.is_some() }).await;
    assert!(hop1.is_some(), "A -> B: B never kept A's folder");
    eprintln!("[measure] A -> B, first keep: {:?}", t0.elapsed());

    // ── B shares its copy with C as well; the window asks C to keep it. ONE
    // share per folder (`Share::id` is the prefix's slug), so C joins the
    // audience of B's share-back to A, never a second share at the same path.
    add_member(&b, &on_b, &c.pid).await;
    assert_eq!(window.connect_to(&c.ws).await.expect("window reaches C"), c.pid);
    let t1 = Instant::now();
    let on_c = folder_sync::ask_to_keep(&wd, &c.pid, &shared(&b.pid, &on_b)).await.expect("C is asked");
    let hop2 = within(BUDGET, || async { let x = bytes_on(&c.d, &on_c, "start.md").await; x.is_some() }).await;
    assert!(hop2.is_some(), "B -> C: C never kept B's copy");
    eprintln!("[measure] B -> C, first keep: {:?}", t1.elapsed());
    window.disconnect(&b.pid);
    window.disconnect(&c.pid);

    // ── An edit at A reaches C.
    let t2 = Instant::now();
    person_files::place_bytes(&a.d, &folder, "from-a.md", b"edited at A", None, None, None).await.expect("placed");
    let a_to_c = within(BUDGET, || async { let x = bytes_on(&c.d, &on_c, "from-a.md").await; x.as_deref() == Some(&b"edited at A"[..]) }).await;
    eprintln!("[measure] edit at A -> on C: {a_to_c:?}");

    assert!(a_to_c.is_some(), "an edit at A did not reach C through B");
    assert!(
        within(BUDGET, || async { !kept_list(&a).is_empty() }).await.is_some(),
        "A never followed B's copy back: the pair at A-B is one-way"
    );
    if !c_to_a_gate {
        for n in [a, b, c] {
            backend.stop_backend_peer(n.pid).expect("stop");
        }
        return;
    }

    // ── An edit at C reaches A.
    let t3 = Instant::now();
    person_files::place_bytes(&c.d, &on_c, "from-c.md", b"edited at C", None, None, None).await.expect("placed");
    let c_to_b = within(BUDGET, || async { let x = bytes_on(&b.d, &on_b, "from-c.md").await; x.is_some() }).await;
    eprintln!("[measure] edit at C -> on B: {c_to_b:?} (since the edit {:?})", t3.elapsed());
    let c_to_a = within(Duration::from_secs(10), || async { let x = bytes_on(&a.d, &folder, "from-c.md").await; x.is_some() }).await;
    eprintln!("[measure] edit at C -> on A: {c_to_a:?}");

    for n in [&a, &b, &c] {
        eprintln!("[measure] keep records on {}: {:?}", &n.pid[..8], kept_list(n).iter().map(|(id, k)| (id[..8].to_string(), k.from[..8].to_string())).collect::<Vec<_>>());
    }
    let _ = t2;
    assert!(c_to_a.is_some(), "an edit at C did not reach A through B");

    for n in [a, b, c] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}
