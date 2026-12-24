//! ⭐ **The second producer: a peer connected, a peer disconnected** (toolset model §6a's connections row, §6c).
//!
//! The operator, 12-18 (h): *"make sure the user knows if [something]'s going on, trying to connect … maybe you
//! care if a peer disconnects … that would be more verbose, but maybe some people want to know … expose the right
//! granularity."* So two kinds, each the person's to deliver (`records::KINDS`): **connected** is listed by default
//! (news, never on the bell), **disconnected** is off by default (the verbose one, opted into in Settings).
//!
//! **What it reads:** the kernel's liveness records (`system/peer/status/…`, every local vantage, merged —
//! `peer_liveness::read_peer_liveness_all`), the same read Peer Connections makes. One record per peer and kind,
//! keyed by the peer id.
//!
//! ⭐ **The first producer that RETRACTS** (§6 item 6): *Ana connected* stops being true when Ana drops, and *Ana
//! disconnected* when she is back — so each transition retracts the other kind's record. The history holds what is
//! true of each peer now, not a log of every blip (the developer Event Log is that).
//!
//! **What is not news** ([`transition`]): a *reconnecting* blip in either direction, a peer whose row was already
//! there at the first look (§6 item 2), and a `connected` written before this producer started — after a reload, a
//! desktop's connections are still up, and the first read at boot can answer empty before the store is readable,
//! so a row's own `connected_at` is the evidence, never its first appearance.

use std::collections::{BTreeMap, HashSet};

use super::{Opens, Producer, Raise, Scan};
use crate::adapters::connectivity::peer_liveness::{self, LiveStatus, PeerLiveness};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::window_watch::WindowWatch;
use crate::base::notice_record::{self as rec, KIND_PEER_CONNECTED, KIND_PEER_DISCONNECTED};

/// What one peer's change of liveness tells the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Connected,
    Disconnected,
}

/// ⭐ **Is this news?** `before` is the status at the last look (`None`: the peer had no row then); `row` is now;
/// `started_ms` is when this producer first looked.
pub fn transition(before: Option<LiveStatus>, row: &PeerLiveness, started_ms: u64) -> Option<Change> {
    match row.status {
        LiveStatus::Connected => {
            let was_down = matches!(before, Some(LiveStatus::Disconnected));
            // A row new since the first look is a connection only if it was MADE since — `connected_at` is the
            // evidence (a row with none is an older writer's, and counts only after a drop we saw).
            let is_fresh =
                matches!(before, None | Some(LiveStatus::Unknown)) && row.connected_at.is_some_and(|at| at >= started_ms);
            (was_down || is_fresh).then_some(Change::Connected)
        }
        // Only a drop from a connection we saw: a reconnecting blip that ends is the kernel's to say.
        LiveStatus::Disconnected => {
            matches!(before, Some(LiveStatus::Connected | LiveStatus::Suspect)).then_some(Change::Disconnected)
        }
        LiveStatus::Suspect | LiveStatus::Unknown => None,
    }
}

#[derive(Default)]
pub struct Connections {
    /// Each remote's status at the last look. `None` until the first look, which only records (§6 item 2).
    last: Option<BTreeMap<String, LiveStatus>>,
    /// When the first look was, ms since the epoch.
    started_ms: u64,
    /// Vantages already subscribed — a peer created after boot is subscribed at the next look.
    watched: HashSet<String>,
}

impl Connections {
    fn watch_vantages(&mut self, peers: &Peers, watch: &mut WindowWatch) {
        for vantage in peers.peer_ids() {
            if self.watched.insert(vantage.clone()) {
                peers.watch_prefix(watch, &vantage, peer_liveness::peer_status_prefix(&vantage));
            }
        }
    }
}

