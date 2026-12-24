//! **Is my feed public?** — the one place that answers it, and the one place
//! that applies the default (`B-110`).
//!
//! ## What the question is
//!
//! A live feed read requires the author to grant the reader the feed prefix.
//! Since `I-1` the browser arms enforce, so *follow somebody and read their
//! posts* has been **403** between two peers — and no product act authored the
//! grant. [`crate::domain::share::Share::feed`] carries the operator's ruling on the
//! default; this module is the mechanism, and it has exactly two jobs:
//!
//! 1. **Answer it from one fact.** [`is_public`] reads the *share set* — there
//!    is no second boolean anywhere. ⛔ `AP82`: N parallel booleans for one
//!    fact means a swapped pair compiles and no gate sees it; here the Sharing
//!    window's *stop sharing* and the Feed window's toggle are two surfaces over
//!    **one** record, so they cannot disagree about whether the feed is public.
//! 2. **Apply the default once.** [`apply_default`] publishes the share the
//!    first time this profile posts, and records that it did.
//!
//! ## ⛔⛔ Why the one-shot marker exists, and why it is not the answer
//!
//! A default that re-asserts itself is not a default, it is a policy. If
//! posting published the share whenever one was absent, then **turning the feed
//! private would last until the next post** — a disclosure a person switched off
//! coming back on, silently, because they wrote something. So the marker records
//! *the default has been applied to this profile*, and after that the answer is
//! whatever the person's share set says.
//!
//! ⚠ **The marker is NOT "my feed is public".** It is *"nobody needs to be asked
//! again"*. Reading it as the state is the mistake this paragraph exists to
//! prevent: the state is the share.
//!
//! ## Where the policy write happens
//!
//! Nowhere here. Publishing a share dirties the shares prefix and
//! `share::ShareSync` recomputes the union of every grant and authors the
//! capability entries — on publish *and* on withdrawal. So *stop sharing my
//! feed* revokes the grant by the same road that granted it, and this module
//! writes manifests only.

use crate::domain::share::{self, Audience, Share, ShareTarget};
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// `app/state/feed-disclosure` — the one-shot marker. Local state about this
/// profile, never read by a counterpart.
pub const MARKER_TYPE: &str = "app/state/feed-disclosure";

/// Where the marker lives. **The bound peer's tree, not the system peer's**: it
/// records something about *this peer's feed* and its subject (the share) is in
/// the same tree (`app_paths`' WHICH PEER rule).
pub fn marker_path(peer_id: &str) -> String {
    crate::app_paths::settings_path(crate::app_paths::APP_ID, peer_id, "feed-disclosure")
}

/// Is this profile's feed public — **derived from the share set, which is the
/// only record of it.**
///
/// True when a share exists whose audience is [`Audience::Public`] and whose
/// target is this peer's feed prefix. A share naming *individual* readers is
/// deliberately not counted: it answers a different question (*who may read my
/// feed*) and a surface that read it as *public* would tell a person their feed
/// is open to anyone when it is open to two people.
pub fn is_public(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> bool {
    let prefix = crate::domain::feed::feed_prefix(peer_id);
    share::read_own_shares(peers, peer_id)
        .iter()
        .any(|s| s.audience == Audience::Public && s.target == ShareTarget::Prefix(prefix.clone()))
}

/// The marker entity. No fields: its **presence** is the whole content, and a
/// field would be a second thing to keep true.
fn marker_entity() -> Result<entity_entity::Entity, String> {
    entity_entity::Entity::new(MARKER_TYPE, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])))
        .map_err(|e| e.to_string())
}

/// **Turn it on or off** — the person's act, from the Feed window's toggle.
///
/// Publishing or withdrawing the share is the whole act; the grant follows
/// through `ShareSync`. Either way the marker is written, so **a person who
/// turns the feed private is not overruled by the default on their next post.**
pub fn set_public(writer: &DispatchHandle, peer_id: &str, public: bool, now: u64) {
    let share = Share::feed(peer_id, now);
    if public {
        if let Err(e) = share::publish_share(writer, peer_id, &share) {
            tracing::warn!(error = %e, "feed disclosure: the share would not encode");
            return;
        }
    } else {
        share::withdraw_share(writer, peer_id, &share.id());
    }
    // ⛔ After an explicit act there is nothing left to default. Written on BOTH
    // arms, which is the half that matters: without it, *private* would last
    // until the next post.
    match marker_entity() {
        Ok(entity) => writer.put_detached(marker_path(peer_id), entity),
        Err(e) => tracing::warn!(error = %e, "feed disclosure: the marker would not encode"),
    }
}

