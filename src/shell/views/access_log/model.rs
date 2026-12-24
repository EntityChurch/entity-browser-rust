//! Access Log model — a thin reader over the app-tier
//! [`crate::adapters::storage::access_log_store`] global ring.
//!
//! The store is fed at the `ops::execute` chokepoint (every app-issued execute,
//! local OR remote — see the store's module doc for why not the per-peer inspect
//! sink). The window subscribes its dirty flag to the store so a new access
//! re-renders it; this model just snapshots the ring on render.
//!
//! Two views over the same stream: the live activity log (`render_output`) and
//! the **observed-capability map** (`capability_map`) — per acting peer, the
//! distinct grants it exercised = the minimal grant it'd need under enforcement
//! (PLAN-OF-RECORD-capability-enforcement.md §4). Still ephemeral per session; a
//! durable, subscribable map is the next step.
//!
//! **The log is app-global and ephemeral; the three CHOICES over it are this
//! window's and are durable** ([`AccessLogViewState`], B-50). Which view, which
//! direction and whose log were Rust struct fields until 2026-10-29 and were
//! lost on every reload — invisible while a reload also emptied the surface, and
//! newly visible now that B-46 brings the window back with its filters reset.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use entity_entity::Entity;

use crate::adapters::storage::access_log_store::{self, AccessStore};
use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::WindowId;

use super::output::{
    subject_key, AccessLogOutput, AccessView, CapabilityMapOutput, DirectionFilter, ObservedGrant,
    PeerCapabilities, PeerOption,
};

/// Stable subject key for inbound rows when the System backend peer id isn't
/// resolvable yet (it registers asynchronously at boot). Base58 peer ids never
/// start with `@`, so this can't collide with a real actor.
pub const SYSTEM_BACKEND_KEY: &str = "@system-backend";

/// Entity type of this window's persisted view-state. Window ids are **reused**
/// across a reload, so another window type's state can sit at this path — the
/// discriminator is what keeps it out ([`crate::shell::windowing::window_hydration`], AP42).
pub const STATE_TYPE: &str = "app/state/access_log_view";

/// The three choices the operator makes over the log: which view, which
/// direction, and whose log.
///
/// **Every field here is persisted**, which is what makes the hydration an
/// *assign* rather than a merge — see [`AccessLogModel::hydration_job`]. The
/// session-only state (the ring itself, the resolved labels) is not in this
/// struct and is not in the entity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccessLogViewState {
    pub view: AccessView,
    pub filter: DirectionFilter,
    /// A [`PeerOption::key`](super::output::PeerOption::key), or empty for
    /// *all peers*.
    ///
    /// ⚠ **Free-text once it is durable**, and the peer it names may be gone by
    /// the time it is read back. That is deliberately not an error: this is a
    /// *view* preference, so a stale key narrows the log to nothing and the list
    /// reads empty — the same thing it does for a peer that simply has no rows
    /// yet (B-50).
    ///
    /// **But "reads empty" has to be VISIBLE, and that took a second change.**
    /// A stale key matched no `<option>`, so nothing was marked selected, the
    /// engine showed the first one — *All peers* — and the window read as
    /// unfiltered while narrowing the list to nothing. See
    /// [`AccessLogModel::render_output`], which now emits an option for an
    /// active filter even when no row matches it.
    pub peer_filter: String,
}

impl AccessLogViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        let Some(map) = value.as_map() else {
            return out;
        };
        for (k, v) in map {
            let Some(text) = v.as_text() else { continue };
            match k.as_text() {
                // Both enums parse an unknown token to their own default
                // (`All` / `Activity`), so a value written by a future build
                // degrades to "show everything" rather than refusing the state.
                Some("view") => out.view = AccessView::from_value(text),
                Some("filter") => out.filter = DirectionFilter::from_value(text),
                Some("peer_filter") => out.peer_filter = text.to_string(),
                _ => {}
            }
        }
        out
    }

    pub fn to_entity(&self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (
                entity_ecf::Value::Text("view".into()),
                entity_ecf::text(self.view.as_value()),
            ),
            (
                entity_ecf::Value::Text("filter".into()),
                entity_ecf::text(self.filter.as_value()),
            ),
            (
                entity_ecf::Value::Text("peer_filter".into()),
                entity_ecf::text(&self.peer_filter),
            ),
        ]));
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

