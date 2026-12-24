//! System Monitor window — what this tab can know about its own load, shown
//! live and labelled with where each figure came from (`DESIGN-2026-09-14-c`).
//!
//! Opening one takes a [`MonitorHold`], which wakes the sampler's hooks; closing
//! the last one drops it and the hooks go back to a single `Cell` read. The
//! window repaints once per second, when the sampler rolls — never per frame —
//! so its own cost is one small rebuild a second, and it lists itself among the
//! windows so that cost is visible.
//!
//! **One thing here is a fact about the profile, and it is the only durable
//! state:** whether *What your browser tells this tab* is expanded
//! ([`MonitorViewState`], B-50). Every figure is live and every other field is
//! a probe cache, a roll counter or a listener — a durable copy of any of those
//! would be a bug. This doc said *"no persisted window state"* until
//! 2026-10-29; the disclosure was the exception nobody had separated out.

pub mod output;

#[cfg(target_arch = "wasm32")]
use std::cell::{Cell, RefCell};
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use entity_entity::Entity;

#[allow(unused_imports)]
use crate::shell::action::Action;
use crate::shell::monitor::sampler::{self, MonitorHold};
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};
use crate::adapters::entity::window_watch::WindowWatch;

pub const TYPE_NAME: &str = "System Monitor"; // i18n-ignore — identity key; display via window.system_monitor

/// Show or hide *What your browser tells this tab*.
pub const ABOUT_EVENT: &str = "monitor_about";

/// Entity type of this window's persisted view-state. Window ids are **reused**
/// across a reload, so another window type's state can sit at this path — the
/// discriminator is what keeps it out ([`crate::shell::windowing::window_hydration`], AP42).
pub const STATE_TYPE: &str = "app/state/system_monitor_view";

/// The one durable choice: is the browser-facts pane expanded.
///
/// Fully persisted, so the hydration is an *assign*. Listed in B-50 "so the set
/// is complete" and it is the smallest member of it — which is the reason to
/// have done it rather than a reason to skip it: an enumeration with a
/// *"except the trivial one"* hole is an enumeration nobody can check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MonitorViewState {
    pub about_open: bool,
}

impl MonitorViewState {
    pub fn from_entity(entity: &Entity) -> Self {
        if entity.entity_type != STATE_TYPE {
            return Self::default();
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::default(),
        };
        let mut out = Self::default();
        if let Some(map) = value.as_map() {
            for (k, v) in map {
                if k.as_text() == Some("about_open") {
                    out.about_open = v.as_bool().unwrap_or(false);
                }
            }
        }
        out
    }

    pub fn to_entity(self) -> Entity {
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![(
            entity_ecf::Value::Text("about_open".into()),
            entity_ecf::bool_val(self.about_open),
        )]));
        Entity::new(STATE_TYPE, data).unwrap()
    }
}

/// How often the browser probes (memory, storage) are re-read. Storage
/// estimates are async and slow to change; memory figures are rounded anyway.
#[cfg(target_arch = "wasm32")]
const PROBE_EVERY_MS: f64 = 5_000.0;

pub struct SystemMonitorWindow {
    window_id: WindowId,
    peer_id: String,
    watch: WindowWatch,
    _hold: MonitorHold,
    /// A button toggle rather than a `<details>`: the pane rebuilds every
    /// second, and a `<details>` would snap shut on each rebuild. **Durable**
    /// since 2026-10-29 (B-50); rendered from this cell, recorded in the tree.
    state: Arc<Mutex<MonitorViewState>>,
    /// Did [`Self::initialize`]'s synchronous read actually answer? (AP41)
    hydrated: Arc<AtomicBool>,
    #[cfg(target_arch = "wasm32")]
    probes: Rc<RefCell<output::Probes>>,
    #[cfg(target_arch = "wasm32")]
    last_probe_ms: Cell<f64>,
    #[cfg(target_arch = "wasm32")]
    seen_rolls: Cell<u64>,
    #[cfg(target_arch = "wasm32")]
    pressure: Rc<RefCell<Option<String>>>,
    #[cfg(target_arch = "wasm32")]
    _pressure_watch: Option<crate::shell::monitor::probe::PressureWatch>,
}

