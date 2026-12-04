//! ⛔⛔ `B-164`: **withdrawing a share ends the grantee's access** — on the token
//! they already hold, across a crash, and without taking what is still shared.
//!
//! Why each row exists: a handshake token lives the matched entry's `ttl_ms` —
//! [`SHARE_TOKEN_TTL_MS`], an hour — and narrowing an entry does not touch a
//! token already issued (`system/capability` `request` step 4: *the entry's
//! `ttl_ms` is the withdrawal latency for tokens already issued*). So emptying
//! the entry, which is all a withdrawal did, ends nothing for a peer that is
//! already connected. Ending it is `system/capability:revoke`, and that is ours
//! to compose.

use super::*;
use crate::adapters::entity::peers::memory_transport_tests::spawn_peer_on_registry;
use crate::domain::files::person_files::{create_folder, place_bytes, read_peer_folder};
use entity_peer::transport::MemoryTransportRegistry;
use std::time::Duration;

const NOW: u64 = 1_762_300_000_000;

/// One pass of the product's reconcile, which must settle. One is enough:
/// it reads by dispatch, so there is no mirror to wait for.
async fn reconcile(sync: &mut ShareSync, peers: &crate::adapters::entity::peers::Peers) -> Vec<(String, u32)> {
    let outcome = sync.sync_awaited(peers).await;
    assert!(outcome.settled(), "the pass did not settle: {outcome:?}");
    for (key, status) in &outcome.wrote {
        assert!(*status < 300, "the policy write for {key} was refused: {status}");
    }
    outcome.wrote
}

struct Pair {
    owner: crate::adapters::entity::peers::Peers,
    pid_owner: String,
    reader: crate::adapters::entity::peers::Peers,
    pid_reader: String,
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl Pair {
    async fn new() -> Self {
        let registry = MemoryTransportRegistry::new();
        let (owner, pid_owner, h_a) = spawn_peer_on_registry(registry.clone());
        let (reader, pid_reader, h_b) = spawn_peer_on_registry(registry);
        tokio::task::yield_now().await;
        Self { owner, pid_owner, reader, pid_reader, handles: vec![h_a, h_b] }
    }

    /// A folder holding one file, shared with the reader through the product.
    async fn share_folder(&self, label: &str) -> (String, Share) {
        let dispatch = self.owner.dispatch_handle(&self.pid_owner).expect("the owner is routed");
        let id = create_folder(&dispatch, label).await.expect("a folder").id;
        place_bytes(&dispatch, &id, "notes.md", b"the notes", None, None, None)
            .await
            .expect("a file is placed");
        let share = Share::folder(
            &self.pid_owner,
            &id,
            label,
            vec![AudienceMember::direct(&self.pid_reader, NOW)],
            NOW,
        );
        let writer = self.owner.writer_handle_for(&self.pid_owner).expect("a writer");
        publish_share(&writer, &self.pid_owner, &share).expect("the share encodes");
        (id, share)
    }

    async fn dial(&self) {
        let connect = self.reader.connect_peer(&self.pid_reader, format!("memory://{}", self.pid_owner));
        tokio::time::timeout(Duration::from_secs(2), connect)
            .await
            .expect("connect_peer timed out")
            .expect("connect_peer must succeed");
    }

    /// `Ok(n)` files listed, or the refusal's kind (`not-shared` is a 403).
    async fn read(&self, folder: &str) -> Result<usize, String> {
        let dispatch = self.reader.dispatch_handle(&self.pid_reader).expect("the reader is routed");
        read_peer_folder(&dispatch, &self.pid_owner, folder)
            .await
            .map(|l| l.files.len())
            .map_err(|e| e.kind().to_string())
    }

    /// The reader asks for what the owner's policy gives it NOW
    /// (`connect:renew`), through the product's own road.
    async fn renew(&self) {
        self.reader.renew_peer(&self.pid_reader, &self.pid_owner).await.expect("renew answers");
    }

    fn withdraw(&self, share: &Share) {
        let writer = self.owner.writer_handle_for(&self.pid_owner).expect("a writer");
        withdraw_share(&writer, &self.pid_owner, &share.id());
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        for h in &self.handles {
            h.abort();
        }
    }
}

/// The token the reader already holds stops reading once the withdrawal's
/// reconcile has answered. **Red before B-164**: the entry was emptied and
/// the 24 h token went on reading.
///
/// Falsify: drop the revoke from the reconcile; the second read lists `1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withdrawn_share_is_refused_on_the_token_the_grantee_already_holds() {
    let p = Pair::new().await;
    let (folder, share) = p.share_folder("Holiday").await;
    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    p.dial().await;
    assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

    p.withdraw(&share);
    reconcile(&mut sync, &p.owner).await;
    assert_eq!(
        p.read(&folder).await,
        Err("not-shared".to_string()),
        "a withdrawn share still read on the grantee's existing token"
    );
}

