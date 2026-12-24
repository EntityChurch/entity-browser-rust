//! Access Log window — the user-facing capability-audit surface: what
//! operations are crossing the dispatch boundary, **which peer issued them**,
//! against which target, and whether they were allowed or denied.
//!
//! Pure reader over the app-tier [`crate::adapters::storage::access_log_store`] global ring, which
//! is fed from two complementary sources so both halves of an access are visible:
//!
//! - **Local dispatches** (queries, counts, local executes) — a session-lived
//!   inspect sink installed once at app boot on the system peer (`EntityApp`),
//!   whose `Dispatch` facts become rows with `actor` = system peer.
//! - **Outbound remote executes** (e.g. a file transfer to a backend) — the
//!   app's `ops::execute` chokepoint. A remote execute fires its `Dispatch` fact
//!   on the *remote* peer, so the local sink structurally can't see it (it only
//!   emits a `Wire` frame); `ops::execute` records it with the actor + target.
//!
//! The window just subscribes its dirty flag to the store so a new record
//! re-renders it (the store isn't tree-backed, so `WindowWatch`'s tree-prefix
//! subscriptions would never fire) — capture is app-global, so any number of
//! Access Log windows read the same ring without double-recording. Reframed from
//! a raw dev trace into a legible access log
//! (`RESEARCH-CAPABILITY-MANAGEMENT-UX §4 Step 1`); the inbound "who accessed my
//! share" half (backend-side) + a durable, subscribable audit + the grant-used
//! column are the documented next steps.

pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use crate::adapters::entity::window_watch::WindowWatch;
use model::AccessLogModel;
use output::{AccessView, DirectionFilter};

pub struct AccessLogWindow {
    window_id: WindowId,
    peer_id: String,
    /// Owns both halves: the app-global ring (read-only here) and **this
    /// window's three durable choices** (view, direction, whose log). They were
    /// struct fields on this type until 2026-10-29 and were lost on every
    /// reload — B-50.
    model: AccessLogModel,
    watch: WindowWatch,
}

impl AccessLogWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = AccessLogModel::new(window_id, peer_id.clone());
        let watch = WindowWatch::new();
        // The store is app-global, not tree-backed — subscribe the dirty flag so
        // a new record (from either source) re-renders this window.
        model.store().subscribe(watch.flag());
        Self {
            window_id,
            peer_id,
            model,
            watch,
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "Access Log", // i18n-ignore — identity key; display via window.access_log
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = AccessLogWindow::new(id, peer_id.to_string());
                // The cold read; `hydrate_durable` below is the authoritative
                // correction. **No tree subscription is installed for the state
                // path on purpose:** this window is its only writer and renders
                // the value from memory, so a subscription would buy one extra
                // rebuild per dropdown change and nothing else.
                window.model.initialize(pm);

                // ⭐⭐ **Two registries this window READS and subscribed
                // NOTHING covering, until 2026-10-29** — both on the **system**
                // peer, matching where their readers resolve them, whichever
                // peer this window is bound to.
                //
                // On the Worker arm a sync read answers from the per-prefix
                // cache mirror, and the mirror holds only prefixes some
                // `watch_prefix` has primed. So:
                //
                //  - **`authz/`** (`connections::read_authz`, via
                //    `model::authored_grant`) read empty, so the Capabilities
                //    view's *observed vs authorized* pairing — the entire point
                //    of that view — reported **"no grant recorded"** for every
                //    peer, including devices that are authorized. A
                //    security-review surface saying *ungranted* about a granted
                //    device is the worst direction for this one to fail in.
                //  - **`peers/`** (`peer_registry::read_registry`, via
                //    `model::label_ctx`) read empty, so the native System
                //    backend could not be resolved and every inbound row
                //    bucketed under the `SYSTEM_BACKEND_KEY` sentinel. That
                //    fallback exists for the boot window where the backend
                //    registers asynchronously; uncovered, it was permanent.
                //
                // ⚠ The `peers/` one may have *appeared* to work:
                // `PeerRegistry::sync` writes that prefix every frame and a
                // write can seed the mirror. **Relying on another component's
                // writes to prime your reads is the fragile case, not the
                // sound one** — it is the same shape as "whether Chat worked
                // depended on which other window you had open". A window
                // subscribes what it reads.
                //
                // Both are also a real improvement to the surface: a grant
                // changing now repaints the capability map, which it did not.
                let sys_pid = pm.system_peer_id().to_string();
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::authz_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::peers_registry_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                Box::new(window)
            },
        }
    }
}

