//! `feed_route` — **which ways to read one author's feed, in what order.**
//!
//! Not *live or published*. A **priority list**, and the list is mostly decided
//! by what exists: a peer you are connected to who has never published is
//! readable one way, a publisher asleep behind a CDN the other, and most of the
//! time exactly one leg is available and there is no decision to make at all.
//!
//! ## Why this is a ladder and not a choice
//!
//! The author's two arms are not two implementations of one capability — they are
//! two *deployments*, and a publisher picks between them for reasons a reader
//! cannot see. The operator's framing, which is the design:
//!
//! > *You may always only publish one or the other if you know you're providing
//! > data or a service that either requires live, or that would crash you if you
//! > tried to do it live because you can't support the load — so you'd publish
//! > to a CDN.*
//!
//! So the reader's job is not to pick the "right" transport, it is to **try what
//! is there** and to say which one answered.
//!
//! ## The third leg is a different KIND of leg — [`Leg::Mirror`]
//!
//! A gatherer's republication (`APP-CONVENTION-FEED` §6) is not a third way to
//! reach the author; it is **somebody else's reading of them**, and §6.2 places it
//! as *"one leg of an ordered source set… not a replacement for the author."* Two
//! consequences worth having in one place:
//!
//! - **It goes last** and the reason is authority, not latency. A mirror can only
//!   ever be *short* — §6.1 rule 2 gives it no way to claim otherwise — so
//!   preferring it over a reachable author trades a complete answer for a partial
//!   one. The cost argument that makes mirrors worth having (one root check
//!   instead of 500) is about a **batch no-op check across many authors**, a
//!   different operation from reading one author's feed.
//! - **What it carries is not who wrote it.** `DX-R13` / §6.1 rule 3: attribution
//!   follows each entry's own detached signature, always, and a surface naming the
//!   gatherer as the author is non-conformant. The leg name reaches the log and
//!   the *"via"* line; it never reaches a byline.
//!
//! ## ⚠ A publisher cannot state a preference today, and that is measured
//!
//! The obvious next question — *can the peer publish which they would rather be
//! read over?* — has a measured answer: **no mechanism exists.**
//! `APP-CONVENTION-FEED`'s only use of the word *live* is §2.2's
//! **live-reference** atom, which is about whether a *reference inside an entry*
//! is pinned to a hash or resolved fresh — a different axis entirely, and one
//! that says nothing about how the feed itself should be reached. §4.2's
//! `index-head` carries `latest`, `page_size`, `updated_at`, `oldest`; there is
//! no field for this, and `/entity-deployment.json` is the **deployer's**
//! statement about a domain rather than a **publisher's** about their own feed.
//!
//! [`Preference`] therefore has one variant. It exists as a **named parameter
//! rather than an absence**, so the day a ruling lands the ordering function
//! grows an arm instead of the callers growing a branch. Routed to arch as
//! `A-43`; nothing is invented here.
//!
//! ## The default order, and the argument against it
//!
//! With nothing declared, **live is tried first**: a connection proves the
//! author is up *now*, and is the fresher of the two by construction.
//!
//! **The honest cost, stated rather than buried:** the live leg is today the
//! weaker read. A feed index is a *publish* artifact — `plan_index` builds the
//! head and pages into the out-dir and nothing writes them into the tree — so a
//! live read falls through to §4.3 rule 6's prefix enumeration, which
//! **reconstructs** the order from each entry's `created_at` where the published
//! leg **reads** the order the author wrote. §4.5 makes that order authored, so
//! the two can legitimately differ. Preferring live is therefore preferring
//! freshness over fidelity until the index lives in the tree, which is the fix
//! that removes the trade rather than balancing it.

use std::fmt;

/// One way to reach an author's feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leg {
    /// Over a live connection to the author themselves.
    Live,
    /// Over their published tree, served at this origin.
    Published(String),
    /// Over a **gatherer's** mirror of this author — `APP-CONVENTION-FEED` §6.
    ///
    /// ⭐ **The third leg is not a third transport.** Live and published are two
    /// deployments of *the author*; this is somebody else's republication of what
    /// they gathered, and §6.2 is explicit that it is *"one leg of an ordered
    /// source set, alongside the author's live peer and the author's own published
    /// origin"* — **not a replacement for the author**, which is why it is last in
    /// [`plan`]'s default order.
    ///
    /// What it buys is cost. A reader following 500 authors directly pays a signed
    /// root check per author; one following a peer who mirrors them pays **one**,
    /// because the witness is that gatherer's root and one root covers every
    /// mirror under it. That is the 250× argument, and it is arithmetic over a
    /// measured no-op rather than a measurement — nobody has built a 500-follow
    /// reader on either seat.
    Mirror {
        /// Whose republication this is. **Never rendered as the author of
        /// anything** (§6.1 rule 3 / `DX-R13`) — it names who to ask, and
        /// attribution comes off each entry's own signature.
        gatherer: String,
        /// Where the gatherer's tree is served.
        origin: String,
    },
}

