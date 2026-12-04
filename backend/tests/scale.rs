//! **How far does one keep go before it breaks?** A measurement, not a gate:
//! `#[ignore]`d, and run by hand with the shape in the environment.
//!
//! ```text
//! make test-one PKG=entity-browser-backend BIN=scale T=scale_a_keep \
//!   EXTRA_RUN_ENV="-e SCALE_FILES=1000 -e SCALE_KIB=4"
//! ```
//!
//! A owns a folder of `SCALE_FILES` files of `SCALE_KIB` KiB each, distinct
//! bytes. A window asks B to join it (`app/folder-sync:join`). The run reports
//! when B has every record, and when it has every byte. `SCALE_BUDGET_S` bounds
//! the wait (default 600). Slow is a number; **a file that never arrives is the
//! break**, and the run says how many did.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_convention::app_paths::{self, APP_ID};
use entity_browser_dispatch::dispatch_handle::DispatchHandle;
use entity_browser_files_host::folder_sync;
use entity_browser_files_host::person_files::{self, SharedFolder};
use entity_browser_files_host::share::{self, AudienceMember, Share};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

fn env_or(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn rss_mib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()))
        .map(|kib| kib / 1024)
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement: run by hand with SCALE_FILES / SCALE_KIB"]
async fn scale_a_keep() {
    let files = env_or("SCALE_FILES", 100) as usize;
    let kib = env_or("SCALE_KIB", 4) as usize;
    let budget = Duration::from_secs(env_or("SCALE_BUDGET_S", 600));
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");

    let window: Arc<PeerContext> = Arc::new(
        PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([95; 32]))
            .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
            .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
            .build()
            .expect("builds"),
    );
    window.start_engines();
    let backend = Backend::load();
    let a_pid = field(&backend.create_backend_peer(Some("A".into())).expect("create"), "peer_id");
    let b_pid = field(&backend.create_backend_peer(Some("B".into())).expect("create"), "peer_id");
    backend.start_backend_peer(a_pid.clone(), String::new()).await.expect("A starts");
    let b_ws = field(&backend.start_backend_peer(b_pid.clone(), window.peer_id().to_string()).await.expect("B starts"), "ws_addr");
    let a = DispatchHandle::Direct(backend.peer_context_for_test(&a_pid).expect("A"));
    let b = DispatchHandle::Direct(backend.peer_context_for_test(&b_pid).expect("B"));

    let placed = Instant::now();
    let folder = person_files::create_folder(&a, "Scale").await.expect("folder").id;
    let rels: Vec<String> = (0..files).map(|i| format!("f{i:06}.bin")).collect();
    for (i, rel) in rels.iter().enumerate() {
        person_files::place_bytes(&a, &folder, rel, &noise(kib * 1024, i as u32 + 1), None, None, None).await.expect("placed");
    }
    eprintln!("[measure] placed {files} x {kib} KiB on A in {:?}, rss {} MiB", placed.elapsed(), rss_mib());

    let now = share::now_epoch_ms();
    let s = Share::folder(&a_pid, &folder, "Scale", vec![AudienceMember::direct(&b_pid, now)], now).with_versions(true);
    a.put(app_paths::share_path(APP_ID, &a_pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("shared");
    let actx = backend.peer_context_for_test(&a_pid).expect("A");
    assert_eq!(actx.connect_to(&b_ws).await.expect("A reaches B"), b_pid);
    assert_eq!(window.connect_to(&b_ws).await.expect("window reaches B"), b_pid);

    let asked = Instant::now();
    let shared = SharedFolder { owner: a_pid.clone(), folder_id: folder.clone(), label: "Scale".into(), versions: true, unsettled: false };
    folder_sync::ask_to_join(&DispatchHandle::Direct(window.clone()), &b_pid, &shared).await.expect("asked");
    let ours = folder.clone();
    window.disconnect(&b_pid);

    let mut records_at = None;
    let mut held = 0usize;
    let mut last_report = Instant::now();
    while asked.elapsed() < budget {
        let listing = person_files::read_own_folder(&b, &ours).await.map(|l| l.files).unwrap_or_default();
        if records_at.is_none() && listing.len() >= files {
            records_at = Some(asked.elapsed());
            eprintln!("[measure] every record on B after {:?}", asked.elapsed());
        }
        held = 0;
        for f in &listing {
            if person_files::read_bytes(&b, &ours, &f.record).await.is_ok() {
                held += 1;
            }
        }
        if held >= files {
            break;
        }
        if last_report.elapsed() > Duration::from_secs(15) {
            eprintln!("[progress] {:?}: {} records, {held} held, rss {} MiB", asked.elapsed(), listing.len(), rss_mib());
            last_report = Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let total_mib = (files * kib) as f64 / 1024.0;
    let secs = asked.elapsed().as_secs_f64();
    eprintln!(
        "[measure] SCALE files={files} kib={kib} total={total_mib:.1}MiB records_at={records_at:?} held={held}/{files} after {secs:.1}s ({:.2} MiB/s) rss {} MiB",
        total_mib * (held as f64 / files.max(1) as f64) / secs,
        rss_mib()
    );
    assert_eq!(held, files, "BROKE: {held} of {files} files arrived within {budget:?}");
    backend.stop_backend_peer(a_pid).expect("stop");
    backend.stop_backend_peer(b_pid).expect("stop");
}