pub struct AccessLogModel {
    store: AccessStore,
    /// The log is app-global; **the view over it is this window's.** Both ids
    /// are stored for exactly that — [`Self::state_path`] — and for nothing
    /// else: a file transfer's actor and target are both recorded in the ring
    /// whichever peer this window is bound to, so no *read* of the store is
    /// peer-scoped.
    window_id: WindowId,
    peer_id: String,
    inner: Arc<Mutex<AccessLogViewState>>,
    /// Did [`Self::initialize`]'s synchronous read actually answer? On the
    /// Direct arm the in-process store is authoritative, so a surface hydrated
    /// there needs no round-trip (AP41).
    hydrated: Arc<AtomicBool>,
}

impl AccessLogModel {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self {
            store: access_log_store::global().clone(),
            window_id,
            peer_id,
            inner: Arc::new(Mutex::new(AccessLogViewState::default())),
            hydrated: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn store(&self) -> &AccessStore {
        &self.store
    }

    /// The three choices, as the render path reads them.
    ///
    /// **From memory, never from the tree.** The tree is the record; what is on
    /// screen is this cell. That is what keeps a dropdown responsive on the
    /// Worker arm, where the durable write is a round-trip — a surface rendered
    /// from the tree snaps back to the old value for as long as the write is in
    /// flight, and shows a dead control if it never lands.
    pub fn view_state(&self) -> AccessLogViewState {
        self.inner.lock().unwrap().clone()
    }

    /// This window's view-state path.
    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// The cold synchronous read. Authoritative on Direct, empty on Worker and
    /// racy on Direct-IDB — [`Self::hydration_job`] is the correction (AP41).
    pub fn initialize(&mut self, peers: &Peers) {
        let persisted = self.read_window_state_opt(peers);
        self.hydrated.store(persisted.is_some(), Ordering::SeqCst);
        if let Some(state) = persisted {
            *self.inner.lock().unwrap() = state;
        }
    }

    /// The persisted state, and **whether the tree actually held ours**. `None`
    /// covers nothing-at-this-path and another window type's entity in our
    /// reused slot as one fact, because `from_entity` reports a type mismatch as
    /// `Default` — indistinguishable from a real read of a default state, which
    /// would make `hydrated` claim an answer it never got (AP42).
    fn read_window_state_opt(&self, peers: &Peers) -> Option<AccessLogViewState> {
        peers
            .get_entity(&self.peer_id, &self.state_path())
            .filter(|e| e.entity_type == STATE_TYPE)
            .map(|e| AccessLogViewState::from_entity(&e))
    }

