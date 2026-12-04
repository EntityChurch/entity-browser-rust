//! ⭐⭐ **`FILES-THREE-PEERS`, on the member model** (`PROPOSAL-APP-CONVENTION-FILES`
//! A10-6: *"one folder kept across three peers in a chain, the middle one keeping
//! it with no application loaded; an edit at each end reaches the other end,
//! records and bytes"*; `DESIGN-2026-11-27-s` §5 step 4). The joint run puts
//! workbench-go at C. This is the same chain with C a native peer of ours.
//!
//! **One folder, `files/{id}/`, the same id at all three** (A6-1). The chain is
//! `A — B — C`: B pulls from A and from C, A and C each pull from B. Nobody is
//! its origin; A only made it first. Each holds, as the person's act at that
//! peer, **one member record per peer it pulls from** and **one share** to the
//! peers that pull from it. **A and C both dial B**, the product's shape: B is
//! the one with an address. No window is attached to any of them, and the test
//! drives no pull: B and C **join by their own loops**, from the records alone.
//!
//! Then B is **restarted part way** with an edit made at each end while it is
//! down: its loop resumes from its records, and both edits cross it.
//!
//! And all three end on **one head**: the kernel's half since core-rust's
//! `K-70` fix (`c3ba6f2`), REVISION §4.4.4's tie-break.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_files_host::members;
use entity_browser_files_host::person_files;
use entity_browser_files_host::share::{self, AudienceMember, Share};
use entity_sdk::PeerContext;

/// The loop's first run is 3 s after start, its timer 30 s, and its doorbell
/// seconds. Two hops at the timer alone fit inside this.
const BUDGET: Duration = Duration::from_secs(120);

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

async fn start(backend: &Backend, pid: String) -> Node {
    let started = backend.start_backend_peer(pid.clone(), String::new()).await.expect("starts");
    let ctx = backend.peer_context_for_test(&pid).expect("running");
    Node { d: DispatchHandle::Direct(ctx.clone()), ws: field(&started, "ws_addr"), pid, ctx }
}

async fn node(backend: &Backend, label: &str) -> Node {
    let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
    start(backend, pid).await
}

