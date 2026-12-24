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
use entity_shell::runtime::BoxFuture;
use entity_shell::{Attempts, Outcome, Retry};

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
/// ⭐ **The ladder is [`Ladder`], one object for every road** (`B-357`, core-rust C4), and
/// **one driver drives it**: `entity_shell_port::execute_with`, here as in the shell
/// (`PeersSession::attempts`). Since C5 it sends `opts` on every attempt, so a caller that
/// names a resource needs no driver of its own (`B-363`, core-rust `CR-10m-2`).
///
/// All futures are pre-built (and lazy: nothing happens until awaited, `B-233`):
/// the sync frame-loop caller can't re-borrow `peers` across the await.
pub fn execute(peers: &Peers, req: ExecuteRequest) -> OpFuture {
    let Some(handle) = peers.dispatch_handle(&req.peer_id) else {
        // A peer with no handle: `Peers::execute` answers its own *unknown peer* sentence.
        return execute_once(peers, req);
    };
    let ladder = Ladder::new(peers, &req.peer_id, &req.handler_uri, &req.operation, req.resource.as_deref());
    let (params, opts) = build_params_and_opts(&req);
    let target = entity_shell::Target {
        peer_id: req.peer_id,
        handler_uri: req.handler_uri,
        operation: req.operation,
        resource: req.resource,
    };
    let driven = entity_shell_port::execute_with(handle, target, params, opts, Box::new(ladder));
    Box::pin(async move {
        // `String::from`, as `Peers::execute` maps it: every caller keeps its sentence.
        let result = driven.await.map_err(String::from)?;
        let summary = entity_shell_port::format::handler_result(&result);
        Ok(ExecuteResponse { result, summary })
    })
}

/// One step of the ladder, built before the dispatch: `true` when it did what it is for.
type Step = BoxFuture<'static, bool>;

/// ⭐ **One dispatch's ladder** ([`execute`]'s doc), as an [`entity_shell::Attempts`]: built
/// synchronously when the dispatch is, owning the renew and the redial it may need, and driven
/// after the first answer. One access row per remote attempt (`observe`).
pub(crate) struct Ladder {
    /// The refusal's quiet key; `None` for a local target, which never retries.
    key: Option<String>,
    renew: Option<Step>,
    redial: Option<Step>,
    seed: AccessSeed,
    /// The retry was asked about a refusal, so the second attempt notes or clears it.
    after_refusal: bool,
}

impl Ladder {
    pub(crate) fn new(
        peers: &Peers,
        caller: &str,
        handler_uri: &str,
        operation: &str,
        resource: Option<&str>,
    ) -> Self {
        let remote = crate::adapters::storage::access_log_store::parse_target(handler_uri).0;
        let renew = remote.as_deref().map(|r| {
            let renewing = peers.renew_peer(caller, r);
            Box::pin(async move { renewing.await.is_ok() }) as Step
        });
        let redial = heal_future(peers, caller, handler_uri).map(|redialing| {
            Box::pin(async move {
                let _ = redialing.await;
                true
            }) as Step
        });
        Self::with_steps(caller, handler_uri, operation, resource, renew, redial)
    }

    /// The ladder over steps the caller supplies: what [`Self::new`] builds, and what a test counts.
    fn with_steps(
        caller: &str,
        handler_uri: &str,
        operation: &str,
        resource: Option<&str>,
        renew: Option<Step>,
        redial: Option<Step>,
    ) -> Self {
        let remote = crate::adapters::storage::access_log_store::parse_target(handler_uri).0;
        Ladder {
            key: remote.map(|r| refusal_key(caller, &r, resource)),
            renew,
            redial,
            seed: AccessSeed {
                actor: caller.to_string(),
                handler_uri: handler_uri.to_string(),
                operation: operation.to_string(),
                resource: resource.map(str::to_string),
            },
            after_refusal: false,
        }
    }
}

impl Attempts for Ladder {
    fn retry(&mut self, outcome: &Outcome) -> BoxFuture<'static, Retry> {
        let Some(key) = self.key.clone() else {
            return Box::pin(async { Retry::No });
        };
        match outcome {
            Outcome::Answered { status: 403, .. } => {
                if refusals::quiet(&key, crate::base::clock::now_ms()) {
                    return Box::pin(async { Retry::No });
                }
                self.after_refusal = true;
                let (renew, redial) = (self.renew.take(), self.redial.take());
                Box::pin(async move {
                    let renewed = match renew {
                        Some(renew) => renew.await,
                        None => false,
                    };
                    if renewed {
                        tracing::debug!("remote dispatch refused (403) → renewed the grant, retry once");
                        return Retry::Once;
                    }
                    let Some(redial) = redial else {
                        refusals::note(&key, crate::base::clock::now_ms());
                        return Retry::No;
                    };
                    tracing::info!("remote dispatch refused (403), no renewal → evict + reconnect + retry once");
                    redial.await;
                    Retry::Once
                })
            }
            Outcome::Answered { .. } => Box::pin(async { Retry::No }),
            Outcome::Failed { .. } => match self.redial.take() {
                Some(redial) => Box::pin(async move {
                    tracing::info!("remote dispatch failed (transport) → evict + reconnect + retry once");
                    redial.await;
                    Retry::Once
                }),
                None => Box::pin(async { Retry::No }),
            },
        }
    }

    fn observe(&mut self, attempt: u32, outcome: &Outcome) {
        self.seed.record(outcome);
        if attempt == 2 && self.after_refusal {
            if let Some(key) = &self.key {
                if matches!(outcome, Outcome::Answered { status: 403, .. }) {
                    refusals::note(key, crate::base::clock::now_ms());
                } else {
                    refusals::clear(key);
                }
            }
        }
    }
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

    /// Every refusal `caller` met at `remote`, whatever the resource.
    pub(super) fn clear_remote(caller: &str, remote: &str) {
        let prefix = format!("{caller}\u{1f}{remote}\u{1f}");
        SEEN.lock().unwrap_or_else(|p| p.into_inner()).retain(|k, _| !k.starts_with(&prefix));
    }
}

