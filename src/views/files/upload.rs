//! ⭐ `B-148` — **an upload of any size runs in the background, one file at a
//! time, and never freezes the page.**
//!
//! The operator uploaded a source checkout (`.git` included, ~1,300 files): the
//! page froze, audio stopped, and the tab crashed after ~1,000. Two causes, both
//! read from the code that this module replaces:
//!
//! 1. **Every file was read at once.** The picker's `change` handler started an
//!    `array_buffer()` per file with no limit, and every result sat in the
//!    window's inbox as a `Vec<u8>` until the window placed it, so the whole
//!    tree was in wasm memory together.
//! 2. **Every file was its own version of the folder.** Each `put` under the
//!    folder's `auto_version` minted a version whose carry-forward costs Θ(N):
//!    the `K-35` shape a pull was fixed for (`PullVersioning`, `fef66c3a`) and
//!    an upload never was.
//!
//! So a [`Pending`] carries the file's **handle**, not its bytes ([`Pending::read`]),
//! [`run`] reads one, places it, drops it and gives the page a turn before the
//! next, and the folder's versioning is suspended for the batch and committed
//! once. A batch above [`needs_asking`]'s threshold is put to the person first.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;

use crate::dispatch_handle::DispatchHandle;
use crate::person_files::{self, FileRecord, PullVersioning};

/// A file's bytes, read when its turn comes.
pub type ReadFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>>;

/// One file picked or dropped, waiting to be placed.
pub struct Pending {
    /// Its name, or for a folder upload its path inside the folder.
    pub name: String,
    /// `File.size`, free to read. Lets a batch be sized and a too-large file be
    /// refused before any byte is read.
    pub size: u64,
    /// ⭐ Read on its turn: a browser `File` handle costs nothing until read.
    pub read: Box<dyn FnOnce() -> ReadFuture>,
}

#[cfg(test)]
impl Pending {
    pub fn ready(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        let size = bytes.len() as u64;
        Pending { name: name.into(), size, read: Box::new(move || Box::pin(async move { Ok(bytes) })) }
    }
}

/// More files than this, or more bytes than [`ASK_ABOVE_BYTES`], and the person
/// is asked before anything starts. Either bound alone is enough to make an
/// upload long. Asking is not refusing: a person who means it says yes.
pub const ASK_ABOVE_FILES: usize = 500;
pub const ASK_ABOVE_BYTES: u64 = 1 << 30;

pub fn needs_asking(files: usize, bytes: u64) -> bool {
    files > ASK_ABOVE_FILES || bytes > ASK_ABOVE_BYTES
}

/// An upload holds about this many copies of a file at its peak (measured
/// 2026-11-15, `B-153`: ~9–10). Until the ingest streams (`PLAN-2026-11-15-a`
/// §P3) this is what a file costs in memory while it is placed.
pub const PEAK_COPIES: u64 = 10;

/// ⛔ **Refuse a file this tab cannot hold, before reading a byte of it.** Running
/// out of memory is not an error the upload can catch: Rust aborts, the program
/// stops, and anything not yet saved is lost (`B-153`: 40 × 10 MiB stopped the
/// program at file 22). `growable` is how far memory can still grow — the
/// conservative half of headroom, because free space inside the heap is not
/// visible — so this can refuse a file that would have fit. That costs a reload;
/// the other mistake costs the session.
pub fn no_room_for(name: &str, size: u64, growable: u64) -> Option<String> {
    let needs = size.saturating_mul(PEAK_COPIES);
    (needs > growable).then(|| {
        format!(
            "{name} was not added: this tab is near its memory limit ({} left, and adding a file of {} \
             needs about {}). Reload the page and add it again",
            crate::file_offer::human_bytes(growable),
            crate::file_offer::human_bytes(size),
            crate::file_offer::human_bytes(needs),
        )
    })
}

fn growable_bytes() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        crate::monitor::alloc::growable_bytes() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        u64::MAX
    }
}

