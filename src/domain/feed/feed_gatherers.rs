//! **Who this profile reads other people THROUGH** — the third source leg's
//! durable half.
//!
//! [`crate::domain::feed::feed_follows`] is *who you read*; this is *who you are willing to be
//! told about them by*. `APP-CONVENTION-FEED` §6.2 places a gatherer's mirror as
//! *"one leg of an ordered source set… not a replacement for the author"*, and
//! [`crate::domain::feed::feed_route::plan`] already takes the list — it has been passed an
//! **empty slice** since the day it shipped, because nothing put anything in it.
//! This is what puts something in it.
//!
//! ## ⛔ Somebody TYPES a gatherer. Nothing infers one, and that is the design.
//!
//! §6 gives a reader **no way to learn that a gatherer exists** — measured, and
//! routed: there is no advertisement, no registry binding, no field in
//! `/entity-deployment.json`, and the convention's own §6.0.1 is a *derivation*
//! (you can compute where a mirror would be **if** you already knew whose) rather
//! than a discovery. So the honest surface is a list a person maintains.
//!
//! **The alternative is the failure this repo already has a name for.** A viewer
//! that cannot be told its source invents one, and the invention is always *"the
//! first thing I already hold"* — `views/games::app_source` picking the first
//! foreign entry in the origins registry, which is AP54. A mirror makes that
//! worse than usual, because the wrong guess is not a stale publisher but **a
//! stranger's reading of somebody else**, presented in the place their own posts
//! would be. `DESIGN-2026-09-12-BROWSING-WITHOUT-PRIVILEGING-A-CONVENTION` §4
//! says it in as many words: *discovery is separable and must not be smuggled in*.
//!
//! ## Shape: `feed_follows`', deliberately
//!
//! A flat one-level registry under [`crate::app_paths::feed_gatherers_prefix`],
//! APP-scoped rather than window-scoped (two Feed windows must agree; closing one
//! must not drop a source), read per call and never cached in a model (AP41).
//! Copying that module's shape means the same `tree_listing` read, the same
//! `seed_write` arm-routing and the same behaviour a reader of either already
//! knows.
//!
//! ## Why a local type and not `app/feed/follow` with a flag
//!
//! A follow record is §2.4's declared type and the SHARE correction is one
//! convention over: **emit the declared fields and nothing else**, because an
//! encoder that always adds a key of its own can never be byte-stable
//! cross-impl. A gatherer entry is not a follow — it answers a different
//! question — so it gets our own `app/state/*` type rather than a field
//! smuggled into somebody else's schema.

#[cfg(test)] // used only by this file's tests, through `use super::*`
use crate::adapters::entity::writer_handle::WriterExt;

#[cfg(test)] // the record's encoding moved with it; the tests here still build one by hand
use entity_ecf::{text, to_ecf, uinteger, Value};

use crate::app_paths::{self, APP_ID};
use crate::adapters::entity::peers::Rewrite;
use entity_sdk_port::port::HostPeer;
use crate::adapters::entity::port_write::PortWrite;

// The record and its one reader live in `feed-host::gatherers` (B-324 4f).
pub use entity_sdk_feed::gatherers::GathererRow;
#[cfg(test)]
use entity_sdk_feed::gatherers::GATHERER_TYPE;

/// Every gatherer this profile reads through, sorted by peer id.
///
/// ⚠ **Read per call.** `tree_listing` is synchronous and answers from the
/// per-prefix cache mirror; retaining the result in a model is AP41.
pub fn list(port: &dyn HostPeer) -> Vec<GathererRow> {
    let our_peer_id = &port.peer_id();
    entity_sdk_feed::gatherers::list(port, our_peer_id)
}

/// What happened when somebody added a gatherer.
///
/// **Four outcomes, and only one of them is "check what you pasted."** Same
/// shape and same reason as [`crate::domain::feed::feed_follows::FollowOutcome`]: *you already
/// read through them* is not a failure, and *that is your own peer id* is a
/// different mistake from *that is not a peer id*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Added,
    AlreadyAGatherer,
    /// Your own peer. **Refused rather than allowed**, and not only because it is
    /// usually a paste error: `feed_route::plan` would put a leg in the route for
    /// reading yourself through yourself, and `walk_route` would spend a fetch on
    /// it. A profile's own mirrors, when it has any, are not a *source leg*.
    ThatIsYou,
    /// Empty, or a peer id that carries no key. **The same refusal
    /// `OriginMirrorSource::new` makes** — a gatherer whose tree cannot be pinned
    /// can never be verified, so accepting one here files a source that can only
    /// ever fail, at a distance from the person who typed it.
    NotAPeerId,
    /// The row's path is held and not read yet: nothing written; press again.
    NotYet,
    /// The path could not be read or the write was refused (logged).
    Refused,
}

