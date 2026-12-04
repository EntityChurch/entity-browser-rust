//! **B's duty thread — one OS thread, a current-thread runtime and a
//! `LocalSet`, so a body written for the browser's one thread runs here
//! unchanged.** `DESIGN-2026-11-27-j` §6, slice S1.
//!
//! # Why a thread, and not making the loop `Send`
//!
//! The folder loop holds `Rc<RefCell<Bells>>` and `dispatch::fence` keeps its
//! state in a `thread_local!` (`DESIGN-27-j` §5, obstacle 1). Those are correct
//! for the browser, where there is only one thread. B's runtime is tokio
//! `rt-multi-thread`, and `tokio::spawn` there demands `Send`. Making the body
//! `Send` would change the wasm body for a native reason, so B gets the browser's
//! execution model instead: **every duty future is spawned with
//! `spawn_local` on this one thread, and never moves.**
//!
//! What crosses the boundary is a `Send` **closure** that *builds* the
//! future on the duty thread, so the future itself never has to be `Send`.
//!
//! # Lifetime: started with a running peer, joined by its stop
//!
//! [`DutyThread::stop`] signals the thread, which then **drops its `LocalSet`**
//! (cancelling every task at its next `.await`, with each task's destructors
//! running on this thread), drops its runtime, and exits. `stop` joins it before
//! returning. So when `BackendPeer::stop` returns, nothing of the peer's duty is
//! still running.
//!
//! ⚠ **Bounded only if no task blocks.** Cancellation happens at an `.await`. A
//! task stuck in a synchronous call (a `std::fs` call on a hung mount) holds the
//! join for as long as that call takes. This is `MODEL-NATIVE-HOST-RUNTIME` §4's
//! class, and it is why a duty body must not make blocking calls.
//!
//! ⚠ **A cancelled task loses an in-flight write.** It is cancelled, not drained.
//! Whether a drain is owed is `B-202`'s question (its gate comes first), and
//! this module does not answer it.
//!
//! ⚠ **For S4: the SDK's native drop paths spawn on `Handle::try_current()`**
//! (e.g. a subscription handle's unsubscribe, `bindings/sdk/src/subscription.rs`).
//! A handle dropped on this thread queues that RPC on *this* runtime, so a
//! handle dropped by the shutdown itself sends nothing. The remote side's lease
//! expiry is what cleans that up, and S4's gates should not assume otherwise.

use std::future::Future;
use std::pin::Pin;

use tokio::sync::{mpsc, oneshot};

/// A job: a `Send` closure that, run on the duty thread, yields the
/// (possibly `!Send`) future to spawn there.
type Job = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()>>> + Send>;

/// The duty thread is stopped (or its thread died); the job was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stopped;

/// One running duty thread. Stopped and joined by [`stop`](Self::stop) or on
/// drop.
pub(crate) struct DutyThread {
    jobs: Option<mpsc::UnboundedSender<Job>>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DutyThread {
    /// Start the thread. `name` is the OS thread name, which is what a
    /// `top -H` or a panic message shows.
    ///
    /// The runtime is built here, on the caller's thread, so a failure is this
    /// call's `Err` rather than a thread that dies silently. (Building a runtime
    /// inside another runtime's context is allowed; only `block_on` and drop
    /// are not, and both happen on the duty thread.)
    pub(crate) fn start(name: &str) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let (jobs, mut rx) = mpsc::unbounded_channel::<Job>();
        let (stop, mut stop_rx) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, async move {
                // Seam 4: this thread's spawner, for code written against
                // `files-host`'s `run_local` / `write_now`. Installed INSIDE the
                // `LocalSet` and dropped with this block, because `spawn_local`
                // panics outside one.
                use entity_browser_files_host::spawn::{install, LocalFuture, Spawner};
                let spawner: Spawner = std::rc::Rc::new(|f: LocalFuture| {
                    tokio::task::spawn_local(f);
                });
                let _spawner = install(spawner);
                loop {
                    tokio::select! {
                        // A stop wins over a queued job: a job arriving with the
                        // stop is not started only to be cancelled at once.
                        biased;
                        _ = &mut stop_rx => break,
                        job = rx.recv() => match job {
                            Some(make) => {
                                tokio::task::spawn_local(make());
                            }
                            None => break,
                        },
                    }
                }
            });
            // Cancels every task still on the set; their destructors run here.
            drop(local);
            drop(runtime);
        })?;
        Ok(DutyThread { jobs: Some(jobs), stop: Some(stop), thread: Some(thread) })
    }

    /// Run `make()` on the duty thread and spawn the future it returns there.
    ///
    /// `Err(Stopped)` once [`stop`](Self::stop) has been called, or if the
    /// thread is gone, so a caller can tell *refused* from *queued*.
    // The folder loop (`folder_loop.rs`, S4.2) is its caller outside the tests.
    pub(crate) fn spawn<F, Fut>(&self, make: F) -> Result<(), Stopped>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        let jobs = self.jobs.as_ref().ok_or(Stopped)?;
        let job: Job = Box::new(move || Box::pin(make()));
        jobs.send(job).map_err(|_| Stopped)
    }

    /// Signal the thread and wait for it to exit. Idempotent.
    pub(crate) fn stop(&mut self) {
        // Refuse new jobs first, so nothing is queued behind the stop.
        self.jobs = None;
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            // `Err` is a panic on the duty thread. It is over by now, and
            // re-raising it here would take down the caller (a stop, holding
            // the peers lock), so it is logged instead.
            if thread.join().is_err() {
                log::error!("backend duty thread panicked before it was stopped");
            }
        }
    }
}

