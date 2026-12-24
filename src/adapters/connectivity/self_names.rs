//! ⭐ **What each peer calls itself, kept on this page** (`B-441`; arch's FEED profile draft, DRAFT 1).
//!
//! A peer names itself at `/{peer}/system/peer/self/alias`, core's alias naming itself (`entity_sdk_feed::profile`). This page reads the
//! profile of each peer in the person's connections **from that peer, over a link already open** — a
//! kept subject ([`ProfileKind`]), passed when a link opens, a connection comes or goes, or the duty's
//! own spacing comes round, and never dialling. What it read is kept at the same path in this page's
//! tree, cached remote data (core §1.4): the peer's last-known name until it is read again.
//!
//! ⛔ **R-P1: a self-name is shown, never bound.** [`self_name_of`] returns a string for a view; the only
//! place it enters a name of the person's is the *Name…* field they confirm (`system_overview`).
//! ⛔ **R-P2: a view can tell whose name it is.** [`crate::shell::views::display_name`] shows a
//! self-name with the peer's short key beside it, and the person's own name without one.
//!
//! ⭐ **Who may read a profile: every peer the subject admits** — the share reconcile's standing floor
//! (`entity_sdk_files::share::policy::standing_grants`, one `get` on the profile, in every entry it
//! writes; B adds it to its own `default`). A peer on an older build refuses; what was held stays.

use crate::adapters::entity::peers::Peers;
use entity_sdk::exchange::{LocalBoxFuture, Trigger};
use entity_sdk_exchange::declarations::{Kept, KeptSubject};
use entity_sdk_exchange::kept_current::{HostPorts, KeptKind, Status};
use entity_sdk_feed::profile;
use entity_sdk_port::port::HostPeer;

/// The kind's name.
pub const KIND: &str = "peer-profile";

/// What this page names itself with: the system peer's writer (`None` before it has one).
pub fn own_writer(peers: &Peers) -> Option<crate::adapters::entity::dispatch_handle::DispatchHandle> {
    peers.dispatch_handle(peers.system_peer_id())
}

/// The name `pid` gives itself, as this page last read it (`None`: never read, or none given).
pub fn self_name_of(peers: &Peers, pid: &str) -> Option<String> {
    let sys = peers.system_peer_id();
    peers.get_entity(sys, &profile::profile_path(pid)).as_ref().and_then(|e| profile::self_name(e, pid))
}

/// ⭐ **Each connection's profile, kept from that peer.** Declared by the person's connections.
pub struct ProfileKind;

impl KeptKind<HostPorts> for ProfileKind {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn declaration_prefixes(&self, me: &str) -> Vec<String> {
        vec![crate::app_paths::connections_prefix(crate::app_paths::APP_ID, me)]
    }

    /// One subject per connection record, `{connections}/{remote}`; never this peer itself.
    fn declared(&self, port: &dyn HostPeer) -> Vec<Kept> {
        let me = port.peer_id();
        let prefix = crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &me);
        port.list(&prefix)
            .into_iter()
            .filter_map(|entry| {
                let remote = entry.path.strip_prefix(&prefix)?;
                if remote.is_empty() || remote.contains('/') || remote == me {
                    return None;
                }
                Some(Kept { subject: KeptSubject::new(KIND, remote, remote), declared_at: entry.path.clone() })
            })
            .collect()
    }

    fn pass(&self, port: &dyn HostPeer, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>> {
        let of = kept.subject.id.clone();
        if !port.link_open(&of) {
            return Some(Box::pin(async move { status(trigger, now, false, false, "not connected") })); // i18n-ignore — a status field
        }
        let dispatch = port.dispatch()?;
        Some(Box::pin(read_and_keep(dispatch, of, trigger, now)))
    }
}

