//! `share_probe` — **does a share actually author a capability, in a browser?**
//! (`B-105`, `?share_probe`.)
//!
//! ## The hole this closes, in one paragraph
//!
//! The roster's share duty (`peer-duties`) is ticked only by the page's clock (`EntityApp`
//! is wasm-only, so natively there is no frame loop to spawn onto).
//! [`crate::domain::share::ShareSync::sync_awaited`] runs the same pass natively over a
//! memory transport — and the arm that **ships** was still unmeasured by anybody:
//!
//! 1. ⛔ **a browser**, on either arm;
//! 2. ⛔ **the Worker arm specifically**, which is where the `D27` precondition
//!    bites: `read_own_shares` there is a cache mirror seeded only for
//!    subscribed prefixes, **asynchronously**, so the first pass can author a
//!    union computed from a partial read. The reconcile is designed to converge
//!    (each seed event re-dirties the watch) — *and that convergence had never
//!    been observed.*
//!
//! ## What it does, and why each step is the product's own path
//!
//! | step | why not something simpler |
//! |---|---|
//! | publish [`crate::domain::share::Share::offer_list`] through [`crate::domain::share::publish_share`] | the *product's* constructor and the *product's* write. A probe that hand-built a `Share` would prove a reader works against a grant the product may not produce — `feed_peer::share_feed_with`'s warning |
//! | run [`crate::domain::share::ShareSync::sync_awaited`] | the same `plan` the frame loop's pass uses, awaited so the probe can report the `configure` status instead of dropping the future |
//! | read `/{pid}/system/capability/policy/{key}` by **dispatch** | ⛔ **not a store read.** `ctx.store()`/`get_entity` on the Worker arm is the cache mirror, and nothing subscribes the policy prefix — so a sync read would report *absent* for an entry that exists. The dispatched `system/tree:get` is arm-agnostic, which is the whole point of the measurement |
//! | withdraw, reconcile again, read again | **revocation is the half that fails silently.** A key whose last share went must be written **empty**; if the pass skipped it, the old entry would still grant access to a thing that is no longer shared, and every "it works" reading above would still pass |
//!
//! ⚠ **It writes to the live tree and cleans up after itself** — the share row
//! is withdrawn as part of the measurement (that *is* step 4), and the policy
//! entry is left **empty**, which is the resting state for a peer that shares
//! nothing. A probe that left a public grant behind would be worse than no probe.
//!
//! ## The contract with the gate, which no compiler checks
//!
//! Published as a **JSON string** on `window.__ENTITY_SHARE_PROBE__`, read by
//! `tests/e2e_worker.rs`. Same uncompiled two-file shape as the revision probe,
//! the routing mirror and the frame wedge — **grep both together.**


use entity_entity::Entity;
use entity_handler::ExecuteOptions;

use crate::adapters::entity::peers::Peers;

// `ExecuteOptions` is named in the arm-zero dispatch below.

/// One probe run, on whichever arm is routing.
#[derive(Debug, Clone, Default)]
pub struct ShareProbeReport {
    pub arm: String,
    pub peer_id: String,
    /// ⛔ **Arm zero.** A handler nobody registered must be refused; if this
    /// answers `< 400`, no status below is evidence. The `csp-probe` /
    /// `revision_probe` shape.
    pub control_status: u32,
    /// The policy key the share implies — `default` for a publication.
    pub key: String,
    /// `configure` statuses the reconcile reported, one per key written.
    pub authored: Vec<(String, u32)>,
    /// The dispatched read of the policy entry, after authoring.
    pub read_status: u32,
    pub entry_type: String,
    /// How many grant entries the authored entry carries.
    pub grants: usize,
    /// Each grant's handler scope, flattened — the axis a reader cares about.
    pub handlers: Vec<String>,
    /// ⭐ `B-102`: does any grant name the prefix the live offer listing reads?
    pub names_offers_prefix: bool,
    /// ⛔ No grant names the universal handler — the old delivery callback's
    /// scope, authored for nobody since `B-191`.
    pub names_universal_handler: bool,
    /// The same read after the share is withdrawn and the reconcile runs again.
    pub read_status_after: u32,
    pub grants_after: usize,
    /// How many grants the standing floor is (`share::policy::standing_grants`: the `get` on the peer's alias
    /// for itself, `B-441`). Revocation leaves exactly these, never an empty entry.
    pub floor: usize,
    /// After the withdrawal, does any grant still name the offers prefix? It must not.
    pub names_offers_after: bool,
    pub notes: Vec<String>,
}

