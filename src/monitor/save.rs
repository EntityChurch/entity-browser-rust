//! Is saving working? The figures the save watcher (`storage_durability::SaveWatch`)
//! collects from this tab's IndexedDB stores, and the one decision made on them
//! (`B-153` P0.4–P0.5). Pure, so it is tested natively; the watcher and its
//! banner are wasm-only.

/// What this tab's IndexedDB stores say about saving, summed over every peer
/// that has one (the Direct arm). Collected app-wide by `storage_durability::SaveWatch`, and the
/// System Monitor reads the last snapshot ([`last_save_health`]) rather than
/// driving a poll of its own: a surface that drives the poll it reads is only
/// right while somebody is looking at it (`device_authorizations`, `AP92`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveHealth {
    /// Stores that answered: one per Direct/IDB peer. 0 on the Worker arm,
    /// whose store is in the worker and answers nothing here yet.
    pub stores: usize,
    /// Bytes of entity bodies the stores hold in memory.
    pub resident_bytes: u64,
    /// Of those, in large bodies (over 64 KiB): the ones queued for writing and
    /// the ones in the cold-body cache. Every large body is on disk otherwise.
    pub resident_large_bytes: u64,
    /// Large items held on disk and not in memory, and their bytes.
    pub held_large_count: usize,
    pub held_large_bytes: u64,
    /// The cold-body cache: what it holds, and its bound.
    pub cache_bytes: u64,
    pub cache_limit_bytes: u64,
    /// ⛔ Synchronous reads of a large body: a reader that should `load` it. A
    /// bug every time, and the Monitor says so (`DESIGN-2026-11-15-b` §2).
    pub sync_large_gets: u64,
    /// ⛔ Large bodies a store holds and could not read from disk. A bug every
    /// time (a missing one is forgotten, a corrupt one quarantined — either way
    /// a fetch repairs it).
    pub disk_read_errors: u64,
    /// ⛔ Bodies whose bytes on disk do not re-hash: kept, never served, and
    /// repaired by fetching them again (`DESIGN-2026-11-16-b` §1). Should be 0.
    pub quarantined: usize,
    /// A store's headers could not be read at boot, so it read every entity
    /// a batch at a time instead; large bodies are still kept on disk.
    pub index_unavailable: bool,
    /// Writes queued and not yet on disk, and their bytes.
    pub pending_count: usize,
    pub pending_bytes: u64,
    /// The worst store's failed flushes in a row, and its error.
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
    /// Any store's last failure was the storage quota.
    pub quota_exceeded: bool,
}

/// What a person is told about saving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveVerdict {
    /// Saving works, or one failure is being retried and has not lasted.
    Ok,
    /// The disk is full: writes are held in memory only.
    Full,
    /// Saving has failed this many times in a row, for this reason.
    Failing { failures: u32, reason: String },
}

/// One failure is a retry, not news: a transaction can abort for reasons that
/// clear on the next attempt. Three in a row is ~3.5 s of the person's work
/// not reaching the disk, and they are told. A full disk is told at once —
/// it will not clear by itself.
pub const FAILURES_BEFORE_TELLING: u32 = 3;

impl SaveHealth {
    pub fn add(&mut self, h: &store_flush::Health) {
        self.stores += 1;
        self.resident_bytes += h.resident_bytes;
        self.resident_large_bytes += h.resident_large_bytes;
        self.held_large_count += h.held_large_count;
        self.held_large_bytes += h.held_large_bytes;
        self.cache_bytes += h.cache_bytes;
        self.cache_limit_bytes += h.cache_limit_bytes;
        self.sync_large_gets += h.sync_large_gets;
        self.disk_read_errors += h.disk_read_errors;
        self.quarantined += h.quarantined;
        self.index_unavailable |= h.index_unavailable;
        self.pending_count += h.pending_count;
        self.pending_bytes += h.pending_bytes;
        self.quota_exceeded |= h.quota_exceeded;
        if h.consecutive_failures >= self.consecutive_failures && h.last_error.is_some() {
            self.consecutive_failures = h.consecutive_failures;
            self.last_error = h.last_error.clone();
        }
    }

