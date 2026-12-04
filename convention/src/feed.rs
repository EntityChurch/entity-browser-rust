//! The FEED convention's one address a share names (`APP-CONVENTION-FEED`).
//! The rest of the feed's paths stay in the app's `domain::feed`.

/// ⭐ **A peer's whole feed subtree — `/{peer}/app/feed/`.** The coordinate a
/// share over *my feed* names, and what a reader's walk touches: the index head,
/// its pages, and every entry.
///
/// **One expression, because two sides have to meet on it.** It was spelled by
/// hand at three sites in `feed_peer` (two of them in a test helper, one in a
/// doc comment), and a share whose prefix does not cover the read is a 403 that
/// looks like an outage. `B-110`.
pub fn feed_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/app/feed/")
}
