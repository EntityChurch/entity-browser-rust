//! The app's writers and attempt records, out of `EntityApp`'s flat field list
//! (`PLAN-2026-11-20-a` P6; the 11-14 review's *"each module's own, or one
//! `Writers`"* group). Every member is a cheap-clone handle, cloned into the
//! spawned tasks that report from background work.
//!
//! `Writers` is also the seam P7 injects the standard and operator handles
//! through.

#[cfg(target_arch = "wasm32")]
use crate::adapters::entity::peers::Peers;

/// The app-tier writers.
#[cfg(target_arch = "wasm32")]
pub(super) struct Writers {
    /// Tree-backed event log writer. Cheap to clone into spawned tasks
    /// that produce log lines from background work.
    pub(super) event_log: crate::adapters::storage::event_log_writer::EventLogWriter,
    /// Tree-backed registry of connected remote peers. Cheap to clone
    /// into spawned tasks (e.g. the connect handler).
    pub(super) connections: crate::adapters::connectivity::connections::ConnectionsWriter,
    /// Tree-backed mirror of the backend-auth observability surface — derived
    /// pending/authorized rows per backend, written by the async remote read
    /// (`Action::RefreshBackendAuth`) so the Peer Connections window can render
    /// them synchronously (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 3`).
    pub(super) backend_auth: crate::adapters::desktop::backend_auth::BackendAuthWriter,
}

#[cfg(target_arch = "wasm32")]
impl Writers {
    pub(super) fn new(peers: &Peers) -> Self {
        let event_log = crate::adapters::storage::event_log_writer::EventLogWriter::new(peers);
        // Sprint #4: route uncaught browser-level errors / unhandled rejections
        // into the in-app Event Log so production failures are visible, not
        // lost to the console. Modest scope — main-thread error/rejection only.
        // Installed before the other two writers exist, as it always was.
        crate::adapters::browser::diagnostics::install_main_thread(event_log.clone());
        Self {
            event_log,
            connections: crate::adapters::connectivity::connections::ConnectionsWriter::new(peers),
            backend_auth: crate::adapters::desktop::backend_auth::BackendAuthWriter::new(peers),
        }
    }
}

/// What the person's last press of each verb did, and the dial transients —
/// app memory the windows read at render, not tree state.
#[cfg(target_arch = "wasm32")]
pub(super) struct Attempts {
    /// App-owned in-memory dial transients (a dial in flight / a dial that gave
    /// up before ever connecting) — the kernel liveness surface deliberately
    /// does not model these (Amendment 12 ruling D: no `connecting` status), so
    /// they live in memory beside the `SystemBackendConnect` control state, not
    /// the tree. Cloned into the render context so the display models project
    /// them (`crate::adapters::connectivity::dial_markers`). The kernel read-model stays authoritative.
    pub(super) dial_markers: crate::adapters::connectivity::dial_markers::DialMarkers,
    /// Outcome of the last manual Connect press (`crate::adapters::runtime::connect_attempt`).
    /// Read at render by the Peer Connections window so that action reports
    /// itself instead of completing in silence.
    pub(super) connect: crate::adapters::runtime::connect_attempt::ConnectAttempt,
    /// Outcome of the last file offered (`crate::adapters::runtime::offer_attempt`). Read at
    /// render by the File Transfer window, and written from BOTH sides: the DOM
    /// picker owns the half before the action exists (choosing a file, reading
    /// its bytes), this owns the half after.
    pub(super) offer: crate::adapters::runtime::offer_attempt::OfferAttempt,
    /// Outcome of the last Pull in File Transfer (`crate::adapters::runtime::pull_attempt`, B-13).
    pub(super) pull: crate::adapters::runtime::pull_attempt::PullAttempt,
}

#[cfg(target_arch = "wasm32")]
impl Attempts {
    pub(super) fn new() -> Self {
        Self {
            dial_markers: crate::adapters::connectivity::dial_markers::DialMarkers::new(),
            connect: crate::adapters::runtime::connect_attempt::ConnectAttempt::new(),
            offer: crate::adapters::runtime::offer_attempt::OfferAttempt::new(),
            pull: crate::adapters::runtime::pull_attempt::PullAttempt::new(),
        }
    }
}
