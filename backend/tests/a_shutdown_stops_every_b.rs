//! **`Backend::shutdown` stops every running B and frees its folder** (`B-202`
//! step 2): what the shell calls on a quit, a refusal or a SIGTERM.
//!
//! ⚠ **The router's delete is not gated here.** It goes to the gateway's fixed
//! port 5351, so a fixture would need that port; `release_mapping` is unchanged
//! by `B-202`, which only makes a shutdown wait for it.
//!
//! Its own test binary because it sets process-wide environment.

use std::time::{Duration, Instant};

use entity_browser_backend::Backend;

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_stops_every_running_b_and_frees_each_folder() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let backend = Backend::load();
    let pids: Vec<String> = ["one", "two"]
        .iter()
        .map(|l| field(&backend.create_backend_peer(Some((*l).into())).expect("create"), "peer_id"))
        .collect();
    for pid in &pids {
        backend.start_backend_peer(pid.clone(), String::new()).await.expect("start");
    }

    let began = Instant::now();
    assert!(backend.shutdown(Duration::from_secs(5)).await, "a shutdown with no door to close reported one left open");
    eprintln!("[measure] shutdown of {} B in {:?}", pids.len(), began.elapsed());
    for p in backend.list_backend_peers() {
        assert_eq!(field(&p, "status"), "stopped", "a B still running after shutdown: {}", field(&p, "peer_id"));
    }
    // A second shutdown has nothing to do, and says it is clean.
    assert!(backend.shutdown(Duration::from_secs(5)).await);

    // Each folder is free: another `Backend` in this process starts both.
    let again = Backend::load();
    for pid in &pids {
        again
            .start_backend_peer(pid.clone(), String::new())
            .await
            .unwrap_or_else(|e| panic!("a folder was still held after shutdown: {e}"));
    }
    assert!(again.shutdown(Duration::from_secs(5)).await);
}
