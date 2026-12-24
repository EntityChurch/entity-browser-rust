//! **What a restart of the maintaining side does to a `maintain-peer`'d link** —
//! the laptop-lid question (operator, 12-07: *"shut down my laptop, open it
//! tomorrow, my desktop is still there — it should reconnect if it can"*).
//!
//! Substrate only: two SDK peers over a **real WebSocket**, no app, no browser.
//! A keeps its tree in SQLite and its identity in a seed, so dropping and
//! rebuilding A is a restart: same peer, same disk, new process state.
//!
//! 1. A `maintain-peer`s B → connected.
//! 2. A is dropped and rebuilt from the same seed + database. **Nobody acts.**
//!    Observed (printed, not asserted — this is the measurement): A's own
//!    status record for B, whether A holds a connection to B, whether the §4.1
//!    graph is still in A's tree, and whether B sees A come back.
//! 3. A is given the one `maintain-peer` our app sends at boot
//!    (`drain_system_backend_connect` / `sync_maintained_peers`) → asserted to
//!    come back `connected` and answering.
//!
//! **Measured 2026-12-07 (e), core `0a52f48` (code; tip `f957d54` adds docs only):** after the rebuild A's record
//! for B reads `disconnected` (no reason) — core's `sweep_liveness_at_boot`
//! (K-76), which runs *before the subscription engine loads, so it fans out to
//! nobody*. The §4.1 graph (`on-disconnect`, `on-reconnect`,
//! `on-reconnect-backoff`) is still in A's tree, but nothing fires it: 15 s of
//! nobody acting, A holds no binding to B. One `maintain-peer` → `200` in
//! ~20 ms, `connected`, B answers. ⇒ **Across a restart the substrate keeps the
//! relationship and does not resume it; one call at start does.** (Reconnect at
//! start is arch-ruled, `A-01c-2`, not landed.) B still read A `connected` 17 s
//! after A went — inside B's keepalive bound, and an in-process drop may not
//! close A's socket, so that line says nothing yet.
//!
//! Run: `make test-one CAP_MEM=12g BIN=maintain_peer_restart`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_capability::ResourceTarget;
use entity_crypto::Keypair;
use entity_entity::Entity;
use entity_handler::ExecuteOptions;
use entity_peer::peer_status::PeerStatusData;
use entity_peer::transport::{Connector, Listener, WebSocketConnector, WebSocketListener};
use entity_sdk::{PeerContext, PeerContextBuilder};

fn build_peer(seed: [u8; 32], sqlite: Option<&std::path::Path>) -> PeerContext {
    let mut b = PeerContextBuilder::new()
        .keypair(Keypair::from_seed(seed))
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>);
    if let Some(p) = sqlite {
        b = b.sqlite(p);
    }
    let ctx = b.build().expect("peer builds");
    ctx.start_engines();
    ctx
}

async fn serve(ctx: &PeerContext) -> (String, tokio::task::JoinHandle<()>) {
    let listener = WebSocketListener::bind("127.0.0.1:0").await.expect("bind ws");
    let addr = listener.local_addr().to_string();
    let serving = ctx.serve(listener);
    (addr, tokio::spawn(async move {
        let _ = serving.await;
    }))
}

fn maintain_request(peer_id: &str, address: &str) -> Entity {
    let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
        (entity_ecf::text("peer_id"), entity_ecf::text(peer_id)),
        (entity_ecf::text("address"), entity_ecf::text(address)),
    ]));
    Entity::new(entity_network::TYPE_MAINTAIN_REQUEST, data).expect("maintain-request")
}

async fn maintain(a: &PeerContext, b_pid: &str, b_addr: &str) -> u32 {
    let a_pid = a.peer_id().to_string();
    a.execute(
        format!("/{a_pid}/system/network"),
        "maintain-peer",
        maintain_request(b_pid, b_addr),
        ExecuteOptions::default(),
    )
    .await
    .map(|r| {
        if r.status != 200 {
            eprintln!("[restart] maintain-peer {} → {:?}", r.status, String::from_utf8_lossy(&r.result.data));
        }
        r.status
    })
    .expect("maintain-peer dispatch")
}

/// `vantage`'s own status record for `remote`: `(status, reason)`, or `None`
/// when it holds no record.
async fn status_of(vantage: &PeerContext, remote: &str) -> Option<(String, Option<String>)> {
    let prefix = format!("/{}/system/peer/status/", vantage.peer_id());
    let rows = vantage.store().list_entities_async(&prefix).await.ok()?;
    rows.into_iter()
        .filter_map(|(_, e)| PeerStatusData::from_entity(&e).ok())
        .find(|d| d.peer_id == remote)
        .map(|d| (d.status, d.reason))
}