    pub fn verdict(&self) -> SaveVerdict {
        if self.quota_exceeded {
            SaveVerdict::Full
        } else if self.consecutive_failures >= FAILURES_BEFORE_TELLING {
            SaveVerdict::Failing {
                failures: self.consecutive_failures,
                reason: self.last_error.clone().unwrap_or_default(),
            }
        } else {
            SaveVerdict::Ok
        }
    }
}

/// The fields of the store's `FlushHealth` that [`SaveHealth`] sums — a mirror
/// of the shape so the verdict is testable natively (`entity_store::idb` is
/// wasm-only).
pub mod store_flush {
    #[derive(Debug, Clone, Default)]
    pub struct Health {
        pub resident_bytes: u64,
        pub resident_large_bytes: u64,
        pub held_large_count: usize,
        pub held_large_bytes: u64,
        pub cache_bytes: u64,
        pub cache_limit_bytes: u64,
        pub sync_large_gets: u64,
        pub disk_read_errors: u64,
        pub quarantined: usize,
        pub index_unavailable: bool,
        pub pending_count: usize,
        pub pending_bytes: u64,
        pub consecutive_failures: u32,
        pub last_error: Option<String>,
        pub quota_exceeded: bool,
    }

    #[cfg(target_arch = "wasm32")]
    impl From<entity_store::idb::FlushHealth> for Health {
        fn from(h: entity_store::idb::FlushHealth) -> Self {
            Health {
                resident_bytes: h.resident_bytes,
                resident_large_bytes: h.resident_large_bytes,
                held_large_count: h.held_large_count,
                held_large_bytes: h.held_large_bytes,
                cache_bytes: h.cache_bytes,
                cache_limit_bytes: h.cache_limit_bytes,
                sync_large_gets: h.sync_large_gets,
                disk_read_errors: h.disk_read_errors,
                quarantined: h.quarantined,
                index_unavailable: h.index_unavailable,
                pending_count: h.pending_count,
                pending_bytes: h.pending_bytes,
                consecutive_failures: h.consecutive_failures,
                last_error: h.last_error,
                quota_exceeded: h.quota_exceeded,
            }
        }
    }
}

/// What the background worker holds (the Worker arm), summed over every worker
/// that answered. The page's own memory figures do not include a worker's heap,
/// and its stores are in the worker, so this is the only view of either
/// (`Request::MemoryStats`, `B-153` P2d-2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerMemory {
    /// Workers that answered.
    pub workers: usize,
    /// Their WebAssembly heaps, in bytes: each one's peak (linear memory only grows).
    pub wasm_bytes: u64,
    /// OPFS stores reported, and what they hold.
    pub stores: usize,
    pub resident_bytes: u64,
    pub held_large_count: u64,
    pub held_large_bytes: u64,
    /// ⛔ Large bodies a store holds and could not read. A bug every time.
    pub disk_read_errors: u64,
    /// Bytes the stores' journals take on disk, removed entities included.
    pub journal_bytes: u64,
}

/// One worker's answer — a mirror of `WireMemoryStats`, so the sum is tested
/// natively (the protocol crate is wasm-only here).
pub mod worker_stats {
    #[derive(Debug, Clone, Default)]
    pub struct Store {
        pub resident_bytes: u64,
        pub held_large_count: u64,
        pub held_large_bytes: u64,
        pub disk_read_errors: u64,
        pub journal_bytes: u64,
    }

    #[derive(Debug, Clone, Default)]
    pub struct Worker {
        pub wasm_bytes: u64,
        pub stores: Vec<Store>,
    }

    #[cfg(target_arch = "wasm32")]
    impl From<entity_wasm_worker_protocol::WireMemoryStats> for Worker {
        fn from(w: entity_wasm_worker_protocol::WireMemoryStats) -> Self {
            Worker {
                wasm_bytes: w.wasm_bytes,
                stores: w
                    .stores
                    .into_iter()
                    .map(|s| Store {
                        resident_bytes: s.resident_bytes,
                        held_large_count: s.held_large_count,
                        held_large_bytes: s.held_large_bytes,
                        disk_read_errors: s.disk_read_errors,
                        journal_bytes: s.journal_bytes,
                    })
                    .collect(),
            }
        }
    }
}

