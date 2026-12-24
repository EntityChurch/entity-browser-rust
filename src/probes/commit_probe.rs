//! `commit_probe` — **does a remote subscriber hear of a write whose commit
//! failed?** (core-rust `K-47`, its wire falsifier; `?commit_probe`.)
//!
//! ## Why this exists
//!
//! Core-rust fixed K-47 at `a7b1ed4`: the subscription notifier and the binding
//! stream now go out through `scope::after_commit`, so a notification leaves
//! once its write is kept, and never if the commit fails. Their rows prove it
//! at the engine. **Nothing proved it on the wire**: a real remote subscriber,
//! a real deferred store, a real failed commit. Their `-17-g` §1 leaves it to
//! us.
//!
//! **It needs a browser.** Only IndexedDB defers its commit
//! (`entity_store::scope`). A store that commits inline (memory, SQLite, the
//! `ColdBodiesStore` double) refuses at the handler's put, before any tree
//! change exists to announce. A native row on one of those passes against the
//! defect it claims to catch. So:
//!
//! | piece | what |
//! |---|---|
//! | publisher | this tab's primary peer, Direct, main-thread IndexedDB: the store that ships |
//! | subscriber | a native peer **in the e2e process**, listening on `ws://`; the tab dials it |
//! | the grant | a per-peer share of [`probe_prefix`], authored before the dial ([`share_prefix_with`]); the subscriber then asks for it with `connect:renew`, since a dial by address carries no reciprocal grant (§6.6) |
//! | control | a write that commits must reach the subscriber, or nothing below means anything |
//! | the failure | the gate deletes this peer's database from the page. The store's `versionchange` guard closes its connection, so every later commit fails for real, with no hook in the product |
//!
//! The probe writes [`PROBE_OK`] at the gate's first signal and [`PROBE_FAIL`]
//! at its second, and publishes what each write answered. The gate owns the
//! subscriber, so the gate says what arrived.
//!
//! ## The contract with the gate, which no compiler checks
//!
//! Published as a **JSON string** on `window.__ENTITY_COMMIT_PROBE__`; the
//! signals are a number on `window.__ENTITY_COMMIT_PROBE_GO__`. Read by
//! `tests/e2e_worker.rs` (`a_remote_subscriber_hears_nothing_of_a_write_whose_commit_failed`).
//! Same uncompiled two-file shape as `share_probe`: **grep both together.**


use entity_entity::Entity;

use crate::adapters::entity::dispatch_handle::DispatchHandle;

/// The leaf the control write lands at.
pub const PROBE_OK: &str = "ok";
/// The leaf the write after the failure aims at.
pub const PROBE_FAIL: &str = "fail";

/// The prefix the probe shares and writes under.
pub fn probe_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/app/entity-browser/commit-probe/")
}

/// The entity both writes carry; `n` makes each one a distinct hash.
pub fn probe_entity(n: u64) -> Entity {
    let data = entity_ecf::to_ecf(&ciborium::Value::Map(vec![(
        ciborium::Value::Text("n".into()),
        ciborium::Value::Integer(n.into()),
    )]));
    Entity::new("app/entity-browser/commit-probe", data).expect("a small map encodes")
}

/// Author on `owner` the policy a per-peer share of [`probe_prefix`] implies,
/// through the product's own `share::policy_entries` and `configure`.
///
/// ⚠ **Before the dial**: inbound grants are assembled at authenticate time
/// (`feed_peer::share_feed_with`). The subscriber's `connect:renew` picks it up
/// either way, but authoring first keeps one road.
pub async fn share_prefix_with(handle: &DispatchHandle, owner: &str, grantee: &str) -> Result<(), String> {
    let now = crate::domain::share::now_epoch_ms();
    let share = crate::domain::share::Share {
        title: "commit probe".into(),
        target: crate::domain::share::ShareTarget::Prefix(probe_prefix(owner)),
        audience: crate::domain::share::Audience::peer(grantee.to_string(), now),
        note: None,
        created_at: now,
        size: None,
        from: owner.to_string(),
        unsettled: false,
        settled_at: None,
    };
    for (key, grants) in crate::domain::share::policy_entries(&[share], owner, &[]) {
        let params = crate::domain::share::build_configure_params(&key, &grants).map_err(|e| e.to_string())?;
        let result = handle
            .execute("system/capability".into(), "configure".into(), params, Default::default())
            .await?;
        if result.status >= 300 {
            return Err(format!("configure {key}: status {}", result.status));
        }
    }
    Ok(())
}