impl ShareProbeReport {
    /// Is this run worth interpreting at all? Arm zero must have refused.
    pub fn trustworthy(&self) -> bool {
        self.control_status >= 400
    }

    pub fn verdict(&self) -> String {
        if !self.trustworthy() {
            return format!(
                "UNTRUSTWORTHY — an unregistered handler answered {}",
                self.control_status
            );
        }
        if self.authored.is_empty() {
            return "the reconcile wrote NOTHING — it read no shares".into();
        }
        if self.read_status != 200 {
            return format!("the policy entry did not read back (status {})", self.read_status);
        }
        if !self.names_offers_prefix {
            return format!(
                "authored {} grant(s), and NONE names the offers prefix",
                self.grants
            );
        }
        if self.grants_after != self.floor || self.names_offers_after {
            return format!(
                "authored and read back ({} grants), but the withdrawal left {} grant(s) (the floor is {}){}",
                self.grants,
                self.grants_after,
                self.floor,
                if self.names_offers_after { ", still naming the offers prefix" } else { "" }
            );
        }
        format!(
            "authored {} grant(s) naming the offers prefix, read back by dispatch, and the \
             withdrawal wrote the entry down to the standing floor",
            self.grants
        )
    }
}

/// Which arm is routing `peer_id` — read off the route, not the build.
fn arm_label(peers: &Peers, peer_id: &str) -> &'static str {
    #[cfg(target_arch = "wasm32")]
    {
        if peers.worker_proxy_handle_for(peer_id).is_some() {
            return "worker";
        }
        "direct"
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (peers, peer_id);
        "direct"
    }
}

/// `?share_probe` in the query string. E2e / diagnostic only.
#[cfg(target_arch = "wasm32")]
pub fn requested() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .map(|s| s.contains("share_probe"))
        .unwrap_or(false)
}

/// Dispatch `system/tree:get` at `path` — **a dispatch, not a store read**, so
/// the answer does not depend on which prefixes this arm's cache mirror has
/// seeded. Returns `(status, entity)`.
async fn get_by_dispatch(peers: &Peers, peer_id: &str, path: &str) -> (u32, Option<Entity>) {
    // `resource_opts` / `empty_params` are `remote_read`'s single expression of
    // the two — reused rather than re-spelled, because a second spelling of the
    // resource target is the shape `C15` names.
    match peers
        .execute(
            peer_id,
            "system/tree".into(),
            "get".into(),
            crate::adapters::entity::remote_read::empty_params(),
            crate::adapters::entity::remote_read::resource_opts(path),
        )
        .await
    {
        Ok(r) => {
            let status = r.status;
            (status, Some(r.result))
        }
        // An `Err` from the router is a refusal too, and the strongest kind.
        Err(_) => (599, None),
    }
}

/// Pull `(grant_count, handler_scopes)` out of a `system/capability/policy`
/// entry's body.
///
/// ⚠ **Read generically on purpose.** The body is `{peer_pattern, grants: [...]}`
/// where each grant is the shape `entity_capability::encode_grant_entry` writes.
/// Decoding each entry through the kernel's own decoder would be the stronger
/// read; what the gate needs is the **count** and the **handler axis**, and
/// counting is the assertion that catches an entry authored from an empty share
/// set (`AP88`: a rule about a partition is invisible to an assertion about
/// contents).
fn read_grants(entity: &Entity) -> (usize, Vec<String>) {
    let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
        Ok(v) => v,
        Err(_) => return (0, Vec::new()),
    };
    let Some(map) = value.as_map() else {
        return (0, Vec::new());
    };
    let grants = map
        .iter()
        .find(|(k, _)| k.as_text() == Some("grants"))
        .and_then(|(_, v)| v.as_array());
    let Some(grants) = grants else {
        return (0, Vec::new());
    };
    let mut handlers = Vec::new();
    for g in grants {
        let Some(gm) = g.as_map() else { continue };
        let Some(h) = gm
            .iter()
            .find(|(k, _)| k.as_text() == Some("handlers"))
            .and_then(|(_, v)| v.as_map())
        else {
            continue;
        };
        if let Some(include) = h
            .iter()
            .find(|(k, _)| k.as_text() == Some("include"))
            .and_then(|(_, v)| v.as_array())
        {
            for p in include {
                if let Some(s) = p.as_text() {
                    handlers.push(s.to_string());
                }
            }
        }
    }
    (grants.len(), handlers)
}