impl Producer for Connections {
    fn name(&self) -> &'static str {
        "connections" // i18n-ignore — log name
    }

    fn start(&mut self, peers: &Peers, _system: &str, watch: &mut WindowWatch) {
        self.watch_vantages(peers, watch);
    }

    fn scan(&mut self, cx: &mut Scan<'_>) {
        self.watch_vantages(cx.peers, cx.watch);
        let local: HashSet<String> = cx.peers.peer_ids().into_iter().collect();
        let rows: Vec<PeerLiveness> = peer_liveness::read_peer_liveness_all(cx.peers)
            .into_iter()
            .filter(|r| !local.contains(&r.remote_pid) && rec::segment_ok(&r.remote_pid))
            .collect();
        let now: BTreeMap<String, LiveStatus> = rows.iter().map(|r| (r.remote_pid.clone(), r.status)).collect();
        let Some(before) = self.last.replace(now) else {
            self.started_ms = crate::base::clock::now_ms() as u64;
            return;
        };
        let seen = cx.on_screen.showing(crate::shell::views::peer_connections::TYPE_NAME);
        for row in &rows {
            let Some(change) = transition(before.get(&row.remote_pid).copied(), row, self.started_ms) else {
                continue;
            };
            let who = crate::shell::views::display_name(cx.peers, &row.remote_pid);
            let (kind, other, title, body) = match change {
                Change::Connected => (
                    KIND_PEER_CONNECTED,
                    KIND_PEER_DISCONNECTED,
                    crate::i18n::t("notice.peer_connected.title", &[("who", &who)]),
                    crate::i18n::t("notice.peer_connected.body", &[]),
                ),
                Change::Disconnected => (
                    KIND_PEER_DISCONNECTED,
                    KIND_PEER_CONNECTED,
                    crate::i18n::t("notice.peer_disconnected.title", &[("who", &who)]),
                    crate::i18n::t("notice.peer_disconnected.body", &[]),
                ),
            };
            tracing::info!(peer = %row.remote_pid, ?change, reason = ?row.reason, "notices: a connection changed");
            cx.retract(other, &row.remote_pid);
            cx.raise(Raise {
                kind: kind.into(),
                key: row.remote_pid.clone(),
                title,
                body,
                opens: Opens::Window(crate::shell::views::peer_connections::TYPE_NAME.into()),
                count: 1,
                seen,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: LiveStatus, connected_at: Option<u64>) -> PeerLiveness {
        PeerLiveness { remote_pid: "P".into(), status, connected_at, ..Default::default() }
    }

    #[test]
    fn a_connection_made_since_the_first_look_or_after_a_drop_is_news_and_a_blip_is_not() {
        use LiveStatus::*;
        let started = 1_000;
        // New since the first look, and made since: news.
        assert_eq!(transition(None, &row(Connected, Some(1_500)), started), Some(Change::Connected));
        // A row that appeared late but was made before we looked (a reload, a slow first read): not news.
        assert_eq!(transition(None, &row(Connected, Some(500)), started), None);
        assert_eq!(transition(None, &row(Connected, None), started), None, "no evidence is not news");
        // Back after a drop we saw: news, whatever the row says of its age.
        assert_eq!(transition(Some(Disconnected), &row(Connected, None), started), Some(Change::Connected));
        // Reconnecting, then connected again: a blip.
        assert_eq!(transition(Some(Suspect), &row(Connected, Some(2_000)), started), None);
        assert_eq!(transition(Some(Connected), &row(Connected, Some(2_000)), started), None);
        // A drop from a connection we saw: news. A peer already down at the first look: not.
        assert_eq!(transition(Some(Connected), &row(Disconnected, None), started), Some(Change::Disconnected));
        assert_eq!(transition(Some(Suspect), &row(Disconnected, None), started), Some(Change::Disconnected));
        assert_eq!(transition(None, &row(Disconnected, None), started), None);
        assert_eq!(transition(Some(Disconnected), &row(Disconnected, None), started), None);
        // Reconnecting is never news on its own.
        assert_eq!(transition(Some(Connected), &row(Suspect, None), started), None);
    }
}