    /// AP41's correction, through the shared machinery
    /// ([`crate::shell::windowing::window_hydration`]), which owns the three traps.
    ///
    /// **Assign, not merge:** every field of [`AccessLogViewState`] appears in
    /// `to_entity`, so a decoded state is a complete state and there is no
    /// session-only half to preserve. The window's session-only state (the
    /// shared ring, the dirty flag) is not in this struct. Verified
    /// field-by-field 2026-10-29; adding a non-persisted field here makes this a
    /// merge.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let inner = self.inner.clone();
        let w = self.inner.clone();
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            STATE_TYPE,
            self.hydrated.clone(),
            // The witness covers all three fields because the user can change
            // all three and nothing else writes them — contrast `entity_tree`,
            // whose persisted form is partly derived from the live tree.
            move || w.lock().unwrap().to_entity().data,
            {
                let s = self.inner.clone();
                move || s.lock().unwrap().to_entity()
            },
            move |e| *inner.lock().unwrap() = AccessLogViewState::from_entity(e),
        )
    }

    #[cfg(test)]
    pub async fn hydrate_durable(&self, peers: &Peers) -> crate::shell::windowing::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::shell::windowing::window::Hydration::AlreadyResolved,
        }
    }

    /// [`hydration_job`](Self::hydration_job), driven in the background — a
    /// window is built inside the synchronous frame loop and cannot await.
    #[cfg(target_arch = "wasm32")]
    pub fn spawn_hydrate_durable(&self, peers: &Peers) {
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(peers));
    }

    /// Apply one dropdown change and record it. Returns whether anything moved,
    /// so the caller only repaints on a real change.
    ///
    /// **Nothing is written on open**, only on a change: a profile that has
    /// never touched a filter has no filter state, and *"you have no history"*
    /// is not a fact worth a durable entity ([`crate::shell::windowing::window_hydration`]).
    pub fn apply(&self, peers: &Peers, edit: impl FnOnce(&mut AccessLogViewState)) -> bool {
        let mut state = self.inner.lock().unwrap();
        let before = state.clone();
        edit(&mut state);
        if *state == before {
            return false;
        }
        let entity = state.to_entity();
        drop(state);
        // ⛔ Held while the hydration read is out (`B-193` R8).
        if !crate::shell::windowing::window_hydration::held(&self.state_path()) {
            peers.dispatch_write(&self.peer_id, self.state_path(), entity);
        }
        true
    }

    /// Snapshot the ring (newest first), attribute each row to its **subject
    /// peer** (whose access log it is), build the peer dropdown, and narrow to the
    /// active direction + peer filters. Filtering here (not in the DOM) keeps the
    /// rebuilt row count proportional to what's shown — the point of the dropdowns
    /// when one peer/direction floods.
    ///
    /// Peers is needed to resolve the System backend peer (so inbound rows read as
    /// "Native backend", not a raw caller) and to label each subject.
    pub fn render_output(
        &self,
        peers: &Peers,
        direction: DirectionFilter,
        peer_filter: &str,
    ) -> AccessLogOutput {
        let all = self.store.snapshot_newest_first();
        let ctx = self.label_ctx(peers);

        // Label every distinct subject present, preserving first-seen order but
        // floating the two named system peers to the top of the dropdown.
        let mut labels: HashMap<String, String> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for e in &all {
            let key = subject_key(e, &ctx.backend_key);
            if !labels.contains_key(&key) {
                labels.insert(key.clone(), ctx.label(peers, &key));
                order.push(key);
            }
        }
        order.sort_by_key(|k| subject_rank(k, &ctx.system_pid, &ctx.backend_key));
        let mut peer_options: Vec<PeerOption> = order
            .iter()
            .map(|k| PeerOption { key: k.clone(), label: labels[k].clone() })
            .collect();

        // ⭐ **An ACTIVE filter naming a peer with no rows still gets an
        // option.** The filter is durable since B-50, so it can name a peer
        // that has not acted this session — or at all. Without a matching
        // option nothing in the `<select>` is marked selected, the engine
        // falls back to showing the **first** one (*All peers*), and the
        // window then reads as unfiltered while a hidden filter narrows the
        // list to nothing. The empty state compounds it: it advises widening
        // the peer filter to *All peers*, which is what the control already
        // appears to say.
        //
        // Unreachable before the filter was durable — it started empty every
        // session and could only be set by picking a peer that was present.
        // The label resolves the same way every other subject's does, so a
        // stored key reads as a peer rather than as a base58 string.
        if !peer_filter.is_empty() && !peer_options.iter().any(|o| o.key == peer_filter) {
            peer_options.push(PeerOption {
                key: peer_filter.to_string(),
                label: ctx.label(peers, peer_filter),
            });
        }

        let backend_key = ctx.backend_key.clone();
        let entries = all
            .into_iter()
            .filter(|e| direction.matches(e.direction))
            .filter(|e| peer_filter.is_empty() || subject_key(e, &backend_key) == peer_filter)
            .collect();

        AccessLogOutput {
            entries,
            direction,
            peer_filter: peer_filter.to_string(),
            peer_options,
            backend_key,
            labels,
        }
    }

    /// Aggregate the retained access stream into the **observed-capability map**:
    /// per acting peer (the grantee), the distinct `(target, handler, operation,
    /// resource)` tuples it exercised — i.e. the minimal grant it would need under
    /// enforcement. This is the analytical projection of the log (a dedup), and the
    /// input to the enforcement decision (observed vs. authored grant). Bounded by
    /// the store's ring today; durability + the resource-capture gap are tracked in
    /// PLAN-OF-RECORD-capability-enforcement.md §3.
    pub fn capability_map(&self, peers: &Peers) -> CapabilityMapOutput {
        let all = self.store.snapshot_newest_first();
        let ctx = self.label_ctx(peers);

        // actor → its grants (in first-seen order), with an index for dedup.
        let mut actor_order: Vec<String> = Vec::new();
        let mut grants: HashMap<String, Vec<ObservedGrant>> = HashMap::new();
        // (actor, target, handler, operation, resource) → index into grants[actor].
        let mut index: HashMap<(String, String, String, String, String), usize> = HashMap::new();

        for e in &all {
            let target_id = e.target_peer.clone().unwrap_or_default();
            let resource = e.resource.clone().unwrap_or_default();
            let k = (
                e.actor.clone(),
                target_id.clone(),
                e.handler.clone(),
                e.operation.clone(),
                resource.clone(),
            );
            let denied = e.outcome == crate::adapters::storage::access_log_store::AccessOutcome::Denied;
            if let Some(&i) = index.get(&k) {
                let g = &mut grants.get_mut(&e.actor).unwrap()[i];
                g.count += 1;
                g.any_denied |= denied;
                continue;
            }
            if !grants.contains_key(&e.actor) {
                grants.insert(e.actor.clone(), Vec::new());
                actor_order.push(e.actor.clone());
            }
            let list = grants.get_mut(&e.actor).unwrap();
            index.insert(k, list.len());
            list.push(ObservedGrant {
                target_label: e.target_peer.as_deref().map(|t| ctx.label(peers, t)),
                handler: e.handler.clone(),
                operation: e.operation.clone(),
                resource: e.resource.clone().filter(|r| !r.is_empty()),
                count: 1,
                any_denied: denied,
            });
        }

        // System peer first, System backend second, then the rest — same ordering
        // as the log's peer dropdown, for a predictable read.
        actor_order.sort_by_key(|a| subject_rank(a, &ctx.system_pid, &ctx.backend_key));
        let peers_out = actor_order
            .into_iter()
            .map(|actor| {
                let mut gs = grants.remove(&actor).unwrap_or_default();
                gs.sort_by(|a, b| {
                    (&a.handler, &a.operation, &a.resource)
                        .cmp(&(&b.handler, &b.operation, &b.resource))
                });
                PeerCapabilities {
                    actor_label: ctx.label(peers, &actor),
                    authorized: authored_grant(peers, &ctx, &actor),
                    actor_key: actor,
                    grants: gs,
                }
            })
            .collect();

        CapabilityMapOutput { peers: peers_out }
    }

    /// Resolve the label context once (the System backend peer + persisted modes),
    /// shared by the log view and the capability map so both name peers the same.
    fn label_ctx(&self, peers: &Peers) -> LabelCtx {
        // The System backend peer (System + Native), if provisioned — the same
        // structural test System Overview uses (no magic label).
        let modes = crate::adapters::storage::persistence::peer_modes();
        let backend_pid = crate::adapters::storage::peer_registry::read_registry(peers)
            .into_iter()
            .map(|r| r.peer_id)
            .find(|pid| {
                let d = crate::adapters::desktop::peer_display::PeerDescriptor::describe(peers, pid, &modes);
                d.role == crate::adapters::desktop::peer_display::PeerRole::System
                    && d.runtime == crate::adapters::desktop::peer_display::PeerRuntime::Native
            });
        let backend_key = backend_pid
            .clone()
            .unwrap_or_else(|| SYSTEM_BACKEND_KEY.to_string());
        LabelCtx {
            system_pid: peers.system_peer_id().to_string(),
            backend_pid,
            backend_key,
            modes,
        }
    }
}