impl Leg {
    /// [`Leg::Mirror`]'s word, as a constant.
    ///
    /// **So a predicate can ask *"was this a mirror leg?"* from an [`Attempt`],
    /// which keeps only the name.** Spelled once here beside [`Self::name`], and
    /// `the_mirror_leg_name_constant_matches_the_variant` holds the two
    /// together — the pair is the kind that drifts apart silently and then
    /// re-enables a sentence somebody deliberately disabled.
    pub const MIRROR: &'static str = "mirror";

    /// The stable word for this leg — a log field and an i18n key suffix.
    ///
    /// **Not `Display`**, which would have to render the origin: a name that
    /// varies by deployment cannot key a translated string. The same argument
    /// applies to the gatherer's peer id.
    pub fn name(&self) -> &'static str {
        match self {
            Leg::Live => "live",
            Leg::Published(_) => "published",
            Leg::Mirror { .. } => "mirror",
        }
    }
}

impl fmt::Display for Leg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Leg::Live => write!(f, "live"),
            Leg::Published(origin) => write!(f, "published at {origin}"),
            Leg::Mirror { gatherer, origin } => {
                write!(f, "mirrored by {gatherer} at {origin}")
            }
        }
    }
}

/// What the publisher said about how they would rather be read.
///
/// One variant, deliberately — see the module doc. **Do not add speculative
/// arms**: a variant nothing can construct is a branch no gate can reach, and
/// the ruling that creates the second one will also say what it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preference {
    /// No mechanism exists for a publisher to say. Today this is every author.
    #[default]
    Unstated,
}

/// The legs to try, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub legs: Vec<Leg>,
}

impl Route {
    /// There is no way to reach this author at all: not connected, and no origin
    /// registered for them.
    ///
    /// **Its own predicate rather than `legs.is_empty()` at each call site** —
    /// the surface renders a different sentence for it, and a caller that
    /// open-codes the emptiness check is one refactor away from rendering
    /// *"they have posted nothing"* for somebody we never asked.
    pub fn is_unreachable(&self) -> bool {
        self.legs.is_empty()
    }
}

/// A peer who republishes this author, and where their tree is served.
///
/// ⚠ **Where this list comes from is an open question, and the honest answer
/// today is nowhere.** §6 gives a reader no way to learn that a gatherer exists:
/// §6.0.1 makes a mirror's address *derivable* once you know **whose** mirror you
/// want, and nothing names the gatherers. So the product passes an empty slice —
/// the mechanism is built and gated, and the discovery half is routed rather than
/// invented here, because whichever shape publishes first becomes the baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gatherer {
    pub peer_id: String,
    pub origin: String,
}

/// Build the reading order for one author.
///
/// `connected` comes from the kernel read-model
/// ([`crate::adapters::connectivity::peer_liveness::liveness_of`]), never from an app-tier belief —
/// AP12/D8 refuses a fourth parallel liveness store and this is not going to be
/// the fifth. `origin` comes from
/// [`origins::get_origin`](crate::domain::content_site::origins::get_origin), the
/// accessor that resolves supersession, so a retired publisher's origin cannot
/// enter a route (AP54). `mirrors` is [`Gatherer`] — read its note before
/// wondering why every caller in the product passes `&[]`.
pub fn plan(
    connected: bool,
    origin: Option<&str>,
    mirrors: &[Gatherer],
    pref: Preference,
) -> Route {
    let mut legs = Vec::new();
    match pref {
        Preference::Unstated => {
            if connected {
                legs.push(Leg::Live);
            }
            if let Some(o) = origin {
                legs.push(Leg::Published(o.to_string()));
            }
            // ⭐ **Mirrors go LAST, and the reason is authority rather than
            // cost.** §6.2: a mirror *"is not a replacement for the author"* — it
            // can only ever be short, and a gatherer's view of what somebody
            // posted is evidence about the gatherer's reading, not about the
            // author's writing. The cost argument (one root check instead of 500)
            // is real and is about a **batch no-op check across many authors**,
            // which is a different operation from reading one author's feed; it
            // does not license preferring a stranger's copy over the author when
            // the author is right there.
            for g in mirrors {
                legs.push(Leg::Mirror {
                    gatherer: g.peer_id.clone(),
                    origin: g.origin.clone(),
                });
            }
        }
    }
    Route { legs }
}

