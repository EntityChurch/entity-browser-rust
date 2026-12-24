//! **A running B has exactly one duty thread, and stopping B joins it.**
//! `DESIGN-2026-11-27-j` §6 S1, the peer-level half of the gate (the unit half,
//! *a `!Send` future runs there*, is in the SDK's `entity_sdk_port::runtime`).
//!
//! Observed black-box, as the OS sees it: by thread name in
//! `/proc/self/task/*/comm`. That needs no `pub` hook into the crate, and it is
//! the reading `top -H` gives a person. A thread that outlived its peer would
//! show here, and nowhere else.
//!
//! Its own test binary on purpose: it sets process-wide environment
//! (`ENTITY_DATA_DIR`, `HOME`, the port), which would race the unit tests'
//! own `ENV_LOCK` if it lived beside them.
#![cfg(target_os = "linux")]

use entity_browser_backend::Backend;

fn duty_threads() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .expect("procfs")
        .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
        .map(|c| c.trim_end().to_owned())
        .filter(|c| c.starts_with("b-duty-"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_peer_has_one_duty_thread_a_restart_keeps_one_and_stop_joins_it() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let backend = Backend::load();
    let created = backend.create_backend_peer(Some("duty-test".into())).expect("create");
    let peer_id = serde_json::to_value(&created).expect("serializes")["peer_id"]
        .as_str()
        .expect("peer_id")
        .to_owned();
    let expected = format!("b-duty-{}", &peer_id[..8]);
    assert!(duty_threads().is_empty(), "a stopped peer has no duty thread");

    backend.start_backend_peer(peer_id.clone(), String::new()).await.expect("start");
    assert_eq!(duty_threads(), vec![expected.clone()], "one duty thread, named for the peer");

    // A toggle restarts the peer (`set_backend_flag`): the old thread must be
    // joined, not left beside the new one.
    backend.set_backend_signaling_node(peer_id.clone(), true).await.expect("restart");
    assert_eq!(duty_threads(), vec![expected], "a restart leaves exactly one");

    backend.stop_backend_peer(peer_id).expect("stop");
    assert!(duty_threads().is_empty(), "stop returned while a duty thread still ran");
}
