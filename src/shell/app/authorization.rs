//! Backend device authorization (P6): refreshing the pending/authorized rows a
//! backend reports, and recording what each read found. ⛔ **Authorizing is
//! retired** (`REFERENCE-CONNECTIONS-UI` §5): its grant and folder Share wrote one
//! policy entry and erased each other; a person's entry is the share pass's alone.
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
        let tree_get = |resource: String| {
            crate::adapters::entity::ops::execute(
                &self.peer_manager,
                crate::adapters::entity::ops::ExecuteRequest {
                    peer_id: local_pid.clone(),
                    handler_uri: format!("entity://{}/system/tree", backend_pid),
                    operation: "get".into(),
                    params: None,
                    resource: Some(resource),
                },
            )
        };
        // Who is connected NOW: the kernel's liveness records, listed every
        // refresh, and each one read again only when its hash changed
        // (`peer_auth::carry_liveness`). The session listing above is everyone
        // who ever connected (`peer_auth::SESSION_PREFIX`).
        let status_fut = tree_get(crate::adapters::desktop::peer_auth::STATUS_PREFIX.into());
        let status_reads = prev
            .as_ref()
            .map(|o| crate::adapters::desktop::peer_auth::to_reread(&o.rows, WHO_READS_PER_REFRESH))
            .unwrap_or_default()
            .into_iter()
            .map(|(hex, seen)| {
                let fut = tree_get(format!("{}{}", crate::adapters::desktop::peer_auth::STATUS_PREFIX, hex));
                (hex, seen, fut)
            })
            .collect();
        // Who connected, for the rows the last read could not name yet: one
        // session record each, read once (`peer_auth::carry_peer_ids`). Built
        // here, from the last observation, because the futures need `Peers` and
        // the task does not hold it — so a new peer's id lands one refresh
        // after its row, and a Requests row says *checking who* until then.
        let who_futs = prev
            .as_ref()
            .map(|o| {
                let mut rows = o.rows.clone();
                crate::adapters::desktop::peer_auth::carry_peer_ids(&mut rows, &o.rows, &[], WHO_READS_PER_REFRESH)
            })
            .unwrap_or_default()
            .into_iter()
            .map(|hex| {
                let fut = tree_get(format!("{}{}", crate::adapters::desktop::peer_auth::SESSION_PREFIX, hex));
                (hex, fut)
            })
            .collect();
        // B's settings record (`B-376`), read by the same grant and mirrored beside the rows.
        let settings_fut = tree_get(entity_browser_host_settings::record_path(&backend_pid));
        // …and who B says it gave full access: its markers, listed (AUDIT-2026-12-17-a).
        let markers_fut = tree_get(entity_browser_host_settings::access::full_access_prefix(&backend_pid));
        wasm_bindgen_futures::spawn_local(derive_and_record_backend_auth(
            session_fut,
            policy_fut,
            who_futs,
            status_fut,
            status_reads,
            settings_fut,
            markers_fut,
            self.writers.backend_auth.clone(),
            self.writers.event_log.clone(),
            self.device_auth.refusals(),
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
}

/// At most this many session records are read per refresh, so a burst of new
/// connections is named over a few refreshes instead of one large fan-out.
#[cfg(target_arch = "wasm32")]
const WHO_READS_PER_REFRESH: usize = 4;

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
    // `(hex key, read of B's session record under it)` for rows still unnamed.
    who_futs: Vec<(
        String,
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>>,
    )>,
    // The listing of B's liveness records, and `(hex, hash seen, read)` for the
    // ones that changed since they were read.
    status_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>,
    >,
    status_reads: Vec<(
        String,
        String,
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>>,
    )>,
    // B's settings record (`B-376`): mirrored when read, removed when B keeps none or refuses.
    settings_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>,
    >,
    // B's full-access markers, listed: the keys of the peers it says it gave full access.
    markers_fut: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<crate::adapters::entity::ops::ExecuteResponse, String>>>,
    >,
    writer: crate::adapters::desktop::backend_auth::BackendAuthWriter,
    log: EventLogWriter,
    // Who refused: a 401/403 is *not a peer we manage*, never a failure (`B-376`).
    refusals: crate::adapters::desktop::device_authorizations::Refusals,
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
        Ok(resp) if crate::adapters::desktop::backend_auth::is_refusal(resp.result.status) => {
            return record_refusal(&writer, &log, &refusals, &backend_pid, resp.result.status, &prev)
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
        Ok(resp) if crate::adapters::desktop::backend_auth::is_refusal(resp.result.status) => {
            return record_refusal(&writer, &log, &refusals, &backend_pid, resp.result.status, &prev)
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
    let mut rows = crate::adapters::desktop::peer_auth::classify(&session_keys, &authorized, &exclude);
    // A record that cannot be read or does not agree with its key leaves the row
    // unnamed, and it is asked again next refresh. Never an error: the row is
    // still true, and it is the Share it offers that waits on the id.
    let mut learned = Vec::new();
    for (hex, fut) in who_futs {
        match fut.await {
            Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                match crate::adapters::desktop::peer_auth::peer_id_from_session(&resp.result.result, &hex) {
                    Some(pid) => learned.push((hex, pid)),
                    None => tracing::debug!(%hex, "auth-refresh: session record named no peer that hashes to its key"),
                }
            }
            Ok(resp) => tracing::debug!(%hex, status = resp.result.status, "auth-refresh: session record unreadable"),
            Err(e) => tracing::debug!(%hex, error = %e, "auth-refresh: session record unreadable"),
        }
    }
    let prev_rows = prev.as_ref().map(|o| o.rows.clone()).unwrap_or_default();
    crate::adapters::desktop::peer_auth::carry_peer_ids(&mut rows, &prev_rows, &learned, WHO_READS_PER_REFRESH);
    // Connected now. ⚠ A liveness listing that cannot be had is NOT *nobody is
    // connected*: that would empty the Requests while somebody waits (a desktop
    // whose B predates the grant that names `status/*`). It falls back to what
    // the list said before liveness was read — every unanswered connection is a
    // request — and says so in the log.
    let listed = match status_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            crate::adapters::desktop::backend_auth::parse_listing_hashes(&resp.result.result)
        }
        Ok(resp) => Err(format!("status {}", resp.result.status)), // i18n-ignore — dev log detail
        Err(e) => Err(e),
    };
    match listed {
        Ok(listed) => {
            let mut learned_live = Vec::new();
            for (hex, seen, fut) in status_reads {
                match fut.await {
                    Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                        learned_live.push((hex, seen, crate::adapters::desktop::peer_auth::live_from_status(&resp.result.result)));
                    }
                    // Unread: keeps its last answer and is asked again.
                    _ => tracing::debug!(%hex, "auth-refresh: liveness record unreadable"),
                }
            }
            crate::adapters::desktop::peer_auth::carry_liveness(&mut rows, &prev_rows, &listed, &learned_live);
        }
        Err(why) => {
            tracing::debug!(%why, "auth-refresh: no liveness listing; every unanswered connection counts as live");
            for r in rows.iter_mut() {
                r.live = true;
            }
        }
    }
    let pending = rows
        .iter()
        .filter(|r| r.state == crate::adapters::desktop::peer_auth::AuthState::Pending)
        .count();
    let live = rows.iter().filter(|r| r.live).count();
    // The read reached B and came back — B is live. Liveness is the kernel's:
    // the dispatch that just succeeded keeps `system/peer/status = connected`,
    // and a failed one would have demoted it to `suspect` — no app write here.
    let mut obs = crate::adapters::desktop::backend_auth::BackendAuthObservation::ok(&backend_pid, rows);
    // An empty prefix is a 404 or an empty listing: nobody was given full access.
    if let Ok(resp) = markers_fut.await {
        if resp.result.status == entity_handler::STATUS_OK {
            obs.full_access = crate::adapters::desktop::backend_auth::parse_listing_keys(&resp.result.result).unwrap_or_default();
        }
    }
    refusals.admitted(&backend_pid);
    // B's settings: written every read (an unchanged record is an unchanged write), before the
    // rows' dedupe below, which would skip it. A failed read leaves the last copy: the link is
    // down, and the rows say so.
    match settings_fut.await {
        Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
            writer.record_settings(&backend_pid, Some(resp.result.result));
        }
        Ok(resp) if resp.result.status == entity_handler::STATUS_NOT_FOUND
            || crate::adapters::desktop::backend_auth::is_refusal(resp.result.status) =>
        {
            writer.record_settings(&backend_pid, None);
        }
        Ok(resp) => tracing::debug!(status = resp.result.status, "auth-refresh: settings record unreadable"),
        Err(e) => tracing::debug!(error = %e, "auth-refresh: settings record unreadable"),
    }
    // Dedupe: unchanged since the last read → stay silent (no event-log line, no
    // mirror rewrite → no needless repaint). Keeps the reactive periodic refresh
    // quiet when nothing's new.
    if prev.as_ref() == Some(&obs) {
        return;
    }
    log.log(format!(
        "✓ auth-refresh {} → {} known, {} connected now, {} authorized, {} pending",
        backend_pid,
        session_keys.len(),
        live,
        authorized.len(),
        pending
    ));
    writer.record(&obs);
}

/// **The peer refused the read: it is not one we manage** (`B-376`). Asked
/// again later, slowly (`device_authorizations::Refusals`). A peer we managed
/// until now loses its observation, and that is said once in the log; a peer
/// we never managed (any connected peer is asked) is said nothing about.
#[cfg(target_arch = "wasm32")]
fn record_refusal(
    writer: &crate::adapters::desktop::backend_auth::BackendAuthWriter,
    log: &EventLogWriter,
    refusals: &crate::adapters::desktop::device_authorizations::Refusals,
    backend_pid: &str,
    status: u32,
    prev: &Option<crate::adapters::desktop::backend_auth::BackendAuthObservation>,
) {
    refusals.refused(backend_pid);
    if prev.is_some() {
        log.log(format!("✗ auth-refresh {backend_pid} → refused ({status}): no longer a peer this app manages")); // i18n-ignore — dev log surface
        writer.forget(backend_pid);
    } else {
        tracing::debug!(peer = %backend_pid, status, "auth-refresh: not a peer this app manages");
    }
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
