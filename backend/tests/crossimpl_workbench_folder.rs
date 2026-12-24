//! ⭐⭐⭐ **One folder held between two independent implementations** — our backend
//! peer R and `entity-workbench-go`'s shipped `entity-shell` W, over `ws://` on
//! loopback (FILES increment 1's shape: their listener, our dial, and theirs back).
//!
//! Both are members of **one folder, `files/{id}/`, the same id at both** (A6-1).
//! W creates it, which only makes W the first. R joins from its member record by
//! its own loop. W follows R's copy with its own `folder follow`, which is A7-2's
//! allowed case (a named remote, the same prefix). Then an edit at each end must
//! reach the other, **records and bytes**, with nobody asking. Heads are
//! recorded, never gated (`K-70`).
//!
//! **What a green run claims:** two code bases, two kernels (core-rust under R,
//! core-go under W), one folder, both directions. **What it does not:** a
//! browser (R is native), TLS, NAT, or the GUI.
//!
//! `#[ignore]`d because it needs their binary: `make crossimpl-wb-folder` builds it
//! and passes it as `XI_WB_SHELL`. Their REPL is driven over stdin, and a command
//! is done when the prompt count moves, never on a sleep.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_sdk_convention::app_paths::{self, CONVENTION_NS};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_files::members;
use entity_sdk_files::person_files;
use entity_sdk_files::share::{self, AudienceMember, Share};
use entity_sdk::PeerContext;

const PROMPT: &str = "entity:/ >";
const BUDGET: Duration = Duration::from_secs(120);

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

/// Their `entity-shell`, a child process with its REPL on our pipe.
struct Shell {
    child: Child,
    stdin: ChildStdin,
    out: Arc<Mutex<String>>,
    /// What ends a command: their REPL names its working peer in the prompt, so a `cd` changes it. Set it BEFORE
    /// sending the `cd`, whose own reply ends with the new one.
    prompt: &'static str,
}

