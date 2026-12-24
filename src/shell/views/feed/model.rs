//! Feed window model — **the reasoning; the catalog holds the wording.**
//!
//! Native and pure apart from the poller, which is why every decision this
//! surface makes is gated by `make test` rather than only through Selenium:
//! which key an attribution verdict renders under, what a press of Follow said,
//! and the difference between *"nobody selected"*, *"still loading"* and
//! *"this publisher has posted nothing"*.
//!
//! ## Session state, on purpose
//!
//! The **selection** (whose feed the panel is showing) and the **notice** (what
//! the last Follow press said) live in this struct and are not persisted. Who
//! you *follow* is durable and app-scoped ([`crate::domain::feed::feed_follows`]); which of
//! them you happen to be looking at is not a fact about the profile, and a
//! notice that survived a reload would be a stale answer to a question nobody
//! asked twice.
//!
//! **So this window never touches `window_state_path`**, which keeps it clear of
//! AP42's reused-slot hazard and out of the hydration census by construction
//! rather than by a row.
//!
//! ## The follow list is read per render (AP41)
//!
//! [`crate::domain::feed::feed_follows::list`] is a synchronous `tree_listing`, so it answers
//! from the per-prefix mirror. **Never cached here.** The window subscribes the
//! follows prefix, so a write marks it dirty and the next frame re-reads — the
//! `SettingsModel` shape, read-per-call and self-healing.

use crate::domain::feed::feed_follows::{self, FollowOutcome};
use crate::domain::feed::feed_gatherers::{self, AddOutcome};
use crate::domain::feed::feed_read::{Attribution, Unattributed};
use entity_sdk_feed::current::{read_held, HeldView, PassOutcome};
use entity_sdk::exchange::{SourceClass, Trigger};
use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::WindowId;

use super::output::{
    ComposeNotice, EntryRow, FeedOutput, FeedPanel, FollowRow, GathererRow, Notice, OwnPostRow, Via,
};

pub struct FeedModel {
    window_id: WindowId,
    /// The authors this window has asked a pass for this session (B-324 4e), each with the route the
    /// pass was built over. **Runtime**: the copy a pass produces is in the tree; this only stops an
    /// act from asking twice for one look. ⛔ Keyed by route, not by author alone (`B-350`): a pass
    /// asked before a write is kept is built without it, and a later act must see the route move.
    asked: std::collections::BTreeMap<String, crate::domain::feed::feed_keep::RouteKey>,
    selected: Option<String>,
    notice: Option<Notice>,
    /// What the last compose act was. **Session-only** — see
    /// [`super::output::FeedOutput::compose_notice`].
    compose_notice: Option<ComposeNotice>,
    /// ⭐ **Which pane is on screen, and it opens on `Read`.**
    ///
    /// **Session-only, and deliberately not persisted**: which pane a person is
    /// looking at is a view state, not a fact about the profile, and writing it
    /// down would put a UI preference in the durable tree for `D25` to then have
    /// to answer ownership questions about. Same reasoning as the selection.
    ///
    /// Held in the MODEL rather than in the DOM — every pane holds a text box
    /// somebody types into, and a repaint that moved them to a different pane
    /// (or collapsed the one they were in) is the failure `collapsible_header`
    /// exists to avoid, one atom over.
    tab: super::output::FeedTab,
    /// Has this session been told about the temporary identity and acknowledged
    /// it. **Session-only, and that is the honest scope** — a fresh tab is a
    /// fresh temporary identity, so a dismissal carried across tabs would be
    /// hiding a caveat about a peer the reader has not been told about yet.
    ///
    /// Only the **caveat** is dismissible. A refusal is not: it is the
    /// explanation for a control that is not there, and a missing control with
    /// no sentence beside it is the thing
    /// `a_withheld_composer_always_says_why` exists to refuse.
    caveat_dismissed: bool,
    /// The write behind [`Self::notice`] / [`Self::compose_notice`], **paired
    /// with the notice it is about**: drawn only while that notice is still the
    /// one shown, so a later notice is never covered by an earlier save.
    notice_saved: Option<(Notice, crate::shell::monitor::save_ack::Tracked)>,
    compose_saved: Option<(ComposeNotice, crate::shell::monitor::save_ack::Tracked)>,
    /// Marks the window dirty when a save reaches the disk.
    wake: Option<crate::adapters::entity::window_watch::DirtyFlag>,
    /// A long post whose body could not be kept, so its entry was never bound (`B-364`): set by
    /// [`feed_compose::keep_body_then_apply`]'s outcome, drawn as `Refused`.
    ///
    /// [`feed_compose::keep_body_then_apply`]: crate::domain::feed::feed_compose::keep_body_then_apply
    long_post_failed: std::rc::Rc<std::cell::Cell<bool>>,
}

impl FeedModel {
    pub fn new(window_id: WindowId) -> Self {
        Self {
            window_id,
            asked: Default::default(),
            selected: None,
            notice: None,
            compose_notice: None,
            tab: super::output::FeedTab::Read,
            caveat_dismissed: false,
            notice_saved: None,
            compose_saved: None,
            wake: None,
            long_post_failed: Default::default(),
        }
    }

    /// What marks the window dirty when a save reaches the disk.
    pub fn set_wake(&mut self, wake: crate::adapters::entity::window_watch::DirtyFlag) {
        self.wake = Some(wake);
    }

    /// Follow what was queued since `mark` to the disk (`DESIGN-2026-11-16-b`
    /// §1b). `mark` is taken BEFORE the writes (`save_ack::Written`).
    fn saved(&self, mark: crate::shell::monitor::save_ack::Written) -> crate::shell::monitor::save_ack::Tracked {
        match &self.wake {
            Some(w) => crate::shell::monitor::save_ack::track(mark.again(), w.clone()),
            None => crate::shell::monitor::save_ack::Tracked::on_disk(),
        }
    }

    /// The notice to draw: *Saving…* / *Not saved yet* in place of one whose
    /// write is not on disk.
    fn shown_notice(&self) -> Option<Notice> {
        use crate::shell::monitor::save_ack::Progress;
        match (self.notice, &self.notice_saved) {
            (Some(n), Some((about, t))) if n == *about => Some(match t.now() {
                Progress::OnDisk | Progress::Failed(_) => n,
                Progress::Saving => Notice("save.saving"),
                Progress::NotYet => Notice("save.not_yet"),
            }),
            (n, _) => n,
        }
    }

    fn shown_compose_notice(&self) -> Option<ComposeNotice> {
        use crate::shell::monitor::save_ack::Progress;
        if self.long_post_failed.get() && self.compose_notice == Some(ComposeNotice::Posted) {
            return Some(ComposeNotice::Refused);
        }
        match (self.compose_notice, &self.compose_saved) {
            (Some(n), Some((about, t))) if n == *about => Some(match t.now() {
                Progress::OnDisk | Progress::Failed(_) => n,
                Progress::Saving => ComposeNotice::Saving,
                Progress::NotYet => ComposeNotice::NotSavedYet,
            }),
            (n, _) => n,
        }
    }

    /// The reader has read the caveat. Session-only; see the field.
    pub fn dismiss_caveat(&mut self) {
        self.caveat_dismissed = true;
    }

    /// ⭐ **Ask for a pass over `author`'s feed** (B-324 4e): the verb is `feed_keep::window_pass`,
    /// run through `act`. What it holds lands in the tree, where this window's watch sees it; the
    /// window itself fetches nothing.
    fn ask(&mut self, peers: &Peers, our_peer_id: &str, author: &str, trigger: Trigger, now: f64) {
        let port = peers.folder_peer(our_peer_id);
        let route = crate::domain::feed::feed_keep::route_key(&port, author);
        if let Some(pass) = crate::domain::feed::feed_keep::window_pass(&port, author, &route, trigger, now) {
            self.asked.insert(author.to_string(), route);
            crate::shell::windowing::act::act(pass, |report| tracing::debug!(?report, "feed: the window's pass"));
        }
    }

    /// The selected author has been asked once over the route there is now (a look is a `Need`).
    /// Called after every act and aim, so the render path never fetches.
    ///
    /// ⚠ **Bound:** a route that moves with no act after it (a gatherer's row kept while the person
    /// does nothing) is asked at their next act, not before. Adding a gatherer happens on *Manage
    /// sources*, so reading the feed again is itself an act.
    pub fn ensure_asked(&mut self, peers: &Peers, our_peer_id: &str, now: f64) {
        if let Some(author) = self.selected.clone() {
            let route = crate::domain::feed::feed_keep::route_key(&peers.folder_peer(our_peer_id), &author);
            if self.asked.get(&author) != Some(&route) {
                self.ask(peers, our_peer_id, &author, Trigger::Need, now);
            }
        }
    }

    /// Open a pane. Session-only; see the field.
    pub fn set_tab(&mut self, value: &str) {
        self.tab = super::output::FeedTab::from_value(value);
    }

    /// ⭐ **Back out of a publisher's archive to the list of publishers.**
    ///
    /// The Read pane's two pages are decided by the selection, so *back* is
    /// *nobody is selected* — the Knowledge Base's list/reader shape, where
    /// `back_to_list` likewise clears the article rather than holding a second
    /// bit that could disagree with it.
    ///
    /// ⚠ **It does NOT forget the held copy.** Going back and returning re-renders
    /// what is held instead of re-walking somebody's whole archive for the sake of
    /// a navigation. That is
    /// the opposite of [`Self::unfollow`]'s rule, and the difference is what the
    /// person asked for: *stop reading them* is a statement about wanting them,
    /// and *show me the list again* is not.
    pub fn back(&mut self) {
        self.selected = None;
        self.notice = None;
    }

