//! ⭐⭐ **Keep the kept set current** — `B-323` slice 3b, `DESIGN-2026-12-07-g` §5–§6.
//!
//! One duty runs every [`Kept`] subject through the entry point (DX §6.0) at the
//! triggers DX §6.6 names, **whatever window is open**. What it owns, and what it
//! leaves to the host:
//!
//! | | whose |
//! |---|---|
//! | **when** a pass runs (start-up, a changed declaration, the self-spaced timer) | this duty |
//! | that two passes never overlap | this duty |
//! | what each subject's last pass came to ([`Status`], with `looked`) | this duty |
//! | **which records declare** a kind, and **how** one subject of it is kept (sources, model, held copy) | **the kind's** [`KeptKind`], in its own package |
//! | the clock and the spawner | the host's (`plan` takes `now` and returns the job) |
//!
//! ⭐ **No host names a kind** (`DESIGN-2026-12-08-j`): the page and B hand this the same standard kinds
//! (`peer-duties`), plus the page's one named extra, and the duty asks each kind for its declarations
//! and its pass over the host's [`HostPeer`]. Until 12-08 (j) the plug-in was per HOST (a `Keeper` that
//! matched on the kind), so the feed's arm was built twice and the two drifted.
//!
//! ⚠ **A timer pass is never a dial** (DX §6.0, §19-4, §20-4): it runs with
//! [`Trigger::Timer`], and the entry point asks every source in `OpenOnly`. For a
//! kind kept over HTTP that means the timer pass looks at nothing and says so
//! (`looked: false`), which is the point: the reader's idle cost is zero.
//!
//! **Self-spacing** (design §5.2): the next timer pass is measured from the END of
//! the last pass, so a long pass never stacks a second one. A pass that changed
//! something or left work tightens the interval; a quiet one backs it off.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use entity_sdk::exchange::{LocalBoxFuture, Trigger};

use entity_browser_host_port::port::HostPeer;

use crate::declarations::{Declarations, Kept, KeptSubject};

/// The tightest timer interval: after a pass that changed something or left work.
const MIN_INTERVAL_MS: f64 = 30_000.0;
/// The interval a first timer pass waits after start-up.
const START_INTERVAL_MS: f64 = 120_000.0;
/// The loosest: a reader whose kept set has been quiet for a while.
const MAX_INTERVAL_MS: f64 = 30.0 * 60_000.0;
/// ⭐ **How many kept subjects one pass works on at once** (B-324 4f). The subjects are independent,
/// and run one after another a pass waited on every unreachable author in turn: a followed peer with
/// no known address costs the dispatch ladder's ~9 s (`remote_read`'s establish retries, which exist
/// for a peer met by name), so fifty follows made a start-up pass take minutes before the reachable
/// ones were current. Bounded, so fifty follows do not open fifty fetches at once.
const PARALLEL: usize = 4;

/// What one kept subject's last pass came to (design §5.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Why that pass ran.
    pub trigger: Trigger,
    /// ⛔ DX §6.6: `false` is *could not look*, which is never *current*.
    pub looked: bool,
    /// The held copy changed.
    pub changed: bool,
    /// The pass left work (a truncated walk, DX §19-3): the next is not backed off.
    pub work_left: bool,
    /// What happened, in the words the host's ledger uses: whose fact it is.
    pub outcome: String,
    /// When the pass started (the host's clock).
    pub at: f64,
}

