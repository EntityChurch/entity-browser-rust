//! ⛔ **Full access given before the manager grant widens still covers what it widened to, after B
//! restarts** (`B-380`; `QUESTIONS-2026-12-15-d` T-1), and **a subscription on the output log is
//! what keeps a shell alive** (§5.4; the pane's doorbell was on the record, 12-15 (f)).
//!
//! The operator's road, exactly: the WebView (the manager) gives the browser full access while B
//! serves no terminal; the person turns the terminal on, B restarts and its manager grant gains
//! `host/process` and the output subtree; the browser opens a shell and reads what it prints.
//! ⛔ **Falsify** by making `manager_grant::seed_manager_grant` skip `reseed_full_access`: the
//! browser's spawn is `403`, the one-time copy this replaced.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_handler::{ExecuteOptions, HandlerResult};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder, SubscribeOptions};
use entity_sdk_process::records::{self, Answer, InputRequest, ProcessRecord, SpawnRequest, Terminal};

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn caller(seed: u8) -> PeerContext {
    let p = PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds");
    p.start_engines();
    p
}

fn on(resource: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![resource.to_string()], exclude: vec![] }),
        ..Default::default()
    }
}

fn empty() -> entity_entity::Entity {
    entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).expect("empty params")
}

async fn get(who: &PeerContext, b: &str, path: &str) -> HandlerResult {
    who.execute(&format!("entity://{b}/system/tree"), "get", empty(), on(path)).await.expect("the dispatch lands")
}

async fn process(who: &PeerContext, b: &str, op: &str, params: entity_entity::Entity, at: Option<&str>) -> HandlerResult {
    let namespace = format!("/{b}/{}/", entity_sdk_process::PATTERN);
    who.execute(&format!("entity://{b}/{}", entity_sdk_process::PATTERN), op, params, on(at.unwrap_or(&namespace)))
        .await
        .expect("the dispatch lands")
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
    panic!("the record never said so");
}

fn spawn_request(program: &str, key: &str, idle_ms: u64) -> SpawnRequest {
    SpawnRequest {
        program: program.to_string(),
        args: vec![],
        cwd: None,
        env: Default::default(),
        terminal: Some(Terminal { cols: 80, rows: 24, term: "xterm-256color".into() }),
        cut: None,
        retain: None,
        idle_hangup_ms: Some(idle_ms),
        idempotency_key: key.into(),
    }
}

async fn spawn(who: &PeerContext, b: &str, program: &str, key: &str, idle_ms: u64) -> (String, String) {
    let r = process(who, b, "spawn", spawn_request(program, key, idle_ms).to_entity().unwrap(), None).await;
    assert_eq!(r.status, 200, "the given peer's spawn: {:?}", r.result);
    let a = Answer::decode(&r.result).expect("a spawn answer");
    (format!("/{b}/{}/{}", entity_sdk_process::PATTERN, a.record.id), a.log)
}

