//! ⚠ **A MEASUREMENT, not a gate** — `#[ignore]`d, run by hand:
//!
//! ```text
//! make test-one T='accumulation_probe --ignored'
//! sqlite3 target/accumulation-probe/two-a.db \
//!   'select entity_type, count(*), sum(length(data)) from entities group by 1 order by 3 desc'
//! ```
//!
//! **Why it exists.** Our `ROUTING-2026-11-28-h-…` §5 said a page's store growth
//! (4.3 → 11.4 MiB for ~1.5 MiB of files) was *"mostly version history"* — an
//! attribution nobody measured. workbench-go's
//! `ROUTING-2026-11-30-a-…-THE-ACCUMULATION-IS-THE-TRIE-ON-THE-MERGE-ROAD-…` §2–§3
//! measured core-go's store by type and found version records at 0.03% and
//! `system/tree/snapshot/node` at 70%, with ≈1.5 nodes per local versioned write
//! and ≈410 per write under two-sided sync. This asks the same question of
//! **core-rust**, in their shape: one folder at one id, two members, versions on,
//! each round both sides add files and rewrite one of their own, then each pulls
//! the other. Then the one-peer, no-sync case as the discriminator.
//!
//! The peers are B's shape (`spawn_durable_peer_on_registry`): SQLite on disk,
//! whose `entities` table carries `entity_type`, so the store is counted by type
//! with `sqlite3` — the instrument workbench used. The files are kept under
//! `target/accumulation-probe/` for exactly that, and overwritten per run.
//!
//! ⛔ It measures the kernel's store, which is core-rust's; a finding goes to them
//! as a measurement, never a local fix.

use super::person_files::*;
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::peers::memory_transport_tests::spawn_durable_peer_on_registry;
use crate::adapters::entity::peers::Peers;
use crate::domain::share::{policy_key_for, publish_share, AudienceMember, Share, ShareSync};
use entity_peer::transport::MemoryTransportRegistry;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NOW: u64 = 1_762_300_000_000;
const LABEL: &str = "Soak";

struct Member {
    peers: Peers,
    pid: String,
    d: DispatchHandle,
    _serve: tokio::task::JoinHandle<()>,
}

impl Drop for Member {
    fn drop(&mut self) {
        self._serve.abort();
    }
}

fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/accumulation-probe");
    std::fs::create_dir_all(&dir).expect("the probe's directory");
    dir
}

/// A fresh store file: a stale one (and its WAL) would be counted as this run's.
fn fresh_db(name: &str) -> PathBuf {
    let db = out_dir().join(format!("{name}.db"));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db.display()));
    }
    db
}

fn spawn(registry: &std::sync::Arc<MemoryTransportRegistry>, name: &str) -> Member {
    let (peers, pid, serve) = spawn_durable_peer_on_registry(registry.clone(), &fresh_db(name));
    let d = peers.dispatch_handle(&pid).expect("routed");
    Member { peers, pid, d, _serve: serve }
}

fn store_len(m: &Member) -> usize {
    m.peers.direct_peer_shared(&m.pid).expect("Direct").content_store.len()
}

fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

async fn share_with(m: &Member, other: &Member, id: &str) {
    let writer = m.peers.writer_handle_for(&m.pid).expect("a writer");
    let share = Share::folder(&m.pid, id, LABEL, vec![AudienceMember::direct(&other.pid, NOW)], NOW).with_versions(true);
    publish_share(&writer, &m.pid, &share).expect("the share encodes");
    let mut sync = ShareSync::new(&m.peers, &m.pid);
    let want = policy_key_for(&other.pid);
    for _ in 0..6 {
        if sync.sync_awaited(&m.peers).await.wrote.iter().any(|(k, _)| *k == want) {
            return;
        }
        crate::adapters::entity::dispatch_handle::delay_ms(20).await;
    }
    panic!("{}'s share authored no entry for {}", m.pid, other.pid);
}

async fn pull(at: &Member, from: &Member, id: &str) -> PullOutcome {
    pull_folder(&at.d, &from.pid, id, id, &agreed_rule(None, None, false)).await
}

/// [`pull_folder`]'s four steps, timed apart: suspend · `revision:pull` · resume
/// (`auto_version` back on) · the post-pull `revision:commit`. Same calls, same
/// order; only the clock is added. Returns `[suspend, pull, resume+commit]`.
async fn pull_phased(at: &Member, from: &Member, id: &str) -> [Duration; 3] {
    let me = at.d.local_peer_id();
    let since = read_own_entity(&at.d, &revision_head_path(&me, &folder_prefix(&me, id)))
        .await
        .ok()
        .flatten()
        .map(|e| e.content_hash);
    let params = entity_sdk::revision::build_pull_params_with_rule(
        folder_prefix(&me, id),
        from.pid.clone(),
        Some(folder_prefix(&from.pid, id)),
        Some(1000),
        since,
        &agreed_rule(None, None, false),
    );
    let t = Instant::now();
    let suspended = PullVersioning::suspend(&at.d, id).await;
    let t_suspend = t.elapsed();
    let t = Instant::now();
    let r = at.d.execute("system/revision".into(), "pull".into(), params, Default::default()).await;
    let t_pull = t.elapsed();
    assert!(matches!(&r, Ok(r) if r.status < 400), "the pull: {:?}", r.map(|r| r.status));
    let t = Instant::now();
    suspended.expect("versioning was on").resume(&at.d).await;
    [t_suspend, t_pull, t.elapsed()]
}

