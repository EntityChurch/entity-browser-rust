//! ⭐ **A shell on a native peer, over `host/process`** (`B-375`; `EXTENSION-HOST-PROCESS` DRAFT 1 +
//! Amendments 1–4, core-rust `entity-sdk-process`).
//!
//! The Terminal window is one caller of an extension the kernel seat built. A terminal **is a process
//! record** (§13.2): `spawn` attached to a pseudo-terminal, `input` numbered by this caller's own
//! `seq` (§5.3), `resize`, `signal`, and what the program prints as an append log under the record
//! (`{record}/output`: a head, pages `0..`). This module is that caller and nothing more:
//!
//! - **The verbs are not here**: start, type, resize, hang up, read the record, read the output are
//!   `entity_sdk_process::client`, and a line of text reaches each as the shared shell's `process`
//!   verb (`entity-shell`, `B-378`) — what a command line and Godot run (`src/domain` only shrinks).
//! - **[`Session`]** — one open shell: the state a window shows, and what the program printed,
//!   handed to the window as bytes (`Change::Output`; the screen is the window's, xterm.js,
//!   `shell::dom::xterm`). It knows no DOM. ⭐ **Its behaviour is
//!   not here**: input numbering and output following are `entity_sdk_process::caller`'s
//!   `InputQueue` and `OutputFollower`, which a command line drives the same way (DESIGN 13-m §11).
//!   This module is their glue to the page: the dispatches, the doorbell (with the page inside it
//!   where the arm can, `HostPeer::subscribe_remote_payload`), and the timers.
//!
//! ⛔ **What the pane may start is the grant's, not ours**: the native peer names the one program
//! its grant admits in its settings record (`terminal_program`), and that is what is spawned. A
//! grant means what it says (Am. 5, arch `-13-l`): whoever's grant covers a process's path with
//! `input` may type into it, which is how a terminal would be shared. ⚠ **Closing is `hangup`, never `terminate`**: an interactive shell ignores SIGTERM
//! (measured, `backend/tests/a_terminal_over_the_connection.rs`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use entity_entity::Entity;
use entity_sdk_dispatch::{dispatch_handle::DispatchHandle, op_error::OpError};
use entity_sdk_process::caller::{Follow, InputQueue, OutputFollower, ReadPacing, Tick};
use entity_sdk_process::client::{self, hang_up, read_output, read_record, record_path, resize, send_input};
use entity_sdk_process::records;

use entity_sdk_port::port::HostPeer;

/// What the pane keeps of what the program printed, for a screen opened after output began. The
/// output log keeps more (`retain`); this is a working copy of its tail.
const OUTPUT_KEPT: usize = 1024 * 1024;

/// The most bytes one `input` carries; keystrokes typed while the window is full go in the next.
const INPUT_CHUNK: usize = 16 * 1024;

/// `input` requests in flight at once. Each is numbered, and the peer holds one that arrives early
/// and applies a repeat once (§5.3, 15.4), so they need not wait for each other.
const INPUT_IN_FLIGHT: usize = 8;

/// With no doorbell, the output is read this often.
const POLL_MS: u32 = 250;

/// Under a doorbell, the output is still read this often: the net under a silent one (T21).
const SAFETY_POLL_MS: u32 = 2_000;

/// A refused output read renews the grant on the first refusal and every this many after.
const RENEW_EVERY: u32 = 40;

// ── the session ───────────────────────────────────────────────────────────────────────────────

/// Where an open shell is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// `spawn` sent, not answered.
    Opening,
    Running,
    /// The process ended; how, as [`ending`] says it.
    Ended(String),
    /// It never started: the peer's refusal (its `status` and `code`), or why the call failed.
    Failed(OpError),
}

