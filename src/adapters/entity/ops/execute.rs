//! `ops::execute` — typed wrapper around `Peers::execute`.
//!
//! Lifted from `app.rs::handle_execute` so the shell `exec` verb (and
//! any future caller) can run a handler op without producing an
//! `Action::Execute`. The Action path now goes Action → handle_execute
//! → `ops::execute` → log; the shell verb path goes shell → `ops::execute`
//! → scrollback line. Both share the same param/opts assembly and
//! result-format logic.

use std::future::Future;
use std::pin::Pin;

use entity_entity::Entity;
use entity_handler::{ExecuteOptions, HandlerResult};

use crate::adapters::entity::peers::Peers;

/// Renderer-neutral request shape for one L1 execute call.
#[derive(Debug, Clone)]
pub struct ExecuteRequest {
    /// The peer to dispatch against. For a genuinely remote target,
    /// rewrite `handler_uri` to `entity://{remote}/...` and pass the
    /// originating local peer here — the connection pool resolves it.
    pub peer_id: String,
    pub handler_uri: String,
    pub operation: String,
    /// Optional params entity. Absent → `system/empty` Null.
    pub params: Option<Entity>,
    /// Optional resource path. Wraps into `ExecuteOptions.resource`.
    pub resource: Option<String>,
}

/// Result of one execute call. `summary` is a pre-formatted text line
/// ready to drop into an event-log row or shell scrollback; consumers
/// that want structured data read `result` directly. (`HandlerResult`
/// is neither `Debug` nor `Clone`, so the struct stays move-only.)
pub struct ExecuteResponse {
    /// Full handler result. Currently only the shell `exec` verb
    /// (Phase 4) consumes the structured payload — `handle_execute`
    /// reads `summary` only. Kept on the type so consumers can pull
    /// status / type / included data without re-parsing the summary.
    pub result: HandlerResult,
    pub summary: String,
}

#[cfg(not(target_arch = "wasm32"))]
type OpFuture = Pin<Box<dyn Future<Output = Result<ExecuteResponse, String>> + Send>>;
#[cfg(target_arch = "wasm32")]
type OpFuture = Pin<Box<dyn Future<Output = Result<ExecuteResponse, String>>>>;

/// One L1 execute with self-healing for a **remote** target, once, on the
/// failure class that actually occurs (`BUGLOG-2026-07-14` B1; AP14):
///
/// - a remote **`403`** may be a STALE grant (the granter's policy changed after
///   the handshake): **renew it on the connection already open** (`connect:renew`,
///   core §4.4) and re-dispatch. Only a remote that cannot renew is redialled.
/// - a **transport `Err`** is a stale pooled connection (a dead one only surfaces
///   here; there is no liveness signal): evict + redial through the peer's
///   remembered listen address, and re-dispatch.
///
/// ⛔ **A 403 that survives the renewal is a refusal, not a stale grant**
/// (`B-236`). It is remembered per (caller, target, resource) for
/// [`REFUSAL_QUIET_MS`], and a 403 there passes straight through: no renewal,
/// no redial. While every 403 evicted and redialled, a read B really refused
/// churned a socket per refresh (~1 every 1.5 s on the operator's desktop).
///
/// This is the app's one dispatch chokepoint, so every caller heals — no
/// hand-picked coverage. A local target builds no heal and passes straight
/// through. The single retry re-sends the op: fine for this tier's ops
/// (list/read are pure; write is a full-content overwrite).
///
/// All futures are pre-built (and lazy: nothing happens until awaited, `B-233`):
/// the sync frame-loop caller can't re-borrow `peers` across the await.
pub fn execute(peers: &Peers, req: ExecuteRequest) -> OpFuture {
    let remote = crate::adapters::storage::access_log_store::parse_target(&req.handler_uri).0;
    let redial = heal_future(peers, &req);
    let renew = remote.as_deref().map(|r| peers.renew_peer(&req.peer_id, r));
    let refusal = remote.map(|r| refusal_key(&req.peer_id, &r, req.resource.as_deref()));
    let retry = refusal.as_ref().map(|_| execute_once(peers, req.clone()));
    let first = execute_once(peers, req);
    Box::pin(async move {
        let resp = first.await;
        let (Some(retry), Some(key)) = (retry, refusal) else { return resp };
        match &resp {
            Ok(r) if r.result.status == 403 => {
                if refusals::quiet(&key, crate::base::clock::now_ms()) {
                    return resp;
                }
                let renewed = match renew {
                    Some(renew) => renew.await.is_ok(),
                    None => false,
                };
                if !renewed {
                    let Some(redial) = redial else {
                        refusals::note(&key, crate::base::clock::now_ms());
                        return resp;
                    };
                    tracing::info!("remote dispatch refused (403), no renewal → evict + reconnect + retry once");
                    let _ = redial.await;
                } else {
                    tracing::debug!("remote dispatch refused (403) → renewed the grant, retry once");
                }
                let again = retry.await;
                if matches!(&again, Ok(r) if r.result.status == 403) {
                    refusals::note(&key, crate::base::clock::now_ms());
                } else {
                    refusals::clear(&key);
                }
                again
            }
            Err(_) => match redial {
                Some(redial) => {
                    tracing::info!("remote dispatch failed (transport) → evict + reconnect + retry once");
                    let _ = redial.await;
                    retry.await
                }
                None => resp,
            },
            Ok(_) => resp,
        }
    })
}

