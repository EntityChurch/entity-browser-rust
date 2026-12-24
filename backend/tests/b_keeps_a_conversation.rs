//! ⭐ **B keeps a conversation with no page and no Chat window** (`B-341` step 2, `DESIGN-2026-12-08-j` §7).
//!
//! A is an enforcing peer that wrote a message in its own tree and shared the conversation with B, as
//! the Chat window's first bind does (`Share::conversation`). B is the native peer, started with no
//! manager. **The only thing that changes on B is its keep record** — *I keep this conversation
//! current, from A* — and B's duty roster (`peer-duties`, the same on every host) takes it from there:
//! `ConversationKind::pass` (`chat-host`) runs the SDK's one entry point over A's tree and holds the message at A's
//! own path in B's store, where the Chat window reads it.
//!
//! Control: with the link open and the grant in place, B holds nothing before the keep record exists,
//! so the hold below is the duty's and not a side effect of connecting.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_sdk_convention::app_paths::{self, conversation_messages_prefix, CONVENTION_NS};
use entity_sdk_convention::chat::{CHAT_MESSAGE_TYPE, CONVERSATION_KEEP_TYPE};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_files::share::{self, Share};
use entity_sdk_port::port::{DirectPeer, HostPeer};
use entity_entity::Entity;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

const BUDGET: Duration = Duration::from_secs(30);
/// ⛔ **Load-bearing**: long enough for a declaration's pass that finds its member unreachable to have
/// ENDED — `remote_read`'s establish ladder retries for ~9 s. Measured 12-09: at 2 s the pass was still
/// retrying when A connected, its retry found the new link, and the falsifier below went GREEN.
const SETTLE: Duration = Duration::from_secs(15);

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

fn empty_record(type_tag: &str) -> Entity {
    Entity::new(type_tag, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).expect("encodes")
}

fn message(body: &str) -> Entity {
    let map = entity_ecf::Value::Map(vec![(entity_ecf::Value::Text("body".into()), entity_ecf::Value::Text(body.into()))]);
    Entity::new(CHAT_MESSAGE_TYPE, entity_ecf::to_ecf(&map)).expect("encodes")
}

async fn within<F: FnMut() -> bool>(budget: Duration, mut done: F) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < budget {
        if done() {
            return Some(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_keeps_a_conversation_it_declares_with_no_page() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("chat-test".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let ws = field(&started, "ws_addr");
    let db = DispatchHandle::Direct(b.clone());
    let b_port = DirectPeer::new(b.clone());

    // ── A: a message in its own tree, and the conversation shared with B (the window's first bind).
    let a = enforcing_peer(91);
    let a_pid = a.peer_id().to_string();
    let da = DispatchHandle::Direct(a.clone());
    let conv = "c-test-1";
    let said = message("hello from A");
    let path = format!("{}{}", conversation_messages_prefix(&a_pid, conv), said.content_hash);
    da.put(path.clone(), said.clone()).await.expect("A writes its message");
    let now = share::now_epoch_ms();
    let s = Share::conversation(&a_pid, conv, &b_pid, now);
    da.put(app_paths::share_path(CONVENTION_NS, &a_pid, &s.id()), share::share_entity(&s).expect("encodes"))
        .await
        .expect("A shares the conversation with B");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&da, &a_pid).await;
    }
    assert_eq!(a.connect_to(&ws).await.expect("A reaches B"), b_pid);

    // ── Control: connected and granted, B keeps nothing it has not declared.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(b_port.read(&path).entity().is_none(), "B held A's message before it declared the conversation");

    // ── B's one change: its keep record.
    let declared = Instant::now();
    db.put(app_paths::conversation_keep_path(CONVENTION_NS, &b_pid, conv, &a_pid), empty_record(CONVERSATION_KEEP_TYPE))
        .await
        .expect("B declares the conversation");

    let took = within(BUDGET, || b_port.read(&path).entity().is_some_and(|e| e.content_hash == said.content_hash)).await;
    assert!(took.is_some(), "B did not hold A's message within {BUDGET:?} of declaring the conversation");
    eprintln!("[measure] keep record -> A's message held on B: {:?}", declared.elapsed());
}

/// ⭐⭐ **`B-342` (1): B holds a kept member's messages when the member's link OPENS, not at the next
/// timer pass** (DX §6.6, the connection event). B declares the conversation while A is unreachable (A
/// listens nowhere, so the declaration's pass looks and finds nobody), and only then does A connect. The
/// next pass the timer would run is minutes away (`START_INTERVAL_MS`, backed off after a quiet pass), so
/// a hold within the budget is the connection event's. Falsifier: `KeptCurrent::look_at_links` not
/// queuing the peer (red: nothing held within the budget).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_holds_a_kept_members_message_when_the_members_link_opens() {
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("chat-link-test".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let ws = field(&started, "ws_addr");
    let db = DispatchHandle::Direct(b.clone());
    let b_port = DirectPeer::new(b.clone());

    let a = enforcing_peer(92);
    let a_pid = a.peer_id().to_string();
    let da = DispatchHandle::Direct(a.clone());
    let conv = "c-test-2";
    let said = message("hello once the link is up");
    let path = format!("{}{}", conversation_messages_prefix(&a_pid, conv), said.content_hash);
    da.put(path.clone(), said.clone()).await.expect("A writes its message");
    let s = Share::conversation(&a_pid, conv, &b_pid, share::now_epoch_ms());
    da.put(app_paths::share_path(CONVENTION_NS, &a_pid, &s.id()), share::share_entity(&s).expect("encodes"))
        .await
        .expect("A shares the conversation with B");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&da, &a_pid).await;
    }

    // ── B declares the conversation while A is unreachable: the declaration's pass finds nobody.
    db.put(app_paths::conversation_keep_path(CONVENTION_NS, &b_pid, conv, &a_pid), empty_record(CONVERSATION_KEEP_TYPE))
        .await
        .expect("B declares the conversation");
    tokio::time::sleep(SETTLE).await;
    assert!(b_port.read(&path).entity().is_none(), "B held A's message with no link to A");
    assert!(!b_port.link_open(&a_pid), "no link to A yet");

    // ── A's link opens.
    let opened = Instant::now();
    assert_eq!(a.connect_to(&ws).await.expect("A reaches B"), b_pid);
    let took = within(BUDGET, || b_port.read(&path).entity().is_some_and(|e| e.content_hash == said.content_hash)).await;
    assert!(took.is_some(), "B did not hold A's message within {BUDGET:?} of A's link opening");
    eprintln!("[measure] A's link opens -> A's message held on B: {:?}", opened.elapsed());
}

