//! ⭐ **The domain part** (`tools/part-map.py`, `domain`): the conventions as this host keeps
//! them — share, files, feed, apps and programs. It may use `adapters` and `base`, never the shell.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5), and named through the part
//! since §3b Q4 (`crate::domain::share`). `content_site` moved
//! last, after its files that belong elsewhere left it: `format` is `base::site_format`,
//! `asset_store` is in `adapters`, and the five cross-impl fixtures are in `probes`.

pub mod content_site;
pub mod apps;
pub mod files;
pub mod share;
/// ⭐ A shell on a native peer, over `host/process` (`B-375`): the verbs and the pane's session.
pub mod terminal;
/// The words for `share`'s decisions; app-side, as `share` leaves the app.
pub mod share_words;
/// ⭐ What this peer keeps current: the kept set, derived from its declarations (`B-323`).
pub mod kept;
// What this peer keeps doing whatever is drawn: share policy, take-back, kept-folder sync.
pub mod peer_duties;
// `APP-CONVENTION-FEED` — the entry, the index and the subscription record.
// Four of its six types; `collection` and `mirror` are not stage 1's.
pub mod feed;
// THE list of what enters a publish's projection. Replaces the hardcoded
// two-convention enumeration inside `run_projection`; a fourth convention is a
// row plus an `impl`, and the compiler enforces the obligations.
#[cfg_attr(target_arch = "wasm32", allow(unused))]
pub mod publish_axes;
pub mod open_target;
// `?open=` — a link that opens a window aimed at an address (B-134).
pub mod open_link;
// …and the question NEITHER of those two answers: given a publisher, what do
// they publish? A registry binding says who and where and nothing about what,
// so the Registry Browser guessed `sites`. Asked of the publisher's own signed
// root, because a verified NO is only available from the party who would have
// had to say yes.
pub mod publication_probe;
