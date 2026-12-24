//! ⭐ **A whole shell session through `entity_sdk_process::client` and nothing else** — the road a
//! command line takes (`B-375`; operator 12-14: what a window does, a CLI must reach).
//!
//! A native caller holding a `DispatchHandle` over its own `PeerContext`: start a terminal on B, type
//! with `caller::InputQueue`'s numbering, follow the output with `client::next_output`, resize, hang
//! up, and read how it ended. No window, no page, no app code: if this passes, the client a pane uses
//! is the client a CLI would use, over the same wire.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_process::caller::{InputQueue, OutputFollower};
use entity_sdk_process::client;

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

/// Follow the output until `want` is in it or it ends; everything printed so far.
async fn follow_until(d: &DispatchHandle, b: &str, f: &mut OutputFollower, seen: &mut Vec<u8>, want: Option<&str>) -> bool {
    for _ in 0..100 {
        let p = client::next_output(d, b, f).await.expect("the output reads");
        seen.extend(p.bytes);
        if want.is_some_and(|w| String::from_utf8_lossy(seen).contains(w)) || p.ended {
            return p.ended;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_is_started_typed_into_followed_and_hung_up_through_the_client() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let me = caller(91);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("cli".into())).expect("create"), "peer_id");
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

    let d = DispatchHandle::Direct(me.clone());

    // --- start, through the client -------------------------------------------------------------
    let refused = client::spawn_terminal(&d, &b, "/bin/cat", 80, 24, Some(60_000), "cli-0").await;
    assert!(
        refused.as_ref().is_err_and(|e| (e.status(), e.code()) == (Some(403), Some("capability_denied"))),
        "a program the grant does not name, refused typed: {refused:?}"
    );
    let answer = client::spawn_terminal(&d, &b, &program, 80, 24, Some(60_000), "cli-1").await.expect("the shell starts");
    let at = client::record_path(&b, &answer.record.id);
    // Process Am. 8 19.1: the log is its own subtree, never beneath the record.
    assert_eq!(Some(answer.log.clone()), entity_sdk_process::client::output_log(&at));
    let again = client::spawn_terminal(&d, &b, &program, 80, 24, Some(60_000), "cli-1").await.expect("a repeat answers");
    assert_eq!(again.record.id, answer.record.id, "the same key starts nothing new (13.1)");

    // --- type, numbered by the caller's queue; follow the output -------------------------------
    let mut input = InputQueue::new(8, 16 * 1024);
    let mut follower = OutputFollower::new(answer.log.clone());
    input.push(b"echo cli-$((40+2))\n");
    while let Some((seq, bytes)) = input.next_send() {
        let a = client::send_input(&d, &b, &at, seq, bytes).await.expect("input lands");
        input.answered(seq, &a);
    }
    assert!(input.is_idle(), "every request answered");
    let mut seen = Vec::new();
    follow_until(&d, &b, &mut follower, &mut seen, Some("cli-42")).await;
    assert!(String::from_utf8_lossy(&seen).contains("cli-42"), "the shell's answer: {:?}", String::from_utf8_lossy(&seen));

    // --- resize, hang up, and the ending reads as a person says it -----------------------------
    client::resize(&d, &b, &at, 100, 30).await.expect("resize");
    client::hang_up(&d, &b, &at).await.expect("hang up");
    assert!(follow_until(&d, &b, &mut follower, &mut seen, None).await, "the log ends after a hangup");
    let mut ending = String::new();
    for _ in 0..50 {
        let r = client::read_record(&d, &b, &at).await.expect("the record reads");
        if r.is_ended() {
            ending = client::ending(&r);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(ending, "hangup");
}
