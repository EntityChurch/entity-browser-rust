//! **A B ended by SIGTERM mid-write keeps every write it had reported**
//! (`B-202`, step 1 — the gate that decides the shape of the stop).
//!
//! The child starts B and writes into B's tree in a loop, through the dispatch a
//! window's write reaches (`system/tree:put`), printing `KEPT n` only once the
//! put has answered 200 — that answer is what a surface reports as *saved*. The
//! parent SIGTERMs it mid-loop, reads every `KEPT` line the child got out, then
//! starts B again on the same folder and looks each one up.
//!
//! ⚠ **What it does NOT claim:** that nothing is lost on a stop. A write still
//! in flight at the signal was never reported, so whether it landed is printed
//! and not asserted. And it covers B's tree, not bytes B writes to its own disk
//! outside the store.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;

use entity_browser_backend::Backend;
use entity_sdk::PeerContext;

const WRITE_CHILD: &str = "ENTITY_BROWSER_TEST_WRITE_CHILD";
const WRITE_TEST: &str = "every_write_b_reported_before_a_sigterm_is_there_after_it";
/// How many reported writes the parent waits for before the signal.
const BEFORE_SIGNAL: u64 = 200;

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn path_of(b_pid: &str, n: u64) -> String {
    format!("/{b_pid}/app/entity-browser/stop-test/{n}")
}

/// One `system/tree:put` on B's own tree, as dispatched; the status.
async fn put(ctx: &Arc<PeerContext>, b_pid: &str, n: u64) -> u32 {
    let mut data = Vec::new();
    ciborium::into_writer(&n, &mut data).expect("cbor");
    let e = entity_entity::Entity::new("test/stop-write", data).expect("entity");
    let opts = entity_handler::ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![path_of(b_pid, n)], exclude: vec![] }),
        ..Default::default()
    };
    ctx.execute(format!("entity://{b_pid}/system/tree"), "put", entity_sdk::sdk::build_put_params(&e).unwrap(), opts)
        .await
        .map(|r| r.status)
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_write_b_reported_before_a_sigterm_is_there_after_it() {
    use std::io::BufRead;

    if let Ok(pid) = std::env::var(WRITE_CHILD) {
        // The child: start B, then write until the signal ends it.
        let backend = Backend::load();
        backend.start_backend_peer(pid.clone(), String::new()).await.expect("child boot");
        let ctx = backend.peer_context_for_test(&pid).expect("running");
        for n in 0.. {
            let status = put(&ctx, &pid, n).await;
            assert_eq!(status, 200, "B refused its own write {n}");
            println!("KEPT {n}");
        }
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");
    let b_pid = field(&Backend::load().create_backend_peer(Some("stop-test".into())).expect("create"), "peer_id");

    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", WRITE_TEST, "--nocapture", "--test-threads=1"])
        .env(WRITE_CHILD, &b_pid)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("child B spawns");
    let child_pid = child.id();
    // Every `KEPT n` the child gets out, to EOF; the signal is sent once
    // `BEFORE_SIGNAL` of them are in, while the loop is still writing.
    let stdout = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let (signal_tx, signal_rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut last: Option<u64> = None;
        for line in stdout.lines().map_while(Result::ok) {
            // `split_once`: libtest's `test <name> ... ` can lead the first line.
            if let Some(n) = line.split_once("KEPT ").and_then(|(_, n)| n.trim().parse::<u64>().ok()) {
                last = Some(n);
                if n + 1 == BEFORE_SIGNAL {
                    let _ = signal_tx.send(());
                }
            }
        }
        last
    });
    let in_time = signal_rx.recv_timeout(std::time::Duration::from_secs(60)).is_ok();
    let term = std::process::Command::new("sh")
        .args(["-c", &format!("kill -TERM {child_pid}")])
        .status()
        .expect("kill -TERM runs");
    if !in_time || !term.success() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the child B did not report {BEFORE_SIGNAL} writes within 60 s (in_time={in_time}, term={term:?})");
    }
    let exit = child.wait().expect("child ends");
    let last = reader.join().expect("reader").expect("the child reported writes");
    eprintln!("[measure] child exit after SIGTERM: {exit:?}; last reported write: {last}");

    // Start B again on the same folder, and look up every reported write.
    let backend = Backend::load();
    backend.start_backend_peer(b_pid.clone(), String::new()).await.expect("B restarts on the same store");
    let ctx = backend.peer_context_for_test(&b_pid).expect("running");
    let missing: Vec<u64> = (0..=last).filter(|n| ctx.store().get(&path_of(&b_pid, *n)).is_none()).collect();
    let in_flight = ctx.store().get(&path_of(&b_pid, last + 1)).is_some();
    eprintln!("[measure] the write in flight at the signal (n={}) landed: {in_flight}", last + 1);
    backend.stop_backend_peer(b_pid).expect("stop");
    assert!(missing.is_empty(), "{} of {} writes B reported were gone after SIGTERM: {missing:?}", missing.len(), last + 1);
}
