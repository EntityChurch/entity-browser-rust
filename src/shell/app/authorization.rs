//! Backend device authorization (P6): refreshing the pending/authorized rows a
//! backend reports, authorizing a peer, and recording what each read found.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6), so the
//! fields stay private.

#[cfg(target_arch = "wasm32")]
use super::*;

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Refresh the backend-auth observability surface for one backend B
    /// (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`). Builds the two one-shot
    /// remote reads over S's manager grant and spawns the shared derive-record
    /// task ([`derive_and_record_backend_auth`]).
    pub(super) fn handle_refresh_backend_auth(&self, local_pid: String, backend_pid: String) {
        let (session_fut, policy_fut) = self.backend_auth_read_futures(&local_pid, &backend_pid);
        let prev = self.backend_auth_prev(&backend_pid);
        wasm_bindgen_futures::spawn_local(derive_and_record_backend_auth(
            session_fut,
            policy_fut,
            self.writers.backend_auth.clone(),
            self.writers.event_log.clone(),
            self.peer_manager.system_peer_id().to_string(),
            backend_pid,
            prev,
        ));
    }

    /// The mirror's current observation for a backend (for dedupe at record
    /// time). Reads the local backend-auth mirror on the system peer.
    fn backend_auth_prev(
        &self,
        backend_pid: &str,
    ) -> Option<crate::adapters::desktop::backend_auth::BackendAuthObservation> {
        let sys = self.peer_manager.system_peer_id().to_string();
        let path =
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, backend_pid);
        self.peer_manager
            .get_entity(&sys, &path)
            .map(|e| crate::adapters::desktop::backend_auth::BackendAuthObservation::from_entity(&e))
    }

    /// Build the two `'static` remote-read futures for a backend-auth refresh:
    /// B's `system/peer/session/*` (connected) and `system/capability/policy/*`
    /// (authorized). A trailing `/` makes `system/tree:get` return a
    /// single-level listing whose child keys are the peer-id keys (hex). The
    /// futures dispatch at await time, so callers may build them ahead and
    /// await them later (e.g. after an authorize).
    fn backend_auth_read_futures(
        &self,
        local_pid: &str,
        backend_pid: &str,
    ) -> (
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>>,
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>>,
    ) {
        let session_fut = crate::adapters::entity::ops::execute(
            &self.peer_manager,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: local_pid.to_string(),
                handler_uri: format!("entity://{}/system/tree", backend_pid),
                operation: "get".into(),
                params: None,
                resource: Some(crate::adapters::desktop::peer_auth::SESSION_PREFIX.into()),
            },
        );
        let policy_fut = crate::adapters::entity::ops::execute(
            &self.peer_manager,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: local_pid.to_string(),
                handler_uri: format!("entity://{}/system/tree", backend_pid),
                operation: "get".into(),
                params: None,
                resource: Some("system/capability/policy/".into()),
            },
        );
        (session_fut, policy_fut)
    }

    /// Authorize `target_pid` on backend B under a grant `profile`
    /// (`§2.2`, `§3 Step 3.3`). Authors `policy/{target}` on B via the
    /// capability `configure` op (over S's manager cap), mirrors the profile
    /// to the S-side `authz` entity, and re-reads the surface so the peer moves
    /// pending → authorized. The grant applies on the target's **next
    /// handshake** (the design's fresh-reconnect constraint, §3 Step 4) — this
    /// authors it; making the peer re-handshake is the reconnect affordance.
    pub(super) fn handle_authorize_peer(
        &self,
        local_pid: String,
        backend_pid: String,
        target_pid: String,
        profile: String,
    ) {
        let log = self.writers.event_log.clone();
        let connections = self.writers.connections.clone();
        let writer = self.writers.backend_auth.clone();
        let system_pid = self.peer_manager.system_peer_id().to_string();

        let Some(prof) = crate::adapters::desktop::backend_auth::GrantProfile::from_token(&profile) else {
            log.log(format!("✗ authorize {} → unknown grant profile '{}'", target_pid, profile));
            return;
        };
        let params = match crate::adapters::desktop::backend_auth::build_authorize_params(&backend_pid, &target_pid, prof) {
            Ok(p) => p,
            Err(e) => {
                log.log(format!("✗ authorize {} → {}", target_pid, e));
                return;
            }
        };

        log.log(format!(
            "authorizing {} on {} as '{}'...",
            &target_pid[..12.min(target_pid.len())],
            &backend_pid[..12.min(backend_pid.len())],
            profile
        ));

        let configure_fut = crate::adapters::entity::ops::execute(
            &self.peer_manager,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: local_pid.clone(),
                handler_uri: format!("entity://{}/system/capability", backend_pid),
                operation: "configure".into(),
                params: Some(params),
                resource: None,
            },
        );
        // Built ahead (dispatch at await time) so the post-authorize refresh
        // runs in the same task once the grant has landed — no self needed.
        let (session_fut, policy_fut) = self.backend_auth_read_futures(&local_pid, &backend_pid);
        let refresh_log = log.clone();
        let prev = self.backend_auth_prev(&backend_pid);

        wasm_bindgen_futures::spawn_local(async move {
            match configure_fut.await {
                Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                    log.log(format!("✓ authorized {} on backend as '{}'", target_pid, profile));
                    // Mirror the decision locally (§4). Keyed by the target as
                    // B reports it (hex); the base58↔hex reconciliation for the
                    // app-side connection join is a step-5 item.
                    connections.set_authorized(&target_pid, &profile);
                    // Re-read so the row reclassifies pending → authorized.
                    derive_and_record_backend_auth(
                        session_fut,
                        policy_fut,
                        writer,
                        refresh_log,
                        system_pid,
                        backend_pid,
                        prev,
                    )
                    .await;
                }
                Ok(resp) => {
                    log.log(format!("✗ authorize {} REJECTED → {}", target_pid, resp.summary));
                }
                Err(e) => {
                    log.log(format!("✗ authorize {} FAILED → {}", target_pid, e));
                }
            }
        });
    }
}