/// **Apply the default, once** — called from the act of posting, because that is
/// the moment a profile has a feed at all.
///
/// Returns whether anything was written, so a caller can say so. A profile that
/// has already been through this (by posting before, or by using the toggle) is
/// untouched.
pub fn apply_default(
    peers: &crate::adapters::entity::peers::Peers,
    writer: &DispatchHandle,
    peer_id: &str,
    now: u64,
) -> bool {
    // ⛔ B-178: the marker is the claim, and it is a create. The share follows
    // only the claim that won, so a *private* the person chose in another
    // window meanwhile (its marker lands first) is never overruled. ⛔ B-161:
    // a marker held and not read yet is applied (`NotYet`: nothing written).
    let Ok(marker) = marker_entity() else {
        tracing::warn!("feed disclosure: the marker would not encode");
        return false;
    };
    let (writer, pid) = (writer.clone(), peer_id.to_string());
    let claimed = peers.rewrite_then(
        peer_id,
        marker_path(peer_id),
        move |now| now.is_none().then(|| marker.clone()),
        move || publish_default(&writer, &pid, now),
    );
    matches!(claimed, crate::adapters::entity::peers::Rewrite::Wrote | crate::adapters::entity::peers::Rewrite::Sent)
}

/// The default's share, once its marker has been claimed.
fn publish_default(writer: &DispatchHandle, peer_id: &str, now: u64) {
    let share = Share::feed(peer_id, now);
    if PUBLIC_BY_DEFAULT {
        if let Err(e) = share::publish_share(writer, peer_id, &share) {
            tracing::warn!(error = %e, "feed disclosure: the share would not encode");
        }
    } else {
        share::withdraw_share(writer, peer_id, &share.id());
    }
}

