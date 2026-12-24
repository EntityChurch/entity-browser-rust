//! ⭐⭐ **A timer pass dials nothing, even when its link check is stale** (`B-343`, arch `BR-09a-1`;
//! DX §19-4, core `-I`, `EXTENSION-NETWORK` §10.4, `K-82`).
//!
//! DX §19-4: *"Checking that a link is open and then dispatching through a dialer that dials on a miss
//! does not meet this: the link can drop between the two."* Every surface here checks `link_open` when a
//! run starts; this file makes that check WRONG on purpose. The port is the real one with `link_open`
//! answering `true` for every peer ([`StaleCheck`]), and the link it reports is gone: F reached H once,
//! then dropped the pooled connection. So the only thing between a timer pass and a dial is the kernel's
//! `open_connection_only` mark, carried by an open-only `DispatchHandle`.
//!
//! Two SDK peers on in-memory transports, so every dial F makes toward H is counted where it lands
//! (`MemoryTransportRegistry::dial_count`, every attempt, answered or not), and H listens throughout, so
//! a dial that happened would also succeed: the zero is a choice, never a failure to connect.
//!
//! **Falsified** by not marking: `LiveLeg`/`MemberLeg` asking through `self.dispatch` and the folder run
//! through `port.dispatch()?` unmarked. Each assertion below then reports a dial.

use std::sync::Arc;
use std::time::Duration;

use entity_sdk_convention::app_paths::{self, conversation_messages_prefix, CONVENTION_NS};
use entity_sdk_convention::chat::{CHAT_MESSAGE_TYPE, CONVERSATION_KEEP_TYPE};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_exchange::kept_current::{HostPorts, KeptCurrent, KeptKind};
use entity_sdk_feed::records::Follow;
use entity_sdk_files::members;
use entity_sdk_files::person_files;
use entity_sdk_files::share::{self, AudienceMember, Share};
use entity_sdk_port::port::{DirectPeer, HostPeer, Renewing, Ring, Subscribing, Watch};
use entity_entity::Entity;
use entity_peer::transport::{Connector, MemoryConnector, MemoryListener, MemoryTransportRegistry};
use entity_peer::PeerConfig;
use entity_sdk::exchange::Trigger;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// A pass over loopback that needs longer than this is a finding.
const BUDGET: Duration = Duration::from_secs(20);

/// An enforcing peer whose dials go through `dials`.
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

/// `ctx` accepts connections arriving through `on`, until the handle is aborted.
fn listen(ctx: &Arc<PeerContext>, on: &Arc<MemoryTransportRegistry>) -> tokio::task::JoinHandle<()> {
    let listener = MemoryListener::bind(ctx.peer_id().to_string(), on.clone()).expect("bind");
    let serving = ctx.serve(listener);
    tokio::spawn(async move {
        let _ = serving.await;
    })
}

/// H's address in F's tree, as a dial that worked leaves it: the kernel CAN dial H from any pass.
async fn knows_address(f: &Arc<PeerContext>, h_pid: &str) {
    let hex = entity_crypto::PeerId::from(h_pid).identity_hex_local().expect("an identity-form id");
    let path = format!("/{}/system/peer/transport/{hex}/primary", f.peer_id());
    let profile = entity_peer::transport_profile::TcpProfileData::for_local_listener_no_clock(h_pid, format!("memory://{h_pid}"));
    DispatchHandle::Direct(f.clone()).put(path, profile.to_entity()).await.expect("H's address is recorded at F");
}

/// F reaches H once and then drops the pooled link: the stale state every assertion below runs in.
async fn reached_then_dropped(f: &Arc<PeerContext>, h_pid: &str, to_h: &Arc<MemoryTransportRegistry>) -> u64 {
    assert_eq!(f.connect_to(&format!("memory://{h_pid}")).await.expect("F reaches H"), h_pid);
    f.disconnect(h_pid);
    let dials = to_h.dial_count();
    assert!(dials >= 1, "fixture: F never dialed H, so a zero below would prove nothing");
    dials
}

/// The real port, with a link check that is always `true`: what a check read just before the link
/// dropped answers. Everything else is the inner port's.
struct StaleCheck(DirectPeer);

