//! Who else may serve a feed: [`Gatherer`], moved to `feed-host::route` and re-exported here. The
//! reading order is the SDK walker's and the leg set is `feed-host::current::route`'s (B-324 4e; one builder on every host since `DESIGN-2026-12-08-j`).

pub use entity_browser_feed_host::route::*;
