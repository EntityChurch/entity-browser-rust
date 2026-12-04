//! ⭐ **The domain part** (`tools/part-map.py`, `domain`): the conventions as this host keeps
//! them — share, files, feed, apps and programs. It may use `adapters` and `base`, never the shell.
//!
//! Moved from the crate root, comments and all (`PLAN-2026-11-20-a` P5). `main.rs` re-exports
//! each (`pub(crate) use domain::x`), so every `crate::x` path still names it. `content_site` moved
//! last, after its files that belong elsewhere left it: `format` is `base::site_format`,
//! `asset_store` is in `adapters`, and the five cross-impl fixtures are in `probes`.

// An app's declared network reach and the per-frame content-security policy
// derived from what was granted — the enforcement half of
// `PROPOSAL-APP-CONVENTION-APPLICATION` §7, and a DIFFERENT mechanism from the
// sandbox tokens beside it (`sandbox` does not govern outbound `fetch`).
pub mod app_reach;
pub mod app_sandbox;
// The payload's own scripts, by hash — the conformant `script-src` floor of
// `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 amendment 1. Separate from
// `app_reach` because it is a fact about the HTML tokenizer, validated against
// the publisher's own lockdown policies, not a fact about a grant.
pub mod script_pin;
pub mod content_site;
pub mod apps;
// The browser's serving side of a file transfer (`system/content` + an offer
// manifest). Staged: the native proof and the window wiring land together with
// its consumers, so the offer/pull entry points have no caller yet.
#[allow(dead_code)]
pub mod file_offer;
pub mod kept_files;
pub mod user_files;
// ⭐⭐ `APP-CONVENTION-FILES`' records — **the person's files at the address the
// convention gives them** (`B-106` step 1): `files/{id}/` with its label record
// inside the prefix, so a folder has an **identity** two of the person's devices
// can hold between them. Written BESIDE `user_files` and `kept_files`; nothing
// is moved, because a migration moves a person's bytes (`R8`) and is its own
// increment with its own read-back gate.
pub mod person_files;
// ⭐⭐ Keep a folder another peer shared, on this peer: `pull` + a byte pass,
// and *kept* only when every byte is here (`B-122`).
pub mod folder_sync;
pub mod file_kinds;
// ⭐ The directory noun over the five places (`B-83`) — pure, derived, and the
// thing `dom::files` renders instead of a flat row list. Folders live INSIDE a
// place, never as one: a place carries the private/listed distinction, so a
// place-as-folder would put privacy back in a prefix (`AP57`, `B-9`).
pub mod file_tree;
// ⭐ `DOMAIN-LOCAL-FILES`' file/folder nouns, named once for this host (`B-75`
// increment 1, on `K-12`) — the vocabulary the five models above converge onto
// (`B-83`). Staged: the read half and the formatters have consumers; the tags
// are spelled here before anything writes one, which is the point of the
// increment (the lane was open and unused).
pub mod local_files;
// A file crossing an app sandbox, host side: the `x-file` verb pair, opt-in per
// app via the catalog's `x-files`, landing as a `file_offer`. A local extension
// until entity-apps rules on the contract (ROUTING-2026-09-11-q).
pub mod app_files;
pub mod app_fs;
pub mod share;
// `APP-CONVENTION-FEED` — the entry, the index and the subscription record.
// Four of its six types; `collection` and `mirror` are not stage 1's.
pub mod feed;
// Phase 2b — entries, their FEED-R2 detached signatures and the §4 index,
// projected through the same `RootProjector` a site publish uses. Native only,
// because a publisher writes a directory and the browser has none; no CLI verb
// publishes a feed yet.
pub mod feed_publish;
// The third publish axis's reader — a peer's OWN feed, read off the live tree
// the way `content_site::read` reads their sites. Distinct from `feed_read`
// below, which walks somebody ELSE's signed origin asynchronously.
pub mod feed_tree;
// …and its inverse: a directory of authored posts written into the tree, the
// feed's `content_site::ingest`. Native-only for the same two reasons.
pub mod feed_ingest;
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
// The consumer half — an author's index walked, their entries fetched, and
// FEED-R4's attribution attached to each one separately. **Not** native-only:
// it split out of `feed_publish` precisely because that gate was hiding a
// synchronous `FeedSource` in a codebase where every real source is async.
pub mod feed_read;
// The poll-shaped adapter between `feed_read`'s async walk and a synchronous
// `render_dom` — `HttpPollResolver`'s Loading/Ready/Failed shape, reused rather
// than re-designed. Holds nothing durable, so D24 does not engage yet; the
// module doc carries the three-way analysis for when it does.
pub mod feed_fetch;
// The AUTHORING half — the four verbs that write a feed into your own tree, and
// the whole act on the live road: writing `app/feed/entry` into your tree IS
// publishing, and the static emit is a separate, operational act. Pure planners
// so `make test` gates the decisions on both arms, and so a caller can ask what
// a removal would unbind — which is what `FEED-R21`'s UI obligation needs.
pub mod feed_body;
pub mod feed_compose;
// ⭐⭐ **Is my feed public** — the ONE place that answers it (from the share set,
// never a second boolean) and the one place that applies the default, once
// (`B-110`). Since `I-1` a peer following another peer's feed got 403 and no
// product act authored the grant; this is the act.
pub mod feed_disclosure;
// Who this profile follows — `app/feed/follow` in a flat, APP-scoped registry.
// App-scoped and not window-scoped on purpose: two Feed windows must agree, and
// closing one must not unfollow anybody.
pub mod feed_follows;
// …and who you read them THROUGH. `feed_route::plan` has taken a gatherer list
// since it shipped and been passed an empty slice, because §6 gives a reader no
// way to LEARN that a gatherer exists. This is the list somebody types — the
// alternative is a viewer that invents its source, which is AP54 with a
// stranger's reading of a third party in the place of their own posts.
pub mod feed_gatherers;
// The live-transport twin of `feed_fetch`'s origin source: the same `read_feed`
// walk against the peer whose feed it is, over whatever connection reaches them.
// Its module doc carries the measurement that says what "it is just the
// transport" does and does not cover — the short version is that the key space
// really is identical, and the index is a publish artifact the live tree does
// not have, which is why this module implements §4.3 rule 6's fallback.
pub mod feed_peer;
// Which ways to read one author's feed, and in what order. A PRIORITY LIST, not
// a choice between two transports: a publisher may serve their feed at only one
// of the two, so an empty answer from one leg is not evidence about the other.
// The ordering input a publisher would use to state a preference does not exist
// in the convention — measured, and routed as `A-43`.
pub mod feed_route;
// §6's gatherer — consume from N sources and PUBLISH the result, which is the
// one act that makes aggregation aggregatable. Carries `D20`'s two closure
// preconditions (byte preservation; author-anchored evidence surviving
// detachment from the author's root) and the two findings building it produced.
pub mod feed_mirror;
// The SOURCE `feed_mirror` never had: somebody else's published tree, read
// through the real signed consumer, so a gather can be a verb rather than a
// decision. Native-only, and it reads a DIRECTORY — this tree has no native
// HTTP client, which its module doc states first because it bounds the verb.
pub mod feed_gather;
pub mod program_host;
