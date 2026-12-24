//! ⭐⭐ **`B-415`: a room is found where it was shared, joined, and heard — on enforcing peers.**
//!
//! A holds a three-member room (A, B, C) the way *New group* does (`entity_sdk_chat::room::hold`), and its
//! shares become grants (`reconcile_pass`, the app's `ShareSync`). B dials A and finds the room by asking A
//! what A shared with it (`rooms_shared_with`, what the bell's producer asks), joins it (`room::join`, what
//! an invitation's *Open* runs), and then A's message in the room reaches B by B's duty alone. D, who is
//! connected to A and is not in the room, is shown nothing.
//!
//! What this holds that no single-peer gate can: that the genesis share's GRANT lets a member list A's
//! shares and read the genesis under enforcement (`debug_open_grants: false`), that a stranger's listing
//! does not carry the room, and that a joined room's keeps are the ones the conversation kind passes over.
//!
//! **Falsified** (12-19 (f)): `genesis_share` naming nobody (an empty audience) ⇒ B's listing has no room,
//! red at the find.
//!
//! ⭐ **The second test: one member who is away delays nobody** (`B-417`). Measured 12-19 (f) at ~9 s, the dial
//! ladder (65 ms with no absent member): `entity_sdk::keep::KeptCurrent::plan` ran one pass at a time and a pass
//! ended with its slowest subject. Fixed in core-rust `70d6d0fc` (one pass at a time per subject, CR-19f-1, their
//! `-20-a`); un-ignored at the pin that carries it.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_entity::Entity;
use entity_peer::transport::{Connector, MemoryConnector, MemoryListener, MemoryTransportRegistry};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_chat::kept::ConversationKind;
use entity_sdk_chat::records::Conversation;
use entity_sdk_chat::room;
use entity_sdk_convention::app_paths::conversation_messages_prefix;
use entity_sdk_convention::chat::CHAT_MESSAGE_TYPE;
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_exchange::kept_current::{HostPorts, KeptCurrent, KeptKind};
use entity_sdk_files::share;
use entity_sdk_port::port::{DirectPeer, HostPeer};

/// The first test's bound: past the dial ladder of the absent member's pass (above), and short of the
/// timer's next pass (≥ 30 s), so a hold within it is still a ring's.
const HEARD: Duration = Duration::from_secs(20);
/// What a ring costs over loopback with nobody away (65 ms measured): the second test's bound.
const RING: Duration = Duration::from_secs(2);
const SETUP: Duration = Duration::from_secs(20);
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

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

fn message(body: &str) -> Entity {
    let map = entity_ecf::Value::Map(vec![(entity_ecf::Value::Text("body".into()), entity_ecf::Value::Text(body.into()))]);
    Entity::new(CHAT_MESSAGE_TYPE, entity_ecf::to_ecf(&map)).expect("encodes")
}

/// The app's `ShareSync`, run to quiescence: every share's grant written.
async fn grants_from_shares(p: &Arc<PeerContext>) {
    let d = DispatchHandle::Direct(p.clone());
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&d, p.peer_id()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_finds_the_room_where_it_was_shared_joins_it_and_hears_it() {
    let heard = room_of_three(111).await;
    assert!(heard.is_some(), "B did not hold A's message in the room within {HEARD:?}");
}

/// A member who is away does not hold another member's ring behind its own dial ladder (`B-417`, module doc).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_who_is_away_does_not_delay_the_others() {
    let heard = room_of_three(121).await;
    assert!(heard.is_some_and(|d| d < RING), "A's message reached B after {heard:?}, not within a ring's {RING:?}");
}

/// The room A, B and C (C absent), B joined; how long A's message in it took to reach B.
async fn room_of_three(seed: u8) -> Option<Duration> {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_a = MemoryTransportRegistry::new();
    let (a, b, d) = (peer(seed, &MemoryTransportRegistry::new()), peer(seed + 1, &to_a), peer(seed + 3, &to_a));
    // C never runs: it is a member A names, and the room must hold with it absent.
    let c_pid = peer(seed + 2, &MemoryTransportRegistry::new()).peer_id().to_string();
    let (a_pid, b_pid, d_pid) = (a.peer_id().to_string(), b.peer_id().to_string(), d.peer_id().to_string());
    let listener = MemoryListener::bind(a_pid.clone(), to_a.clone()).expect("bind");
    let serving = a.serve(listener);
    let _a_listens = tokio::spawn(async move {
        let _ = serving.await;
    });

    // ── A: *New group* with B and C.
    let genesis = Conversation::room(a_pid.clone(), [b_pid.clone(), c_pid.clone()], 1_766_000_000_000).titled("Weekend");
    let id = room::hold(DispatchHandle::Direct(a.clone()), a_pid.clone(), genesis.clone(), 1).await.expect("A holds the room");
    grants_from_shares(&a).await;

    // ── B: connected to A, asks what A shared with it.
    assert_eq!(b.connect_to(&format!("memory://{a_pid}")).await.expect("B reaches A"), a_pid);
    let b_dispatch = DispatchHandle::Direct(b.clone());
    let found = room::rooms_shared_with(&b_dispatch, &a_pid, &b_pid).await.expect("A answers B");
    assert_eq!(found.len(), 1, "B finds exactly the room A shared: {found:?}");
    assert_eq!((found[0].conversation_id.as_str(), &found[0].room), (id.as_str(), &genesis), "verified, as A made it");

    // ── D: connected to A, in no room, is shown none.
    assert_eq!(d.connect_to(&format!("memory://{a_pid}")).await.expect("D reaches A"), a_pid);
    // A shared nothing with D, so A refuses D's listing outright (403): shown nothing either way.
    match room::rooms_shared_with(&DispatchHandle::Direct(d.clone()), &a_pid, &d_pid).await {
        Ok(stranger) => assert!(stranger.is_empty(), "a peer not in the room was shown it: {stranger:?}"),
        Err(refused) => eprintln!("[measure] D asking A: refused, {refused}"),
    }

    // ── B opens the invitation: joined, held, and its keeps are A's and C's sides.
    let joined = room::join(b_dispatch.clone(), a_pid.clone(), b_pid.clone(), id.clone(), 2).await.expect("B joins");
    assert_eq!(joined, genesis);
    let b_held = DirectPeer::new(b.clone());
    assert_eq!(room::held(&b_held, &b_pid, &id), Some(genesis.clone()), "B holds the genesis");
    for member in [&a_pid, &c_pid] {
        assert!(b_held.hash_at(&entity_sdk_chat::keep::keep_path(&b_pid, &id, member)).is_some(), "B keeps {member}'s side");
    }
    grants_from_shares(&b).await;

    // ── A writes in the room; B's duty alone brings it.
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
            while b_kind.ringing() < 1 && start.elapsed() < SETUP {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            eprintln!("[measure] B's doorbells held: {} after {:?}", b_kind.ringing(), start.elapsed());

            let said = message("in the room, from A");
            let path = format!("{}{}", conversation_messages_prefix(&a_pid, &id), said.content_hash);
            let wrote = Instant::now();
            DispatchHandle::Direct(a.clone()).put(path.clone(), said.clone()).await.expect("A writes");
            let mut heard = None;
            while wrote.elapsed() < HEARD {
                if b_port.read(&path).entity().is_some_and(|e| e.content_hash == said.content_hash) {
                    heard = Some(wrote.elapsed());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            eprintln!("[measure] A -> B in the room: {heard:?}");
            heard
        })
        .await
}
