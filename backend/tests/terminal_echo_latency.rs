//! **How long a keystroke takes to come back, and where the time goes** (`B-375` T1, DESIGN 13-m §3, §10).
//!
//! A measurement, not a budget: it asserts only that every keystroke came back, and prints the
//! distribution. `#[ignore]`, so `make test` does not pay for it:
//!
//! ```text
//! make test-one PKG=entity-browser-backend BIN=terminal_echo_latency T=--ignored
//! make test-one PKG=entity-browser-backend BIN=terminal_echo_latency T=--ignored RELEASE=1
//! ```
//!
//! The caller is a native peer over a real WebSocket, as in `a_terminal_over_the_connection` — the
//! same road a CLI would take. One shell per cut (the bridge's terminal default, 30 ms, and its
//! floor, 10 ms), and on each, two ways of seeing the echo:
//!
//! - **pane** — what `domain::terminal::Session` did before T-1's doorbell fix: a subscription that
//!   carries no payload (on `{log}/*` since 12-15 (f); `{record}/*`, which Am. 8 moved the log out of, before), then the head, then each new page, one read at a time;
//! - **payload** — what the process proposal §5.2 specifies: a subscription on the output with
//!   `include_payload`, where the page arrives inside the notification.
//!
//! - **shared** — the caller half a pane and a command line both run (`entity_sdk_process::caller`)
//!   over the port a native caller holds (`DirectPeer::subscribe_remote_payload`): the follower
//!   decides what is shown and what is read, and input goes without waiting for its answer.
//!
//! Per keystroke: `answer` (the `input` request's round trip), `ring` (input sent → first
//! notification), `pane` (input sent → the echo read back by head + pages), `payload` (input sent →
//! the echo inside a notification), `shared` (the same through the caller half). And `burst`: 16
//! keys typed at once, each its own request, until the last echo — one request at a time (the pane
//! before T16) against all of them sent without waiting.
//!
//! - **paced** — the Terminal window's own road (`domain::terminal::Session`): the payload doorbell AND
//!   `caller::ReadPacing`'s reads after each answered `input`, racing; it counts which one showed each
//!   echo, which is what the pane's *Keys echo in N ms[, each read back]* line reports.
//!
//! ⭐ **`LINK_MS=<n>`: a slow link.** The manager reaches B through a proxy that holds every byte `n` ms
//! each way (a round trip of `2n`), so a phone's link can be measured here and not only on a phone
//! (`B-426`, 12-21 (g)): `make test-one PKG=entity-browser-backend BIN=terminal_echo_latency T=--ignored LINK_MS=115`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use entity_browser_backend::Backend;
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{self as host_settings, HostSettingsRecord, Setting};
use entity_handler::{ExecuteOptions, HandlerResult};
use entity_peer::transport::{Connector, WebSocketConnector};
use entity_peer::PeerConfig;
use entity_sdk::subscription::L1SubscriptionEvent;
use entity_sdk::{PeerContext, PeerContextBuilder, SubscribeOptions};
use entity_sdk_port::port::{DirectPeer, HostPeer, PayloadRing};
use entity_sdk_process::caller::{Follow, InputQueue, OutputFollower, ReadPacing, Tick};
use entity_sdk_process::records::{self, Answer, InputAnswer, InputRequest, SpawnRequest, Terminal};
use tokio::sync::mpsc;

#[path = "support/slow_link.rs"]
mod slow_link;

const KEYS: usize = 40;
/// Between keystrokes, so each echo is its own page and the shell is quiet when the next is sent.
const QUIET: Duration = Duration::from_millis(120);
const WAIT: Duration = Duration::from_secs(3);

