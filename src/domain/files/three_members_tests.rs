//! ⭐⭐⭐ **`FILES-THREE-MEMBERS` — the convention's model, on the parts alone**
//! (`PROPOSAL-APP-CONVENTION-FILES` A6-1, A7-1, A7-3; §6's row).
//!
//! *"Three of the person's peers hold one folder. Each edits a different file
//! while apart, then each pulls from one other member in a ring. After the
//! members pull in turn, every member has all three edits and one head hash,
//! with no conflict entity. Run again with two members editing one file: both
//! kept copies are on every member."*
//!
//! **One folder is `files/{id}/` with the same id in every member's own
//! namespace** (A6-1). A member is a peer whose caller pulls it with
//! `prefix` = `remote_prefix` = `files/{id}/` (A7-1); nothing records
//! membership and nobody is the origin. Nothing here mints an id, writes a
//! `copy_of` or a keep record, or runs the folder loop: **these gates test the
//! model with `pull_folder` and the share alone**, so a failure is the model's
//! or the kernel's and never the loop's (`AUDIT-2026-11-27-q`).
//!
//! ⭐ **One head hash is a real assertion.** A version's trie is folder-relative
//! (`EXTENSION-REVISION` §4, the result path convention: *"two peers versioning
//! the same content at different absolute prefixes share the same trie-relative
//! paths"*) and its entry is `{root, sorted parents}` (§7.2), so members holding
//! one history hold one head, though each head sits under its own namespace.
//!
//! Records only. The bytes are F-14's second leg and `FILES-THREE-PEERS`'.

use super::person_files::*;
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
use crate::adapters::entity::peers::Peers;
use crate::domain::share::{policy_key_for, publish_share, AudienceMember, Share, ShareSync};
use entity_peer::transport::MemoryTransportRegistry;
use std::time::Duration;

const NOW: u64 = 1_762_300_000_000;
const LABEL: &str = "Holiday";
/// Rounds of the ring before the test gives up. A6-4: crossing histories can
/// find a different common ancestor at each member, and §7.2 says a later merge
/// converges, so the count is reported as the measurement.
const MAX_ROUNDS: usize = 6;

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

/// Three members of folder `id`: each shares it, versions on, with the other two
/// (F-12), BEFORE any dial (`B-104`). A creates it; B joins by pulling from A,
/// C by pulling from B, so every member holds one history before they part
/// (`EXTENSION-REVISION` §8.7.3: a first merge of unrelated histories conflicts
/// on every differing path).
///
/// The ring pulls `A ← C`, `B ← A`, `C ← B`, so each member dials the one it
/// pulls from.
async fn three_members(first_files: &[(&str, &[u8])]) -> ([Member; 3], String) {
    let registry = MemoryTransportRegistry::new();
    let spawn = || {
        let (peers, pid, serve) = spawn_peer_on_registry(registry.clone());
        let d = peers.dispatch_handle(&pid).expect("routed");
        Member { peers, pid, d, _serve: serve }
    };
    let members = [spawn(), spawn(), spawn()];
    tokio::task::yield_now().await;
    let [a, b, c] = &members;

    let made = create_folder(&a.d, LABEL).await.expect("A makes the folder");
    let id = made.id;
    for (rel, bytes) in first_files {
        place_bytes(&a.d, &id, rel, bytes, None, None, None).await.expect("A places a file");
    }

    // ── Every member shares the one folder with the other two. Same id, so the
    // three shares are one kind of grant and none of them is a *share back*.
    for m in &members {
        let others: Vec<AudienceMember> =
            members.iter().filter(|o| o.pid != m.pid).map(|o| AudienceMember::direct(&o.pid, NOW)).collect();
        let writer = m.peers.dispatch_handle(&m.pid).expect("a writer");
        let share = Share::folder(&m.pid, &id, LABEL, others, NOW).with_versions(true);
        publish_share(&writer, &m.pid, &share).expect("the share encodes");
        let mut sync = ShareSync::new(&m.peers, &m.pid);
        let want: Vec<String> = members.iter().filter(|o| o.pid != m.pid).map(|o| policy_key_for(&o.pid)).collect();
        let mut wrote: Vec<String> = Vec::new();
        for _ in 0..6 {
            wrote.extend(sync.sync_awaited(&m.peers).await.wrote.into_iter().map(|(k, _)| k));
            if want.iter().all(|k| wrote.contains(k)) {
                break;
            }
            crate::adapters::entity::dispatch_handle::delay_ms(20).await;
        }
        assert!(want.iter().all(|k| wrote.contains(k)), "{}'s share authored no entry for every member: {wrote:?}", m.pid);
    }

    for (from, to) in [(a, c), (b, a), (c, b)] {
        tokio::time::timeout(Duration::from_secs(2), from.peers.connect_peer(&from.pid, format!("memory://{}", to.pid)))
            .await
            .expect("connect timed out")
            .expect("connect");
    }

    // ── B and C join. A join is a versioned prefix and the folder's own record
    // at the same id (a pull into a prefix with no head is `400 no_head`), then
    // a pull from a member. The label written is the folder's, so it is the
    // same record A holds.
    for (joiner, from) in [(b, a), (c, b)] {
        assert_eq!(enable_versioning(&joiner.d, &id).await, VersioningState::On);
        relabel(&joiner.d, &id, LABEL).await.expect("the folder's record");
        let joined = pull(joiner, from, &id).await;
        assert!(
            matches!(joined, PullOutcome::Merged { .. } | PullOutcome::NothingToBringOver { .. }) && joined.conflicts().is_empty(),
            "{} could not join by pulling from {}: {joined:?}",
            joiner.pid,
            from.pid
        );
    }
    assert_one_folder(&members, &id, "after the joins", &[]);
    (members, id)
}