/// Withdraw, then **crash before any reconcile pass runs**: the next boot's
/// reconcile still ends access, on the old token and on a fresh renew.
/// **Red before B-164**: a fresh `ShareSync` remembered nothing it had
/// authored, saw no shares, and wrote nothing, so the entry kept granting.
///
/// Falsify: start `ShareSync` from an empty memory of the stored policy;
/// both reads list `1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withdrawal_a_crash_interrupted_is_finished_by_the_next_boot() {
    let p = Pair::new().await;
    let (folder, share) = p.share_folder("Holiday").await;
    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    p.dial().await;
    assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

    p.withdraw(&share);
    drop(sync); // the crash: no pass ran after the manifest went

    let mut boot = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut boot, &p.owner).await;
    assert_eq!(
        p.read(&folder).await,
        Err("not-shared".to_string()),
        "after a crash, the withdrawn share still read on the old token"
    );
    p.renew().await;
    assert_eq!(
        p.read(&folder).await,
        Err("not-shared".to_string()),
        "after a crash, a renew was handed the withdrawn grant again"
    );
}

/// Withdrawing one of two shares with the same person ends that one and
/// **only** that one: after the revoke, a renew gives back what is still
/// shared. The control that the revoke is not "revoke everything they hold".
///
/// Falsify: write the key's entry empty on a withdrawal (take everything);
/// the kept folder reads `not-shared` after the renew.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawing_one_share_leaves_the_other_readable_after_a_renew() {
    let p = Pair::new().await;
    let (kept, _) = p.share_folder("Work").await;
    let (gone, share) = p.share_folder("Holiday").await;
    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    p.dial().await;
    assert_eq!(p.read(&kept).await, Ok(1), "control: the kept share reads");
    assert_eq!(p.read(&gone).await, Ok(1), "control: the doomed share reads");

    p.withdraw(&share);
    reconcile(&mut sync, &p.owner).await;
    p.renew().await;
    assert_eq!(p.read(&kept).await, Ok(1), "the share that was NOT withdrawn stopped reading");
    assert_eq!(
        p.read(&gone).await,
        Err("not-shared".to_string()),
        "the withdrawn share read again after a renew"
    );
}

/// The notice a surface would draw for `share`'s keys, read from the tree.
fn notice(p: &Pair, share: &Share) -> WithdrawalNotice {
    let row = crate::app_paths::share_path(crate::app_paths::APP_ID, &p.pid_owner, &share.id());
    let statuses = change_status(&p.owner, &p.pid_owner, &row, &policy_keys(&share.audience));
    WithdrawalNotice::of(&statuses, false).expect("every fact is held on the Direct arm")
}

/// ⛔ `B-176` item 4: *Shared* is said when the PERMISSION exists, not when
/// the row is written. Between the two the grantee is refused, so saying
/// it then is a claim the product cannot back.
///
/// Falsify: read status from the row alone (`policy_written` = true) — the
/// first assert goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_is_said_once_the_permission_exists_and_not_before() {
    let p = Pair::new().await;
    let (folder, share) = p.share_folder("Holiday").await;
    p.dial().await;
    assert!(!notice(&p, &share).policy_written, "*shared* before the policy entry exists");
    assert_eq!(p.read(&folder).await, Err("not-shared".to_string()), "control: before a pass the grantee is refused");

    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    assert!(notice(&p, &share).policy_written, "the pass wrote the entry and the status does not say so");
    p.renew().await;
    assert_eq!(p.read(&folder).await, Ok(1), "said *shared* and the grantee cannot read");
}

/// ⛔ `B-176` item 4, the withdrawal: *access ended* is said only once every
/// revoke has answered. Between the row and the pass the grantee still
/// READS on the token it holds.
///
/// Falsify: a status that does not read the tree (`key_status` answering
/// `Settled`) — the first `complete` assert goes red. Each branch on the way
/// (the entry not yet written, revokes outstanding) is pinned by
/// `tests::a_withdrawal_is_not_changed_then_revoking_then_settled_…`: the
/// awaited pass here never stops between `configure` and `revoke`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn access_ended_is_said_once_the_revoke_has_and_not_before() {
    let p = Pair::new().await;
    let (folder, share) = p.share_folder("Holiday").await;
    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    p.dial().await;
    assert_eq!(p.read(&folder).await, Ok(1), "control: the share reads before the withdrawal");

    p.withdraw(&share);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let before = notice(&p, &share);
    assert!(!before.complete(), "*access ended* before the pass: {before:?}");
    assert_eq!(p.read(&folder).await, Ok(1), "control: before the pass the grantee still reads");

    reconcile(&mut sync, &p.owner).await;
    let after = notice(&p, &share);
    assert!(after.complete() && after.policy_written, "the pass revoked and the status does not say so: {after:?}");
    assert_eq!(p.read(&folder).await, Err("not-shared".to_string()), "said *access ended* and the grantee reads");
}