/// One way, ms: `LINK_MS` (module doc), 0 when unset.
fn link_ms() -> u64 {
    std::env::var("LINK_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// `ws://host:port[/…]` dialed through [`slow_link`] when `LINK_MS` is set; unchanged when not.
fn through_the_link(ws_addr: &str) -> String {
    let one_way = link_ms();
    if one_way == 0 {
        return ws_addr.to_string();
    }
    let rest = ws_addr.strip_prefix("ws://").expect("a ws:// address");
    let (hostport, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let upstream: std::net::SocketAddr = hostport.parse().expect("ip:port");
    let near = slow_link::slow_link("127.0.0.1:0", upstream, Duration::from_millis(one_way));
    if path.is_empty() { format!("ws://{near}") } else { format!("ws://{near}/{path}") }
}

fn field(resp: &impl serde::Serialize, key: &str) -> String {
    serde_json::to_value(resp).expect("serializes")[key].as_str().expect(key).to_owned()
}

fn caller(seed: u8) -> PeerContext {
    let p = PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: false, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds");
    p.start_engines();
    p
}

fn on(resource: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget { targets: vec![resource.to_string()], exclude: vec![] }),
        ..Default::default()
    }
}

fn empty() -> entity_entity::Entity {
    entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null)).expect("empty params")
}

async fn get(who: &PeerContext, b: &str, path: &str) -> HandlerResult {
    who.execute(&format!("entity://{b}/system/tree"), "get", empty(), on(path)).await.expect("the dispatch lands")
}

async fn process(who: &PeerContext, b: &str, op: &str, params: entity_entity::Entity, at: Option<&str>) -> HandlerResult {
    let namespace = format!("/{b}/{}/", entity_sdk_process::PATTERN);
    who.execute(&format!("entity://{b}/{}", entity_sdk_process::PATTERN), op, params, on(at.unwrap_or(&namespace)))
        .await
        .expect("the dispatch lands")
}

