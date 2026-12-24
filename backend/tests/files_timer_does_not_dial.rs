//! ⭐⭐ **FILES Amendment 13's two gates, on B's loop body** (`B-320`):
//! `FILES-NO-TIMER-DIAL` and `FILES-RESUMES-WITHOUT-A-LINK` (A13-2).
//!
//! Two SDK peers on two in-memory transports, so every dial is counted where
//! it lands: the follower F dials the holder H only through `to_h`, and H dials
//! F only through `to_f` (`MemoryTransportRegistry::dial_count` counts every
//! attempt, answered or not). F runs the duty exactly as B does — the shared
//! `KeptCurrent` over B's standard kinds (a folder is one since `B-358`) on a
//! [`DirectPeer`], on a `LocalSet` with the host's spawner installed — and the
//! test drives its clock, so *several timer periods* is four periods, not
//! hours.
//!
//! F knows H's address the way the product does after a dial that worked: a
//! `system/peer/transport` profile in its own tree (`transport_profiles`). So
//! the kernel CAN dial H from any run; whether it does is the loop's choice,
//! and that is what is measured.
//!
//! ⚠ **What these gates cannot see** (DX §19-4, `K-82`): a link that drops
//! after the loop's check, or in the middle of a run. Since `B-343` a run that
//! may not dial holds an open-only handle and its doorbell asks open-only, so
//! the kernel refuses instead of re-dialing; that is gated with the check made
//! stale on purpose in `a_timer_pass_dials_nothing.rs`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_sdk_convention::app_paths::{self, CONVENTION_NS};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_exchange::kept_current::KeptCurrent;
use entity_sdk_files::members;
use entity_sdk_files::person_files;
use entity_sdk_port::port::DirectPeer;
use entity_sdk_files::share::{self, AudienceMember, Share};
use entity_peer::transport::{Connector, MemoryConnector, MemoryListener, MemoryTransportRegistry};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// One look of the duty after another.
const LOOK_MS: f64 = 400.0;

/// A run over loopback that needs longer than this is a finding.
const BUDGET: Duration = Duration::from_secs(30);

fn clock_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_millis() as f64
}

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

/// The holder: a folder with one file, its bytes served, shared with `with`
/// (versions on), and its own share passes run so the grant exists.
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

/// F keeps H's folder: H's address in F's tree, as a dial that worked leaves
/// it, and F's member record — the keep, which is the declaration.
async fn keep(f: &Arc<PeerContext>, h_pid: &str, folder: &str) {
    let d = DispatchHandle::Direct(f.clone());
    let hex = entity_crypto::PeerId::from(h_pid).identity_hex_local().expect("an identity-form id");
    let path = format!("/{}/system/peer/transport/{hex}/primary", f.peer_id());
    let profile = entity_peer::transport_profile::TcpProfileData::for_local_listener_no_clock(h_pid, format!("memory://{h_pid}"));
    d.put(path, profile.to_entity()).await.expect("H's address is recorded at F");
    members::add_member(&d, folder, h_pid, "Notes").await.expect("F keeps the folder");
}

/// `notes.md`'s bytes in F's copy: `None` until the record AND its chunks are here.
async fn bytes_on(d: &DispatchHandle, folder: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == "notes.md")?.record;
    person_files::read_bytes(d, folder, &record).await.ok()
}

/// One look of the duty at `now`, and the pass it plans, to the end.
async fn tick(ks: &mut KeptCurrent, port: &DirectPeer, now: f64) {
    if let Some(job) = ks.plan(port, now) {
        tokio::time::timeout(Duration::from_secs(20), job).await.expect("one pass took 20 s");
    }
}

/// B's duty: every standard kind, as B's roster runs them (`entity_sdk_duties::native::roster`).
fn duty(port: &DirectPeer) -> KeptCurrent {
    KeptCurrent::new(port, entity_sdk_duties::standard_kinds())
}

