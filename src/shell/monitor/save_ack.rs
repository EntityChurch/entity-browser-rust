//! **"Saved" means on disk** — the app half of `DESIGN-2026-11-16-b` §1b.
//!
//! A synchronous save handler takes [`Peers::written_so_far`] — a mark — then
//! writes (an L0 `seed_write`, a `WriterHandle`), and hands [`Written::again`]
//! — everything that peer has queued since, its own writes included — to
//! [`acknowledge`] with the copy it would have shown. The person reads *Saving…* only while the write is not on disk,
//! then that copy; or *Not saved yet*, and the copy once the store's retry
//! lands. **Never the copy before the commit holding the write completed.**
//!
//! An awaited dispatched write (`DispatchHandle::put`) is kept before it
//! answers and needs none of this. A **spawned** one (`WriterHandle`,
//! `seed_write`, a sync `rewrite`, `B-178` step 5) has not been polled when the
//! handler takes [`Written::again`], so the store has queued nothing: the mark
//! also holds the range of spawned writes (`writer_handle::fence`) and is not
//! on disk while any of them is unanswered, or *refused* if one was. Off wasm, and on the Worker arm (OPFS writes inside
//! the call; its own barrier is step 6), there is nothing to wait for.

use crate::adapters::entity::peers::Peers;

/// What a peer had queued at one moment, and whether it has reached the disk.
///
/// ⛔ **Take it BEFORE the writes it is about, and hand on [`again`](Self::again)
/// after them** (audit (h), 2026-11-16). With the opt-in bound on unsaved bytes,
/// the store *refuses* a put — nothing is queued, `seq` does not move — and the
/// only way to see that a refusal fell among *these* writes is the store's
/// refusal count at a moment before them. Taken after, a refused save waited
/// for whatever else was queued and then said *saved*.
pub struct Written {
    #[cfg(target_arch = "wasm32")]
    store: Option<entity_store::idb::IdbCheckpoint>,
    #[cfg(target_arch = "wasm32")]
    seq: u64,
    /// The store's refused-put count when the mark was taken.
    #[cfg(target_arch = "wasm32")]
    refused: u64,
    /// …and when [`again`](Self::again) closed it: the refusals that can be
    /// these writes' are the ones between the two. `None` on an open mark (it
    /// reads the count live). ⛔ Read live at the END, a refusal of somebody
    /// else's put while this save waited for the disk was told as this one's —
    /// *not saved*, for good, about a write that then committed (audit (i)).
    #[cfg(target_arch = "wasm32")]
    refused_end: Option<u64>,
    /// The spawned writes since the mark: `from..to`, `to` read live on an
    /// open mark (`writer_handle::fence`).
    #[cfg(target_arch = "wasm32")]
    from: u64,
    #[cfg(target_arch = "wasm32")]
    to: Option<u64>,
}

/// Where the writes since a mark are, as one fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    OnDisk,
    /// Queued, not yet committed.
    Queued,
    /// The store refused at least one of them: it was never queued, nothing is
    /// held, and no commit will ever carry it.
    Refused,
}

/// The decision, pure so it is tested off wasm: refused beats everything,
/// because a later commit of OTHER writes is not this one landing.
pub fn since(refused_now: u64, refused_at_mark: u64, flushed: u64, seq: u64) -> Since {
    if refused_now > refused_at_mark {
        Since::Refused
    } else if flushed >= seq {
        Since::OnDisk
    } else {
        Since::Queued
    }
}

/// Why the writes since a mark are not on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSaved {
    /// The disk refused a commit: the writes are held and retried.
    NotYet(String),
    /// The store refused a write ([`Since::Refused`]): nothing is held.
    Refused,
}