/// The person's act at `n`: share `files/{folder}/` with `with`, versions on.
/// One share per folder (`Share::id` is the prefix's slug), so every peer that
/// pulls from `n` is in its one audience.
async fn share_to(n: &Node, folder: &str, with: &[&Node]) {
    let now = share::now_epoch_ms();
    let audience = with.iter().map(|w| AudienceMember::direct(&w.pid, now)).collect();
    let s = Share::folder(&n.pid, folder, "Notes", audience, now).with_versions(true);
    n.d.put(app_paths::share_path(APP_ID, &n.pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("the share is written");
}

/// The person's act at `n`: pull `files/{folder}/` from `remote`.
async fn pull_from(n: &Node, folder: &str, remote: &Node) {
    n.d.put(members::member_path(&n.pid, folder, &remote.pid), members::member_entity()).await.expect("the member record is written");
}

async fn bytes_on(n: &Node, folder: &str, rel: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(&n.d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
    person_files::read_bytes(&n.d, folder, &record).await.ok()
}

fn conflict_entities(n: &Node, folder: &str) -> Vec<String> {
    let prefix = entity_browser_files_host::folder_sync::conflicts_prefix(&n.pid, folder);
    n.ctx.store().list(&prefix).into_iter().map(|e| e.path).collect()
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

/// Every one of `files` is at every one of `nodes`, with these bytes.
async fn everywhere(nodes: &[&Node], folder: &str, files: &[(&str, &[u8])]) -> bool {
    for n in nodes {
        for (rel, want) in files {
            if bytes_on(n, folder, rel).await.as_deref() != Some(*want) {
                return false;
            }
        }
    }
    true
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_three_peers_an_edit_at_each_end_reaches_the_other_through_a_headless_b() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let a = node(&backend, "A").await;
    let mut b = node(&backend, "B").await;
    let c = node(&backend, "C").await;

    let folder = person_files::create_folder(&a.d, "Notes").await.expect("a folder").id;
    person_files::place_bytes(&a.d, &folder, "start.md", b"from A at the start", None, None, None).await.expect("placed");

    // ── The chain A — B — C. Shares before any dial (`B-104`).
    share_to(&a, &folder, &[&b]).await;
    share_to(&b, &folder, &[&a, &c]).await;
    share_to(&c, &folder, &[&b]).await;
    pull_from(&a, &folder, &b).await;
    pull_from(&b, &folder, &a).await;
    pull_from(&b, &folder, &c).await;
    pull_from(&c, &folder, &b).await;
    for end in [&a, &c] {
        assert_eq!(end.ctx.connect_to(&b.ws).await.expect("an end dials B"), b.pid);
    }

    // ── B joins from A, and C from B: two hops, by their loops alone.
    let start_md: &[(&str, &[u8])] = &[("start.md", b"from A at the start")];
    let joiners = [&b, &c];
    let joined = within(BUDGET, || everywhere(&joiners, &folder, start_md)).await;
    eprintln!("[measure] B and C joined, records and bytes: {joined:?}");
    assert!(joined.is_some(), "B and C never joined A's folder through the chain");

    // ── An edit at each end reaches the other.
    let t1 = Instant::now();
    person_files::place_bytes(&a.d, &folder, "from-a.md", b"edited at A", None, None, None).await.expect("an edit at A");
    person_files::place_bytes(&c.d, &folder, "from-c.md", b"edited at C", None, None, None).await.expect("an edit at C");
    let both: &[(&str, &[u8])] = &[("from-a.md", b"edited at A"), ("from-c.md", b"edited at C")];
    let all = [&a, &b, &c];
    let crossed = within(BUDGET, || everywhere(&all, &folder, both)).await;
    eprintln!("[measure] an edit at each end, at every peer: {crossed:?} (since the edits {:?})", t1.elapsed());
    assert!(crossed.is_some(), "an edit at one end did not reach the other through B");

    // ── B restarts part way, with an edit at each end while it is down.
    backend.stop_backend_peer(b.pid.clone()).expect("B stops");
    person_files::place_bytes(&a.d, &folder, "while-down-a.md", b"made at A while B was down", None, None, None).await.expect("an edit at A");
    person_files::place_bytes(&c.d, &folder, "while-down-c.md", b"made at C while B was down", None, None, None).await.expect("an edit at C");
    b = start(&backend, b.pid.clone()).await;
    for end in [&a, &c] {
        assert_eq!(end.ctx.connect_to(&b.ws).await.expect("an end dials B again"), b.pid);
    }
    let t2 = Instant::now();
    let after: &[(&str, &[u8])] = &[
        ("start.md", b"from A at the start"),
        ("from-a.md", b"edited at A"),
        ("from-c.md", b"edited at C"),
        ("while-down-a.md", b"made at A while B was down"),
        ("while-down-c.md", b"made at C while B was down"),
    ];
    let all = [&a, &b, &c];
    let resumed = within(BUDGET, || everywhere(&all, &folder, after)).await;
    for n in [&a, &b, &c] {
        eprintln!(
            "[measure] {}: files {:?}, head {:?}",
            &n.pid[..8],
            person_files::read_own_folder(&n.d, &folder).await.map(|l| l.files.into_iter().map(|f| f.rel).collect::<Vec<_>>()),
            person_files::folder_head(&n.d, &folder).await
        );
    }
    eprintln!("[measure] after B's restart, both edits at every peer: {resumed:?} (since the restart {:?})", t2.elapsed());
    assert!(resumed.is_some(), "after B restarted, an edit made while it was down did not cross it");
    let one_head = within(BUDGET, || async {
        let heads = [person_files::folder_head(&a.d, &folder).await, person_files::folder_head(&b.d, &folder).await, person_files::folder_head(&c.d, &folder).await];
        heads[0].is_some() && heads.windows(2).all(|w| w[0] == w[1])
    })
    .await;
    eprintln!("[measure] one head at all three: {one_head:?}");
    assert!(one_head.is_some(), "the chain holds the same files under different heads (K-70's shape)");
    for n in [&a, &b, &c] {
        assert_eq!(conflict_entities(n, &folder), Vec::<String>::new(), "a conflict entity at {}", &n.pid[..8]);
    }

    for n in [a, b, c] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}
