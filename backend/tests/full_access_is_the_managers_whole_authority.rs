//! ⛔ **What *Give full access* gives, measured over the wire** (`AUDIT-2026-12-17-g` P1, P3).
//!
//! *Give full access* (`B-380`) writes the manager grant, unchanged, as the other peer's policy entry
//! on B. That grant carries `system/capability:configure` over every entry and the give/take verbs,
//! so a peer given full access can do what the window does with grants. This pins that, so a change
//! to it is a decision someone made and not a side effect:
//!
//! 1. X, given full access by the manager, gives full access to a stranger Y (transitive);
//! 2. X rewrites the MANAGER's own policy entry on B, narrower, and the manager is refused until
//!    B's next start re-seeds it.
//!
//! ⚠ **This characterizes today's behaviour; it is not the behaviour arch ruled for** (`-13-g`
//! BR-13g-1: administering B is a role assignment, a purpose is a delegated token, and a second
//! giver never rewrites the standing entry). When that lands, the two ⛔ assertions flip.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{self as host_settings};
use entity_capability::{GrantEntry, IdScope, PathScope};
use entity_ecf::Value;
use entity_handler::{ExecuteOptions, HandlerResult};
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

fn on(resource: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![resource.to_string()], exclude: vec![] }),
        ..Default::default()
    }
}

fn empty() -> entity_entity::Entity {
    entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&Value::Null)).expect("empty params")
}

async fn get(who: &PeerContext, b: &str, path: &str) -> HandlerResult {
    who.execute(&format!("entity://{b}/system/tree"), "get", empty(), on(path)).await.expect("the dispatch lands")
}

async fn give(giver: &PeerContext, b: &str, peer: &str) -> HandlerResult {
    let params = FullAccess { peer: peer.to_string(), entry: None }.to_entity().unwrap();
    giver
        .execute(&host_settings::handler_uri(b), access::GIVE_FULL_ACCESS, params, on(&access::full_access_path(b, peer)))
        .await
        .expect("the dispatch lands")
}

/// `configure` an entry for `target` holding only a read of B's grants doorbell — a grant every
/// full-access holder can confer (S-15), and far less than the manager's.
async fn narrow(giver: &PeerContext, b: &str, target: &str) -> HandlerResult {
    let only = GrantEntry {
        readable: true,
        handlers: PathScope::new(vec!["system/tree".into()]),
        resources: PathScope::new(vec![access::grants_changed_path(b)]),
        operations: IdScope::new(vec!["get".into()]),
        peers: None,
        constraints: None,
        allowances: None,
    };
    let grants = Value::Array(vec![entity_capability::encode_grant_entry(&only).expect("encodes")]);
    let data = entity_ecf::to_ecf(&Value::Map(vec![
        (Value::Text("grants".into()), grants),
        (Value::Text("peer_pattern".into()), Value::Text(access::policy_key(target))),
    ]));
    let params = entity_entity::Entity::new(entity_types::TYPE_CAP_POLICY_ENTRY, data).expect("policy params");
    let path = format!("/{b}/system/capability/policy/{}", access::policy_key(target));
    giver
        .execute(&format!("entity://{b}/system/capability"), "configure", params, on(&path))
        .await
        .expect("the dispatch lands")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_given_full_access_holds_the_managers_whole_authority() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(91);
    let x = caller(92);
    let y = caller(93);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("transitive".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    let addr = field(&started, "ws_addr");
    let record = host_settings::record_path(&b);
    for p in [&manager, &x, &y] {
        p.connect_to(&addr).await.expect("reaches B");
    }
    assert_eq!(get(&y, &b, &record).await.status, 403, "a stranger read B's settings");

    // The manager gives X full access; X renews.
    assert_eq!(give(&manager, &b, x.peer_id()).await.status, 200);
    x.renew(&b).await.expect("X renews");
    assert_eq!(get(&x, &b, &record).await.status, 200, "full access given, B's settings refused");

    // --- 1. X gives the stranger Y full access ---------------------------------------------------
    let passed_on = give(&x, &b, y.peer_id()).await;
    eprintln!("[P1] X gives Y full access: {}", passed_on.status);
    y.renew(&b).await.expect("Y renews");
    let y_reads = get(&y, &b, &record).await.status;
    eprintln!("[P1] Y reads B's settings after: {y_reads}");
    assert_eq!(passed_on.status, 200, "⛔ flips with BR-13g-1: a full-access holder may give full access on");
    assert_eq!(y_reads, 200, "⛔ flips with BR-13g-1");

    // --- 2. X narrows the MANAGER's own entry ----------------------------------------------------
    assert_eq!(get(&manager, &b, &record).await.status, 200, "the manager could not read before");
    let narrowed = narrow(&x, &b, manager.peer_id()).await;
    eprintln!("[P3] X configures the manager's entry: {}", narrowed.status);
    let _ = manager.renew(&b).await;
    let after = get(&manager, &b, &record).await.status;
    eprintln!("[P3] the manager reads B's settings after: {after}");
    assert_eq!(narrowed.status, 200, "⛔ flips with BR-13g-1: a second giver rewrote the standing entry");
    assert_eq!(after, 403, "⛔ flips with BR-13g-1: the manager was locked out by a peer it gave full access");

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}
