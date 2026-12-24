//! **The manager opens a shell on B over the connection, types into it and reads what it prints —
//! only after the person turned the terminal on, and a stranger never** (`B-375`, `terminal.rs`;
//! `EXTENSION-HOST-PROCESS` `spawn`, `input`, `resize`, `signal`, the output as an append log).
//!
//! The whole product road: `Backend::load` → `start_backend_peer` with the manager named → a real
//! WebSocket connection under enforcement → `app/host-settings:set` `terminal` (B restarts, installs
//! the bridge and seeds the grant) → `host/process` from the manager, its output read through
//! `system/tree:get` exactly as the pane reads it.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_handler::{ExecuteOptions, HandlerResult};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_process::records::{self, Answer, InputAnswer, InputRequest, ProcessRecord, SpawnRequest, Terminal};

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

/// `at`: the process's path, or `None` for `spawn`, which names the namespace (16.2, Am. 5).
async fn process(who: &PeerContext, b: &str, op: &str, params: entity_entity::Entity, at: Option<&str>) -> HandlerResult {
    let namespace = format!("/{b}/{}/", entity_sdk_process::PATTERN);
    let options = on(at.unwrap_or(&namespace));
    who.execute(&format!("entity://{b}/{}", entity_sdk_process::PATTERN), op, params, options)
        .await
        .expect("the dispatch lands")
}

async fn record_at_b(backend: &Backend, b: &str) -> Option<HostSettingsRecord> {
    let ctx = backend.peer_context_for_test(b)?;
    let entity = ctx.store().get(&host_settings::record_path(b))?;
    HostSettingsRecord::from_entity(&entity).ok()
}

