//! ⛔⛔ **`B-223`, native: after a pooled connection drops, does a remote dispatch
//! FAIL within a bound, or wait forever?**
//!
//! The first hand run (`AUDIT-2026-11-28-j` §1): the WebView's connection to its
//! own B dropped, one `connecting to remote peer` began, and 1,996 dispatches over
//! 50 minutes entered dispatch and never left — 0 EXECUTE, 0 errors, 0 timeouts.
//!
//! The shape, reproduced without a browser: A dials B **through a proxy we hold**.
//! A control read crosses it. Then the proxy drops every live connection and from
//! then on **accepts and never answers** — a counterpart that is reachable at TCP
//! and silent above it, which is what a stalled upgrade or handshake looks like
//! from the dialer. A's next reads must each end, with an error, inside
//! [`BOUND`]. Several are issued at once, because the hand run's were queued
//! behind the one dial.
//!
//! **What a red says:** a dialer with no establishment deadline. **What it does
//! not:** why the hand run's B stopped answering (`B-223`'s discriminator).
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_dispatch::remote_read::read_entity_once;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The per-request deadline is 30 s (`DEFAULT_REQUEST_TIMEOUT`, core-rust
/// `core/peer/src/remote.rs`); a dial that is bounded at all is bounded inside
/// twice that.
const BOUND: Duration = Duration::from_secs(60);

/// A measurement knob, never a gate's: `B223_WAIT_S=600` to see whether a wait ends at all.
fn bound() -> Duration {
    std::env::var("B223_WAIT_S").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs).unwrap_or(BOUND)
}

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

/// A TCP proxy in front of one listener: forwards until [`Proxy::go_silent`],
/// then drops what it carried and accepts without ever answering.
struct Proxy {
    port: u16,
    silent: Arc<AtomicBool>,
    carried: Arc<Mutex<Vec<JoinHandle<()>>>>,
    held: Arc<Mutex<Vec<TcpStream>>>,
}

impl Proxy {
    async fn start(upstream: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().unwrap().port();
        let silent = Arc::new(AtomicBool::new(false));
        let carried: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::default();
        let held: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
        let (s, c, h) = (silent.clone(), carried.clone(), held.clone());
        tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                if s.load(Ordering::SeqCst) {
                    // Accepted, never read from, never written to, never closed.
                    h.lock().unwrap().push(inbound);
                    continue;
                }
                c.lock().unwrap().push(tokio::spawn(async move {
                    if let Ok(mut up) = TcpStream::connect(("127.0.0.1", upstream)).await {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut up).await;
                    }
                }));
            }
        });
        Proxy { port, silent, carried, held }
    }

    /// Drop every carried connection; accept from now on and say nothing.
    fn go_silent(&self) {
        self.silent.store(true, Ordering::SeqCst);
        for t in self.carried.lock().unwrap().drain(..) {
            t.abort();
        }
    }

    fn held(&self) -> usize {
        self.held.lock().unwrap().len()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dispatch_after_the_connection_drops_fails_within_a_bound() {
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let backend = Backend::load();
    let mut ours = Vec::new();
    for label in ["A", "B"] {
        let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
        let started = backend.start_backend_peer(pid.clone(), String::new()).await.expect("starts");
        ours.push((pid, field(&started, "ws_addr")));
    }
    let [(a_pid, _), (b_pid, b_ws)] = <[_; 2]>::try_from(ours).expect("two");
    let actx = backend.peer_context_for_test(&a_pid).expect("running");
    let ad = DispatchHandle::Direct(actx.clone());

    // B's real port, and the same URL through the proxy.
    let rest = b_ws.strip_prefix("ws://").expect("a ws:// address");
    let (hostport, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, String::new()));
    let upstream: u16 = hostport.rsplit(':').next().unwrap().parse().expect("a port");
    let proxy = Proxy::start(upstream).await;
    let via = format!("ws://127.0.0.1:{}{path}", proxy.port);

    assert_eq!(actx.connect_to(&via).await.expect("A dials B through the proxy"), b_pid);
    // ⭐ What makes A REDIAL: the durable profile the app publishes after a dial
    // that worked (`transport_profiles::publish_dialed`), read by core-rust's
    // `resolve_transport_address` on a pool miss. The WebView has one for its B.
    let hex = entity_crypto::PeerId::from(b_pid.as_str()).identity_hex_local().expect("hex");
    let profile = entity_peer::transport_profile::TcpProfileData::for_local_listener_no_clock(&b_pid, &via).to_entity();
    actx.put(format!("/{a_pid}/system/peer/transport/{hex}/primary"), profile).await.expect("A records where B is");
    let probe = format!("/{b_pid}/app/entity-browser/b-223-probe");

    // Control: a read crosses and is ANSWERED (served, absent or refused — any
    // answer is an answer; only the wait is the defect).
    let t = Instant::now();
    let control = tokio::time::timeout(BOUND, read_entity_once(&ad, &b_pid, &probe)).await;
    eprintln!("[measure] control read through the proxy: {:?} in {:?}", control.as_ref().map(|r| r.as_ref().map(|e| e.is_some()).map_err(|e| e.kind())), t.elapsed());
    assert!(control.is_ok(), "control: a read through a live proxy never returned");

    // The drop, and silence above TCP from then on.
    proxy.go_silent();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let held_before = proxy.held();

    // ⚠ **A round can end before A redials** — 3 of 6 runs on 11-29: the reads
    // came back in ~2 ms, nothing held at the proxy, each saying *connection
    // broken, outcome unknown: the transport reader ended* — A had not yet let go
    // of the dead connection and failed on it. Bounded, so not the defect, but it
    // measures nothing. Ask again until a round dials into the silence (the next
    // one did, every time), and judge THAT round.
    let mut round = 0;
    let (t, ended) = loop {
        round += 1;
        let t = Instant::now();
        let reads: Vec<_> = (0..3)
            .map(|_| {
                let (ad, b_pid, probe) = (ad.clone(), b_pid.clone(), probe.clone());
                tokio::spawn(async move { tokio::time::timeout(bound(), read_entity_once(&ad, &b_pid, &probe)).await })
            })
            .collect();
        let mut ended = Vec::new();
        for r in reads {
            ended.push(r.await.expect("joined"));
        }
        eprintln!("[measure] round {round} after the drop: {} connection(s) held silent at the proxy; elapsed {:?}", proxy.held(), t.elapsed());
        for (i, r) in ended.iter().enumerate() {
            eprintln!("[measure] read {i}: {:?}", r.as_ref().map(|r| r.as_ref().map(|e| e.is_some()).map_err(|e| e.to_string())));
        }
        if proxy.held() > held_before || round == 3 {
            break (t, ended);
        }
    };
    assert!(proxy.held() > held_before, "precondition: A redialed into the silence within {round} rounds — else this measured nothing");
    let hung = ended.iter().filter(|r| r.is_err()).count();
    assert_eq!(hung, 0, "{hung} of 3 dispatches to a silent counterpart were still waiting after {:?} (B-223)", bound());
    assert!(ended.iter().all(|r| matches!(r, Ok(Err(_)))), "a silent counterpart must be an ERROR, not an answer: {ended:?}");
    // K-73 (core-rust `d52c6f0`): one dial, bounded at establishment, and the
    // reads queued behind it end WITH it — not one deadline each.
    let within = entity_peer::remote::DEFAULT_ESTABLISH_TIMEOUT * 2;
    assert!(t.elapsed() < within, "3 queued reads took {:?}; one bounded dial ends them all inside {within:?}", t.elapsed());
}
