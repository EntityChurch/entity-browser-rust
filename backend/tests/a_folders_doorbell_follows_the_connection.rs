//! ⭐⭐ **A kept folder's doorbell belongs to one connection** (`B-356`, the folder half of `B-294`'s
//! 12-10 (f) finding).
//!
//! H holds a folder shared with F and dials F; F keeps it, running the duty exactly as B does (the
//! shared `KeptCurrent` over B's standard kinds, a folder one since `B-358`, over the real port, on a
//! `LocalSet` with the host's spawner installed). Once F's
//! doorbell on H is held, **H's link re-handshakes**: H drops it and dials again. F accepted both, and a
//! responder writes nothing when a link closes normally, so F's liveness record reads `connected`
//! before and after; only `connected_at` moves. That is what a member's restart looks like from the
//! side that keeps its folder, and the old subscription lived in an engine that may be gone.
//!
//! **Asserted:** F's duty asks the doorbell again over the new connection, within a few looks and
//! before any timer pass. The port counts every remote subscribe F's duty asks for ([`Counting`]).
//!
//! **Falsified** (12-10 (f)) by `KeptSync::look_at_links` comparing the SET of open links: red, no
//! second subscribe. Since `B-358` the same comparison is `KeptCurrent::look_at_links`'s, and the bell
//! is renewed by its epoch too (`entity_sdk_exchange::doorbell`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_sdk_convention::app_paths::{self, CONVENTION_NS};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_exchange::kept_current::KeptCurrent;
use entity_sdk_files::members;
use entity_sdk_files::person_files;
use entity_sdk_files::share::{self, AudienceMember, Share};
use entity_sdk_port::port::{connected_at, DirectPeer, HostPeer, Renewing, Ring, Subscribing, Watch};
use entity_peer::transport::{Connector, MemoryConnector, MemoryListener, MemoryTransportRegistry};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// One look of the duty after another. Every look below stays short of the timer.
const LOOK_MS: f64 = 400.0;
const BUDGET: Duration = Duration::from_secs(20);

fn clock_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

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

/// The holder: a folder with one file, shared with `with` (versions on), its share passes run.
async fn holder(h: &Arc<PeerContext>, with: &str) -> (String, entity_sdk::register_handler::RegisteredHandler) {
    let pid = h.peer_id().to_string();
    let files = entity_sdk_files_handler::install_on(h, &pid).await.expect("app/files registers");
    let d = DispatchHandle::Direct(h.clone());
    let made = person_files::create_folder(&d, "Notes").await.expect("a folder");
    person_files::place_bytes(&d, &made.id, "notes.md", b"from H", None, None, None).await.expect("placed");
    let now = share::now_epoch_ms();
    let s = Share::folder(&pid, &made.id, "Notes", vec![AudienceMember::direct(with, now)], now).with_versions(true);
    d.put(app_paths::share_path(CONVENTION_NS, &pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("the share is written");
    for _ in 0..4 {
        let _ = share::reconcile::reconcile_pass(&d, &pid).await;
    }
    (made.id, files)
}

/// The real port, counting every remote subscribe asked through it.
struct Counting(DirectPeer, Rc<Cell<usize>>);

impl HostPeer for Counting {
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
        self.1.set(self.1.get() + 1);
        self.0.subscribe_remote(remote, pattern, ring, open_only)
    }
    fn link_open(&self, remote: &str) -> bool {
        self.0.link_open(remote)
    }
    fn link_epoch(&self, remote: &str) -> Option<u64> {
        self.0.link_epoch(remote)
    }
    fn arm_dial(&self, remote: &str) {
        self.0.arm_dial(remote)
    }
    fn bytes(&self) -> Option<Rc<dyn entity_sdk_port::fetch::BinSource>> {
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

/// One look of the duty at `now`, and the pass it plans, to the end.
async fn tick(ks: &mut KeptCurrent, port: &Counting, now: f64) {
    if let Some(job) = ks.plan(port, now) {
        tokio::time::timeout(Duration::from_secs(20), job).await.expect("one pass took 20 s");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folders_doorbell_is_asked_again_when_the_members_link_re_handshakes() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_f = MemoryTransportRegistry::new();
    let (h, f) = (peer(111, &to_f), peer(112, &MemoryTransportRegistry::new()));
    let (h_pid, f_pid) = (h.peer_id().to_string(), f.peer_id().to_string());
    let listener = MemoryListener::bind(f_pid.clone(), to_f.clone()).expect("bind");
    let serving = f.serve(listener);
    let _f_listens = tokio::spawn(async move {
        let _ = serving.await;
    });
    let (folder, _files) = holder(&h, &f_pid).await;
    // F keeps H's folder and knows no address for H: every run rides the link H dials.
    members::add_member(&DispatchHandle::Direct(f.clone()), &folder, &h_pid, "Notes").await.expect("F keeps the folder");
    assert_eq!(h.connect_to(&format!("memory://{f_pid}")).await.expect("H reaches F"), f_pid);

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            use entity_sdk_port::spawn::{install, LocalFuture, Spawner};
            let spawner: Spawner = Rc::new(|f: LocalFuture| {
                tokio::task::spawn_local(f);
            });
            let _spawner = install(spawner);
            let asks = Rc::new(Cell::new(0));
            let port = Counting(DirectPeer::new(f.clone()), asks.clone());
            let mut ks = KeptCurrent::new(&port, entity_sdk_duties::standard_kinds());
            let t0 = clock_ms();
            let mut now = t0;
            // ── Start-up's pass reaches H over H's link and asks the doorbell first.
            let started = Instant::now();
            while asks.get() == 0 && started.elapsed() < BUDGET {
                tick(&mut ks, &port, now).await;
                now += LOOK_MS;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            for _ in 0..3 {
                now += LOOK_MS;
                tick(&mut ks, &port, now).await;
            }
            let first = asks.get();
            assert!(first >= 1, "fixture: F's loop never asked its doorbell on H");
            let epoch = connected_at(&port, &h_pid).expect("fixture: F's record of H's link names its connection");

            // ── H's link re-handshakes. F accepted both: its record reads `connected` throughout.
            h.disconnect(&f_pid);
            assert_eq!(h.connect_to(&format!("memory://{f_pid}")).await.expect("H reaches F again"), f_pid);
            let started = Instant::now();
            while connected_at(&port, &h_pid) == Some(epoch) && started.elapsed() < BUDGET {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_ne!(connected_at(&port, &h_pid), Some(epoch), "fixture: F's record never saw H's second handshake");

            // ── A few looks, all short of the next timer pass.
            let next_timer = ks.next_timer_at().expect("the timer is set");
            let started = Instant::now();
            while asks.get() == first && started.elapsed() < BUDGET && now + LOOK_MS < next_timer {
                now += LOOK_MS;
                tick(&mut ks, &port, now).await;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            eprintln!("[measure] doorbell subscribes: {first} before H's second handshake, {} after ({:?})", asks.get(), started.elapsed());
            assert!(asks.get() > first, "F's loop kept a doorbell held over H's old connection: not asked again on the new one");
        })
        .await;
}