async fn record_when(backend: &Backend, b: &str, ok: impl Fn(&HostSettingsRecord) -> bool) -> HostSettingsRecord {
    for _ in 0..100 {
        let r = backend
            .peer_context_for_test(b)
            .and_then(|ctx| ctx.store().get(&host_settings::record_path(b)))
            .and_then(|e| HostSettingsRecord::from_entity(&e).ok());
        if let Some(r) = r.filter(|r| ok(r)) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the host settings record never said so");
}

/// The pane's read (`domain::terminal::read_output`): the head, then every page after `holding`.
async fn read_new(who: &PeerContext, b: &str, log: &str, holding: &mut Option<u64>) -> Vec<u8> {
    let head = get(who, b, log).await;
    let head = entity_sdk_append_log::HeadView::decode(&head.result, records::TYPE_OUTPUT_HEAD).expect("a head");
    let mut bytes = Vec::new();
    if head.oldest > head.current {
        return bytes;
    }
    for n in holding.map_or(0, |h| h + 1).max(head.oldest)..=head.current {
        let page = get(who, b, &format!("{log}/{n}")).await;
        if page.status != 200 {
            continue;
        }
        let (_, items) = records::decode_output_page(&page.result).expect("a page");
        for (_, chunk) in items {
            bytes.extend(chunk);
        }
        *holding = Some(n);
    }
    bytes
}

/// Every held page from `from`, `(number, bytes)` — the read a follower falls back to.
async fn read_pages(who: &PeerContext, b: &str, log: &str, from: u64) -> Vec<(u64, Vec<u8>)> {
    let head = get(who, b, log).await;
    let head = entity_sdk_append_log::HeadView::decode(&head.result, records::TYPE_OUTPUT_HEAD).expect("a head");
    let mut pages = Vec::new();
    if head.oldest > head.current {
        return pages;
    }
    for n in from.max(head.oldest)..=head.current {
        let page = get(who, b, &format!("{log}/{n}")).await;
        if page.status == 200 {
            let (_, items) = records::decode_output_page(&page.result).expect("a page");
            pages.push((n, items.into_iter().flat_map(|(_, b)| b).collect()));
        }
    }
    pages
}

fn page_bytes(ev: &L1SubscriptionEvent) -> Option<Vec<u8>> {
    let path = ev.path.as_deref()?;
    path.rsplit('/').next()?.parse::<u64>().ok()?;
    let (_, items) = records::decode_output_page(ev.included.as_ref()?).ok()?;
    Some(items.into_iter().flat_map(|(_, b)| b).collect())
}

struct Shell {
    at: String,
    log: String,
    seq: u64,
}

async fn spawn(who: &PeerContext, b: &str, program: &str, cut: Option<(u64, u64)>, key: &str) -> Shell {
    let req = SpawnRequest {
        program: program.to_string(),
        args: vec![],
        cwd: None,
        env: Default::default(),
        terminal: Some(Terminal { cols: 80, rows: 24, term: "xterm-256color".into() }),
        cut,
        retain: None,
        idle_hangup_ms: Some(60_000),
        idempotency_key: key.into(),
    };
    let r = process(who, b, "spawn", req.to_entity().unwrap(), None).await;
    assert_eq!(r.status, 200, "spawn: {:?}", r.result);
    let answer = Answer::decode(&r.result).expect("a spawn answer");
    Shell { at: format!("/{b}/{}/{}", entity_sdk_process::PATTERN, answer.record.id), log: answer.log, seq: 0 }
}

async fn type_one(who: &PeerContext, b: &str, shell: &mut Shell, bytes: &[u8]) -> Duration {
    let t = Instant::now();
    let req = InputRequest { seq: shell.seq, bytes: Some(bytes.to_vec()), close: false };
    let r = process(who, b, "input", req.to_entity().unwrap(), Some(&shell.at)).await;
    assert_eq!(r.status, 200, "input: {:?}", r.result);
    let a = InputAnswer::decode(&r.result).expect("an input answer");
    assert!(a.accepted, "{a:?}");
    shell.seq = a.next_seq;
    t.elapsed()
}

fn summary(name: &str, mut v: Vec<Duration>) -> String {
    v.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let at = |q: f64| ms(v[((v.len() as f64 - 1.0) * q).round() as usize]);
    format!("{name:>8}  p50 {:7.1}  p95 {:7.1}  max {:7.1}  (n={})", at(0.5), at(0.95), at(1.0), v.len())
}

/// The pane's road: a doorbell with no payload, then head + pages.
async fn measure_pane(who: &PeerContext, b: &str, shell: &mut Shell) -> Vec<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Instant>();
    let _held = who
        .subscribe_at_with_options(b.to_string(), format!("{}/*", shell.log), SubscribeOptions::default(), move |_ev| {
            let _ = tx.send(Instant::now());
        })
        .await
        .expect("the doorbell");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut holding = None;
    read_new(who, b, &shell.log, &mut holding).await; // the prompt
    let (mut answer, mut ring, mut pane) = (vec![], vec![], vec![]);
    for _ in 0..KEYS {
        while rx.try_recv().is_ok() {}
        let t0 = Instant::now();
        answer.push(type_one(who, b, shell, b"x").await);
        let mut rung = None;
        let echoed = loop {
            let at = tokio::time::timeout(WAIT, rx.recv()).await.expect("no ring within 3 s").expect("open");
            rung.get_or_insert(at);
            if read_new(who, b, &shell.log, &mut holding).await.contains(&b'x') {
                break Instant::now();
            }
        };
        ring.push(rung.unwrap() - t0);
        pane.push(echoed - t0);
        tokio::time::sleep(QUIET).await;
    }
    type_one(who, b, shell, b"\x15").await; // ^U: clear the line
    vec![summary("answer", answer), summary("ring", ring), summary("pane", pane)]
}

/// The proposal's road: the page inside the notification.
async fn measure_payload(who: &PeerContext, b: &str, shell: &mut Shell) -> Vec<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    let _held = who
        .subscribe_at_with_options(b.to_string(), format!("{}/*", shell.log), SubscribeOptions::with_payload(), move |ev| {
            if let Some(bytes) = page_bytes(&ev) {
                let _ = tx.send((Instant::now(), bytes));
            }
        })
        .await
        .expect("a payload subscription");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut payload = vec![];
    for _ in 0..KEYS {
        while rx.try_recv().is_ok() {}
        let t0 = Instant::now();
        type_one(who, b, shell, b"x").await;
        let echoed = loop {
            let (at, bytes) = tokio::time::timeout(WAIT, rx.recv()).await.expect("no page within 3 s").expect("open");
            if bytes.contains(&b'x') {
                break at;
            }
        };
        payload.push(echoed - t0);
        tokio::time::sleep(QUIET).await;
    }
    type_one(who, b, shell, b"\x15").await;
    vec![summary("payload", payload)]
}