/// Something to say beside the state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Output was dropped before this pane read it (the peer's retain bound).
    Missed,
    /// Typing did not reach the shell: the peer's words.
    InputFailed(String),
    /// ⛔ **The native peer hung the shell up**: nothing typed and nothing subscribed to its output
    /// for the spawn's `idle_hangup_ms` (§5.4; the record's `ended_by` is `hangup` only then, a
    /// hangup a caller sends is `caller`). The operator's 12-15 (d) *"Typing did not reach the
    /// shell: signalled"* while the page said *Running* is what this names when it is the cause.
    IdleHangup,
    /// ⛔ **The native peer refuses this page the shell's output**, after a renew: the shell runs and
    /// nothing it prints can show. Was a debug line over a blank screen (12-15 (e), T-1).
    OutputRefused(String),
}

/// What changed, for the window: the program printed (`true`: the doorbell carried it) or the state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Output(Vec<u8>, bool),
    State,
}

struct Inner {
    state: State,
    at: Option<String>,
    /// Where this pane is in the output log; `None` until the shell started.
    output: Option<OutputFollower>,
    /// The tail of what the program printed ([`OUTPUT_KEPT`]), and the size in cells.
    shown: Vec<u8>,
    size: (u16, u16),
    /// Typed bytes, numbered in this pane's own sequence and sent without waiting for each other.
    input: InputQueue,
    pumping: bool,
    /// The peer rang while a pump was running: run once more.
    rung: bool,
    /// The size asked for and not yet sent.
    size_wanted: Option<(u16, u16)>,
    resizing: bool,
    /// The doorbell is held (or being opened): dropping it unsubscribes.
    doorbell: Option<entity_sdk_port::port::Held>,
    doorbell_asked: bool,
    /// Something to say beside the state: typing that did not arrive, output that was dropped.
    notice: Option<Notice>,
    /// Reads after typing, until the doorbell shows it delivers (`caller::ReadPacing`).
    pacing: ReadPacing,
    /// Output reads refused in a row, and whether a timer read is running.
    refusals: u32,
    polling: bool,
}

thread_local! {
    /// The open sessions, by key. A doorbell's ring is `Send + Sync` and cannot hold a session; it
    /// holds the key and finds the session here, on the one thread the page runs on.
    static SESSIONS: RefCell<HashMap<u64, Weak<Session>>> = RefCell::new(HashMap::new());
    static NEXT_KEY: Cell<u64> = const { Cell::new(1) };
}

/// ⭐ **One open shell on a native peer.** Opened by [`Session::open`], ended by [`Session::hang_up`]
/// or by being dropped (the window closed): a dropped session hangs its shell up.
pub struct Session {
    key: u64,
    dispatch: DispatchHandle,
    host: String,
    program: String,
    inner: RefCell<Inner>,
    on_change: Box<dyn Fn(Change)>,
}