impl Shell {
    fn spawn(bin: &str, dir: &std::path::Path, port: u16) -> Self {
        let mut child = Command::new(bin)
            .args(["-alias", "w", "-storage", "sqlite", "-storage-path"])
            .arg(dir.join("store.db"))
            .args(["-listen", &format!("ws://127.0.0.1:{port}/ws")])
            .env("HOME", dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("their entity-shell starts");
        let out = Arc::new(Mutex::new(String::new()));
        for mut pipe in [Box::new(child.stdout.take().unwrap()) as Box<dyn Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let out = out.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    out.lock().unwrap().push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            });
        }
        let stdin = child.stdin.take().unwrap();
        Shell { child, stdin, out, prompt: PROMPT }
    }

    fn log(&self) -> String {
        self.out.lock().unwrap().clone()
    }

    async fn wait_for(&self, needle: &str, budget: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < budget {
            if self.log().contains(needle) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    /// One command; its output, from the line it was sent to the next prompt.
    async fn say(&mut self, cmd: &str) -> String {
        let (mark, prompts) = {
            let log = self.log();
            (log.len(), log.matches(self.prompt).count())
        };
        writeln!(self.stdin, "{cmd}").expect("their REPL takes a line");
        self.stdin.flush().expect("flushed");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            let log = self.log();
            if log.matches(self.prompt).count() > prompts {
                let said = log[mark..].to_string();
                eprintln!("[w] {cmd}\n{}", said.trim_end());
                return said;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("their REPL did not finish `{cmd}` in 30 s; log tail:\n{}", tail(&self.log()));
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn tail(s: &str) -> String {
    s.lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("a port").local_addr().unwrap().port()
}

async fn bytes_on(d: &DispatchHandle, folder: &str, rel: &str) -> Option<Vec<u8>> {
    let listing = person_files::read_own_folder(d, folder).await.ok()?;
    let record = listing.files.into_iter().find(|f| f.rel == rel)?.record;
    person_files::read_bytes(d, folder, &record).await.ok()
}

async fn within<F, Fut>(budget: Duration, mut done: F) -> Option<Duration>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = Instant::now();
    while start.elapsed() < budget {
        if done().await {
            return Some(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    None
}

/// The first whitespace-separated token after `key` on any line of `s`.
fn after(s: &str, key: &str) -> Option<String> {
    s.lines().find_map(|l| l.trim_start().strip_prefix(key).map(|v| v.split_whitespace().next().unwrap_or("").to_string())).filter(|v| !v.is_empty())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs entity-workbench-go's entity-shell: run `make crossimpl-wb-folder`"]
async fn crossimpl_one_folder_between_our_backend_peer_and_workbench_go_both_directions() {
    let bin = std::env::var("XI_WB_SHELL").expect("XI_WB_SHELL names their entity-shell binary");
    eprintln!("[pair] {}", std::env::var("XI_PAIR").unwrap_or_else(|_| "unrecorded".into()));
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    // ── W, their shell, listening.
    let wdir = tmp.path().join("w");
    std::fs::create_dir_all(&wdir).unwrap();
    let port = free_port();
    let w_url = format!("ws://127.0.0.1:{port}/ws");
    let mut w = Shell::spawn(&bin, &wdir, port);
    assert!(w.wait_for(PROMPT, Duration::from_secs(30)).await, "their shell never prompted; log:\n{}", tail(&w.log()));
    assert!(w.log().contains("listening on"), "their shell reports no listener; log:\n{}", tail(&w.log()));
    let w_pid = after(&w.say("info").await, "PeerID:").expect("their `info` prints a PeerID");
    assert!(w_pid.len() >= 40, "a truncated peer id: {w_pid}");

    // ── R, ours.
    let backend = Backend::load();
    let r_pid = field(&backend.create_backend_peer(Some("R".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(r_pid.clone(), String::new()).await.expect("starts");
    let r_ws = field(&started, "ws_addr");
    let r: Arc<PeerContext> = backend.peer_context_for_test(&r_pid).expect("running");
    let rd = DispatchHandle::Direct(r.clone());

    // ── W makes the folder, versions on, one file.
    let made = w.say("folder new Trip").await;
    let fid = after(&made, "id:").expect("`folder new` prints the id");
    assert!(person_files::valid_folder_id(&fid), "their minted id is not a folder id we address: {fid}");
    assert!(w.say(&format!("folder versions {fid} on")).await.contains("versions are on"), "versions on at W");
    w.say(&format!("folder write {fid} notes/a.md first")).await;

    // ── R's person: share the folder with W, versions on, and pull it from W.
    let now = share::now_epoch_ms();
    let s = Share::folder(&r_pid, &fid, "Trip", vec![AudienceMember::direct(&w_pid, now)], now).with_versions(true);
    rd.put(app_paths::share_path(CONVENTION_NS, &r_pid, &s.id()), share::share_entity(&s).expect("encodes")).await.expect("R's share");
    rd.put(members::member_path(&r_pid, &fid, &w_pid), members::member_entity()).await.expect("R's member record");

    // ── W's person: connect to R, share the folder with it. Then R dials W:
    // R pulls, and a grant is assembled at the handshake, so R's dial comes
    // after W's share.
    // R's share pass authors the grant on its own schedule, and a grant is
    // assembled at the handshake (`B-104`): W connects once R's ledger holds it.
    let ledger = app_paths::share_policy_ledger_prefix(CONVENTION_NS, &r_pid);
    let authored = within(BUDGET, || {
        let n = r.store().list(&ledger).len();
        async move { n > 0 }
    })
    .await;
    eprintln!("[measure] R's share pass authored W's grant after {authored:?}");
    assert!(authored.is_some(), "R never authored the grant its share names");
    let connected = w.say(&format!("connect r {r_ws}")).await;
    eprintln!("[measure] W connect r: {}", connected.lines().find(|l| !l.trim().is_empty()).unwrap_or(""));
    w.say(&format!("folder share {fid} r")).await;
    let dialed = r.connect_to(&w_url).await;
    eprintln!("[measure] R dials W: {dialed:?}");
    assert_eq!(dialed.as_deref().ok(), Some(w_pid.as_str()), "R did not reach W as W's peer id");

    // ── (i) W → R: R joins a folder go created, records and bytes.
    let t0 = Instant::now();
    let joined = within(BUDGET, || async { bytes_on(&rd, &fid, "notes/a.md").await.is_some() }).await;
    eprintln!("[measure] (i) W -> R, R joined: {joined:?}; R's files {:?}", person_files::read_own_folder(&rd, &fid).await.map(|l| l.files.into_iter().map(|f| f.rel).collect::<Vec<_>>()));
    let _ = t0;
    assert!(joined.is_some(), "(i) R never joined W's folder: records or bytes missing");
    let got = bytes_on(&rd, &fid, "notes/a.md").await.unwrap();
    eprintln!("[measure] (i) notes/a.md at R: {:?}", String::from_utf8_lossy(&got));
    assert_eq!(String::from_utf8_lossy(&got).trim_end(), "first", "(i) W's bytes arrived changed");

    // ── (ii) R → W: W follows R's copy, then an edit at R reaches W.
    // The path W must subscribe to is ours to name: both kernels hash the same
    // absolute prefix (`EXTENSION-REVISION` §3.1), and a mismatch is a finding.
    eprintln!("[measure] (ii) R's head path: {}", person_files::revision_head_path(&r_pid, &person_files::folder_prefix(&r_pid, &fid)));
    let follow = w.say(&format!("folder follow {fid} r")).await;
    // Keyed on their success sentence, never on `error`: an established follow
    // whose FIRST run was refused prints the refusal (their `-28-a` §2), and the
    // usual cause is a missing grant at R — a refused pull, not a refused verb.
    assert!(follow.contains("following "), "(ii) W's `folder follow` of R was refused: {follow}");
    if follow.contains("did not complete") {
        eprintln!("[measure] (ii) the follow is established; its first run was not: {follow}");
    }
    person_files::place_bytes(&rd, &fid, "from-r.md", b"written at R", None, None, None).await.expect("an edit at R");
    let t1 = Instant::now();
    let mut seen = None;
    while t1.elapsed() < BUDGET {
        if w.say(&format!("folder show {fid}")).await.contains("from-r.md") {
            seen = Some(t1.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    eprintln!("[measure] (ii) R -> W, from-r.md listed at W (the record): {seen:?}");
    assert!(seen.is_some(), "(ii) an edit at R never reached W's folder, not even its record");
    // ⛔ **The record is not the file.** W's own accounting is the only reading of
    // whether the bytes are on W, and its first run here said *0 file(s) fetched,
    // 1 not available* while `folder show` listed the file (their `-27-g` §3 shape).
    let t2 = Instant::now();
    let mut bytes = None;
    let mut last = String::new();
    while t2.elapsed() < BUDGET {
        last = w.say("folder follows").await;
        if last.contains("every file is on this device") {
            bytes = Some(t2.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    eprintln!("[measure] (ii) R -> W, the bytes on W by W's accounting: {bytes:?}");
    let follows = last.clone();

    // ── (iii) W → R again, after the join, with nobody asking.
    w.say(&format!("folder write {fid} notes/b.md second")).await;
    let later = within(BUDGET, || async { bytes_on(&rd, &fid, "notes/b.md").await.is_some() }).await;
    eprintln!("[measure] (iii) W's later edit at R: {later:?}");
    let follows_after = w.say("folder follows").await;
    eprintln!("[measure] R's head {:?}", person_files::folder_head(&rd, &fid).await);
    let _ = follows_after;
    assert!(later.is_some(), "(iii) W's edit after the join never reached R");
    assert!(bytes.is_some(), "(ii) the record of R's edit reached W and its bytes did not: {follows}");

    backend.stop_backend_peer(r_pid).expect("stop");
}

/// 📏 **Increment 1's shape, natively: a peer that can only DIAL IN** (a browser
/// cannot listen, `W-27g-1`). R dials W and W never dials R. Can W's person share
/// a folder with R, and can R then join it? RED at their `aa5284e` (`BW-28d-2`:
/// `folder share` named a peer only by a `connect` alias); green from `d4da489`,
/// which names a dialed-in peer by its short alias or its full id. Both spellings
/// are gated, and R joining.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs entity-workbench-go's entity-shell: run `make crossimpl-wb-folder`"]
async fn crossimpl_a_peer_that_only_dials_in_joins_a_folder_workbench_go_holds() {
    let bin = std::env::var("XI_WB_SHELL").expect("XI_WB_SHELL names their entity-shell binary");
    eprintln!("[pair] {}", std::env::var("XI_PAIR").unwrap_or_else(|_| "unrecorded".into()));
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let wdir = tmp.path().join("w");
    std::fs::create_dir_all(&wdir).unwrap();
    let port = free_port();
    let w_url = format!("ws://127.0.0.1:{port}/ws");
    let mut w = Shell::spawn(&bin, &wdir, port);
    assert!(w.wait_for(PROMPT, Duration::from_secs(30)).await, "their shell never prompted; log:\n{}", tail(&w.log()));
    let w_pid = after(&w.say("info").await, "PeerID:").expect("their `info` prints a PeerID");

    let backend = Backend::load();
    let r_pid = field(&backend.create_backend_peer(Some("R".into())).expect("create"), "peer_id");
    backend.start_backend_peer(r_pid.clone(), String::new()).await.expect("starts");
    let r: Arc<PeerContext> = backend.peer_context_for_test(&r_pid).expect("running");
    let rd = DispatchHandle::Direct(r.clone());

    let fid = after(&w.say("folder new Trip").await, "id:").expect("`folder new` prints the id");
    w.say(&format!("folder versions {fid} on")).await;
    w.say(&format!("folder write {fid} notes/a.md first")).await;

    // R's person: pull it from W. R shares nothing back in this leg: one way.
    rd.put(members::member_path(&r_pid, &fid, &w_pid), members::member_entity()).await.expect("R's member record");

    // R dials in. W never dials R.
    let dialed = r.connect_to(&w_url).await;
    assert_eq!(dialed.as_deref().ok(), Some(w_pid.as_str()), "R did not reach W");
    tokio::time::sleep(Duration::from_millis(500)).await;
    eprintln!("[measure] W `peer ls` after R dialed in:\n{}", w.say("peer ls").await.trim_end());

    // What W's person can name R by: the id-derived short alias, and the full
    // id. Both are their `d4da489` contract (`peer_ref.go`), so both are gated:
    // one working and the other refused is their defect (arch `-28-h` A-28h-1).
    let short = r_pid[..8].to_lowercase();
    let mut refused = Vec::new();
    for name in [short.as_str(), r_pid.as_str()] {
        let out = w.say(&format!("folder share {fid} {name}")).await;
        eprintln!("[measure] W `folder share {fid} {name}`: {}", out.trim_end());
        if out.contains("not connected") || out.to_lowercase().contains("error") || out.contains("usage") {
            refused.push(name.to_string());
        }
    }
    eprintln!("[measure] W `peer ls` after the share:\n{}", w.say("peer ls").await.trim_end());
    assert!(refused.is_empty(), "W's shell has no name for a peer that only dialed in, spelled {refused:?}, so W cannot share with a browser");

    // A grant is assembled at the handshake: R re-dials after W's share
    // (their `-28-a` §3). Our loop's renew on a refused pull is the same repair.
    let t0 = Instant::now();
    let mut joined = within(Duration::from_secs(40), || async { bytes_on(&rd, &fid, "notes/a.md").await.is_some() }).await;
    eprintln!("[measure] R joined without re-dialing: {joined:?}");
    if joined.is_none() {
        let _ = r.connect_to(&w_url).await;
        joined = within(BUDGET, || async { bytes_on(&rd, &fid, "notes/a.md").await.is_some() }).await;
        eprintln!("[measure] R joined after one re-dial: {joined:?} ({:?} since the share)", t0.elapsed());
    }
    assert!(joined.is_some(), "R, a peer that only dials in, never joined W's folder");
    backend.stop_backend_peer(r_pid).expect("stop");
}

/// ⭐⭐ **`BW-27b-1`: `FILES-THREE-PEERS` with C = workbench-go** (`ROUTING-2026-11-28-a-entity-workbench-go-…` §3).
/// The chain `A — B — C`: A and B ours, C their shell. B pulls from A and from C;
/// A and C pull from B. **A and C both dial B**, the product's shape: B has the
/// address. A makes the folder; B joins by its own loop; C joins by its own
/// `folder follow`. Gated: (i) an edit at A reaches C, (ii) an edit at C reaches
/// A, each as records AND bytes (C's by C's own accounting). (iii) the three
/// heads are recorded, not gated (`K-70`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs entity-workbench-go's entity-shell: run `make crossimpl-wb-chain`"]
async fn crossimpl_chain_a_b_c_with_workbench_go_at_c() {
    let bin = std::env::var("XI_WB_SHELL").expect("XI_WB_SHELL names their entity-shell binary");
    eprintln!("[pair] {}", std::env::var("XI_PAIR").unwrap_or_else(|_| "unrecorded".into()));
    let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_test_writer().try_init();
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    // ── C, their shell.
    let wdir = tmp.path().join("c");
    std::fs::create_dir_all(&wdir).unwrap();
    let mut c = Shell::spawn(&bin, &wdir, free_port());
    assert!(c.wait_for(PROMPT, Duration::from_secs(30)).await, "their shell never prompted; log:\n{}", tail(&c.log()));
    let c_pid = after(&c.say("info").await, "PeerID:").expect("their `info` prints a PeerID");

    // ── A and B, ours.
    let backend = Backend::load();
    let mut ours = Vec::new();
    for label in ["A", "B"] {
        let pid = field(&backend.create_backend_peer(Some(label.into())).expect("create"), "peer_id");
        let started = backend.start_backend_peer(pid.clone(), String::new()).await.expect("starts");
        let ctx: Arc<PeerContext> = backend.peer_context_for_test(&pid).expect("running");
        ours.push((pid, field(&started, "ws_addr"), DispatchHandle::Direct(ctx.clone()), ctx));
    }
    let [(a_pid, _, ad, _), (b_pid, b_ws, bd, b)] = <[_; 2]>::try_from(ours).ok().expect("two");

    // ── A makes the folder, one file.
    let fid = person_files::create_folder(&ad, "Trip").await.expect("A's folder").id;
    person_files::place_bytes(&ad, &fid, "start.md", b"from A", None, None, None).await.expect("A's file");

    // ── The persons' acts, before any dial (`B-104`): A shares with B and pulls
    // from B; B shares with A and C and pulls from both.
    let share = |owner: &str, with: &[&str]| {
        let now = share::now_epoch_ms();
        Share::folder(owner, &fid, "Trip", with.iter().map(|p| AudienceMember::direct(*p, now)).collect(), now).with_versions(true)
    };
    let sa = share(&a_pid, &[&b_pid]);
    ad.put(app_paths::share_path(CONVENTION_NS, &a_pid, &sa.id()), share::share_entity(&sa).unwrap()).await.expect("A's share");
    ad.put(members::member_path(&a_pid, &fid, &b_pid), members::member_entity()).await.expect("A pulls from B");
    let sb = share(&b_pid, &[&a_pid, &c_pid]);
    bd.put(app_paths::share_path(CONVENTION_NS, &b_pid, &sb.id()), share::share_entity(&sb).unwrap()).await.expect("B's share");
    for remote in [&a_pid, &c_pid] {
        bd.put(members::member_path(&b_pid, &fid, remote), members::member_entity()).await.expect("B's member record");
    }
    let ledger = app_paths::share_policy_ledger_prefix(CONVENTION_NS, &b_pid);
    let authored = within(BUDGET, || {
        let n = b.store().list(&ledger).len();
        async move { n >= 2 }
    })
    .await;
    assert!(authored.is_some(), "B never authored the grants its share names");

    // ── A dials B. B joins A's folder by its own loop.
    let actx = backend.peer_context_for_test(&a_pid).expect("running");
    assert_eq!(actx.connect_to(&b_ws).await.expect("A dials B"), b_pid);
    let b_joined = within(BUDGET, || async { bytes_on(&bd, &fid, "start.md").await.is_some() }).await;
    eprintln!("[measure] B joined A's folder: {b_joined:?}");
    assert!(b_joined.is_some(), "B never joined A's folder");

    // ── C dials B and follows it, then shares back so B can pull from C. Their
    // grants are assembled at the handshake (`-27-g` §6): one reconnect after.
    eprintln!("[measure] C connect b: {}", c.say(&format!("connect b {b_ws}")).await.trim_end());
    let follow = c.say(&format!("folder follow {fid} b")).await;
    assert!(follow.contains("following "), "C's `folder follow` of B was refused: {follow}");
    let t = Instant::now();
    let mut c_joined = None;
    while t.elapsed() < BUDGET {
        if c.say(&format!("folder show {fid}")).await.contains("start.md") && c.say("folder follows").await.contains("every file is on this device") {
            c_joined = Some(t.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    eprintln!("[measure] C joined, records and bytes by its own accounting: {c_joined:?}");
    assert!(c_joined.is_some(), "C never joined the folder from B");
    // `BW-28e-1`, fixed at their `d4da489`: the follow that joins turns versions
    // ON at C (A6-1: a follower is a member). At `aa5284e` they were off and C's
    // edits never travelled; C's person no longer acts, so (ii) pins their fix.
    let c_versions = c.say(&format!("folder versions {fid}")).await;
    eprintln!("[measure] C's versions after the follow joined: {}", c_versions.trim_end());
    assert!(c_versions.contains("versions are on"), "the follow that joined C left versions off (BW-28e-1): {c_versions}");
    eprintln!("[measure] C share b: {}", c.say(&format!("folder share {fid} b")).await.trim_end());
    c.say("disconnect b").await;
    c.say(&format!("connect b {b_ws}")).await;

    // ── (i) A → C, through B.
    person_files::place_bytes(&ad, &fid, "from-a.md", b"written at A", None, None, None).await.expect("an edit at A");
    let t = Instant::now();
    let mut i = None;
    while t.elapsed() < BUDGET {
        if c.say(&format!("folder show {fid}")).await.contains("from-a.md") && c.say("folder follows").await.contains("every file is on this device") {
            i = Some(t.elapsed());
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    eprintln!("[measure] (i) A -> C through B, records and bytes: {i:?}");

    // ── (ii) C → A, through B.
    c.say(&format!("folder write {fid} from-c.md written-at-C")).await;
    let ii = within(BUDGET, || async { bytes_on(&ad, &fid, "from-c.md").await.is_some() }).await;
    eprintln!("[measure] (ii) C -> A through B, records and bytes: {ii:?} (at B: {:?})", bytes_on(&bd, &fid, "from-c.md").await.is_some());
    let b_status = b
        .store()
        .get(&app_paths::folder_sync_status_path(CONVENTION_NS, &b_pid, &fid, &c_pid))
        .and_then(|e| entity_sdk_files::folder_sync::Status::from_entity(&e));
    eprintln!("[measure] (ii) B's own status for C: {b_status:?}");
    eprintln!("[measure] (ii) C `folder follows`: {}", c.say("folder follows").await.trim_end());

    // ── (iii) Heads, recorded only.
    // C's head, read by B over the wire: C's `folder show` prints none, and its
    // share grants B the head (F-11).
    let c_head_path = person_files::revision_head_path(&c_pid, &person_files::folder_prefix(&c_pid, &fid));
    let c_head = entity_sdk_dispatch::remote_read::read_entity_once(&bd, &c_pid, &c_head_path).await;
    eprintln!(
        "[measure] (iii) heads: A {:?} / B {:?} / C, read by B: {:?}",
        person_files::folder_head(&ad, &fid).await,
        person_files::folder_head(&bd, &fid).await,
        // As `folder_head` names one: the head entity's hash, 16 characters.
        c_head.map(|e| e.map(|e| e.content_hash.to_hex().chars().take(16).collect::<String>())).map_err(|e| e.kind())
    );
    assert!(i.is_some(), "(i) an edit at A never reached C through B");
    assert!(ii.is_some(), "(ii) an edit at C never reached A through B");
    for pid in [a_pid, b_pid] {
        backend.stop_backend_peer(pid).expect("stop");
    }
}

/// 📏 **What a front end that is not our window reaches on B** (arch `-13-b` §1.4, AD-19: *administering B is a
/// caller holding grants*; `B-376` items 2–3). Their shell W connects to R twice: ungranted, then as R's manager
/// (the grant our window holds, `manager_grant.rs`). Each read is one administration screen's question, and what
/// it answers says which screen can move from the shell's IPC onto an operation. A measurement: the asserts are
/// only the two facts the design rests on, and every answer is printed.
///
/// ⚠ Text, not `-json`: their `-json` is one-shot only, and a one-shot cannot `connect` first.
/// ⚠ Not `count`/`query`: theirs run on their own peer (`cmdCount`'s `sh.Local`), and `count /{R}/` answers 0 there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs entity-workbench-go's entity-shell: run `make crossimpl-wb-admin`"]
async fn crossimpl_what_workbench_go_reaches_on_b_ungranted_and_as_its_manager() {
    let bin = std::env::var("XI_WB_SHELL").expect("XI_WB_SHELL names their entity-shell binary");
    eprintln!("[pair] {}", std::env::var("XI_PAIR").unwrap_or_else(|_| "unrecorded".into()));
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_SIGNALING_NODE");

    let wdir = tmp.path().join("w");
    std::fs::create_dir_all(&wdir).unwrap();
    let mut w = Shell::spawn(&bin, &wdir, free_port());
    assert!(w.wait_for(PROMPT, Duration::from_secs(30)).await, "their shell never prompted; log:\n{}", tail(&w.log()));
    let w_pid = after(&w.say("info").await, "PeerID:").expect("their `info` prints a PeerID");

    let backend = Backend::load();
    let r_pid = field(&backend.create_backend_peer(Some("R".into())).expect("create"), "peer_id");

    // Each screen's question, as a read their shell already has.
    // Each screen's question, as a read their shell already has. `cd @r` first, so `count` and `exec` run ON R.
    let questions: [(&str, String); 7] = [
        ("what R offers (handler discovery)", "ls @r/system/handler".into()),
        ("who is connected now", "ls @r/system/peer/status".into()),
        ("who holds a grant", "ls @r/system/capability/policy".into()),
        ("what R configures", "ls @r/system/config".into()),
        ("the host track", "ls @r/host".into()),
        ("the shared folder, as tree paths", "ls @r/host/filesystem/shared".into()),
        ("the shared folder, by its own handler", format!("exec host/filesystem list /{r_pid}/host/filesystem/shared/")),
    ];
    let mut answers: Vec<(&str, &str, String)> = Vec::new();
    for (posture, manager) in [("ungranted", String::new()), ("manager", w_pid.clone())] {
        let started = backend.start_backend_peer(r_pid.clone(), manager).await.expect("starts");
        let r_ws = field(&started, "ws_addr");
        let connected = w.say(&format!("connect r {r_ws}")).await;
        eprintln!("[measure] {posture}: connect r: {}", connected.trim_end());
        w.prompt = "entity:r:/ >";
        w.say("cd @r").await;
        for (q, cmd) in &questions {
            let said = w.say(cmd).await;
            // A reply can share a line with the prompt before it (`entity:/ > error: …`): strip the prompt, never
            // drop the line — the first run of this read a 403 as an empty listing that way.
            let lines: Vec<&str> =
                said.lines().map(|l| l.rsplit_once("> ").map_or(l, |(_, rest)| rest).trim()).filter(|l| !l.is_empty()).collect();
            let summary = if lines.len() > 6 { format!("{} lines; first: {}", lines.len(), lines[..3].join(" | ")) } else { lines.join(" | ") };
            eprintln!("[measure] {posture}: {q}: `{cmd}` → {summary}");
            answers.push((posture, q, summary));
        }
        w.prompt = PROMPT;
        w.say("cd /").await;
        w.say("disconnect r").await;
        backend.stop_backend_peer(r_pid.clone()).expect("stop");
    }

    let answer = |posture: &str, q: &str| answers.iter().find(|a| a.0 == posture && a.1 == q).map(|a| a.2.clone()).unwrap();
    // The two facts the design rests on: discovery is anyone's (the kernel's seed policy), and the grant ledger is
    // the manager's alone.
    let offered = answer("ungranted", "what R offers (handler discovery)");
    assert!(offered.contains("local") || offered.contains("system") || offered.contains("app"), "an ungranted caller cannot see what R offers: {offered}");
    let ledger_ungranted = answer("ungranted", "who holds a grant");
    let ledger_manager = answer("manager", "who holds a grant");
    assert_ne!(ledger_ungranted, ledger_manager, "the manager's grant changed nothing about the grant ledger");
}
