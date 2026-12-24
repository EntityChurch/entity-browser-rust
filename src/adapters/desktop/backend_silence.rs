//! **The desktop window says so when its backend stops answering** (`B-223`'s
//! surface half, `D27`).
//!
//! The 11-28 hand run sat 50 minutes with every read to B queued and nothing on
//! screen. Both of the causes behind it are fixed (`B-233`, `K-73`), but the
//! window still said nothing when its reads failed: *"Reconnecting…"*, inside
//! System Overview or Connections only, with no time and no end. The facts
//! already exist, so this composes them and writes none:
//!
//! - **The kernel's liveness record for B, from the system peer** — the
//!   S→B link `maintain-peer` keeps (`system/peer/status`, Amendment 12): a
//!   `suspect` or `disconnected` carries `failing_since`, the start of the
//!   failure episode, carried across demotions.
//! - **The boot drain's dial marker**, for a B that never answered at all: the
//!   kernel writes no status before a handshake, so *"gave up before ever
//!   connecting"* is the drain's in-memory fact (`dial_markers`). It has no
//!   time of its own, and this page has been waiting since it started.
//!
//! **Not a blip:** a keepalive miss that recovers in seconds stays the calm
//! *"Reconnecting…"* chip (§4c); the banner rises once the silence has lasted
//! [`SILENT_FOR_MS`]. A `connected` from before a reload reads `suspect` here
//! too (`peer_liveness::demote_if_from_before`), and is not a silence: it is a
//! row the kernel has not rewritten yet.
//!
//! ⛔ **This holds its own subscription** to the system peer's status prefix:
//! on the Worker arm the synchronous read answers only for a subscribed prefix,
//! and the windows that subscribe it are the ones a person has not opened.

use crate::adapters::connectivity::peer_liveness::{self, DialHint, LiveStatus};
use crate::adapters::entity::peers::Peers;

/// How long B must have been silent before the banner says so.
pub const SILENT_FOR_MS: u64 = 15_000;

/// How often the read runs: the frame loop calls every frame, and the banner's
/// time is to the minute.
const CHECK_MS: f64 = 1_000.0;

/// The banner's element id.
pub const BANNER_ID: &str = "backend-silent-banner";

/// **Since when B has not answered**, or `None` while it answers (or has been
/// silent for less than [`SILENT_FOR_MS`]). Pure in everything but the tree
/// read, so each rule above is testable without a page.
///
/// `dial` is the boot drain's marker for B; `page_started_ms` is when this page
/// began waiting; `now_ms` is the clock.
pub fn silent_since(
    peers: &Peers,
    system_pid: &str,
    backend_pid: &str,
    dial: DialHint,
    page_started_ms: u64,
    now_ms: u64,
) -> Option<u64> {
    let row = peer_liveness::read_peer_liveness(peers, system_pid)
        .into_iter()
        .find(|r| r.remote_pid == backend_pid);
    let since = match row {
        Some(r) => match r.status {
            LiveStatus::Connected => None,
            LiveStatus::Suspect if r.reason.as_deref() == Some(peer_liveness::REASON_FROM_BEFORE_RELOAD) => None,
            LiveStatus::Suspect | LiveStatus::Disconnected => {
                Some(r.failing_since.or(r.last_seen).unwrap_or(page_started_ms))
            }
            LiveStatus::Unknown => never_answered(dial, page_started_ms),
        },
        None => never_answered(dial, page_started_ms),
    }?;
    (now_ms.saturating_sub(since) >= SILENT_FOR_MS).then_some(since)
}

/// No status for B: silent only if the drain gave up dialling it.
fn never_answered(dial: DialHint, page_started_ms: u64) -> Option<u64> {
    (dial == DialHint::Failed).then_some(page_started_ms)
}

/// The app-lifetime watcher: the subscription the read needs, and what the
/// banner last said.
pub struct BackendSilence {
    system_pid: String,
    /// ⛔ D27 — held for its subscription, never read. See the module note.
    _watch: crate::adapters::entity::window_watch::WindowWatch,
    /// The `since` last drawn, so an unchanged fact is no DOM write per frame.
    shown: Option<Option<u64>>,
    /// Epoch ms of the last read ([`CHECK_MS`]).
    last_check_ms: f64,
    /// The Retry button's closure, owned (`top_banner`).
    #[cfg(target_arch = "wasm32")]
    retry_closure: Option<wasm_bindgen::closure::Closure<dyn FnMut()>>,
}

impl BackendSilence {
    /// Subscribe the system peer's liveness prefix, where its view of B lives.
    pub fn new(peers: &Peers) -> Self {
        let system_pid = peers.system_peer_id().to_string();
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        peers.watch_prefix(&mut watch, &system_pid, peer_liveness::peer_status_prefix(&system_pid));
        Self {
            system_pid,
            _watch: watch,
            shown: None,
            last_check_ms: 0.0,
            #[cfg(target_arch = "wasm32")]
            retry_closure: None,
        }
    }