// ---------------------------------------------------------------------------
// Reducing what the legs said
// ---------------------------------------------------------------------------

/// Why a leg did not return entries.
///
/// **Two facts, and a `String` could not hold the difference.** The reader has
/// to tell *we could not look* from *we looked and they publish no feed*, and
/// the second is not a fault at all. This is the same three-state discipline
/// `FeedSource::list` and `FeedSource::blob` carry one layer down, for the same
/// stated reason: sniffing a message for it is what the typed error exists to
/// stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegError {
    /// **The source answered and there is no feed to read there.**
    ///
    /// Counts as an *answer* in [`reduce`], so a route whose only leg says this
    /// resolves to [`Resolution::NoPosts`] rather than [`Resolution::Failed`] —
    /// B-17, and the operator's ruling is quoted on
    /// [`crate::domain::feed::feed_read::FeedReadError::NoFeedPublished`].
    NoFeed(String),
    /// We could not read this leg. The ordinary fallback case.
    Failed(String),
}

impl LegError {
    /// The detail, whichever kind this is — for the log line and the second
    /// line of a panel, never for a verdict.
    #[cfg_attr(not(test), allow(dead_code))] // for the log line; only tests read it today
    pub fn detail(&self) -> &str {
        match self {
            LegError::NoFeed(d) | LegError::Failed(d) => d.as_str(),
        }
    }
}

/// What one leg came back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptOutcome {
    /// The leg answered and carried posts.
    Entries(usize),
    /// The leg answered and the author has nothing there. **A real answer**, and
    /// the reason the ladder does not stop here — see [`reduce`].
    ///
    /// ⚠ **This is the strong empty**: the leg *enumerated* and found nothing.
    /// Only a source that can enumerate can produce it, which today is the live
    /// leg. Do not render it with [`Self::NoFeed`]'s words or the other way
    /// about — see [`no_feed_only`].
    Empty,
    /// The leg answered, and there is **no feed published** there to read.
    ///
    /// **The weak empty, and the distinction is the whole of B-17.** We learned
    /// that this source serves no feed index; we did *not* learn that the author
    /// has written nothing. A surface may say *"they do not publish a feed
    /// here"* and may not say *"they have posted nothing"* — the second is a
    /// claim about somebody's work made on a check we did not run.
    NoFeed(String),
    /// The leg could not be read.
    Failed(String),
}

/// One leg's result, for the log and for the detail line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub leg: &'static str,
    pub outcome: AttemptOutcome,
}

/// How a whole route resolved. **Four facts, and they go to four different
/// sentences** — the rule this repo has paid for repeatedly (AP40): a person
/// told *"this publisher has not posted anything"* about a publisher we could
/// not reach has been given a claim about somebody else's behaviour in place of
/// a report about ours.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolution<T> {
    /// Posts, and **the leg that supplied them, whole**.
    ///
    /// ⭐ **It carries the `Leg` rather than its `name()` because a mirror leg
    /// has a fact the name cannot hold: WHOSE reading this is.** §6.1 rule 3
    /// makes the gatherer's peer id something a surface must never put in a
    /// byline — and the *via* line is the one place it may legitimately appear,
    /// so a resolution that could say *"mirrored"* and not *"by whom"* would
    /// leave a reader unable to judge a view they have been told is partial by
    /// construction. `name()` is still the i18n key suffix; this is the value it
    /// projects from.
    Served { leg: Leg, entries: Vec<T> },
    /// At least one leg answered, and no leg had anything. The attempts are
    /// carried because *"we asked both and they have nothing"* and *"we asked
    /// one, they have nothing, and the other we could not check"* are different
    /// statements and the second must not be able to wear the first's words.
    NoPosts { attempts: Vec<Attempt> },
    /// Every leg failed. Nothing is known about whether this author has posted.
    Failed { attempts: Vec<Attempt> },
    /// There were no legs: no connection and no known origin.
    Unreachable,
}

