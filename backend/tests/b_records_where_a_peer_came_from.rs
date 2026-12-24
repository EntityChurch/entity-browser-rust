//! ⛔ **Where did this peer connect from?** — `AUDIT-2026-12-17-g` §13, `B-400`.
//!
//! The operator, 12-17 (g): before giving a peer anything, a person needs to see how it is connected —
//! localhost, the LAN, or across the internet, and from which address. The protocol has the record for
//! it: `system/connection/{peer_id}/{session}` with `transport` and `address`, *"written … when the
//! session is established"* (ENTITY-CORE-PROTOCOL §3.13). core-rust writes it on the DIALER side only
//! (`core/peer/src/remote.rs`, three call sites of `write_connection_active`), so B, which is dialed,
//! holds none for the peers that connect to it.
//!
//! This pins that over the wire: the dialer holds a record of B, and B holds none of the dialer. When
//! the accepting side writes its record, the ⛔ assertion flips, and the Connections screen can say
//! where a peer came from.
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::Backend;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_holds_no_record_of_where_a_peer_that_dialed_it_came_from() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(95);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("whence".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    manager.connect_to(&field(&started, "ws_addr")).await.expect("reaches B");
    tokio::time::sleep(Duration::from_millis(300)).await;

    let dialer_side: Vec<String> = manager
        .store()
        .list(&format!("/{}/system/connection/", manager.peer_id()))
        .into_iter()
        .map(|e| e.path)
        .collect();
    let ctx = backend.peer_context_for_test(&b).expect("B runs");
    let accepting_side: Vec<String> =
        ctx.store().list(&format!("/{b}/system/connection/")).into_iter().map(|e| e.path).collect();
    eprintln!("[whence] the dialer's records: {dialer_side:?}");
    eprintln!("[whence] B's records: {accepting_side:?}");

    assert!(!dialer_side.is_empty(), "the dialer recorded no connection to B: the measurement is blind");
    assert!(
        accepting_side.is_empty(),
        "⛔ flips when core-rust writes the accepting side's §3.13 record: B now knows where a peer came from"
    );

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}