    /// Show this peer's feed — **and go to the pane that shows it.**
    ///
    /// Every caller of this means *read them*: a row in the browse table, a row
    /// in the follow list (which lives in another pane), and
    /// [`super::FeedWindow::aim`]. A select that left the pane alone would make
    /// the follow list's Read button the dead-button disease — a press, a
    /// repaint, and nothing on screen changes because what changed is on a pane
    /// you are not looking at.
    ///
    /// Selecting somebody **clears the notice** — it was about a different act,
    /// and a refusal left on screen beside a feed that loaded fine reads as
    /// being about the feed.
    /// The author whose feed is showing, if one is.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn select(&mut self, peer_id: &str) {
        self.selected = Some(peer_id.to_string());
        self.tab = super::output::FeedTab::Read;
        self.notice = None;
    }

    /// Follow a peer, and remember what to say about it.
    ///
    /// **A successful follow selects them**, because the reason somebody typed a
    /// peer id is to read that peer — making them press a second time to see
    /// anything is the surface asking them to repeat themselves.
    ///
    /// ⛔ **…and it does NOT move them to the reading pane**, which is the one
    /// place this window sets the selection without navigating. Follow is
    /// reachable from all three panes — the browse row, the panel head, and the
    /// peer-id box under *Manage sources* — and somebody working through a list
    /// of ids in that box would be thrown out of it on the first press. The
    /// notice says what happened and the pane is one click away; a surface that
    /// relocates you mid-task is worse than one that makes you ask.
    pub fn follow(&mut self, peers: &Peers, our_peer_id: &str, typed: &str, now: u64) {
        self.follow_via(peers, our_peer_id, typed, None, now);
    }

    /// [`Self::follow`], **carrying the identifier the person got here by** —
    /// §2.4's `via`.
    ///
    /// The one caller that has one is a registry resolve, where `billslab.com`
    /// is on screen and the peer id is not. Everything else passes `None`: a
    /// peer id typed into the box **is** the subject, and recording it as the
    /// route would be the field restating the key it sits beside.
    pub fn follow_via(
        &mut self,
        peers: &Peers,
        our_peer_id: &str,
        typed: &str,
        via: Option<&str>,
        now: u64,
    ) {
        let subject = typed.trim();
        let mark = peers.written_so_far(our_peer_id);
        let outcome = feed_follows::follow_via(peers, our_peer_id, subject, now, via);
        self.notice = Some(notice_for(outcome));
        if outcome == FollowOutcome::Followed {
            self.notice_saved = Some((notice_for(outcome), self.saved(mark)));
        }
        if matches!(outcome, FollowOutcome::Followed | FollowOutcome::AlreadyFollowing) {
            self.selected = Some(subject.to_string());
        }
    }

    /// **Name somebody, or clear the name.** §2.4's petname — see
    /// [`feed_follows::set_label`].
    ///
    /// ⛔ **No notice, deliberately.** The feedback is the name itself: the row
    /// and the panel head redraw with it on the next frame, which is a stronger
    /// answer than a sentence saying it was saved. The refusal arm
    /// ([`feed_follows::LabelOutcome::NotFollowing`]) is not silent either — it
    /// is **unreachable from the surface**, which draws the box only for
    /// publishers you follow — and it is kept as a real outcome so the model
    /// says what it did rather than guessing that the renderer got it right.
    ///
    /// `value` is `{peer}\x1f{name}`. Split on a unit separator rather than
    /// whitespace so an empty name survives as an empty second field — **that is
    /// the clear**, and a split that dropped it would make the alias
    /// un-removable.
    pub fn set_label(&mut self, peers: &Peers, our_peer_id: &str, value: &str) {
        let (subject, name) = value.split_once('\u{1f}').unwrap_or((value, ""));
        let outcome = feed_follows::set_label(peers, our_peer_id, subject.trim(), name);
        tracing::info!(
            subject = %subject,
            outcome = ?outcome,
            "feed: the reader's own name for a publisher"
        );
    }

    /// Stop following, and stop showing them if they were on screen.
    ///
    /// **Also forgets the held copy** (`feed-host::current::forget_held`, through `act`). Keeping
    /// it would keep a stranger's posts in the tree after the person said they did not want them,
    /// and would serve them instantly on a re-follow — which looks like a cache and is really a
    /// failure to forget.
    pub fn unfollow(&mut self, peers: &Peers, our_peer_id: &str, subject: &str) {
        feed_follows::unfollow(peers, our_peer_id, subject);
        self.asked.remove(subject);
        if let Some(dispatch) = crate::domain::feed::feed_keep::forget_held(&peers.folder_peer(our_peer_id), subject) {
            crate::shell::windowing::act::act(dispatch, |()| {});
        }
        if self.selected.as_deref() == Some(subject) {
            self.selected = None;
        }
        self.notice = None;
    }

    /// Read other authors through this peer from now on.
    ///
    /// ⭐ **Adding a gatherer asks again for every author.** A new gatherer changes the legs for
    /// **every** author, but what is held is an answer to the old ones, and would be served without
    /// a new pass. Somebody who adds a gatherer precisely because an author would not load would
    /// otherwise see the identical *"could not read"* panel, and have no way to know their change
    /// took effect. It does not select anybody: naming a source is not asking to read them.
    ///
    /// ⛔ **Nothing is cleared here; the route key does it** (`B-350`). The row is readable once it
    /// is kept, which on IndexedDB and on Worker is after this act, so a pass asked now would be
    /// built without the gatherer and its `NotLooked` would stand. [`Self::ensure_asked`] compares
    /// the route, so the first act that can see the gatherer asks over it.
    pub fn add_gatherer(&mut self, peers: &Peers, our_peer_id: &str, typed: &str, now: u64) {
        let mark = peers.written_so_far(our_peer_id);
        let outcome = feed_gatherers::add(&peers.folder_peer(our_peer_id), typed.trim(), now);
        self.notice = Some(gatherer_notice(outcome));
        if matches!(outcome, AddOutcome::Added) {
            self.notice_saved = Some((gatherer_notice(outcome), self.saved(mark)));
        }
    }

    /// Stop reading other authors through this peer.
    ///
    /// **Also asks again**, for the mirror image of the reason above: the legs
    /// changed, so the held answer is to a question that no longer applies. The
    /// route key sees it, as for [`Self::add_gatherer`].
    pub fn remove_gatherer(&mut self, peers: &Peers, our_peer_id: &str, gatherer: &str) {
        feed_gatherers::remove(&peers.folder_peer(our_peer_id), gatherer);
        self.notice = None;
    }

    /// **Post.** Mint an entry into the bound peer's own tree, sign it, and bind
    /// both.
    ///
    /// This is the whole publish on the live road — no origin, no root, no
    /// network. See [`crate::domain::feed::feed_compose`] for why that is the act and not a
    /// reduced version of one.
    ///
    /// ⚠ **Nothing is asked again here, deliberately**, which is the opposite of
    /// [`Self::add_gatherer`]'s rule and worth stating because the two look alike.
    /// A gatherer changes the legs for every author; a post changes *our own
    /// tree*, which no held copy is an answer about. Your own posts are read from
    /// the tree each render.
    pub fn post(&mut self, peers: &Peers, our_peer_id: &str, typed: &str, now: u64) {
        let signer = crate::domain::feed::feed_compose::authoring_keypair(our_peer_id);
        self.post_signed_by(peers, our_peer_id, signer.as_ref(), typed, now);
    }

    /// [`Self::post`] with the authoring key supplied — **the testable core**,
    /// split for `persistence::publisher_keypair_in`'s reason and not a second
    /// entry point.
    ///
    /// The lookup reads process-global persistence, so a model that did it
    /// inline had exactly one reachable outcome in a native test
    /// (`NotOurPeer`), and the half that matters — mint, apply, notice — could
    /// only ever be exercised through a browser. A parameter is the difference
    /// between a wired surface and a gated one.
    pub fn post_signed_by(
        &mut self,
        peers: &Peers,
        our_peer_id: &str,
        signer: Option<&entity_crypto::IdentityKeypair>,
        typed: &str,
        now: u64,
    ) {
        let text = typed.trim();
        if text.is_empty() {
            self.compose_notice = Some(ComposeNotice::Empty);
            return;
        }
        let Some(signer) = signer else {
            self.compose_notice = Some(ComposeNotice::NotOurPeer);
            return;
        };
        let (payload, closure) =
            match crate::domain::feed::feed_compose::stage_body(crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE, text) {
                Ok(staged) => staged,
                Err(why) => {
                    tracing::warn!(error = %why, "feed compose: the body could not be staged");
                    self.compose_notice = Some(ComposeNotice::Refused);
                    return;
                }
            };
        // A long post's fallback is its first line, as the publisher's is (`feed_ingest`): the
        // whole text as the fallback would carry it inside the entry anyway. Bounded, because a
        // post pasted with no newline is one line (`FALLBACK_MAX`).
        let fallback = if closure.is_empty() {
            text.to_string()
        } else {
            crate::domain::feed::feed_compose::bounded_fallback(crate::domain::feed::feed_compose::first_line(text))
        };
        let entry = crate::domain::feed::FeedEntry::new(
            our_peer_id,
            now,
            // ⭐ **Markdown, which is what makes a feed entry and a site page
            // the same thing to an author.** SITE §3.1 gives a page
            // `format: "markdown"`; EMBED is the vocabulary FEED §2.3 imports
            // for `body`; so the two conventions already agree and this is the
            // line that honours it. The `fallback` is the raw source, which is
            // the right degradation: unrendered markdown is still readable
            // prose, which is EMBED §8's anti-graveyard rule getting the easy
            // case for free.
            //
            // ⭐ `B-364`: **inline up to EMBED §3's ceiling, the pointer arm above it.** A long
            // post's text is a blob the entry points at, served to whoever may read the post
            // (`app/feed:get-request`, CONTENT §4.1).
            crate::base::embed::EmbedNode::new(
                crate::domain::feed::feed_body::MARKDOWN_MEDIA_TYPE,
                crate::base::embed::EmbedData::new(payload, fallback),
            ),
        );
        match crate::domain::feed::feed_compose::plan_add_entry(signer, &entry) {
            Ok(minted) => match peers.dispatch_handle(our_peer_id) {
                Some(writer) => {
                    let mark = peers.written_so_far(our_peer_id);
                    if closure.is_empty() {
                        crate::domain::feed::feed_compose::apply(&writer, our_peer_id, &minted.plan);
                    } else {
                        // The body's bytes first, then the entry that names them.
                        self.long_post_failed.set(false);
                        let failed = self.long_post_failed.clone();
                        let wake = self.wake.clone();
                        crate::shell::windowing::act::act(
                            crate::domain::feed::feed_compose::keep_body_then_apply(
                                writer.clone(),
                                our_peer_id.to_string(),
                                closure,
                                minted.plan.clone(),
                            ),
                            move |kept| {
                                if let Err(why) = kept {
                                    tracing::warn!(error = %why, "feed compose: the long post's body was not kept, so it was not posted");
                                    failed.set(true);
                                }
                                if let Some(w) = wake {
                                    w.mark();
                                }
                            },
                        );
                    }
                    // ⭐⭐ `B-110`: the first post is the moment this profile
                    // has a feed, so it is where the disclosure default is
                    // applied — a public share of the feed prefix, which is
                    // what makes *follow me and read my posts* work at all
                    // under enforcement. **Once**: a person who has turned the
                    // feed private is not overruled by writing a post
                    // (`feed_disclosure`'s module note).
                    crate::domain::feed::feed_disclosure::apply_default(peers, &writer, our_peer_id, now);
                    self.compose_notice = Some(ComposeNotice::Posted);
                    self.compose_saved = Some((ComposeNotice::Posted, self.saved(mark)));
                }
                None => self.compose_notice = Some(ComposeNotice::Refused),
            },
            Err(why) => {
                tracing::warn!(error = %why, "feed compose: the post was refused");
                self.compose_notice = Some(ComposeNotice::Refused);
            }
        }
    }

    /// **Unpublish** one of your own posts — §7.3's unbinding, entry and
    /// signature both.
    ///
    /// ⛔ **The notice is `FEED-R21`'s sentence and there is no success variant
    /// beside it.** §7.5 makes presenting removal as deletion a MUST NOT and
    /// puts the honest wording at the moment of the action. The verb hands that
    /// sentence back ([`crate::domain::feed::feed_compose::RemovalMeaning`]) so a surface
    /// cannot take the plan without it.
    ///
    /// A malformed hash is refused rather than ignored: unbinding a key built
    /// from a hash we could not parse would remove nothing and report success.
    pub fn remove_post(&mut self, peers: &Peers, our_peer_id: &str, hash_hex: &str) {
        let Some(hash) = crate::base::entity_ref::hash_from_hex(hash_hex) else {
            self.compose_notice = Some(ComposeNotice::Refused);
            return;
        };
        let (plan, meaning) = crate::domain::feed::feed_compose::plan_remove_entry(our_peer_id, &hash);
        match peers.dispatch_handle(our_peer_id) {
            Some(writer) => {
                let mark = peers.written_so_far(our_peer_id);
                crate::domain::feed::feed_compose::apply(&writer, our_peer_id, &plan);
                let _ = meaning;
                self.compose_notice = Some(ComposeNotice::Removed);
                self.compose_saved = Some((ComposeNotice::Removed, self.saved(mark)));
            }
            None => self.compose_notice = Some(ComposeNotice::Refused),
        }
    }

    /// **The person asked**: a pass over the selected author now (`Trigger::Person`). What is held
    /// stays on screen until the pass lands.
    pub fn refresh(&mut self, peers: &Peers, our_peer_id: &str, now: f64) {
        if let Some(sel) = self.selected.clone() {
            self.ask(peers, our_peer_id, &sel, Trigger::Person, now);
        }
        self.notice = None;
    }

    /// **The clock is an argument, not a read.** `now_ms()` lives in `dom`,
    /// which is `cfg(wasm32)` — a model that reached for it would be a model no
    /// native test could call.
    /// ⛔⭐ **NOBODY IS CHOSEN ON A READER'S BEHALF — retired 2026-09-17, on the
    /// operator's call, and the reasoning it replaces is worth keeping.**
    ///
    /// This used to fall back to the deployment's own publisher
    /// (`session_config`'s `home_site.peer_id`) when nothing was selected, on
    /// the argument that *arriving at a domain and opening this window should
    /// show you that domain's posts*. The argument is wrong at its premise, and
    /// the sentence that says why is the operator's: **the site's publisher is
    /// just another peer** — knowing where they are hosted is a *routing* fact
    /// that arrives with the deployment's origins, exactly like its sites, and
    /// it licenses putting them in the list. It does not license reading them.
    ///
    /// *The feed reader is not the feed publisher for my feed.* A reader that
    /// opens showing one particular publisher's posts, with a heading naming
    /// them *"this site's publisher"* and their row sorted to the top, has
    /// injected a following nobody asked for — and it is the same shape as
    /// AP54's *"the invention is always the first thing I already hold"*, one
    /// step politer because here the invention had a plausible name for itself.
    ///
    /// What replaces it is nothing: an explicit selection, or `NobodySelected`
    /// and a list to choose from. **A publisher is reached by choosing one** —
    /// from the browse list, from the Registry Browser's *Open in Feed* (which
    /// is the journey this product is built for), or by peer id.
    fn effective_selection(&self) -> Option<String> {
        self.selected.clone()
    }

    /// `_now` is kept for the surfaces that pass their clock; the held copy carries its own times.
    pub fn render_output(&self, peers: &Peers, our_peer_id: &str, _now: f64) -> FeedOutput {
        let selected = self.effective_selection();

        // **The routed set, read once and shared.** Both the browse list and the
        // labels below want `peer → origin`, and `list_origins` is a tree
        // listing plus one read per row — asking twice per frame would be the
        // same answer at twice the cost, and two call sites that could drift
        // about which peers are routed.
        let origins: std::collections::BTreeMap<String, String> =
            crate::domain::content_site::origins::list_origins(peers, our_peer_id)
                .into_iter()
                .collect();

        // **Who you follow, and what you call them.** The follow row is where
        // both words live (§2.4's `label` and `via`), so this is the only place
        // a petname can be read — which is why the map below is keyed by peer
        // and consulted by the browse list and the panel head rather than each
        // re-reading the registry.
        let rows = feed_follows::list(peers, our_peer_id);
        let named: std::collections::BTreeMap<&str, (Option<&str>, Option<&str>)> = rows
            .iter()
            .map(|f| (f.subject.as_str(), (f.label.as_deref(), f.via.as_deref())))
            .collect();
        // One expression of *what do I call this peer*, so a row in one list and
        // the head of the panel can never disagree about the same publisher.
        let label_for = |peer: &str| {
            let (petname, via) = named.get(peer).copied().unwrap_or((None, None));
            crate::shell::views::feed::output::peer_label(
                petname,
                via,
                origins.get(peer).map(String::as_str),
            )
        };

        let follows: Vec<FollowRow> = rows
            .iter()
            .map(|f| FollowRow {
                selected: selected.as_deref() == Some(f.subject.as_str()),
                label: label_for(&f.subject),
                petname: f.label.clone(),
                peer_id: f.subject.clone(),
            })
            .collect();

        // **The browse list.** Read per render from the same accessor the panel
        // routes through, so a row can never name a peer the panel would then
        // report as unreachable — and `list_origins` is the AP54 chokepoint, so
        // a retired publisher is resolved rather than offered.
        let followed: std::collections::BTreeSet<&str> =
            follows.iter().map(|f| f.peer_id.as_str()).collect();
        let mut known: Vec<crate::shell::views::feed::output::KnownRow> = origins
            .keys()
            .map(|peer_id| crate::shell::views::feed::output::KnownRow {
                followed: followed.contains(peer_id.as_str()),
                selected: selected.as_deref() == Some(peer_id.as_str()),
                own: *peer_id == our_peer_id,
                label: label_for(peer_id),
                peer_id: peer_id.clone(),
            })
            .collect();
        // **By peer id, and by nothing else.** A stable total order so the list
        // does not reshuffle between frames — `own_posts`' rule below. It used
        // to sort the deployment's own publisher to the top; see
        // [`Self::effective_selection`] for why no publisher is privileged here
        // any more.
        known.sort_by(|a, b| a.peer_id.cmp(&b.peer_id));

        // **The panel's subject, carrying what they are to this profile** — the
        // head offers a follow control and cannot decide which one without it.
        //
        // Built here rather than in the struct literal at the bottom for a
        // borrow reason worth stating: `followed` borrows `follows`, and that
        // literal moves `follows` before it reaches this field. The two facts
        // come from the same sources the browse rows above read, so a row and
        // the head can never disagree about the same peer.
        // ⚠ **The panel's origin, resolved ONCE and shared with the head.**
        // `get_origin` resolves the *subject* through supersession before it
        // looks up, which the `origins` map above cannot do — so a retired peer
        // that is still selected gets its successor's origin here and `None`
        // from the map. Two answers to *"where are they hosted"* on one screen
        // is C15's drift with a routing symptom, so the route below and the line
        // the head draws read the same call.
        let selected_origin = selected
            .as_ref()
            .and_then(|a| crate::domain::content_site::origins::get_origin(peers, our_peer_id, a));

        let selection = selected.as_ref().map(|peer_id| crate::shell::views::feed::output::Selection {
            followed: followed.contains(peer_id.as_str()),
            own: peer_id == our_peer_id,
            // The label reads the resolved origin too, so a superseded
            // publisher is labelled by where their successor is served rather
            // than falling back to *"we have no word for them"*.
            label: crate::shell::views::feed::output::peer_label(
                named.get(peer_id.as_str()).and_then(|(l, _)| *l),
                named.get(peer_id.as_str()).and_then(|(_, v)| *v),
                selected_origin.as_deref(),
            ),
            origin: selected_origin.clone(),
            peer_id: peer_id.clone(),
        });

        let panel = match &selected {
            None => FeedPanel::NobodySelected,
            Some(author) => {
                // **Both inputs are read fresh every render, and neither is
                // cached on this model.** Whether we are connected changes under
                // us and so does an origin registration; a route captured once
                // is AP41's retention defect with a routing symptom — a window
                // that decided *"not connected"* when it opened would keep
                // reading a published tree after the author came online.
                //
                // `get_origin` is the accessor that resolves supersession, never
                // a registry read of our own: AP54 is a surface that skipped
                // this chokepoint and kept serving a retired publisher. It is
                // called once, above, and shared with the head — see
                // `selected_origin`.
                // ⭐ **The held copy, read per render** (B-324 4e, AP41): a pass on any of this
                // person's peers lands in the tree, and this is all the panel reads. Whether
                // anybody could be asked is read fresh too, so *no route* shows at once rather
                // than after a pass that had nobody to ask.
                let held = read_held(&peers.folder_peer(our_peer_id), author);
                let reachable = crate::domain::feed::feed_keep::has_route(peers, our_peer_id, author);
                panel_for_held(&held, reachable, &feed_gatherers::legs(&peers.folder_peer(our_peer_id)))
            }
        };

        // **Read per render, like the follows, and for the same AP41 reason.**
        // `routed` is recomputed here rather than carried on the durable row: an
        // origin registration changes under us, and a row that remembered
        // *"unrouted"* from when it was added would keep saying so after the
        // deployment learned where that gatherer is.
        let gatherers: Vec<GathererRow> = feed_gatherers::list(&peers.folder_peer(our_peer_id))
            .into_iter()
            .map(|g| GathererRow {
                routed: crate::domain::content_site::origins::get_origin(peers, our_peer_id, &g.peer_id)
                    .is_some(),
                peer_id: g.peer_id,
            })
            .collect();

        // **Your own posts, read per render and never retained** — AP41's rule,
        // and the same one the follow list above is written to. `read_owned_feed`
        // is a synchronous `tree_listing` + `get_entity`, so it answers from the
        // per-prefix mirror; the window subscribes the entry prefix, so a post
        // marks it dirty and the next frame re-reads.
        //
        // Newest first, which is §4.5's within-a-page order and the one a person
        // expects of their own timeline. Sorted here rather than trusted from the
        // listing: `read_owned_feed` collects into a hash-keyed `BTreeSet`, so
        // its order is by content hash — arbitrary, and stable enough to look
        // deliberate.
        let mut own_posts: Vec<OwnPostRow> = crate::domain::feed::feed_compose::own_posts(&peers.folder_peer(our_peer_id),)
            .into_iter()
            .map(|post| {
                let hex = post.hash.to_hex();
                OwnPostRow {
                    id_short: hex.chars().take(12).collect(),
                    hash_hex: hex,
                    text: post.entry.body.data.fallback.clone(),
                    // ⚠ **`decide`, not `decide_with`, and that is a stated
                    // bound rather than an oversight.** `feed_compose::own_posts`
                    // reads the local tree and resolves no blob closure, so a
                    // pointer body of ours would render as its fallback — which
                    // `BlobMiss::SourceCannot` says exactly. It is unreachable
                    // today because the composer mints inline only; the day it
                    // chunks, this line is the one that has to grow a resolver.
                    body: crate::domain::feed::feed_body::decide(&post.entry.body),
                    created_at: post.entry.created_at,
                }
            })
            .collect();
        own_posts.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                // Two posts in the same millisecond still need a total order, or
                // the list reshuffles between frames on nothing — `sort_key`'s
                // argument one surface up, where the cost is a rewritten
                // archive and here it is a list that will not sit still.
                .then_with(|| a.hash_hex.cmp(&b.hash_hex))
        });

        FeedOutput {
            window_id: self.window_id,
            follows,
            known,
            gatherers,
            // Whoever was chosen, and nobody by default — see
            // [`Self::effective_selection`].
            selected: selection,
            panel,
            notice: self.shown_notice(),
            own_posts,
            compose_notice: self.shown_compose_notice(),
            tab: self.tab,
            // Read per render, not captured: a profile can gain the key for a
            // peer between frames, and a composer that decided once would stay
            // switched off for the session.
            author_key: crate::domain::feed::feed_compose::authoring_key(our_peer_id),
            caveat_dismissed: self.caveat_dismissed,
            // ⭐ `B-110` — derived from the share set every render, for
            // `author_key`'s reason twice over: the Sharing window can withdraw
            // the share from under this one, and a toggle that decided once
            // would go on claiming the feed is public after somebody took it
            // back.
            feed_public: crate::domain::feed::feed_disclosure::is_public(peers, our_peer_id),
        }
    }

    /// ⭐ **Say who may read my feed** (`B-110`) — publish or withdraw the
    /// public share of the feed prefix. The grant follows through
    /// `share::ShareSync`; see [`crate::domain::feed::feed_disclosure`].
    pub fn set_feed_public(&mut self, peers: &Peers, our_peer_id: &str, public: bool, now: u64) {
        match peers.dispatch_handle(our_peer_id) {
            Some(writer) => {
                crate::domain::feed::feed_disclosure::set_public(&writer, our_peer_id, public, now);
                // The toggle renders from the share set, so there is no local
                // bit to flip — the next render reads the answer.
            }
            None => self.compose_notice = Some(ComposeNotice::Refused),
        }
    }
}