impl WorkerMemory {
    pub fn add(&mut self, w: &worker_stats::Worker) {
        self.workers += 1;
        self.wasm_bytes += w.wasm_bytes;
        for s in &w.stores {
            self.stores += 1;
            self.resident_bytes += s.resident_bytes;
            self.held_large_count += s.held_large_count;
            self.held_large_bytes += s.held_large_bytes;
            self.disk_read_errors += s.disk_read_errors;
            self.journal_bytes += s.journal_bytes;
        }
    }
}

thread_local! {
    static LAST: std::cell::RefCell<Option<SaveHealth>> = const { std::cell::RefCell::new(None) };
    static LAST_WORKER: std::cell::RefCell<Option<WorkerMemory>> = const { std::cell::RefCell::new(None) };
}

/// The last worker snapshot; `None` before the first answer, or on the Direct arm.
pub fn last_worker_memory() -> Option<WorkerMemory> {
    LAST_WORKER.with(|l| l.borrow().clone())
}

/// The save watcher's write of the worker snapshot.
pub fn publish_worker_memory(memory: WorkerMemory) {
    LAST_WORKER.with(|l| *l.borrow_mut() = Some(memory));
}

/// The last snapshot the save watcher took; `None` before the first one.
pub fn last_save_health() -> Option<SaveHealth> {
    LAST.with(|l| l.borrow().clone())
}

/// The save watcher's one write.
pub fn publish(health: SaveHealth) {
    LAST.with(|l| *l.borrow_mut() = Some(health));
}

#[cfg(test)]
mod tests {
    use super::store_flush::Health;
    use super::*;

    /// Two workers, one with two stores and one still booting (no stores): every
    /// figure is the sum, and a worker with no store still counts its heap.
    #[test]
    fn worker_memory_sums_every_worker_and_store() {
        use super::worker_stats::{Store, Worker};
        let store = |r, n, b| Store {
            resident_bytes: r,
            held_large_count: n,
            held_large_bytes: b,
            disk_read_errors: 0,
            journal_bytes: r + b,
        };
        let mut m = WorkerMemory::default();
        m.add(&Worker { wasm_bytes: 20, stores: vec![store(1, 2, 300), store(4, 1, 50)] });
        m.add(&Worker { wasm_bytes: 7, stores: vec![] });
        assert_eq!(m.workers, 2);
        assert_eq!(m.wasm_bytes, 27);
        assert_eq!(m.stores, 2);
        assert_eq!(m.resident_bytes, 5);
        assert_eq!(m.held_large_count, 3);
        assert_eq!(m.held_large_bytes, 350);
        assert_eq!(m.journal_bytes, 355);
    }

    fn failing(n: u32, err: &str) -> Health {
        Health { consecutive_failures: n, last_error: Some(err.into()), ..Health::default() }
    }

    /// `B-153` P0.5: a full disk is told at once; any other failure once it has
    /// lasted; a single retry is not news; and the worst store's reason wins.
    #[test]
    fn a_full_disk_is_told_at_once_and_a_passing_failure_is_not() {
        let mut h = SaveHealth::default();
        h.add(&Health { resident_bytes: 10, pending_count: 2, pending_bytes: 5, ..Health::default() });
        assert_eq!(h.verdict(), SaveVerdict::Ok, "a healthy store says nothing");

        h.add(&failing(FAILURES_BEFORE_TELLING - 1, "AbortError: x"));
        assert_eq!(h.verdict(), SaveVerdict::Ok, "a failure being retried is not yet news");

        h.add(&failing(FAILURES_BEFORE_TELLING, "UnknownError: disk"));
        assert_eq!(
            h.verdict(),
            SaveVerdict::Failing { failures: FAILURES_BEFORE_TELLING, reason: "UnknownError: disk".into() },
            "the worst store's failure and reason are what is told"
        );

        h.add(&Health { quota_exceeded: true, consecutive_failures: 1, last_error: Some("QuotaExceededError: q".into()), ..Health::default() });
        assert_eq!(h.verdict(), SaveVerdict::Full, "a full disk is told on its first failure");
        assert_eq!((h.stores, h.resident_bytes, h.pending_count, h.pending_bytes), (4, 10, 2, 5), "figures sum across stores");
    }
}