/// **Read `of`'s profile from `of`, over a link already open, and keep it** at the same path here — one
/// pass's work ([`ProfileKind::pass`]). A computer this page just renamed is read back by
/// `entity_browser_host_settings::set_and_confirm_keeping`.
async fn read_and_keep(
    dispatch: crate::adapters::entity::dispatch_handle::DispatchHandle,
    of: String,
    trigger: Trigger,
    now: f64,
) -> Status {
    use entity_sdk_port::write::{rewrite_awaited, Rewrite};
    let reader = dispatch.open_only();
    let at = profile::profile_path(&of);
    {
        match profile::read_profile(&reader, &of).await {
            // Kept as read, over whatever copy was held; the same bytes write nothing.
            Ok(Some(read)) => match rewrite_awaited(dispatch, at, move |held| {
                (held.map(|e| e.content_hash) != Some(read.content_hash)).then(|| read.clone())
            })
            .await
            {
                Rewrite::Left => status(trigger, now, true, false, "current"), // i18n-ignore — a status field
                Rewrite::Wrote | Rewrite::Sent => status(trigger, now, true, true, "updated"), // i18n-ignore — a status field
                other => status(trigger, now, true, false, &format!("read, and not kept: {other:?}")), // i18n-ignore — a status field
            },
            // The peer names itself no longer: its last-known name goes too.
            Ok(None) => match dispatch.remove_reporting(at).await {
                Ok(true) => status(trigger, now, true, true, "no name now"), // i18n-ignore — a status field
                _ => status(trigger, now, true, false, "names itself nothing"), // i18n-ignore — a status field
            },
            Err(e) if e.is_unreachable() || e.is_no_open_link() => status(trigger, now, false, false, "unreachable"), // i18n-ignore — a status field
            // Refused — a peer on a build before the standing floor (`B-441`): what was held stays.
            Err(e) => status(trigger, now, true, false, &format!("refused: {}", e.kind())), // i18n-ignore — a status field
        }
    }
}