type Delivered = (Instant, Option<String>, Option<entity_entity::Entity>);

/// Wait for `want` among the follower's output: shown from a notification, or read when it says so.
async fn until_shown(
    who: &PeerContext,
    b: &str,
    follower: &mut OutputFollower,
    rx: &mut mpsc::UnboundedReceiver<Delivered>,
    want: impl Fn(&[u8]) -> bool,
    reads: &mut usize,
) -> Instant {
    let mut seen = Vec::new();
    loop {
        let (at, path, entity) = tokio::time::timeout(WAIT, rx.recv()).await.expect("nothing within 3 s").expect("open");
        match follower.event(path.as_deref(), entity.as_ref()) {
            Follow::Bytes(bytes) => seen.extend(bytes),
            Follow::Read => {
                *reads += 1;
                let log = follower.log().to_string();
                let pages = read_pages(who, b, &log, follower.next_page()).await;
                seen.extend(follower.take_pages(pages));
                if want(&seen) {
                    return Instant::now();
                }
                continue;
            }
            Follow::Ended | Follow::Nothing => continue,
        }
        if want(&seen) {
            return at;
        }
    }
}

/// The caller half, end to end, as a command line would hold it.
async fn measure_shared(who: &Arc<PeerContext>, b: &str, shell: &mut Shell) -> Vec<String> {
    let port = DirectPeer::new(who.clone());
    let (tx, mut rx) = mpsc::unbounded_channel::<Delivered>();
    let ring: PayloadRing = Box::new(move |path, entity| {
        let _ = tx.send((Instant::now(), path, entity));
    });
    let _held = port
        .subscribe_remote_payload(b, format!("{}/*", shell.log), ring, false)
        .expect("a native port subscribes with the payload")
        .await
        .expect("subscribed");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut follower = OutputFollower::new(shell.log.clone());
    let pages = read_pages(who, b, &shell.log, 0).await;
    follower.take_pages(pages);
    while rx.try_recv().is_ok() {}
    let mut queue = InputQueue::new(8, 16 * 1024);
    queue.resume_at(shell.seq);
    let (mut shared, mut reads) = (vec![], 0usize);
    for _ in 0..KEYS {
        let t0 = Instant::now();
        queue.push(b"x");
        let (seq, bytes) = queue.next_send().expect("an empty window sends at once");
        let req = InputRequest { seq, bytes: Some(bytes), close: false }.to_entity().unwrap();
        let send = process(who, b, "input", req, Some(&shell.at));
        let echo = until_shown(who, b, &mut follower, &mut rx, |s| s.contains(&b'x'), &mut reads);
        let (answer, echoed) = tokio::join!(send, echo);
        queue.answered(seq, &InputAnswer::decode(&answer.result).expect("an answer"));
        shell.seq = seq + 1;
        shared.push(echoed - t0);
        tokio::time::sleep(QUIET).await;
        while rx.try_recv().is_ok() {}
    }
    type_one(who, b, shell, b"\x15").await;
    tokio::time::sleep(QUIET).await;
    while rx.try_recv().is_ok() {}
    let pages = read_pages(who, b, &shell.log, follower.next_page()).await;
    follower.take_pages(pages);

    // A burst: 16 keys at once, each its own request, until the last one's echo.
    const BURST: &[u8] = b"abcdefghijklmnop";
    let mut burst = vec![];
    for pipelined in [false, true] {
        let t0 = Instant::now();
        let mut queue = InputQueue::new(if pipelined { 16 } else { 1 }, 1);
        queue.resume_at(shell.seq);
        for k in BURST {
            queue.push(&[*k]);
        }
        let echo = until_shown(who, b, &mut follower, &mut rx, |s| s.contains(&b'p'), &mut reads);
        let send = async {
            let mut tasks = tokio::task::JoinSet::new();
            while !queue.is_idle() {
                while let Some((seq, bytes)) = queue.next_send() {
                    let (who, b, at) = (who.clone(), b.to_string(), shell.at.clone());
                    tasks.spawn(async move {
                        let req = InputRequest { seq, bytes: Some(bytes), close: false }.to_entity().unwrap();
                        (seq, process(&who, &b, "input", req, Some(&at)).await)
                    });
                }
                let (seq, r) = tasks.join_next().await.expect("a send").expect("joined");
                queue.answered(seq, &InputAnswer::decode(&r.result).expect("an answer"));
            }
        };
        let ((), echoed) = tokio::join!(send, echo);
        shell.seq += BURST.len() as u64;
        burst.push(format!("   burst  {:>9}  {:7.1} ms to the 16th echo", if pipelined { "at once" } else { "one by one" }, (echoed - t0).as_secs_f64() * 1000.0));
        type_one(who, b, shell, b"\x15").await;
        tokio::time::sleep(QUIET).await;
        while rx.try_recv().is_ok() {}
        let pages = read_pages(who, b, &shell.log, follower.next_page()).await;
        follower.take_pages(pages);
    }
    let mut out = vec![summary("shared", shared), format!("   reads  {reads} fell back to a read")];
    out.extend(burst);
    out
}

