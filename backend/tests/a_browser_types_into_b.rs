//! **The B half of the browser Terminal rig** (`B-426`, 12-21 (g)): a real browser page types into a
//! shell on B and the rig reads what the page's own *Keys echo in N ms* line says. The browser half,
//! and the order the two run in, is `tools/e2e/terminal-rig/drive.py`; `make e2e-terminal` runs both.
//!
//! Why it exists: the native measurement (`terminal_echo_latency`) shows the pane's road pushing every
//! echo in one round trip, as the manager and as a peer given full access, on loopback and through a
//! 230 ms link — while the operator's phone said *710 ms, each read back*. What is left is the page,
//! and only a page can say.
//!
//! What this half does, talking to the driver through files in `RIG_DIR`:
//! 1. B with the terminal on, its manager a native peer here; `b.json` says where a browser dials
//!    (through [`slow_link`] when `LINK_MS` is set, bound for the browser's container to reach).
//! 2. Waits for `browser` (the page's peer id), gives it full access as the window's *Give full
//!    access* does, and writes `given`.
//! 3. Holds B up until `done` appears, or `RIG_SECONDS` (default 600) pass.
//!
//! `#[ignore]`: it waits on a browser, so `make test` never runs it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_handler::ExecuteOptions;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

#[path = "support/slow_link.rs"]
mod slow_link;

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn on(resource: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![resource.to_string()], exclude: vec![] }),
        ..Default::default()
    }
}

async fn record_when(backend: &Backend, b: &str, ok: impl Fn(&HostSettingsRecord) -> bool) -> HostSettingsRecord {
    for _ in 0..100 {
        let r = backend
            .peer_context_for_test(b)
            .and_then(|ctx| ctx.store().get(&host_settings::record_path(b)))
            .and_then(|e| HostSettingsRecord::from_entity(&e).ok());
        if let Some(r) = r.filter(|r| ok(r)) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the host settings record never said so");
}

async fn file_when(path: &std::path::Path, within: Duration) -> Option<String> {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if let Ok(s) = std::fs::read_to_string(path) {
            if !s.trim().is_empty() {
                return Some(s.trim().to_string());
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "half of a rig: make e2e-terminal"]
async fn b_holds_a_terminal_for_a_browser() {
    let dir = std::path::PathBuf::from(std::env::var("RIG_DIR").expect("RIG_DIR: where the driver and this talk"));
    std::fs::create_dir_all(&dir).expect("the rig dir");
    let seconds: u64 = std::env::var("RIG_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
    let one_way: u64 = std::env::var("LINK_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::remove_var("ENTITY_BROWSER_LOOPBACK_ONLY");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager: Arc<PeerContext> = Arc::new({
        let p = PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([91; 32]))
            .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
            .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
            .build()
            .expect("a peer builds");
        p.start_engines();
        p
    });
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("rig".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    manager.connect_to(&field(&started, "ws_addr")).await.expect("the manager reaches B");
    let set = manager
        .execute(
            &host_settings::handler_uri(&b),
            host_settings::SET,
            host_settings::set_params(&Setting::Terminal(true)).unwrap(),
            on(&host_settings::record_path(&b)),
        )
        .await
        .expect("the dispatch lands");
    assert_eq!(set.status, 200, "{:?}", set.result);
    let rec = record_when(&backend, &b, |r| r.shows(&Setting::Terminal(true))).await;
    let ws = rec.ws_addr.clone().expect("an address");
    manager.connect_to(&ws).await.expect("reconnect after the restart");

    // Where the browser dials: B's port, or a slow link in front of it.
    let port: u16 = ws.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).expect("a port");
    let browser_port = if one_way == 0 {
        port
    } else {
        let upstream: std::net::SocketAddr = ([127, 0, 0, 1], port).into();
        slow_link::slow_link("0.0.0.0:0", upstream, Duration::from_millis(one_way)).port()
    };
    let says = serde_json::json!({ "b": b, "port": browser_port, "link_ms": one_way, "b_port": port });
    std::fs::write(dir.join("b.json"), says.to_string()).expect("b.json");
    eprintln!("[rig] B {b} on {ws}; the browser dials port {browser_port} (link {one_way} ms each way)");

    let (said, ended) = (dir.join("browser"), dir.join("done"));
    let browser = tokio::select! {
        b = file_when(&said, Duration::from_secs(seconds)) => b,
        _ = file_when(&ended, Duration::from_secs(seconds)) => None,
    };
    let Some(browser) = browser else {
        eprintln!("[rig] no browser said its peer id (the driver ended, or {seconds} s passed)");
        return;
    };
    let given = manager
        .execute(
            &host_settings::handler_uri(&b),
            access::GIVE_FULL_ACCESS,
            FullAccess { peer: browser.clone(), entry: None }.to_entity().unwrap(),
            on(&access::full_access_path(&b, &browser)),
        )
        .await
        .expect("the dispatch lands");
    assert_eq!(given.status, 200, "full access: {:?}", given.result);
    std::fs::write(dir.join("given"), &browser).expect("given");
    eprintln!("[rig] gave {browser} full access");

    let done = file_when(&dir.join("done"), Duration::from_secs(seconds)).await;
    eprintln!("[rig] {}", if done.is_some() { "the driver is done" } else { "timed out" });
}