/// Shared derive-and-record task for the backend-auth observability surface
/// (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`). Awaits the two prebuilt
/// remote reads (B's `session/*` and `policy/*`), derives pending
/// (`session ∧ ¬policy`) via `peer_auth::classify`, and records the result to
/// the local mirror. Any read failure records a `failed` observation + a loud
/// log line (§5) — never a silent blank that reads as "no peers". Shared by the
/// refresh handler and the post-authorize re-read so the two stay in lockstep.
#[cfg(target_arch = "wasm32")]
async fn derive_and_record_backend_auth(
    session_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>,
    >,
    policy_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>,
    >,
    writer: crate::adapters::desktop::backend_auth::BackendAuthWriter,
    log: EventLogWriter,
    system_pid: String,
    backend_pid: String,
    // The mirror's current observation, captured at trigger time. Used to
    // dedupe: an identical result (same rows, or the same failure) is neither
    // re-logged nor re-written — so the reactive periodic refresh is silent when
    // nothing changed, and a persistently-dead link logs its error once.
    prev: Option<crate::adapters::desktop::backend_auth::BackendAuthObservation>,
) {
    let session_keys = match session_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            match crate::adapters::desktop::backend_auth::parse_listing_keys(&resp.result.result) {
                Ok(keys) => keys,
                Err(why) => {
                    return record_auth_failure(
                        &writer,
                        &log,
                        &backend_pid,
                        format!("session read was not a listing: {why}"), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                        &prev,
                    )
                }
            }
        }
        Ok(resp) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("session read returned status {}", resp.result.status), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
        Err(e) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("the backend link isn't ready ({})", e), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
    };
    let policy_keys = match policy_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            match crate::adapters::desktop::backend_auth::parse_listing_keys(&resp.result.result) {
                Ok(keys) => keys,
                Err(why) => {
                    return record_auth_failure(
                        &writer,
                        &log,
                        &backend_pid,
                        format!("policy read was not a listing: {why}"), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                        &prev,
                    )
                }
            }
        }
        Ok(resp) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("policy read returned status {}", resp.result.status), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
        Err(e) => {
            return record_auth_failure(
                &writer,
                &log,
                &backend_pid,
                format!("policy read failed ({})", e), // i18n-ignore — auth-failure diagnostic detail (dev log surface)
                &prev,
            )
        }
    };

    // Exclude S (manager) and B (self) — base58. Sessions are hex-keyed; S's
    // base58 won't string-match its hex session key, but S holds the manager
    // policy grant → once that self-heals to hex at S's handshake, classify
    // marks S Authorized (not Pending), so it never surfaces as an *actionable*
    // row. Cleanly hiding the manager row entirely would need S's identity-hash
    // hex — a documented follow-up (the `peer_auth` keying contract).
    let mut exclude = std::collections::BTreeSet::new();
    exclude.insert(system_pid);
    exclude.insert(backend_pid.clone());
    let authorized: std::collections::BTreeSet<String> = policy_keys.into_iter().collect();
    let rows = crate::adapters::desktop::peer_auth::classify(&session_keys, &authorized, &exclude);
    let pending = rows
        .iter()
        .filter(|r| r.state == crate::adapters::desktop::peer_auth::AuthState::Pending)
        .count();
    // The read reached B and came back — B is live. Liveness is the kernel's:
    // the dispatch that just succeeded keeps `system/peer/status = connected`,
    // and a failed one would have demoted it to `suspect` — no app write here.
    let obs = crate::adapters::desktop::backend_auth::BackendAuthObservation::ok(&backend_pid, rows);
    // Dedupe: unchanged since the last read → stay silent (no event-log line, no
    // mirror rewrite → no needless repaint). Keeps the reactive periodic refresh
    // quiet when nothing's new.
    if prev.as_ref() == Some(&obs) {
        return;
    }
    log.log(format!(
        "✓ auth-refresh {} → {} connected, {} authorized, {} pending",
        backend_pid,
        session_keys.len(),
        authorized.len(),
        pending
    ));
    writer.record(&obs);
}

/// Record a loud backend-auth read failure (§5): the observation mirror gets a
/// `failed` entry (so the window renders an error banner, not "no peers") and
/// the event log gets a line.
#[cfg(target_arch = "wasm32")]
fn record_auth_failure(
    writer: &crate::adapters::desktop::backend_auth::BackendAuthWriter,
    log: &EventLogWriter,
    backend_pid: &str,
    detail: String,
    prev: &Option<crate::adapters::desktop::backend_auth::BackendAuthObservation>,
) {
    // The probe couldn't reach/read B; the failed dispatch demoted the peer to
    // `suspect` in the kernel read-model (`demote_peer_on_transport_error`) — no
    // app-side liveness write needed.
    let msg = format!("cannot read backend authorizations — {}", detail); // i18n-ignore — auth-failure diagnostic detail (dev log surface)
    let obs = crate::adapters::desktop::backend_auth::BackendAuthObservation::failed(backend_pid, msg);
    // Dedupe: the same failure is already recorded → don't re-log or re-write
    // (so a persistently-stale link logs its error once, not every refresh tick).
    if prev.as_ref() == Some(&obs) {
        return;
    }
    log.log(format!(
        "✗ auth-refresh {} → {}",
        backend_pid,
        obs.error.as_deref().unwrap_or("")
    ));
    writer.record(&obs);
}