impl Drop for DutyThread {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc as std_mpsc, Arc};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    /// ⭐ The reason the thread exists. The future holds an `Rc` across two
    /// `.await`s, a yield and a timer, so it is `!Send` and cannot be
    /// `tokio::spawn`ed (this would not compile as a `tokio::spawn`). It runs
    /// on the named thread and its timer fires, which is what a native `tick`
    /// on an interval needs.
    #[test]
    fn a_not_send_future_runs_to_completion_on_the_duty_thread() {
        let duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        let (tx, rx) = std_mpsc::channel();
        duty.spawn(move || async move {
            let counter = Rc::new(Cell::new(0u32));
            let held = counter.clone();
            tokio::task::yield_now().await;
            held.set(held.get() + 1);
            tokio::time::sleep(Duration::from_millis(10)).await;
            held.set(held.get() + 1);
            let thread = std::thread::current().name().map(str::to_owned);
            let _ = tx.send((counter.get(), thread));
        })
        .expect("a running duty thread takes a job");
        let (count, thread) = rx.recv_timeout(WAIT).expect("the !Send future completed");
        assert_eq!(count, 2);
        assert_eq!(thread.as_deref(), Some("b-duty-test"));
    }

    /// ⭐ *B's shutdown joins it.* A task that would never finish is still
    /// running when `stop` is called. When `stop` returns, the task has been
    /// dropped, on the duty thread, and the thread has exited, with no waiting
    /// and no sleep in between.
    #[test]
    fn stop_joins_the_thread_and_drops_what_was_still_running() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let (started_tx, started_rx) = std_mpsc::channel();
        let mut duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        let flag = dropped.clone();
        duty.spawn(move || async move {
            let _flag = DropFlag(flag);
            let _not_send = Rc::new(());
            let _ = started_tx.send(());
            std::future::pending::<()>().await;
        })
        .expect("a running duty thread takes a job");
        started_rx.recv_timeout(WAIT).expect("the task started");
        assert!(!dropped.load(Ordering::SeqCst), "nothing dropped it before stop");

        duty.stop();

        assert!(dropped.load(Ordering::SeqCst), "stop returned before the task was dropped");
        assert!(duty.thread.is_none(), "stop returned without joining");
    }

    /// After `stop`, a job is refused, not queued into a channel nobody reads.
    #[test]
    fn a_spawn_after_stop_is_refused() {
        let mut duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        duty.stop();
        duty.stop(); // idempotent
        assert_eq!(duty.spawn(|| async {}), Err(Stopped));
    }

    /// `BackendPeer::stop` runs on a tokio worker of the shell's multi-thread
    /// runtime, under a lock. Stopping from there must not panic (dropping a
    /// runtime from inside an async context does, which is why the runtime is
    /// dropped on the duty thread and never here).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stopping_from_inside_a_multi_thread_runtime_does_not_panic() {
        let mut duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        let (tx, rx) = oneshot::channel();
        duty.spawn(move || async move {
            let _ = tx.send(Rc::new(7u8).as_ref().to_owned());
        })
        .expect("a running duty thread takes a job");
        assert_eq!(tokio::time::timeout(WAIT, rx).await.expect("in time").expect("sent"), 7);
        duty.stop();
        assert!(duty.thread.is_none());
    }

    /// ⭐ **Seam 4 on B** (`DESIGN-2026-11-27-a` §4, slice 3): code written for
    /// the page calls `files-host`'s `run_local`, whose native arm with no
    /// spawner polls once and drops a future that pends. On the duty thread it
    /// must complete, because the thread installed `spawn_local` as its spawner.
    #[test]
    fn run_local_on_the_duty_thread_completes_a_flow_that_pends() {
        let duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        let (tx, rx) = std_mpsc::channel();
        duty.spawn(move || async move {
            entity_browser_files_host::spawn::run_local(async move {
                tokio::task::yield_now().await; // the planted pend
                let _ = tx.send(());
            });
        })
        .expect("a running duty thread takes a job");
        rx.recv_timeout(WAIT).expect("the pending flow completed on the duty thread");
    }

    /// ⭐ **S4's real risk, measured in S1.** B's `PeerContext` is built on the
    /// shell's multi-thread runtime, and the loop will drive it from the duty
    /// thread's own runtime. A write and a read-back through `ctx.store()`
    /// from a `!Send` future there must work. If the SDK pinned anything to the
    /// runtime it was built on, this is where it would show.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_peer_context_built_on_the_main_runtime_answers_on_the_duty_thread() {
        let ctx = Arc::new(
            entity_sdk::PeerContextBuilder::new()
                .generate_keypair()
                .build()
                .expect("an in-memory PeerContext builds"),
        );
        ctx.start_engines();
        let path = format!("/{}/app/entity-browser/duty-probe", ctx.peer_id());
        let mut duty = DutyThread::start("b-duty-test").expect("duty thread starts");
        let (tx, rx) = oneshot::channel();
        let (c, p) = (ctx.clone(), path.clone());
        duty.spawn(move || async move {
            let local = Rc::new(c);
            let entity = entity_entity::Entity::new("test/duty-probe", b"kept".to_vec())
                .expect("entity");
            let wrote = local.store().put_async(&p, entity).await.map(|_| ());
            let read = local.store().get(&p).map(|e| e.data.clone());
            let _ = tx.send((wrote.map_err(|e| e.to_string()), read));
        })
        .expect("a running duty thread takes a job");
        let (wrote, read) = tokio::time::timeout(WAIT, rx).await.expect("in time").expect("sent");
        assert_eq!(wrote, Ok(()));
        assert_eq!(read.as_deref(), Some(&b"kept"[..]));
        duty.stop();
        // And the main runtime still sees the write the duty thread made.
        assert_eq!(ctx.store().get(&path).map(|e| e.data.clone()).as_deref(), Some(&b"kept"[..]));
    }
}