async fn record(who: &PeerContext, b: &str, at: &str) -> ProcessRecord {
    let r = get(who, b, at).await;
    assert_eq!(r.status, 200, "the record: {:?}", r.result);
    ProcessRecord::from_entity(&r.result).expect("a record")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_access_given_before_the_terminal_reads_the_terminal_after_the_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(91);
    let browser = caller(92);
    let stranger = caller(93);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("full-access".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    manager.connect_to(&field(&started, "ws_addr")).await.expect("the manager reaches B");

    // --- a stranger asks for full access for itself: refused --------------------------------------
    let give = |who: String| FullAccess { peer: who, entry: None }.to_entity().unwrap();
    let me = stranger.peer_id().to_string();
    stranger.connect_to(&field(&started, "ws_addr")).await.expect("the stranger reaches B");
    let poke = stranger
        .execute(&host_settings::handler_uri(&b), access::GIVE_FULL_ACCESS, give(me.clone()), on(&access::full_access_path(&b, &me)))
        .await
        .expect("the dispatch lands");
    assert_eq!(poke.status, 403, "a peer holding nothing gave itself full access: {:?}", poke.result);

    // --- the manager gives the browser full access, while B serves no terminal -------------------
    let them = browser.peer_id().to_string();
    let given = manager
        .execute(&host_settings::handler_uri(&b), access::GIVE_FULL_ACCESS, give(them.clone()), on(&access::full_access_path(&b, &them)))
        .await
        .expect("the dispatch lands");
    assert_eq!(given.status, 200, "{:?}", given.result);
    let mismatched = manager
        .execute(&host_settings::handler_uri(&b), access::GIVE_FULL_ACCESS, give(them.clone()), on(&access::full_access_path(&b, &me)))
        .await
        .expect("the dispatch lands");
    assert_eq!(mismatched.status, 400, "the marker named one peer and the params another: {:?}", mismatched.result);

    // --- the person turns the terminal on: B restarts, and the manager grant widens ---------------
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
    let on_now = record_when(&backend, &b, |r| r.shows(&Setting::Terminal(true))).await;
    let program = on_now.terminal_program.clone().expect("B names its shell");
    let addr = on_now.ws_addr.clone().expect("B states where it listens");

    // --- the browser, connected after the restart, opens a shell and reads what it prints --------
    browser.connect_to(&addr).await.expect("the browser reaches B");
    let (at, log) = spawn(&browser, &b, &program, "full-1", 60_000).await;
    let typed = InputRequest { seq: 0, bytes: Some(b"echo marker-$((40+2))\n".to_vec()), close: false };
    let input = process(&browser, &b, "input", typed.to_entity().unwrap(), Some(&at)).await;
    assert_eq!(input.status, 200, "{:?}", input.result);
    let mut seen = String::new();
    for _ in 0..100 {
        let head = get(&browser, &b, &log).await;
        assert_eq!(head.status, 200, "⛔ the browser's output read, refused: the stale copy ({:?})", head.result);
        let head = entity_sdk_append_log::HeadView::decode(&head.result, records::TYPE_OUTPUT_HEAD).expect("a head");
        seen.clear();
        for n in head.held() {
            let page = get(&browser, &b, &format!("{log}/{n}")).await;
            assert_eq!(page.status, 200, "page {n}: {:?}", page.result);
            for (_, bytes) in records::decode_output_page(&page.result).expect("a page").1 {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
        if seen.contains("marker-42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seen.contains("marker-42"), "the shell's answer never reached the browser: {seen:?}");
    let _ = process(&browser, &b, "signal", records::signal_params(records::SIGNAL_HANGUP).unwrap(), Some(&at)).await;

    // --- §5.4: a subscription on the LOG keeps a quiet shell; one on the record does not ---------
    const IDLE: u64 = 1_500;
    let (kept, kept_log) = spawn(&browser, &b, &program, "full-2", IDLE).await;
    let _held = browser
        .subscribe_at_with_options(b.clone(), format!("{kept_log}/*"), SubscribeOptions::default(), |_| {})
        .await
        .expect("the browser subscribes to the output");
    let (dropped, _) = spawn(&browser, &b, &program, "full-3", IDLE).await;
    let _wrong = browser
        .subscribe_at_with_options(b.clone(), format!("{dropped}/*"), SubscribeOptions::default(), |_| {})
        .await
        .expect("the browser subscribes to the record");
    tokio::time::sleep(Duration::from_millis(IDLE * 3)).await;
    let (k, d) = (record(&browser, &b, &kept).await, record(&browser, &b, &dropped).await);
    assert!(!k.is_ended(), "a shell whose output was followed was hung up as idle: {k:?}");
    assert!(d.is_ended() && d.ended_by.as_deref() == Some(records::ENDED_BY_HANGUP), "{d:?}");
    let _ = process(&browser, &b, "signal", records::signal_params(records::SIGNAL_HANGUP).unwrap(), Some(&kept)).await;

    // --- the marker is still there, naming the entry B wrote this start ---------------------------
    let ctx = backend.peer_context_for_test(&b).expect("B runs");
    let marker = FullAccess::from_entity(&ctx.store().get(&access::full_access_path(&b, &them)).expect("the marker")).unwrap();
    assert_eq!(marker.entry, ctx.store().bound_hash(&access::policy_path(&b, &them)).map(|h| h.to_hex()));

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}
