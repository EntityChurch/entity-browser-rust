//! ⭐ **A whole terminal session as lines of text through the shared shell** — `process spawn`,
//! `input`, `output`, `resize`, `signal`, `show`, typed into `entity_shell`'s dispatcher over
//! `entity_shell_port::ShellBinding` (`B-378`; arch `-14-e` `BR-14e-2`; `GUIDE-SHELL-FRAMING` §4.2,
//! §8.1).
//!
//! The binding holds the caller's own peer through `entity_sdk_port::port::DirectPeer`, which is
//! exactly what a headless command line over B holds: no window, no page, no app code. The verbs are
//! the shell crate's, the work is `entity_sdk_process::client`'s, and the Terminal window runs the
//! same client, so every operation a window has here is reachable by a line of text.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_port::port::{DirectPeer, HostPeer};
use entity_shell::runtime::BoxFuture;
use entity_shell::{DispatchChunk, Shell, VerbOutput};
use entity_shell_port::{HostPeers, ShellBinding};

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn caller(seed: u8) -> Arc<PeerContext> {
    let p = PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds");
    p.start_engines();
    Arc::new(p)
}

/// A command line's session: one peer of its own, reached through its port.
struct Cli {
    me: Arc<PeerContext>,
    id: String,
}

impl entity_shell::PeerSession for Cli {
    fn peer_id(&self) -> &str {
        &self.id
    }
    fn primary_peer_id(&self) -> String {
        self.id.clone()
    }
    fn peer_ids(&self) -> Vec<String> {
        vec![self.id.clone()]
    }
    fn connected_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn peer_label(&self, _: &str) -> Option<String> {
        None
    }
}

impl HostPeers for Cli {
    fn host_peer(&self, peer_id: &str) -> Option<Box<dyn HostPeer + '_>> {
        (peer_id == self.id).then(|| Box::new(DirectPeer::new(self.me.clone())) as Box<dyn HostPeer>)
    }
}

/// One line, as a command line runs it: dispatch, drive the verb's task, read its answer.
async fn line(shell: &mut Shell, binding: &ShellBinding<Cli>, text: &str) -> Result<String, String> {
    let task: Arc<Mutex<Option<BoxFuture<'static, ()>>>> = Default::default();
    let slot = task.clone();
    let out = entity_shell::dispatcher::dispatch(text, shell, binding, None, &(), move |t| {
        *slot.lock().unwrap() = Some(t);
    })
    .expect("`process` is one of the shell's verbs")
    .map_err(|e| e.message)?;
    let VerbOutput::Dispatch(mut rx) = out else {
        panic!("{text}: a process verb answers a Dispatch stream");
    };
    let running = task.lock().unwrap().take();
    if let Some(t) = running {
        t.await;
    }
    let mut answer = Err(format!("{text}: no answer"));
    while let Some(chunk) = rx.recv().await {
        match chunk {
            DispatchChunk::Complete(s) => answer = Ok(s),
            DispatchChunk::Failed(e) => answer = Err(e.message),
            _ => {}
        }
    }
    answer
}