/// ⭐ **Which panel the held copy renders as — one arm per fact** (B-17's, kept): entries and the
/// leg they came by; else what the last pass found. *We had no way to ask* stays apart from *we
/// asked and they have nothing*, and *they publish no feed* apart from *they have posted nothing*.
fn panel_for_held(held: &HeldView, reachable: bool, gatherers: &[crate::domain::feed::feed_route::Gatherer]) -> FeedPanel {
    if !held.entries.is_empty() {
        let via = match &held.from {
            Some(id) if id.class == SourceClass::Live => Via::Live,
            Some(id) if id.class == SourceClass::Published => Via::Published,
            _ => Via::Mirror {
                gatherer: held
                    .mirror
                    .as_deref()
                    .and_then(|origin| gatherers.iter().find(|g| g.origin == origin))
                    .map(|g| g.peer_id.clone())
                    .unwrap_or_default(),
            },
        };
        return FeedPanel::Entries { via, rows: held.entries.iter().map(entry_row).collect() };
    }
    if !reachable {
        return FeedPanel::NoRoute;
    }
    let detail = || held.last.as_ref().map(|l| l.attempts.join(" · ")).unwrap_or_default();
    match held.last.as_ref().map(|l| &l.outcome) {
        None | Some(PassOutcome::NotLooked) => FeedPanel::Loading,
        Some(PassOutcome::NoRoute) => FeedPanel::NoRoute,
        Some(PassOutcome::NoFeed) => FeedPanel::NoFeed { detail: detail() },
        Some(PassOutcome::Unavailable) => FeedPanel::Failed { detail: detail() },
        Some(PassOutcome::NoPosts | PassOutcome::Current | PassOutcome::Updated) => FeedPanel::NoPosts,
    }
}