/// How long a refusal that survived a renewal is taken at its word (`B-236`).
/// Long enough that a 1.5 s refresh does not renew on every pass; short enough
/// that a grant authored meanwhile is picked up without a reload.
pub(crate) const REFUSAL_QUIET_MS: f64 = 30_000.0;

fn refusal_key(caller: &str, remote: &str, resource: Option<&str>) -> String {
    format!("{caller}\u{1f}{remote}\u{1f}{}", resource.unwrap_or(""))
}

/// The refusals [`execute`] has stopped healing, and since when. One map for
/// the process, like the access log: the chokepoint has no owner to hang it on.
mod refusals {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    static SEEN: LazyLock<Mutex<HashMap<String, f64>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

    /// Is `key` inside its quiet window at `now`?
    pub(super) fn quiet(key: &str, now: f64) -> bool {
        let seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        seen.get(key).is_some_and(|at| now - at < super::REFUSAL_QUIET_MS)
    }

    /// A refusal that a renewal did not cure. Expired entries go as one comes
    /// in, so the map holds only what is quiet now.
    pub(super) fn note(key: &str, now: f64) {
        let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        seen.retain(|_, at| now - *at < super::REFUSAL_QUIET_MS);
        seen.insert(key.to_string(), now);
    }

    pub(super) fn clear(key: &str) {
        SEEN.lock().unwrap_or_else(|p| p.into_inner()).remove(key);
    }
}

fn execute_once(peers: &Peers, req: ExecuteRequest) -> OpFuture {
    let (params, opts) = build_params_and_opts(&req);
    let seed = AccessSeed::from(&req);
    let fut = peers.execute(&req.peer_id, req.handler_uri, req.operation, params, opts);
    Box::pin(async move {
        let outcome = fut.await;
        seed.record(&outcome);
        let result = outcome?;
        let summary = crate::base::format::format_handler_result(&result);
        Ok(ExecuteResponse { result, summary })
    })
}

/// Evict-and-reconnect future for `req`'s target, if it is a remote peer we
/// hold a listen address for. `None` for a local target or a peer with no
/// remembered address — nothing to reconnect through.
fn heal_future(
    peers: &Peers,
    req: &ExecuteRequest,
) -> Option<crate::adapters::entity::peers::ConnectPeerFuture<'static>> {
    let (remote, _) = crate::adapters::storage::access_log_store::parse_target(&req.handler_uri);
    let remote = remote?;
    let addr = peers
        .peer_metadata(&remote)?
        .listen_addresses
        .first()
        .map(|a| crate::base::addr::rewrite_for_browser(a))?;
    Some(peers.reconnect_peer(&req.peer_id, &remote, addr))
}

/// The (actor, target, operation, resource) tuple captured *before* the request
/// routes, so it survives `req` being consumed into the execute future. On
/// completion it records one access row into the app-tier
/// [`crate::adapters::storage::access_log_store`] for a **remote** execute — the outbound half of
/// the access log that the per-peer inspect sink structurally can't see (a
/// remote execute fires its `Dispatch` fact on the *remote* peer, so the local
/// caller only ever emits a `Wire` frame). Local dispatches (queries, counts,
/// local executes) are captured by the inspect sink instead — recording them
/// here too would double-count.
struct AccessSeed {
    actor: String,
    handler_uri: String,
    operation: String,
    resource: Option<String>,
}

impl AccessSeed {
    fn from(req: &ExecuteRequest) -> Self {
        Self {
            actor: req.peer_id.clone(),
            handler_uri: req.handler_uri.clone(),
            operation: req.operation.clone(),
            resource: req.resource.clone(),
        }
    }