/// ⭐ **`remote` said its grants changed** (`grant_follower`): what it refused `caller` before is no
/// longer its word, so the next refusal renews again instead of being taken as final for
/// [`REFUSAL_QUIET_MS`] (AUDIT-2026-12-17-a).
pub(crate) fn forget_refusals(caller: &str, remote: &str) {
    refusals::clear_remote(caller, remote);
}

fn execute_once(peers: &Peers, req: ExecuteRequest) -> OpFuture {
    let (params, opts) = build_params_and_opts(&req);
    let fut = peers.execute(&req.peer_id, req.handler_uri, req.operation, params, opts);
    Box::pin(async move {
        let result = fut.await?;
        let summary = entity_shell_port::format::handler_result(&result);
        Ok(ExecuteResponse { result, summary })
    })
}

/// Evict-and-reconnect future for `req`'s target, if it is a remote peer we
/// hold a listen address for. `None` for a local target or a peer with no
/// remembered address — nothing to reconnect through.
fn heal_future(
    peers: &Peers,
    caller: &str,
    handler_uri: &str,
) -> Option<crate::adapters::entity::peers::ConnectPeerFuture<'static>> {
    let (remote, _) = crate::adapters::storage::access_log_store::parse_target(handler_uri);
    let remote = remote?;
    let addr = peers
        .peer_metadata(&remote)?
        .listen_addresses
        .first()
        .map(|a| crate::base::addr::rewrite_for_browser(a))?;
    Some(peers.reconnect_peer(caller, &remote, addr))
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
    /// Fold one attempt's outcome into an access row. An answer carries the real
    /// status (a 403 is answered, not failed: only transport/dispatch failures are
    /// `Failed`), so allow/deny is classified honestly; a failure → `Error`.
    fn record(&self, outcome: &Outcome) {
        use crate::adapters::storage::access_log_store::{self, AccessEntry, AccessOutcome};
        let (target_peer, handler) = access_log_store::parse_target(&self.handler_uri);
        // Remote-only: a local dispatch is captured by the inspect sink (which
        // sees its `Dispatch` fact); recording it here would double-count.
        if target_peer.is_none() {
            return;
        }
        let (outcome_kind, detail) = match outcome {
            Outcome::Answered { status, .. } => (access_log_store::classify(*status), format!("status {status}")),
            Outcome::Failed { text, .. } => (AccessOutcome::Error, text.clone()),
        };
        access_log_store::global().record(AccessEntry {
            direction: access_log_store::AccessDirection::Outbound,
            actor: self.actor.clone(),
            target_peer,
            handler,
            operation: self.operation.clone(),
            resource: self.resource.clone(),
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

        // Remote target (entity://) → recorded, with actor + target + outcome.
        AccessSeed {
            actor: "PEER_S".into(),
            handler_uri: "entity://PEER_B/host/filesystem".into(),
            operation: uniq.into(),
            resource: Some("shared/a.txt".into()),
        }
        .record(&Outcome::Answered { status: 403, code: None });

        // Local target (bare handler) → skipped.
        AccessSeed {
            actor: "PEER_S".into(),
            handler_uri: "system/tree".into(),
            operation: uniq.into(),
            resource: None,
        }
        .record(&Outcome::Answered { status: 200, code: None });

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

    // ---- the ladder (`B-236`, `B-357`): every rung, with counted steps ----

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const REFUSED: Outcome = Outcome::Answered { status: 403, code: None };
    const ANSWERED: Outcome = Outcome::Answered { status: 200, code: None };

    fn failed() -> Outcome {
        Outcome::Failed { status: None, code: None, text: "transport".into() }
    }

    /// A step that counts its runs and answers `ok`.
    fn step(runs: &Arc<AtomicUsize>, ok: bool) -> Step {
        let runs = runs.clone();
        Box::pin(async move {
            runs.fetch_add(1, Ordering::SeqCst);
            ok
        })
    }

    /// A remote ladder for `caller` (each test its own: the quiet map is the process's).
    fn remote(caller: &str, renew: Option<Step>, redial: Option<Step>) -> Ladder {
        Ladder::with_steps(caller, "entity://LADDER_B/host/filesystem", "list", Some("shared"), renew, redial)
    }

    #[tokio::test]
    async fn a_refusal_renews_the_grant_and_retries_once_without_redialling() {
        let (renews, redials) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut l = remote("LADDER_RENEW", Some(step(&renews, true)), Some(step(&redials, true)));
        assert_eq!(l.retry(&REFUSED).await, Retry::Once);
        assert_eq!((renews.load(Ordering::SeqCst), redials.load(Ordering::SeqCst)), (1, 0));
    }

    #[tokio::test]
    async fn a_refusal_no_renewal_cures_redials_and_retries_once() {
        let (renews, redials) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut l = remote("LADDER_REDIAL", Some(step(&renews, false)), Some(step(&redials, true)));
        assert_eq!(l.retry(&REFUSED).await, Retry::Once);
        assert_eq!((renews.load(Ordering::SeqCst), redials.load(Ordering::SeqCst)), (1, 1));
    }

    /// ⛔ `B-236`: with nothing to redial through, the refusal is taken at its word, and the next
    /// dispatch inside the window renews nothing.
    #[tokio::test]
    async fn a_refusal_with_nothing_to_redial_is_quiet_for_the_next_dispatch() {
        let renews = Arc::new(AtomicUsize::new(0));
        let mut l = remote("LADDER_NOTHING", Some(step(&renews, false)), None);
        assert_eq!(l.retry(&REFUSED).await, Retry::No);
        let mut next = remote("LADDER_NOTHING", Some(step(&renews, true)), None);
        assert_eq!(next.retry(&REFUSED).await, Retry::No, "inside the quiet window");
        assert_eq!(renews.load(Ordering::SeqCst), 1, "the quiet dispatch renewed nothing");
    }

    #[tokio::test]
    async fn a_refusal_the_retry_did_not_cure_is_quiet() {
        let renews = Arc::new(AtomicUsize::new(0));
        let mut l = remote("LADDER_CURE", Some(step(&renews, true)), None);
        assert_eq!(l.retry(&REFUSED).await, Retry::Once);
        l.observe(2, &REFUSED);
        let mut quiet = remote("LADDER_CURE", Some(step(&renews, true)), None);
        assert_eq!(quiet.retry(&REFUSED).await, Retry::No, "an uncured refusal is quiet");

    }

    /// A refusal noted while this dispatch was being cured (another dispatch to the same target,
    /// say) is cleared by the cure, so the next dispatch heals again.
    #[tokio::test]
    async fn a_cure_clears_the_quiet() {
        let renews = Arc::new(AtomicUsize::new(0));
        let mut cured = remote("LADDER_CLEAR", Some(step(&renews, true)), None);
        assert_eq!(cured.retry(&REFUSED).await, Retry::Once);
        refusals::note(&refusal_key("LADDER_CLEAR", "LADDER_B", Some("shared")), crate::base::clock::now_ms());
        cured.observe(2, &ANSWERED);
        let mut after = remote("LADDER_CLEAR", Some(step(&renews, true)), None);
        assert_eq!(after.retry(&REFUSED).await, Retry::Once, "the cure cleared it");
    }

    #[tokio::test]
    async fn a_transport_failure_redials_and_retries_and_without_an_address_does_not() {
        let (renews, redials) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut l = remote("LADDER_TRANSPORT", Some(step(&renews, true)), Some(step(&redials, true)));
        assert_eq!(l.retry(&failed()).await, Retry::Once);
        assert_eq!((renews.load(Ordering::SeqCst), redials.load(Ordering::SeqCst)), (0, 1), "a failure redials, never renews");
        let mut none = remote("LADDER_TRANSPORT_NONE", Some(step(&renews, true)), None);
        assert_eq!(none.retry(&failed()).await, Retry::No);
    }

    #[tokio::test]
    async fn a_local_target_never_retries() {
        let renews = Arc::new(AtomicUsize::new(0));
        let mut l = Ladder::with_steps("LADDER_LOCAL", "system/tree", "get", None, Some(step(&renews, true)), None);
        assert_eq!(l.retry(&REFUSED).await, Retry::No);
        assert_eq!(l.retry(&failed()).await, Retry::No);
        assert_eq!(renews.load(Ordering::SeqCst), 0);
    }

    /// One access row per remote attempt, the cure included (core-rust `-10-i` §2's last row).
    #[test]
    fn every_remote_attempt_is_one_access_row() {
        let uniq = "ladder-one-row-per-attempt";
        let mut l = Ladder::with_steps("LADDER_LOG", "entity://LADDER_B/host/filesystem", uniq, None, None, None);
        l.observe(1, &REFUSED);
        l.observe(2, &ANSWERED);
        let rows = crate::adapters::storage::access_log_store::global()
            .snapshot_newest_first()
            .into_iter()
            .filter(|e| e.operation == uniq)
            .count();
        assert_eq!(rows, 2);
    }
}
