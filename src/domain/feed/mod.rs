//! `APP-CONVENTION-FEED` v0.3 — the entry, the index, the collection, the
//! mirror and the subscription record.
//!
//! **All seven of the convention's types**: `app/feed/{entry, index-head,
//! index-page, collection, mirror, mirror-page, follow}`.
//!
//! ⚠ **This paragraph said "four of six" until 2026-09-15, and it was stale by
//! two revisions in a way that cost somebody else a wrong number.** It named
//! `mirror` as *"deliberately not here"* while `FEED_MIRROR_TYPE` was defined
//! twenty lines below the sentence and `feed_mirror.rs` was 1,417 lines;
//! `entity-core-papers` read it and reported *"four of six"* — their conclusion
//! was right and their evidence was a drifted artifact (arch's
//! `ROUTING-2026-09-15-g` §4.3). **The rule this earns: a module doc that
//! enumerates what a module does NOT contain has to be re-read whenever the
//! module grows, and nothing enforces that** — an enumeration of absences is a
//! claim about code nobody has written yet, which is the same shape as
//! `code_only`'s *"the two false positives this census can actually produce"*.
//! Prefer *"all N"* over a list of exclusions, and when an exclusion is real,
//! say what would retire it.
//!
//! The one thing still deliberately absent is a **consumer** for some of this,
//! not a type: `collection` has one as of the composer
//! ([`crate::domain::feed::feed_compose`]), and `mirror`'s republication path is
//! `feed_mirror.rs` with `tests/mirror_byte_fidelity.rs` gating its rule 1.
//!
//! ## Three properties everything else is derived from
//!
//! §1: **the author is the namespace**, **the unit of addressing is the unit of
//! verification**, and **an entry that travels verifies alone**. The first two
//! are what this module implements; the third is why [`FeedEntry`] keeps an
//! `author` field where [`crate::domain::share::Share`] dropped its `from`.
//!
//! **That difference looks like an inconsistency between two conventions and is
//! not.** A share is read *in the publisher's tree*, so §4 of SHARE makes the
//! namespace the fact and a `from` field a stranger's self-declared claim about
//! their own identity — we deleted it. **An entry travels** (§6's mirror), and a
//! mirrored entry read out of a gatherer's tree has no namespace to consult, so
//! `author` is the term that survives the journey. `FEED-R1` is what keeps it
//! honest: an entry found under one peer's namespace claiming a different
//! author is **invalid**, and [`FeedEntry::from_entity`] takes the namespace as
//! an argument and refuses. *Carry a fact the structure supplies only where the
//! structure stops supplying it.*
//!
//! ## What a body is, and the blocker that was not one
//!
//! `body` is an `embed-node` **carried inline** — [`crate::base::embed`], the INPUT
//! surface. **No separate `Embed` entity is required for an entry**: a text post
//! is an inline payload, an image post is a pointer payload, and both are one
//! field of one entity. Only the `child` arm names a separate entity, and it is
//! optional. This was read as a blocker on EMBED's sequencing for two weeks and
//! never was one — arch `d1583f3`, *"the entry body was never blocked:
//! embed-node named the wrong surface."* Do not re-derive it.
//!
//! ## Each site declares which reference atom it takes, and the pinned ones do
//! not widen
//!
//! §2.2.1 is a table, and it is the reason [`EntityRef::is_pinned`] exists:
//!
//! | site | accepts | why |
//! |---|---|---|
//! | `reply.root`, `reply.parent` | **pinned only** (`FEED-R6`) | a reply must not become as trustworthy as whatever currently answers a location, and a parent must not be editable underneath its replies |
//! | `prev` | a bare `content-hash` | an append-only commitment to a *specific* predecessor is meaningless against a moving target |
//! | `context`, `attachments` | either | *"part of a topic"* is often a maintained index; an attached *living* document is the case the live shape exists for |
//! | `index-page.entries` | **pinned only** | typed `reference`, §4.2 |
//!
//! **A live reference in a pinned site is refused, not silently accepted** —
//! [`FeedError::LiveReferenceWherePinRequired`], and it is a carve-out out of
//! §2.6's MUST-ignore in the same family as EMBED's two.
//!
//! ## `reply` carries `root` as well as `parent`, and the second field is
//! load-bearing
//!
//! With `parent` alone, assembling a conversation is a hop-by-hop walk and **one
//! unreachable author truncates everything below them**. `root` lets any holder
//! of any entry name the whole conversation in one step. **A conversation needs
//! no genesis entity: the root entry *is* the conversation.**
//!
//! `context` is **not** `reply`. `reply` says *this answers that*; `context`
//! says *this belongs with that*. Collapsing them makes *"replied to"*
//! unrenderable.
//!
//! ## `created_at` is not an ordering authority, and this module does nothing
//! about it on purpose
//!
//! §2.3.2 / `FEED-R8`: a reader **MUST NOT** rely on it for correctness and
//! **MUST NOT reject an entry for an implausible timestamp**. So there is no
//! validation here, and
//! [`an_implausible_created_at_is_not_a_reason_to_reject_an_entry`] asserts the
//! absence — because *"we do not check X"* is exactly the kind of claim a later
//! author repairs into a bug.
//!
//! [`an_implausible_created_at_is_not_a_reason_to_reject_an_entry`]: self::tests
//!
//! ## ✅ The cursor is not a field here, and its absence is normative
//!
//! **RESOLVED v0.3 — and the resolution is that the contradiction was real and
//! the declared field was the wrong half.** We used to emit §2.4's
//! `? cursor: content-hash` and route the contradiction with §4.4's
//! `{page, applied}`, on `G-PIN-4`'s rule that whatever publishes first is the
//! baseline: inventing a map would have made us the baseline for a shape the
//! spec did not declare. That was the right call on the evidence and it held for
//! exactly as long as it needed to. v0.3 **removed the field**, and the removal
//! note gives our own argument back to us — *"the field was simultaneously the
//! declared one and the wrong shape, and an implementation building to the
//! declaration got a cursor that breaks on edit."*
//!
//! ⛔ **`FEED-R35` is a MUST NOT: publish a reader's cursor position in any
//! record this convention defines.** So the field is gone from [`Follow`] — not
//! defaulted, not deprecated, **absent**, because a struct that can still hold
//! one is a struct somebody can still fill in. The position lives in
//! [`crate::domain::feed::feed_read::Cursor`], which has no `to_entity` and is in the reader
//! rather than in this codec for exactly that reason.
//!
//! **Reading an old one is a different question and V7 §2.6 answers it:** a
//! v0.2 record in a reader's own tree may carry `cursor`, and an unknown field
//! is skipped **silently**. R35 governs publishing, carves no exception out of
//! §2.6, and there is no emitter to name — the record is the reader's own
//! historical write. Pinned by
//! [`a_v0_2_follow_record_still_decodes_and_its_position_does_not_come_back`].
//!
//! [`a_v0_2_follow_record_still_decodes_and_its_position_does_not_come_back`]: self::tests
//!
//! ## The detached signature is `FEED-R2` and is NOT built here
//!
//! §1.1: an entry MUST be individually signed as a **separate**
//! `system/signature` entity at `/{author}/system/signature/{hex(entry_hash)}`.
//! The path builder is the kernel's ([`entity_hash::invariant_signature_path`])
//! and the emitter exists ([`crate::domain::content_site::registry_publish`]'s
//! `sign_detached`, at the same invariant pointer for registry bindings), so
//! `FEED-R2` is a loop rather than a design — **and it is phase 2b's loop, not
//! this module's.** A format module that signed nothing while claiming `FEED-R2`
//! would be the shape this repo calls *recording a gap is what makes it look
//! handled.*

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
// The consumer half — an author's index walked, their entries fetched, and
// FEED-R4's attribution attached to each one separately. **Not** native-only:
// it split out of `feed_publish` precisely because that gate was hiding a
// synchronous `TreeSource` in a codebase where every real source is async.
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



// The page's legs and passes for a feed (B-324 4e).
pub mod feed_keep;
// B-324 4d: a feed made current through the one entry point and held, end to end.
#[cfg(test)]
mod feed_current_tests;

// The records moved to `feed-host` (B-324 slice 4c); every `domain::feed::` path still resolves.
pub use entity_browser_feed_host::records::*;