/// ⛔ `B-188`: a share whose subject keeps no bytes grants none. The public
/// FEED share granted the offers' namespace, so once the person stopped
/// offering everything (the offer list withdrawn too), **anyone** holding a
/// withdrawn offer's hash — and it travelled in the offer's manifest — still
/// read its bytes through the feed's grant.
///
/// Falsify: give a non-folder prefix the offers' namespace back in
/// [`Share::content_namespace`]; the last pull answers the bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_feed_share_reaches_no_bytes_once_nothing_is_offered() {
    let p = Pair::new().await;
    let dispatch = p.owner.dispatch_handle(&p.pid_owner).expect("the owner is routed");
    let writer = p.owner.writer_handle_for(&p.pid_owner).expect("a writer");
    let offer = crate::domain::files::file_offer::offer_file(&dispatch, "private.txt", b"no longer offered")
        .await
        .expect("an offer");
    assert!(crate::domain::files::file_offer::publish_offer_shares(&writer, &p.pid_owner, &offer, NOW).is_empty());
    publish_share(&writer, &p.pid_owner, &Share::feed(&p.pid_owner, NOW)).expect("the feed share encodes");
    let mut sync = ShareSync::new(&p.owner, &p.pid_owner);
    reconcile(&mut sync, &p.owner).await;
    p.dial().await;

    let reader = p.reader.dispatch_handle(&p.pid_reader).expect("the reader is routed");
    let pull = || crate::domain::files::file_offer::pull_offer(&reader, &p.pid_owner, &offer.blob);
    assert_eq!(pull().await.as_deref(), Ok(&b"no longer offered"[..]), "control: an offered file is read");

    crate::domain::files::file_offer::withdraw_offer_fully(&p.owner, &writer, &p.pid_owner, &offer.id());
    reconcile(&mut sync, &p.owner).await;
    p.renew().await;
    let after = pull().await;
    assert!(after.is_err(), "a withdrawn offer's bytes were read through the public feed share: {after:?}");
}

/// Every `system/capability` operation this crate dispatches, read from the
/// source rather than listed by hand (`AP77`): the string literal that follows
/// each `"system/capability"` argument. Comments are skipped.
fn capability_ops_dispatched() -> std::collections::BTreeSet<String> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut ops = std::collections::BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read");
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for (at, _) in code.match_indices("\"system/capability\"") {
            let rest = &code[at + "\"system/capability\"".len()..];
            // `.into(), "op"` or `.to_string(),\n "op".to_string()`: the next literal.
            let Some(open) = rest.find('"') else { continue };
            let between: String = rest[..open].chars().filter(|c| !c.is_whitespace()).collect();
            if between != ".into()," && between != ".to_string()," {
                continue;
            }
            let lit = &rest[open + 1..];
            if let Some(close) = lit.find('"') {
                ops.insert(lit[..close].to_string());
            }
        }
    }
    ops
}

/// ⛔ workbench-go `-23-a` (1): **every `system/capability` operation we
/// dispatch is one the peer has**, asked the way a surface asks
/// (`composition::supports` over the binding-keyed listing). Their SHARE-6 took
/// three sessions because a handler was not registered and every dispatch read
/// as a refusal. Here a missing op is named before any share is attempted.
///
/// Falsify: add `"system/capability".into(), "no-such-op"` to any `src/` file;
/// this names `no-such-op`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_capability_operation_we_dispatch_is_installed_on_the_peer() {
    let ops = capability_ops_dispatched();
    for expected in ["configure", "revoke"] {
        assert!(ops.contains(expected), "the source scan lost `{expected}`; it reads {ops:?}");
    }
    let registry = MemoryTransportRegistry::new();
    let (peers, pid, handle) = spawn_peer_on_registry(registry);
    let bindings = peers.discover_handler_bindings_async(&pid).await.expect("the peer lists its handlers");
    let missing: Vec<&String> = ops
        .iter()
        .filter(|op| !crate::adapters::entity::composition::supports(&bindings, "system/capability", op))
        .collect();
    handle.abort();
    assert!(missing.is_empty(), "dispatched but not installed on system/capability: {missing:?}");
}

/// ⛔ workbench-go `-23-a` (2): **records we cannot read are not "nothing to
/// revoke"** (*a failure is never an absence*). An issued record that does not
/// decode as a token fails the withdrawal step, which stays unsettled and
/// resumes, rather than counting zero revoked and settling.
///
/// Falsify: make `revoke_withdrawn` `continue` on a record that does not decode;
/// this reads `Ok(0)`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_issued_record_we_cannot_read_is_not_nothing_to_revoke() {
    let registry = MemoryTransportRegistry::new();
    let (peers, pid, handle) = spawn_peer_on_registry(registry);
    let dispatch = peers.dispatch_handle(&pid).expect("routed");
    assert_eq!(
        super::reconcile::revoke_withdrawn(&dispatch, &pid, "any-key", &[], &[]).await,
        Ok(0),
        "control: an empty issued prefix is nothing to revoke"
    );
    let not_a_token = Entity::new("app/test/not-a-token", to_ecf(&Value::Map(vec![]))).expect("entity");
    let path = format!("{}unreadable", entity_sdk::capability::issued_prefix(&pid));
    peers.put_entity(&pid, &path, not_a_token).await.expect("bound");
    let out = super::reconcile::revoke_withdrawn(&dispatch, &pid, "any-key", &[], &[]).await;
    handle.abort();
    let err = out.expect_err("an issued record that is not a token read as nothing to revoke");
    assert!(err.contains("not a token we can judge"), "the failure names the record: {err}");
}
