//! **B serves `app/files`, and it still does on the second boot of the same
//! SQLite tree.** `DESIGN-2026-11-27-j` §6 S2.
//!
//! Read the way any other peer would: over B's real listener, enforced, by a
//! peer holding no authored grant, through `system/tree:get` on
//! `/{B}/system/handler/app/files`. `default_connection_grants` covers
//! `system/handler/*` for every authenticated connection, and
//! `backend_composition.rs` measures that floor. So this is what a remote
//! front end can DISCOVER, not merely what B's registry holds.
//!
//! ⭐ **Why the second boot is the half that matters.** workbench-go's
//! `RegisterHandler` answers 409 on a persistent second boot, because the
//! handler entity its previous session wrote is still in the tree. Our SDK
//! reclaims its own previous registration (`register_handler.rs`,
//! `a_registration_left_by_a_previous_session_is_reclaimed`), and this test
//! checks that claim on B's own SQLite store, through B's own start path.
//!
//! ⛔ **Bytes over the wire are S4's gate, not this one.** Serving a file
//! needs a file on B, and a file arrives on B by `pull` (S4). Building one here
//! by hand would gate a placement path B never uses.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;

use entity_browser_backend::Backend;
use entity_handler::ExecuteOptions;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::{PeerBuilder, PeerConfig};

/// `(pattern, sorted ops)` out of an interface entity. The same ~20 lines as
/// `backend_composition.rs`, and kept apart for the reason given there.
fn decode_interface(entity: &entity_entity::Entity) -> Option<(String, Vec<String>)> {
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let mut pattern = String::new();
    let mut operations = Vec::new();
    for (k, v) in value.as_map()? {
        match k.as_text() {
            Some("pattern") => pattern = v.as_text().unwrap_or_default().to_string(),
            Some("operations") => operations.extend(
                v.as_map()?.iter().filter_map(|(op, _)| op.as_text().map(String::from)),
            ),
            _ => {}
        }
    }
    operations.sort();
    (!pattern.is_empty()).then_some((pattern, operations))
}

/// Dial B as a stranger and read its `app/files` interface.
async fn read_app_files_interface(ws_addr: &str, b_pid: &str, seed: u8) -> (u32, Option<(String, Vec<String>)>) {
    let reader = PeerBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("the reader builds");
    let shared = reader.shared();
    reader.start_engines(&shared);
    let dialed = reader.connect_to(ws_addr).await.expect("the reader reaches B");
    assert_eq!(dialed, b_pid, "the handshake names the B we started");

    let empty = entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null))
        .expect("empty params");
    let opts = ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget {
            targets: vec![format!("/{b_pid}/system/handler/app/files")],
            exclude: vec![],
        }),
        ..Default::default()
    };
    let resp = reader
        .execute_with_options(&format!("entity://{b_pid}/system/tree"), "get", empty, opts)
        .await
        .expect("the dispatch lands");
    let iface = decode_interface(&resp.result);
    (resp.status, iface)
}

/// Both tests set process-wide environment (the data dir, `HOME`), and libtest
/// runs them in parallel. An async lock, because each holds it across awaits.
static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_serves_app_files_and_a_second_boot_of_the_same_store_still_does() {
    let _env = ENV_LOCK.lock().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let backend = Backend::load();
    let b_pid = field(&backend.create_backend_peer(Some("files-test".into())).expect("create"), "peer_id");
    let want = Some(("app/files".to_string(), vec!["get-request".to_string(), "get-version-request".to_string()]));

    for boot in 1..=2u8 {
        let started = backend
            .start_backend_peer(b_pid.clone(), String::new())
            .await
            .unwrap_or_else(|e| panic!("boot {boot} of the same SQLite store refused to start: {e}"));
        let (status, iface) = read_app_files_interface(&field(&started, "ws_addr"), &b_pid, 60 + boot).await;
        assert_eq!(status, 200, "boot {boot}: a stranger cannot see B's app/files (404 = not installed)");
        assert_eq!(iface, want, "boot {boot}: B's app/files interface");
        backend.stop_backend_peer(b_pid.clone()).expect("stop");
    }
}