/// Read other authors through `gatherer` from now on.
pub fn add(port: &dyn HostPeer, gatherer: &str, since: u64) -> AddOutcome {
    let our_peer_id = &port.peer_id();
    let gatherer = gatherer.trim();
    if gatherer.is_empty()
        || entity_crypto::PeerId::from(gatherer.to_string()).derive_public_key().is_none()
    {
        return AddOutcome::NotAPeerId;
    }
    if gatherer == our_peer_id {
        return AddOutcome::ThatIsYou;
    }
    let entity = match (GathererRow { peer_id: gatherer.to_string(), since }).to_entity() {
        Ok(e) => e,
        Err(_) => return AddOutcome::NotAPeerId,
    };
    // ⛔ A create, never a presence check then a write (`B-184` item 4). ⚠ Bound:
    // a remove still being kept reads as *already a gatherer*, and then lands.
    let path = app_paths::feed_gatherer_path(APP_ID, our_peer_id, gatherer);
    match port.rewrite(path, move |now| now.is_none().then(|| entity.clone())) {
        Rewrite::Wrote | Rewrite::Sent => AddOutcome::Added,
        Rewrite::Left => AddOutcome::AlreadyAGatherer,
        Rewrite::NotYet => AddOutcome::NotYet,
        Rewrite::Refused => AddOutcome::Refused,
    }
}

/// Whether this profile reads through `gatherer`.
/// `has_entity`, not a body read (B-161): a row still on disk is a gatherer.
#[cfg(test)]
pub fn is_gatherer(port: &dyn HostPeer, gatherer: &str) -> bool {
    let our_peer_id = &port.peer_id();
    port.hash_at(&app_paths::feed_gatherer_path(APP_ID, our_peer_id, gatherer)).is_some()
}

/// Stop reading through `gatherer`. Removing what is not there is not an error.
pub fn remove(port: &dyn HostPeer, gatherer: &str) {
    let our_peer_id = &port.peer_id();
    port.seed_remove(
        app_paths::feed_gatherer_path(APP_ID, our_peer_id, gatherer),
    );
}

