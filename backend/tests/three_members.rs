//! ⭐⭐⭐ **`FILES-THREE-MEMBERS`, run by B's own loop** (`DESIGN-2026-11-27-s` §5 step 3).
//!
//! The parts-only gate (`src/domain/files/three_members_tests.rs`) showed the
//! model converges when a test drives the pulls. This is the same ring with
//! **three real backend peers, each running its own folder loop on its own duty
//! thread, and no pull driven by the test.** Each peer holds:
//!
//! - one **member record**, `folder-members/{id}/{the peer before it in the ring}`,
//!   which is the person's act at that peer (`members`), and
//! - one **share** of `files/{id}/`, versions on, with the peer after it, so that
//!   peer's pull is granted.
//!
//! A creates the folder. B and C hold nothing under `files/{id}/` at the start:
//! **their loops join it**, from the member record alone. Then each edits a
//! different file, and every edit must reach every member, records and bytes,
//! with one head and no conflict entity.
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
/// seconds. Two hops of the ring at the timer alone fit inside this.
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

async fn node(backend: &Backend, label: &str) -> Node {
    let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(pid.clone(), String::new()).await.expect("starts");
    let ctx = backend.peer_context_for_test(&pid).expect("running");
    Node { d: DispatchHandle::Direct(ctx.clone()), ws: field(&started, "ws_addr"), pid, ctx }
}

/// The person's act at `n`: share `files/{folder}/` with `with`, versions on.
async fn share_to(n: &Node, folder: &str, with: &str) {
    let now = share::now_epoch_ms();
    let s = Share::folder(&n.pid, folder, "Notes", vec![AudienceMember::direct(with, now)], now).with_versions(true);
    n.d.put(app_paths::share_path(APP_ID, &n.pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("the share is written");
}

/// The person's act at `n`: pull `files/{folder}/` from `remote`.
async fn pull_from(n: &Node, folder: &str, remote: &str) {
    n.d.put(members::member_path(&n.pid, folder, remote), members::member_entity()).await.expect("the member record is written");
}

async fn bytes_on(n: &Node, folder: &str, rel: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(&n.d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
    person_files::read_bytes(&n.d, folder, &record).await.ok()
}

/// Every `(rel, bytes)` at `n` holds, or `None` if a listed file's bytes are not here.
async fn everything_on(n: &Node, folder: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let listing = person_files::read_own_folder(&n.d, folder).await.ok()?;
    let mut out = Vec::new();
    for f in listing.files {
        out.push((f.rel.clone(), person_files::read_bytes(&n.d, folder, &f.record).await.ok()?));
    }
    Some(out)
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

/// ✅ Records and bytes: every edit at every member, with no conflict entity.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_three_members_by_their_own_loops_three_edits_apart_reach_every_member() {
    ring_of_three(false).await;
}

/// ⛔ **One head: RED on some runs, and the defect is the kernel's (`K-70`).**
/// Members whose folders are identical can hold different version entries
/// (each mints its own commit after a pull). `EXTENSION-REVISION` §4.4.4's
/// content-identity check then takes `winner = max(local_head, remote_head)`
/// and moves the head to it, so the largest travels round the ring. core-rust's
/// `merge` answers `converged_identical` **without moving the head**, so three
/// members with one folder keep three heads for good (measured: 120 s, every
/// pull `converged_identical` or `already_ahead`, three heads). A host must not
/// move the head itself (F-11: no convergence walk of its own).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "K-70: core-rust merge returns converged_identical without REVISION 4.4.4's max() tie-break"]
async fn files_three_members_by_their_own_loops_hold_one_head() {
    ring_of_three(true).await;
}

async fn ring_of_three(one_head: bool) {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let a = node(&backend, "A").await;
    let b = node(&backend, "B").await;
    let c = node(&backend, "C").await;

    let folder = person_files::create_folder(&a.d, "Notes").await.expect("a folder").id;
    person_files::place_bytes(&a.d, &folder, "start.md", b"from A at the start", None, None, None).await.expect("placed");

    // ── The ring A <- C, B <- A, C <- B: each pulls from the one before it, and
    // shares with the one after it. Shares before any dial (`B-104`).
    for (n, before, after) in [(&a, &c, &b), (&b, &a, &c), (&c, &b, &a)] {
        share_to(n, &folder, &after.pid).await;
        pull_from(n, &folder, &before.pid).await;
    }
    for (n, before) in [(&a, &c), (&b, &a), (&c, &b)] {
        assert_eq!(n.ctx.connect_to(&before.ws).await.expect("dials the peer it pulls from"), before.pid);
    }

    // ── B and C join by their own loops: A's file arrives at both.
    let t0 = Instant::now();
    let joined = within(BUDGET, || async { bytes_on(&b, &folder, "start.md").await.is_some() && bytes_on(&c, &folder, "start.md").await.is_some() }).await;
    eprintln!("[measure] both joined, records and bytes: {joined:?}");
    assert!(joined.is_some(), "B and C never joined A's folder from their member records");
    assert_eq!(
        person_files::read_own_entity(&b.d, &person_files::folder_record_path(&b.pid, &folder)).await.expect("read").map(|e| e.content_hash),
        person_files::read_own_entity(&a.d, &person_files::folder_record_path(&a.pid, &folder)).await.expect("read").map(|e| e.content_hash),
        "B's folder record is not A's: the folder record travels with the folder"
    );
    let _ = t0;

    // ── Three edits apart.
    let t1 = Instant::now();
    for (n, rel) in [(&a, "from-a.md"), (&b, "from-b.md"), (&c, "from-c.md")] {
        person_files::place_bytes(&n.d, &folder, rel, format!("written at {rel}").as_bytes(), None, None, None).await.expect("an edit");
    }
    let want: Vec<(String, Vec<u8>)> = ["from-a.md", "from-b.md", "from-c.md"]
        .iter()
        .map(|rel| (rel.to_string(), format!("written at {rel}").into_bytes()))
        .chain(std::iter::once(("start.md".to_string(), b"from A at the start".to_vec())))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_iter()
        .collect();
    let all = within(BUDGET, || {
        let want = want.clone();
        let (a, b, c) = (&a, &b, &c);
        let folder = folder.clone();
        async move {
            for n in [a, b, c] {
                if everything_on(n, &folder).await.as_ref() != Some(&want) {
                    return false;
                }
            }
            let heads = [
                person_files::folder_head(&a.d, &folder).await,
                person_files::folder_head(&b.d, &folder).await,
                person_files::folder_head(&c.d, &folder).await,
            ];
            heads.iter().all(Option::is_some) && (!one_head || heads.windows(2).all(|w| w[0] == w[1]))
        }
    })
    .await;
    for n in [&a, &b, &c] {
        eprintln!(
            "[measure] {}: files {:?}, head {:?}",
            &n.pid[..8],
            everything_on(n, &folder).await.map(|v| v.into_iter().map(|(r, _)| r).collect::<Vec<_>>()),
            person_files::folder_head(&n.d, &folder).await
        );
    }
    eprintln!("[measure] every edit at every member (one head asked: {one_head}): {all:?} (since the edits {:?})", t1.elapsed());
    assert!(all.is_some(), "the three edits did not reach every member (one head asked: {one_head})");
    for n in [&a, &b, &c] {
        assert_eq!(conflict_entities(n, &folder), Vec::<String>::new(), "a conflict entity at {}", &n.pid[..8]);
    }

    for n in [a, b, c] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}