/// What one dispatched write answered: `200`, or the status / error it failed with.
pub async fn write_probe(handle: &DispatchHandle, peer_id: &str, leaf: &str, n: u64) -> String {
    match handle.put(format!("{}{leaf}", probe_prefix(peer_id)), probe_entity(n)).await {
        Ok(()) => "200".into(),
        Err(e) => e.to_string(),
    }
}

// ---------------------------------------------------------------------------
// The browser half
// ---------------------------------------------------------------------------

/// `?commit_probe=<ws address>&commit_probe_peer=<subscriber id>`, or `None`.
#[cfg(target_arch = "wasm32")]
pub fn requested() -> Option<(String, String)> {
    let search = web_sys::window()?.location().search().ok()?;
    // The manual parse the rest of the app uses (`app_host::query_param`), so
    // no new `web-sys` feature; the address arrives percent-encoded.
    let param = |key: &str| {
        search.trim_start_matches('?').split('&').find_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            (parts.next() == Some(key)).then(|| crate::base::percent::decode_lenient(parts.next().unwrap_or("")).into_owned())
        })
    };
    Some((param("commit_probe")?, param("commit_probe_peer")?))
}

#[cfg(target_arch = "wasm32")]
fn publish(report: &serde_json::Value) {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(
            &window,
            &wasm_bindgen::JsValue::from_str("__ENTITY_COMMIT_PROBE__"),
            &wasm_bindgen::JsValue::from_str(&report.to_string()),
        );
    }
}

#[cfg(target_arch = "wasm32")]
fn go_signal() -> f64 {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &wasm_bindgen::JsValue::from_str("__ENTITY_COMMIT_PROBE_GO__")).ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
}

/// Wait for the gate's signal `n`, for up to `secs`. `false` on timeout.
#[cfg(target_arch = "wasm32")]
async fn await_signal(n: f64, secs: u32) -> bool {
    for _ in 0..secs * 10 {
        if go_signal() >= n {
            return true;
        }
        crate::adapters::entity::dispatch_handle::delay_ms(100).await;
    }
    false
}

/// Run the probe, publishing after every step so a stall says where it stopped.
///
/// ⛔ **Spawned, never awaited on the boot path** (`D23`): it dials a network
/// peer and then waits on the gate. So it takes what can leave the boot path, a
/// [`DispatchHandle`] and a `connect` future built by `Peers::connect_peer`,
/// which is lazy: nothing dials until the share below is authored.
#[cfg(target_arch = "wasm32")]
pub async fn run(
    handle: DispatchHandle,
    peer_id: String,
    connect: crate::adapters::entity::peers::ConnectPeerFuture<'static>,
    subscriber: String,
) {
    let peer_id = peer_id.as_str();
    let mut report = serde_json::json!({ "peer_id": peer_id, "stage": "started" });
    publish(&report);

    if let Err(e) = share_prefix_with(&handle, peer_id, &subscriber).await {
        report["stage"] = "share failed".into();
        report["error"] = e.into();
        return publish(&report);
    }
    match connect.await {
        Ok(remote) if remote == subscriber => {}
        Ok(other) => {
            report["stage"] = "connected to the wrong peer".into();
            report["error"] = other.into();
            return publish(&report);
        }
        Err(e) => {
            report["stage"] = "connect failed".into();
            report["error"] = e.into();
            return publish(&report);
        }
    }
    report["stage"] = "connected".into();
    publish(&report);

    if command_mode() {
        return command_loop(&handle, peer_id, report).await;
    }

    if !await_signal(1.0, 120).await {
        report["stage"] = "no signal 1".into();
        return publish(&report);
    }
    report["ok_status"] = write_probe(&handle, peer_id, PROBE_OK, 1).await.into();
    report["stage"] = "ok written".into();
    publish(&report);

    if !await_signal(2.0, 120).await {
        report["stage"] = "no signal 2".into();
        return publish(&report);
    }
    report["fail_status"] = write_probe(&handle, peer_id, PROBE_FAIL, 2).await.into();
    report["stage"] = "done".into();
    publish(&report);
}