async fn record_when(backend: &Backend, b: &str, ok: impl Fn(&HostSettingsRecord) -> bool) -> HostSettingsRecord {
    for _ in 0..100 {
        let r = backend
            .peer_context_for_test(b)
            .and_then(|ctx| ctx.store().get(&host_settings::record_path(b)))
            .and_then(|e| HostSettingsRecord::from_entity(&e).ok());
        if let Some(r) = r {
            if ok(&r) {
                return r;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the record never said so");
}

/// Read `process output` from page 0 until `want` is in it, or until the log has ended.
async fn output_until(shell: &mut Shell, binding: &ShellBinding<Cli>, at: &str, want: &str) -> String {
    let mut last = String::new();
    for _ in 0..100 {
        last = line(shell, binding, &format!("process output {at}")).await.expect("the output reads");
        if last.contains(want) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("never printed {want:?}: {last}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_is_driven_by_lines_of_text_through_the_shared_shell() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let me = caller(93);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("verbs".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), me.peer_id().to_string()).await.expect("start");
    me.connect_to(&field(&started, "ws_addr")).await.expect("reach B");
    let set = me
        .execute(
            &host_settings::handler_uri(&b),
            host_settings::SET,
            host_settings::set_params(&Setting::Terminal(true)).unwrap(),
            entity_handler::ExecuteOptions {
                resource: Some(entity_capability::ResourceTarget {
                    targets: vec![host_settings::record_path(&b)],
                    exclude: vec![],
                }),
                ..Default::default()
            },
        )
        .await
        .expect("the dispatch lands");
    assert_eq!(set.status, 200, "{:?}", set.result);
    let rec = record_when(&backend, &b, |r| r.shows(&Setting::Terminal(true))).await;
    let program = rec.terminal_program.clone().expect("B names its shell");
    me.connect_to(&rec.ws_addr.clone().expect("an address")).await.expect("reach B after its restart");

    let id = me.peer_id().to_string();
    let binding = ShellBinding::new(Cli { me: me.clone(), id: id.clone() });
    let mut shell = Shell::with_wd(&id, format!("/{id}/"));

    // --- spawn: the grant's program starts; another is refused in the host's words ---------------
    let refused = line(&mut shell, &binding, &format!("process spawn /{b}/host/process/ /bin/cat")).await;
    assert!(
        refused.as_ref().is_err_and(|why| why.contains("403 capability_denied")),
        "a program the grant does not name, the code named in the verb's line: {refused:?}"
    );
    let spawned = line(&mut shell, &binding, &format!("process spawn /{b}/host/process/ {program} --cols 100"))
        .await
        .expect("the shell starts");
    let at = spawned
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("← started "))
        .unwrap_or_else(|| panic!("the answer names the record: {spawned}"))
        .to_string();
    assert!(at.starts_with(&format!("/{b}/host/process/")), "{at}");
    // Process Am. 8 19.1: the log is its own subtree, `host/process-output/{prefix}{id}/output`.
    let log = entity_sdk_process::client::output_log(&at).expect("a record names its log");
    assert!(spawned.contains(&format!("output: {log}")), "{spawned}");

    // --- cd, then everything by a relative path: the host is the path's peer ---------------------
    line(&mut shell, &binding, "process show nothing-here").await.expect_err("a relative path off the bound peer reads nothing");
    shell.set_wd(format!("/{b}/host/process/"));
    let rel = at.rsplit('/').next().unwrap().to_string();

    // --- input, twice (each learns its own next seq); output shows both answers ------------------
    line(&mut shell, &binding, &format!("process input {rel} echo verb-$((40+2))")).await.expect("input lands");
    line(&mut shell, &binding, &format!("process input {rel} echo verb-$((50+3))")).await.expect("input lands again");
    let printed = output_until(&mut shell, &binding, &rel, "verb-53").await;
    assert!(printed.contains("verb-42"), "the first line ran too: {printed}");

    // --- resize, show, hang up, and the ending reads as a person says it -------------------------
    line(&mut shell, &binding, &format!("process resize {rel} 120 40")).await.expect("resize");
    let shown = line(&mut shell, &binding, &format!("process show {rel}")).await.expect("the record reads");
    assert!(shown.contains("running") && shown.contains(&program), "{shown}");
    line(&mut shell, &binding, &format!("process signal {rel} hangup")).await.expect("hang up");
    let mut ending = String::new();
    for _ in 0..50 {
        ending = line(&mut shell, &binding, &format!("process show {rel}")).await.expect("the record reads");
        if ending.contains("ended") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ending.lines().any(|l| l.trim_start().starts_with("ended") && l.trim_end().ends_with("hangup")), "{ending}");
    let after = line(&mut shell, &binding, &format!("process input {rel} echo too-late")).await.expect("answered, not refused");
    assert!(after.contains("has ended"), "input to an ended process says so (15.4): {after}");
}