/// One entry as the renderer needs it.
fn entry_row(read: &crate::domain::feed::feed_read::ReadEntry) -> EntryRow {
    let hex = read.hash.to_hex();
    EntryRow {
        id_short: hex.chars().take(12).collect(),
        hash_hex: hex.clone(),
        text: read.entry.body.data.fallback.clone(),
        // The blob the async read resolved, not a second lookup: a pointer body
        // is the only path to a post over EMBED §3's 16 KiB inline ceiling, and
        // the render pass this feeds is synchronous.
        body: crate::domain::feed::feed_body::decide_with(&read.entry.body, &read.body_blob),
        created_at: read.entry.created_at,
        attributed: read.attribution.may_name_the_author(),
        attribution_key: attribution_key(&read.attribution),
    }
}

/// **Which sentence a verdict gets, and every one of the seven is distinct.**
///
/// `FEED-R4` is a MUST about what a reader *presents*, so this is the rule
/// itself rather than presentation polish: *nobody signed this*, *we could not
/// check*, *somebody else signed it* and *the bytes do not verify* go to four
/// different people, and a surface that rendered any pair alike would lose the
/// only distinction that decides what to do about it.
pub fn attribution_key(a: &Attribution) -> &'static str {
    match a {
        Attribution::Signed => "feed.attr.signed",
        Attribution::Unattributed(u) => match u {
            Unattributed::NoSignature => "feed.attr.no_signature",
            Unattributed::KeyNotInPeerId { .. } => "feed.attr.cannot_check",
            Unattributed::SignatureUnreadable { .. } => "feed.attr.unreadable",
            Unattributed::WrongTarget { .. } => "feed.attr.wrong_target",
            Unattributed::SignerIsNotTheAuthor => "feed.attr.not_the_author",
            Unattributed::BadSignature => "feed.attr.bad_signature",
        },
    }
}

/// Which sentence a Follow press gets. Six outcomes, six sentences — and two
/// of them are not failures. The last two are the shared *still loading* and
/// *could not be read* (`B-184` item 4: the follow is a bound create now).
fn notice_for(outcome: FollowOutcome) -> Notice {
    Notice(match outcome {
        FollowOutcome::Followed => "feed.notice.followed",
        FollowOutcome::AlreadyFollowing => "feed.notice.already",
        FollowOutcome::ThatIsYou => "feed.notice.thats_you",
        FollowOutcome::NotAPeerId => "feed.notice.not_a_peer_id",
        FollowOutcome::NotYet => "state.loading",
        FollowOutcome::Refused => "state.unreadable",
    })
}