/// Resolved label context: the System backend peer id (if any), the key inbound
/// rows attribute to, and the persisted modes — everything `label_for` needs.
struct LabelCtx {
    system_pid: String,
    backend_pid: Option<String>,
    backend_key: String,
    modes: HashMap<String, crate::base::peer_mode::PeerMode>,
}

impl LabelCtx {
    fn label(&self, peers: &Peers, key: &str) -> String {
        label_for(peers, key, &self.system_pid, self.backend_pid.as_deref(), &self.modes)
    }
}

/// Read a peer's **authored** grant on the System backend (its profile from the
/// `authz` mirror, expanded to bits), for the observed-vs-authorized pairing.
/// `None` when no grant is recorded for the peer (our own system peers; an
/// un-authorized device; or an unrecognized profile token). `read_authz` handles
/// the hex/base58 id reconciliation, so the raw actor key resolves either form.
fn authored_grant(
    peers: &Peers,
    ctx: &LabelCtx,
    actor: &str,
) -> Option<super::output::AuthoredGrant> {
    let token = crate::adapters::connectivity::connections::read_authz(peers, &ctx.system_pid, actor)?;
    let profile = crate::adapters::desktop::backend_auth::GrantProfile::from_token(&token)?;
    let backend = ctx.backend_pid.as_deref().unwrap_or("<backend>");
    let view = profile.grant_view(backend);
    Some(super::output::AuthoredGrant {
        profile_label: crate::i18n::t(profile.label(), &[]),
        summary: crate::i18n::t(profile.scope_summary(), &[]),
        handlers: view.handlers,
        resources: view.resources,
        operations: view.operations,
    })
}