/// Where a job lands, resolved when it is queued: the window's view of
/// *the folder being shown* can change while a long batch runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dest {
    Folder { folder: String, rel: String },
    /// The person's root folder, made on the way if it does not exist yet.
    Root { rel: String },
}

pub struct Job {
    pub pending: Pending,
    pub dest: Dest,
    /// The record already at the path, for F-3's *unchanged bytes are not a
    /// write* (read synchronously when queued, because a `DispatchHandle` has no
    /// tree read).
    pub bound: Option<FileRecord>,
}

/// What the window shows while a batch runs, and the summary after.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub running: bool,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub bytes_total: u64,
    pub bytes_done: u64,
    /// The file being placed now.
    pub current: Option<String>,
    /// The first refusal, `(name, why)`: one reason a person can act on, not a
    /// list of a thousand.
    pub first_failure: Option<(String, String)>,
    /// The person pressed *Stop*. What was placed stays placed.
    pub cancelled: bool,
}

#[cfg(test)]
impl Progress {
    /// Files not placed and not refused: what a stop left behind.
    pub fn left(&self) -> usize {
        self.total.saturating_sub(self.done + self.failed)
    }
}

/// The queue and its progress, shared between the window and [`run`].
#[derive(Default)]
pub struct Batch {
    queue: RefCell<VecDeque<Job>>,
    progress: RefCell<Progress>,
}

impl Batch {
    /// Add jobs. Returns `true` when no run is going and the caller must start
    /// one; a running batch picks them up itself.
    pub fn enqueue(&self, jobs: Vec<Job>) -> bool {
        let mut p = self.progress.borrow_mut();
        let idle = !p.running;
        if idle {
            *p = Progress { running: true, ..Progress::default() };
        }
        p.total += jobs.len();
        p.bytes_total += jobs.iter().map(|j| j.pending.size).sum::<u64>();
        self.queue.borrow_mut().extend(jobs);
        idle
    }

    pub fn stop(&self) {
        let mut p = self.progress.borrow_mut();
        if p.running {
            p.cancelled = true;
        }
    }

    pub fn progress(&self) -> Progress {
        self.progress.borrow().clone()
    }

    /// Forget a finished batch's numbers once its summary has been said.
    pub fn clear_finished(&self) {
        let mut p = self.progress.borrow_mut();
        if !p.running {
            *p = Progress::default();
        }
    }
}

/// Place every queued job, in order, one at a time. Returns the final
/// [`Progress`] (`running: false`). `tick` is called after every file, which
/// is how the window learns to repaint.
pub async fn run(dispatch: DispatchHandle, batch: std::rc::Rc<Batch>, root_label: String, tick: impl Fn()) -> Progress {
    // One suspension per folder the batch writes into, resumed (and committed
    // once) at the end. `None`: that folder has no revision config, or the
    // suspend was refused, so it is written with versioning as it is.
    let mut versioning: BTreeMap<String, Option<PullVersioning>> = BTreeMap::new();
    loop {
        if batch.progress.borrow().cancelled {
            batch.queue.borrow_mut().clear();
            break;
        }
        let Some(job) = batch.queue.borrow_mut().pop_front() else { break };
        let Job { pending: Pending { name, size, read }, dest, bound } = job;
        batch.progress.borrow_mut().current = Some(name.clone());

        let placed: Result<(), String> = async {
            if size > crate::file_offer::MAX_OFFER_BYTES {
                return Err(crate::file_offer::too_large_message(&name, size));
            }
            if let Some(why) = no_room_for(&name, size, growable_bytes()) {
                return Err(why);
            }
            let (folder, rel) = match &dest {
                Dest::Folder { folder, rel } => (folder.clone(), rel.clone()),
                Dest::Root { rel } => (person_files::ensure_root_folder(&dispatch, &root_label).await?, rel.clone()),
            };
            if !versioning.contains_key(&folder) {
                let held = PullVersioning::suspend(&dispatch, &folder).await;
                versioning.insert(folder.clone(), held);
            }
            let bytes = read().await?;
            // ⛔ `media_type: None`, `modified_at: None`: F-2 forbids writing a
            // guess, and a browser `File`'s `type` is the engine's extension lookup.
            person_files::place_bytes(&dispatch, &folder, &rel, &bytes, None, None, bound.as_ref()).await.map(|_| ())
            // `bytes` drops here, before the next file is read.
        }
        .await;

        {
            let mut p = batch.progress.borrow_mut();
            match placed {
                Ok(()) => {
                    p.done += 1;
                    p.bytes_done += size;
                }
                Err(why) => {
                    p.failed += 1;
                    if p.first_failure.is_none() {
                        p.first_failure = Some((name, why));
                    }
                }
            }
        }
        tick();
        // ⭐ **Give the page a turn after every file.** On the Direct arm a
        // dispatch can resolve without ever yielding to the event loop, so
        // without this a thousand small files run as one long task: no paint,
        // no input, and the audio stops.
        crate::dispatch_handle::delay_ms(0).await;
    }
    for held in versioning.into_values().flatten() {
        held.resume(&dispatch).await;
    }
    let done = {
        let mut p = batch.progress.borrow_mut();
        p.running = false;
        p.current = None;
        p.clone()
    };
    tick();
    done
}