/// One peer, versions on, no sync: what a local versioned write costs.
#[tokio::test]
#[ignore = "a measurement; run by hand and read the store with sqlite3"]
async fn accumulation_probe_one_peer_versioned_writes() {
    let writes = env_usize("ACCUM_WRITES", 200);
    let registry = MemoryTransportRegistry::new();
    let a = spawn(&registry, "one");
    let made = create_folder(&a.d, LABEL).await.expect("a folder");
    let before = store_len(&a);
    let t = Instant::now();
    for i in 0..writes {
        place_bytes(&a.d, &made.id, &format!("f{i:05}.txt"), format!("file {i}").as_bytes(), None, None, None)
            .await
            .expect("a write");
    }
    eprintln!(
        "[ACCUM one-peer] {writes} versioned writes: store {before} -> {} entities ({:.1} per write), {:?}",
        store_len(&a),
        (store_len(&a) - before) as f64 / writes as f64,
        t.elapsed()
    );
}

/// Two members of one folder, versions on, mutual pulls each round.
#[tokio::test]
#[ignore = "a measurement; run by hand and read the store with sqlite3"]
async fn accumulation_probe_two_members_mutual_sync() {
    let rounds = env_usize("ACCUM_ROUNDS", 200);
    let new_per_round = env_usize("ACCUM_NEW", 3);
    let registry = MemoryTransportRegistry::new();
    let a = spawn(&registry, "two-a");
    let b = spawn(&registry, "two-b");
    tokio::task::yield_now().await;

    let made = create_folder(&a.d, LABEL).await.expect("A makes the folder");
    let id = made.id;
    place_bytes(&a.d, &id, "seed.txt", b"seed", None, None, None).await.expect("a seed");
    share_with(&a, &b, &id).await;
    share_with(&b, &a, &id).await;
    for (from, to) in [(&a, &b), (&b, &a)] {
        tokio::time::timeout(Duration::from_secs(2), from.peers.connect_peer(&from.pid, format!("memory://{}", to.pid)))
            .await
            .expect("connect timed out")
            .expect("connect");
    }
    assert_eq!(enable_versioning(&b.d, &id).await, VersioningState::On);
    relabel(&b.d, &id, LABEL).await.expect("the folder's record");
    let joined = pull(&b, &a, &id).await;
    assert!(matches!(joined, PullOutcome::Merged { .. } | PullOutcome::NothingToBringOver { .. }), "{joined:?}");

    eprintln!("[ACCUM two] round | A entities | B entities | files | phases");
    let mut writes = 0usize;
    for round in 1..=rounds {
        for (m, tag) in [(&a, "a"), (&b, "b")] {
            for k in 0..new_per_round {
                place_bytes(&m.d, &id, &format!("{tag}-r{round:04}-{k}.txt"), format!("{tag} {round} {k}").as_bytes(), None, None, None)
                    .await
                    .expect("a new file");
                writes += 1;
            }
            let own = format!("{tag}-own.txt");
            let bound = read_folder(&m.peers, &m.pid, &id).files.into_iter().find(|f| f.rel == own).map(|f| f.record);
            place_bytes(&m.d, &id, &own, format!("{tag} rewrite {round}").as_bytes(), None, None, bound.as_ref())
                .await
                .expect("a rewrite");
            writes += 1;
        }
        let [bs, bp, bc] = pull_phased(&b, &a, &id).await;
        let [as_, ap, ac] = pull_phased(&a, &b, &id).await;
        eprintln!(
            "[ACCUM two] {round:5} | {:10} | {:10} | {:5} | B<-A susp {bs:>8.1?} pull {bp:>8.1?} resume+commit {bc:>8.1?} | A<-B susp {as_:>8.1?} pull {ap:>8.1?} resume+commit {ac:>8.1?}",
            store_len(&a),
            store_len(&b),
            read_folder(&a.peers, &a.pid, &id).files.len(),
        );
    }
    let fa = read_folder(&a.peers, &a.pid, &id).files.len();
    let fb = read_folder(&b.peers, &b.pid, &id).files.len();
    eprintln!("[ACCUM two] {writes} writes issued; files A {fa} / B {fb}; stores in {}", out_dir().display());
}