/// Set in the child process: the peer id it boots, then holds until killed.
const KILL_CHILD: &str = "ENTITY_BROWSER_TEST_KILL_CHILD";
const KILL_TEST: &str = "a_killed_b_boots_again_on_the_same_store_and_still_serves_app_files";

/// ⭐ **The second boot B actually has.** A clean stop unregisters `app/files`
/// (dropping the handle closes it), so the first test's second boot finds a
/// clean tree. B has no signal handler (`B-202`), so a logout, a shutdown or a
/// `kill` ends it with the registration still in SQLite, and THAT is the boot
/// workbench-go's 409 is about.
///
/// So this test re-executes its own binary as a child that boots B and waits.
/// The parent SIGKILLs the child, checks on disk that the killed B's handler
/// entity survived (else the second boot would be a clean one and prove
/// nothing), then boots B again and reads `app/files` as a stranger.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_killed_b_boots_again_on_the_same_store_and_still_serves_app_files() {
    use std::io::BufRead;

    if let Ok(pid) = std::env::var(KILL_CHILD) {
        // The child: boot B on the parent's store, say so, and wait to be killed.
        eprintln!("[child] load");
        let backend = Backend::load();
        eprintln!("[child] start");
        let started = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            backend.start_backend_peer(pid, String::new()),
        )
        .await;
        eprintln!("[child] started: {:?}", started.as_ref().map(|r| r.as_ref().map(|_| ())));
        started.expect("child boot in time").expect("child boot");
        println!("B-READY");
        std::future::pending::<()>().await;
    }

    let _env = ENV_LOCK.lock().await;

    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");
    let b_pid = field(&Backend::load().create_backend_peer(Some("kill-test".into())).expect("create"), "peer_id");

    // Boot 1, in a child, ended by SIGKILL.
    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", KILL_TEST, "--nocapture", "--test-threads=1"])
        .env(KILL_CHILD, &b_pid)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("child B spawns");
    // `ends_with`, not equality: libtest prints `test <name> ... ` with no
    // newline while the test runs, so the marker lands at the end of that line.
    // Bounded: a child that stalls in its boot must fail this test, not hang it
    // (it did, once: the parent blocked on the pipe for as long as the child lived).
    let stdout = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let seen = stdout.lines().map_while(Result::ok).any(|l| l.trim_end().ends_with("B-READY"));
        let _ = ready_tx.send(seen);
    });
    let ready = ready_rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap_or(false);
    child.kill().expect("SIGKILL");
    let _ = child.wait();
    assert!(ready, "the child B did not report booted within 30 s (stalled in its boot, or died)");

    // The precondition, read off the killed B's own store.
    let kept = entity_browser_backend::persistence::load_all_peers()
        .into_iter()
        .find(|p| p.peer_id == b_pid)
        .expect("the killed B's identity is on disk");
    let stale = {
        let ctx = entity_sdk::PeerContextBuilder::new()
            .keypair(kept.keypair)
            .sqlite(kept.sqlite_path.as_ref().expect("B persists to SQLite"))
            .build()
            .expect("the killed B's store opens");
        ctx.store().get(&format!("/{b_pid}/app/files")).is_some()
    };
    assert!(
        stale,
        "a SIGKILLed B left no app/files registration in its store, so the boot below is a clean \
         one and this test proves nothing about the reclaim (if this is now the normal case, the \
         write-behind lost the registration: record that, it is B-202's question)"
    );

    // Boot 2, in this process, on the same store.
    let backend = Backend::load();
    let started = backend
        .start_backend_peer(b_pid.clone(), String::new())
        .await
        .unwrap_or_else(|e| panic!("a killed B's store refused its next boot: {e}"));
    let (status, iface) = read_app_files_interface(&field(&started, "ws_addr"), &b_pid, 70).await;
    assert_eq!(status, 200, "after a kill, a stranger cannot see B's app/files");
    assert_eq!(iface, Some(("app/files".to_string(), vec!["get-request".to_string(), "get-version-request".to_string()])));
    backend.stop_backend_peer(b_pid).expect("stop");
}
