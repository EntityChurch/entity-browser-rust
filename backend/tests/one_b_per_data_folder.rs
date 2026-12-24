//! **One B per data folder** (`B-203`). Two processes starting the same peer
//! on different ports — the second refuses, and names the folder.
//!
//! ⛔ **The port is not the lock.** Both processes run on
//! `ENTITY_BROWSER_PEER_PORT=0`, so a guard keyed to the port would let both
//! start on one SQLite store. The guard is the data folder's, and it is held
//! by an OS lock, so a B that dies any way at all (here: SIGKILL) releases it.
//!
//! Its own test binary because it sets process-wide environment.

use entity_browser_backend::Backend;

const HOLD_CHILD: &str = "ENTITY_BROWSER_TEST_HOLD_CHILD";
const HOLD_TEST: &str = "a_second_b_on_the_same_data_folder_is_refused_until_the_first_dies";

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_b_on_the_same_data_folder_is_refused_until_the_first_dies() {
    use std::io::BufRead;

    if let Ok(pid) = std::env::var(HOLD_CHILD) {
        // The child: start B on the parent's folder, say so, and hold it until killed.
        // ⚠ `backend` is kept: the lock lives in the runtime the `Backend` owns,
        // and a temporary `Backend` would release it while the listener served on.
        let backend = Backend::load();
        let started = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            backend.start_backend_peer(pid, String::new()),
        )
        .await;
        started.expect("child boot in time").expect("child boot");
        println!("B-READY");
        std::future::pending::<()>().await;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let data_dir = tmp.path().join("peers");
    std::env::set_var("ENTITY_DATA_DIR", &data_dir);
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");
    let b_pid = field(&Backend::load().create_backend_peer(Some("lock-test".into())).expect("create"), "peer_id");

    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", HOLD_TEST, "--nocapture", "--test-threads=1"])
        .env(HOLD_CHILD, &b_pid)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("child B spawns");
    // Bounded, and `ends_with`: libtest prints `test <name> ... ` with no newline
    // while the test runs (`app_files_on_b.rs` has the same reader).
    let stdout = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let seen = stdout.lines().map_while(Result::ok).any(|l| l.trim_end().ends_with("B-READY"));
        let _ = ready_tx.send(seen);
    });
    let ready = ready_rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap_or(false);
    if !ready {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the child B did not report started within 30 s");
    }

    // While the child holds the folder: refused, naming the folder.
    let backend = Backend::load();
    let second = backend.start_backend_peer(b_pid.clone(), String::new()).await;
    let refused = match second {
        Err(e) => e,
        Ok(_) => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("a second B started on a data folder another process holds");
        }
    };
    let folder = data_dir.canonicalize().unwrap_or(data_dir.clone());
    assert!(
        refused.contains(&*data_dir.to_string_lossy()) || refused.contains(&*folder.to_string_lossy()),
        "the refusal does not name the data folder ({data_dir:?}): {refused}"
    );

    // The child dies without a word, and the OS releases its lock.
    child.kill().expect("SIGKILL");
    let _ = child.wait();
    backend
        .start_backend_peer(b_pid.clone(), String::new())
        .await
        .unwrap_or_else(|e| panic!("after the holder died, B still refused: {e}"));
    backend.stop_backend_peer(b_pid.clone()).expect("stop");

    // And a stop releases it too: a second start in the same process succeeds.
    backend
        .start_backend_peer(b_pid.clone(), String::new())
        .await
        .unwrap_or_else(|e| panic!("a restart after stop was refused: {e}"));
    backend.stop_backend_peer(b_pid).expect("stop");
}