impl WindowView for AccessLogWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("Access Log") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "Access Log" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    /// AP41 — correct `initialize`'s cold synchronous read with an
    /// authoritative one. Called by `WindowManager::spawn` for every window;
    /// do not add a call to this window's factory.
    ///
    /// Assign — `AccessLogViewState` is fully persisted.
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        self.model.spawn_hydrate_durable(_peers);
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        // The interactive state is the view tabs plus the two dropdowns, and all
        // three are durable now (B-50). `apply` edits the in-memory cell, writes
        // the entity and reports whether anything moved — the store isn't
        // tree-backed, so we mark the watch dirty ourselves to force a rebuild.
        if let Action::WindowEvent { window_id, event, value } = action {
            if *window_id != self.window_id {
                return;
            }
            let changed = match event.as_str() {
                "set_access_view" => {
                    let next = AccessView::from_value(value);
                    self.model.apply(peers, |s| s.view = next)
                }
                "set_direction_filter" => {
                    let next = DirectionFilter::from_value(value);
                    self.model.apply(peers, |s| s.filter = next)
                }
                "set_peer_filter" => self
                    .model
                    .apply(peers, |s| s.peer_filter = value.clone()),
                _ => false,
            };
            if changed {
                self.watch.mark_dirty();
            }
        }
    }

    /// `B-270`: audited 12-05 (c) — no closure in its render reads or writes an
    /// element it captured (the chrome and the helpers it reaches included).
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        let state = self.model.view_state();
        match state.view {
            AccessView::Activity => {
                let output = self
                    .model
                    .render_output(peers, state.filter, &state.peer_filter);
                crate::shell::dom::access_log::render(container, &output, state.view, ctx);
            }
            AccessView::Capabilities => {
                let output = self.model.capability_map(peers);
                crate::shell::dom::access_log::render_capabilities(container, &output, state.view, ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{AccessLogViewState, STATE_TYPE};

    fn event(event: &str, value: &str) -> Action {
        Action::WindowEvent { window_id: 1, event: event.into(), value: value.into() }
    }

    #[test]
    fn window_type_is_system_scoped() {
        let wt = AccessLogWindow::window_type();
        assert_eq!(wt.name, "Access Log");
        assert!(matches!(wt.scope, crate::shell::windowing::window::WindowScope::System));
    }

    #[tokio::test]
    async fn factory_builds_and_reads_the_store() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = AccessLogWindow::window_type();
        let view = (wt.create)(1, &pid, &peers);
        assert_eq!(view.type_name(), "Access Log");
    }

    /// **B-50, the whole point.** All three choices come back on the window that
    /// reopens at the same id — the shape B-46's restore produces.
    #[tokio::test]
    async fn the_three_choices_survive_a_reopen() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = AccessLogWindow::window_type();

        let mut view = (wt.create)(1, &pid, &peers);
        view.handle_action(&event("set_access_view", "capabilities"), &peers);
        view.handle_action(&event("set_direction_filter", "in"), &peers);
        view.handle_action(&event("set_peer_filter", "PEER_WATCHED"), &peers);
        drop(view);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // A *fresh* window at the same id, which is what a reload builds.
        let reopened = AccessLogWindow::new(1, pid.clone());
        let mut reopened = reopened;
        reopened.model.initialize(&peers);
        let state = reopened.model.view_state();
        assert_eq!(state.view, AccessView::Capabilities);
        assert_eq!(state.filter, DirectionFilter::Inbound);
        assert_eq!(state.peer_filter, "PEER_WATCHED");
    }

    /// A profile that has never touched a filter must have **no** filter state.
    /// Writing the default on open would make *"you have no history"* a durable
    /// fact, and would also hand the next window at this id a state to adopt.
    #[tokio::test]
    async fn opening_the_window_writes_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let wt = AccessLogWindow::window_type();
        let mut view = (wt.create)(1, &pid, &peers);
        // An event that resolves to the value already held is not a change.
        view.handle_action(&event("set_direction_filter", "all"), &peers);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1);
        assert!(
            peers.get_entity(&pid, &path).is_none(),
            "no choice made, so nothing to record"
        );
    }

    /// **AP42** — window ids are reused, so the entity in our slot may be
    /// another window type's. It must not reach these three fields, and it must
    /// not be reported as an answer either (which is what would let the
    /// authoritative re-read be skipped).
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_is_refused() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1);
        // Same *bytes*, foreign *type* — the case a decoder-only guard misses.
        let ours = AccessLogViewState {
            view: AccessView::Capabilities,
            filter: DirectionFilter::Inbound,
            peer_filter: "THEIRS".into(),
        };
        let foreign = entity_entity::Entity::new(
            crate::shell::views::chain_trace::model::STATE_TYPE,
            ours.to_entity().data,
        )
        .expect("foreign entity well-formed");
        peers.seed_write(&pid, path, foreign);

        let mut window = AccessLogWindow::new(1, pid.clone());
        window.model.initialize(&peers);
        assert_eq!(
            window.model.view_state(),
            AccessLogViewState::default(),
            "a foreign window type's entity must not reach this surface"
        );
        assert_eq!(
            window.model.hydrate_durable(&peers).await,
            crate::shell::windowing::window::Hydration::NonePersisted,
            "and it reports `no state of ours` — the weakest claim, not something specific \
             and wrong (AP40)"
        );
    }

    /// The round-trip, including the two enums' unknown-token degradation. A
    /// state written by a build that grows a fourth direction must read as
    /// *show everything*, not as a refusal of the whole entity.
    #[test]
    fn the_codec_round_trips_and_an_unknown_token_degrades_to_the_default() {
        let state = AccessLogViewState {
            view: AccessView::Capabilities,
            filter: DirectionFilter::Local,
            peer_filter: "@system-backend".into(),
        };
        assert_eq!(AccessLogViewState::from_entity(&state.to_entity()), state);

        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (
                entity_ecf::Value::Text("filter".into()),
                entity_ecf::text("sideways"),
            ),
            (
                entity_ecf::Value::Text("peer_filter".into()),
                entity_ecf::text("PEER_K"),
            ),
        ]));
        let decoded = AccessLogViewState::from_entity(
            &entity_entity::Entity::new(STATE_TYPE, data).expect("well-formed"),
        );
        assert_eq!(decoded.filter, DirectionFilter::All, "unknown direction → All");
        assert_eq!(decoded.view, AccessView::Activity, "absent view → Activity");
        assert_eq!(decoded.peer_filter, "PEER_K", "and the field beside it still lands");
    }
}
