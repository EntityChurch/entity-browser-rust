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
//! [`run`] reads one a piece at a time as it places it (`B-153` P3,
//! [`person_files::place_stream`]) and gives the page a turn before the next, and the folder's versioning is suspended for the batch and committed
//! once. A batch above [`needs_asking`]'s threshold is put to the person first.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::person_files::{self, FileRecord, PullVersioning};

/// A piece of a file's bytes, read when the ingest asks for it.
pub type ReadFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>>>>;

/// One file picked or dropped, waiting to be placed.
pub struct Pending {
    /// Its name, or for a folder upload its path inside the folder.
    pub name: String,
    /// `File.size`, free to read. Lets a batch be sized and a too-large file be
    /// refused before any byte is read.
    pub size: u64,
    /// ⭐ `read(start, end)`: bytes `start..end`, read when the ingest reaches
    /// them. A browser `File` handle costs nothing until read, and is never read
    /// whole.
    pub read: Box<dyn Fn(u64, u64) -> ReadFuture>,
}

#[cfg(test)]
impl Pending {
    pub fn ready(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        let size = bytes.len() as u64;
        let bytes = std::rc::Rc::new(bytes);
        Pending {
            name: name.into(),
            size,
            read: Box::new(move |start, end| {
                let piece = bytes[start as usize..end as usize].to_vec();
                Box::pin(async move { Ok(piece) })
            }),
        }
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

/// A small file costs about this many copies of itself while it is placed (the
/// chunk, its entity, the envelope as a value and as bytes, the handler's
/// decoded copies). Measured before the ingest streamed: ~9–10 of the WHOLE file.
pub const PEAK_COPIES: u64 = 10;

/// ⭐ …and no file costs more than this, whatever its size: the ingest streams a
/// batch at a time, each committed before the next (`B-153` P3).
pub const PEAK_BYTES: u64 = 32 << 20;

/// ⛔ **Refuse a file this tab cannot hold, before reading a byte of it.** Running
/// out of memory is not an error the upload can catch: Rust aborts, the program
/// stops, and anything not yet saved is lost (`B-153`: 40 × 10 MiB stopped the
/// program at file 22). `growable` is how far memory can still grow — the
/// conservative half of headroom, because free space inside the heap is not
/// visible — so this can refuse a file that would have fit. That costs a reload;
/// the other mistake costs the session.
pub fn no_room_for(name: &str, size: u64, growable: u64) -> Option<String> {
    let needs = size.saturating_mul(PEAK_COPIES).min(PEAK_BYTES);
    (needs > growable).then(|| {
        format!(
            "{name} was not added: this tab is near its memory limit ({} left, and adding a file of {} \
             needs about {}). Reload the page and add it again",
            crate::base::bytes::human_bytes(growable),
            crate::base::bytes::human_bytes(size),
            crate::base::bytes::human_bytes(needs),
        )
    })
}

/// Why `name` was not added when this tab is out of room **and** the files added
/// before it are not saved yet (`why`): a reload would lose them, so it is not
/// what this says. Said only after [`no_room_for`] refused and the store could
/// not save what was waiting.
pub fn not_saved_message(name: &str, why: &str) -> String {
    format!(
        "{name} was not added: this tab is near its memory limit, and the files added before it \
         could not be saved to this device ({why}). Reloading now would lose them; free some \
         space on this device and keep this page open"
    )
}

/// An export holds about this many copies of what it exports: every file read
/// whole, its deflated copy, and the archive (`B-153` H7, ≈ 3× measured on the
/// probe's 20 × 10 MiB profile).
pub const EXPORT_COPIES: u64 = 3;

/// ⛔ **Refuse an export of `total` bytes this tab cannot hold** — [`no_room_for`]'s
/// twin for the Files export, which does not stream yet: it needs
/// [`EXPORT_COPIES`] of the whole export plus one streaming peak for the file
/// being read ([`PEAK_BYTES`]). ⚠ It does **not** advise a reload: a reload
/// cannot make a folder fit, and it discards writes still waiting for the disk.
pub fn no_room_to_export(total: u64, growable: u64) -> Option<String> {
    let needs = total.saturating_mul(EXPORT_COPIES).saturating_add(PEAK_BYTES);
    (needs > growable).then(|| {
        crate::i18n::t(
            "files.export_no_room",
            &[
                ("needs", &crate::base::bytes::human_bytes(needs)),
                ("total", &crate::base::bytes::human_bytes(total)),
                ("left", &crate::base::bytes::human_bytes(growable)),
            ],
        )
    })
}

#[cfg(test)]
thread_local! {
    /// A test's stand-in for the tab's headroom (natively there is no limit).
    static GROWABLE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Set (or with `None` clear) this thread's stand-in headroom, for a test.
#[cfg(test)]
pub(crate) fn set_growable_for_test(n: Option<u64>) {
    GROWABLE.with(|g| g.set(n));
}

pub(crate) fn growable_bytes() -> u64 {
    #[cfg(test)]
    if let Some(n) = GROWABLE.with(|g| g.get()) {
        return n;
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::shell::monitor::alloc::growable_bytes() as u64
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
    /// A new folder of the person's with this label, made by the batch's first
    /// file for it; the rest of the batch's files for that label follow it.
    NewFolder { label: String, rel: String },
}

pub struct Job {
    pub pending: Pending,
    pub dest: Dest,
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
    /// Every refusal, `(name, why)`, in order (`B-228`). The summary gives the
    /// first one's reason and names the rest, so *which other one* is answerable.
    pub failures: Vec<(String, String)>,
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
    // The folders this batch made, by label: one per directory picked.
    let mut made: BTreeMap<String, String> = BTreeMap::new();
    loop {
        if batch.progress.borrow().cancelled {
            batch.queue.borrow_mut().clear();
            break;
        }
        let Some(job) = batch.queue.borrow_mut().pop_front() else { break };
        let Job { pending: Pending { name, size, read }, dest } = job;
        batch.progress.borrow_mut().current = Some(name.clone());

        let placed: Result<(), String> = async {
            if size > crate::base::bytes::MAX_OFFER_BYTES {
                return Err(crate::domain::files::file_offer::too_large_message(&name, size));
            }
            if let Some(why) = no_room_for(&name, size, growable_bytes()) {
                // ⛔ `B-153` H5: the refusal says *reload*, and a reload discards
                // L0 writes the store still queues. So they are waited on first;
                // if they cannot be saved, that is said instead of the reload.
                if let Err(e) = dispatch.keep().await {
                    return Err(not_saved_message(&name, &e));
                }
                return Err(why);
            }
            let (folder, rel) = match &dest {
                Dest::Folder { folder, rel } => (folder.clone(), rel.clone()),
                Dest::Root { rel } => (person_files::ensure_root_folder(&dispatch, &root_label).await?, rel.clone()),
                Dest::NewFolder { label, rel } => match made.get(label) {
                    Some(id) => (id.clone(), rel.clone()),
                    None => {
                        let id = person_files::create_folder(&dispatch, label).await?.id;
                        made.insert(label.clone(), id.clone());
                        (id, rel.clone())
                    }
                },
            };
            if !versioning.contains_key(&folder) {
                let held = PullVersioning::suspend(&dispatch, &folder).await;
                versioning.insert(folder.clone(), held);
            }
            // ⛔ `media_type: None`, `modified_at: None`: F-2 forbids writing a
            // guess, and a browser `File`'s `type` is the engine's extension lookup.
            // ⛔ The record F-3 decides on, read when the job RUNS and awaited
            // (`B-184` item 1). Read when it was queued, a file the person deleted
            // while the batch ran was re-added with the same bytes, judged
            // *unchanged*, never bound — counted uploaded, and gone.
            let at = person_files::file_path(&dispatch.local_peer_id(), &folder, &rel);
            let bound = person_files::read_own_entity(&dispatch, &at)
                .await?
                .and_then(|e| FileRecord::from_entity(&e).ok());
            person_files::place_stream(&dispatch, &folder, &rel, size, &read, None, None, bound.as_ref())
                .await
                .map(|_| ())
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
                    p.failures.push((name, why));
                }
            }
        }
        tick();
        // ⭐ **Give the page a turn after every file.** On the Direct arm a
        // dispatch can resolve without ever yielding to the event loop, so
        // without this a thousand small files run as one long task: no paint,
        // no input, and the audio stops.
        crate::adapters::entity::dispatch_handle::delay_ms(0).await;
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
    let Some(((name, why), rest)) = p.failures.split_first() else {
        return (true, crate::i18n::t("files.upload_done", &[("done", &n(p.done))]));
    };
    let mut said = crate::i18n::t(
        "files.upload_some_failed",
        &[("done", &n(p.done)), ("failed", &n(p.failed)), ("name", name), ("why", why)],
    );
    if !rest.is_empty() {
        let shown: Vec<&str> = rest.iter().take(NAMED_FAILURES).map(|(n, _)| n.as_str()).collect();
        let key = if rest.len() > NAMED_FAILURES { "files.upload_also_failed_more" } else { "files.upload_also_failed" };
        let more = n(rest.len().saturating_sub(NAMED_FAILURES));
        said.push(' ');
        said.push_str(&crate::i18n::t(key, &[("names", &shown.join(", ")), ("more", &more)]));
    }
    (false, said)
}

/// How many of the other refused files the summary names before *and N more*.
const NAMED_FAILURES: usize = 10;

/// A browser's refusal to read a picked file, in the person's words (`B-228`).
/// `name` is the `DOMException`'s, when it has one.
///
/// ⛔ **No retry, on purpose.** A picked `File` is a snapshot: once the file on
/// disk changes or moves, every read of that handle fails the same way (File API,
/// *snapshot state*). The one thing that works is picking it again, so that is
/// what is said, rather than a raw `JsValue(AbortError: …)`.
pub fn read_refusal(name: Option<&str>, detail: &str) -> String {
    match name {
        // i18n-ignore — `DOMException` names, matched, never shown
        Some("AbortError" | "NotReadableError" | "NotFoundError") => crate::i18n::t("files.read_changed", &[]), // i18n-ignore
        _ => crate::i18n::t("files.read_failed", &[("why", detail)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::entity::peers::Peers;
    use std::rc::Rc;

    /// `B-153`: a file this tab cannot hold is refused before it is read, by name,
    /// with what it needs; one that fits is not. The boundary is the peak: copies
    /// of a small file, and [`PEAK_BYTES`] for any larger one (the ingest streams).
    #[test]
    fn a_file_the_tab_cannot_hold_is_refused_before_it_is_read() {
        let mib = 1024 * 1024;
        assert_eq!(no_room_for("a.bin", 2 * mib, 20 * mib), None, "exactly the peak fits");
        let why = no_room_for("a.bin", 2 * mib, 20 * mib - 1).expect("one byte short is refused");
        assert!(why.starts_with("a.bin was not added"), "names the file: {why}");
        assert!(why.contains("20.0 MB"), "says what it needs: {why}");
        // A large file needs the streaming peak, not copies of itself.
        assert_eq!(no_room_for("big.iso", 4 << 30, PEAK_BYTES), None, "a 4 GiB file needs PEAK_BYTES");
        assert!(no_room_for("big.iso", 4 << 30, PEAK_BYTES - 1).is_some());
        // size × copies saturates instead of overflowing (an overflow would wrap small and accept).
        assert!(no_room_for("huge", u64::MAX / 2, PEAK_BYTES - 1).is_some(), "saturates rather than wrapping");
    }

    fn jobs(n: usize, folder: &str) -> Vec<Job> {
        (0..n)
            .map(|i| Job {
                pending: Pending::ready(format!("tree/d{}/f{i:04}.txt", i % 7), format!("file {i}").into_bytes()),
                dest: Dest::Folder { folder: folder.to_string(), rel: format!("tree/d{}/f{i:04}.txt", i % 7) },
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

    /// ⛔ `B-184` item 1: **the record a job decides on is read when it RUNS.** It
    /// was read when the job was queued, so a file the person deleted while its
    /// batch ran was re-added with the same bytes, `needs_rebind` said *unchanged*,
    /// nothing was bound — counted *uploaded*, and gone.
    #[tokio::test]
    async fn a_file_deleted_while_its_batch_runs_is_added_back_not_skipped() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = person_files::create_folder(&dispatch, "Upload").await.expect("folder");
        let bytes = b"the same bytes".to_vec();
        person_files::place_bytes(&dispatch, &made.id, "a.txt", &bytes, None, None, None).await.expect("placed");
        let path = person_files::file_path(&pid, &made.id, "a.txt");

        let batch = Rc::new(Batch::default());
        batch.enqueue(vec![Job {
            pending: Pending::ready("a.txt".to_string(), bytes),
            dest: Dest::Folder { folder: made.id.clone(), rel: "a.txt".to_string() },
        }]);
        // The person deletes it before the job runs.
        dispatch.remove(path.clone()).await.expect("removed");
        let done = run(dispatch.clone(), batch, "Files Hub".into(), || {}).await;

        assert_eq!((done.done, done.failed), (1, 0));
        assert!(
            person_files::read_own_entity(&dispatch, &path).await.expect("read").is_some(),
            "counted uploaded, and not there: the job decided on the record read when it was queued"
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
                    read: Box::new(|_, _| Box::pin(async { Err("the read failed".to_string()) })),
                },
                dest: Dest::Folder { folder: made.id.clone(), rel: "broken.bin".into() },
            },
        );
        all.push(Job {
            pending: Pending { name: "huge.iso".into(), size: crate::base::bytes::MAX_OFFER_BYTES + 1, read: Box::new(|_, _| panic!("a too-large file must be refused before it is read")) },
            dest: Dest::Folder { folder: made.id.clone(), rel: "huge.iso".into() },
        });
        let batch = Rc::new(Batch::default());
        batch.enqueue(all);
        let done = run(dispatch, batch, "Files Hub".into(), || {}).await;
        assert_eq!((done.done, done.failed), (3, 2));
        let named: Vec<&str> = done.failures.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(named, ["broken.bin", "huge.iso"], "every refusal is kept, in order (B-228)");
        let (_, said) = summary(&done);
        let said = said.replace(['\u{2068}', '\u{2069}'], "");
        assert!(said.contains("broken.bin") && said.contains("Also not added: huge.iso"), "{said}");
    }

    /// ⛔ `B-153` H5: **out of room, the refusal says *reload* only once nothing
    /// is waiting to be saved** — a reload discards queued writes. Saved: the
    /// reload advice. Not savable: it says so, and does not advise the reload.
    #[tokio::test]
    async fn out_of_room_never_advises_a_reload_that_would_lose_unsaved_files() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let dispatch = peers.dispatch_handle(&pid).expect("routed");
        let made = person_files::create_folder(&dispatch, "Tight").await.expect("folder");
        GROWABLE.with(|g| g.set(Some(1)));
        let first = |batch: Rc<Batch>| run(dispatch.clone(), batch, "Files Hub".into(), || {});

        let batch = Rc::new(Batch::default());
        batch.enqueue(jobs(1, &made.id));
        let why = first(batch).await.failures.into_iter().next().map(|(_, w)| w).unwrap_or_default();
        assert!(why.contains("Reload the page"), "everything is saved: a reload is safe advice: {why}");

        let full = crate::adapters::entity::dispatch_handle::keep_test::fail_with("the disk is full");
        let batch = Rc::new(Batch::default());
        batch.enqueue(jobs(1, &made.id));
        let why = first(batch).await.failures.into_iter().next().map(|(_, w)| w).unwrap_or_default();
        drop(full);
        GROWABLE.with(|g| g.set(None));
        assert!(!why.contains("Reload the page"), "a reload would lose the unsaved files: {why}");
        assert!(why.contains("could not be saved") && why.contains("the disk is full"), "{why}");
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

    /// `B-228`: a file that changed on disk while it was read is said in words,
    /// with what to do, and never as the platform's error.
    #[test]
    fn a_file_that_changed_while_read_says_pick_it_again() {
        for name in ["AbortError", "NotReadableError", "NotFoundError"] {
            let said = read_refusal(Some(name), "The operation was aborted.");
            assert!(!said.contains(name) && !said.contains("JsValue"), "{said}");
            assert!(said.contains("Pick it again"), "{said}");
        }
        let other = read_refusal(Some("SecurityError"), "denied");
        assert!(other.contains("denied"), "an unknown refusal keeps its detail: {other}");
    }
}