/// The gatherer legs for a route — **each resolved through
/// [`origins::get_origin`](crate::domain::content_site::origins::get_origin)**, the
/// accessor that applies supersession.
///
/// ⭐ **A gatherer we have no route to contributes NO LEG, and that is a
/// decision rather than a filter.** `feed_route::Gatherer` carries an origin
/// because a mirror is fetched over HTTP from the gatherer's own tree; with no
/// origin there is no URL to build, and manufacturing one relative to the page
/// would ask *our* deployment for a stranger's mirrors — `OriginFeedSource`'s
/// empty-origin defect, which produced a 404 that read as *"this publisher has
/// no feed"*. A dropped leg is honest; an invented one is a wrong answer.
pub fn legs(
    port: &dyn HostPeer,
) -> Vec<crate::domain::feed::feed_route::Gatherer> {
    entity_sdk_feed::gatherers::routed(port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;

    const NOW: u64 = 1_757_000_000_000;

    fn peer_id(seed: u8) -> String {
        let kp = entity_crypto::Keypair::from_seed([seed; 32]);
        entity_crypto::PeerId::from_public_key(&kp.public_key_bytes()).to_string()
    }

    /// ⛔ `B-184` item 4: **an add never writes over a gatherer row that
    /// landed meanwhile.** It was `is_gatherer` then a blind `seed_write`.
    #[test]
    fn an_add_never_writes_over_a_gatherer_that_landed_meanwhile() {
        let (peers, me) = peers();
        let g = peer_id(9);
        let theirs = (GathererRow { peer_id: g.clone(), since: 1 }).to_entity().unwrap();
        let other = peers.writer_handle_for(&me).unwrap();
        let landed = theirs.clone();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| other.put_detached(path.to_string(), landed));

        let outcome = add(&peers.folder_peer(&me), &g, NOW);

        assert!(raced.fired(), "adding a gatherer is not bound to what it read (a presence check, then a blind write)");
        assert_eq!(outcome, AddOutcome::AlreadyAGatherer, "the row that landed meanwhile is the add");
        let now = peers.get_entity(&me, &app_paths::feed_gatherer_path(APP_ID, &me, &g)).unwrap();
        assert_eq!(now.content_hash, theirs.content_hash, "the gatherer row that landed meanwhile was written over");
    }

    fn peers() -> (Peers, String) {
        let p = Peers::new_direct();
        let me = p.system_peer_id().to_string();
        (p, me)
    }

    #[test]
    fn adding_a_gatherer_puts_them_in_the_list_and_removing_takes_them_out() {
        let (p, me) = peers();
        let g = peer_id(51);
        assert_eq!(list(&p.folder_peer(&me)).len(), 0, "a fresh profile reads through nobody");

        assert_eq!(add(&p.folder_peer(&me), &g, NOW), AddOutcome::Added);
        let rows = list(&p.folder_peer(&me));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].peer_id, g);
        assert_eq!(rows[0].since, NOW);
        assert!(is_gatherer(&p.folder_peer(&me), &g));

        remove(&p.folder_peer(&me), &g);
        assert_eq!(list(&p.folder_peer(&me)).len(), 0);
        assert!(!is_gatherer(&p.folder_peer(&me), &g));
    }

    /// Each refusal has its own word, and two of the four are not failures.
    #[test]
    fn every_way_adding_a_gatherer_can_be_refused_has_its_own_outcome() {
        let (p, me) = peers();
        let g = peer_id(52);

        assert_eq!(add(&p.folder_peer(&me), "", NOW), AddOutcome::NotAPeerId);
        assert_eq!(
            add(&p.folder_peer(&me), "not-a-peer-id", NOW),
            AddOutcome::NotAPeerId,
            "a gatherer whose tree cannot be pinned can never be verified"
        );
        assert_eq!(add(&p.folder_peer(&me), &me, NOW), AddOutcome::ThatIsYou);
        assert_eq!(add(&p.folder_peer(&me), &g, NOW), AddOutcome::Added);
        assert_eq!(add(&p.folder_peer(&me), &g, NOW + 1), AddOutcome::AlreadyAGatherer);
        assert_eq!(list(&p.folder_peer(&me))[0].since, NOW, "a second press is not an edit");
    }

    /// ⛔ **A gatherer with no registered origin contributes no leg.**
    ///
    /// The alternative is `OriginFeedSource`'s first cut: an empty origin makes
    /// every fetch relative to the page, so the browser asks its own deployment
    /// for a stranger's mirrors and the 404 renders as *"this author has no
    /// feed"*. **A dropped leg is honest; an invented one is a wrong answer.**
    #[test]
    fn a_gatherer_we_have_no_route_to_contributes_no_leg() {
        let (p, me) = peers();
        let routed = peer_id(53);
        let unrouted = peer_id(54);
        assert_eq!(add(&p.folder_peer(&me), &routed, NOW), AddOutcome::Added);
        assert_eq!(add(&p.folder_peer(&me), &unrouted, NOW), AddOutcome::Added);

        assert_eq!(list(&p.folder_peer(&me)).len(), 2, "both are in the durable list");
        assert!(legs(&p.folder_peer(&me)).is_empty(), "neither has an origin yet");

        crate::domain::content_site::origins::set_origin(
            &p,
            &me,
            &routed,
            "http://gatherer.example",
        );
        let legs = legs(&p.folder_peer(&me));
        assert_eq!(legs.len(), 1, "only the one we can reach");
        assert_eq!(legs[0].peer_id, routed);
        assert_eq!(legs[0].origin, "http://gatherer.example");
    }

    /// A row that does not decode costs that row and nothing else — and the
    /// guard is the **entity type**, because the tree is a universal namespace
    /// and a prefix promises nothing about what is under it (AP42).
    #[test]
    fn an_undecodable_row_is_skipped_and_the_rest_of_the_list_survives() {
        let (p, me) = peers();
        let good = peer_id(55);
        assert_eq!(add(&p.folder_peer(&me), &good, NOW), AddOutcome::Added);

        // A *follow* record, parked at a gatherer-shaped key. Deliberately a
        // real neighbouring type rather than junk: the two registries are one
        // path segment apart and both are keyed by a peer id, so this is the
        // confusion that can actually happen.
        let follow = crate::domain::feed::Follow::new(peer_id(56), NOW).to_entity().unwrap();
        p.seed_write(
            &me,
            app_paths::feed_gatherer_path(APP_ID, &me, "IMPOSTOR"),
            follow,
        );

        let rows = list(&p.folder_peer(&me));
        assert_eq!(rows.len(), 1, "the follow record is skipped, not adopted");
        assert_eq!(rows[0].peer_id, good);
    }

    /// The record round-trips, and the encoding is canonical ECF.
    #[test]
    fn a_gatherer_record_round_trips() {
        let row = GathererRow { peer_id: peer_id(57), since: NOW };
        let e = row.to_entity().unwrap();
        assert_eq!(e.entity_type, GATHERER_TYPE);
        assert_eq!(GathererRow::from_entity(&e).unwrap(), row);
        assert_eq!(
            e.data,
            to_ecf(&Value::Map(vec![
                (text("peer_id"), text(row.peer_id.clone())),
                (text("since"), uinteger(row.since)),
            ])),
            "the stored bytes are the canonical encoding, not whatever order we wrote"
        );
    }
}