/// Reduce the legs' results to one outcome.
///
/// ## The stopping rule, and the case it exists for
///
/// **First non-empty wins. An EMPTY answer does not stop the ladder.**
///
/// That looks wrong for about ten seconds — a leg answered, so why ask another?
/// Because *an empty answer from one leg is not evidence about a different one*,
/// and the ladder exists precisely because a publisher may serve their feed at
/// only one of the two. A live peer whose tree carries no index and no entries
/// and a published tree carrying a year of posts is not a hypothetical: it is
/// what a publisher who *"can't support the load, so publishes to a CDN"* looks
/// like from the reader's side, and stopping at the first empty leg would report
/// *"this author has posted nothing"* to somebody one hop from a year of posts.
///
/// That is AP54's family — the product had the fact and told the wrong surface —
/// and it is cheap to get wrong here because the wrong version is the simpler
/// one.
///
/// **A FAILED leg does not stop it either**, for the ordinary reason: that is
/// what a fallback is.
///
/// ## A `NoFeed` leg ANSWERED — B-17
///
/// [`LegError::NoFeed`] counts toward *somebody answered*, so a route whose legs
/// all say it reduces to [`Resolution::NoPosts`] and not to
/// [`Resolution::Failed`]. Two things follow, and both were user-visible bugs:
/// the panel stops saying *"✗ this feed could not be read"* about an ordinary
/// publisher who does not feed, and — because only a `Failed` arms the backoff
/// in [`crate::domain::feed::feed_fetch::FeedState::done`] — the surface stops re-walking
/// their origin every 4 seconds for the life of the window.
pub fn reduce<T>(results: Vec<(Leg, Result<Vec<T>, LegError>)>) -> Resolution<T> {
    if results.is_empty() {
        return Resolution::Unreachable;
    }
    let mut attempts = Vec::with_capacity(results.len());
    let mut served: Option<(Leg, Vec<T>)> = None;
    let mut any_answered = false;

    for (leg, result) in results {
        let name = leg.name();
        match result {
            Ok(entries) if entries.is_empty() => {
                any_answered = true;
                attempts.push(Attempt { leg: name, outcome: AttemptOutcome::Empty });
            }
            Ok(entries) => {
                any_answered = true;
                attempts.push(Attempt { leg: name, outcome: AttemptOutcome::Entries(entries.len()) });
                if served.is_none() {
                    served = Some((leg, entries));
                }
            }
            // **An answer, not a fault.** The origin was reached; it has no
            // feed. See the section above.
            Err(LegError::NoFeed(detail)) => {
                any_answered = true;
                attempts.push(Attempt { leg: name, outcome: AttemptOutcome::NoFeed(detail) });
            }
            Err(LegError::Failed(detail)) => {
                attempts.push(Attempt { leg: name, outcome: AttemptOutcome::Failed(detail) });
            }
        }
    }

    match served {
        Some((leg, entries)) => Resolution::Served { leg, entries },
        None if any_answered => Resolution::NoPosts { attempts },
        None => Resolution::Failed { attempts },
    }
}

/// Of a [`Resolution::NoPosts`]'s attempts: did **every** leg that answered say
/// *there is no feed here*, with none of them having enumerated?
///
/// **The predicate the surface branches on, living here rather than in the
/// renderer**, because it decides between two sentences that must not be able to
/// wear each other's words:
///
/// - `true` → *this publisher does not publish a feed at their origin.* All we
///   established is the absence of an index.
/// - `false` → at least one leg **enumerated and found nothing**, which is the
///   stronger and narrower *they have not posted*.
///
/// A mixed route (live enumerated empty, published has no index) is `false`: the
/// live leg really did look, and its answer is the better-founded one.
///
/// ⛔ **Only one of the AUTHOR's own legs can make this claim.** A mirror leg
/// answering *"I have not gathered them"* ([`crate::domain::feed::feed_mirror::MirrorReadError::NoMirror`])
/// is a fact about the **gatherer**, and letting it satisfy this predicate would
/// put *"this publisher does not publish a feed"* on screen on the strength of a
/// stranger's filing cabinet — §6.2's *"not a replacement for the author"*
/// pointed at a sentence instead of at an ordering. A mirror-only route is
/// unreachable in the product today ([`Gatherer`]'s note) and has no wording of
/// its own yet; it is named on B-17's row rather than borrowing this one.
pub fn no_feed_only(attempts: &[Attempt]) -> bool {
    let mut saw_author_no_feed = false;
    for a in attempts {
        match &a.outcome {
            // A gatherer's "I have not gathered them" is not the author's
            // "I do not publish a feed" — see this function's doc.
            AttemptOutcome::NoFeed(_) if a.leg == Leg::MIRROR => {}
            AttemptOutcome::NoFeed(_) => saw_author_no_feed = true,
            // A leg that enumerated, or that carried posts, outranks it.
            AttemptOutcome::Empty | AttemptOutcome::Entries(_) => return false,
            // A leg we could not read establishes nothing either way and must
            // not promote the weak claim to the strong one.
            AttemptOutcome::Failed(_) => {}
        }
    }
    saw_author_no_feed
}

