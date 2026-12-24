//! In-memory outcome of the **last manual connect** — the app-owned "I pressed
//! Connect and here is what happened" fact, so that action can never again
//! complete in silence.
//!
//! Why this exists: `Action::ConnectPeer`'s result used to reach the user only
//! as a line in the *Event Log window* (`handle_connect_peer` logs, and on
//! failure `tracing::error!`s). The Peer Connections window itself had no
//! outcome surface at all — so pressing Connect cleared the address box and
//! showed nothing, whether the dial failed **or succeeded**. A success against
//! the system backend was the worst case: the row it produces is filtered out
//! of Known devices as infrastructure, so a connect that fully worked was
//! indistinguishable from one that did nothing. Silence is the enemy (D13).
//!
//! Why in-memory and not a tree entity — the same reasoning as
//! [`crate::adapters::connectivity::dial_markers`], which this deliberately mirrors: this is the local
//! runtime's own **action-in-progress / action-just-finished**, tied to one
//! button press, meaningless across a reload. A tree store would strand a
//! `Dialing` row forever when a reload lands mid-dial, and would grow the
//! parallel-liveness mirror AP12/D8 forbid.
//!
//! **Keyed by address, not peer id** — that is the whole point. A manual connect
//! begins with an address typed by a human and does not learn the remote's
//! peer id until the handshake succeeds, so the failure case has no peer id to
//! key on. [`crate::adapters::connectivity::dial_markers`] keys by `remote_pid` and therefore cannot
//! represent "the thing you typed didn't resolve to anyone."
//!
//! **Not liveness.** Nothing here feeds `conn_display`; the kernel
//! `system/peer/status` read-model stays the single authority on whether a peer
//! is connected. This reports on *the button press*, which is a different fact:
//! a connect can succeed while the peer drops a second later, and the two
//! surfaces should disagree in exactly that way.

use std::sync::{Arc, Mutex};

/// What became of the last manual connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectOutcome {
    /// Dial in flight — no handshake yet.
    Dialing,
    /// The dial failed. Carries the reason as reported by the connect future,
    /// so the user sees *why*, not just "failed".
    Failed(String),
    /// Handshake completed. Carries the resolved remote display name so the
    /// success names who answered — an address can resolve to a peer whose row
    /// is then filtered from Known devices (the system backend), and this is
    /// the surface that keeps that case honest.
    Connected(String),
    /// A **Reconnect** reached the address, and a different peer answered.
    ///
    /// The row the person pressed is a peer, and that peer is not at this
    /// address any more (a re-keyed or wiped desktop, another program on the
    /// port). Said, never acted on: the row stays, offline, for the person to
    /// Forget. Deleting it was the operator's *"the row disappears on one
    /// click"* (11-30 (f)).
    SomeoneElse { expected: String, answered: String },
}

/// Which remembered peers a dial to `addr` evicts first, and which it drops
/// once `answered` is known.
///
/// `expect` is the row a **Reconnect** was pressed on; a typed **Connect** has
/// none. The two are different intents and the plan says so:
///
/// - **Reconnect** means *this peer, again*. It evicts that peer's pooled
///   connection and nothing else (evicting every peer at the address also tore
///   down a live desktop connection), and it **never removes a row**: a row is
///   a peer, and a different answer is a different peer, reported as
///   [`ConnectOutcome::SomeoneElse`].
/// - **Connect** means *whoever is at this address*. It evicts every peer
///   remembered there and drops the ones that did not answer, so a re-keyed
///   backend replaces its dead rows instead of piling them up.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(target_arch = "wasm32", test))] // the dial is wasm-only; its tests are native
pub struct DialPlan {
    pub evict: Vec<String>,
    same_addr: Vec<String>,
    expect: Option<String>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl DialPlan {
    pub fn new(expect: Option<&str>, same_addr: Vec<String>) -> Self {
        let evict = match expect {
            Some(e) => vec![e.to_string()],
            None => same_addr.clone(),
        };
        Self { evict, same_addr, expect: expect.map(str::to_string) }
    }

    /// The rows to drop now that `answered` answered.
    pub fn prune(&self, answered: &str) -> Vec<String> {
        if self.expect.is_some() {
            return Vec::new();
        }
        self.same_addr.iter().filter(|p| p.as_str() != answered).cloned().collect()
    }

    /// The outcome to show once `answered` answered.
    pub fn outcome(&self, answered: &str) -> ConnectOutcome {
        match &self.expect {
            Some(e) if e != answered => {
                ConnectOutcome::SomeoneElse { expected: e.clone(), answered: answered.to_string() }
            }
            _ => ConnectOutcome::Connected(answered.to_string()),
        }
    }
}

/// Cheap-to-clone handle to the app's single last-manual-connect slot. Cloned
/// into the render context ([`crate::shell::dom::util::DomCtx`]) so the Peer
/// Connections model can read it at render — one owner, no per-window copy.
///
/// Only the most recent attempt is kept: there is one address box, so an older
/// attempt's outcome is never the one the user is waiting on.
#[derive(Clone, Default)]
pub struct ConnectAttempt {
    inner: Arc<Mutex<Option<Slot>>>,
    /// Which window pressed (`B-262`).
    pub owner: super::press_owner::PressOwner,
}

/// The one attempt kept, and what a row needs to say it where it was pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    addr: String,
    outcome: ConnectOutcome,
    /// The peer a **Reconnect** was pressed on (`Action::ConnectPeer`'s
    /// `expect`); `None` for a typed Connect.
    row: Option<String>,
    /// Wall-clock ms when the outcome last changed.
    at_ms: u64,
}