// ---------------------------------------------------------------------------
// Command mode — R-10's kill-and-reload gate (`&commit_probe_cmd=1`)
// ---------------------------------------------------------------------------
//
// The K-47 gate needs two fixed steps; R-10's needs a gate that decides, across
// a browser kill, what the tab does next. So after `connected` the probe runs
// whatever the gate posts on `window.__ENTITY_COMMIT_PROBE_CMD__` (a JSON
// string `{seq, op, …}`) and answers in the report's `results[seq]`:
//
// | op | does | answers |
// |---|---|---|
// | `write {leaf, n}` | [`write_probe`] | `"200"` or the error |
// | `revoke {token}` | `system/capability:revoke` of a token hash (hex), the marker K5 is about | the status |
// | `get {path}` | a **dispatched** `system/tree:get` (never a store read) | the status |

/// `&commit_probe_cmd=1`: run the command loop after connecting.
#[cfg(target_arch = "wasm32")]
fn command_mode() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|s| s.contains("commit_probe_cmd=1"))
}

#[cfg(target_arch = "wasm32")]
fn posted_command() -> Option<serde_json::Value> {
    let w = web_sys::window()?;
    let v = js_sys::Reflect::get(&w, &wasm_bindgen::JsValue::from_str("__ENTITY_COMMIT_PROBE_CMD__")).ok()?;
    serde_json::from_str(&v.as_string()?).ok()
}

#[cfg(target_arch = "wasm32")]
async fn command_loop(handle: &DispatchHandle, peer_id: &str, mut report: serde_json::Value) {
    report["results"] = serde_json::json!({});
    publish(&report);
    let mut done = 0u64;
    loop {
        crate::adapters::entity::dispatch_handle::delay_ms(50).await;
        let Some(cmd) = posted_command() else { continue };
        let seq = cmd["seq"].as_u64().unwrap_or(0);
        if seq <= done {
            continue;
        }
        done = seq;
        let answer = run_command(handle, peer_id, &cmd).await;
        report["results"][seq.to_string()] = answer.into();
        publish(&report);
    }
}

/// One command's answer, as a string the gate compares.
pub async fn run_command(handle: &DispatchHandle, peer_id: &str, cmd: &serde_json::Value) -> String {
    match cmd["op"].as_str().unwrap_or("") {
        "write" => {
            let leaf = cmd["leaf"].as_str().unwrap_or(PROBE_OK);
            write_probe(handle, peer_id, leaf, cmd["n"].as_u64().unwrap_or(0)).await
        }
        "revoke" => match (revoke_params(cmd["token"].as_str().unwrap_or("")), owner_opts(handle)) {
            (Ok(params), Ok(opts)) => {
                status_of(handle.execute("system/capability".into(), "revoke".into(), params, opts).await.map_err(String::from))
            }
            (Err(e), _) | (_, Err(e)) => e,
        },
        "get" => {
            let path = cmd["path"].as_str().unwrap_or("").to_string();
            status_of(
                handle
                    .execute(
                        "system/tree".into(),
                        "get".into(),
                        crate::adapters::entity::remote_read::empty_params(),
                        crate::adapters::entity::remote_read::resource_opts(&path),
                    )
                    .await
                    .map_err(String::from),
            )
        }
        other => format!("unknown op {other:?}"),
    }
}

