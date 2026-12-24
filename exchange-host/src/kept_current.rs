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
//! | **how** one kind is kept (which sources, which model) | the host's [`Keeper`] |
//! | the clock and the spawner | the host's (`plan` takes `now` and returns the job) |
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

use crate::declarations::{Declarations, Kept, KeptSubject};

/// The tightest timer interval: after a pass that changed something or left work.
const MIN_INTERVAL_MS: f64 = 30_000.0;
/// The interval a first timer pass waits after start-up.
const START_INTERVAL_MS: f64 = 120_000.0;
/// The loosest: a reader whose kept set has been quiet for a while.
const MAX_INTERVAL_MS: f64 = 30.0 * 60_000.0;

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

/// ⭐ **One kind's way of being kept, the host's.** The page keeps an adopted app's
/// catalog through its HTTP cache; B, which hosts no apps, keeps folders and feeds.
pub trait Keeper {
    /// Start one pass for `kept`, or `None` when this host does not keep that
    /// kind. Capture what the pass needs now: the future borrows nothing.
    fn start(&self, kept: &Kept, trigger: Trigger, now: f64) -> Option<LocalBoxFuture<'static, Status>>;
}

/// ⭐⭐ **The duty.** Hold one per peer; call [`Self::plan`] from the host's clock.
pub struct KeptCurrent {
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
    /// Over `declarations`, a watch on every prefix the host's kept set is read
    /// from. It starts dirty, so the first look is the start-up pass.
    pub fn new(declarations: Declarations) -> Self {
        KeptCurrent {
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
    /// `kept` is called only when a pass is due, so a host can tick this every
    /// frame. The caller spawns the future; a native test awaits it.
    pub fn plan(
        &mut self,
        kept: impl FnOnce() -> Vec<Kept>,
        keeper: &dyn Keeper,
        now: f64,
    ) -> Option<LocalBoxFuture<'static, ()>> {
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
        let kept = kept();
        // A subject no longer kept has no status: what is shown is what is kept.
        self.status.borrow_mut().retain(|s, _| kept.iter().any(|k| &k.subject == s));
        let jobs: Vec<(KeptSubject, LocalBoxFuture<'static, Status>)> = kept
            .iter()
            .filter_map(|k| keeper.start(k, trigger, now).map(|f| (k.subject.clone(), f)))
            .collect();
        tracing::debug!(?trigger, kept = kept.len(), passes = jobs.len(), "kept-current: a pass");
        let (running, ended, status) = (self.running.clone(), self.ended.clone(), self.status.clone());
        running.set(true);
        Some(Box::pin(async move {
            let mut busy = false;
            for (subject, job) in jobs {
                let s = job.await;
                busy |= s.changed || s.work_left;
                status.borrow_mut().insert(subject, s);
            }
            running.set(false);
            ended.set(Some(busy));
        }))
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