async fn pull(at: &Member, from: &Member, id: &str) -> PullOutcome {
    // Same id on both sides (A7-1). Both sides hold the default rule, so the
    // agreed rule is the default, passed whole (F-13).
    pull_folder(&at.d, &from.pid, id, id).await
}

/// One round of the ring. Returns every outcome, for the failure message.
async fn ring(members: &[Member; 3], id: &str) -> Vec<String> {
    let [a, b, c] = members;
    let mut out = Vec::new();
    for (at, from, name) in [(a, c, "A<-C"), (b, a, "B<-A"), (c, b, "C<-B")] {
        let o = pull(at, from, id).await;
        assert!(!matches!(o, PullOutcome::Refused(_) | PullOutcome::RemoteEmpty), "{name} did not run: {o:?}");
        out.push(format!("{name}: {o:?}"));
    }
    out
}

/// Ring until every member holds one head, and return the rounds it took.
async fn converge(members: &[Member; 3], id: &str) -> usize {
    let mut log = Vec::new();
    for round in 1..=MAX_ROUNDS {
        log.extend(ring(members, id).await);
        let now = heads(members, id).await;
        assert!(now.iter().all(Option::is_some), "a member has no head, so *one head* would be vacuous: {now:?}");
        if now.windows(2).all(|w| w[0] == w[1]) {
            eprintln!("[FILES-THREE-MEMBERS] one head after {round} round(s) of the ring");
            return round;
        }
    }
    panic!("no single head after {MAX_ROUNDS} rounds: {:?}\n{}", heads(members, id).await, log.join("\n"));
}

async fn heads(members: &[Member; 3], id: &str) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for m in members {
        out.push(folder_head(&m.d, id).await);
    }
    out
}

/// The listing at every member, as `(rel, content hash)`.
fn files(m: &Member, id: &str) -> Vec<(String, String)> {
    let listing = read_folder(&m.peers, &m.pid, id);
    assert!(listing.unreadable.is_empty(), "{} holds unreadable rows: {:?}", m.pid, listing.unreadable);
    listing.files.iter().map(|f| (f.rel.clone(), f.record.content.to_hex())).collect()
}

/// The open conflicts at a member: the records at the folder's `.conflicts/` (REVISION 4.0 §2.2).
fn conflict_entities(m: &Member, id: &str) -> Vec<String> {
    let prefix = crate::domain::files::folder_sync::conflicts_prefix(&m.pid, id);
    let keys = m.peers.tree_listing(&m.pid, &prefix).into_iter().filter_map(|e| e.path.strip_prefix(&prefix).map(str::to_string));
    keys.filter(|k| !k.is_empty() && !crate::domain::files::folder_sync::is_record(k)).collect()
}

