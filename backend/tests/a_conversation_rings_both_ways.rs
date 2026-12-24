//! ⭐⭐ **G1 (`B-294`, `DESIGN-2026-12-10-e` §5): a message reaches the other side by the doorbell's pass,
//! both directions over ONE connection, with no window and no follow.**
//!
//! Two enforcing SDK peers on in-memory transports. A dials B once and nobody dials again, so B's
//! subscription to A and A's ring to B ride the link A opened. Each peer keeps the conversation from the
//! other (its keep record) and shares its own messages with the other, as a Chat window's first bind does;
//! after that, **the only thing running is each peer's duty** (`KeptCurrent` over the conversation kind,
//! ticked on a real clock as B's duty thread ticks it). No window, no `ChatDelivery`, no follow.
//!
//! **Why a hold within [`RING`] is the doorbell's:** after the start-up pass the duty's next pass is the
//! timer's, at least `MIN_INTERVAL_MS` (30 s) away. Each message is written after both doorbells are held,
//! so only a ring can bring its pass forward.
//!
//! **Falsified** (12-10 (f)) by `Doorbells::for_pass` never asking (the kind with no doorbell): red, the
//! first message not held within [`RING`].

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_entity::Entity;
use entity_peer::transport::{Connector, MemoryConnector, MemoryListener, MemoryTransportRegistry};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_chat::kept::ConversationKind;
use entity_sdk_convention::app_paths::{self, conversation_messages_prefix, CONVENTION_NS};
use entity_sdk_convention::chat::{CHAT_MESSAGE_TYPE, CONVERSATION_KEEP_TYPE};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_exchange::kept_current::{HostPorts, KeptCurrent, KeptKind};
use entity_sdk_files::share::{self, Share};
use entity_sdk_port::port::{DirectPeer, HostPeer};

/// A ring's pass over loopback that takes longer than this is a finding; the timer's is ≥ 30 s away.
const RING: Duration = Duration::from_secs(5);
/// Setting up: the start-up pass and both doorbells.
const SETUP: Duration = Duration::from_secs(20);
/// How often the duties look: B's duty thread's `TICK` is 250 ms.
const TICK: Duration = Duration::from_millis(100);

fn peer(seed: u8, dials: &Arc<MemoryTransportRegistry>) -> Arc<PeerContext> {
    let ctx = Arc::new(
        PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
            .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
            .connector(Arc::new(MemoryConnector::new(dials.clone())) as Arc<dyn Connector>)
            .build()
            .expect("the peer builds"),
    );
    ctx.start_engines();
    ctx
}