impl Written {
    /// The same store, at what it has queued **now**, against the SAME mark —
    /// the writes since `self` was taken, a spawned copy's included.
    pub fn again(&self) -> Written {
        #[cfg(target_arch = "wasm32")]
        {
            let store = self.store.clone();
            let (seq, end) = store.as_ref().map_or((0, self.refused), |s| (s.seq(), s.health().unsaved_refused));
            let (from, to) = (self.from, Some(crate::adapters::entity::writer_handle::fence::now()));
            Written { store, seq, refused: self.refused, refused_end: Some(end), from, to }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Written {}
    }

    /// A fresh mark on the same store — for a holder that outlives one
    /// operation (an app's file host), taken before each.
    pub fn mark(&self) -> Written {
        #[cfg(target_arch = "wasm32")]
        {
            let store = self.store.clone();
            let (seq, refused) = store.as_ref().map_or((0, 0), |s| (s.seq(), s.health().unsaved_refused));
            let from = crate::adapters::entity::writer_handle::fence::now();
            Written { store, seq, refused, refused_end: None, from, to: None }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Written {}
    }

    /// Where the writes since the mark are.
    pub fn since(&self) -> Since {
        #[cfg(target_arch = "wasm32")]
        match self.spawned() {
            crate::adapters::entity::writer_handle::fence::Range::Refused => return Since::Refused,
            crate::adapters::entity::writer_handle::fence::Range::InFlight => return Since::Queued,
            crate::adapters::entity::writer_handle::fence::Range::Answered => {}
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(s) = &self.store {
            let h = s.health();
            let refused_now = self.refused_end.unwrap_or(h.unsaved_refused);
            return since(refused_now, self.refused, h.last_flushed_seq, self.seq);
        }
        Since::OnDisk
    }

    #[cfg(target_arch = "wasm32")]
    fn spawned(&self) -> crate::adapters::entity::writer_handle::fence::Range {
        crate::adapters::entity::writer_handle::fence::range(self.from, self.to.unwrap_or_else(crate::adapters::entity::writer_handle::fence::now))
    }

    /// The spawned writes since the mark, once each is answered.
    #[cfg(target_arch = "wasm32")]
    async fn spawned_settled(&self) -> crate::adapters::entity::writer_handle::fence::Range {
        crate::adapters::entity::writer_handle::fence::settled(self.from, self.to.unwrap_or_else(crate::adapters::entity::writer_handle::fence::now)).await
    }

    /// Nothing to wait for (no IndexedDB store, or already committed). False
    /// for a refusal, so the caller takes the path that reports it.
    pub fn on_disk(&self) -> bool {
        self.since() == Since::OnDisk
    }

    /// Resolves once it is on disk; [`NotSaved::NotYet`] while the disk
    /// refuses a commit (held and retried), [`NotSaved::Refused`] when the
    /// store refused a write outright.
    #[cfg(target_arch = "wasm32")]
    pub async fn durable(&self) -> Result<(), NotSaved> {
        if self.spawned_settled().await == crate::adapters::entity::writer_handle::fence::Range::Refused {
            return Err(NotSaved::Refused);
        }
        if self.since() == Since::Refused {
            return Err(NotSaved::Refused);
        }
        match &self.store {
            Some(s) => s.durable_through(self.seq).await.map_err(|e| NotSaved::NotYet(e.to_string())),
            None => Ok(()),
        }
    }

    #[cfg(target_arch = "wasm32")]
    async fn eventually(&self) -> Result<(), String> {
        if self.spawned_settled().await == crate::adapters::entity::writer_handle::fence::Range::Refused {
            return Err("a write was refused".into());
        }
        match &self.store {
            Some(s) => s
                .eventually_durable_through(self.seq)
                .await
                .map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

impl Peers {
    /// A mark on `peer_id`'s store — take it **before** the writes a person is
    /// about to be told about, and acknowledge [`Written::again`] after them.
    pub fn written_so_far(&self, peer_id: &str) -> Written {
        #[cfg(target_arch = "wasm32")]
        {
            let store = self.idb_checkpoint_for(peer_id);
            let (seq, refused) = store.as_ref().map_or((0, 0), |s| (s.seq(), s.health().unsaved_refused));
            let from = crate::adapters::entity::writer_handle::fence::now();
            Written { store, seq, refused, refused_end: None, from, to: None }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = peer_id;
            Written {}
        }
    }
}

/// Where a save's outcome is shown: a window's notice line.
pub trait NoticeSlot: 'static {
    /// Which line this is — the same for every slot over one notice (the
    /// address of what holds it), so calls on one line can tell who is newest.
    fn key(&self) -> usize;
    /// The text shown now, if any.
    fn current(&self) -> Option<String>;
    fn show(&self, text: String, is_error: bool);
}

thread_local! {
    /// The newest [`acknowledge`] per notice line ([`NoticeSlot::key`]).
    static LATEST: std::cell::RefCell<std::collections::HashMap<usize, u64>> = Default::default();
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Make this call the newest on `slot`'s line; its id.
fn claim(slot: &dyn NoticeSlot) -> u64 {
    let id = NEXT.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    LATEST.with(|l| l.borrow_mut().insert(slot.key(), id));
    id
}

/// Is call `id` still the newest on `slot`'s line, with `shown` still on it?
/// ⛔ The text alone is not enough (audit (i)): every save puts the same
/// *Saving…* there, so an EARLIER save landing would take a later one's line —
/// and, the later one then failing, leave the earlier one's *done* standing
/// over a write that is not on disk.
fn still_mine(slot: &dyn NoticeSlot, id: u64, shown: &str) -> bool {
    LATEST.with(|l| l.borrow().get(&slot.key()) == Some(&id)) && slot.current().as_deref() == Some(shown)
}

/// Tell the person `saved` once `written` is on disk — at once if it already
/// is. A later step replaces only the text this call put there, and only while
/// no later call has written to the line, so neither a notice the person
/// caused meanwhile nor a later save is overwritten by a stale one.
pub fn acknowledge(written: Written, saved: String, slot: impl NoticeSlot) {
    // Read only by the wasm-only wait below; natively the claim still has to be made.
    #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
    let id = claim(&slot);
    match written.since() {
        Since::OnDisk => {
            slot.show(saved, false);
            return;
        }
        // Said at once: there is nothing to wait for, and *Saving…* would be a
        // claim that something is.
        Since::Refused => {
            slot.show(crate::i18n::t("save.refused", &[]), true);
            return;
        }
        Since::Queued => {}
    }
    let saving = crate::i18n::t("save.saving", &[]);
    slot.show(saving.clone(), false);
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let mine = |slot: &dyn NoticeSlot, shown: &str| still_mine(slot, id, shown);
        match written.durable().await {
            Ok(()) => {
                if mine(&slot, &saving) {
                    slot.show(saved, false);
                }
            }
            Err(NotSaved::Refused) => {
                if mine(&slot, &saving) {
                    tracing::warn!("a save was refused: the bound on unsaved data is reached");
                    slot.show(crate::i18n::t("save.refused", &[]), true);
                }
            }
            Err(NotSaved::NotYet(why)) => {
                if !mine(&slot, &saving) {
                    return;
                }
                tracing::warn!(error = %why, "a save is not on disk yet; it is kept and retried");
                let not_yet = crate::i18n::t("save.not_yet", &[]);
                slot.show(not_yet.clone(), true);
                if written.eventually().await.is_ok() && mine(&slot, &not_yet) {
                    slot.show(saved, false);
                }
            }
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (saving, saved);
}

/// ⭐ **A share change being answered** (`B-176` item 4,
/// `DESIGN-2026-11-20-f-SHARE-STATUS-IS-READ-FROM-THE-TREE-…`). The surface
/// keeps one beside its notice line and calls [`ShareAck::follow`] each render:
/// the line is drawn from [`crate::domain::share::change_status`], which reads the tree,
/// so it waits on nothing in memory, races no pass (it runs none) and reads the
/// same after a reload. When the status says the change has landed, the done
/// sentence goes to [`acknowledge`], which also waits for the row to be on disk.
///
/// ⛔ Its window must subscribe the ledger and policy prefixes
/// ([`crate::domain::share::status_watch_prefixes`]), or its render never re-runs when
/// the pass writes.
pub struct ShareAck {
    pub owner: String,
    /// The share row the change wrote (or removed).
    pub row: String,
    /// The policy keys it affects.
    pub keys: Vec<String>,
    /// What the change does to the audience, which decides what may be said.
    pub effect: ShareEffect,
    /// An `app/share/publication` (unlisted, not *access ended*).
    pub publication: bool,
    pub name: String,
    /// A grant's done sentence (a withdrawal's is the notice's claim).
    pub done: String,
    /// Taken right after the row write.
    pub written: Written,
    /// What this ack last drew, so a newer notice on the line wins.
    shown: std::cell::RefCell<Option<String>>,
}

impl ShareAck {
    /// `written` must be `.again()` of the mark, taken right after the write.
    #[allow(clippy::too_many_arguments)] // each is a distinct fact the caller already holds; a params struct would be built once and destructured once
    pub fn new(owner: &str, row: String, keys: Vec<String>, effect: ShareEffect, publication: bool, name: String, done: String, written: Written) -> Self {
        Self { owner: owner.to_string(), row, keys, effect, publication, name, done, written, shown: Default::default() }
    }

    /// Draw the line from the tree. `true` = this ack is finished (answered,
    /// or replaced by a newer notice on the line): drop it.
    pub fn follow(&self, peers: &crate::adapters::entity::peers::Peers, slot: impl NoticeSlot) -> bool {
        if self.shown.borrow().is_some() && slot.current() != *self.shown.borrow() {
            return true; // somebody newer owns the line
        }
        let statuses = crate::domain::share::change_status(peers, &self.owner, &self.row, &self.keys);
        let notice = crate::domain::share::WithdrawalNotice::of(&statuses, self.publication);
        let (line, error, landed) = ack_line(self.effect, notice.as_ref(), &self.name, &self.done);
        if landed {
            acknowledge(self.written.again(), line, slot);
            return true;
        }
        if slot.current().as_deref() != Some(line.as_str()) {
            slot.show(line.clone(), error);
        }
        *self.shown.borrow_mut() = Some(line);
        false
    }
}

/// What a share change does to its audience — which decides the strongest
/// thing its notice may say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareEffect {
    /// Someone gains access, or more of it: done once the policy carries it.
    Grant,
    /// ⛔ Someone keeps access but loses part of it (*Can edit* → *Can view*).
    /// Done only once the dropped grant's tokens are revoked, like a
    /// withdrawal — but never said as one: they can still open the folder, so
    /// *access ended* would be false (`AP83`).
    Narrow,
    /// Someone's access ends: said by [`crate::domain::share::WithdrawalNotice::claim`].
    Withdraw,
}

/// The line a [`ShareAck`] draws, as `(line, is_error, landed)`. Pure, so
/// each effect's sentences are gated natively. `None`: a fact is not read yet.
pub(crate) fn ack_line(
    effect: ShareEffect,
    notice: Option<&crate::domain::share::WithdrawalNotice>,
    name: &str,
    done: &str,
) -> (String, bool, bool) {
    use crate::domain::share_words::claim_words;
    let applying = || crate::i18n::t("share.applying", &[("name", name)]);
    let Some(n) = notice else { return (applying(), false, false) };
    match effect {
        ShareEffect::Withdraw => (claim_words(&n.claim(), name), n.failed.is_some(), n.complete()),
        ShareEffect::Narrow if n.complete() => (done.to_string(), false, true),
        ShareEffect::Narrow => match &n.failed {
            Some(why) => (crate::i18n::t("share.not_applied", &[("name", name), ("why", why)]), true, false),
            None => (applying(), false, false),
        },
        ShareEffect::Grant if n.policy_written => (done.to_string(), false, true),
        ShareEffect::Grant => (claim_words(&n.claim(), name), n.failed.is_some(), false),
    }
}

/// Where a save is, for a surface that draws its notice from a model it owns
/// (no [`NoticeSlot`] to write into): keep the [`Tracked`] beside the notice,
/// draw [`Progress::copy`] each render. A newer notice replaces both, so a
/// stale save never draws over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Saving,
    /// The disk refused; the write is held and retried.
    NotYet,
    OnDisk,
    /// The write was refused outright — nothing is held: a dispatched write
    /// ([`track_saved`]), or an L0 write the store's bound refused ([`track`]).
    Failed(String),
}

impl Progress {
    /// The text to draw: `saved` once on disk, else ours. `true` = an error.
    pub fn copy(self, saved: String) -> (String, bool) {
        match self {
            Progress::OnDisk => (saved, false),
            Progress::Saving => (crate::i18n::t("save.saving", &[]), false),
            Progress::NotYet => (crate::i18n::t("save.not_yet", &[]), true),
            Progress::Failed(why) => (why, true),
        }
    }
}

/// A [`Written`]'s [`Progress`], kept current by a task that marks `wake`
/// dirty at each change.
#[derive(Debug, Clone)]
pub struct Tracked(std::rc::Rc<std::cell::RefCell<Progress>>);

impl Tracked {
    pub fn now(&self) -> Progress {
        self.0.borrow().clone()
    }

    /// Already on disk — for a notice no write stands behind.
    pub fn on_disk() -> Tracked {
        Tracked::at(Progress::OnDisk)
    }

    fn at(p: Progress) -> Tracked {
        Tracked(std::rc::Rc::new(std::cell::RefCell::new(p)))
    }

    #[cfg(target_arch = "wasm32")]
    fn set(&self, p: Progress, wake: &crate::adapters::entity::window_watch::DirtyFlag) {
        *self.0.borrow_mut() = p;
        wake.mark();
    }
}

/// Follow `written` to the disk.
pub fn track(written: Written, wake: crate::adapters::entity::window_watch::DirtyFlag) -> Tracked {
    match written.since() {
        Since::OnDisk => return Tracked::on_disk(),
        Since::Refused => return Tracked::at(Progress::Failed(crate::i18n::t("save.refused", &[]))),
        Since::Queued => {}
    }
    let tracked = Tracked::at(Progress::Saving);
    #[cfg(target_arch = "wasm32")]
    {
        let tracked = tracked.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match written.durable().await {
                Ok(()) => {}
                Err(NotSaved::Refused) => {
                    tracked.set(Progress::Failed(crate::i18n::t("save.refused", &[])), &wake);
                    return;
                }
                Err(NotSaved::NotYet(why)) => {
                    tracing::warn!(error = %why, "a save is not on disk yet; it is kept and retried");
                    tracked.set(Progress::NotYet, &wake);
                    if written.eventually().await.is_err() {
                        return;
                    }
                }
            }
            tracked.set(Progress::OnDisk, &wake);
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = wake;
    tracked
}

/// Follow a dispatched write ([`crate::adapters::entity::dispatch_handle::DispatchHandle::put`])
/// to its answer: `Ok` is kept (the store commits before the dispatch
/// answers), an `Err` was never kept.
#[cfg(target_arch = "wasm32")]
pub fn track_saved(
    put: crate::adapters::entity::dispatch_handle::DispatchFuture<()>,
    wake: crate::adapters::entity::window_watch::DirtyFlag,
) -> Tracked {
    let tracked = Tracked::at(Progress::Saving);
    let t = tracked.clone();
    wasm_bindgen_futures::spawn_local(async move {
        match put.await {
            Ok(()) => t.set(Progress::OnDisk, &wake),
            Err(why) => t.set(Progress::Failed(why), &wake),
        }
    });
    tracked
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Slot(Rc<RefCell<Vec<(String, bool)>>>);
    impl NoticeSlot for Slot {
        fn key(&self) -> usize {
            Rc::as_ptr(&self.0) as usize
        }
        fn current(&self) -> Option<String> {
            self.0.borrow().last().map(|(t, _)| t.clone())
        }
        fn show(&self, text: String, is_error: bool) {
            self.0.borrow_mut().push((text, is_error));
        }
    }

    /// ⛔ *Can edit* → *Can view* is a narrowing, not a withdrawal: the person
    /// can still open the folder, so the owner is never told *access ended* or
    /// *no new access* — only *changing*, then the role's own sentence once the
    /// dropped grant is revoked. Red with `"view"` mapped back to `Withdraw`
    /// (the review of 11-29: both withdrawal sentences were shown for a view).
    #[test]
    fn a_narrowing_says_the_role_never_that_access_ended() {
        use crate::domain::share::WithdrawalNotice;
        let at = |policy_written, revoked, failed: Option<&str>| WithdrawalNotice {
            policy_written,
            delivered_capability_revoked: revoked,
            failed: failed.map(str::to_string),
            ..Default::default()
        };
        let (written, done, failing) = (at(true, false, None), at(true, true, None), at(true, false, Some("offline")));
        let ended = crate::i18n::t("share.access_ended", &[("name", "Work")]);
        let no_new = crate::i18n::t("share.no_new_access", &[("name", "Work")]);
        let applying = crate::i18n::t("share.applying", &[("name", "Work")]);
        let role = "They can view Work now.";

        let narrow = |n: Option<&WithdrawalNotice>| ack_line(ShareEffect::Narrow, n, "Work", role);
        assert_eq!(narrow(None), (applying.clone(), false, false));
        assert_eq!(narrow(Some(&written)), (applying.clone(), false, false), "not done until the revoke answers");
        assert_eq!(narrow(Some(&done)), (role.to_string(), false, true));
        let (line, error, landed) = narrow(Some(&failing));
        assert!(error && !landed && line.contains("offline"), "{line}");
        for n in [&written, &done, &failing] {
            let line = narrow(Some(n)).0;
            assert!(line != ended && line != no_new && !line.contains("no new access"), "{line}");
        }

        // The two neighbours are unchanged.
        assert_eq!(ack_line(ShareEffect::Withdraw, Some(&done), "Work", role), (ended, false, true));
        assert_eq!(ack_line(ShareEffect::Withdraw, Some(&written), "Work", role), (no_new, false, false));
        assert_eq!(ack_line(ShareEffect::Grant, Some(&written), "Work", "Shared."), ("Shared.".to_string(), false, true));
    }

    /// ⛔ A refusal since the mark is the answer, whatever else commits — the
    /// bug was a refused save waiting on the queued writes of others, then
    /// saying *saved* (audit (h)). Red with the refusal check moved below the
    /// flush check.
    #[test]
    fn a_refusal_since_the_mark_is_never_on_disk() {
        assert_eq!(since(1, 1, 5, 5), Since::OnDisk, "an older refusal is not this write's");
        assert_eq!(since(1, 1, 4, 5), Since::Queued);
        assert_eq!(since(2, 1, 9, 5), Since::Refused, "everything committed, and this write is still not among it");
        assert_eq!(since(2, 1, 4, 5), Since::Refused);
    }

    /// Off wasm there is no write-behind store: the copy is shown at once, as
    /// it was, and nothing says *Saving…*.
    #[test]
    fn with_nothing_to_wait_for_the_copy_is_shown_once() {
        let slot = Slot::default();
        acknowledge(Written {}, "Saved 'x'.".into(), slot.clone());
        assert_eq!(*slot.0.borrow(), vec![("Saved 'x'.".to_string(), false)]);
    }

    /// ⛔ An earlier save must not answer on a line a later one has claimed,
    /// even with the same *Saving…* on it (audit (i)). Red with `still_mine`
    /// back to comparing the text alone.
    #[test]
    fn an_earlier_save_never_answers_for_a_later_one() {
        let slot = Slot::default();
        let saving = "Saving…";
        let a = claim(&slot);
        slot.show(saving.into(), false);
        let b = claim(&slot);
        slot.show(saving.into(), false);
        assert!(!still_mine(&slot, a, saving), "A's commit must not put A's copy over B's Saving…");
        assert!(still_mine(&slot, b, saving));
        slot.show("You typed something".into(), false);
        assert!(!still_mine(&slot, b, saving), "and nobody overwrites a notice the person caused");
        let other = Slot::default();
        let c = claim(&other);
        assert!(still_mine(&slot, b, "You typed something") && c != b, "lines are separate");
    }
}
