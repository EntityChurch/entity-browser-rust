//! **A peer holding the manager grant changes the native peer's settings over the connection, and
//! reads them back from B's own tree; a peer holding nothing can do neither** (`B-376`,
//! `host_settings`; arch `-13-e` §3: administering B is a caller with grants).
//!
//! The whole product road: `Backend::load` → `start_backend_peer` with the manager named (B seeds
//! the product's own manager grant and installs the product's handler) → a real WebSocket
//! connection under enforcement → `app/host-settings:set` and `system/tree:get` on the record.
//!
//! Its own test binary because it sets process-wide environment and installs the process-wide
//! tracing subscriber (the log level is a live setting).

use std::sync::Arc;
use std::time::Duration;

use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_browser_backend::Backend;
use entity_handler::ExecuteOptions;
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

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

fn on(resource: String) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![resource], exclude: vec![] }),
        ..Default::default()
    }
}

/// `set` from `who`, as the product's front end sends it: the record's path is the resource.
async fn set(who: &PeerContext, b: &str, setting: &Setting) -> entity_handler::HandlerResult {
    who.execute(
        &host_settings::handler_uri(b),
        host_settings::SET,
        host_settings::set_params(setting).unwrap(),
        on(host_settings::record_path(b)),
    )
    .await
    .expect("the dispatch lands")
}

fn outcome(r: &entity_handler::HandlerResult) -> String {
    let v: ciborium::Value = ciborium::from_reader(r.result.data.as_slice()).expect("cbor");
    v.as_map()
        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("outcome")))
        .and_then(|(_, v)| v.as_text())
        .unwrap_or("")
        .to_string()
}

/// B's record, read from B's own tree (the gate's road in, `test-rig`).
async fn record_at_b(backend: &Backend, b: &str) -> Option<HostSettingsRecord> {
    let ctx = backend.peer_context_for_test(b)?;
    let entity = ctx.store().get(&host_settings::record_path(b))?;
    HostSettingsRecord::from_entity(&entity).ok()
}

/// Wait for the record to satisfy `ok`: a restart rewrites it when B is back up.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_granted_peer_changes_bs_settings_and_reads_them_and_a_stranger_does_neither() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");
    entity_browser_backend::backend_log::init_tracing();

    let manager = caller(71);
    let stranger = caller(72);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("settings".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    let addr = field(&started, "ws_addr");

    // --- B states its settings at start, in its own tree ---------------------------------------
    let first = record_when(&backend, &b, |_| true).await;
    eprintln!("[host-settings] at start: {first:?}");
    assert!(first.signaling_node && first.signaling_serving, "the default is a rendezvous, and it is served");

    // --- the manager reads the record over the connection --------------------------------------
    manager.connect_to(&addr).await.expect("the manager reaches B");
    let read = manager
        .execute(&format!("entity://{b}/system/tree"), "get", empty(), on(host_settings::record_path(&b)))
        .await
        .expect("the dispatch lands");
    assert_eq!(read.status, 200, "the manager grant reads B's settings record: {:?}", read.result);

    // --- a stranger can neither read nor change them -------------------------------------------
    stranger.connect_to(&addr).await.expect("the stranger reaches the listener");
    let peek = stranger
        .execute(&format!("entity://{b}/system/tree"), "get", empty(), on(host_settings::record_path(&b)))
        .await
        .expect("the dispatch lands");
    assert_eq!(peek.status, 403, "a peer holding nothing reads B's settings");
    let poke = set(&stranger, &b, &Setting::LogLevel("trace".into())).await;
    assert_eq!(poke.status, 403, "a peer holding nothing changes B's settings");
    assert_ne!(record_at_b(&backend, &b).await.unwrap().log_level, "trace");

    // --- a live setting: applied in the call, and the record says so ---------------------------
    let level = set(&manager, &b, &Setting::LogLevel("debug".into())).await;
    assert_eq!((level.status, outcome(&level).as_str()), (200, "applied"), "{:?}", level.result);
    assert_eq!(record_at_b(&backend, &b).await.unwrap().log_level, "debug");
    let bad = set(&manager, &b, &Setting::LogLevel("loud".into())).await;
    assert_eq!(bad.status, 400, "an unknown level is refused, not stored");

    // --- `B-441`: B names itself, asked by the manager; every connected peer reads the name ------
    let named = set(&manager, &b, &Setting::Name("home desktop".into())).await;
    assert_eq!((named.status, outcome(&named).as_str()), (200, "applied"), "{:?}", named.result);
    assert!(record_at_b(&backend, &b).await.unwrap().shows(&Setting::Name("home desktop".into())));
    let blank = set(&manager, &b, &Setting::Name("   ".into())).await;
    assert_eq!(blank.status, 400, "a blank name is refused, not stored");
    let renamed = set(&stranger, &b, &Setting::Name("evil twin".into())).await;
    assert_eq!(renamed.status, 403, "a peer holding nothing renames B");
    // The stranger holds no grant of B's, and still reads what B calls itself — that one path only
    // (`default`'s standing floor); the settings record above stayed 403.
    let profile = stranger
        .execute(&format!("entity://{b}/system/tree"), "get", empty(), on(entity_sdk_convention::peer::self_alias_path(&b)))
        .await
        .expect("the dispatch lands");
    assert_eq!(profile.status, 200, "a connected peer cannot read B's name: {:?}", profile.result);
    assert_eq!(entity_sdk_feed::profile::self_name(&profile.result, &b).as_deref(), Some("home desktop"));

    // A host started without an app has none to serve, and says so rather than pretending.
    let app = set(&manager, &b, &Setting::AppServer(true)).await;
    assert_eq!(app.status, 400, "{:?}", app.result);

    // --- a setting that restarts B: answered first, then B comes back without a rendezvous -----
    let node = set(&manager, &b, &Setting::SignalingNode(false)).await;
    assert_eq!((node.status, outcome(&node).as_str()), (200, "restarting"), "{:?}", node.result);
    let after = record_when(&backend, &b, |r| !r.signaling_node).await;
    eprintln!("[host-settings] after the restart: {after:?}");
    assert!(!after.signaling_serving, "B came back still serving a rendezvous it was told to stop");
    assert_eq!(
        field(&backend.list_backend_peers().into_iter().find(|p| field(p, "peer_id") == b).unwrap(), "status"),
        "running",
        "B did not come back"
    );
    assert!(after.shows(&Setting::SignalingNode(false)), "the record B rewrote does not show what was asked");

    // --- asking for what is already set restarts nothing ----------------------------------------
    // (operator's desktop, 12-13: a row that had not caught up was pressed again and B restarted
    // a second time for a change it had already made.)
    // (The test's B binds an ephemeral port, so it comes back on another: the record says which.)
    let readdr = after.ws_addr.clone().expect("B states where it listens");
    manager.connect_to(&readdr).await.expect("the manager reaches B again after its restart");
    let again = set(&manager, &b, &Setting::SignalingNode(false)).await;
    assert_eq!((again.status, outcome(&again).as_str()), (200, "applied"), "{:?}", again.result);
    let still = manager
        .execute(&format!("entity://{b}/system/tree"), "get", empty(), on(host_settings::record_path(&b)))
        .await
        .expect("the same connection still works: B did not restart");
    assert_eq!(still.status, 200);

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}

fn empty() -> entity_entity::Entity {
    entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).expect("empty params")
}