/// Which sentence adding a gatherer gets. Four outcomes, four sentences — and
/// they are **their own keys, not the follow ones reused**: *"you already follow
/// them"* and *"you already read through them"* are different facts about
/// different lists, and a shared string would tell somebody the wrong one.
fn gatherer_notice(outcome: AddOutcome) -> Notice {
    Notice(match outcome {
        AddOutcome::Added => "feed.notice.gatherer_added",
        AddOutcome::AlreadyAGatherer => "feed.notice.gatherer_already",
        // **The follow key, reused.** Identical English sentence, so a second
        // key would be one sentence translated thirty times twice — the drift
        // `i18n-locale-check` caught on `btn.refresh`. The two keys above exist
        // because their sentences genuinely differ.
        AddOutcome::ThatIsYou => "feed.notice.thats_you",
        AddOutcome::NotAPeerId => "feed.notice.not_a_peer_id",
        AddOutcome::NotYet => "state.loading",
        AddOutcome::Refused => "state.unreadable",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MS: u64 = 1_757_000_000_000;
    const CLOCK: f64 = 1_000_000.0;

    fn peer_id(seed: u8) -> String {
        let kp = entity_crypto::Keypair::from_seed([seed; 32]);
        entity_crypto::PeerId::from_public_key(&kp.public_key_bytes()).to_string()
    }

    /// What a pass over `them` left in the tree: nothing held, and `outcome` (B-324 4e). The panel
    /// reads exactly this, whichever peer's pass wrote it.
    fn seed_last(peers: &Peers, me: &str, them: &str, outcome: PassOutcome, attempts: &[&str]) {
        use entity_sdk_feed::current::{held_feed_path, HeldFeed, LastPass};
        let rec = HeldFeed {
            witness: None,
            entries: Vec::new(),
            mirror: None,
            last: Some(LastPass { at: 0.0, outcome, attempts: attempts.iter().map(|a| a.to_string()).collect() }),
        };
        peers.seed_write(me, held_feed_path(me, them), rec.to_entity());
    }

    fn model() -> (FeedModel, Peers, String) {
        let peers = Peers::new_direct();
        let me = peers.system_peer_id().to_string();
        (FeedModel::new(1), peers, me)
    }

    /// Register where a publisher is hosted. **Every panel state below except
    /// `NoRoute` requires this**, which is the point of the state existing: the
    /// panel cannot ask anybody anything until the deployment knows where they
    /// are.
    fn route(peers: &Peers, me: &str, them: &str) {
        crate::domain::content_site::origins::set_origin(peers, me, them, "http://publisher.example");
    }

    // -- the composer -----------------------------------------------------

    /// A profile authoring **as itself**, plus the key to sign with.
    ///
    /// ⚠ **The profile is constructed FROM the seed, and that is not a
    /// convenience.** A `Peers` generates its own primary, and a composer
    /// pointed at any other peer id has no writer for it (`dispatch_handle`
    /// answers `None`) and no SDK to read it back through — so a test that
    /// signed with a stand-in key would land on `Refused` and look like a
    /// product defect. The same fact `plan_add_entry` refuses on under
    /// `FEED-R1`, one layer down. One seed, two handles: the profile is built
    /// with it and the composer signs with it.
    fn authoring_profile(seed: u8) -> (Peers, entity_crypto::IdentityKeypair, String) {
        let kp = entity_crypto::IdentityKeypair::Ed25519(entity_crypto::Keypair::from_seed(
            [seed; 32],
        ));
        let peers = Peers::new_direct_with_keypair(entity_crypto::Keypair::from_seed([seed; 32]));
        let me = peers.primary_peer_id().to_string();
        assert_eq!(me, kp.peer_id().to_string(), "authoring as ourselves");
        (peers, kp, me)
    }

    /// ⭐ **`B-364`: a typed post over EMBED §3's inline ceiling takes the pointer arm**, its
    /// body's closure is in the author's own store (what `app/feed:get-request` serves), and its
    /// fallback is its first line. Before, the composer minted `Inline` at any length: a payload
    /// over 16,384 bytes that no conformant decoder accepts.
    ///
    /// Falsify: mint `EmbedPayload::Inline(text)` again in `post_signed_by` (the arm assertion
    /// reds), or apply the plan without `keep_body_then_apply` (the store assertion reds).
    #[test]
    fn a_long_post_takes_the_pointer_arm_and_its_body_is_held_by_the_author() {
        let (peers, kp, me) = authoring_profile(9);
        let mut m = FeedModel::new(1);
        let mut long = String::from("The first line\n\n");
        long.push_str(&"a long post, typed\n".repeat(1200));
        assert!(long.len() > crate::base::embed::INLINE_PAYLOAD_MAX, "the control: over the ceiling");

        m.post_signed_by(&peers, &me, Some(&kp), &long, NOW_MS);
        assert_eq!(m.compose_notice, Some(ComposeNotice::Posted));
        assert_eq!(m.shown_compose_notice().map(|n| n == ComposeNotice::Refused), Some(false));

        let own = crate::domain::feed::feed_compose::own_posts(&peers.folder_peer(&me));
        assert_eq!(own.len(), 1, "the entry is bound once its body is kept");
        let data = &own[0].entry.body.data;
        let crate::base::embed::EmbedPayload::Pointer(blob) = data.payload else {
            let arm = match data.payload {
                crate::base::embed::EmbedPayload::Inline(_) => "inline",
                _ => "child",
            };
            panic!("a post over the ceiling was minted on the {arm} arm");
        };
        assert_eq!(data.fallback, "The first line");
        assert!(peers.content_by_hash(&me, &blob).is_some(), "the author holds the body it points at");
    }

    /// ⛔ **A long post pasted as ONE line still fits the smallest frame.** Its first line is the
    /// post, so a first-line fallback carried the whole text inside the entry, and the entry was
    /// past what a reader at the 64 KiB frame floor can receive (arch `-12-b` §3: 61,440 bytes for
    /// a whole entry, proposed). Falsify: drop `bounded_fallback` in `post_signed_by` (red).
    #[test]
    fn a_long_post_with_no_newline_keeps_its_entry_inside_the_smallest_frame() {
        let (peers, kp, me) = authoring_profile(10);
        let mut m = FeedModel::new(1);
        let one_line = "one line with no end ".repeat(4000);
        assert!(one_line.len() > 61_440, "the control: the text alone is past the bound");

        m.post_signed_by(&peers, &me, Some(&kp), &one_line, NOW_MS);
        assert_eq!(m.compose_notice, Some(ComposeNotice::Posted));
        let own = crate::domain::feed::feed_compose::own_posts(&peers.folder_peer(&me));
        assert_eq!(own.len(), 1);
        let data = &own[0].entry.body.data;
        assert!(data.fallback.len() <= crate::domain::feed::feed_compose::FALLBACK_MAX, "{}", data.fallback.len());
        assert!(data.fallback.starts_with("one line with no end") && data.fallback.ends_with('…'));
        let entity = peers.content_by_hash(&me, &own[0].hash).expect("the entry is held");
        assert!(entity.data.len() <= 61_440, "the entry is {} bytes", entity.data.len());
    }

    /// ⭐ **A post lands in the tree and comes back on the surface.** The
    /// round trip the window performs: mint, apply, then `render_output` reading
    /// the entry prefix — which is the read the third `watch_prefix` exists to
    /// keep fresh.
    #[test]
    fn a_post_appears_in_your_own_posts() {
        let (peers, kp, me) = authoring_profile(9);
        let mut m = FeedModel::new(1);

        assert!(
            m.render_output(&peers, &me, CLOCK).own_posts.is_empty(),
            "nothing posted yet"
        );

        m.post_signed_by(&peers, &me, Some(&kp), "hello world", NOW_MS);
        assert_eq!(m.compose_notice, Some(ComposeNotice::Posted));

        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.own_posts.len(), 1);
        assert_eq!(out.own_posts[0].text, "hello world");
        assert_eq!(out.own_posts[0].created_at, NOW_MS);
        assert_eq!(
            out.own_posts[0].hash_hex.len(),
            66,
            "the FULL address, not the shortened id — a remove is built from it"
        );
        assert_eq!(out.own_posts[0].id_short.len(), 12);
    }

    /// ⛔ **And removing it takes it away — entry AND signature.** The signature
    /// half is asserted at the tree, because the surface cannot show it and §7.3
    /// is precisely about what the tree carries afterwards.
    #[test]
    fn removing_a_post_leaves_no_trace_of_it_in_the_tree() {
        let (peers, kp, me) = authoring_profile(10);
        let mut m = FeedModel::new(1);
        m.post_signed_by(&peers, &me, Some(&kp), "up for a moment", NOW_MS);

        let out = m.render_output(&peers, &me, CLOCK);
        let hash_hex = out.own_posts[0].hash_hex.clone();
        let hash = crate::base::entity_ref::hash_from_hex(&hash_hex).unwrap();
        let sig_path = format!("/{me}/{}", crate::domain::feed::signature_key(&me, &hash));
        assert!(peers.get_entity(&me, &sig_path).is_some(), "signed on the way in");

        m.remove_post(&peers, &me, &hash_hex);

        assert!(
            m.render_output(&peers, &me, CLOCK).own_posts.is_empty(),
            "gone from the surface"
        );
        assert!(
            peers.get_entity(&me, &sig_path).is_none(),
            "§7.3: the signature goes with it — a tree the entry was removed from \
             is byte-identical to one that never held it"
        );
    }

    /// ⛔ **`FEED-R21`: the removal notice is the unpublication sentence and it
    /// must not read as deletion.** Asserted on the rendered string, because the
    /// MUST NOT is about what a person is told, not about which enum variant was
    /// chosen.
    #[test]
    fn a_removal_never_tells_anybody_the_post_was_deleted() {
        let (peers, kp, me) = authoring_profile(11);
        let mut m = FeedModel::new(1);
        m.post_signed_by(&peers, &me, Some(&kp), "x", NOW_MS);
        let hash_hex = m.render_output(&peers, &me, CLOCK).own_posts[0].hash_hex.clone();

        m.remove_post(&peers, &me, &hash_hex);

        let notice = m.compose_notice.expect("a removal says something");
        assert_eq!(notice, ComposeNotice::Removed);
        let rendered = crate::i18n::t(notice.key(), &[]).to_lowercase();
        assert!(!rendered.contains("delet"), "FEED-R21 is a MUST NOT: {rendered:?}");
        assert!(
            rendered.contains("still have it"),
            "§7.5's second clause is the load-bearing one: {rendered:?}"
        );
    }

    /// Three refusals, three different mistakes, and none of them is silence.
    #[test]
    fn every_compose_refusal_says_which_one_it_is() {
        let (peers, kp, me) = authoring_profile(12);
        let mut m = FeedModel::new(1);

        m.post_signed_by(&peers, &me, Some(&kp), "   ", NOW_MS);
        assert_eq!(m.compose_notice, Some(ComposeNotice::Empty), "whitespace is empty");

        m.post_signed_by(&peers, &me, None, "real text", NOW_MS);
        assert_eq!(
            m.compose_notice,
            Some(ComposeNotice::NotOurPeer),
            "no key is not a typo and not a retry"
        );

        m.remove_post(&peers, &me, "not-a-hash");
        assert_eq!(
            m.compose_notice,
            Some(ComposeNotice::Refused),
            "an address we could not parse would unbind nothing and must not \
             report the unpublication sentence"
        );
    }

    /// **Every compose outcome gets its own key, and the count is asserted** —
    /// `doctor.rs`'s rule, so a sixth outcome cannot quietly reuse an existing
    /// sentence. `Removed` in particular must never share a key with `Posted`.
    #[test]
    fn every_compose_outcome_has_its_own_word() {
        let all = [
            ComposeNotice::Posted,
            ComposeNotice::Empty,
            ComposeNotice::NotOurPeer,
            ComposeNotice::Refused,
            ComposeNotice::Removed,
        ];
        assert_eq!(all.len(), 5, "a sixth outcome needs a row here and a sentence");
        let keys: std::collections::BTreeSet<&str> = all.iter().map(|o| o.key()).collect();
        assert_eq!(keys.len(), all.len(), "no two outcomes share a sentence");
        for o in all {
            let rendered = crate::i18n::t(o.key(), &[]);
            assert_ne!(rendered, o.key(), "{:?} has no catalog entry", o);
        }
    }

    /// Newest first, and a millisecond tie still has a total order — otherwise
    /// the list reshuffles between frames on nothing.
    #[test]
    fn your_own_posts_are_newest_first_and_the_order_is_total() {
        let (peers, kp, me) = authoring_profile(13);
        let mut m = FeedModel::new(1);
        m.post_signed_by(&peers, &me, Some(&kp), "older", NOW_MS);
        m.post_signed_by(&peers, &me, Some(&kp), "newer", NOW_MS + 1000);
        // Two in the same millisecond — the tie-break case.
        m.post_signed_by(&peers, &me, Some(&kp), "tie a", NOW_MS + 2000);
        m.post_signed_by(&peers, &me, Some(&kp), "tie b", NOW_MS + 2000);

        let first = m.render_output(&peers, &me, CLOCK).own_posts;
        assert_eq!(first.len(), 4);
        assert_eq!(first[first.len() - 1].text, "older", "oldest last");
        assert_eq!(first[1].created_at, NOW_MS + 2000);

        let again = m.render_output(&peers, &me, CLOCK).own_posts;
        assert_eq!(first, again, "two renders of one tree give one order");
    }

    /// **Every attribution verdict gets its own key, and the count is
    /// asserted** — so a seventh `Unattributed` reason cannot quietly reuse an
    /// existing sentence, which is the failure `Attribution::may_name_the_author`
    /// is spelled positively to avoid one layer down.
    #[test]
    fn every_attribution_verdict_renders_under_its_own_key() {
        use entity_hash::Hash;
        let h = Hash::compute("test/note", b"x");
        let all = [
            Attribution::Signed,
            Attribution::Unattributed(Unattributed::NoSignature),
            Attribution::Unattributed(Unattributed::KeyNotInPeerId { peer_id: "x".into() }),
            Attribution::Unattributed(Unattributed::SignatureUnreadable { detail: "x".into() }),
            Attribution::Unattributed(Unattributed::WrongTarget { target: h, entry: h }),
            Attribution::Unattributed(Unattributed::SignerIsNotTheAuthor),
            Attribution::Unattributed(Unattributed::BadSignature),
        ];
        let keys: std::collections::BTreeSet<&str> =
            all.iter().map(attribution_key).collect();
        assert_eq!(keys.len(), 7, "seven verdicts, seven sentences: {keys:?}");
        assert!(keys.iter().all(|k| k.starts_with("feed.attr.")));
        // And every one of them resolves in the catalog — a key with no entry
        // renders as the key, which is worse than English.
        for key in &keys {
            assert!(
                crate::i18n::catalog_has("en", key),
                "{key} is not in the EN base"
            );
        }
    }

    /// The six Follow outcomes likewise, and their keys resolve too.
    #[test]
    fn every_follow_outcome_renders_under_its_own_key() {
        let all = [
            FollowOutcome::Followed,
            FollowOutcome::AlreadyFollowing,
            FollowOutcome::ThatIsYou,
            FollowOutcome::NotAPeerId,
            FollowOutcome::NotYet,
            FollowOutcome::Refused,
        ];
        let keys: std::collections::BTreeSet<&str> =
            all.iter().map(|o| notice_for(*o).0).collect();
        assert_eq!(keys.len(), 6, "six outcomes, six sentences: {keys:?}");
        for key in &keys {
            assert!(crate::i18n::catalog_has("en", key), "{key} is not in the EN base");
        }
    }

    /// ⚠ **"Nobody selected", "no route", "still loading" and "posted nothing"
    /// are four different screens.**
    ///
    /// The two in the middle are the ones that matter. A walk in flight rendered
    /// as an empty feed tells somebody a publisher has written nothing, which
    /// may be false and which they have no way to question. And a publisher this
    /// deployment has no route to is not a publisher who is down — one of those
    /// is *"try again later"* and the other is *"nobody here knows where they
    /// are"*.
    #[test]
    fn an_unselected_panel_an_unrouted_one_a_loading_one_and_an_empty_one_are_four_answers() {
        let (mut m, peers, me) = model();
        let them = peer_id(41);

        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NobodySelected,
            "nothing chosen"
        );

        m.select(&them);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NoRoute,
            "selected, but this deployment does not know where they are hosted \
             — which is NOT a failed walk and NOT an empty feed"
        );

        route(&peers, &me, &them);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::Loading,
            "a walk was started and has not answered — NOT an empty feed"
        );

        // The pass completes with nothing in it: a real, different answer.
        seed_last(&peers, &me, &them, PassOutcome::NoPosts, &[]);
        assert_eq!(m.render_output(&peers, &me, CLOCK).panel, FeedPanel::NoPosts);

        // B-17's weaker claim: the author's legs answered that they publish no feed here.
        seed_last(&peers, &me, &them, PassOutcome::NoFeed, &["published: no feed index"]);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NoFeed { detail: "published: no feed index".into() },
            "no feed is not no posts"
        );

        seed_last(&peers, &me, &them, PassOutcome::Unavailable, &["published: no route"]);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::Failed { detail: "published: no route".into() },
            "and a failure is a fourth — naming the leg, because a two-leg route \
             fails for two reasons and one summary line would hide one of them"
        );
    }

    /// Following somebody shows them, because that is why the peer id was
    /// typed. Following them **again** is not an error and does not un-select
    /// them.
    #[test]
    fn following_someone_selects_them_and_a_second_press_is_not_a_failure() {
        let (mut m, peers, me) = model();
        let them = peer_id(42);

        m.follow(&peers, &me, &them, NOW_MS);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.selected_peer(), Some(them.as_str()));
        assert_eq!(out.notice, Some(Notice("feed.notice.followed")));
        assert_eq!(out.follows.len(), 1);
        assert!(out.follows[0].selected, "the row is marked as the one on screen");

        m.follow(&peers, &me, &them, NOW_MS + 1);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.notice, Some(Notice("feed.notice.already")));
        assert_eq!(out.selected_peer(), Some(them.as_str()), "still showing them");
    }

    /// ⭐⭐ **The publisher you are reading carries what they are to you, so the
    /// panel can offer the control — and it FLIPS.**
    ///
    /// This is the gate for the journey ending one click short. Arriving here
    /// from the Registry Browser (`publication_probe` said they publish a feed →
    /// *Open in Feed* → `FeedWindow::aim`) **selects without following**, which
    /// is correct: reading somebody is not subscribing to them. What was missing
    /// is the second act being available where the first one landed, and a
    /// renderer cannot draw it from a bare `Option<String>`.
    ///
    /// Asserts the transition rather than an end state: a selection that
    /// reported `followed: true` unconditionally would pass any single-state
    /// check, and `Stranger → Followed → Stranger` is what a person does.
    #[test]
    fn the_publisher_on_screen_carries_whether_you_follow_them_and_it_flips() {
        use crate::shell::views::feed::output::{relation, Relation};
        let (mut m, peers, me) = model();
        let them = peer_id(71);
        route(&peers, &me, &them);

        // Selected without following — the state `aim` leaves behind.
        m.select(&them);
        let sel = m.render_output(&peers, &me, CLOCK).selected.expect("on screen");
        assert_eq!(sel.peer_id, them);
        assert!(!sel.followed, "reading somebody is not following them");
        assert!(!sel.own);
        assert_eq!(relation(sel.own, sel.followed), Relation::Stranger, "offer Follow");

        m.follow(&peers, &me, &them, NOW_MS);
        let sel = m.render_output(&peers, &me, CLOCK).selected.expect("still on screen");
        assert!(sel.followed, "the head must now offer Unfollow, not Follow");
        assert_eq!(relation(sel.own, sel.followed), Relation::Followed);

        // And back. Unfollow clears the selection entirely (its own gate above),
        // so re-select to read the relation rather than asserting on `None`.
        m.unfollow(&peers, &me, &them);
        m.select(&them);
        let sel = m.render_output(&peers, &me, CLOCK).selected.expect("re-selected");
        assert!(!sel.followed, "unfollowing puts the control back to Follow");
    }

    /// **Your own peer gets no follow control**, on the panel head and in the
    /// browse row alike — `feed_follows::follow` refuses it
    /// (`a_refused_follow_selects_nobody_and_names_its_own_refusal` pins the
    /// refusal itself), so a button there could only ever produce a notice.
    #[test]
    fn reading_your_own_feed_offers_no_follow_control() {
        use crate::shell::views::feed::output::{relation, Relation};
        let (mut m, peers, me) = model();

        m.select(&me);
        let sel = m.render_output(&peers, &me, CLOCK).selected.expect("on screen");
        assert!(sel.own);
        assert!(!sel.followed);
        assert_eq!(relation(sel.own, sel.followed), Relation::Own, "offer nothing");
    }

    /// A refused follow says which refusal it was and **selects nobody** — the
    /// panel must not start walking a peer id that was rejected.
    #[test]
    fn a_refused_follow_selects_nobody_and_names_its_own_refusal() {
        let (mut m, peers, me) = model();

        m.follow(&peers, &me, "not-a-peer-id", NOW_MS);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.notice, Some(Notice("feed.notice.not_a_peer_id")));
        assert_eq!(out.selected_peer(), None);
        assert_eq!(out.panel, FeedPanel::NobodySelected);

        m.follow(&peers, &me, &me, NOW_MS);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).notice,
            Some(Notice("feed.notice.thats_you")),
            "your own peer id is a DIFFERENT mistake from a malformed one"
        );
    }

    /// Unfollowing takes them off the list, off the screen, and out of the tree.
    ///
    /// The last one is the part a tidy version misses: a held copy left behind
    /// would be served instantly on a re-follow, which looks like a cache and is
    /// a failure to forget somebody the person said to forget.
    #[test]
    fn unfollowing_removes_them_from_the_list_the_panel_and_the_held_copy() {
        let (mut m, peers, me) = model();
        let them = peer_id(43);
        route(&peers, &me, &them);
        m.follow(&peers, &me, &them, NOW_MS);
        seed_last(&peers, &me, &them, PassOutcome::NoPosts, &[]);
        assert_eq!(m.render_output(&peers, &me, CLOCK).panel, FeedPanel::NoPosts);

        crate::adapters::entity::dispatch_ext::deferred::spawn_after(|| m.unfollow(&peers, &me, &them));
        assert!(
            peers.get_entity(&me, &entity_sdk_feed::current::held_feed_path(&me, &them)).is_none(),
            "the held record left the tree"
        );
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.follows.len(), 0, "off the list");
        assert_eq!(out.selected_peer(), None, "off the screen");
        assert_eq!(out.panel, FeedPanel::NobodySelected);

        // Re-follow: the panel must go back to Loading, not straight to the
        // answer it held before.
        m.follow(&peers, &me, &them, NOW_MS);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::Loading,
            "their old posts were forgotten, so this is a fresh look"
        );
    }

    // -----------------------------------------------------------------------
    // The third source leg — `APP-CONVENTION-FEED` §6's gatherers.
    // -----------------------------------------------------------------------

    /// ⭐⭐ **THE FEATURE IN ONE ASSERTION: naming a gatherer makes an otherwise
    /// unreachable author readable.**
    ///
    /// `NoRoute` is *"there are no legs"* — not connected, no origin for this
    /// author, nowhere to ask. Adding a **routed** gatherer puts a third leg in
    /// the route, so the same author becomes a walk in flight. That is the whole
    /// of what §6.2's *"one leg of an ordered source set"* buys a person, and
    /// the two panels are the before and after.
    ///
    /// `feed_route::plan` has taken a gatherer list since it shipped and been
    /// handed an **empty slice** by the product the entire time; this is the
    /// gate that the slice is no longer empty.
    #[test]
    fn naming_a_gatherer_gives_an_unreachable_author_a_leg() {
        let (mut m, peers, me) = model();
        let them = peer_id(61);
        let gatherer = peer_id(62);

        m.select(&them);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NoRoute,
            "the starting state must be *no legs at all*, or this gate measures nothing"
        );

        // A gatherer we cannot reach either adds nothing — an honest absence,
        // not a leg pointing at a URL we would have had to invent.
        m.add_gatherer(&peers, &me, &gatherer, NOW_MS);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NoRoute,
            "an unrouted gatherer manufactured a leg"
        );

        // …and once this deployment knows where the gatherer is hosted, the
        // author is readable through them.
        route(&peers, &me, &gatherer);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::Loading,
            "a routed gatherer did not put a leg in the route — the mirror leg is \
             still the empty slice it was before"
        );
    }

    /// ⛔ **`FEED-R13` / §6.1 rule 3: the gatherer is named on the *via* line and
    /// NOWHERE ELSE.**
    ///
    /// Attribution follows each entry's own detached signature, always. This
    /// asserts both halves: the via line *does* name which gatherer served (a
    /// reader told their view may be partial needs to know whose reading it is),
    /// and **no entry row carries the gatherer's id at all** — `EntryRow` has no
    /// field it could travel in, so the rule is a property of the types rather
    /// than one a renderer has to remember.
    #[test]
    fn a_mirror_names_the_gatherer_on_the_via_line_and_never_on_an_entry() {
        use crate::base::embed::{EmbedData, EmbedNode, EmbedPayload};
        use crate::domain::feed::FeedEntry;
        use crate::domain::feed::feed_read::{Obtained, ReadEntry};

        let author = peer_id(63);
        let gatherer = peer_id(64);

        let body = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Inline(b"a post".to_vec()), "a post"),
        );
        let entry = FeedEntry::new(&author, NOW_MS, body);
        let entity = entry.to_entity().unwrap();
        let hash = entity.content_hash;
        let read = ReadEntry {
            hash,
            entry,
            attribution: Attribution::Signed,
            obtained: Obtained { entity, signature: None, body: Vec::new() },
            body_blob: crate::domain::feed::feed_body::BodyBlob::Inline,
        };
        let gatherers = [crate::domain::feed::feed_route::Gatherer { peer_id: gatherer.clone(), origin: "http://g.example".into() }];
        let held = |from: Option<entity_sdk::exchange::SourceId>| HeldView {
            entries: vec![read.clone()],
            from,
            mirror: Some("http://g.example".into()),
            last: None,
            held: true,
        };
        let panel = super::panel_for_held(&held(None), true, &gatherers);
        let FeedPanel::Entries { via, rows } = &panel else {
            panic!("expected entries, got {panel:?}")
        };
        assert_eq!(via.key(), "feed.via.mirror");
        assert_eq!(
            via.source_peer(),
            Some(gatherer.as_str()),
            "the via line must name WHICH gatherer — a partial view nobody can \
             attribute is one nobody can judge"
        );
        assert!(crate::i18n::catalog_has("en", via.key()));

        assert_eq!(rows.len(), 1);
        assert!(rows[0].attributed, "attribution follows the entry's own signature");
        // The structural half: nothing the renderer could put in a byline.
        let row = format!("{:?}", rows[0]);
        assert!(
            !row.contains(&gatherer),
            "an entry row carries the gatherer's peer id — §6.1 rule 3 makes \
             naming the gatherer as the author non-conformant: {row}"
        );

        // …and the author's own legs carry no source peer, which is what makes
        // the mirror arm's asymmetry a statement rather than an accident.
        use entity_sdk::exchange::{Endpoint, SourceId};
        for from in [SourceId::live(Endpoint::peer(&author)), SourceId::published(Endpoint::url("o".to_string()))] {
            let FeedPanel::Entries { via, .. } = super::panel_for_held(&held(Some(from)), true, &gatherers) else { panic!() };
            assert_eq!(via.source_peer(), None);
        }
    }

    /// ⛔ **A route that moves after the act that asked is asked over at the next act** (B-324 4e,
    /// `B-350`).
    ///
    /// A new gatherer changes the legs for **every** author at once, but what is held is an answer
    /// to the *old* legs. Before `B-350` the add cleared *asked* and asked again in the same act,
    /// and nothing asked after that. In the browser that act cannot see the gatherer's row (it is
    /// readable once kept), so the pass had no mirror leg, said `NotLooked`, and the panel read
    /// *Reading this feed…* for the session. ⚠ A native store keeps the row in the act, so that
    /// timing is the e2e's (`a_gathered_feed_reaches_a_browser_that_cannot_reach_its_author`); here
    /// the route moves late the way a native store can show: the gatherer's origin is learned after
    /// the act. Falsify: compare authors, not routes, in `ensure_asked` (the second assertion).
    #[test]
    fn a_route_that_moves_after_the_act_is_asked_over_at_the_next_act() {
        let (mut m, peers, me) = model();
        let them = peer_id(65);
        let gatherer = peer_id(66);
        route(&peers, &me, &them);
        m.select(&them);
        m.ensure_asked(&peers, &me, 1.0);
        let before = m.asked.get(&them).cloned().expect("the selected author is asked");

        m.add_gatherer(&peers, &me, &gatherer, NOW_MS);
        m.ensure_asked(&peers, &me, 2.0);
        assert_eq!(m.asked.get(&them), Some(&before), "an unrouted gatherer contributes no leg: nothing new to ask over");

        route(&peers, &me, &gatherer);
        m.ensure_asked(&peers, &me, 3.0);
        let now = crate::domain::feed::feed_keep::route_key(&peers.folder_peer(&me), &them);
        assert_ne!(now, before, "the measure is void: the routed gatherer did not move the route");
        assert_eq!(m.asked.get(&them), Some(&now), "the next act asks over the route that has the gatherer");

        m.remove_gatherer(&peers, &me, &gatherer);
        m.ensure_asked(&peers, &me, 4.0);
        assert_eq!(m.asked.get(&them), Some(&before), "and removing one asks again too");
    }

    /// A gatherer with no route **stays on screen and says so**. Dropping the
    /// row as well as the leg would leave somebody looking at a list they just
    /// added a peer to, with no way to tell whether it worked.
    #[test]
    fn an_unrouted_gatherer_is_shown_and_marked_rather_than_hidden() {
        let (mut m, peers, me) = model();
        let g = peer_id(67);
        m.add_gatherer(&peers, &me, &g, NOW_MS);

        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.gatherers.len(), 1, "the row vanished with the leg");
        assert_eq!(out.gatherers[0].peer_id, g);
        assert!(!out.gatherers[0].routed);

        route(&peers, &me, &g);
        assert!(
            m.render_output(&peers, &me, CLOCK).gatherers[0].routed,
            "`routed` is recomputed per render, not remembered from when the row \
             was added — an origin registration changes under us"
        );
    }

    /// The gatherer outcomes get their own sentences where the sentence differs,
    /// and **share one where it does not**.
    ///
    /// `ThatIsYou` reuses the follow key deliberately: the English is identical,
    /// so a second key would be one sentence translated thirty times twice —
    /// the drift `i18n-locale-check` caught when a fresh `feed.refresh` rendered
    /// "Refresh" differently from `btn.refresh` in four locales.
    #[test]
    fn every_gatherer_outcome_renders_under_a_key_that_resolves() {
        let all = [
            AddOutcome::Added,
            AddOutcome::AlreadyAGatherer,
            AddOutcome::ThatIsYou,
            AddOutcome::NotAPeerId,
            AddOutcome::NotYet,
            AddOutcome::Refused,
        ];
        let keys: Vec<&str> = all.iter().map(|o| gatherer_notice(*o).0).collect();
        assert_eq!(
            keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
            6,
            "six outcomes, six sentences: {keys:?}"
        );
        for key in &keys {
            assert!(crate::i18n::catalog_has("en", key), "{key} is not in the EN base");
        }
        assert_eq!(
            gatherer_notice(AddOutcome::ThatIsYou).0,
            notice_for(FollowOutcome::ThatIsYou).0,
            "one English sentence, one key"
        );
        assert_ne!(
            gatherer_notice(AddOutcome::AlreadyAGatherer).0,
            notice_for(FollowOutcome::AlreadyFollowing).0,
            "…and two different facts get two keys: *you already follow them* and \
             *you already read through them* are about different lists"
        );
    }

    /// A selection clears a notice, because the notice was about a different
    /// act. A refusal left beside a feed that loaded fine reads as being about
    /// the feed.
    #[test]
    fn selecting_someone_clears_a_notice_from_a_previous_act() {
        let (mut m, peers, me) = model();
        m.follow(&peers, &me, "not-a-peer-id", NOW_MS);
        assert!(m.render_output(&peers, &me, CLOCK).notice.is_some());
        m.select(&peer_id(44));
        assert_eq!(m.render_output(&peers, &me, CLOCK).notice, None);
    }

    /// An entry row carries the body's authored `fallback` and the entry's own
    /// hash as its id — EMBED §3 makes the fallback mandatory and non-empty so
    /// that a reader with no renderer for the payload still has a sentence, and
    /// §2.2.1 makes the hash the entry's identity.
    #[test]
    fn an_entry_row_shows_the_authored_fallback_and_the_entrys_own_hash() {
        use crate::base::embed::{EmbedData, EmbedNode, EmbedPayload};
        use crate::domain::feed::FeedEntry;
        use crate::domain::feed::feed_read::{Obtained, ReadEntry};

        let body = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Inline(b"hello".to_vec()), "hello"),
        );
        let entry = FeedEntry::new("QmAuthor", NOW_MS, body);
        let entity = entry.to_entity().unwrap();
        let hash = entity.content_hash;
        let row = entry_row(&ReadEntry {
            hash,
            entry,
            attribution: Attribution::Unattributed(Unattributed::NoSignature),
            obtained: Obtained { entity, signature: None, body: Vec::new() },
            body_blob: crate::domain::feed::feed_body::BodyBlob::Inline,
        });

        assert_eq!(row.text, "hello");
        assert_eq!(row.created_at, NOW_MS);
        assert_eq!(row.id_short.len(), 12);
        assert!(hash.to_hex().starts_with(&row.id_short));
        assert!(!row.attributed, "FEED-R4: no signature means nobody is named");
        assert_eq!(row.attribution_key, "feed.attr.no_signature");
    }

    // -- the browse list --------------------------------------------------

    /// Declare `them` as this deployment's home publisher.
    fn home(peers: &Peers, me: &str, them: &str) {
        crate::shell::session_config::set_home_site(peers, me, them, "demo");
    }

    /// **Every publisher this profile can reach is offered, and each row says
    /// what that peer is to this profile.**
    ///
    /// The set is the *routed* set on purpose — a row with no origin can only
    /// produce `NoRoute`, so offering it would be AP54's shape pointed forward.
    #[test]
    fn the_browse_list_is_every_publisher_this_profile_can_reach() {
        let (model, peers, me) = model();
        let (alice, bob) = (peer_id(11), peer_id(12));
        route(&peers, &me, &alice);
        route(&peers, &me, &bob);
        feed_follows::follow(&peers, &me, &bob, NOW_MS);

        let out = model.render_output(&peers, &me, CLOCK);
        let ids: Vec<&str> = out.known.iter().map(|r| r.peer_id.as_str()).collect();
        assert!(ids.contains(&alice.as_str()) && ids.contains(&bob.as_str()), "{ids:?}");

        let row = |p: &str| out.known.iter().find(|r| r.peer_id == p).unwrap().clone();
        assert!(row(&bob).followed, "bob is in the follow registry");
        assert!(!row(&alice).followed, "alice is reachable and not followed");
        assert!(!row(&alice).own);
    }

    /// ⛔ **A publisher we have no route to is NOT in the browse list**, even
    /// when we follow them — the list is what can be opened. They keep their
    /// row under *Following*, so nothing is lost, and the panel still tells them
    /// `NoRoute` if they pick it.
    #[test]
    fn a_publisher_with_no_route_is_followed_but_not_offered_to_browse() {
        let (model, peers, me) = model();
        let stranger = peer_id(13);
        feed_follows::follow(&peers, &me, &stranger, NOW_MS);

        let out = model.render_output(&peers, &me, CLOCK);
        assert!(out.known.is_empty(), "no origin, nothing to open: {:?}", out.known);
        assert_eq!(out.follows.len(), 1, "and the follow is not lost");
    }

    /// ⭐⭐ **THE HEADLINE, AND IT IS THE INVERSION OF WHAT USED TO STAND HERE:
    /// a deployment's own publisher is offered and NOT read on a visitor's
    /// behalf.**
    ///
    /// The retired test asserted the opposite — that arriving at a domain and
    /// opening this window shows that domain's posts — and its name made that
    /// read as a considered decision (AP45). The operator's correction is the
    /// premise: *the site's publisher is just another peer.* Knowing where they
    /// are hosted is routing, which is why their row is here at all; it is not a
    /// reason to open their feed, name them in a heading, or sort them to the
    /// top. See [`FeedModel::effective_selection`].
    ///
    /// **Both halves asserted**: the row IS offered (so this cannot be satisfied
    /// by a surface that simply lost the publisher) and nothing is selected.
    #[test]
    fn the_deployments_own_publisher_is_offered_and_never_read_on_a_visitors_behalf() {
        let (model, peers, me) = model();
        let publisher = peer_id(21);
        route(&peers, &me, &publisher);
        home(&peers, &me, &publisher);

        let out = model.render_output(&peers, &me, CLOCK);
        let row = out
            .known
            .iter()
            .find(|r| r.peer_id == publisher)
            .expect("a publisher this profile routes to is offered, home or not");
        assert!(!row.selected, "⛔ nobody is read on a visitor's behalf");
        assert!(!row.followed, "and nothing durable was written");
        assert_eq!(out.selected_peer(), None);
        assert!(matches!(out.panel, FeedPanel::NobodySelected));
        assert!(out.follows.is_empty(), "the registry is untouched");
    }

    /// ⛔ **A declared home changes NO ordering.** The row used to sort first;
    /// now the list is by peer id whatever the deployment says, so a publisher
    /// cannot be promoted by a fact about hosting.
    #[test]
    fn a_declared_home_publisher_does_not_sort_ahead_of_anybody() {
        let (model, peers, me) = model();
        // 40 is chosen to sort AFTER the others under the id ordering, so a
        // fallback to the old home-first rule is visible rather than accidental.
        let mut all: Vec<String> = (30u8..33).map(peer_id).collect();
        let publisher = peer_id(40);
        all.push(publisher.clone());
        for p in &all {
            route(&peers, &me, p);
        }
        home(&peers, &me, &publisher);
        all.sort();

        let out = model.render_output(&peers, &me, CLOCK);
        let ids: Vec<String> = out.known.iter().map(|r| r.peer_id.clone()).collect();
        assert_eq!(ids, all, "by peer id, and the home publisher is not lifted: {ids:?}");
    }

    /// **Choosing is the only way a feed gets on screen**, and the chosen row is
    /// the one highlighted.
    #[test]
    fn choosing_a_publisher_is_what_puts_them_on_screen() {
        let (mut model, peers, me) = model();
        let (publisher, other) = (peer_id(21), peer_id(22));
        route(&peers, &me, &publisher);
        route(&peers, &me, &other);
        home(&peers, &me, &publisher);

        model.select(&other);
        let out = model.render_output(&peers, &me, CLOCK);
        assert_eq!(out.selected_peer(), Some(other.as_str()));
        let row = |p: &str| out.known.iter().find(|r| r.peer_id == p).unwrap().clone();
        assert!(row(&other).selected);
        assert!(!row(&publisher).selected, "the deployment's publisher is not a second answer");
    }

    /// **Several reachable publishers and none chosen** — an honest
    /// `NobodySelected` rather than a guess at which one somebody meant, which
    /// is AP54's invention and the shape this surface must not make.
    #[test]
    fn with_several_publishers_reachable_none_is_selected_on_this_profiles_behalf() {
        let (model, peers, me) = model();
        route(&peers, &me, &peer_id(51));
        route(&peers, &me, &peer_id(52));

        let out = model.render_output(&peers, &me, CLOCK);
        assert_eq!(out.known.len(), 2, "both are offered");
        assert!(out.selected_peer().is_none(), "and neither is chosen for them");
        assert!(matches!(out.panel, FeedPanel::NobodySelected));
    }

    /// ⭐ **The window opens on the reading pane, and the composer is a
    /// deliberate act to reach.**
    ///
    /// *The feed reader is not the feed publisher for my feed* — a window whose
    /// subject is what somebody else wrote must not lead with a box for writing
    /// your own. This asserts the default and the switch, so a later change that
    /// opens somewhere else has to say so here.
    #[test]
    fn the_window_opens_on_the_reading_pane_and_never_on_a_form() {
        use crate::shell::views::feed::output::FeedTab;
        let (mut model, peers, me) = model();
        assert_eq!(model.render_output(&peers, &me, CLOCK).tab, FeedTab::Read);
        model.set_tab("yours");
        assert_eq!(model.render_output(&peers, &me, CLOCK).tab, FeedTab::Yours);
        model.set_tab("sources");
        assert_eq!(model.render_output(&peers, &me, CLOCK).tab, FeedTab::Sources);
        model.set_tab("read");
        assert_eq!(model.render_output(&peers, &me, CLOCK).tab, FeedTab::Read);
    }

    /// ⭐⭐ **THE NAVIGATION, IN ONE TEST: reading somebody puts you on the
    /// reading pane wherever you pressed from, and *back* returns you to the
    /// list without forgetting what was fetched.**
    ///
    /// The first half is the dead-button case — the follow list lives on
    /// *Manage sources*, so a Read button there that only set the selection
    /// would change a pane nobody is looking at and read as doing nothing.
    ///
    /// The second half is what separates *back* from *unfollow*: the poller is
    /// keyed by peer, so returning re-renders the archive instead of walking it
    /// again. `unfollowing_removes_them_from_the_list_the_panel_and_the_poller`
    /// pins the opposite for the opposite act, and the pair is the statement.
    #[test]
    fn reading_somebody_opens_the_reading_pane_and_back_returns_to_the_list() {
        use crate::shell::views::feed::output::FeedTab;
        let (mut m, peers, me) = model();
        let them = peer_id(81);
        route(&peers, &me, &them);

        // Pressed from another pane — a follow row, which is where the list of
        // people you follow lives.
        m.set_tab("sources");
        m.select(&them);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.tab, FeedTab::Read, "a Read press must land on the reading pane");
        assert_eq!(out.selected_peer(), Some(them.as_str()));

        seed_last(&peers, &me, &them, PassOutcome::NoPosts, &[]);
        assert_eq!(m.render_output(&peers, &me, CLOCK).panel, FeedPanel::NoPosts);

        m.back();
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.selected_peer(), None, "back is *nobody is selected*");
        assert_eq!(out.tab, FeedTab::Read, "…and it does not leave the pane");
        assert_eq!(out.panel, FeedPanel::NobodySelected);

        m.select(&them);
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).panel,
            FeedPanel::NoPosts,
            "going back and returning lost what is held — navigation is not a \
             statement about wanting them, which is what `unfollow` is for"
        );
    }

    /// ⛔ **Following somebody does NOT move them to the reading pane**, and
    /// this is the one place the selection changes without navigating.
    ///
    /// Follow is reachable from all three panes, and the one that matters is the
    /// peer-id box under *Manage sources*: somebody working through a list of
    /// ids there would be thrown out of the box on the first press. The
    /// selection still moves, so the reading pane shows them when it is opened —
    /// which is the half `following_someone_selects_them_…` already pins.
    #[test]
    fn following_somebody_from_the_sources_pane_leaves_you_in_it() {
        use crate::shell::views::feed::output::FeedTab;
        let (mut m, peers, me) = model();
        let them = peer_id(82);

        m.set_tab("sources");
        m.follow(&peers, &me, &them, NOW_MS);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(
            out.tab,
            FeedTab::Sources,
            "a follow relocated somebody who was in the middle of adding sources"
        );
        assert_eq!(out.selected_peer(), Some(them.as_str()), "…and still selected them");
        assert_eq!(out.follows.len(), 1);
    }

    // -- what a publisher is called ----------------------------------------

    /// ⭐⭐ **The name reaches the screen** — the whole of what the operator
    /// asked for, end to end: resolve a name, and the surface that shows the
    /// publisher shows the word rather than the key.
    ///
    /// It is one assertion about the model and three places it lands (the panel
    /// head, the browse row, the follow row), because all three read one
    /// `PeerLabel` — a publisher that read differently in two lists would be the
    /// drift this was built to avoid.
    #[test]
    fn a_publisher_followed_by_a_resolved_name_is_shown_by_that_name_everywhere() {
        let (mut m, peers, me) = model();
        let them = peer_id(60);
        route(&peers, &me, &them);
        // The registry's press: follow, carrying the identifier it resolved.
        m.follow_via(&peers, &me, &them, Some("billslab.com"), NOW_MS);

        let out = m.render_output(&peers, &me, CLOCK);
        let want = crate::shell::views::feed::output::PeerLabel::Via("billslab.com".into());
        assert_eq!(out.selected.as_ref().unwrap().label, want, "the panel head");
        assert_eq!(out.follows[0].label, want, "the follow row");
        assert_eq!(
            out.known.iter().find(|k| k.peer_id == them).unwrap().label,
            want,
            "the browse row"
        );
        // …and the id is still carried, in full, beside it. A word is a handle,
        // never an identity.
        assert_eq!(out.selected.as_ref().unwrap().peer_id, them);
    }

    /// ⭐ **Your own name wins, and clearing it falls back rather than blanking.**
    ///
    /// D25's axis at the surface: the reader chose the petname, so nothing may
    /// override it — and an alias somebody deletes must return them to whatever
    /// was there before, not to an empty heading.
    #[test]
    fn a_petname_outranks_the_resolved_name_and_clearing_it_returns_the_resolved_one() {
        let (mut m, peers, me) = model();
        let them = peer_id(61);
        route(&peers, &me, &them);
        m.follow_via(&peers, &me, &them, Some("billslab.com"), NOW_MS);

        m.set_label(&peers, &me, &format!("{them}\u{1f}Bill"));
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).follows[0].label,
            crate::shell::views::feed::output::PeerLabel::Petname("Bill".into())
        );

        m.set_label(&peers, &me, &format!("{them}\u{1f}"));
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).follows[0].label,
            crate::shell::views::feed::output::PeerLabel::Via("billslab.com".into()),
            "clearing an alias falls back; it does not blank the row"
        );
    }

    /// ⛔ **The alias box opens on the PETNAME, never on the rendered label.**
    ///
    /// The row's label may have fallen through to a resolved name or a host, and
    /// a box pre-filled with one of those turns it into a petname on the first
    /// Save — a value the reader never typed, written into their own tree and
    /// from then on outranking the thing it was copied from.
    #[test]
    fn the_alias_box_is_empty_when_the_name_on_screen_is_not_one_you_chose() {
        let (mut m, peers, me) = model();
        let them = peer_id(62);
        route(&peers, &me, &them);
        m.follow_via(&peers, &me, &them, Some("billslab.com"), NOW_MS);

        let row = &m.render_output(&peers, &me, CLOCK).follows[0];
        assert_eq!(row.label.name(), Some("billslab.com"), "a word is on screen");
        assert_eq!(row.petname, None, "…and it is not one to edit");
    }

    /// **A publisher with no word at all falls back to where they are hosted**,
    /// which is the ordinary case on the browse list: these are the peers this
    /// deployment routes to, so the origin is the one thing it knows about all
    /// of them.
    #[test]
    fn an_unnamed_publisher_is_labelled_by_where_this_deployment_says_they_are_hosted() {
        let (m, peers, me) = model();
        let them = peer_id(63);
        route(&peers, &me, &them);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(
            out.known.iter().find(|k| k.peer_id == them).unwrap().label,
            crate::shell::views::feed::output::PeerLabel::Origin("publisher.example".into())
        );
    }

    /// ⛔⭐ **A SAME-ORIGIN DEPLOYMENT IS THE COMMON CASE AND IT HAS NO WORD —
    /// stated as a gate so nobody reads the feature as covering it.**
    ///
    /// Every binding in a single-domain deployment is `@/`, so every origin is
    /// the recorded empty string: there is no host to fall back to and a
    /// publisher nobody has named renders as their id. That is honest — we have
    /// no name — and it is why the petname box exists rather than being a
    /// nicety. A version of `peer_label` that invented something here (the
    /// deployment's own hostname, a site title) would be naming a publisher on
    /// evidence nobody supplied.
    #[test]
    fn a_publisher_hosted_at_this_very_origin_has_no_word_until_somebody_names_them() {
        let (mut m, peers, me) = model();
        let them = peer_id(64);
        // `""` — same-origin, recorded, which is what `--bind=NAME=PEER@/` writes.
        crate::domain::content_site::origins::set_origin(&peers, &me, &them, "");
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(
            out.known.iter().find(|k| k.peer_id == them).unwrap().label,
            crate::shell::views::feed::output::PeerLabel::Unnamed
        );

        // …and naming them is the remedy that is actually available.
        m.follow(&peers, &me, &them, NOW_MS);
        m.set_label(&peers, &me, &format!("{them}\u{1f}The church"));
        assert_eq!(
            m.render_output(&peers, &me, CLOCK).follows[0].label,
            crate::shell::views::feed::output::PeerLabel::Petname("The church".into())
        );
    }

    /// The panel head's origin line and the route the panel walks read **one**
    /// `get_origin` call. Two answers to *"where are they hosted"* on one screen
    /// is C15's drift with a routing symptom.
    #[test]
    fn the_head_says_the_same_origin_the_panel_reads_from() {
        let (mut m, peers, me) = model();
        let them = peer_id(65);
        route(&peers, &me, &them);
        m.select(&them);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(
            out.selected.as_ref().unwrap().origin.as_deref(),
            Some("http://publisher.example")
        );
        // A publisher with no registration says so rather than claiming one.
        let stranger = peer_id(66);
        m.select(&stranger);
        let out = m.render_output(&peers, &me, CLOCK);
        assert_eq!(out.selected.as_ref().unwrap().origin, None);
        assert_eq!(out.panel, FeedPanel::NoRoute, "…which is the panel's fact too");
    }
}