async fn record_when(backend: &Backend, b: &str, ok: impl Fn(&HostSettingsRecord) -> bool) -> HostSettingsRecord {
    for _ in 0..100 {
        if let Some(r) = record_at_b(backend, b).await {
            if ok(&r) {
                return r;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the record never said so: {:?}", record_at_b(backend, b).await);
}

fn spawn_request(program: &str) -> SpawnRequest {
    SpawnRequest {
        program: program.to_string(),
        args: vec![],
        cwd: None,
        env: Default::default(),
        terminal: Some(Terminal { cols: 80, rows: 24, term: "xterm-256color".into() }),
        cut: None,
        retain: None,
        idle_hangup_ms: Some(60_000),
        idempotency_key: "pane-1".into(),
    }
}

/// Everything the output log holds so far, read as the pane reads it: the head, then each held page.
async fn output_so_far(who: &PeerContext, b: &str, log: &str) -> Vec<u8> {
    let head = get(who, b, log).await;
    assert_eq!(head.status, 200, "the manager reads the output log's head: {:?}", head.result);
    let head = entity_sdk_append_log::HeadView::decode(&head.result, records::TYPE_OUTPUT_HEAD).expect("a head");
    let mut bytes = Vec::new();
    for n in head.held() {
        let page = get(who, b, &format!("{log}/{n}")).await;
        assert_eq!(page.status, 200, "page {n}: {:?}", page.result);
        let (_, items) = records::decode_output_page(&page.result).expect("a page");
        for (channel, b) in items {
            assert_eq!(channel, records::CHANNEL_TERMINAL, "a terminal is one channel");
            bytes.extend(b);
        }
    }
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_manager_opens_a_shell_only_when_the_terminal_is_on_and_a_stranger_never() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(81);
    let stranger = caller(82);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("terminal".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");

    // --- off by default: no program named, nothing served, and a spawn starts nothing ----------
    let first = record_when(&backend, &b, |_| true).await;
    assert!(!first.terminal && !first.terminal_serving && first.terminal_program.is_none(), "{first:?}");
    manager.connect_to(&field(&started, "ws_addr")).await.expect("the manager reaches B");
    let refused = process(&manager, &b, "spawn", spawn_request("/bin/sh").to_entity().unwrap(), None).await;
    assert_ne!(refused.status, 200, "a B whose terminal is off started a shell");

    // --- the person turns it on: B restarts serving host/process and names its shell -----------
    let asked = host_settings::set_params(&Setting::Terminal(true)).unwrap();
    let set = manager
        .execute(&host_settings::handler_uri(&b), host_settings::SET, asked, on(&host_settings::record_path(&b)))
        .await
        .expect("the dispatch lands");
    assert_eq!(set.status, 200, "{:?}", set.result);
    let on_now = record_when(&backend, &b, |r| r.shows(&Setting::Terminal(true))).await;
    let program = on_now.terminal_program.clone().expect("B names the shell it grants");
    assert!(program.starts_with('/'), "a program is named by absolute path: {program}");
    let addr = on_now.ws_addr.clone().expect("B states where it listens");

    // --- a stranger connected to the same B starts nothing -------------------------------------
    stranger.connect_to(&addr).await.expect("the stranger reaches the listener");
    let poke = process(&stranger, &b, "spawn", spawn_request(&program).to_entity().unwrap(), None).await;
    assert_eq!(poke.status, 403, "a peer holding nothing started a shell: {:?}", poke.result);

    // --- the manager, reconnected (its connection grant is minted at the handshake) ------------
    manager.connect_to(&addr).await.expect("the manager reaches B again after its restart");
    let other = process(&manager, &b, "spawn", spawn_request("/bin/cat").to_entity().unwrap(), None).await;
    assert_eq!(other.status, 403, "the grant names one program, literally: {:?}", other.result);
    let spawned = process(&manager, &b, "spawn", spawn_request(&program).to_entity().unwrap(), None).await;
    assert_eq!(spawned.status, 200, "the manager's spawn: {:?}", spawned.result);
    let answer = Answer::decode(&spawned.result).expect("a spawn answer");
    assert!(!answer.record.author.is_empty(), "the record names who asked (`author` under Am. 5)");
    let at = format!("/{b}/{}/{}", entity_sdk_process::PATTERN, answer.record.id);
    // Process Am. 8 19.1: the log is its own subtree, never beneath the record.
    assert_eq!(Some(answer.log.clone()), entity_sdk_process::client::output_log(&at));

    // --- typed input reaches the shell, and what it prints reaches the log ---------------------
    // `$((40+2))` so the echo of what was typed cannot satisfy the wait: only the shell's answer does.
    let typed = InputRequest { seq: 0, bytes: Some(b"echo marker-$((40+2))\n".to_vec()), close: false };
    let input = process(&manager, &b, "input", typed.to_entity().unwrap(), Some(&at)).await;
    assert_eq!(input.status, 200, "{:?}", input.result);
    let accepted = InputAnswer::decode(&input.result).expect("an input answer");
    assert!(accepted.accepted && accepted.next_seq == 1, "{accepted:?}");
    let mut seen = Vec::new();
    for _ in 0..100 {
        seen = output_so_far(&manager, &b, &answer.log).await;
        if String::from_utf8_lossy(&seen).contains("marker-42") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(String::from_utf8_lossy(&seen).contains("marker-42"), "the shell's answer never reached the log: {:?}", String::from_utf8_lossy(&seen));

    // --- resize, then hang up: the record ends, said by the caller ----------------------------
    // ⚠ `hangup`, not `terminate`: an interactive shell ignores SIGTERM (measured here: bash was
    // still running 10 s after `terminate`). Closing a terminal is a hangup, which is what a pane sends.
    let resized = process(&manager, &b, "resize", records::resize_params(100, 30).unwrap(), Some(&at)).await;
    assert_eq!(resized.status, 200, "{:?}", resized.result);
    let ended = process(&manager, &b, "signal", records::signal_params(records::SIGNAL_HANGUP).unwrap(), Some(&at)).await;
    assert_eq!(ended.status, 200, "{:?}", ended.result);
    let mut last = None;
    for _ in 0..100 {
        let r = get(&manager, &b, &at).await;
        assert_eq!(r.status, 200, "the manager reads its process's record: {:?}", r.result);
        let rec = ProcessRecord::from_entity(&r.result).expect("a record");
        if rec.is_ended() {
            last = Some(rec);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let last = last.expect("the shell never ended after a hangup");
    assert_eq!(last.ended_by.as_deref(), Some("caller"), "{last:?}");
    eprintln!("[terminal] ended: {last:?}");

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}