/// `"200"` on success; on a refusal, the status and the handler's message, so a
/// red says which check said no.
fn status_of(result: Result<entity_handler::HandlerResult, String>) -> String {
    match result {
        Ok(r) if r.status < 300 => r.status.to_string(),
        Ok(r) => {
            let message = ciborium::from_reader::<ciborium::Value, _>(r.result.data.as_slice())
                .ok()
                .and_then(|v: ciborium::Value| {
                    v.as_map()?
                        .iter()
                        .find(|(k, _)| k.as_text() == Some("message"))
                        .and_then(|(_, m)| m.as_text().map(str::to_string))
                })
                .unwrap_or_default();
            format!("{} {message}", r.status)
        }
        Err(e) => e,
    }
}

/// ⛔ **`revoke` needs the caller's authority PRESENTED** (§6.8 row 1, S-7: its
/// resource is the marker it writes). A plain local dispatch carries no
/// principal, and *"an absent authority has no grants"*: it answers `403`, which
/// the native pin below measured first. So the owner presents its own owner
/// capability, which the SDK mints and stores at build. Direct arm only, as the
/// probe is.
fn owner_opts(handle: &DispatchHandle) -> Result<entity_handler::ExecuteOptions, String> {
    #[allow(irrefutable_let_patterns)]
    let DispatchHandle::Direct(ctx) = handle else {
        return Err("revoke: the probe presents the owner capability on the Direct arm only".into());
    };
    let cap = ctx
        .store()
        .get_by_hash(&ctx.owner_capability_hash())
        .ok_or("revoke: the owner capability is not in the store")?;
    Ok(entity_handler::ExecuteOptions { capability: Some(cap), ..Default::default() })
}

