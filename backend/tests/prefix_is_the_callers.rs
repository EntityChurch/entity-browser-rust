//! ⭐⭐ **`FILES-PREFIX-IS-THE-CALLERS`** (`PROPOSAL-APP-CONVENTION-FILES` §gates, A7-2;
//! `DESIGN-2026-11-27-s` §5 step 6).
//!
//! *(b) the receiver holds `files/{X}/`. A share record or offer naming `files/{X}/`
//! arrives and is processed by the host at the receiver. Nothing is bound under the
//! receiver's `files/{X}/` and its head is unchanged until the caller dispatches a
//! `pull` with that `prefix`. **(b) is the falsifier for A7-2.***
//!
//! *(a) a caller pulls `files/{id}/` with `prefix` = `remote_prefix` from a remote
//! whose history of it shares no ancestor. The merge applies the folder's merge
//! rule, and no identity check runs.*
//!
//! R is the receiver and holds `files/{X}/`, running its own loop on its duty
//! thread. S is another backend peer, which dials R. Two shapes of (b), one per
//! test:
//!
//! - **the same id**: S holds its own, unrelated `files/{X}/` and shares it with R.
//!   Then (a): R's person writes the member record, and the pull grafts.
//! - **the old copy model's road**: R shares `files/{X}/` with S, and S shares a
//!   folder of its own claiming to be a `copy_of` R's X — written as raw bytes,
//!   because our own types no longer have the field. A host that derives a
//!   pairing from that claim binds S's folder under R's X. A7-2's last sentence
//!   bars it, and `B-215` was ours doing exactly that.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_sdk_convention::app_paths::{self, CONVENTION_NS};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_files::members;
use entity_sdk_files::person_files;
use entity_sdk_files::share::{self, AudienceMember, Share};
use entity_sdk::PeerContext;

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long R's host is watched doing nothing. The loop's first run is 3 s after
/// start and its timer 30 s, and each run asks the peers we share with what they
/// share back, so this covers at least two passes.
const WATCH: Duration = Duration::from_secs(40);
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

/// `n` holds a folder at `id` of its own: versions on, its own label, one file.
async fn own_folder_at(n: &Node, id: &str, label: &str, rel: &str, bytes: &[u8]) {
    assert!(matches!(person_files::enable_versioning(&n.d, id).await, person_files::VersioningState::On), "versions on");
    n.d.put(person_files::folder_record_path(&n.pid, id), person_files::Folder::labelled(label).to_entity().expect("encodes")).await.expect("the record");
    person_files::place_bytes(&n.d, id, rel, bytes, None, None, None).await.expect("placed");
}

async fn write_share(n: &Node, s: &Share) {
    n.d.put(app_paths::share_path(CONVENTION_NS, &n.pid, &s.id()), share::share_entity(s).expect("encodes")).await.expect("the share is written");
}

fn share_of(n: &Node, folder: &str, with: &Node) -> Share {
    let now = share::now_epoch_ms();
    Share::folder(&n.pid, folder, "Shared", vec![AudienceMember::direct(&with.pid, now)], now).with_versions(true)
}

/// `share`, with a `copy_of {peer, folder}` key added to its bytes: the claim as a
/// remote would send it.
async fn write_claim(n: &Node, share: &Share, peer: &str, folder: &str) {
    use entity_ecf::{text, Value};
    let entity = share::share_entity(share).expect("encodes");
    let Value::Map(mut fields) = ciborium::from_reader::<Value, _>(entity.data.as_slice()).expect("a map") else { panic!("a share is a map") };
    fields.push((text("copy_of"), Value::Map(vec![(text("peer"), text(peer.to_string())), (text("folder"), text(folder.to_string()))])));
    let claim = entity_entity::Entity::new(&entity.entity_type, entity_ecf::to_ecf(&Value::Map(fields))).expect("re-encodes");
    n.d.put(app_paths::share_path(CONVENTION_NS, &n.pid, &share.id()), claim).await.expect("the claim is written");
}

async fn rels_on(n: &Node, folder: &str) -> Vec<String> {
    person_files::read_own_folder(&n.d, folder).await.map(|l| l.files.into_iter().map(|f| f.rel).collect()).unwrap_or_default()
}