/// ⭐⭐ **G2 (`B-294`, `DESIGN-2026-12-10-e` §3.4): B, with no page, holds a member's NEXT message at ring
/// latency.** The declaration's pass runs over the open link and asks the conversation's doorbell before it
/// reads, so once A's first message is held the doorbell is too. A's second message is written then; the
/// duty's next pass of its own is the timer's, ≥ 30 s away (`MIN_INTERVAL_MS`), so a hold within [`RING`]
/// is the doorbell's. Falsified (12-10 (f)) by the kind never asking its doorbell: red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_holds_a_members_next_message_at_ring_latency_with_no_page() {
    const RING: Duration = Duration::from_secs(5);
    let _env = ENV_LOCK.lock().await;
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    isolate(&tmp);

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("chat-ring-test".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B starts");
    let b = backend.peer_context_for_test(&b_pid).expect("B is running");
    let ws = field(&started, "ws_addr");
    let db = DispatchHandle::Direct(b.clone());
    let b_port = DirectPeer::new(b.clone());

    let a = enforcing_peer(93);
    let a_pid = a.peer_id().to_string();
    let da = DispatchHandle::Direct(a.clone());
    let conv = "c-test-3";
    let first = message("the first");
    let first_at = format!("{}{}", conversation_messages_prefix(&a_pid, conv), first.content_hash);
    da.put(first_at.clone(), first.clone()).await.expect("A writes its first message");
    let s = Share::conversation(&a_pid, conv, &b_pid, share::now_epoch_ms());
    da.put(app_paths::share_path(CONVENTION_NS, &a_pid, &s.id()), share::share_entity(&s).expect("encodes"))
        .await
        .expect("A shares the conversation with B");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&da, &a_pid).await;
    }
    assert_eq!(a.connect_to(&ws).await.expect("A reaches B"), b_pid);
    db.put(app_paths::conversation_keep_path(CONVENTION_NS, &b_pid, conv, &a_pid), empty_record(CONVERSATION_KEEP_TYPE))
        .await
        .expect("B declares the conversation");
    let held = within(BUDGET, || b_port.read(&first_at).entity().is_some()).await;
    assert!(held.is_some(), "fixture: B did not hold A's first message within {BUDGET:?}");

    // ── The next message: only a ring brings a pass forward now.
    let next = message("the next");
    let next_at = format!("{}{}", conversation_messages_prefix(&a_pid, conv), next.content_hash);
    let wrote = Instant::now();
    da.put(next_at.clone(), next.clone()).await.expect("A writes its next message");
    let took = within(RING, || b_port.read(&next_at).entity().is_some_and(|e| e.content_hash == next.content_hash)).await;
    eprintln!("[measure] A writes its next message -> held on B: {took:?} (wrote {:?} ago)", wrote.elapsed());
    assert!(took.is_some(), "B did not hold A's next message within {RING:?}: no ring brought its pass forward");
}
