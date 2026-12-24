//! ⭐ **The verbs a Feed surface runs** (B-324 4e): a pass when a person opens or refreshes a feed, and
//! forgetting what is held on *unfollow*. The legs are `feed-host::current::route`'s, the same on every
//! host (`DESIGN-2026-12-08-j`); keeping a followed feed is `feed-host::kept::FeedKind`'s.

use entity_sdk_feed::current::{ensure_feed_current, NoDialing, PassReport};
use entity_sdk::exchange::{Intent, LocalBoxFuture, Trigger};

use crate::adapters::entity::peers::Peers;
use entity_sdk_port::port::HostPeer;

/// ⭐ **The verb a surface runs** when a person opens or refreshes a feed (`Need`, `Person`):
/// undeclared, so it reads what is reachable and dials nobody. Captured now; borrows nothing.
pub fn window_pass(port: &dyn HostPeer, author: &str, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, PassReport>> {
    let dispatch = port.dispatch()?;
    let legs = entity_sdk_feed::current::route(port, author);
    let author = author.to_string();
    Some(Box::pin(async move { ensure_feed_current(&dispatch, &author, legs, &Intent::None, trigger, &NoDialing, now).await }))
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