fn conflict_entities(n: &Node, folder: &str) -> Vec<String> {
    let prefix = entity_sdk_files::folder_sync::conflicts_prefix(&n.pid, folder);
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

/// R's `files/{x}/` for `WATCH`: the first moment its head or its listing moves.
async fn r_is_left_alone(r: &Node, x: &str) -> Result<(), String> {
    let head = person_files::folder_head(&r.d, x).await;
    let rels = rels_on(r, x).await;
    let moved = within(WATCH, || async { person_files::folder_head(&r.d, x).await != head || rels_on(r, x).await != rels }).await;
    match moved {
        None => Ok(()),
        Some(at) => Err(format!(
            "after {at:?}: head {head:?} -> {:?}, files {rels:?} -> {:?}",
            person_files::folder_head(&r.d, x).await,
            rels_on(r, x).await
        )),
    }
}

/// ✅ (b) with the same id, then (a).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_prefix_is_the_callers_a_share_of_the_same_id_binds_nothing_until_the_caller_pulls() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let r = node(&backend, "R").await;
    let s = node(&backend, "S").await;

    let x = person_files::create_folder(&r.d, "R's folder").await.expect("a folder").id;
    person_files::place_bytes(&r.d, &x, "r.md", b"R's own", None, None, None).await.expect("placed");
    own_folder_at(&s, &x, "S's folder", "s.md", b"S's own").await;
    write_share(&r, &share_of(&r, &x, &s)).await;
    write_share(&s, &share_of(&s, &x, &r)).await;
    assert_eq!(s.ctx.connect_to(&r.ws).await.expect("S dials R"), r.pid);

    // ── (b): S's share naming files/{X}/ is at R's host for two loop passes.
    let left = r_is_left_alone(&r, &x).await;
    eprintln!("[measure] (b) same id: R's folder left alone for {WATCH:?}: {left:?}");
    assert!(left.is_ok(), "(b) a share of the same id bound something under R's files/{{X}}/ with no pull by R's caller: {left:?}");

    // ── (a): R's person pulls it. Two histories with no common ancestor: no
    // merge base, so no rule record decides (R-4); the two labels collide and
    // the sync settles the folder's own record as the merge left it (`B-362`
    // R3), and no identity check refuses the graft.
    r.d.put(members::member_path(&r.pid, &x, &s.pid), members::member_entity()).await.expect("the member record");
    let grafted = within(BUDGET, || async { rels_on(&r, &x).await == ["r.md", "s.md"] }).await;
    eprintln!("[measure] (a) after R's caller pulled: {grafted:?}, files {:?}", rels_on(&r, &x).await);
    assert!(grafted.is_some(), "(a) the caller's pull from an unrelated history of the same id did not graft both files");
    let label = person_files::read_own_entity(&r.d, &person_files::folder_record_path(&r.pid, &x)).await.expect("read").expect("a record");
    eprintln!("[measure] (a) R's folder record after the graft: {:?}", person_files::Folder::from_entity(&label).map(|f| f.label));
    assert_eq!(conflict_entities(&r, &x), Vec::<String>::new(), "(a) a conflict entity at R: the folder's own record is settled by the sync, and no file collided");

    for n in [r, s] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}

/// ⛔ (b) on the copy model's road: a remote's `copy_of` claim names R's folder.
///
/// **Was RED, and the defect was ours (`B-215`).** The copy model's follow-back
/// (`folder_sync::discover_follow_backs`) took S's claim, wrote a `kept-folders`
/// record at R and pulled S's folder into R's X: measured, `graft.md` under R's
/// `files/{X}/` 6.5 s after S dialed. Step 7 of `DESIGN-2026-11-27-s` retired that
/// road. A host that brings any discovery pass back fails here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_prefix_is_the_callers_a_copy_of_claim_binds_nothing_under_the_receivers_folder() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);
    let backend = Backend::load();
    let r = node(&backend, "R").await;
    let s = node(&backend, "S").await;

    let x = person_files::create_folder(&r.d, "R's folder").await.expect("a folder").id;
    person_files::place_bytes(&r.d, &x, "r.md", b"R's own", None, None, None).await.expect("placed");
    let y = person_files::create_folder(&s.d, "S's folder").await.expect("a folder").id;
    person_files::place_bytes(&s.d, &y, "graft.md", b"S's, claiming to be a copy of R's", None, None, None).await.expect("placed");
    write_share(&r, &share_of(&r, &x, &s)).await;
    write_claim(&s, &share_of(&s, &y, &r), &r.pid, &x).await;
    assert_eq!(s.ctx.connect_to(&r.ws).await.expect("S dials R"), r.pid);

    let left = r_is_left_alone(&r, &x).await;
    eprintln!("[measure] (b) copy_of claim: R's folder left alone for {WATCH:?}: {left:?}");
    assert!(left.is_ok(), "(b) S's copy_of claim bound S's folder under R's files/{{X}}/ with no act at R: {left:?}");

    for n in [r, s] {
        backend.stop_backend_peer(n.pid).expect("stop");
    }
}