/// [`ConnectAttempt::view`]: the last attempt as a surface shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptView {
    pub addr: String,
    pub outcome: ConnectOutcome,
    /// Pressed as *Reconnect* on this peer's row — said on that row (S10), not
    /// in the Connect card three groups away.
    pub row: Option<String>,
    pub at_ms: u64,
}

impl ConnectAttempt {
    pub fn new() -> Self {
        Self::default()
    }

    /// A dial to `addr` is in flight — pressed on `row`'s *Reconnect*, or typed
    /// when `None`.
    pub fn set_dialing(&self, addr: &str, row: Option<&str>) {
        self.owner.start();
        if let Ok(mut slot) = self.inner.lock() {
            *slot = Some(Slot { addr: addr.to_string(), outcome: ConnectOutcome::Dialing, row: row.map(str::to_string), at_ms: now_ms() });
        }
    }

    /// The dial to `addr` failed with `reason` — the message the connect future
    /// produced, passed through verbatim rather than flattened to "failed".
    pub fn set_failed(&self, addr: &str, reason: &str) {
        self.set(addr, ConnectOutcome::Failed(reason.to_string()));
    }

    /// The dial to `addr` handshook with `remote` (a display name or peer id).
    #[cfg(test)] // the dial sets a planned outcome (`set_outcome`)
    pub fn set_connected(&self, addr: &str, remote: &str) {
        self.set(addr, ConnectOutcome::Connected(remote.to_string()));
    }

    #[cfg(target_arch = "wasm32")] // the dial is wasm-only
    pub fn set_outcome(&self, addr: &str, outcome: ConnectOutcome) {
        self.set(addr, outcome);
    }

    /// Keeps the row the dial was pressed on when it is the same dial's outcome.
    fn set(&self, addr: &str, outcome: ConnectOutcome) {
        if let Ok(mut slot) = self.inner.lock() {
            let row = slot.as_ref().filter(|s| s.addr == addr).and_then(|s| s.row.clone());
            *slot = Some(Slot { addr: addr.to_string(), outcome, row, at_ms: now_ms() });
        }
    }

    /// Drop the outcome — the user dismissed it or started somewhere new.
    #[cfg_attr(not(test), allow(dead_code))] // no surface dismisses an outcome yet; its test does
    pub fn clear(&self) {
        self.owner.clear();
        if let Ok(mut slot) = self.inner.lock() {
            *slot = None;
        }
    }

    /// The last attempt's address + outcome, `None` when nothing has been
    /// attempted this session. Tolerant read: a poisoned lock reads as `None`
    /// rather than panicking in the render path.
    pub fn read(&self) -> Option<(String, ConnectOutcome)> {
        self.view().map(|v| (v.addr, v.outcome))
    }

    /// The last attempt with where it was pressed and when it last moved.
    pub fn view(&self) -> Option<AttemptView> {
        let slot = self.inner.lock().ok()?.clone()?;
        Some(AttemptView { addr: slot.addr, outcome: slot.outcome, row: slot.row, at_ms: slot.at_ms })
    }
}