/// ⭐ **The Terminal window's road** (`domain::terminal::Session`): the payload doorbell, and the paced
/// reads `ReadPacing` arms on each answered `input`, one read at a time (a ring during a read reads
/// once more), all racing as they do in the pane. Each echo is counted as the road that showed it.
async fn measure_paced(who: &Arc<PeerContext>, b: &str, shell: &mut Shell) -> Vec<String> {
    use std::future::Future;
    use std::pin::Pin;
    type Reading<'a> = Pin<Box<dyn Future<Output = Vec<(u64, Vec<u8>)>> + 'a>>;
    let port = DirectPeer::new(who.clone());
    let (tx, mut rx) = mpsc::unbounded_channel::<Delivered>();
    let ring: PayloadRing = Box::new(move |path, entity| {
        let _ = tx.send((Instant::now(), path, entity));
    });
    let _held = port
        .subscribe_remote_payload(b, format!("{}/*", shell.log), ring, false)
        .expect("a native port subscribes with the payload")
        .await
        .expect("subscribed");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut follower = OutputFollower::new(shell.log.clone());
    let pages = read_pages(who, b, &shell.log, 0).await;
    follower.take_pages(pages);
    while rx.try_recv().is_ok() {}
    let log = shell.log.clone();
    fn start<'a>(who: &'a PeerContext, b: &'a str, log: &'a str, from: u64) -> Reading<'a> {
        Box::pin(read_pages(who, b, log, from))
    }
    let read = |from: u64| start(who, b, &log, from);
    let mut pacing = ReadPacing::new();
    let mut timer: Option<Pin<Box<tokio::time::Sleep>>> = None;
    let mut reading: Option<Reading<'_>> = None;
    let mut rung = false;
    let arm = |timer: &mut Option<Pin<Box<tokio::time::Sleep>>>, ms: Option<u32>| {
        if let Some(ms) = ms {
            *timer = Some(Box::pin(tokio::time::sleep(Duration::from_millis(ms.into()))));
        }
    };
    let (mut pushed, mut read_back, mut reads) = (vec![], vec![], 0usize);
    for _ in 0..KEYS {
        let t0 = Instant::now();
        let req = InputRequest { seq: shell.seq, bytes: Some(b"x".to_vec()), close: false }.to_entity().unwrap();
        let mut send: Pin<Box<dyn Future<Output = HandlerResult> + '_>> =
            Box::pin(process(who, b, "input", req, Some(&shell.at)));
        let mut answered = false;
        let mut seen = Vec::new();
        let by_push = loop {
            tokio::select! {
                r = &mut send, if !answered => {
                    answered = true;
                    let a = InputAnswer::decode(&r.result).expect("an answer");
                    shell.seq = a.next_seq;
                    if let Some(ms) = pacing.typed() { arm(&mut timer, Some(ms)); }
                }
                () = async { timer.as_mut().expect("armed").await }, if timer.is_some() => {
                    timer = None;
                    if let Tick::Read { then } = pacing.tick() {
                        if reading.is_some() { rung = true; } else { reads += 1; reading = Some(read(follower.next_page())); }
                        arm(&mut timer, then);
                    }
                }
                Some((_, path, entity)) = rx.recv() => {
                    pacing.heard();
                    match follower.event(path.as_deref(), entity.as_ref()) {
                        Follow::Bytes(bytes) => {
                            seen.extend(bytes);
                            if seen.contains(&b'x') { break true; }
                        }
                        Follow::Read => {
                            if reading.is_some() { rung = true; } else { reads += 1; reading = Some(read(follower.next_page())); }
                        }
                        Follow::Ended | Follow::Nothing => {}
                    }
                }
                pages = async { reading.as_mut().expect("reading").await }, if reading.is_some() => {
                    reading = None;
                    let bytes = follower.take_pages(pages);
                    if !bytes.is_empty() {
                        let ms = pacing.took();
                        if timer.is_none() { arm(&mut timer, ms); }
                    }
                    seen.extend(bytes);
                    if seen.contains(&b'x') { break false; }
                    if std::mem::take(&mut rung) { reads += 1; reading = Some(read(follower.next_page())); }
                }
                () = tokio::time::sleep(WAIT) => panic!("no echo within 3 s"),
            }
        };
        let took = t0.elapsed();
        if by_push { pushed.push(took) } else { read_back.push(took) }
        if !answered {
            let a = InputAnswer::decode(&(&mut send).await.result).expect("an answer");
            shell.seq = a.next_seq;
            if let Some(ms) = pacing.typed() { arm(&mut timer, Some(ms)); }
        }
        drop(send);
        tokio::time::sleep(QUIET).await;
    }
    let all: Vec<Duration> = pushed.iter().chain(read_back.iter()).copied().collect();
    let mut out = vec![
        summary("paced", all),
        format!("   shown  {} by the doorbell, {} read back ({reads} reads)", pushed.len(), read_back.len()),
    ];
    if !pushed.is_empty() { out.push(summary("  pushed", pushed)); }
    if !read_back.is_empty() { out.push(summary("    read", read_back)); }
    drop(reading);
    type_one(who, b, shell, b"\x15").await;
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "a measurement: run it by name (module doc)"]
async fn a_keystroke_comes_back_and_this_is_how_long_it_takes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::env::set_var("ENTITY_DATA_DIR", tmp.path().join("peers"));
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("ENTITY_BROWSER_PEER_PORT", "0");
    std::env::set_var("ENTITY_BROWSER_LOOPBACK_ONLY", "1");
    std::env::remove_var("ENTITY_BROWSER_OPEN_GRANTS");
    std::env::remove_var("ENTITY_BROWSER_PORT_MAPPING");

    let manager = Arc::new(caller(91));
    let backend = Backend::load();
    let b = field(&backend.create_backend_peer(Some("latency".into())).expect("create"), "peer_id");
    let started = backend.start_backend_peer(b.clone(), manager.peer_id().to_string()).await.expect("start");
    manager.connect_to(&through_the_link(&field(&started, "ws_addr"))).await.expect("the manager reaches B");
    let set = manager
        .execute(
            &host_settings::handler_uri(&b),
            host_settings::SET,
            host_settings::set_params(&Setting::Terminal(true)).unwrap(),
            on(&host_settings::record_path(&b)),
        )
        .await
        .expect("the dispatch lands");
    assert_eq!(set.status, 200, "{:?}", set.result);
    let rec = record_when(&backend, &b, |r| r.shows(&Setting::Terminal(true))).await;
    let program = rec.terminal_program.clone().expect("a shell");
    manager.connect_to(&through_the_link(rec.ws_addr.as_deref().expect("an address"))).await.expect("reconnect after the restart");

    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let mut report = vec![format!(
        "[latency] {profile} build, {KEYS} keystrokes per row, ms, program {program}, link {} ms each way",
        link_ms()
    )];
    for (label, cut) in [("cut 30 ms (default)", None), ("cut 10 ms (floor)", Some((16_384, 10)))] {
        let mut shell = spawn(&manager, &b, &program, cut, label).await;
        report.push(format!("-- {label}"));
        eprintln!("-- {label}");
        for row in measure_pane(&manager, &b, &mut shell).await {
            eprintln!("{row}");
            report.push(row);
        }
        for row in measure_payload(&manager, &b, &mut shell).await {
            eprintln!("{row}");
            report.push(row);
        }
        for row in measure_shared(&manager, &b, &mut shell).await {
            eprintln!("{row}");
            report.push(row);
        }
        for row in measure_paced(&manager, &b, &mut shell).await {
            eprintln!("{row}");
            report.push(row);
        }
        // ⭐ The page holds more than the doorbell on B (B's store, 12-21 (g): the phone's session
        // held these five beside it). B delivers each subscription in order, one at a time, on one of
        // a few shared workers; measured again with them held and counted.
        let (count, heard) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Instant::now());
        let mut beside = Vec::new();
        for pattern in ["system/peer/status/*", "system/peer/session/*", "system/capability/policy/*", "app/entity-browser/host/full-access/*"] {
            let c = count.clone();
            let held = manager
                .subscribe_at_with_options(b.clone(), format!("/{b}/{pattern}"), SubscribeOptions::default(), move |_ev| {
                    c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                })
                .await;
            if let Ok(h) = held {
                beside.push(h);
            }
        }
        let held_at = format!("-- {label}, with the page's other {} subscriptions held", beside.len());
        eprintln!("{held_at}");
        report.push(held_at);
        for row in measure_paced(&manager, &b, &mut shell).await {
            eprintln!("{row}");
            report.push(row);
        }
        let n = count.load(std::sync::atomic::Ordering::Relaxed);
        let row = format!("   beside  {n} notifications in {:.1} s", heard.elapsed().as_secs_f64());
        eprintln!("{row}");
        report.push(row);
        drop(beside);
        process(&manager, &b, "signal", records::signal_params(records::SIGNAL_HANGUP).unwrap(), Some(&shell.at)).await;
    }

    // ⭐ **A peer the manager gave full access** — the phone's grant, not the window's (12-21 (g)): its
    // own shell, the pane's road, through the same link.
    let browser = Arc::new(caller(92));
    let them = browser.peer_id().to_string();
    let given = manager
        .execute(
            &host_settings::handler_uri(&b),
            access::GIVE_FULL_ACCESS,
            FullAccess { peer: them.clone(), entry: None }.to_entity().unwrap(),
            on(&access::full_access_path(&b, &them)),
        )
        .await
        .expect("the dispatch lands");
    assert_eq!(given.status, 200, "full access: {:?}", given.result);
    browser.connect_to(&through_the_link(rec.ws_addr.as_deref().expect("an address"))).await.expect("the browser reaches B");
    let mut shell = spawn(&browser, &b, &program, Some((16_384, 10)), "full access").await;
    let label = "-- full access (the phone's grant), cut 10 ms".to_string();
    eprintln!("{label}");
    report.push(label);
    for row in measure_paced(&browser, &b, &mut shell).await {
        eprintln!("{row}");
        report.push(row);
    }
    process(&browser, &b, "signal", records::signal_params(records::SIGNAL_HANGUP).unwrap(), Some(&shell.at)).await;
    eprintln!("{}", report.join("\n"));
}