impl HostPeer for StaleCheck {
    fn peer_id(&self) -> String {
        self.0.peer_id()
    }
    fn read(&self, path: &str) -> entity_sdk::body_copy::HeldRead {
        self.0.read(path)
    }
    fn header(&self, path: &str) -> Option<entity_store::Header> {
        self.0.header(path)
    }
    fn list(&self, prefix: &str) -> Vec<entity_store::LocationEntry> {
        self.0.list(prefix)
    }
    fn watch(&self, prefixes: &[String]) -> Box<dyn Watch> {
        self.0.watch(prefixes)
    }
    fn dispatch(&self) -> Option<DispatchHandle> {
        self.0.dispatch()
    }
    fn renew(&self, remote: &str) -> Renewing {
        self.0.renew(remote)
    }
    fn subscribe_remote(&self, remote: &str, pattern: String, ring: Ring, open_only: bool) -> Option<Subscribing> {
        self.0.subscribe_remote(remote, pattern, ring, open_only)
    }
    fn link_open(&self, _remote: &str) -> bool {
        true
    }
    /// The same stale reading: the connection the check last saw, which never changes.
    fn link_epoch(&self, _remote: &str) -> Option<u64> {
        Some(0)
    }
    fn arm_dial(&self, remote: &str) {
        self.0.arm_dial(remote)
    }
    fn bytes(&self) -> Option<std::rc::Rc<dyn entity_sdk_port::fetch::BinSource>> {
        self.0.bytes()
    }
    fn resolve_peer(&self, peer: &str) -> String {
        self.0.resolve_peer(peer)
    }
    fn hash_at(&self, path: &str) -> Option<entity_hash::Hash> {
        self.0.hash_at(path)
    }
    fn read_for_write(&self, path: &str) -> entity_sdk_port::port::WriteBase {
        self.0.read_for_write(path)
    }
}

/// Run `body` as B's duty thread runs the loops: on a `LocalSet`, with the host's spawner installed.
/// Boxed: a join, a pull and a dial in one future overflow a test thread's 2 MiB stack, which is not B's.
async fn as_b<F: std::future::Future<Output = ()>>(body: F) {
    let body = Box::pin(body);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            use entity_sdk_port::spawn::{install, LocalFuture, Spawner};
            let spawner: Spawner = std::rc::Rc::new(|f: LocalFuture| {
                tokio::task::spawn_local(f);
            });
            let _spawner = install(spawner);
            body.await
        })
        .await;
}

/// The shared duty's next TIMER pass, to the end: the pass the stale check belongs to.
async fn timer_pass(duty: &mut KeptCurrent, port: &dyn HostPeer, mut now: f64) {
    // The pass before set the spacing on this look; the timer is due at it.
    assert!(duty.plan(port, now).is_none(), "something other than the timer was due");
    now = duty.next_timer_at().expect("the timer is armed after a full pass");
    let pass = duty.plan(port, now).expect("the timer pass is due");
    tokio::time::timeout(BUDGET, pass).await.expect("the timer pass ended");
}

fn standard_kinds() -> Vec<std::rc::Rc<dyn KeptKind<HostPorts>>> {
    entity_sdk_duties::standard_kinds()
}

/// ⭐ **A followed feed's live leg** (`feed-host` `LiveLeg`): the timer pass over a followed author whose
/// link the check reports open and which is gone asks nothing, and says so (`looked: false`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_feeds_timer_pass_dials_nothing_on_a_stale_link_check() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_h = MemoryTransportRegistry::new();
    let (h, f) = (peer(81, &MemoryTransportRegistry::new()), peer(82, &to_h));
    let h_pid = h.peer_id().to_string();
    let _h_listens = listen(&h, &to_h);
    knows_address(&f, &h_pid).await;
    let fd = DispatchHandle::Direct(f.clone());
    fd.put(app_paths::feed_follow_path(CONVENTION_NS, f.peer_id(), &h_pid), Follow::new(&h_pid, 1).to_entity().expect("follow"))
        .await
        .expect("F follows H");

    as_b(async {
        let port = StaleCheck(DirectPeer::new(f.clone()));
        let mut duty = KeptCurrent::new(&port, standard_kinds());
        let t0 = 1_000.0;
        let first = duty.plan(&port, t0).expect("the start-up pass");
        tokio::time::timeout(BUDGET, first).await.expect("the start-up pass ended");
        let before = reached_then_dropped(&f, &h_pid, &to_h).await;

        timer_pass(&mut duty, &port, t0 + 1.0).await;
        let status = duty.status();
        let seen = status.values().find(|s| s.trigger == Trigger::Timer).expect("the timer pass reported");
        eprintln!("[measure] feed timer pass on a stale check: {} dial(s) toward H; {seen:?}", to_h.dial_count() - before);
        assert_eq!(to_h.dial_count(), before, "the feed's timer pass dialed the author (DX §19-4)");
        assert!(!seen.looked, "a pass that asked nobody said it looked: {seen:?}");
    })
    .await;
}