fn status(trigger: Trigger, at: f64, looked: bool, changed: bool, outcome: &str) -> Status {
    Status { trigger, looked, changed, work_left: false, outcome: outcome.to_string(), at }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
    use entity_peer::transport::MemoryTransportRegistry;
    use std::time::Duration;

    const NOW: u64 = 1_766_000_000_000;

    /// One pass of the kind over `of`, as the duty runs it on the reader's page.
    async fn pass_over(reader: &Peers, me: &str, of: &str) -> Status {
        let port = reader.folder_peer(me);
        let kept = ProfileKind.declared(&port).into_iter().find(|k| k.subject.id == of).expect("a connection declares its profile");
        let job = ProfileKind.pass(&port, &kept, Trigger::Person, 0.0).expect("a pass runs");
        tokio::time::timeout(Duration::from_secs(5), job).await.expect("the pass ended")
    }

    async fn two_peers(feed_shared: bool) -> (Peers, String, Peers, String, Vec<tokio::task::JoinHandle<()>>) {
        let registry = MemoryTransportRegistry::new();
        let (author, x, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, y, h_b) = spawn_peer_on_registry(registry.clone());
        tokio::task::yield_now().await;
        let writer = author.dispatch_handle(&x).expect("the author can write");
        let wrote = profile::name_self(writer.clone(), &x, "laptop", NOW).await;
        assert!(matches!(wrote, entity_sdk_port::write::Rewrite::Wrote | entity_sdk_port::write::Rewrite::Sent), "{wrote:?}");
        if feed_shared {
            assert!(crate::domain::feed::feed_disclosure::apply_default(&author, &writer, &x, NOW));
        }
        // The page's own reconcile (`PeerDuties` keeps `default`): with nothing shared it writes the
        // standing floor alone (`B-441`).
        let mut sync = entity_sdk_files::share::reconcile::ShareSync::new(&author.folder_peer(&x)).owning_default();
        for _ in 0..4 {
            if !sync.sync_awaited(&author.folder_peer(&x)).await.wrote.is_empty() {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        tokio::time::timeout(Duration::from_secs(2), reader.connect_peer(&y, format!("memory://{x}")))
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
        crate::adapters::connectivity::connections::ConnectionsWriter::new(&reader).add(&x);
        crate::adapters::entity::dispatch_handle::delay_ms(50).await;
        (author, x, reader, y, vec![h_a, h_b])
    }

    /// ⭐ **FEED-P1 between two peers** (`B-441`): the reader shows the name the author gives itself, with
    /// the author's key beside it; after the author renames, the next pass shows the new name. The
    /// person's own name for the peer still comes first, and the self-name never became one (R-P1).
    #[tokio::test]
    async fn a_connected_peers_own_name_is_shown_with_its_key_and_follows_a_rename() {
        let (author, x, reader, y, handles) = two_peers(true).await;
        assert_eq!(crate::shell::views::display_name(&reader, &x), crate::shell::views::short_pid(&x), "premise: nothing read yet");

        let first = pass_over(&reader, &y, &x).await;
        assert!(first.looked && first.changed, "{first:?}");
        let shown = crate::shell::views::display_name(&reader, &x);
        assert_eq!(shown, crate::shell::views::self_named("laptop", &x));
        assert!(shown.starts_with("laptop · ") && shown.ends_with('…'), "R-P2: the key is beside it: {shown}");
        assert_eq!(pass_over(&reader, &y, &x).await.outcome, "current", "an unchanged profile writes nothing");

        let writer = author.dispatch_handle(&x).unwrap();
        profile::name_self(writer, &x, "home laptop", NOW + 1).await;
        assert!(pass_over(&reader, &y, &x).await.changed);
        assert_eq!(crate::shell::views::display_name(&reader, &x), crate::shell::views::self_named("home laptop", &x));

        assert_eq!(crate::adapters::connectivity::connections::read_name(&reader, &x), None, "R-P1: never bound on arrival");
        crate::adapters::connectivity::connections::ConnectionsWriter::new(&reader).set_name(&x, "desk");
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        assert_eq!(crate::shell::views::display_name(&reader, &x), "desk", "the person's own name comes first");
        for h in handles {
            h.abort();
        }
    }

    /// ⭐ **The standing floor** (`B-441`): an author that shares NOTHING still lets a connected peer read
    /// its name — and only its name: its feed stays unreadable. Before the floor this row read *refused*.
    #[tokio::test]
    async fn a_peer_that_shares_nothing_is_still_shown_by_its_own_name_and_nothing_else_is_readable() {
        let (author, x, reader, y, handles) = two_peers(false).await;
        let s = pass_over(&reader, &y, &x).await;
        assert!(s.looked && s.changed, "{s:?}");
        assert_eq!(crate::shell::views::display_name(&reader, &x), crate::shell::views::self_named("laptop", &x));
        // One path, `get` only: the rest of the feed, which exists, is still refused.
        let secret = format!("/{x}/app/feed/collections/secret");
        let album = entity_sdk_feed::records::FeedCollection::new("secret", 1).to_entity().unwrap();
        author.put_entity(&x, &secret, album).await.expect("the author keeps an album");
        let d = reader.dispatch_handle(&y).unwrap().open_only();
        let other = entity_sdk_dispatch::remote_read::read_entity_once(&d, &x, &secret).await;
        assert!(other.is_err(), "the floor let the rest of the feed through: {other:?}");
        for h in handles {
            h.abort();
        }
    }

    #[tokio::test]
    async fn a_connection_declares_its_profile_and_this_peer_declares_none() {
        let peers = Peers::new_direct();
        let me = peers.system_peer_id().to_string();
        let w = crate::adapters::connectivity::connections::ConnectionsWriter::new(&peers);
        w.add("2KOther");
        w.add(&me);
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        let declared: Vec<String> = ProfileKind.declared(&peers.folder_peer(&me)).into_iter().map(|k| k.subject.id).collect();
        assert_eq!(declared, vec!["2KOther".to_string()]);
    }
}