/// `system/capability:revoke`'s params: `{token: <hash bytes>}`, from hex.
pub fn revoke_params(token_hex: &str) -> Result<Entity, String> {
    let bytes = (0..token_hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(token_hex.get(i..i + 2).unwrap_or("zz"), 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|e| format!("token hex: {e}"))?;
    let token = entity_hash::Hash::from_bytes(&bytes).map_err(|e| format!("token: {e}"))?;
    let data = entity_ecf::to_ecf(&ciborium::Value::Map(vec![(
        ciborium::Value::Text("token".into()),
        ciborium::Value::Bytes(token.to_bytes()),
    )]));
    Entity::new(entity_types::TYPE_CAP_REVOKE_REQUEST, data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use entity_peer::transport::{MemoryConnector, MemoryListener, MemoryTransportRegistry};
    use entity_peer::PeerConfig;

    use super::*;

    /// ⭐ **The probe's topology works when nothing fails**: a publisher that
    /// shares the prefix and DIALS, a subscriber that listens, renews and
    /// subscribes back, and a dispatched write that reaches it.
    ///
    /// This is the e2e's control, run natively so the grant composition is
    /// pinned where it is cheap. It is **not** K-47's falsifier: the memory
    /// store commits inline, so there is no failed commit to measure (module doc).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dialled_subscriber_hears_a_write_under_a_prefix_shared_with_it() {
        let registry = MemoryTransportRegistry::new();
        let (publisher, pid_a, _a_server) =
            crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry(registry.clone());

        // The subscriber: the e2e's native peer, configured the same way.
        let sub = entity_sdk::PeerContextBuilder::new()
            .generate_keypair()
            .config(PeerConfig { debug_open_grants: true, ..PeerConfig::default() })
            .connector(Arc::new(MemoryConnector::new(registry.clone())))
            .build()
            .expect("the subscriber builds");
        let pid_n = sub.peer_id().to_string();
        let listener = MemoryListener::bind(pid_n.clone(), registry).expect("the subscriber listens");
        let shared_n = sub.peer_shared();
        let serve = shared_n.clone();
        tokio::spawn(async move {
            let _ = entity_peer::server::run(listener, serve).await;
        });

        let handle = publisher.dispatch_handle(&pid_a).expect("a dispatch handle");
        share_prefix_with(&handle, &pid_a, &pid_n).await.expect("the share is authored");
        let remote = tokio::time::timeout(
            Duration::from_secs(5),
            publisher.connect_peer(&pid_a, format!("memory://{pid_n}")),
        )
        .await
        .expect("connect timed out")
        .expect("the publisher dials the subscriber");
        assert_eq!(remote, pid_n);

        entity_peer::remote::renew_held_grant(&shared_n, &pid_a)
            .await
            .expect("connect:renew: the subscriber holds the share's grant");
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = heard.clone();
        let _handle = sub
            .subscribe_at(pid_a.clone(), format!("{}*", probe_prefix(&pid_a)), move |ev| {
                sink.lock().unwrap().extend(ev.path);
            })
            .await
            .expect("the subscribe reaches the publisher's engine");

        assert_eq!(write_probe(&handle, &pid_a, PROBE_OK, 1).await, "200");
        let want = format!("{}{PROBE_OK}", probe_prefix(&pid_a));
        for _ in 0..50 {
            if heard.lock().unwrap().iter().any(|p| p == &want) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the subscriber heard {:?}, not {want}", heard.lock().unwrap());
    }

    /// ⭐ **R-10's revocation leg, without the kill**: the token the subscriber
    /// renewed reads `200`; the publisher's `revoke` command (the probe's own
    /// params) answers `200`; the same token now reads `403`; a fresh renew reads
    /// `200` again. So in the browser a `403` after the kill is the marker, and
    /// the renew afterwards is the control that it is not a lost connection.
    ///
    /// ⭐ **A renew after a revoke is served** (core `-F`, arch `-07-a`: signed
    /// renew and `-E` E1 withdrawn; renew is bare and a mint revokes nothing).
    /// Under E1 this row pinned the opposite — refused `403 capability_revoked`
    /// for good on the session (`B-292`) — and went red the day E1 left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_revoked_token_is_refused_and_a_renewed_one_is_not() {
        let registry = MemoryTransportRegistry::new();
        let (publisher, pid_a, _a_server) =
            crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry(registry.clone());
        let sub = entity_sdk::PeerContextBuilder::new()
            .generate_keypair()
            .config(PeerConfig { debug_open_grants: true, ..PeerConfig::default() })
            .connector(Arc::new(MemoryConnector::new(registry.clone())))
            .build()
            .expect("the subscriber builds");
        let pid_n = sub.peer_id().to_string();
        let listener = MemoryListener::bind(pid_n.clone(), registry).expect("the subscriber listens");
        let shared_n = sub.peer_shared();
        let serve = shared_n.clone();
        tokio::spawn(async move {
            let _ = entity_peer::server::run(listener, serve).await;
        });

        let handle = publisher.dispatch_handle(&pid_a).expect("a dispatch handle");
        share_prefix_with(&handle, &pid_a, &pid_n).await.expect("the share is authored");
        publisher.connect_peer(&pid_a, format!("memory://{pid_n}")).await.expect("dial");
        assert_eq!(write_probe(&handle, &pid_a, PROBE_OK, 1).await, "200");

        let path = format!("{}{PROBE_OK}", probe_prefix(&pid_a));
        let read = || {
            let fut = sub.execute(
                format!("entity://{pid_a}/system/tree"),
                "get",
                crate::adapters::entity::remote_read::empty_params(),
                crate::adapters::entity::remote_read::resource_opts(&path),
            );
            async move {
                match fut.await {
                    Ok(r) => r.status,
                    Err(e) => e.status_code(),
                }
            }
        };

        let token = entity_peer::remote::renew_held_grant(&shared_n, &pid_a).await.expect("renew");
        assert_eq!(read().await, 200, "control: the renewed grant reads");

        let cmd = serde_json::json!({ "op": "revoke", "token": token.to_hex() });
        let revoked = run_command(&handle, &pid_a, &cmd).await;
        assert_eq!(revoked, "200", "the revoke lands: {revoked}");
        let marker = format!("/{pid_a}/system/capability/revocations/{}", token.to_hex());
        let get = serde_json::json!({ "op": "get", "path": marker });
        assert_eq!(run_command(&handle, &pid_a, &get).await, "200", "the marker reads back by dispatch");
        assert_eq!(read().await, 403, "the revoked token is refused");

        let fresh = entity_peer::remote::renew_held_grant(&shared_n, &pid_a).await.expect("renew again");
        assert_ne!(fresh, token);
        assert_eq!(read().await, 200, "a renewed grant reads again: the 403 was the marker");
    }
}