/// A friendly label for a subject peer — the two named system peers get plain,
/// operator-legible names; anything else falls back to its descriptor + short id.
fn label_for(
    peers: &Peers,
    key: &str,
    system_pid: &str,
    backend_pid: Option<&str>,
    modes: &HashMap<String, crate::base::peer_mode::PeerMode>,
) -> String {
    // Canonical UI names (see docs/architecture/specs/TERMINOLOGY-AND-WINDOWS.md):
    // the frontend peer is the "System peer"; the native backend is the
    // "System backend". One name each, used on every surface.
    if key == SYSTEM_BACKEND_KEY || Some(key) == backend_pid {
        return crate::i18n::t("accesslog.actor_system_backend", &[]);
    }
    if key == system_pid {
        return crate::i18n::t("accesslog.actor_system_peer", &[]);
    }
    let d = crate::adapters::desktop::peer_display::PeerDescriptor::describe(peers, key, modes);
    format!("{} · {}", d.role_name(), crate::shell::views::short_pid(key))
}

/// Sort key: system peer first, native backend second, everyone else after (by
/// key) — a stable, predictable dropdown ordering.
fn subject_rank(key: &str, system_pid: &str, backend_key: &str) -> (u8, String) {
    if key == system_pid {
        (0, String::new())
    } else if key == backend_key {
        (1, String::new())
    } else {
        (2, key.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::storage::access_log_store::{AccessDirection, AccessEntry, AccessOutcome};

    fn entry(actor: &str, op: &str) -> AccessEntry {
        AccessEntry {
            direction: AccessDirection::Local,
            actor: actor.into(),
            target_peer: None,
            handler: "system/tree".into(),
            operation: op.into(),
            resource: None,
            outcome: AccessOutcome::Allowed,
            detail: "status 200".into(),
        }
    }

    fn inbound(actor: &str, op: &str) -> AccessEntry {
        AccessEntry {
            direction: AccessDirection::Inbound,
            actor: actor.into(),
            target_peer: None,
            handler: "host/filesystem".into(),
            operation: op.into(),
            resource: None,
            outcome: AccessOutcome::Allowed,
            detail: "status 200".into(),
        }
    }

    #[test]
    fn render_output_reflects_the_store() {
        // The model reads the app-global store, shared across parallel tests, so
        // assert on presence of a uniquely-tagged row rather than exact counts.
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        let uniq = "op-model-render-test";
        model.store().record(entry("PEER_S", uniq));
        let rows = model.render_output(&peers, DirectionFilter::All, "").entries;
        assert!(
            rows.iter().any(|e| e.operation == uniq && e.actor == "PEER_S"),
            "recorded row should be visible in render_output"
        );
    }

    #[test]
    fn direction_filter_narrows_to_one_direction() {
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        // A uniquely-tagged Local row (the app-global store is shared across
        // parallel tests, so assert on the tag, not counts).
        let uniq = "op-filter-local-test";
        model.store().record(entry("PEER_S", uniq)); // entry() is Local
        // Inbound must not appear when filtering to Local.
        let local = model.render_output(&peers, DirectionFilter::Local, "").entries;
        assert!(local.iter().any(|e| e.operation == uniq), "Local row shows under Local");
        let inbound = model.render_output(&peers, DirectionFilter::Inbound, "").entries;
        assert!(
            !inbound.iter().any(|e| e.operation == uniq),
            "a Local row must not appear under the Inbound filter"
        );
    }

    #[test]
    fn peer_filter_narrows_to_one_subject_and_inbound_buckets_to_backend() {
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        let out_op = "op-peer-out-test";
        let in_op = "op-peer-in-test";
        model.store().record(entry("PEER_ACTOR_X", out_op)); // Local, subject = actor
        model.store().record(inbound("REMOTE_CALLER", in_op)); // Inbound, subject = backend

        // Inbound rows are attributed to the native-backend key, not the caller.
        let out = model.render_output(&peers, DirectionFilter::All, &model_backend_key());
        assert!(out.entries.iter().any(|e| e.operation == in_op), "inbound shows under the backend subject");
        assert!(
            !out.entries.iter().any(|e| e.operation == out_op),
            "a local actor's row must not appear under the backend subject"
        );

        // Filtering to the local actor shows its row, not the inbound one.
        let byactor = model.render_output(&peers, DirectionFilter::All, "PEER_ACTOR_X");
        assert!(byactor.entries.iter().any(|e| e.operation == out_op));
        assert!(!byactor.entries.iter().any(|e| e.operation == in_op));
    }

    // No native backend is registered in this unit test, so inbound buckets under
    // the sentinel key.
    fn model_backend_key() -> String {
        SYSTEM_BACKEND_KEY.to_string()
    }

    /// **B-50's follow-on.** A durable `peer_filter` can name a peer with no
    /// rows — a peer that is gone, or just quiet. The filter stays applied
    /// (it is the user's choice), **and the dropdown has to show it**, or the
    /// control reads *All peers* while narrowing the list to nothing and the
    /// empty state advises widening a filter that already looks wide.
    #[test]
    fn an_active_filter_naming_a_peer_with_no_rows_still_gets_an_option() {
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        model.store().record(entry("PEER_PRESENT_OPT", "op-present-opt"));

        let absent = "PEER_LONG_GONE_OPT";
        let out = model.render_output(&peers, DirectionFilter::All, absent);
        assert!(
            out.entries.is_empty(),
            "a filter naming a peer with no rows narrows to nothing — that half was always true"
        );
        let opt = out
            .peer_options
            .iter()
            .find(|o| o.key == absent)
            .expect("the ACTIVE filter must appear as an option, or nothing in the select is \
                     marked selected and the engine shows `All peers` instead");
        assert!(
            !opt.label.is_empty(),
            "and it is labelled the same way every other subject is, not left as a raw key"
        );

        // The converse, so this does not become "always add an option": with no
        // filter active there is nothing extra to show.
        let unfiltered = model.render_output(&peers, DirectionFilter::All, "");
        assert!(
            !unfiltered.peer_options.iter().any(|o| o.key == absent),
            "no filter means no phantom option"
        );
    }

    #[test]
    fn capability_map_dedups_by_grant_and_counts_uses() {
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        // A unique actor so the app-global store shared across parallel tests
        // doesn't pollute the assertion.
        let actor = "CAP_MAP_ACTOR_1";
        let mk = |op: &str, res: Option<&str>, outcome: AccessOutcome| AccessEntry {
            direction: AccessDirection::Outbound,
            actor: actor.into(),
            target_peer: Some("TARGET_B".into()),
            handler: "host/filesystem".into(),
            operation: op.into(),
            resource: res.map(|r| r.into()),
            outcome,
            detail: String::new(),
        };
        // Same (target, handler, op, resource) three times → one grant, count 3.
        model.store().record(mk("list", None, AccessOutcome::Allowed));
        model.store().record(mk("list", None, AccessOutcome::Allowed));
        model.store().record(mk("list", None, AccessOutcome::Denied));
        // A distinct resource → a separate grant.
        model.store().record(mk("read", Some("a.txt"), AccessOutcome::Allowed));

        let map = model.capability_map(&peers);
        let me = map
            .peers
            .iter()
            .find(|p| p.actor_key == actor)
            .expect("actor present in the map");
        assert_eq!(me.grants.len(), 2, "two distinct grants (list; read a.txt)");

        let list = me.grants.iter().find(|g| g.operation == "list").unwrap();
        assert_eq!(list.count, 3, "the three identical list ops collapse to count 3");
        assert!(list.any_denied, "a denied occurrence flags the grant");
        assert_eq!(list.resource, None);

        let read = me.grants.iter().find(|g| g.operation == "read").unwrap();
        assert_eq!(read.count, 1);
        assert_eq!(read.resource.as_deref(), Some("a.txt"));
        assert!(!read.any_denied);
    }

    #[test]
    fn capability_map_pairs_the_authored_grant() {
        use crate::adapters::connectivity::connections::ConnectionsWriter;
        let peers = Peers::new_direct();
        let model = AccessLogModel::new(1, "peer".into());
        let device = "DEVICE_CAP_AUTH_1";
        // Observed activity for the device...
        model.store().record(AccessEntry {
            direction: AccessDirection::Inbound,
            actor: device.into(),
            target_peer: None,
            handler: "host/filesystem".into(),
            operation: "list".into(),
            resource: None,
            outcome: AccessOutcome::Allowed,
            detail: String::new(),
        });
        // ...and a recorded authorization for it.
        ConnectionsWriter::new(&peers).set_authorized(device, "file-transfer");

        let map = model.capability_map(&peers);
        let me = map.peers.iter().find(|p| p.actor_key == device).expect("device present");
        let auth = me.authorized.as_ref().expect("authored grant paired to the observed one");
        assert_eq!(auth.profile_label, "File transfer (pull only)");
        assert!(auth.handlers.contains(&"host/filesystem".to_string()));
        assert!(auth.operations.contains(&"list".to_string()));
        assert!(auth.operations.contains(&"read".to_string()));

        // A peer with no recorded grant pairs to None.
        model.store().record(entry("UNGRANTED_ACTOR_1", "op-ungranted"));
        let map2 = model.capability_map(&peers);
        let ung = map2.peers.iter().find(|p| p.actor_key == "UNGRANTED_ACTOR_1").unwrap();
        assert!(ung.authorized.is_none(), "no grant recorded → no authored pairing");
    }
    /// ⛔ `B-193` R8, through this window's own persist: a filter changed while
    /// the hydration read is out keeps the other two stored choices.
    #[tokio::test]
    async fn a_filter_changed_before_hydration_keeps_the_other_stored_choices() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let stored = AccessLogViewState { view: AccessView::Capabilities, filter: DirectionFilter::Inbound, peer_filter: "PEER_KEPT".into() };
        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1);
        peers.seed_write(&pid, path.clone(), stored.to_entity());

        // A cold start: the sync read did not answer (the Worker arm).
        let model = AccessLogModel::new(1, pid.clone());
        let job = model.hydration_job(&peers).expect("an un-hydrated surface has a job");
        assert!(model.apply(&peers, |s| s.filter = DirectionFilter::Local));
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        job.await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let want = AccessLogViewState { filter: DirectionFilter::Local, ..stored };
        assert_eq!(model.view_state(), want, "on screen");
        let now = peers.get_entity(&pid, &path).map(|e| AccessLogViewState::from_entity(&e));
        assert_eq!(now, Some(want), "the defaults went over the stored choices");
    }
}