/// Every member holds the same records and shows the same open conflicts (FILES A20-2).
fn assert_one_folder(members: &[Member; 3], id: &str, when: &str, open: &[&str]) {
    let first = files(&members[0], id);
    for m in members {
        assert_eq!(files(m, id), first, "{when}: {} holds a different folder from {}", m.pid, members[0].pid);
        assert_eq!(conflict_entities(m, id), open, "{when}: the open conflicts at {}", m.pid);
    }
}

/// ⭐⭐⭐ Three members, three edits apart, a ring of pulls: one folder.
#[tokio::test]
async fn files_three_members_three_edits_apart_converge_on_one_head() {
    let (members, id) = three_members(&[("notes.md", b"the notes")]).await;
    let names = ["from-a.txt", "from-b.txt", "from-c.txt"];
    for (m, name) in members.iter().zip(names) {
        place_bytes(&m.d, &id, name, format!("written at {name}").as_bytes(), None, None, None).await.expect("an edit apart");
    }

    converge(&members, &id).await;

    assert_one_folder(&members, &id, "after the ring", &[]);
    let rels: Vec<String> = files(&members[0], &id).into_iter().map(|(rel, _)| rel).collect();
    assert_eq!(rels, ["from-a.txt", "from-b.txt", "from-c.txt", "notes.md"], "every member holds all three edits");
}

/// ⭐⭐⭐ Two members edit ONE file apart: both kept copies, on every member
/// (F-13's `keep-both`, applied identically everywhere, so it converges).
#[tokio::test]
async fn files_three_members_one_file_edited_at_two_keeps_both_on_every_member() {
    let (members, id) = three_members(&[("shared.txt", b"before")]).await;
    let bound = read_folder(&members[0].peers, &members[0].pid, &id)
        .files
        .into_iter()
        .find(|f| f.rel == "shared.txt")
        .expect("the file every member holds")
        .record;
    for (m, bytes) in [(&members[0], b"edited at A".as_slice()), (&members[1], b"edited at B".as_slice())] {
        place_bytes(&m.d, &id, "shared.txt", bytes, None, None, Some(&bound)).await.expect("an edit apart");
    }

    converge(&members, &id).await;

    assert_one_folder(&members, &id, "after the ring", &["shared.txt"]); // A20-1: kept both, still open
    let kept = files(&members[0], &id);
    assert_eq!(kept.len(), 2, "one file at the path and one kept copy beside it: {kept:?}");
    assert!(kept.iter().any(|(rel, _)| rel == "shared.txt"), "the path itself is kept: {kept:?}");
    let hashes: std::collections::BTreeSet<&str> = kept.iter().map(|(_, h)| h.as_str()).collect();
    assert_eq!(hashes.len(), 2, "the two edits are both kept, not one edit twice: {kept:?}");
}

/// ⭐ **The same change, made apart, is one version** (workbench-go `-28-a`
/// §4(a)): two members write the same bytes at the same new path from one head,
/// with no pull between. A version's entry is `{root, sorted parents}`
/// (`EXTENSION-REVISION` §7.2) and our file record carries nothing per-member, so
/// both mint the same head and the pull has nothing to do. Core-go measured the
/// same (`already_in_sync`); measured here 2026-11-28 (d). So `K-70`'s divergence
/// is not created upstream of the merge.
#[tokio::test]
async fn files_two_members_the_same_change_made_apart_mint_one_version() {
    let (members, id) = three_members(&[("notes.md", b"the notes")]).await;
    let [a, b, _] = &members;
    for m in [a, b] {
        place_bytes(&m.d, &id, "same.txt", b"one change, made twice", None, None, None).await.expect("the same edit apart");
    }
    let path = |m: &Member| format!("{}same.txt", folder_prefix(&m.pid, &id));
    assert_eq!(
        a.peers.get_entity(&a.pid, &path(a)).map(|e| e.content_hash),
        b.peers.get_entity(&b.pid, &path(b)).map(|e| e.content_hash),
        "the same change wrote two different records: something per-member is in the record"
    );
    let (ha, hb) = (folder_head(&a.d, &id).await, folder_head(&b.d, &id).await);
    assert!(ha.is_some(), "no head, so *one version* would be vacuous");
    assert_eq!(ha, hb, "the same change made apart minted two versions");
    // B dialed A, so B pulls A (A pulling B would need a renew first).
    let o = pull(b, a, &id).await;
    assert!(matches!(&o, PullOutcome::NothingToBringOver { status } if status == "already_in_sync"), "{o:?}");
}