fn message(body: &str) -> Entity {
    let map = entity_ecf::Value::Map(vec![(entity_ecf::Value::Text("body".into()), entity_ecf::Value::Text(body.into()))]);
    Entity::new(CHAT_MESSAGE_TYPE, entity_ecf::to_ecf(&map)).expect("encodes")
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// `me` shares its messages in `conv` with `other` and keeps `other`'s: a first bind's two records.
async fn bind(me: &Arc<PeerContext>, other: &str, conv: &str) {
    let d = DispatchHandle::Direct(me.clone());
    let pid = me.peer_id().to_string();
    let s = Share::conversation(&pid, conv, other, share::now_epoch_ms());
    d.put(app_paths::share_path(CONVENTION_NS, &pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("shares");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&d, &pid).await;
    }
    let keep = Entity::new(CONVERSATION_KEEP_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).expect("encodes");
    d.put(app_paths::conversation_keep_path(CONVENTION_NS, &pid, conv, other), keep).await.expect("keeps");
}

/// Write `said` as `from`'s message and wait until `to` holds it, ticking both duties meanwhile.
async fn arrives(from: &Arc<PeerContext>, to: &Arc<PeerContext>, conv: &str, said: Entity) -> Option<Duration> {
    let path = format!("{}{}", conversation_messages_prefix(from.peer_id(), conv), said.content_hash);
    let wrote = Instant::now();
    DispatchHandle::Direct(from.clone()).put(path.clone(), said.clone()).await.expect("writes");
    let to = DirectPeer::new(to.clone());
    while wrote.elapsed() < RING {
        if to.read(&path).entity().is_some_and(|e| e.content_hash == said.content_hash) {
            return Some(wrote.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_reaches_the_other_side_by_the_doorbells_pass_both_ways_over_one_connection() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_b = MemoryTransportRegistry::new();
    let (a, b) = (peer(101, &to_b), peer(102, &MemoryTransportRegistry::new()));
    let (a_pid, b_pid) = (a.peer_id().to_string(), b.peer_id().to_string());
    let listener = MemoryListener::bind(b_pid.clone(), to_b.clone()).expect("bind");
    let serving = b.serve(listener);
    let _b_listens = tokio::spawn(async move {
        let _ = serving.await;
    });
    let conv = "c-rings-1";
    bind(&a, &b_pid, conv).await;
    bind(&b, &a_pid, conv).await;
    assert_eq!(a.connect_to(&format!("memory://{b_pid}")).await.expect("A reaches B"), b_pid);

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            use entity_sdk_port::spawn::{install, LocalFuture, Spawner};
            let spawner: Spawner = Rc::new(|f: LocalFuture| {
                tokio::task::spawn_local(f);
            });
            let _spawner = install(spawner);
            let (a_kind, b_kind) = (Rc::new(ConversationKind::new()), Rc::new(ConversationKind::new()));
            let (a_port, b_port) = (DirectPeer::new(a.clone()), DirectPeer::new(b.clone()));
            let kinds = |k: &Rc<ConversationKind>| vec![k.clone() as Rc<dyn KeptKind<HostPorts>>];
            let mut a_duty = KeptCurrent::new(&a_port as &dyn HostPeer, kinds(&a_kind));
            let mut b_duty = KeptCurrent::new(&b_port as &dyn HostPeer, kinds(&b_kind));
            let _ticking = tokio::task::spawn_local(async move {
                loop {
                    for (duty, port) in [(&mut a_duty, &a_port), (&mut b_duty, &b_port)] {
                        if let Some(pass) = duty.plan(port as &dyn HostPeer, now_ms()) {
                            tokio::task::spawn_local(pass);
                        }
                    }
                    tokio::time::sleep(TICK).await;
                }
            });

            let start = Instant::now();
            while (a_kind.ringing(), b_kind.ringing()) != (1, 1) && start.elapsed() < SETUP {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            eprintln!("[measure] both doorbells held: A {} B {} after {:?}", a_kind.ringing(), b_kind.ringing(), start.elapsed());

            let a_to_b = arrives(&a, &b, conv, message("from A, after the doorbells")).await;
            eprintln!("[measure] A -> B by the doorbell's pass: {a_to_b:?}");
            let b_to_a = arrives(&b, &a, conv, message("from B, after the doorbells")).await;
            eprintln!("[measure] B -> A by the doorbell's pass: {b_to_a:?}");
            assert!(a_to_b.is_some(), "B did not hold A's message within {RING:?}: no ring brought its pass forward");
            assert!(b_to_a.is_some(), "A did not hold B's message within {RING:?}: no ring brought its pass forward");
            // B cannot dial A (A listens nowhere), so B's subscription and A's rings rode A's one dial.
            assert_eq!(to_b.dial_count(), 1, "A dialed B more than once");
        })
        .await;
}

/// ⭐ **A doorbell belongs to one connection** (`entity-sdk-chat` `doorbell`): the member restarts (same
/// key, a new engine, so the subscription B held there is gone) and dials B again. B's next pass over the
/// new link sees a new `connected_at` and asks again, so the member's next message still arrives at ring
/// latency. **Nothing raises that pass but the duty**: B accepted A's link, and a responder writes nothing
/// when a link closes normally, so B's liveness record reads `connected` from A's first handshake to its
/// second and only `connected_at` moves. The duty's connection event is keyed on it
/// (`KeepHost::link_epoch`).
///
/// Falsified (12-10 (f)) twice: a held bell never asked again (`Ringing` ⇒ not wanted), and the duty
/// comparing open SETS of links (no pass runs). Each red: the message waits for the timer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_members_restart_renews_the_doorbell_on_the_new_connection() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_b = MemoryTransportRegistry::new();
    let (a, b) = (peer(103, &to_b), peer(104, &MemoryTransportRegistry::new()));
    let (a_pid, b_pid) = (a.peer_id().to_string(), b.peer_id().to_string());
    let listener = MemoryListener::bind(b_pid.clone(), to_b.clone()).expect("bind");
    let serving = b.serve(listener);
    let _b_listens = tokio::spawn(async move {
        let _ = serving.await;
    });
    let conv = "c-rings-2";
    bind(&a, &b_pid, conv).await;
    bind(&b, &a_pid, conv).await;
    assert_eq!(a.connect_to(&format!("memory://{b_pid}")).await.expect("A reaches B"), b_pid);

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            use entity_sdk_port::spawn::{install, LocalFuture, Spawner};
            let spawner: Spawner = Rc::new(|f: LocalFuture| {
                tokio::task::spawn_local(f);
            });
            let _spawner = install(spawner);
            let b_kind = Rc::new(ConversationKind::new());
            let b_port = Rc::new(DirectPeer::new(b.clone()));
            let b_duty = Rc::new(std::cell::RefCell::new(KeptCurrent::new(
                &*b_port as &dyn HostPeer,
                vec![b_kind.clone() as Rc<dyn KeptKind<HostPorts>>],
            )));
            let _ticking = tokio::task::spawn_local({
                let (b_duty, b_port) = (b_duty.clone(), b_port.clone());
                async move {
                    loop {
                        let pass = b_duty.borrow_mut().plan(&*b_port as &dyn HostPeer, now_ms());
                        if let Some(pass) = pass {
                            tokio::task::spawn_local(pass);
                        }
                        tokio::time::sleep(TICK).await;
                    }
                }
            });
            let start = Instant::now();
            while b_kind.ringing() != 1 && start.elapsed() < SETUP {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(b_kind.ringing(), 1, "fixture: B's doorbell on A was not held");
            assert!(arrives(&a, &b, conv, message("before the restart")).await.is_some(), "fixture: the first ring");
            let epoch = || entity_sdk_port::port::connected_at(&*b_port as &dyn HostPeer, &a_pid);
            let first = epoch().expect("fixture: B's record of A's link carries connected_at");

            // ── A restarts: the same key, a fresh engine and store. B's subscription there is gone.
            a.disconnect(&b_pid);
            drop(a);
            tokio::time::sleep(Duration::from_millis(50)).await;
            let a = peer(103, &to_b);
            bind(&a, &b_pid, conv).await;
            assert_eq!(a.connect_to(&format!("memory://{b_pid}")).await.expect("A reaches B again"), b_pid);
            let start = Instant::now();
            while epoch() == Some(first) && start.elapsed() < SETUP {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_ne!(epoch(), Some(first), "fixture: B's record never saw A's second handshake");
            // The duty's connection event: a pass over the new link, which asks the bell again.
            tokio::time::sleep(TICK * 3).await;

            let after = arrives(&a, &b, conv, message("after the restart")).await;
            eprintln!("[measure] after A's restart, A -> B by the doorbell's pass: {after:?}");
            assert!(after.is_some(), "B did not hold A's message within {RING:?} of A's restart: the old connection's doorbell was kept");
        })
        .await;
}