/// The reachability probe `peers.rs`' reconnect proof uses: the one read every
/// connected peer is owed under the default connection grants.
async fn probe(a: &PeerContext, b_pid: &str) -> Result<u32, String> {
    let params = Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).unwrap();
    let opts = ExecuteOptions {
        resource: Some(ResourceTarget { targets: vec![format!("/{b_pid}/system/handler/")], exclude: vec![] }),
        ..Default::default()
    };
    a.execute(format!("entity://{b_pid}/system/tree"), "get", params, opts)
        .await
        .map(|r| r.status)
        .map_err(|e| e.to_string())
}

fn graph_paths(a: &PeerContext) -> Vec<String> {
    let a_pid = a.peer_id();
    let mut out: Vec<String> = a
        .store()
        .list(&format!("/{a_pid}/system/inbox/network/"))
        .into_iter()
        .chain(a.store().list(&format!("/{a_pid}/system/network/peers/")))
        .map(|e| e.path.replacen(&format!("/{a_pid}/"), "/A/", 1))
        .collect();
    out.sort();
    out
}

async fn until<F, Fut>(budget: Duration, mut f: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let end = Instant::now() + budget;
    while Instant::now() < end {
        if f().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restarted_peer_needs_one_maintain_to_come_back() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("a.sqlite");
    let seed_a = Keypair::generate().secret_key_bytes();

    let b = build_peer(Keypair::generate().secret_key_bytes(), None);
    let b_pid = b.peer_id().to_string();
    let (b_addr, _b_srv) = serve(&b).await;
    eprintln!("[restart] B listens at {b_addr}");

    // (1) A maintains B.
    let a = build_peer(seed_a, Some(&db));
    let a_pid = a.peer_id().to_string();
    assert_eq!(maintain(&a, &b_pid, &b_addr).await, 200, "maintain-peer establishes");
    assert!(
        until(Duration::from_secs(5), || async { status_of(&a, &b_pid).await.map(|s| s.0) == Some("connected".into()) }).await,
        "premise: A sees B connected"
    );
    eprintln!("[restart] before: A→B {:?}; B→A {:?}", status_of(&a, &b_pid).await, status_of(&b, &a_pid).await);
    eprintln!("[restart] before: graph in A's tree {:?}", graph_paths(&a));

    // (2) Restart A: drop everything it holds, rebuild from the same disk.
    drop(a);
    tokio::time::sleep(Duration::from_secs(2)).await;
    eprintln!("[restart] A gone 2 s: B→A {:?}", status_of(&b, &a_pid).await);

    let a = build_peer(seed_a, Some(&db));
    assert_eq!(a.peer_id(), a_pid, "same identity after restart");
    eprintln!("[restart] A rebuilt: A→B record {:?}", status_of(&a, &b_pid).await);
    eprintln!("[restart] A rebuilt: graph in A's tree {:?}", graph_paths(&a));

    // Nobody acts for a while. Does anything bring the link back by itself?
    for s in [1u64, 5, 15] {
        tokio::time::sleep(Duration::from_secs(if s == 1 { 1 } else if s == 5 { 4 } else { 10 })).await;
        eprintln!(
            "[restart] t+{s}s, nobody acting: A→B {:?}; A holds a binding to B: {}; B→A {:?}",
            status_of(&a, &b_pid).await,
            a.peer_shared().remote.get(&b_pid).is_some(),
            status_of(&b, &a_pid).await,
        );
    }

    // (3) The one call the app makes at boot.
    let t = Instant::now();
    let st = maintain(&a, &b_pid, &b_addr).await;
    eprintln!("[restart] maintain-peer after restart: {st} in {:?}", t.elapsed());
    eprintln!("[restart] after maintain: graph in A's tree {:?}", graph_paths(&a));
    assert_eq!(st, 200, "a maintain-peer after restart re-establishes");
    assert!(
        until(Duration::from_secs(5), || async { status_of(&a, &b_pid).await.map(|s| s.0) == Some("connected".into()) }).await,
        "A sees B connected after the boot maintain"
    );
    let p = probe(&a, &b_pid).await;
    eprintln!("[restart] probe after maintain: {p:?}; B→A {:?}", status_of(&b, &a_pid).await);
    assert!(matches!(p, Ok(s) if s < 400), "B answers A after the restart");
}