/// ⭐⭐ **One kind of kept subject: which records declare it, and how one subject is kept.**
/// Implemented once, in the kind's own package, over the host's port; every host runs the same impl.
/// This is where a kind is distinct (its declarations, its layout, its `Model`, how it is held); when
/// a pass runs, whether it may dial and how the walk is ordered are shared and are not a kind's.
pub trait KeptKind {
    /// The kind's name: the `kind` of every [`KeptSubject`] it declares.
    fn kind(&self) -> &'static str;
    /// Every prefix [`declared`](Self::declared) reads under `me`, for the duty's one watch
    /// (`Trigger::DeclarationChanged`).
    fn declaration_prefixes(&self, me: &str) -> Vec<String>;
    /// ⭐ The subjects of this kind the port's own tree declares (the population, `AP77`). A row under
    /// a prefix that is not a declaration is skipped and does not hide the others.
    fn declared(&self, port: &dyn HostPeer) -> Vec<Kept>;
    /// One pass for `kept`, capturing what it needs now: the future borrows nothing. `None` when this
    /// kind is kept by a duty of its own (folders: `KeptSync`) or has no pass yet; the subject is still
    /// in the kept set, so it is still in reach.
    fn pass(&self, port: &dyn HostPeer, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>>;
}

/// ⭐ **The kept set**, sorted: every kind's declarations in `port`'s own tree.
pub fn kept_set(port: &dyn HostPeer, kinds: &[Rc<dyn KeptKind>]) -> Vec<Kept> {
    let mut out: Vec<Kept> = kinds.iter().flat_map(|k| k.declared(port)).collect();
    out.sort();
    out.dedup();
    out
}

/// Every prefix `kinds` read their declarations from under `me`, sorted and deduplicated.
pub fn declaration_prefixes(kinds: &[Rc<dyn KeptKind>], me: &str) -> Vec<String> {
    let mut out: Vec<String> = kinds.iter().flat_map(|k| k.declaration_prefixes(me)).collect();
    out.sort();
    out.dedup();
    out
}

/// ⭐⭐ **The duty.** Hold one per peer; call [`Self::plan`] from the host's clock.
pub struct KeptCurrent {
    kinds: Vec<Rc<dyn KeptKind>>,
    declarations: Declarations,
    /// A pass that may dial is due, and why: `Startup` until the first one, then
    /// `DeclarationChanged`. `None`: the next pass is the timer's.
    due: Option<Trigger>,
    /// When the timer's next pass is due; `None` until a pass has ended.
    next_timer_at: Option<f64>,
    interval_ms: f64,
    running: Rc<Cell<bool>>,
    /// Set by a pass when it ends; the next [`Self::plan`] reads it with its clock.
    ended: Rc<Cell<Option<bool>>>,
    status: Rc<RefCell<BTreeMap<KeptSubject, Status>>>,
}

impl KeptCurrent {
    /// The duty over `kinds` on `port`'s peer, watching every prefix their declarations are read from.
    /// The watch starts dirty, so the first look is the start-up pass.
    pub fn new(port: &dyn HostPeer, kinds: Vec<Rc<dyn KeptKind>>) -> Self {
        let declarations = Declarations::new(port, &declaration_prefixes(&kinds, &port.peer_id()));
        KeptCurrent {
            kinds,
            declarations,
            due: Some(Trigger::Startup),
            next_timer_at: None,
            interval_ms: START_INTERVAL_MS,
            running: Rc::new(Cell::new(false)),
            ended: Rc::new(Cell::new(None)),
            status: Rc::default(),
        }
    }

    /// ⭐ **What is due at `now`**, as one future that borrows nothing, or `None`.
    /// The kept set is read only when a pass is due, so a host can tick this every
    /// frame. The caller spawns the future; a native test awaits it.
    pub fn plan(&mut self, port: &dyn HostPeer, now: f64) -> Option<LocalBoxFuture<'static, ()>> {
        if let Some(busy) = self.ended.take() {
            self.interval_ms = if busy {
                MIN_INTERVAL_MS
            } else {
                (self.interval_ms * 2.0).min(MAX_INTERVAL_MS)
            };
            self.next_timer_at = Some(now + self.interval_ms);
        }
        if self.declarations.take_changed() {
            // The first look keeps `Startup`.
            self.due.get_or_insert(Trigger::DeclarationChanged);
        }
        if self.running.get() {
            return None;
        }
        let trigger = match self.due.take() {
            Some(t) => t,
            None if self.next_timer_at.is_some_and(|at| now >= at) => {
                self.next_timer_at = None;
                Trigger::Timer
            }
            None => return None,
        };
        let kept = kept_set(port, &self.kinds);
        // A subject no longer kept has no status: what is shown is what is kept.
        self.status.borrow_mut().retain(|s, _| kept.iter().any(|k| &k.subject == s));
        let jobs: Vec<(KeptSubject, LocalBoxFuture<'static, Status>)> = kept
            .iter()
            .filter_map(|k| {
                let kind = self.kinds.iter().find(|kind| kind.kind() == k.subject.kind)?;
                kind.pass(port, k, trigger, now).map(|f| (k.subject.clone(), f))
            })
            .collect();
        tracing::debug!(?trigger, kept = kept.len(), passes = jobs.len(), "kept-current: a pass");
        let (running, ended, status) = (self.running.clone(), self.ended.clone(), self.status.clone());
        running.set(true);
        Some(Box::pin(async move {
            use futures_util::stream::{self, StreamExt};
            let busy = Rc::new(Cell::new(false));
            // Each subject's status lands as it finishes, so a surface sees a fast one at once.
            stream::iter(jobs.into_iter().map(|(subject, job)| async move { (subject, job.await) }))
                .buffer_unordered(PARALLEL)
                .for_each(|(subject, s)| {
                    busy.set(busy.get() || s.changed || s.work_left);
                    status.borrow_mut().insert(subject, s);
                    std::future::ready(())
                })
                .await;
            running.set(false);
            ended.set(Some(busy.get()));
        }))
    }

    /// The kinds this duty keeps, in the order the host gave them.
    pub fn kinds(&self) -> Vec<&'static str> {
        self.kinds.iter().map(|k| k.kind()).collect()
    }

    /// The kept set now, over `port`.
    pub fn kept(&self, port: &dyn HostPeer) -> Vec<Kept> {
        kept_set(port, &self.kinds)
    }

    /// Every kept subject's last pass, for a surface (design §5.4).
    pub fn status(&self) -> BTreeMap<KeptSubject, Status> {
        self.status.borrow().clone()
    }

    /// When the timer's next pass is due, if a pass has ended.
    pub fn next_timer_at(&self) -> Option<f64> {
        self.next_timer_at
    }
}