    /// The prefix this watcher subscribes — the one [`silent_since`] reads.
    #[cfg(test)]
    fn watched_prefix(&self) -> String {
        peer_liveness::peer_status_prefix(&self.system_pid)
    }

    /// Draw, update or remove the banner. Called every frame; a DOM write
    /// happens only when the answer changed. `backend_pid` is `None` off the
    /// desktop, and then nothing is ever shown. `when` renders the time in the
    /// person's locale; `on_retry` is the shell's (this module knows no drain).
    #[cfg(target_arch = "wasm32")]
    pub fn show_banner(
        &mut self,
        peers: &Peers,
        backend_pid: Option<&str>,
        dial: DialHint,
        when: fn(u64) -> String,
        on_retry: std::rc::Rc<dyn Fn()>,
    ) {
        use crate::adapters::desktop::top_banner;
        let now = js_sys::Date::now();
        if now - self.last_check_ms < CHECK_MS {
            return;
        }
        self.last_check_ms = now;
        let since = backend_pid.and_then(|b| {
            silent_since(
                peers,
                &self.system_pid,
                b,
                dial,
                peer_liveness::page_started_ms() as u64,
                now as u64,
            )
        });
        if self.shown == Some(since) {
            return;
        }
        self.shown = Some(since);
        self.retry_closure = match since {
            None => {
                top_banner::remove(BANNER_ID);
                None
            }
            Some(at) => top_banner::show(
                &top_banner::TopBanner {
                    id: BANNER_ID,
                    field: "backend-silent-banner",
                    data: &[("data-since", at.to_string())],
                    title: &crate::i18n::t("notice.backend_silent_label", &[]),
                    text: &crate::i18n::t("backendsilent.since", &[("time", &when(at))]),
                    button_label: &crate::i18n::t("backendsilent.retry", &[]),
                    button_field: "backend-silent-retry",
                },
                on_retry,
            ),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_peer::peer_status::{PeerStatusData, PEER_STATUS_CONNECTED, PEER_STATUS_DISCONNECTED, PEER_STATUS_SUSPECT};

    const B: &str = "2KBackendPeer";
    const PAGE: u64 = 1_000_000;

    /// Seed the system peer's status row for B, as the kernel writes it.
    fn status(peers: &Peers, sys: &str, state: &str, reason: Option<&str>, failing_since: Option<u64>) {
        let mut d = PeerStatusData::bare(B, state);
        d.reason = reason.map(String::from);
        d.failing_since = failing_since;
        let path = format!("{}{}", peer_liveness::peer_status_prefix(sys), "b0");
        peers.seed_write(sys, path, d.to_entity());
    }

    /// ⭐⭐ **Each rule in the module note, as one case.**
    #[tokio::test]
    async fn the_banner_says_since_when_b_has_not_answered_and_only_then() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let at = |now| silent_since(&peers, &sys, B, DialHint::None, PAGE, now);

        // Nothing known, nothing dialled: nothing to say.
        assert_eq!(at(PAGE + 60_000), None, "silence was invented with no status and no failed dial");
        // …but a boot drain that gave up has been waiting since the page began.
        assert_eq!(
            silent_since(&peers, &sys, B, DialHint::Failed, PAGE, PAGE + 60_000),
            Some(PAGE),
            "a B that never answered said nothing"
        );

        status(&peers, &sys, PEER_STATUS_CONNECTED, None, None);
        assert_eq!(at(PAGE + 60_000), None, "a connected B was called silent");
        // The kernel's own status wins over a stale dial marker.
        assert_eq!(silent_since(&peers, &sys, B, DialHint::Failed, PAGE, PAGE + 60_000), None);

        status(&peers, &sys, PEER_STATUS_SUSPECT, Some("keepalive-miss"), Some(PAGE + 10_000));
        assert_eq!(at(PAGE + 20_000), None, "a 10 s blip raised the banner");
        assert_eq!(at(PAGE + 10_000 + SILENT_FOR_MS), Some(PAGE + 10_000), "the time is the episode's start");

        status(&peers, &sys, PEER_STATUS_DISCONNECTED, Some("retry-exhausted"), Some(PAGE + 10_000));
        assert_eq!(at(PAGE + 600_000), Some(PAGE + 10_000), "a disconnected B said nothing");

        status(&peers, &sys, PEER_STATUS_CONNECTED, None, None);
        assert_eq!(at(PAGE + 600_000), None, "the banner outlived the reconnect");
    }

    /// ⛔ **D27, on the construction:** the watcher subscribes the prefix its
    /// read lists, on the SYSTEM peer (the S→B link's vantage).
    #[tokio::test]
    async fn the_watcher_subscribes_the_prefix_its_read_lists() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let w = BackendSilence::new(&peers);
        assert_eq!(w.watched_prefix(), peer_liveness::peer_status_prefix(&sys));
    }
}