impl SystemMonitorWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let watch = WindowWatch::new();
        #[cfg(target_arch = "wasm32")]
        let pressure = Rc::new(RefCell::new(None));
        #[cfg(target_arch = "wasm32")]
        let pressure_watch = crate::shell::monitor::probe::watch_pressure(pressure.clone(), watch.flag());
        Self {
            window_id,
            peer_id,
            _hold: sampler::hold(),
            state: Arc::new(Mutex::new(MonitorViewState::default())),
            hydrated: Arc::new(AtomicBool::new(false)),
            #[cfg(target_arch = "wasm32")]
            probes: Rc::new(RefCell::new(output::Probes {
                facts: Some(crate::shell::monitor::probe::engine_facts()),
                ..Default::default()
            })),
            #[cfg(target_arch = "wasm32")]
            last_probe_ms: Cell::new(f64::NEG_INFINITY),
            #[cfg(target_arch = "wasm32")]
            seen_rolls: Cell::new(0),
            #[cfg(target_arch = "wasm32")]
            pressure,
            #[cfg(target_arch = "wasm32")]
            _pressure_watch: pressure_watch,
            watch,
        }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: TYPE_NAME,
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = SystemMonitorWindow::new(id, peer_id.to_string());
                // The cold read; `hydrate_durable` is the authoritative
                // correction. No subscription on the state path: this window is
                // its only writer and renders the toggle from memory.
                window.initialize(pm);
                Box::new(window)
            },
        }
    }

    /// This window's view-state path.
    fn state_path(&self) -> String {
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// The cold synchronous read. Authoritative on Direct, empty on Worker and
    /// racy on Direct-IDB — [`Self::hydration_job`] is the correction (AP41).
    fn initialize(&mut self, peers: &Peers) {
        let persisted = peers
            .get_entity(&self.peer_id, &self.state_path())
            .filter(|e| e.entity_type == STATE_TYPE)
            .map(|e| MonitorViewState::from_entity(&e));
        self.hydrated.store(persisted.is_some(), Ordering::SeqCst);
        if let Some(state) = persisted {
            *self.state.lock().unwrap() = state;
        }
    }

    /// AP41's correction, through the shared machinery. **Assign** — the one
    /// field is fully persisted and is the only thing the user can change.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = crate::shell::windowing::window::Hydration> + 'static> {
        let adopt = self.state.clone();
        let witness = self.state.clone();
        crate::shell::windowing::window_hydration::durable_hydration_job(
            peers,
            &self.peer_id,
            self.state_path(),
            STATE_TYPE,
            self.hydrated.clone(),
            move || witness.lock().unwrap().to_entity().data,
            {
                let s = self.state.clone();
                move || s.lock().unwrap().to_entity()
            },
            move |e| *adopt.lock().unwrap() = MonitorViewState::from_entity(e),
        )
    }

    #[cfg(test)]
    async fn hydrate_durable_for_test(&self, peers: &Peers) -> crate::shell::windowing::window::Hydration {
        match self.hydration_job(peers) {
            Some(job) => job.await,
            None => crate::shell::windowing::window::Hydration::AlreadyResolved,
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn refresh_probes(&self) {
        let now = js_sys::Date::now();
        if now - self.last_probe_ms.get() < PROBE_EVERY_MS {
            return;
        }
        self.last_probe_ms.set(now);
        {
            let mut p = self.probes.borrow_mut();
            p.wasm_memory = crate::shell::monitor::probe::wasm_memory_bytes();
            p.wasm_in_use = Some(crate::shell::monitor::alloc::in_use_bytes() as f64);
            p.wasm_peak_in_use = Some(crate::shell::monitor::alloc::peak_in_use_bytes() as f64);
            p.wasm_ceiling = Some(crate::shell::monitor::alloc::MAX_MEMORY_BYTES as f64);
            p.save = crate::shell::monitor::save::last_save_health();
            p.worker_memory = crate::shell::monitor::save::last_worker_memory();
            p.js_heap = crate::shell::monitor::probe::js_heap();
        }
        let probes = self.probes.clone();
        let dirty = self.watch.flag();
        wasm_bindgen_futures::spawn_local(async move {
            let answer = crate::shell::views::storage::fetch_origin_estimate().await.map(|est| output::StorageFigures {
                usage: est.usage_bytes,
                quota: est.quota_bytes,
                persisted: est.persisted,
            });
            probes.borrow_mut().storage = Some(answer);
            dirty.mark();
        });
    }
}

impl WindowView for SystemMonitorWindow {
    fn title(&self) -> String {
        crate::i18n::window_title(TYPE_NAME)
    }

    fn type_name(&self) -> &'static str {
        TYPE_NAME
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
    /// Assign — `MonitorViewState` is fully persisted.
    fn hydrate_durable(&self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        crate::shell::windowing::window_hydration::spawn_hydration(self.hydration_job(_peers));
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        if let Action::WindowEvent { event, .. } = action {
            if event == ABOUT_EVENT {
                let mut state = self.state.lock().unwrap();
                state.about_open = !state.about_open;
                let entity = state.to_entity();
                drop(state);
                // ⛔ Held while the hydration read is out (`B-193` R8).
                if !crate::shell::windowing::window_hydration::held(&self.state_path()) {
                    peers.dispatch_write(&self.peer_id, self.state_path(), entity);
                }
            }
        }
        self.watch.mark_dirty();
    }

    /// Every frame: roll the sampler when a second has passed, and repaint only
    /// when the history moved. The sampler is shared, so with two monitors open
    /// the first to tick rolls it — each repaints on `rolls` changing, not on
    /// its own roll.
    fn tick(&mut self, _peers: &Peers) {
        #[cfg(target_arch = "wasm32")]
        {
            sampler::roll(js_sys::Date::now());
            let rolls = sampler::rolls();
            if rolls != self.seen_rolls.get() {
                self.seen_rolls.set(rolls);
                let unsaved = crate::shell::monitor::save::last_save_health().map(|h| h.pending_bytes as f64).unwrap_or(0.0);
                sampler::note_memory(crate::shell::monitor::alloc::in_use_bytes() as f64, unsaved);
                self.refresh_probes();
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
    fn render_dom(&self, container: &web_sys::Element, _peers: &Peers, ctx: &crate::shell::dom::DomCtx) {
        let mut probes = self.probes.borrow().clone();
        probes.pressure = self.pressure.borrow().clone();
        let out = output::MonitorOutput {
            history: sampler::history(),
            probes,
            own_window: ctx.window_id,
            about_open: self.state.lock().unwrap().about_open,
        };
        crate::shell::dom::system_monitor::render(container, &out, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toggle() -> Action {
        Action::WindowEvent { window_id: 1, event: ABOUT_EVENT.into(), value: String::new() }
    }

    #[test]
    fn a_monitor_holds_the_sampler_open_for_exactly_its_lifetime() {
        assert!(!sampler::active());
        let w = SystemMonitorWindow::new(1, "p".into());
        assert!(sampler::active());
        assert_eq!(w.type_name(), "System Monitor");
        drop(w);
        assert!(!sampler::active(), "closing the monitor must put the hooks back to sleep");
    }

    /// **B-50.** The disclosure comes back on the window that reopens at the
    /// same id, and closing it again is recorded too — a toggle that only
    /// persists one of its two states is a toggle that cannot be put back.
    #[tokio::test]
    async fn the_disclosure_survives_a_reopen_in_both_directions() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        let mut w = SystemMonitorWindow::new(1, pid.clone());
        w.handle_action(&toggle(), &peers);
        assert!(w.state.lock().unwrap().about_open);
        drop(w);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        let mut reopened = SystemMonitorWindow::new(1, pid.clone());
        reopened.initialize(&peers);
        assert!(reopened.state.lock().unwrap().about_open, "open stays open");

        reopened.handle_action(&toggle(), &peers);
        drop(reopened);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let mut again = SystemMonitorWindow::new(1, pid.clone());
        again.initialize(&peers);
        assert!(!again.state.lock().unwrap().about_open, "and closed stays closed");
    }

    /// **AP42** — the entity in a reused slot may be another window type's.
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_is_refused() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let foreign = entity_entity::Entity::new(
            crate::shell::views::chain_trace::model::STATE_TYPE,
            MonitorViewState { about_open: true }.to_entity().data,
        )
        .expect("foreign entity well-formed");
        peers.seed_write(
            &pid,
            crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1),
            foreign,
        );

        let mut w = SystemMonitorWindow::new(1, pid.clone());
        w.initialize(&peers);
        assert!(!w.state.lock().unwrap().about_open, "not ours, so not adopted");
        assert_eq!(
            w.hydrate_durable_for_test(&peers).await,
            crate::shell::windowing::window::Hydration::NonePersisted,
        );
    }

    #[test]
    fn the_codec_round_trips_both_states() {
        for state in [MonitorViewState { about_open: true }, MonitorViewState { about_open: false }] {
            assert_eq!(MonitorViewState::from_entity(&state.to_entity()), state);
        }
    }
}