/// The detail lines of every leg that did not answer with entries — the second
/// line of a panel, never the verdict.
///
/// **Both error kinds, because a `NoPosts` can carry a `Failed` attempt** (one
/// leg had no feed, the other 504'd) and a reader looking at *"no feed here"*
/// with an unchecked leg behind it is owed the unchecked leg.
pub fn attempt_details(attempts: &[Attempt]) -> String {
    attempts
        .iter()
        .filter_map(|a| match &a.outcome {
            AttemptOutcome::Failed(d) | AttemptOutcome::NoFeed(d) => Some(format!("{}: {d}", a.leg)),
            AttemptOutcome::Empty | AttemptOutcome::Entries(_) => None,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One line per leg, for the D13 channel.
///
/// **Every resolution reports, including the ordinary one.** A surface that
/// logs only when something went wrong cannot be told from one that never ran —
/// the lesson `window_hydration::report` was built on, where the entire healthy
/// path was silent and a window said how it resolved only when it adopted.
pub fn describe<T>(author: &str, resolution: &Resolution<T>) -> String {
    match resolution {
        Resolution::Served { leg, entries } => {
            // `Leg`'s `Display`, not `name()` — the log is where *"mirrored by
            // G at O"* belongs, and it was previously the bare word "mirror".
            format!("feed-route: {author} served {} entries via {leg}", entries.len())
        }
        // **Two sentences, because `no_feed_only` is two different facts.** The
        // log is the D13 channel and the place a session reconstructs what the
        // reader was told, so it may not flatten the distinction the panel is
        // required to make.
        Resolution::NoPosts { attempts } if no_feed_only(attempts) => {
            format!(
                "feed-route: {author} publishes no feed on any leg that answered — {}",
                render_attempts(attempts)
            )
        }
        Resolution::NoPosts { attempts } => {
            format!("feed-route: {author} has no posts — {}", render_attempts(attempts))
        }
        Resolution::Failed { attempts } => {
            format!("feed-route: {author} unreadable — {}", render_attempts(attempts))
        }
        Resolution::Unreachable => {
            format!("feed-route: {author} has no route — not connected and no origin registered")
        }
    }
}

fn render_attempts(attempts: &[Attempt]) -> String {
    attempts
        .iter()
        .map(|a| match &a.outcome {
            AttemptOutcome::Entries(n) => format!("{}={n}", a.leg),
            AttemptOutcome::Empty => format!("{}=empty", a.leg),
            // Distinct from `empty` in the log too — the two are a different
            // claim, and a session reading this line is doing so because
            // somebody disputed what the screen said.
            AttemptOutcome::NoFeed(d) => format!("{}=nofeed({d})", a.leg),
            AttemptOutcome::Failed(d) => format!("{}=failed({d})", a.leg),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- plan -------------------------------------------------------------

    #[test]
    fn a_connected_author_with_no_origin_is_read_live() {
        assert_eq!(plan(true, None, &[], Preference::Unstated).legs, vec![Leg::Live]);
    }

    #[test]
    fn an_author_we_are_not_connected_to_is_read_from_their_origin() {
        assert_eq!(
            plan(false, Some("https://e.example"), &[], Preference::Unstated).legs,
            vec![Leg::Published("https://e.example".into())]
        );
    }

    /// The operator's default: a connection proves they are up now.
    #[test]
    fn with_both_available_live_is_tried_first_and_published_is_the_fallback() {
        assert_eq!(
            plan(true, Some("https://e.example"), &[], Preference::Unstated).legs,
            vec![Leg::Live, Leg::Published("https://e.example".into())]
        );
    }

    /// ⭐ **Every one of the author's own legs outranks every mirror** (§6.2 —
    /// *"not a replacement for the author"*).
    ///
    /// The tempting order is the other one: a mirror is the **cheap** leg, and a
    /// reader following 500 people would rather pay one root check than 500. That
    /// argument is about a batch no-op check across many authors; applied to
    /// reading *one* author it trades a complete answer for one that can only ever
    /// be short, from a peer with no authority over the subject.
    ///
    /// Asserted as an **order over the whole list**, not as *"mirror is not
    /// first"* — with three legs the weaker assertion passes an implementation
    /// that puts a mirror between the two author legs.
    #[test]
    fn a_gatherers_mirror_is_tried_after_every_one_of_the_authors_own_legs() {
        let mirrors = vec![
            Gatherer { peer_id: "2FirstGatherer".into(), origin: "https://g1.example".into() },
            Gatherer { peer_id: "2SecondGatherer".into(), origin: "https://g2.example".into() },
        ];
        let legs = plan(true, Some("https://e.example"), &mirrors, Preference::Unstated).legs;
        assert_eq!(
            legs,
            vec![
                Leg::Live,
                Leg::Published("https://e.example".into()),
                Leg::Mirror {
                    gatherer: "2FirstGatherer".into(),
                    origin: "https://g1.example".into()
                },
                Leg::Mirror {
                    gatherer: "2SecondGatherer".into(),
                    origin: "https://g2.example".into()
                },
            ],
            "a mirror was tried before one of the author's own legs"
        );
        // And a mirror alone is a route: an author we cannot reach at all is still
        // readable through somebody who gathered them, which is most of why §6
        // exists.
        let only = plan(false, None, &mirrors[..1], Preference::Unstated);
        assert!(!only.is_unreachable(), "a gathered author was reported unreachable");
        assert_eq!(only.legs.len(), 1);
    }

    /// **Not `legs.is_empty()` at the call site** — the surface that renders
    /// this says something no other outcome says.
    #[test]
    fn no_connection_and_no_origin_is_unreachable_rather_than_an_empty_feed() {
        let route = plan(false, None, &[], Preference::Unstated);
        assert!(route.is_unreachable());
        assert!(!plan(true, None, &[], Preference::Unstated).is_unreachable());
    }

    // -- reduce -----------------------------------------------------------

    fn ok(n: usize) -> Result<Vec<u8>, LegError> {
        Ok((0..n as u8).collect())
    }
    fn err(d: &str) -> Result<Vec<u8>, LegError> {
        Err(LegError::Failed(d.to_string()))
    }
    /// The origin answered and there is no feed there — B-17.
    fn nofeed() -> Result<Vec<u8>, LegError> {
        Err(LegError::NoFeed("no head at the pinned key, and this source cannot enumerate".into()))
    }

    #[test]
    fn the_first_leg_that_carries_posts_serves_them_and_names_itself() {
        let r = reduce(vec![(Leg::Live, ok(3)), (Leg::Published("o".into()), ok(9))]);
        match r {
            Resolution::Served { leg, entries } => {
                assert_eq!(leg.name(), "live");
                assert_eq!(entries.len(), 3, "the second leg must not overwrite the first");
            }
            other => panic!("{other:?}"),
        }
    }

    /// ⭐ **The whole reason this is a ladder.** A live peer with nothing in
    /// their tree and a published tree full of posts is what a publisher who
    /// serves from a CDN looks like from here. Stopping at the empty leg reports
    /// *"they have posted nothing"* one hop from a year of posts.
    #[test]
    fn an_empty_answer_does_not_stop_the_ladder() {
        let r = reduce(vec![(Leg::Live, ok(0)), (Leg::Published("o".into()), ok(4))]);
        match r {
            Resolution::Served { leg, entries } => {
                assert_eq!(leg.name(), "published");
                assert_eq!(entries.len(), 4);
            }
            other => panic!("an empty first leg swallowed the feed: {other:?}"),
        }
    }

    #[test]
    fn a_failed_leg_falls_through_to_the_next_one() {
        let r = reduce(vec![(Leg::Live, err("no route to peer")), (Leg::Published("o".into()), ok(2))]);
        assert!(matches!(r, Resolution::Served { leg: Leg::Published(_), .. }));
    }

    /// *"We asked and they have nothing"* is a claim about the author.
    #[test]
    fn every_leg_answering_empty_is_no_posts() {
        let r = reduce(vec![(Leg::Live, ok(0)), (Leg::Published("o".into()), ok(0))]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert_eq!(attempts.len(), 2);
                assert!(attempts.iter().all(|a| a.outcome == AttemptOutcome::Empty));
            }
            other => panic!("{other:?}"),
        }
    }

    /// *"We could not look"* is a claim about **us**, and must never be able to
    /// render as the sentence above.
    #[test]
    fn every_leg_failing_is_not_the_same_fact_as_no_posts() {
        let r = reduce(vec![(Leg::Live, err("403")), (Leg::Published("o".into()), err("504"))]);
        match r {
            Resolution::Failed { attempts } => {
                assert_eq!(attempts.len(), 2);
                assert!(matches!(attempts[0].outcome, AttemptOutcome::Failed(_)));
            }
            other => panic!("a total failure rendered as a fact about the author: {other:?}"),
        }
    }

    /// The mixed case, and the reason `NoPosts` carries its attempts: one leg
    /// answered honestly and the other was never established, so the detail has
    /// to survive into the report even though the verdict is the same word.
    #[test]
    fn one_leg_empty_and_one_failed_is_no_posts_that_still_carries_the_failure() {
        let r = reduce(vec![(Leg::Live, ok(0)), (Leg::Published("o".into()), err("504"))]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert_eq!(attempts[0].outcome, AttemptOutcome::Empty);
                assert!(
                    matches!(&attempts[1].outcome, AttemptOutcome::Failed(d) if d == "504"),
                    "the unchecked leg was dropped from the report"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    // -- B-17: a publisher who does not feed ------------------------------

    /// ⭐ **The whole of B-17.** A publisher with no feed index is an ordinary
    /// publisher who does not post, not a read that failed. Before this, the
    /// only leg erred and the route resolved `Failed`, which rendered
    /// *"✗ This feed could not be read"* plus our own two mechanisms — and armed
    /// a 4-second re-walk of their origin for the life of the window.
    #[test]
    fn a_publisher_with_no_feed_is_an_answer_and_not_a_failure() {
        let r = reduce(vec![(Leg::Published("o".into()), nofeed())]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert!(no_feed_only(&attempts), "the narrow sentence was not selected");
                assert!(matches!(attempts[0].outcome, AttemptOutcome::NoFeed(_)));
            }
            other => panic!("an ordinary non-poster rendered as a failure: {other:?}"),
        }
    }

    /// The falsifier for the one above: a leg we genuinely could not read must
    /// **still** be a failure, or the fix has turned every outage into
    /// *"they don't publish a feed"* — which is AP54 in the other direction.
    #[test]
    fn a_leg_we_could_not_read_is_still_a_failure_and_not_a_missing_feed() {
        let r = reduce(vec![(Leg::Published("o".into()), err("504"))]);
        match r {
            Resolution::Failed { attempts } => {
                assert!(!no_feed_only(&attempts), "an outage claimed they publish no feed");
            }
            other => panic!("{other:?}"),
        }
    }

    /// **A `NoFeed` leg does not stop the ladder either**, which is the case the
    /// operator described: somebody readable live who has not published a CDN
    /// feed. Stopping here would hide the live leg's posts.
    #[test]
    fn a_leg_with_no_feed_falls_through_to_one_that_has_posts() {
        let r = reduce(vec![(Leg::Published("o".into()), nofeed()), (Leg::Live, ok(3))]);
        match r {
            Resolution::Served { leg, entries } => {
                assert_eq!(leg.name(), "live");
                assert_eq!(entries.len(), 3);
            }
            other => panic!("a missing published feed swallowed a live feed: {other:?}"),
        }
    }

    /// ⭐ **The mixed route picks the BETTER-FOUNDED sentence.** The live leg
    /// enumerated and found nothing — that is a real *they have not posted* —
    /// so the weaker *"they publish no feed"* must not win just by being present.
    #[test]
    fn a_leg_that_enumerated_empty_outranks_a_leg_with_no_feed() {
        let r = reduce(vec![(Leg::Live, ok(0)), (Leg::Published("o".into()), nofeed())]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert!(
                    !no_feed_only(&attempts),
                    "a leg that really enumerated was overridden by one that could not"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// An unreadable leg beside a no-feed leg: still the weak claim, because the
    /// failed leg established nothing. It must not promote to *"they have not
    /// posted"*, and it must not demote the whole route to `Failed` either.
    #[test]
    fn an_unreadable_leg_beside_a_missing_feed_promotes_neither_claim() {
        let r = reduce(vec![(Leg::Live, err("not granted")), (Leg::Published("o".into()), nofeed())]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert!(no_feed_only(&attempts));
                // …and the leg we could not read survives into the detail.
                let d = attempt_details(&attempts);
                assert!(d.contains("not granted"), "the unchecked leg was dropped: {d}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// `no_feed_only` on attempts that contain no `NoFeed` at all is `false` —
    /// the empty-route and all-empty cases must not fall into the B-17 sentence.
    /// The constant and the variant are a two-place spelling of one word.
    #[test]
    fn the_mirror_leg_name_constant_matches_the_variant() {
        let m = Leg::Mirror { gatherer: "2G".into(), origin: "https://g.example".into() };
        assert_eq!(m.name(), Leg::MIRROR);
    }

    /// ⛔ **A gatherer who has not gathered somebody may not say the author
    /// publishes no feed.** §6.2's *"not a replacement for the author"* applied
    /// to a sentence: the mirror leg answered, so the route is `NoPosts` rather
    /// than `Failed` — but the B-17 wording is the author's legs' to earn.
    #[test]
    fn a_mirror_that_has_not_gathered_them_does_not_speak_for_the_author() {
        let mirror = Leg::Mirror { gatherer: "2G".into(), origin: "https://g.example".into() };
        let r = reduce(vec![(mirror, nofeed())]);
        match r {
            Resolution::NoPosts { attempts } => {
                assert!(
                    !no_feed_only(&attempts),
                    "a gatherer's empty shelf rendered as the author's own deployment"
                );
            }
            other => panic!("an ordinary un-gathered subject rendered as a failure: {other:?}"),
        }
    }

    #[test]
    fn no_feed_only_is_false_when_nothing_said_it() {
        assert!(!no_feed_only(&[]));
        assert!(!no_feed_only(&[Attempt { leg: "live", outcome: AttemptOutcome::Empty }]));
    }

    #[test]
    fn the_two_no_posts_resolutions_do_not_render_the_same_line() {
        let enumerated = describe(
            "A",
            &Resolution::<u8>::NoPosts {
                attempts: vec![Attempt { leg: "live", outcome: AttemptOutcome::Empty }],
            },
        );
        let unfed = describe(
            "A",
            &Resolution::<u8>::NoPosts {
                attempts: vec![Attempt {
                    leg: "published",
                    outcome: AttemptOutcome::NoFeed("no head".into()),
                }],
            },
        );
        assert_ne!(enumerated, unfed, "the log flattened B-17's distinction");
        assert!(unfed.contains("nofeed"), "{unfed}");
    }

    #[test]
    fn no_legs_is_unreachable_and_never_a_failure() {
        let r: Resolution<u8> = reduce(vec![]);
        assert_eq!(r, Resolution::Unreachable);
    }

    // -- the report -------------------------------------------------------

    /// Every outcome speaks, including the ordinary one.
    #[test]
    fn all_four_resolutions_report_and_no_two_say_the_same_thing() {
        let lines = vec![
            describe("A", &Resolution::Served { leg: Leg::Live, entries: vec![1u8] }),
            describe(
                "A",
                &Resolution::<u8>::NoPosts {
                    attempts: vec![Attempt { leg: "live", outcome: AttemptOutcome::Empty }],
                },
            ),
            describe(
                "A",
                &Resolution::<u8>::Failed {
                    attempts: vec![Attempt {
                        leg: "published",
                        outcome: AttemptOutcome::Failed("504".into()),
                    }],
                },
            ),
            describe("A", &Resolution::<u8>::Unreachable),
        ];
        let distinct: std::collections::BTreeSet<&str> =
            lines.iter().map(|s| s.as_str()).collect();
        assert_eq!(distinct.len(), 4, "two resolutions render alike: {lines:#?}");
    }

    #[test]
    fn the_failing_legs_reason_reaches_the_report() {
        let line = describe(
            "A",
            &Resolution::<u8>::Failed {
                attempts: vec![Attempt {
                    leg: "live",
                    outcome: AttemptOutcome::Failed("not granted".into()),
                }],
            },
        );
        assert!(line.contains("not granted"), "{line}");
    }
}