    /// Fold the resolved execute outcome into an access row. A returned
    /// `HandlerResult` carries the real status (403 comes back as `Ok`, not
    /// `Err` — only transport/dispatch failures are `Err`), so allow/deny is
    /// classified honestly; an `Err` is a genuine failure → `Error`.
    fn record(self, outcome: &Result<HandlerResult, String>) {
        use crate::adapters::storage::access_log_store::{self, AccessEntry, AccessOutcome};
        let (target_peer, handler) = access_log_store::parse_target(&self.handler_uri);
        // Remote-only: a local dispatch is captured by the inspect sink (which
        // sees its `Dispatch` fact); recording it here would double-count.
        if target_peer.is_none() {
            return;
        }
        let (outcome_kind, detail) = match outcome {
            Ok(r) => (access_log_store::classify(r.status), format!("status {}", r.status)),
            Err(e) => (AccessOutcome::Error, e.clone()),
        };
        access_log_store::global().record(AccessEntry {
            direction: access_log_store::AccessDirection::Outbound,
            actor: self.actor,
            target_peer,
            handler,
            operation: self.operation,
            resource: self.resource,
            outcome: outcome_kind,
            detail,
        });
    }
}

fn build_params_and_opts(req: &ExecuteRequest) -> (Entity, ExecuteOptions) {
    let params = req.params.clone().unwrap_or_else(|| {
        Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null))
            .expect("system/empty Null is well-formed")
    });
    let opts = match req.resource.as_deref() {
        Some(path) if !path.is_empty() => ExecuteOptions {
            resource: Some(entity_capability::ResourceTarget {
                targets: vec![path.to_string()],
                exclude: vec![],
            }),
            ..Default::default()
        },
        _ => ExecuteOptions::default(),
    };
    (params, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn execute_against_local_system_tree_get_succeeds() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let req = ExecuteRequest {
            peer_id: pid,
            handler_uri: "system/tree".into(),
            operation: "get".into(),
            params: None,
            resource: None,
        };
        let resp = execute(&peers, req)
            .await
            .expect("local system/tree get should succeed");
        assert!(!resp.summary.is_empty());
    }

    #[test]
    fn build_opts_includes_resource_when_present() {
        let req = ExecuteRequest {
            peer_id: "p".into(),
            handler_uri: "system/tree".into(),
            operation: "get".into(),
            params: None,
            resource: Some("docs/test".into()),
        };
        let (_, opts) = build_params_and_opts(&req);
        let target = opts.resource.as_ref().unwrap();
        assert_eq!(target.targets, vec!["docs/test".to_string()]);
    }

    #[test]
    fn build_opts_omits_resource_when_empty() {
        let req = ExecuteRequest {
            peer_id: "p".into(),
            handler_uri: "system/tree".into(),
            operation: "get".into(),
            params: None,
            resource: Some(String::new()),
        };
        let (_, opts) = build_params_and_opts(&req);
        assert!(opts.resource.is_none());
    }

    #[test]
    fn access_seed_records_remote_execute_only() {
        // Local dispatches are captured by the inspect sink; recording them here
        // too would double-count, so `record` must skip a bare (local) handler.
        let store = crate::adapters::storage::access_log_store::global();
        let uniq = "op-remote-only-guard-test";
        let entity = || {
            Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).unwrap()
        };

        // Remote target (entity://) → recorded, with actor + target + outcome.
        AccessSeed {
            actor: "PEER_S".into(),
            handler_uri: "entity://PEER_B/local/files".into(),
            operation: uniq.into(),
            resource: Some("shared/a.txt".into()),
        }
        .record(&Ok(HandlerResult::error(403, entity())));

        // Local target (bare handler) → skipped.
        AccessSeed {
            actor: "PEER_S".into(),
            handler_uri: "system/tree".into(),
            operation: uniq.into(),
            resource: None,
        }
        .record(&Ok(HandlerResult::ok(entity())));

        let rows: Vec<_> = store
            .snapshot_newest_first()
            .into_iter()
            .filter(|e| e.operation == uniq)
            .collect();
        assert_eq!(rows.len(), 1, "only the remote execute is recorded");
        assert_eq!(rows[0].actor, "PEER_S");
        assert_eq!(rows[0].target_peer.as_deref(), Some("PEER_B"));
        assert_eq!(rows[0].resource.as_deref(), Some("shared/a.txt"));
        assert_eq!(rows[0].outcome, crate::adapters::storage::access_log_store::AccessOutcome::Denied);
    }
}