/// Run `body` as B's duty thread runs the loop: on a `LocalSet`, with the
/// host's spawner installed.
async fn as_b<F: std::future::Future<Output = ()>>(body: F) {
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

/// ⭐⭐ **`FILES-NO-TIMER-DIAL`.** F keeps a folder whose holder it holds no
/// connection to. Start-up's run tries H while H is not there (a trigger may
/// dial: the counter moves, which is what makes the zero below evidence). H
/// then listens, and nobody acts for four timer periods: **H records no
/// connection from F.** Then H dials in, and the run completes over H's link.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_no_timer_dial() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_h = MemoryTransportRegistry::new();
    let to_f = MemoryTransportRegistry::new();
    let h = peer(91, &to_f);
    let f = peer(92, &to_h);
    let (h_pid, f_pid) = (h.peer_id().to_string(), f.peer_id().to_string());
    let _f_listens = listen(&f, &to_f);
    let (folder, _files) = holder(&h, &f_pid).await;
    keep(&f, &h_pid, &folder).await;
    let fd = DispatchHandle::Direct(f.clone());

    as_b(async {
        let port = DirectPeer::new(f.clone());
        let mut ks = duty(&port);
        let t0 = clock_ms();
        // ── Start-up: a trigger, so it may dial — and H is not listening.
        tick(&mut ks, &port, t0).await;
        tick(&mut ks, &port, t0 + 1.0).await;
        let after_startup = to_h.dial_count();
        eprintln!("[measure] start-up's run: {after_startup} dial(s) toward H, H not listening");
        assert!(after_startup >= 1, "start-up did not try to reach the holder, so a zero below would prove nothing");

        // ── H is there now. Nobody acts, for four timer periods.
        let h_listens = listen(&h, &to_h);
        let mut now = t0 + 1.0;
        for _ in 0..4 {
            now = ks.next_timer_at().expect("the timer is set") + 1.0;
            tick(&mut ks, &port, now).await;
            tick(&mut ks, &port, now + 1.0).await;
        }
        let after_timer = to_h.dial_count();
        eprintln!("[measure] four timer periods later: {after_timer} dial(s) toward H");
        assert_eq!(after_timer, after_startup, "the timer dialed the holder (FILES A13-1)");
        assert!(bytes_on(&fd, &folder).await.is_none(), "the folder arrived with no connection to its holder");

        // ── H dials in: a connection event, and the run completes over it.
        let dial_in = tokio::spawn(h.connect_to(&format!("memory://{f_pid}")));
        assert_eq!(dial_in.await.expect("the dial ran").expect("H reaches F"), f_pid);
        // ⛔ The duty's clock stops short of the next timer pass, so an arrival
        // is the connection event's and never the timer's over the link H just
        // opened. Without this cap the gate passed with the connection event
        // switched off.
        let next_timer = ks.next_timer_at().expect("the timer is set");
        let started = Instant::now();
        let mut arrived = false;
        while started.elapsed() < BUDGET && now + LOOK_MS < next_timer {
            now += LOOK_MS;
            tick(&mut ks, &port, now).await;
            if bytes_on(&fd, &folder).await.as_deref() == Some(&b"from H"[..]) {
                arrived = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        eprintln!(
            "[measure] H dialed in -> notes.md at F: {arrived} after {:?}; dials toward H since: {} (the kernel reuses an inbound link only when it cannot resolve an address)",
            started.elapsed(),
            to_h.dial_count() - after_timer
        );
        assert!(arrived, "H dialed in and the folder did not arrive within {BUDGET:?}");
        h_listens.abort();
    })
    .await;
}

/// ⭐⭐ **`FILES-RESUMES-WITHOUT-A-LINK`.** F restarts holding no connection
/// to H, and nobody acts. **The run start-up starts establishes the connection,
/// and the folder arrives, record and bytes** — no host limit refuses it
/// (A13-1's last sentence; before `B-320` the page's reach window did).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_resumes_without_a_link() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let to_h = MemoryTransportRegistry::new();
    let to_f = MemoryTransportRegistry::new();
    let h = peer(93, &to_f);
    let f = peer(94, &to_h);
    let (h_pid, f_pid) = (h.peer_id().to_string(), f.peer_id().to_string());
    let _h_listens = listen(&h, &to_h);
    let (folder, _files) = holder(&h, &f_pid).await;
    keep(&f, &h_pid, &folder).await;
    let fd = DispatchHandle::Direct(f.clone());
    assert_eq!(to_h.dial_count(), 0, "fixture: F has not reached H");

    as_b(async {
        // A fresh loop over a peer with no connection is a restart.
        let port = DirectPeer::new(f.clone());
        let mut ks = duty(&port);
        let t0 = clock_ms();
        tick(&mut ks, &port, t0).await;
        let started = Instant::now();
        let mut now = t0 + LOOK_MS;
        let mut arrived = false;
        while started.elapsed() < BUDGET {
            tick(&mut ks, &port, now).await;
            if bytes_on(&fd, &folder).await.as_deref() == Some(&b"from H"[..]) {
                arrived = true;
                break;
            }
            now += LOOK_MS;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        eprintln!("[measure] restart, nobody acting -> notes.md at F: {arrived} after {:?}, {} dial(s) toward H", started.elapsed(), to_h.dial_count());
        assert!(arrived, "start-up's run did not bring the folder within {BUDGET:?}");
        assert!(to_h.dial_count() >= 1, "the folder arrived with no dial: the fixture had a link");
    })
    .await;
}