fn now_ms() -> u64 {
    crate::adapters::connectivity::transport_profiles::now_epoch_ms().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The operator's *"the row disappears on one click"* (11-30 (f)): a
    /// Reconnect on an old desktop identity reached the address, the current
    /// desktop answered, and the pressed row was deleted. **Reconnect removes
    /// nothing, evicts only the peer pressed, and says who answered.**
    #[test]
    fn reconnect_never_removes_the_row_it_was_pressed_on() {
        let at_addr = vec!["old-desktop".to_string(), "desktop-now".to_string()];
        let plan = DialPlan::new(Some("old-desktop"), at_addr);
        assert_eq!(plan.evict, vec!["old-desktop".to_string()], "the live desktop is not torn down");
        assert!(plan.prune("desktop-now").is_empty(), "the pressed row stays");
        assert_eq!(
            plan.outcome("desktop-now"),
            ConnectOutcome::SomeoneElse { expected: "old-desktop".into(), answered: "desktop-now".into() }
        );
        assert_eq!(plan.outcome("old-desktop"), ConnectOutcome::Connected("old-desktop".into()));
    }

    /// A typed Connect is *whoever is at this address*: dead identities there
    /// are replaced, not piled up (the "four dead peers" bug).
    #[test]
    fn a_typed_connect_replaces_the_dead_identities_at_its_address() {
        let at_addr = vec!["dead-1".to_string(), "dead-2".to_string(), "live".to_string()];
        let plan = DialPlan::new(None, at_addr.clone());
        assert_eq!(plan.evict, at_addr);
        assert_eq!(plan.prune("live"), vec!["dead-1".to_string(), "dead-2".to_string()]);
        assert_eq!(plan.outcome("live"), ConnectOutcome::Connected("live".into()));
    }

    #[test]
    fn nothing_attempted_reads_none() {
        assert_eq!(ConnectAttempt::new().read(), None);
    }

    #[test]
    fn a_failure_carries_its_reason_not_just_a_flag() {
        // The reason is the entire value of this surface — a bare "failed"
        // would leave the user exactly as stuck as the silence did.
        let a = ConnectAttempt::new();
        a.set_failed("ws://10.0.0.9:4041", "connection refused");
        assert_eq!(
            a.read(),
            Some((
                "ws://10.0.0.9:4041".to_string(),
                ConnectOutcome::Failed("connection refused".to_string())
            ))
        );
    }

    #[test]
    fn success_names_who_answered() {
        // Load-bearing for the system-backend case: the address resolves to a
        // peer whose Known-devices row is filtered out as infrastructure, so
        // this string is the ONLY thing that reports the connect worked.
        let a = ConnectAttempt::new();
        a.set_connected("ws://192.168.68.55:4041", "system-backend");
        assert_eq!(
            a.read(),
            Some((
                "ws://192.168.68.55:4041".to_string(),
                ConnectOutcome::Connected("system-backend".to_string())
            ))
        );
    }

    #[test]
    fn the_latest_attempt_replaces_the_previous_one() {
        // One address box ⇒ one live outcome. A stale success sitting under a
        // fresh failing dial would be worse than no surface at all.
        let a = ConnectAttempt::new();
        a.set_connected("ws://a:4041", "peer-a");
        a.set_dialing("ws://b:4041", None);
        assert_eq!(
            a.read(),
            Some(("ws://b:4041".to_string(), ConnectOutcome::Dialing))
        );
    }

    /// S10: a Reconnect's outcome knows the row it was pressed on, through to
    /// its result, so the row can say it.
    #[test]
    fn a_reconnect_outcome_keeps_the_row_it_was_pressed_on() {
        let a = ConnectAttempt::new();
        a.set_dialing("ws://desk:4041", Some("desk-peer"));
        a.set_failed("ws://desk:4041", "refused");
        let v = a.view().expect("an attempt");
        assert_eq!(v.row.as_deref(), Some("desk-peer"));
        assert_eq!(v.outcome, ConnectOutcome::Failed("refused".into()));
        a.set_dialing("ws://other:4041", None);
        assert_eq!(a.view().and_then(|v| v.row), None, "a typed Connect is nobody's row");
    }

    #[test]
    fn clones_share_one_slot() {
        // The handle is cloned into the render context; a clone must observe
        // writes made through the original.
        let a = ConnectAttempt::new();
        let b = a.clone();
        a.set_dialing("ws://x:4041", None);
        assert_eq!(b.read(), Some(("ws://x:4041".to_string(), ConnectOutcome::Dialing)));
        a.clear();
        assert_eq!(b.read(), None);
    }
}
