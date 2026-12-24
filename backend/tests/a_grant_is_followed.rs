//! ⛔⛔ **A grant is followed, never sampled — both ways** (AUDIT-2026-12-17-a).
//!
//! The operator's road, 12-17, measured on their B: a browser connected, THEN was given full access,
//! and held its connect-time token (the floor and `default`) ever after — every Builds read refused,
//! with nothing telling it why. And the security half the audit found under it: B's entries carry no
//! `ttl_ms`, so a token minted under a wider entry stayed spendable after the entry narrowed.
//!
//! Over the wire, against a real B:
//! 1. a browser connected before it was given anything may subscribe to B's grants doorbell;
//! 2. giving it full access rings that doorbell, and one `connect:renew` later it reads what the
//!    grant gives — no reconnect, no 403 first;
//! 3. taking full access back rings again and **the token it already holds is refused**;
//! 4. an entry removed behind B's back leaves the token spendable until [`policy::enforce_all`],
//!    which revokes it (what every start does).
//!
//! ⛔ **Falsify** (each red on its own): drop `settle` from `policy::remove` (3: no ring, and the held token still reads); drop
//! `doorbell_grants` from `default` in `host.rs` (1 is `403`); skip `ring` (2 times out); drop the
//! `default` merge from `policy::write` (2 times out: giving was a narrowing, the browser's
//! connect-time token was revoked and its subscription ended with it — measured 12-17).
//!
//! Its own test binary because it sets process-wide environment.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::{policy, Backend};
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{self as host_settings};
use entity_handler::{ExecuteOptions, HandlerResult};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder, SubscribeOptions};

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

async fn act(manager: &PeerContext, b: &str, op: &str, peer: &str) -> HandlerResult {
    let params = FullAccess { peer: peer.to_string(), entry: None }.to_entity().unwrap();
    manager
        .execute(&host_settings::handler_uri(b), op, params, on(&access::full_access_path(b, peer)))
        .await
        .expect("the dispatch lands")
}

/// Wait until the doorbell has rung more than `seen` times.
async fn rung(count: &AtomicUsize, seen: usize, what: &str) -> usize {
    for _ in 0..100 {
        let now = count.load(Ordering::SeqCst);
        if now > seen {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the grants doorbell never rang after {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grant_given_or_taken_reaches_a_connected_peer_at_once() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = caller(81);
    let browser = caller(82);
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("followed".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    let addr = field(&started, "ws_addr");
    manager.connect_to(&addr).await.expect("the manager reaches B");
    let record = host_settings::record_path(&b);
    let them = browser.peer_id().to_string();

    // --- 1. the browser connects FIRST, holding nothing: refused, and may follow the doorbell ------
    browser.connect_to(&addr).await.expect("the browser reaches B");
    assert_eq!(get(&browser, &b, &record).await.status, 403, "a fresh peer read B's settings");
    let rings = Arc::new(AtomicUsize::new(0));
    let counter = rings.clone();
    let _held = browser
        .subscribe_at_with_options(b.clone(), access::grants_changed_path(&b), SubscribeOptions::default(), move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .expect("⛔ a connected peer may not follow B's grants doorbell: `default` lacks it");
    let doorbell = get(&browser, &b, &access::grants_changed_path(&b)).await;
    assert_eq!(doorbell.status, 200, "the doorbell is unreadable: {:?}", doorbell.result);

    // --- 2. given full access: the doorbell rings, one renew, and the grant is there --------------
    let seen = rings.load(Ordering::SeqCst);
    let given = act(&manager, &b, access::GIVE_FULL_ACCESS, &them).await;
    assert_eq!(given.status, 200, "{:?}", given.result);
    let seen = rung(&rings, seen, "full access was given").await;
    browser.renew(&b).await.expect("the browser renews on the open session");
    let read = get(&browser, &b, &record).await;
    assert_eq!(read.status, 200, "full access given and renewed, B's settings refused: {:?}", read.result);

    // --- 3. taken back: rings, and the token the browser HOLDS is refused, renewed or not --------
    let taken = act(&manager, &b, access::TAKE_FULL_ACCESS, &them).await;
    assert_eq!(taken.status, 200, "{:?}", taken.result);
    let seen = rung(&rings, seen, "full access was taken back").await;
    let still = get(&browser, &b, &record).await;
    assert_eq!(still.status, 403, "⛔ full access taken back and the browser's held token still reads B: {:?}", still.result);
    let _ = browser.renew(&b).await;
    assert_eq!(get(&browser, &b, &record).await.status, 403, "renewed after the take-back and granted again");
    let ctx = backend.peer_context_for_test(&b).expect("B runs");
    assert!(ctx.store().get(&access::full_access_path(&b, &them)).is_none(), "the marker outlived the take-back");

    // --- 4. an entry removed behind B's back: spendable until the invariant is enforced ----------
    assert_eq!(act(&manager, &b, access::GIVE_FULL_ACCESS, &them).await.status, 200);
    let _ = rung(&rings, seen, "full access was given again").await;
    browser.renew(&b).await.expect("renews");
    assert_eq!(get(&browser, &b, &record).await.status, 200);
    ctx.store().remove_async(&policy::entry_path(&b, &access::policy_key(&them))).await.expect("removed by hand");
    assert_eq!(get(&browser, &b, &record).await.status, 200, "the hole this closes: a removed entry revokes nothing");
    assert!(policy::enforce_all(&ctx, &b).await >= 1, "enforce_all revoked nothing");
    assert_eq!(get(&browser, &b, &record).await.status, 403, "⛔ enforced, and the browser's token still reads B");

    // --- the manager's own token is untouched throughout -----------------------------------------
    assert_eq!(get(&manager, &b, &record).await.status, 200, "the invariant revoked the manager's token");

    assert!(backend.shutdown(Duration::from_secs(5)).await);
}