/// Run the probe on whichever arm `peers` is routing, against `peer_id`'s own
/// tree. See the module doc for why each step is what it is.
pub async fn run(peers: &Peers, peer_id: &str) -> ShareProbeReport {
    let mut report = ShareProbeReport {
        // The same reading `revision_probe` takes: ask the ROUTE which arm is
        // serving this peer, never the build — the probe's whole value is that
        // one body of code ran on both, so the label must be what the routing
        // says and not what the caller believed.
        arm: arm_label(peers, peer_id).into(),
        peer_id: peer_id.to_string(),
        key: entity_capability::POLICY_FALLBACK_SEGMENT.to_string(),
        ..Default::default()
    };

    // ── ARM ZERO, before anything else.
    let control = peers
        .execute(
            peer_id,
            "system/definitely-not-a-registered-handler".into(),
            "nope".into(),
            match Entity::new("system/empty", entity_ecf::to_ecf(&ciborium::Value::Map(vec![]))) {
                Ok(e) => e,
                Err(_) => return report,
            },
            ExecuteOptions::default(),
        )
        .await;
    report.control_status = match control {
        Err(_) => 599,
        Ok(r) => r.status,
    };
    report.notes.push(format!(
        "arm zero (unregistered handler): status {} — {}",
        report.control_status,
        if report.trustworthy() {
            "refused, as it must be"
        } else {
            "ACCEPTED, so nothing below means anything"
        }
    ));

    let policy_path = format!("/{peer_id}/system/capability/policy/{}", report.key);

    // ── 1. Publish the offer-list share, through the product's own write.
    let Some(writer) = peers.dispatch_handle(peer_id) else {
        report.notes.push("no writer handle for our own peer — nothing was written".into());
        return report;
    };
    let share = crate::domain::share::Share::offer_list(peer_id, crate::domain::share::now_epoch_ms());
    let share_id = share.id();
    match crate::domain::share::publish_share(&writer, peer_id, &share) {
        Ok(()) => report.notes.push(format!(
            "published the offer-list share at …/shares/{share_id} (target {})",
            crate::app_paths::offers_prefix(crate::app_paths::APP_ID, peer_id)
        )),
        Err(e) => {
            report.notes.push(format!("publish_share failed: {e}"));
            return report;
        }
    }

    // ── 2. Run the reconcile the frame loop runs — awaited, until the entry names the share.
    //
    // Since `B-164` the pass reads the shares BY DISPATCH. Since `B-441` a pass writes the standing floor
    // (one `get` on the peer's alias for itself) into `default` even with no share, so a pass that runs
    // before the new share is visible WRITES — the floor alone — and stopping at the first write read that
    // as the share's grant missing (12-22 (y), the Worker arm). So the loop reads the entry after each pass
    // and stops when it names the offers prefix; the report says how many passes it took.
    let mut sync = crate::domain::share::ShareSync::new(peers, peer_id);
    let offers = crate::app_paths::offers_prefix(crate::app_paths::APP_ID, peer_id);
    let names_offers = |e: &Entity| String::from_utf8_lossy(&e.data).contains(offers.trim_end_matches('/'));
    for attempt in 1..=6u32 {
        let wrote = sync.sync_awaited(peers).await.wrote;
        if !wrote.is_empty() {
            report.notes.push(format!("reconcile pass {attempt} wrote {wrote:?}"));
            report.authored = wrote;
        }
        let (_, held) = get_by_dispatch(peers, peer_id, &policy_path).await;
        if held.as_ref().is_some_and(&names_offers) {
            break;
        }
        if !report.authored.is_empty() {
            report.notes.push(format!("pass {attempt}: the entry does not name the share yet"));
            crate::adapters::entity::dispatch_handle::delay_ms(250).await;
            continue;
        }
        report
            .notes
            .push(format!("reconcile pass {attempt} wrote nothing"));
        crate::adapters::entity::dispatch_handle::delay_ms(250).await;
    }

    // ── 3. Read the policy entry back BY DISPATCH.
    let (status, entity) = get_by_dispatch(peers, peer_id, &policy_path).await;
    report.read_status = status;
    if let Some(e) = &entity {
        report.entry_type = e.entity_type.clone();
        let (n, handlers) = read_grants(e);
        report.grants = n;
        report.names_offers_prefix = {
            // The resource axis is what names the prefix; read it the same
            // generic way, but only to answer this one question.
            let text = String::from_utf8_lossy(&e.data).to_string();
            let offers = crate::app_paths::offers_prefix(crate::app_paths::APP_ID, peer_id);
            // CBOR text strings are embedded verbatim, so a substring search over
            // the bytes answers *is this prefix named anywhere in this entry* —
            // which is the question, and it cannot be fooled into a false
            // POSITIVE by the encoding (a false negative would need the prefix
            // to be chunked, which `to_ecf` does not do).
            text.contains(offers.trim_end_matches('/'))
        };
        report.names_universal_handler = handlers.iter().any(|h| h == "*");
        report.handlers = handlers;
        report.notes.push(format!(
            "policy read by DISPATCH: status {status}, type {}, {} grant(s), handlers {:?}",
            report.entry_type, report.grants, report.handlers
        ));
    } else {
        report
            .notes
            .push(format!("policy read by DISPATCH: status {status}, no entity"));
    }

    // ── 4. Withdraw, reconcile, read again. Revocation is the standing floor alone (`B-441`).
    crate::domain::share::withdraw_share(&writer, peer_id, &share_id);
    report.notes.push("withdrew the offer-list share".into());
    for attempt in 1..=3u32 {
        let wrote = sync.sync_awaited(peers).await.wrote;
        if !wrote.is_empty() {
            report
                .notes
                .push(format!("revocation pass {attempt} wrote {wrote:?}"));
            break;
        }
        report
            .notes
            .push(format!("revocation pass {attempt} wrote nothing"));
        crate::adapters::entity::dispatch_handle::delay_ms(250).await;
    }
    let (status_after, entity_after) = get_by_dispatch(peers, peer_id, &policy_path).await;
    report.read_status_after = status_after;
    report.grants_after = entity_after.as_ref().map(|e| read_grants(e).0).unwrap_or(0);
    report.floor = entity_sdk_files::share::policy::standing_grants(peer_id).len();
    report.names_offers_after = entity_after.as_ref().is_some_and(&names_offers);
    report.notes.push(format!(
        "policy read by DISPATCH after withdrawal: status {status_after}, {} grant(s)",
        report.grants_after
    ));

    report
}