/// ⭐ **A kept conversation's member leg** (`chat-host` `MemberLeg`), the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversations_timer_pass_dials_nothing_on_a_stale_link_check() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_h = MemoryTransportRegistry::new();
    let (h, f) = (peer(83, &MemoryTransportRegistry::new()), peer(84, &to_h));
    let (h_pid, f_pid) = (h.peer_id().to_string(), f.peer_id().to_string());
    let _h_listens = listen(&h, &to_h);
    knows_address(&f, &h_pid).await;
    // H's message and its share with F, so the start-up pass has something to read.
    let dh = DispatchHandle::Direct(h.clone());
    let conv = "c-timer-1";
    let map = entity_ecf::Value::Map(vec![(entity_ecf::Value::Text("body".into()), entity_ecf::Value::Text("from H".into()))]);
    let said = Entity::new(CHAT_MESSAGE_TYPE, entity_ecf::to_ecf(&map)).expect("encodes");
    dh.put(format!("{}{}", conversation_messages_prefix(&h_pid, conv), said.content_hash), said).await.expect("H writes");
    let s = Share::conversation(&h_pid, conv, &f_pid, share::now_epoch_ms());
    dh.put(app_paths::share_path(CONVENTION_NS, &h_pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("H shares");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&dh, &h_pid).await;
    }
    let keep = Entity::new(CONVERSATION_KEEP_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).expect("encodes");
    DispatchHandle::Direct(f.clone())
        .put(app_paths::conversation_keep_path(CONVENTION_NS, &f_pid, conv, &h_pid), keep)
        .await
        .expect("F keeps the conversation");

    as_b(async {
        let port = StaleCheck(DirectPeer::new(f.clone()));
        let mut duty = KeptCurrent::new(&port, standard_kinds());
        let t0 = 1_000.0;
        let first = duty.plan(&port, t0).expect("the start-up pass");
        tokio::time::timeout(BUDGET, first).await.expect("the start-up pass ended");
        let before = reached_then_dropped(&f, &h_pid, &to_h).await;

        timer_pass(&mut duty, &port, t0 + 1.0).await;
        let status = duty.status();
        let seen = status.values().find(|s| s.trigger == Trigger::Timer).expect("the timer pass reported");
        eprintln!("[measure] conversation timer pass on a stale check: {} dial(s) toward H; {seen:?}", to_h.dial_count() - before);
        assert_eq!(to_h.dial_count(), before, "the conversation's timer pass dialed the member (DX §19-4)");
        assert!(!seen.looked, "a pass that asked nobody said it looked: {seen:?}");
    })
    .await;
}

/// ⭐ **A kept folder's timer pass** (`files-host` `FolderKind` under the shared duty since `B-358`, FILES
/// A13-1): the pass runs because the check says open, and no request of it (its pull, the pull's
/// sub-dispatches, the byte sweep) dials, and it says it did not look. The doorbell is on, as it ships:
/// its subscribe is a request of the pass too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folders_timer_run_dials_nothing_on_a_stale_link_check() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_h = MemoryTransportRegistry::new();
    let (h, f) = (peer(85, &MemoryTransportRegistry::new()), peer(86, &to_h));
    let (h_pid, f_pid) = (h.peer_id().to_string(), f.peer_id().to_string());
    let _h_listens = listen(&h, &to_h);
    let _files = entity_sdk_files_handler::install_on(&h, &h_pid).await.expect("app/files registers");
    let dh = DispatchHandle::Direct(h.clone());
    let made = person_files::create_folder(&dh, "Notes").await.expect("a folder");
    person_files::place_bytes(&dh, &made.id, "notes.md", b"from H", None, None, None).await.expect("placed");
    let now = share::now_epoch_ms();
    let s = Share::folder(&h_pid, &made.id, "Notes", vec![AudienceMember::direct(&f_pid, now)], now).with_versions(true);
    dh.put(app_paths::share_path(CONVENTION_NS, &h_pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("H shares");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&dh, &h_pid).await;
    }
    knows_address(&f, &h_pid).await;
    members::add_member(&DispatchHandle::Direct(f.clone()), &made.id, &h_pid, "Notes").await.expect("F keeps the folder");

    as_b(async {
        let port = StaleCheck(DirectPeer::new(f.clone()));
        let mut duty = KeptCurrent::new(&port, standard_kinds());
        let t0 = 1_000.0;
        let first = duty.plan(&port, t0).expect("the start-up pass");
        tokio::time::timeout(BUDGET, first).await.expect("the start-up pass ended");
        let before = reached_then_dropped(&f, &h_pid, &to_h).await;

        timer_pass(&mut duty, &port, t0 + 1.0).await;
        let status = duty.status();
        let seen = status.values().find(|s| s.trigger == Trigger::Timer).expect("the timer pass reported");
        eprintln!("[measure] folder timer pass on a stale check: {} dial(s) toward H; {seen:?}", to_h.dial_count() - before);
        assert_eq!(to_h.dial_count(), before, "the folder's timer pass dialed the holder (FILES A13-1, DX §19-4)");
        assert!(!seen.looked, "a pass that asked nobody said it looked: {seen:?}");
    })
    .await;
}