/// ⭐ **The default, as one named value.** The operator ruled a feed and a
/// content site public by default — *designed to be public browsable*, with the
/// person able to change it at any time.
///
/// ⛔ **It is a DEFAULT, and that is the whole of it.** The capability system
/// requires nothing of a feed, and nothing here says a feed must be public or
/// that a person who wants a private one is using the system wrong (the
/// operator, 2026-11-10). It is one named value precisely so that a deployment
/// or a person reversing it moves one thing and no reasoning has to be
/// re-argued. Named rather than inlined so the disclosure default is one grep
/// and one edit, and so the gate below asserts the product's value rather than
/// restating a literal.
pub const PUBLIC_BY_DEFAULT: bool = true;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

    /// Has the default already been applied to this profile? See the module note on
    /// why this is not the same question as [`is_public`].
    ///
    /// ⛔ A marker that is held and not read yet counts as applied (`B-161`): the
    /// marker is read only here, so after a reload its body is always cold, and
    /// reading that as *not applied* re-published a feed the person made private
    /// on their first post.
    fn default_applied(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> bool {
        match peers.read_for_write(peer_id, &marker_path(peer_id)) {
            crate::adapters::entity::peers::WriteBase::Here(e) => e.entity_type == MARKER_TYPE,
            crate::adapters::entity::peers::WriteBase::Absent => false,
            crate::adapters::entity::peers::WriteBase::NotYet => true,
        }
    }

    const NOW: u64 = 1_762_300_000_000;

    /// ⭐⭐ **The default is public, and it is applied exactly once.**
    ///
    /// The second half is the one that matters: a profile that turns its feed
    /// private and then posts stays private. A default that re-asserted itself
    /// would make a disclosure somebody switched off come back on because they
    /// wrote something.
    #[tokio::test]
    async fn the_default_is_public_and_a_person_who_turns_it_off_is_not_overruled() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");

        // Before anything: no share, no marker, so nothing is public and the
        // default has not run.
        assert!(!is_public(&peers, &pid));
        assert!(!default_applied(&peers, &pid));

        // The first post applies it.
        assert!(apply_default(&peers, &writer, &pid, NOW), "the default did not run");
        assert!(is_public(&peers, &pid), "the default is public");
        assert!(default_applied(&peers, &pid));

        // The person turns it off.
        set_public(&writer, &pid, false, NOW);
        assert!(!is_public(&peers, &pid), "stop sharing left the share in place");

        // ⛔ And posting again does NOT bring it back.
        assert!(!apply_default(&peers, &writer, &pid, NOW + 1), "the default ran a second time");
        assert!(!is_public(&peers, &pid), "a disclosure the person switched off came back on");

        // Turning it on again is their act too, and it sticks.
        set_public(&writer, &pid, true, NOW + 2);
        assert!(is_public(&peers, &pid));
    }

    /// ⛔⛔ `B-161`: after a reload the marker's body is on disk and its first
    /// read is *loading*. The default must not read that as *never applied*:
    /// it re-published, on their next post, a feed the person had made private.
    #[tokio::test]
    async fn a_marker_still_being_read_is_not_a_default_never_applied() {
        let store = std::sync::Arc::new(crate::adapters::entity::dispatch_ext::tests::WaitsOnceStore::default());
        let (peers, pid) = Peers::new_direct_over_store(store.clone());
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let marker = marker_entity().unwrap();
        store.keep_on_medium(marker.content_hash);
        peers.seed_write(&pid, marker_path(&pid), marker);

        assert!(default_applied(&peers, &pid), "held and not read yet is applied, never re-defaulted");
        assert!(!apply_default(&peers, &writer, &pid, NOW), "the default ran over a held marker");
        assert!(!is_public(&peers, &pid), "a feed the person made private was re-published");
    }

    /// ⛔ **B-178, red first**: the person makes the feed private in another
    /// window while a post is applying the default. Their marker lands first,
    /// so the default has been decided, and it must not publish.
    #[tokio::test]
    async fn a_feed_made_private_while_a_post_applies_the_default_stays_private() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");
        let theirs = writer.clone();
        let who = pid.clone();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |_| set_public(&theirs, &who, false, NOW));
        assert!(!apply_default(&peers, &writer, &pid, NOW), "the default claimed a marker the person had written");
        assert!(raced.fired(), "the default's claim is not bound to what it read");
        assert!(!is_public(&peers, &pid), "a feed the person made private was published by the default");
    }

    /// ⛔ **A share naming individual readers is not *public*.** The two answer
    /// different questions, and a surface that conflated them would tell a
    /// person their feed is open to anyone when it is open to one peer.
    #[tokio::test]
    async fn a_feed_shared_with_named_peers_is_not_a_public_feed() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let writer = peers.dispatch_handle(&pid).expect("a local writer");

        let named = Share {
            title: "My feed".into(),
            target: ShareTarget::Prefix(crate::domain::feed::feed_prefix(&pid)),
            audience: Audience::peer("2KReader".to_string(), NOW),
            note: None,
            created_at: NOW,
            size: None,
            from: pid.clone(),
            unsettled: false,
            settled_at: None,
        };
        share::publish_share(&writer, &pid, &named).expect("the share encodes");
        assert!(!is_public(&peers, &pid), "a per-peer share read as public");

        // …and a public share over somebody ELSE's prefix is not ours either.
        let elsewhere = Share { target: ShareTarget::Prefix(crate::domain::feed::feed_prefix("2KOther")), ..named };
        share::publish_share(&writer, &pid, &elsewhere).expect("the share encodes");
        assert!(!is_public(&peers, &pid), "another peer's prefix read as our feed");
    }

    /// ⭐⭐ **The grant the share implies is the one a feed read needs** — the
    /// claim `B-110` is actually about, checked through the product's own
    /// `policy_entries` rather than by inspecting the manifest.
    ///
    /// The target has to COVER the read: `feed_peer` walks the index head at
    /// `/{author}/app/feed/index` and the entries under
    /// `/{author}/app/feed/entries/`, so a prefix that stopped at `index` would
    /// be a 403 that looks like an outage.
    #[test]
    fn the_public_feed_share_grants_a_prefix_that_covers_the_whole_read() {
        let share = Share::feed("2KAuthor", NOW);
        assert_eq!(share.audience, Audience::Public);
        assert_eq!(share.target, ShareTarget::Prefix("/2KAuthor/app/feed/".into()));
        // The prefix covers every path a reader's walk touches.
        let prefix = crate::domain::feed::feed_prefix("2KAuthor");
        for path in [
            crate::domain::feed::index_head_path("2KAuthor"),
            crate::domain::feed::index_page_path("2KAuthor", 7),
            format!("/2KAuthor/{}", crate::domain::feed::entry_key(&entity_hash::Hash::sha256_over_bytes(b"e"))),
        ] {
            assert!(path.starts_with(&prefix), "{path} is outside the shared prefix");
        }
        // It files under the FALLBACK key — which is what makes a stranger
        // holding no token of their own able to fetch (`policy_keys`' note).
        let keys = share::policy_keys(&share.audience);
        assert_eq!(keys, vec![entity_capability::POLICY_FALLBACK_SEGMENT.to_string()]);
        let entries = share::policy_entries(&[share], "2KAuthor", &[]);
        assert!(!entries.is_empty(), "the share implies no grant at all");
        let (key, grants) = &entries[0];
        assert_eq!(key, entity_capability::POLICY_FALLBACK_SEGMENT);
        assert!(!grants.is_empty());
    }

    /// The marker is local state and says nothing about who may read anything —
    /// so it is not a share, not a grant, and carries no fields whose meaning
    /// could drift.
    #[test]
    fn the_marker_is_presence_and_nothing_else() {
        let entity = marker_entity().expect("the marker encodes");
        assert_eq!(entity.entity_type, MARKER_TYPE);
        let value: entity_ecf::Value = ciborium::from_reader(entity.data.as_slice()).unwrap();
        assert_eq!(value.as_map().map(|m| m.len()), Some(0), "the marker grew a field");
        assert!(marker_path("2KPeerA").contains("/settings/"));
    }
}
