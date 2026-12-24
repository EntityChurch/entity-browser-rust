//! ⭐ **The verbs a Feed surface runs** (B-324 4e): a pass when a person opens or refreshes a feed, and
//! forgetting what is held on *unfollow*. The legs are `feed-host::current::route`'s, the same on every
//! host (`DESIGN-2026-12-08-j`); keeping a followed feed is `feed-host::kept::FeedKind`'s.

use entity_sdk_feed::current::{ensure_feed_current, NoDialing, PassReport};
use entity_sdk::exchange::{Intent, LocalBoxFuture, Trigger};

use crate::adapters::entity::peers::Peers;
use entity_sdk_port::port::HostPeer;

/// ⭐ **The verb a surface runs** when a person opens or refreshes a feed (`Need`, `Person`):
/// undeclared, so it reads what is reachable and dials nobody. Captured now; borrows nothing.
/// The legs are built from `route` (the caller's [`route_key`], so what it remembers asking over
/// is what was asked).
pub fn window_pass(port: &dyn HostPeer, author: &str, route: &RouteKey, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, PassReport>> {
    let dispatch = port.dispatch()?;
    let legs = entity_sdk_feed::current::legs_over(
        port,
        author,
        route.origin.clone(),
        route.gatherers.clone(),
        port.bytes().map(std::rc::Rc::new),
    );
    let author = author.to_string();
    Some(Box::pin(async move { ensure_feed_current(&dispatch, &author, legs, &Intent::None, trigger, &NoDialing, now).await }))
}

/// ⭐ **What a pass for `author` would be built from right now** (`B-350`): the author's origin,
/// every routed gatherer and whether a link is open, read through the same lookups
/// `feed-host::current::route` makes. [`window_pass`] builds its legs from a key, so a key that
/// differs means the legs would differ.
///
/// ⛔ **Why a surface keeps it** (`MODEL-REACTIVE-DATA-FLOW` §2): on IndexedDB and on Worker a write
/// is readable only once it is kept, so a pass asked in the act that added a gatherer is built
/// without that gatherer's leg. *Asked once* has to mean *asked over this route*, or that pass's
/// `NotLooked` stands for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteKey {
    origin: Option<String>,
    gatherers: Vec<entity_sdk_feed::route::Gatherer>,
    link_open: bool,
}

pub fn route_key(port: &dyn HostPeer, author: &str) -> RouteKey {
    RouteKey {
        origin: entity_sdk_published::origins::origin_of(port, author),
        gatherers: entity_sdk_feed::gatherers::routed(port),
        link_open: port.link_open(author),
    }
}

/// Could anybody be asked for `author`'s feed right now: a link, an origin, or a gatherer. Read per
/// render, so *no route* shows at once (and goes away the moment an origin is learned).
// ⏳ Still the page's `Peers`: liveness, origins and gatherers take it (`B-345` phase 3).
pub fn has_route(peers: &Peers, me: &str, author: &str) -> bool {
    crate::adapters::connectivity::peer_liveness::liveness_of(peers, author).is_connected()
        || crate::domain::content_site::origins::get_origin(peers, me, author).is_some()
        || !crate::domain::feed::feed_gatherers::legs(&peers.folder_peer(me)).is_empty()
}

/// The verb behind *unfollow*: forget what is held for `author`. Captured now; borrows nothing.
pub fn forget_held(port: &dyn HostPeer, author: &str) -> Option<LocalBoxFuture<'static, ()>> {
    let dispatch = port.dispatch()?;
    let author = author.to_string();
    Some(Box::pin(async move { entity_sdk_feed::current::forget_held(&dispatch, &author).await }))
}