/// Publish the report on `window.__ENTITY_SHARE_PROBE__`, as a JSON string.
///
/// ⚠ **A string, not an object** — the same uncompiled-contract shape as
/// `revision_probe`: the only reader is a WebDriver `execute` in
/// `tests/e2e_worker.rs`, which parses it. **Grep both together**; the name is
/// `__ENTITY_SHARE_PROBE__`.
#[cfg(target_arch = "wasm32")]
pub fn publish(report: &ShareProbeReport) {
    tracing::info!(arm = %report.arm, verdict = %report.verdict(), "B-105 share probe");
    let json = report_to_json(report);
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(
            &w,
            &wasm_bindgen::JsValue::from_str("__ENTITY_SHARE_PROBE__"),
            &wasm_bindgen::JsValue::from_str(&json),
        );
    }
}

/// The report as JSON. Hand-rolled with one escaper, like `revision_probe`'s —
/// a `serde` derive here would pull a second encoder into the WASM bundle for
/// one diagnostic string.
pub fn report_to_json(r: &ShareProbeReport) -> String {
    fn esc(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
    }
    let strings = |v: &[String]| -> String {
        v.iter().map(|s| format!("\"{}\"", esc(s))).collect::<Vec<_>>().join(",")
    };
    let authored = r
        .authored
        .iter()
        .map(|(k, s)| format!("{{\"key\":\"{}\",\"status\":{}}}", esc(k), s))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"arm\":\"{}\",\"peer_id\":\"{}\",\"control_status\":{},\"trustworthy\":{},\
         \"key\":\"{}\",\"authored\":[{}],\"read_status\":{},\"entry_type\":\"{}\",\
         \"grants\":{},\"handlers\":[{}],\"names_offers_prefix\":{},\
         \"names_universal_handler\":{},\"read_status_after\":{},\"grants_after\":{},\
         \"floor\":{},\"names_offers_after\":{},\"verdict\":\"{}\",\"notes\":[{}]}}",
        esc(&r.arm),
        esc(&r.peer_id),
        r.control_status,
        r.trustworthy(),
        esc(&r.key),
        authored,
        r.read_status,
        esc(&r.entry_type),
        r.grants,
        strings(&r.handlers),
        r.names_offers_prefix,
        r.names_universal_handler,
        r.read_status_after,
        r.grants_after,
        r.floor,
        r.names_offers_after,
        esc(&r.verdict()),
        strings(&r.notes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ **The verdict refuses to interpret an untrustworthy run** — arm zero
    /// first, like `revision_probe` and `csp-probe`. A probe whose control arm
    /// accepted an unregistered handler is measuring its own harness.
    #[test]
    fn an_untrustworthy_run_says_so_instead_of_reporting_a_result() {
        let r = ShareProbeReport {
            control_status: 200,
            grants: 3,
            names_offers_prefix: true,
            ..Default::default()
        };
        assert!(!r.trustworthy());
        assert!(r.verdict().starts_with("UNTRUSTWORTHY"), "{}", r.verdict());
    }

    /// ⛔⛔ **An empty reconcile is not a pass.** A run that authored nothing
    /// must not read as success just because the later reads found nothing to
    /// contradict — the failure `publish_and_reconcile`'s own assertion exists
    /// for, met here in the probe's wording.
    #[test]
    fn a_reconcile_that_wrote_nothing_is_not_a_success() {
        let r = ShareProbeReport {
            control_status: 404,
            ..Default::default()
        };
        assert!(r.trustworthy());
        assert!(r.verdict().contains("wrote NOTHING"), "{}", r.verdict());
    }

    /// ⭐ `B-102`'s question, asked of the probe's own verdict: grants exist and
    /// none names the prefix the listing reads ⇒ that is a failure, not a pass.
    #[test]
    fn grants_that_do_not_name_the_offers_prefix_are_a_failure() {
        let r = ShareProbeReport {
            control_status: 404,
            authored: vec![("default".into(), 200)],
            read_status: 200,
            grants: 3,
            names_offers_prefix: false,
            ..Default::default()
        };
        assert!(r.verdict().contains("NONE names the offers prefix"), "{}", r.verdict());
    }

    /// ⛔ **Revocation is the half that fails silently**, so a leftover grant
    /// after the withdrawal is a failure even though everything before it
    /// worked.
    #[test]
    fn a_withdrawal_that_left_a_grant_is_a_failure() {
        let r = ShareProbeReport {
            control_status: 404,
            authored: vec![("default".into(), 200)],
            read_status: 200,
            grants: 3,
            names_offers_prefix: true,
            grants_after: 3,
            floor: 1,
            ..Default::default()
        };
        assert!(r.verdict().contains("withdrawal left"), "{}", r.verdict());
        let still = ShareProbeReport { grants_after: 1, names_offers_after: true, ..r };
        assert!(still.verdict().contains("still naming the offers prefix"), "{}", still.verdict());
    }

    #[test]
    fn a_complete_run_says_what_it_measured() {
        let r = ShareProbeReport {
            control_status: 404,
            authored: vec![("default".into(), 200)],
            read_status: 200,
            grants: 3,
            names_offers_prefix: true,
            grants_after: 1,
            floor: 1,
            ..Default::default()
        };
        let v = r.verdict();
        assert!(v.contains("read back by dispatch") && v.contains("standing floor"), "{v}");
    }

    /// The JSON is the contract with `tests/e2e_worker.rs` and nothing checks
    /// it but this test: the field names the gate reads must be present.
    #[test]
    fn the_json_carries_every_field_the_gate_reads() {
        let r = ShareProbeReport {
            arm: "worker".into(),
            peer_id: "PID".into(),
            control_status: 404,
            key: "default".into(),
            authored: vec![("default".into(), 200)],
            read_status: 200,
            entry_type: "system/capability/policy".into(),
            grants: 3,
            handlers: vec!["system/tree".into()],
            names_offers_prefix: true,
            grants_after: 0,
            notes: vec!["a \"quoted\" note".into()],
            ..Default::default()
        };
        let json = report_to_json(&r);
        for field in [
            "\"arm\"",
            "\"trustworthy\"",
            "\"authored\"",
            "\"read_status\"",
            "\"grants\"",
            "\"handlers\"",
            "\"names_offers_prefix\"",
            "\"names_universal_handler\"",
            "\"grants_after\"",
            "\"floor\"",
            "\"names_offers_after\"",
            "\"verdict\"",
            "\"notes\"",
        ] {
            assert!(json.contains(field), "{field} missing from {json}");
        }
        assert!(json.contains("\\\"quoted\\\""), "the escaper ran: {json}");
    }
}