/// The summary a finished batch leaves in the window's notice line.
pub fn summary(p: &Progress) -> (bool, String) {
    let n = |v: usize| v.to_string();
    if p.cancelled {
        return (false, crate::i18n::t("files.upload_stopped", &[("done", &n(p.done)), ("total", &n(p.total))]));
    }
    match &p.first_failure {
        None => (true, crate::i18n::t("files.upload_done", &[("done", &n(p.done))])),
        Some((name, why)) => (
            false,
            crate::i18n::t(
                "files.upload_some_failed",
                &[("done", &n(p.done)), ("failed", &n(p.failed)), ("name", name), ("why", why)],
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peers::Peers;
    use std::rc::Rc;

    /// `B-153`: a file this tab cannot hold is refused before it is read, by name,
    /// with what it needs; one that fits is not. The boundary is the measured
    /// peak (`PEAK_COPIES` × size), not the size alone.
    #[test]
    fn a_file_the_tab_cannot_hold_is_refused_before_it_is_read() {
        let mib = 1024 * 1024;
        assert_eq!(no_room_for("a.bin", 10 * mib, 100 * mib), None, "exactly the peak fits");
        let why = no_room_for("a.bin", 10 * mib, 100 * mib - 1).expect("one byte short is refused");
        assert!(why.starts_with("a.bin was not added"), "names the file: {why}");
        assert!(why.contains("100.0 MB"), "says what it needs: {why}");
        // size × copies saturates instead of overflowing (an overflow would wrap small and accept).
        assert!(no_room_for("huge", u64::MAX / 2, u64::MAX - 1).is_some(), "saturates rather than wrapping");
    }

    fn jobs(n: usize, folder: &str) -> Vec<Job> {
        (0..n)
            .map(|i| Job {
                pending: Pending::ready(format!("tree/d{}/f{i:04}.txt", i % 7), format!("file {i}").into_bytes()),
                dest: Dest::Folder { folder: folder.to_string(), rel: format!("tree/d{}/f{i:04}.txt", i % 7) },
                bound: None,
            })
            .collect()
    }

    async fn version_count(dispatch: &DispatchHandle, prefix: String) -> usize {
        let r = dispatch
            .execute(
                "system/revision".into(),
                "log".into(),
                entity_sdk::revision::build_log_params(prefix, Some(1_000_000), None),
                Default::default(),
            )
            .await
            .expect("log");
        entity_sdk::revision::decode_log_result(&r.result).map(|l| l.versions.len()).unwrap_or(0)
    }

    #[test]
    fn a_big_batch_is_asked_about_and_a_small_one_is_not() {
        assert!(!needs_asking(ASK_ABOVE_FILES, 10));
        assert!(needs_asking(ASK_ABOVE_FILES + 1, 10));
        assert!(needs_asking(1, ASK_ABOVE_BYTES + 1));
    }

    /// ⭐⭐ **Many files: every one placed, and the folder gains a handful of
    /// versions, not one per file.** Falsified: with the suspension removed from
    /// [`run`] the log grows by one version per file (300 → 301+), and this
    /// test's bound fails.
    #[tokio::test]
    async fn three_hundred_files_land_in_one_commit_not_three_hundred_versions() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = person_files::create_folder(&dispatch, "Upload").await.expect("folder");
        let prefix = person_files::folder_prefix(&pid, &made.id);
        let before = version_count(&dispatch, prefix.clone()).await;

        let batch = Rc::new(Batch::default());
        assert!(batch.enqueue(jobs(300, &made.id)), "an idle batch must be started by the caller");
        let ticks = Rc::new(std::cell::Cell::new(0usize));
        let t = ticks.clone();
        let done = run(dispatch.clone(), batch.clone(), "Files Hub".into(), move || t.set(t.get() + 1)).await;

        assert_eq!((done.done, done.failed, done.running), (300, 0, false));
        assert!(ticks.get() >= 300, "the window is told after every file");
        let listing = person_files::read_folder(&peers, &pid, &made.id);
        assert_eq!(listing.files.len(), 300, "every file is in the folder");
        let after = version_count(&dispatch, prefix).await;
        assert!(
            after - before <= 3,
            "versioning is suspended for the batch and committed once: {before} → {after} versions"
        );
    }

    /// A refusal is counted and named once, and the batch carries on.
    #[tokio::test]
    async fn one_refused_file_does_not_stop_the_rest() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = person_files::create_folder(&dispatch, "Mixed").await.expect("folder");
        let mut all = jobs(3, &made.id);
        all.insert(
            1,
            Job {
                pending: Pending {
                    name: "broken.bin".into(),
                    size: 4,
                    read: Box::new(|| Box::pin(async { Err("the read failed".to_string()) })),
                },
                dest: Dest::Folder { folder: made.id.clone(), rel: "broken.bin".into() },
                bound: None,
            },
        );
        all.push(Job {
            pending: Pending { name: "huge.iso".into(), size: crate::file_offer::MAX_OFFER_BYTES + 1, read: Box::new(|| panic!("a too-large file must be refused before it is read")) },
            dest: Dest::Folder { folder: made.id.clone(), rel: "huge.iso".into() },
            bound: None,
        });
        let batch = Rc::new(Batch::default());
        batch.enqueue(all);
        let done = run(dispatch, batch, "Files Hub".into(), || {}).await;
        assert_eq!((done.done, done.failed), (3, 2));
        assert_eq!(done.first_failure.as_ref().map(|(n, _)| n.as_str()), Some("broken.bin"));
    }

    /// *Stop* ends the batch at the next file; what was placed stays placed and
    /// the folder's versioning is back on.
    #[tokio::test]
    async fn stop_ends_the_batch_and_keeps_what_was_placed() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = person_files::create_folder(&dispatch, "Stopped").await.expect("folder");
        let batch = Rc::new(Batch::default());
        batch.enqueue(jobs(50, &made.id));
        let b = batch.clone();
        let done = run(dispatch.clone(), batch.clone(), "Files Hub".into(), move || {
            if b.progress().done == 10 {
                b.stop();
            }
        })
        .await;
        assert!(done.cancelled);
        assert_eq!((done.done, done.left()), (10, 40));
        assert_eq!(person_files::read_folder(&peers, &pid, &made.id).files.len(), 10);
        // Versioning resumed: the next single write is versioned again.
        let prefix = person_files::folder_prefix(&pid, &made.id);
        let before = version_count(&dispatch, prefix.clone()).await;
        person_files::place_bytes(&dispatch, &made.id, "after.txt", b"after", None, None, None).await.expect("placed");
        assert!(version_count(&dispatch, prefix).await > before, "a write after the batch is versioned");
    }
}