impl Session {
    /// Open `program` on `host` as `me` (this page's peer, as its port), at `cols`×`rows`. `None`
    /// when `me` has no route to dispatch on. `on_change` is called after each change, with no
    /// borrow held.
    pub fn open(
        me: &dyn HostPeer,
        host: &str,
        program: &str,
        cols: u16,
        rows: u16,
        on_change: impl Fn(Change) + 'static,
    ) -> Option<Rc<Session>> {
        let dispatch = me.dispatch()?;
        let key = NEXT_KEY.with(|k| {
            let v = k.get();
            k.set(v + 1);
            v
        });
        let session = Rc::new(Session {
            key,
            dispatch,
            host: host.to_string(),
            program: program.to_string(),
            inner: RefCell::new(Inner {
                state: State::Opening,
                at: None,
                output: None,
                shown: Vec::new(),
                size: (cols.max(2), rows.max(1)),
                input: InputQueue::new(INPUT_IN_FLIGHT, INPUT_CHUNK),
                pumping: false,
                rung: false,
                size_wanted: None,
                resizing: false,
                doorbell: None,
                doorbell_asked: false,
                notice: None,
                pacing: ReadPacing::new(),
                refusals: 0,
                polling: false,
            }),
            on_change: Box::new(on_change),
        });
        SESSIONS.with(|s| s.borrow_mut().insert(key, Rc::downgrade(&session)));
        let idempotency = format!("pane-{}-{key}", crate::base::clock::now_ms());
        let weak = Rc::downgrade(&session);
        let (dispatch, host, program) = (session.dispatch.clone(), host.to_string(), program.to_string());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let answer = client::spawn_terminal(&dispatch, &host, &program, cols, rows, Some(client::IDLE_HANGUP_MS), &idempotency).await;
            let Some(s) = weak.upgrade() else {
                // The window closed while the shell started: hang it up rather than leave it to the
                // idle timer.
                if let Ok(a) = answer {
                    let _ = hang_up(&dispatch, &host, &record_path(&host, &a.record.id)).await;
                }
                return;
            };
            {
                let mut i = s.inner.borrow_mut();
                match answer {
                    Ok(a) => {
                        i.at = Some(record_path(&host, &a.record.id));
                        i.output = Some(OutputFollower::new(a.log));
                        i.state = State::Running;
                    }
                    Err(why) => i.state = State::Failed(why),
                }
            }
            (s.on_change)(Change::State);
            s.ring();
        });
        Some(session)
    }

    /// This session's number on this page: what a window keys its screen element by.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn state(&self) -> State {
        self.inner.borrow().state.clone()
    }

    pub fn notice(&self) -> Option<Notice> {
        self.inner.borrow().notice.clone()
    }

    /// What the program printed so far (its last [`OUTPUT_KEPT`] bytes): what a screen opened now
    /// shows first.
    pub fn output_so_far(&self) -> Vec<u8> {
        self.inner.borrow().shown.clone()
    }

    /// Keep `bytes` as printed, and hand them to the window; `pushed`: the doorbell carried them.
    fn printed(&self, bytes: Vec<u8>, pushed: bool) {
        {
            let mut i = self.inner.borrow_mut();
            i.shown.extend_from_slice(&bytes);
            let over = i.shown.len().saturating_sub(OUTPUT_KEPT);
            if over > 0 {
                i.shown.drain(..over);
            }
        }
        (self.on_change)(Change::Output(bytes, pushed));
    }

    /// ⭐ **Open the doorbell once the process exists**: a subscription on the native peer to the
    /// output log's pages, which rings when one is written, and which is also what keeps the shell
    /// from being hung up as idle (§5.4: a subscription overlapping `{log}/*`). ⛔ It was `{record}/*`,
    /// which Am. 8 moved the log out of: it rang for nothing and kept nothing alive (12-15 (f)).
    /// Cheap to call every frame: it does something once, again after a renew.
    pub fn attach_doorbell(&self, me: &dyn HostPeer) {
        let pattern = {
            let mut i = self.inner.borrow_mut();
            let Some(log) = i.output.as_ref().map(|f| f.log().to_string()) else { return };
            if i.doorbell_asked || !matches!(i.state, State::Running) {
                return;
            }
            i.doorbell_asked = true;
            format!("{log}/*")
        };
        let key = self.key;
        // ⭐ The page inside its notification where this host can (T2: ≈ 50 ms a keystroke), the
        // path alone where it cannot (the Worker arm); either way the follower decides what to read.
        let payload = move |path: Option<String>, entity: Option<Entity>| {
            if let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) {
                s.delivered(path, entity);
            }
        };
        let bare = move |path: Option<String>| {
            if let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) {
                s.delivered(path, None);
            }
        };
        let subscribing = me
            .subscribe_remote_payload(&self.host, pattern.clone(), Box::new(payload), false)
            .or_else(|| me.subscribe_remote(&self.host, pattern, Box::new(bare), false));
        let Some(fut) = subscribing else {
            // No doorbell on this arm: read on a timer instead.
            self.poll_while_running(POLL_MS);
            return;
        };
        crate::adapters::entity::dispatch_ext::run_local(async move {
            let held = fut.await;
            let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) else { return };
            match held {
                Ok(h) => s.inner.borrow_mut().doorbell = Some(h),
                Err(e) => {
                    tracing::warn!(error = %e, "terminal: no doorbell on the native peer; reading on a timer");
                    s.poll_while_running(POLL_MS);
                    s.ring();
                    return;
                }
            }
            // ⚠ A doorbell can go silent with nothing said (T21: measured, 2 runs in 4): a slow read
            // under it, so a silent one costs seconds and not a frozen screen. One head read when
            // nothing is new.
            s.poll_while_running(SAFETY_POLL_MS);
            // Anything written before the subscription took is read now.
            s.ring();
        });
    }

    /// Read every `ms` while the shell runs, unless a timer read already is. Ends with the session.
    fn poll_while_running(&self, ms: u32) {
        if std::mem::replace(&mut self.inner.borrow_mut().polling, true) {
            return;
        }
        let key = self.key;
        crate::adapters::entity::dispatch_ext::run_local(async move {
            loop {
                entity_sdk_dispatch::dispatch_handle::delay_ms(ms).await;
                let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) else { return };
                if !matches!(s.state(), State::Running) {
                    return;
                }
                s.ring();
            }
        });
    }

    /// ⭐ **Read the echo without waiting on the doorbell**: arm `first` ms, then read as the pacing
    /// says, until the doorbell shows it delivers (B-375: a stale route back to this page left every
    /// keystroke's echo to the 2 s safety read).
    fn pace(&self, first: Option<u32>) {
        let (Some(mut wait), key) = (first, self.key) else { return };
        crate::adapters::entity::dispatch_ext::run_local(async move {
            loop {
                entity_sdk_dispatch::dispatch_handle::delay_ms(wait).await;
                let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) else { return };
                let tick = s.inner.borrow_mut().pacing.tick();
                let Tick::Read { then } = tick else { return };
                if !matches!(s.state(), State::Running) {
                    return;
                }
                s.ring();
                let Some(ms) = then else { return };
                wait = ms;
            }
        });
    }

    /// A notification from the native peer: show the page it carries, or read what it says is new.
    fn delivered(self: &Rc<Self>, path: Option<String>, entity: Option<Entity>) {
        let follow = {
            let mut i = self.inner.borrow_mut();
            if !matches!(i.state, State::Running) {
                return;
            }
            i.pacing.heard();
            let Some(f) = i.output.as_mut() else { return };
            f.event(path.as_deref(), entity.as_ref())
        };
        match follow {
            Follow::Bytes(bytes) => self.printed(bytes, true),
            Follow::Read => self.ring(),
            Follow::Ended => {
                let s = self.clone();
                crate::adapters::entity::dispatch_ext::run_local(async move { s.finish().await });
            }
            Follow::Nothing => {}
        }
    }

    /// Read what is new in the output log, unless a read is already running, which then reads once
    /// more. A page a notification brought meanwhile is not shown twice: the follower drops it.
    fn ring(self: &Rc<Self>) {
        {
            let mut i = self.inner.borrow_mut();
            if i.output.is_none() {
                return;
            }
            if i.pumping {
                i.rung = true;
                return;
            }
            i.pumping = true;
            i.rung = false;
        }
        let s = self.clone();
        crate::adapters::entity::dispatch_ext::run_local(async move {
            loop {
                let Some((log, from)) = s.inner.borrow().output.as_ref().map(|f| (f.log().to_string(), f.next_page())) else {
                    s.inner.borrow_mut().pumping = false;
                    return;
                };
                let read = read_output(&s.dispatch, &s.host, &log, from).await;
                let mut refused = None;
                let (printed, ended) = {
                    let mut i = s.inner.borrow_mut();
                    let Inner { output, notice, refusals, .. } = &mut *i;
                    match (read, output.as_mut()) {
                        (Ok(r), Some(f)) => {
                            *refusals = 0;
                            if matches!(notice, Some(Notice::OutputRefused(_))) {
                                *notice = None;
                            }
                            if r.missed {
                                *notice = Some(Notice::Missed);
                            }
                            let bytes = f.take_pages(r.pages);
                            if r.ended {
                                f.read_ended();
                            }
                            (bytes, r.ended)
                        }
                        (Err(e), _) if e.status() == Some(403) => {
                            refused = Some(e.to_string());
                            (Vec::new(), false)
                        }
                        (Err(e), _) => {
                            tracing::debug!(error = %e, "terminal: an output read failed; the next ring reads again");
                            (Vec::new(), false)
                        }
                        (Ok(_), None) => (Vec::new(), false),
                    }
                };
                if !printed.is_empty() {
                    let arm = s.inner.borrow_mut().pacing.took();
                    s.pace(arm);
                    s.printed(printed, false);
                }
                if ended {
                    s.finish().await;
                }
                if let Some(why) = refused {
                    s.refused(why).await;
                }
                let mut i = s.inner.borrow_mut();
                if i.rung && matches!(i.state, State::Running) {
                    i.rung = false;
                    continue;
                }
                i.pumping = false;
                return;
            }
        });
    }

    /// ⭐ **A refused output read: renew, then say so.** A grant widened after this page connected
    /// is presented only after `connect:renew` (core §4.4), and these reads do not go through the
    /// app's ladder: so renew once, read again, and ask for the doorbell again; refused after that,
    /// the pane says it (renewing again every [`RENEW_EVERY`] refusals, for a grant given later).
    async fn refused(self: &Rc<Self>, why: String) {
        let n = {
            let mut i = self.inner.borrow_mut();
            i.refusals += 1;
            i.refusals
        };
        if n % RENEW_EVERY == 1 && self.dispatch.renew(self.host.clone()).await.is_ok() {
            let mut i = self.inner.borrow_mut();
            i.rung = true;
            i.doorbell_asked = i.doorbell.is_some();
            return;
        }
        self.inner.borrow_mut().notice = Some(Notice::OutputRefused(why));
        (self.on_change)(Change::State);
    }

    /// The output log ended: the state says how, from the record.
    async fn finish(self: &Rc<Self>) {
        let at = {
            let i = self.inner.borrow();
            if !matches!(i.state, State::Running) {
                return;
            }
            i.at.clone()
        };
        let Some(at) = at else { return };
        let record = read_record(&self.dispatch, &self.host, &at).await.ok();
        self.ended(record.as_ref());
    }

    /// ⭐ **The record is the truth, and the page asks it** when something says the shell may have
    /// ended without the output log telling this pane: the peer answered an `input` with an ended
    /// state, or a hangup was sent. Before this, a pane that missed the log's end said *Running*
    /// forever, and *Hang up* did nothing (operator 12-15 (d)). Nothing moves while it runs.
    async fn reconcile(self: &Rc<Self>) {
        let Some(at) = self.inner.borrow().at.clone() else { return };
        if let Ok(r) = read_record(&self.dispatch, &self.host, &at).await {
            if r.state != records::STATE_RUNNING && r.state != records::STATE_STARTING {
                self.ended(Some(&r));
            }
        }
    }

    /// The shell ended, as `record` says (`None`: it could not be read, so *exited*).
    fn ended(&self, record: Option<&records::ProcessRecord>) {
        let how = record.map_or_else(|| records::STATE_EXITED.to_string(), client::ending);
        let idle = record.is_some_and(|r| r.ended_by.as_deref() == Some(records::ENDED_BY_HANGUP));
        let held = {
            let mut i = self.inner.borrow_mut();
            if !matches!(i.state, State::Running) {
                return;
            }
            i.state = State::Ended(how);
            if idle {
                i.notice = Some(Notice::IdleHangup);
            }
            i.doorbell.take()
        };
        drop(held); // unsubscribed with no borrow held
        (self.on_change)(Change::State);
    }

    /// ⭐ **Type `bytes` into the shell.** Queued behind what was typed before, and sent at once
    /// up to [`INPUT_IN_FLIGHT`] requests, each numbered in this pane's own sequence: the peer
    /// applies them in that order however they arrive (§5.3, 15.4).
    pub fn type_bytes(self: &Rc<Self>, bytes: &[u8]) {
        {
            let mut i = self.inner.borrow_mut();
            if !matches!(i.state, State::Running) {
                return;
            }
            i.input.push(bytes);
        }
        self.flush_input();
    }

    /// Send every request that may go now, each on its own.
    fn flush_input(self: &Rc<Self>) {
        loop {
            let (at, (seq, bytes)) = {
                let mut i = self.inner.borrow_mut();
                let Some(at) = i.at.clone() else { return };
                let Some(next) = i.input.next_send() else { return };
                (at, next)
            };
            let s = self.clone();
            crate::adapters::entity::dispatch_ext::run_local(async move {
                let mut answer = send_input(&s.dispatch, &s.host, &at, seq, bytes.clone()).await;
                if matches!(answer, Err(OpError::Dispatch(_))) {
                    // No answer (a refusal is an answer): the same `seq` again, applied at most once.
                    answer = send_input(&s.dispatch, &s.host, &at, seq, bytes).await;
                }
                let (failed, arm) = {
                    let mut i = s.inner.borrow_mut();
                    match answer {
                        Ok(a) => {
                            i.input.answered(seq, &a);
                            (i.input.ended().map(|state| Notice::InputFailed(state.to_string())), i.pacing.typed())
                        }
                        Err(why) => {
                            i.input.abandon();
                            (Some(Notice::InputFailed(why.to_string())), None)
                        }
                    }
                };
                s.pace(arm);
                if let Some(n) = failed {
                    s.inner.borrow_mut().notice = Some(n);
                    (s.on_change)(Change::State);
                    s.reconcile().await;
                    return;
                }
                s.flush_input();
            });
        }
    }

    /// The screen is now `cols`×`rows`: the peer is told, the latest size winning over any still in
    /// flight.
    pub fn resize(self: &Rc<Self>, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        {
            let mut i = self.inner.borrow_mut();
            if i.size == (cols, rows) {
                return;
            }
            i.size = (cols, rows);
            i.size_wanted = Some((cols, rows));
            if i.resizing {
                return;
            }
            i.resizing = true;
        }
        let s = self.clone();
        crate::adapters::entity::dispatch_ext::run_local(async move {
            loop {
                let (at, want) = {
                    let mut i = s.inner.borrow_mut();
                    match (i.at.clone(), i.size_wanted.take()) {
                        (Some(at), Some(want)) if matches!(i.state, State::Running) => (at, want),
                        // Not started yet: the size waits for the next resize after it has.
                        (_, want) => {
                            i.size_wanted = want;
                            i.resizing = false;
                            return;
                        }
                    }
                };
                if let Err(why) = resize(&s.dispatch, &s.host, &at, want.0, want.1).await {
                    tracing::debug!(%why, "terminal: a resize was refused");
                }
            }
        });
    }

    /// Hang the shell up. The state moves when the peer's log says it ended, or, when the log's end
    /// never reaches this pane (the shell had already ended), when the record does.
    pub fn hang_up(&self) {
        let Some(at) = self.inner.borrow().at.clone() else { return };
        let (dispatch, host, key) = (self.dispatch.clone(), self.host.clone(), self.key);
        crate::adapters::entity::dispatch_ext::run_local(async move {
            if let Err(why) = hang_up(&dispatch, &host, &at).await {
                tracing::warn!(%why, "terminal: the hangup was refused");
            }
            // The window still open (not a drop): read where the shell is.
            if let Some(s) = SESSIONS.with(|m| m.borrow().get(&key).and_then(Weak::upgrade)) {
                s.reconcile().await;
            }
        });
    }
}

impl Drop for Session {
    /// The window closed: the shell goes with it, now rather than at the idle timer.
    fn drop(&mut self) {
        SESSIONS.with(|s| s.borrow_mut().remove(&self.key));
        let running = matches!(self.inner.borrow().state, State::Running);
        if running {
            self.hang_up();
        }
    }
}
