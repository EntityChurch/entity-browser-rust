//! The player's half of [`crate::domain::apps::app_hand`] — **one app hands an
//! item to the app the person picks** (entity-apps' `x-hand`, `B-250`).
//!
//! Every rule decidable without a browser is in `app_hand` and gated natively;
//! this file turns messages into calls, draws the chooser over the sender, and
//! carries the request and its answer between two windows **through the tree**:
//!
//! - **The sender's player** validates `x-hand`, names the item from its own
//!   records, lists the receivers ([`hand::choices`]), and — the person having
//!   picked — grants what goes to the receiver, mints an `out` folder, and
//!   writes the request's record ([`hand::record_path`]) addressed to a
//!   receiving window (`to_session`) or to whichever new window of that app
//!   starts next (*Open new*: an aimed `SpawnWindow`, `B-248`'s rule keeps the
//!   sender's window running).
//! - **The receiver's player** takes a request addressed to it — in its launch
//!   offer (`init['x-hand'].requests`) or, once the app said `x-hand-listen`,
//!   as `x-hand-request` — and writes the receiver's `x-hand-done` into the
//!   record. A done for a request it was never handed is dropped and counted.
//! - **The answer** is written into the record ONCE ([`HandRecord::set_answer`])
//!   and the sender's player posts it as `x-hand-result`. A sender that has
//!   gone leaves it HELD on the record.
//!
//! ⛔ **Every write to a record goes through one in-tab queue, reading the record
//! awaited first** ([`enqueue`]). Two players write the same record (the sender
//! marks it answered while the receiver ends it); a read-modify-write that
//! interleaved at an await would put back what it read and lose the other's
//! end. The sync reads that decide what to LOOK at (`poll`) may be a commit
//! behind (`B-178` step 5), so each player also guards what it has already
//! handed or posted in memory.
//!
//! ⚠ **Direct arm only**, as `x-fs`: the record is read synchronously over the
//! [`DispatchHandle`]'s tree, which the Worker proxy does not have — so on
//! `?worker=1` the host offers no `x-hand` (*absent*) and an app falls back.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use serde_json::{json, Value as Json};
use wasm_bindgen::{JsCast, JsValue};

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::apps::app_fs::{self, Kind, Mode, Reason};
use crate::domain::apps::app_hand::{self as hand, why, Choice, Described, HandApp, HandRecord, Item, Live, OutFolder, RawItem, State, WithRec};
use crate::i18n::t;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::util;

/// The chooser's classes, scoped to the overlay.
const CHOOSER_CSS: &str = "\
.gm-hand{position:absolute;inset:0;z-index:6;display:flex;align-items:center;justify-content:center;\
padding:16px;background:var(--overlay, rgba(0,0,0,.55));}\
.gm-hand[hidden]{display:none;}\
.gm-hand-card{display:flex;flex-direction:column;gap:8px;width:min(520px,100%);max-height:100%;overflow:auto;\
padding:14px;border:1px solid var(--border, #2a2a3e);border-radius:10px;\
background:var(--surface, #15151a);color:var(--text, #e2e2ea);}\
.gm-hand-title{font-weight:600;font-size:15px;overflow-wrap:anywhere;}\
.gm-hand-why{font-size:12px;color:var(--text-muted, #9a9ab0);overflow-wrap:anywhere;}\
.gm-hand-list{display:flex;flex-direction:column;gap:6px;}\
.gm-hand-row{display:flex;flex-wrap:wrap;gap:6px;}\
.gm-hand-row>button{flex:1 1 auto;text-align:start;}\
.gm-hand-foot{display:flex;justify-content:flex-end;}";

/// An answer kept off the wire, and its bytes (`take`).
type Taken = Vec<(String, Vec<u8>)>;

/// The one thing a record-writing job needs.
#[derive(Clone)]
struct Io {
    me: String,
    writer: DispatchHandle,
    dispatch: DispatchHandle,
}

/// One installed app the hand can reach, and how to open a new window of it.
#[derive(Clone)]
struct Installed {
    app: HandApp,
    launch: crate::base::entity_ref::EntityRef,
}

/// One app the launcher lists, whose release may or may not be held here yet.
struct Candidate {
    key: String,
    name: String,
    rref: crate::domain::apps::foreign::ReleaseRef,
    /// Where its release is fetched from; `None` for one minted here.
    origin: Option<String>,
}

/// How long `init` waits for the launcher's missing releases. Past it the app
/// starts with what is held, and a later hand still sees what has landed.
const SETTLE_MS: i32 = 4000;

/// A live player with a hand session, in this tab.
#[derive(Clone)]
struct LiveSession {
    app_key: String,
    window: u64,
    listening: bool,
}

thread_local! {
    /// The hand sessions mounted in this tab. DOM-layer liveness, not state
    /// (`app_fs`'s `RUNNING`, one more column): it answers *is this frame
    /// still here, and does it listen* — for the chooser's target rule and for
    /// "is the sender alive to hear the answer". Never a channel.
    static LIVE: RefCell<BTreeMap<String, LiveSession>> = const { RefCell::new(BTreeMap::new()) };
    /// *Open new* requests already taken by a starting window in this tab, so
    /// two windows of one app starting together never both take one.
    static CLAIMED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// Every refusal and every drop, by reason (their `counts`).
    static COUNTS: RefCell<hand::Counts> = RefCell::new(hand::Counts::default());
    /// The record writes, one at a time.
    static JOBS: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
    static DRAINING: Cell<bool> = const { Cell::new(false) };
}

type Job = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()>>>>;

/// ⛔ **One record write at a time, in this tab** — see the module doc.
fn enqueue(job: Job) {
    JOBS.with(|j| j.borrow_mut().push_back(job));
    if DRAINING.with(|d| d.replace(true)) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        loop {
            let next = JOBS.with(|j| j.borrow_mut().pop_front());
            let Some(job) = next else { break };
            job().await;
        }
        DRAINING.with(|d| d.set(false));
    });
}

fn is_live(session: &str) -> bool {
    LIVE.with(|l| l.borrow().contains_key(session))
}

fn now() -> u64 {
    js_sys::Date::now() as u64
}

impl Io {
    async fn load(&self, request: &str) -> Option<HandRecord> {
        match self.writer.load_at(&hand::record_path(&self.me, request)).await {
            Ok(Some(e)) => HandRecord::from_entity(&e).ok(),
            _ => None,
        }
    }

    async fn store(&self, rec: &HandRecord) {
        let entity = match rec.to_entity() {
            Ok(e) => e,
            Err(why) => return tracing::warn!(request = %rec.request, %why, "app hand: the record did not encode"),
        };
        if let Err(why) = self.dispatch.put(hand::record_path(&self.me, &rec.request), entity).await {
            tracing::warn!(request = %rec.request, %why, "app hand: the record was not kept");
        }
    }

    /// Every record bound now (a synchronous read; may be a commit behind).
    fn records(&self) -> Vec<HandRecord> {
        let prefix = hand::records_prefix(&self.me);
        crate::domain::apps::workspace::WorkStore::list(&self.writer, &prefix)
            .into_iter()
            .filter_map(|p| crate::domain::apps::workspace::WorkStore::get(&self.writer, &p))
            .filter_map(|e| HandRecord::from_entity(&e).ok())
            .collect()
    }

    /// Put a grant where the app's host reads it, awaited — the handle is
    /// handed over only once it resolves (`B-182`).
    async fn keep_grant(&self, path: String, g: &app_fs::Grant) -> Result<(), String> {
        self.dispatch.put(path, g.to_entity()?).await.map_err(String::from)
    }

    /// The output folder settled when nobody takes its bytes: gone if nothing
    /// was written (and the receiver's grant with it), kept otherwise — and
    /// then, for `sender`, its own read grant on it (`{out}` for the answer).
    async fn settle_keep(&self, out: &OutFolder, receiver: Option<&str>, sender: Option<&str>) -> Option<Json> {
        let files = hand::out_files(&self.writer, &self.me, &out.folder, &out.path);
        if files.is_empty() {
            self.remove_out(out, receiver).await;
            return None;
        }
        let sender = sender?;
        let d = out_described(out);
        let (path, g) = hand::receiver_grant(&self.writer, &self.me, sender, &d, Mode::Read, now());
        self.keep_grant(path, &g).await.ok()?;
        Some(json!({ "out": { "handle": g.handle, "name": out.name, "kind": "folder", "mode": "read" } }))
    }

    /// Each output file's size, for `take`'s limit. A bundle file's comes from
    /// its blob's manifest (`size_of`); one that cannot be read counts as over
    /// the limit, so the folder is kept rather than read into memory.
    async fn sizes_of(&self, folder: &str, files: &[(String, crate::domain::files::person_files::FileRecord)]) -> Vec<u64> {
        let mut sizes = Vec::with_capacity(files.len());
        for (_, record) in files {
            sizes.push(crate::domain::files::person_files::size_of(&self.dispatch, folder, record).await.unwrap_or(u64::MAX));
        }
        sizes
    }

    async fn remove_out(&self, out: &OutFolder, receiver: Option<&str>) {
        if let Some(r) = receiver {
            let _ = self.dispatch.remove(app_fs::grant_path(&self.me, r, &out.handle)).await;
        }
        match app_fs::remove_entry(&self.writer, &self.me, &out.folder, &out.path) {
            Ok(change) => {
                if let Err(r) = app_fs::apply(&self.writer, change).await {
                    tracing::info!(reason = r.code(), "app hand: an empty output folder was not removed");
                }
            }
            Err(r) => tracing::info!(reason = r.code(), "app hand: no output folder to remove"),
        }
    }

    /// Ended records past [`hand::RECORDS_KEPT`] go, oldest first.
    async fn prune(&self) {
        let all: Vec<(String, u64, bool)> =
            self.records().into_iter().map(|r| (hand::record_path(&self.me, &r.request), r.created, r.state.ended() && (r.answered || r.answer.is_none() || !is_live(&r.from_session)))).collect();
        for path in hand::prune(&all, hand::RECORDS_KEPT) {
            let _ = self.dispatch.remove(path).await;
        }
    }
}

fn out_described(out: &OutFolder) -> Described {
    Described { folder: out.folder.clone(), path: out.path.clone(), name: out.name.clone(), kind: Kind::Folder, media: hand::FOLDER_MEDIA.into(), size: 0, version: None }
}

/// A validated `x-hand`, waiting for its turn at the chooser.
struct Give {
    id: String,
    verb: String,
    item: Item,
    item_text: Option<String>,
    item_bytes: Option<Vec<u8>>,
    with: Vec<(String, Item, Option<String>, Option<Vec<u8>>)>,
    args: serde_json::Map<String, Json>,
    want_result: bool,
    take: bool,
}

/// The chooser that is up: the request, and what the person picks from.
struct Asking {
    rec: HandRecord,
    give: Give,
    described: Option<Described>,
    with_described: BTreeMap<String, Described>,
    choices: Vec<Choice>,
    mem_key: String,
}

struct ChooserUi {
    overlay: web_sys::Element,
    title: web_sys::Element,
    why: web_sys::Element,
    list: web_sys::Element,
    cancel: web_sys::Element,
}

pub struct HandHost {
    io: Io,
    /// This app, as its release declares it.
    me: HandApp,
    session: String,
    window: u64,
    mounted_at: u64,
    frame: web_sys::HtmlIFrameElement,
    /// The launcher's apps, resolved at mount; [`installed`] reads which are
    /// held at each use.
    candidates: Vec<Candidate>,
    /// Release fetches still out ([`Self::fetch_missing`]).
    fetching: Cell<usize>,
    /// What runs once they are in, or [`SETTLE_MS`] passes: the held `init`.
    on_settled: RefCell<Option<Box<dyn FnOnce()>>>,
    actions: crate::base::inbox::Inbox<crate::shell::action::Action>,
    repaint: crate::base::ids::RepaintFn,
    ui: ChooserUi,
    asking: RefCell<Option<Asking>>,
    waiting: RefCell<VecDeque<Give>>,
    /// The records' subscription — what `poll` is told from.
    watch: crate::adapters::entity::window_watch::WindowWatch,
    inbox: RefCell<hand::Inbox<JsValue>>,
    /// Requests this frame was handed (as receiver).
    taken: RefCell<BTreeSet<String>>,
    /// Answers posted to this frame (as sender).
    posted: RefCell<BTreeSet<String>>,
    offered: Cell<bool>,
    closed: Cell<bool>,
    last_sweep: Cell<u64>,
}

impl HandHost {
    /// `None` when this arm cannot host the hand (Worker), or the app declares
    /// neither half — the app is then told nothing (*absent*).
    pub fn mount(
        ctx: &util::DomCtx,
        peers: &crate::adapters::entity::peers::Peers,
        me: &str,
        app: HandApp,
        frame: &web_sys::HtmlIFrameElement,
        stage: &web_sys::Element,
    ) -> Option<Rc<Self>> {
        if !app.declares_any() {
            return None;
        }
        let writer = peers.dispatch_handle(me)?;
        if !matches!(writer, DispatchHandle::Direct(_)) {
            tracing::info!(app = %app.key, "app hand: worker arm — not offered");
            return None;
        }
        let dispatch = peers.dispatch_handle(me)?;
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        peers.watch_prefix(&mut watch, me, hand::records_prefix(me));
        let session = format!("s{}", crate::domain::files::person_files::mint_folder_id());
        let host = Rc::new(Self {
            io: Io { me: me.to_string(), writer, dispatch },
            me: app,
            session: session.clone(),
            window: ctx.window_id,
            mounted_at: now(),
            frame: frame.clone(),
            candidates: candidates(peers, me),
            fetching: Cell::new(0),
            on_settled: RefCell::new(None),
            actions: ctx.actions.clone(),
            repaint: ctx.repaint.clone(),
            ui: build_chooser(stage),
            asking: RefCell::new(None),
            waiting: RefCell::new(VecDeque::new()),
            watch,
            inbox: RefCell::new(hand::Inbox::default()),
            taken: RefCell::new(BTreeSet::new()),
            posted: RefCell::new(BTreeSet::new()),
            offered: Cell::new(false),
            closed: Cell::new(false),
            last_sweep: Cell::new(0),
        });
        LIVE.with(|l| l.borrow_mut().insert(session, LiveSession { app_key: host.me.key.clone(), window: host.window, listening: false }));
        host.wire(ctx);
        host.fetch_missing();
        tracing::info!(
            app = %host.me.key, listed = host.candidates.len(), held = host.installed().len(), fetching = host.fetching.get(),
            "app hand: mounted"
        );
        Some(host)
    }

    fn installed(&self) -> Vec<Installed> {
        installed(&self.io.writer, &self.candidates)
    }

    fn apps(&self) -> Vec<HandApp> {
        self.installed().into_iter().map(|i| i.app).collect()
    }

    /// ⭐ **Bring in every listed release this device does not hold** (`B-269`).
    /// Without it an app the person had not opened yet was not counted, so a
    /// sender's `hands[].to` came back empty — *"No app here runs a recipe"* —
    /// until the receiver had been opened once and the sender restarted.
    fn fetch_missing(self: &Rc<Self>) {
        let held: BTreeSet<String> = self.installed().into_iter().map(|i| i.app.key).collect();
        for c in &self.candidates {
            if held.contains(&c.key) {
                continue;
            }
            let Some(origin) = c.origin.clone() else {
                tracing::info!(app = %c.key, "app hand: not counted — its release is not here and it names no site to fetch it from");
                continue;
            };
            self.fetching.set(self.fetching.get() + 1);
            let (writer, rref, window, key) = (self.io.writer.clone(), c.rref.clone(), self.window, c.key.clone());
            let host = Rc::downgrade(self);
            wasm_bindgen_futures::spawn_local(async move {
                let ok = crate::shell::views::games::fetch_release(&writer, &origin, &rref, Some(window)).await;
                if !ok {
                    tracing::warn!(app = %key, "app hand: not counted — its release could not be fetched");
                }
                let Some(host) = host.upgrade() else { return };
                host.fetching.set(host.fetching.get().saturating_sub(1));
                if host.fetching.get() == 0 {
                    host.settle();
                }
            });
        }
    }

    /// Run `f` once the missing releases are in — now, when none are out —
    /// or after [`SETTLE_MS`], whichever is first. The player holds `init`
    /// here, because an app reads `hands[].to` once, from `init`.
    pub fn when_settled(self: &Rc<Self>, f: Box<dyn FnOnce()>) {
        if self.fetching.get() == 0 {
            return f();
        }
        *self.on_settled.borrow_mut() = Some(f);
        let host = Rc::downgrade(self);
        wasm_bindgen_futures::spawn_local(async move {
            crate::shell::dom::programs::sleep_ms(SETTLE_MS).await;
            if let Some(host) = host.upgrade() {
                if host.on_settled.borrow().is_some() {
                    tracing::warn!(app = %host.me.key, fetching = host.fetching.get(), "app hand: init sent before every release was in");
                }
                host.settle();
            }
        });
    }

    fn settle(&self) {
        let f = self.on_settled.borrow_mut().take();
        if let Some(f) = f {
            f();
        }
    }

    // ── the offer (init) ────────────────────────────────────────────────────

    /// `init['x-hand']`: `give` = it declared `x-hands`; `hands` = who here
    /// takes each declared row; `requests` = what waits for this frame,
    /// handed over by this init.
    pub fn offer(self: &Rc<Self>) -> JsValue {
        self.offered.set(true);
        let takers = hand::takers_of(&self.apps(), &self.me);
        let mut offer = json!({ "v": 1, "give": !takers.is_empty() });
        if !takers.is_empty() {
            offer["hands"] = Json::Array(
                takers.iter().map(|r| json!({ "verb": r.verb, "ext": r.ext, "media": r.media, "to": r.to })).collect(),
            );
        }
        let o = to_js(&offer);
        let requests = js_sys::Array::new();
        for rec in self.io.records() {
            if self.mine_to_take(&rec) {
                requests.push(&self.take(rec, true));
            }
        }
        set(&o, "requests", &requests);
        o
    }

    /// A request this frame should take: one handed to it, or — for a frame
    /// that started after it was made — an *Open new* nobody took yet.
    fn mine_to_take(&self, rec: &HandRecord) -> bool {
        if rec.to.as_deref() != Some(self.me.key.as_str()) || self.taken.borrow().contains(&rec.request) {
            return false;
        }
        match rec.state {
            State::Delivered => rec.to_session.as_deref() == Some(self.session.as_str()),
            // Only a window that started after the request, only while its
            // sender is here to hear the answer, and only within the deadline:
            // a request left over from before a reload is not handed to
            // whatever window of that app opens next.
            State::Opening => {
                let since = rec.delivered.unwrap_or(rec.created);
                rec.to_session.is_none()
                    && self.mounted_at + 1_000 >= since
                    && now() <= since + hand::OPENING_DEADLINE_MS
                    && is_live(&rec.from_session)
                    && !CLAIMED.with(|c| c.borrow().contains(&rec.request))
            }
            _ => false,
        }
    }

    /// Take `rec` for this frame: claim it in the record, answer a sender that
    /// asked for no result, and return the request as it crosses. `in_init`:
    /// it rides in the offer; else it goes through the queue.
    fn take(self: &Rc<Self>, rec: HandRecord, in_init: bool) -> JsValue {
        self.taken.borrow_mut().insert(rec.request.clone());
        CLAIMED.with(|c| c.borrow_mut().insert(rec.request.clone()));
        let payload = request_js(&rec);
        let (io, session, request) = (self.io.clone(), self.session.clone(), rec.request.clone());
        enqueue(Box::new(move || {
            Box::pin(async move {
                let Some(mut r) = io.load(&request).await else { return };
                if r.state.ended() {
                    return;
                }
                if r.to_session.is_none() {
                    r.to_session = Some(session);
                    r.state = State::Delivered;
                    r.delivered = Some(now());
                }
                if !r.want_result {
                    let a = r.delivered_answer();
                    r.set_answer(a);
                }
                io.store(&r).await;
            })
        }));
        let _ = self.frame.set_attribute("data-app-hand-requests", &bump(&self.frame, "data-app-hand-requests"));
        tracing::info!(app = %self.me.key, request = %rec.request, from = %rec.from, "app hand: request handed over");
        if !in_init {
            if let Some(p) = self.inbox.borrow_mut().arrive(payload.clone()) {
                self.post_typed(hand::MSG_REQUEST, &p, &transfer_of(&p));
            }
        }
        payload
    }

    // ── messages ────────────────────────────────────────────────────────────

    pub fn handles(mtype: &str) -> bool {
        matches!(mtype, hand::MSG_GIVE | hand::MSG_LISTEN | hand::MSG_DONE)
    }

    pub fn handle(self: &Rc<Self>, mtype: &str, data: &JsValue) {
        match mtype {
            hand::MSG_GIVE => self.on_give(data),
            hand::MSG_LISTEN => self.on_listen(),
            hand::MSG_DONE => self.on_done(data),
            _ => {}
        }
    }

    fn on_listen(self: &Rc<Self>) {
        LIVE.with(|l| {
            if let Some(s) = l.borrow_mut().get_mut(&self.session) {
                s.listening = true;
            }
        });
        let held = self.inbox.borrow_mut().listen();
        for p in held {
            self.post_typed(hand::MSG_REQUEST, &p, &transfer_of(&p));
        }
    }

    fn refuse_now(&self, id: &str, reason: &'static str, detail: &str) {
        COUNTS.with(|c| c.borrow_mut().refuse(reason));
        self.post_result(id, &HandRecord::refused(reason, detail, None), None);
    }

    fn on_give(self: &Rc<Self>, data: &JsValue) {
        let Some(id) = field(data, "id").and_then(|v| v.as_string()).filter(|s| !s.is_empty()) else {
            // No id: nothing could correlate an answer (their broker counts it and says nothing).
            COUNTS.with(|c| c.borrow_mut().refuse(why::BAD_REQUEST));
            return;
        };
        let Some(verb) = field(data, "verb").and_then(|v| v.as_string()).filter(|v| hand::valid_verb(v)) else {
            return self.refuse_now(&id, why::BAD_REQUEST, "no verb"); // i18n-ignore — a refusal detail for the app's log, as the reference host words it
        };
        let raw = field(data, "item").map(|v| raw_item(&v)).unwrap_or_default();
        let item = match hand::check_item(&raw) {
            Ok(i) => i,
            Err(r) => {
                let detail = if r == why::TOO_LARGE { format!("an inline item is at most {} bytes", hand::ITEM_MAX) } else { "the item is a file this app holds, or { name, text }".into() }; // i18n-ignore — refusal details for the app's log
                return self.refuse_now(&id, r, &detail);
            }
        };
        let item_v = field(data, "item").unwrap_or(JsValue::UNDEFINED);
        let with_v = field(data, "with").filter(|v| !v.is_null());
        let with_entries: Option<Vec<(String, RawItem, JsValue)>> = with_v.as_ref().filter(|v| v.is_object() && !js_sys::Array::is_array(v)).map(|v| {
            js_sys::Object::keys(v.unchecked_ref::<js_sys::Object>())
                .iter()
                .filter_map(|k| k.as_string())
                .map(|k| {
                    let it = field(v, &k).unwrap_or(JsValue::UNDEFINED);
                    (k, raw_item(&it), it)
                })
                .collect()
        });
        let checked = match (&with_v, &with_entries) {
            (None, _) => hand::check_with(None, true),
            (Some(_), None) => hand::check_with(None, false),
            (Some(_), Some(e)) => hand::check_with(Some(&e.iter().map(|(k, r, _)| (k.clone(), r.clone())).collect::<Vec<_>>()), true),
        };
        let with = match checked {
            Ok(w) => w,
            Err(r) => return self.refuse_now(&id, r.reason, &r.detail),
        };
        let args = match hand::check_args(field(data, "args").and_then(|v| from_js(&v)).as_ref()) {
            Ok(a) => a,
            Err(r) => return self.refuse_now(&id, r.reason, &r.detail),
        };
        let inline_of = |it: &Item, v: &JsValue| match it {
            Item::Inline { text: true, .. } => (field(v, "text").and_then(|x| x.as_string()), None),
            Item::Inline { text: false, .. } => (None, field(v, "bytes").and_then(|b| b.dyn_into::<js_sys::ArrayBuffer>().ok()).map(|b| js_sys::Uint8Array::new(&b).to_vec())),
            Item::At(_) => (None, None),
        };
        let (item_text, item_bytes) = inline_of(&item, &item_v);
        let with = with
            .into_iter()
            .map(|(k, it)| {
                let v = with_entries.as_ref().and_then(|e| e.iter().find(|(n, _, _)| *n == k).map(|(_, _, v)| v.clone())).unwrap_or(JsValue::UNDEFINED);
                let (t, b) = inline_of(&it, &v);
                (k, it, t, b)
            })
            .collect();
        let want_result = field(data, "want_result").and_then(|v| v.as_bool()) == Some(true);
        let take = field(data, "take").and_then(|v| v.as_bool()) == Some(true);
        let give = Give { id, verb, item, item_text, item_bytes, with, args, want_result, take };
        // One question at a time: a second hand waits for the first.
        if self.asking.borrow().is_some() {
            self.waiting.borrow_mut().push_back(give);
            return;
        }
        self.process(give);
    }

    /// The sender's end of a request it refuses or cancels itself: the answer
    /// is posted now (the sender is here), and the record kept.
    fn end_here(self: &Rc<Self>, mut rec: HandRecord, state: State, by: &str, reason: &'static str, detail: String, answer: bool) {
        rec.end(state, by, Some(reason), Some(detail.clone()), None, now());
        if state != State::Cancelled || by != "closed" {
            COUNTS.with(|c| c.borrow_mut().refuse(reason));
        }
        if answer {
            let a = HandRecord::refused(reason, &detail, rec.to_name.as_deref());
            rec.set_answer(a.clone());
            rec.answered = true;
            self.posted.borrow_mut().insert(rec.request.clone());
            self.post_result(&rec.sender_id, &a, None);
        }
        let io = self.io.clone();
        enqueue(Box::new(move || {
            Box::pin(async move {
                io.store(&rec).await;
                io.prune().await;
            })
        }));
    }

    fn process(self: &Rc<Self>, give: Give) {
        let rec = HandRecord::new(hand::mint_request(), &self.me.key, &self.me.name, &self.session, &give.id, &give.verb, Json::Object(give.args.clone()), &give.item, give.want_result, give.take, now());
        COUNTS.with(|c| c.borrow_mut().given += 1);
        let mut rec = rec;
        // What goes with it is named by the HOST: a file by the host's record,
        // never the sender's word; one the sender does not hold refuses it all.
        let mut with_described = BTreeMap::new();
        for (k, it, _, _) in &give.with {
            match it {
                Item::At(at) => match hand::describe(&self.io.writer, &self.io.me, &self.me.key, at, false) {
                    Ok(d) => {
                        rec.with.push(WithRec { as_name: k.clone(), name: d.name.clone(), kind: "file".into() });
                        with_described.insert(k.clone(), d);
                    }
                    Err(_) => {
                        let detail = format!("\u{201c}{k}\u{201d} is not a file this app holds"); // i18n-ignore — a refusal detail for the app's log
                        return self.end_here(rec, State::Failed, "host", why::NOT_GRANTED, detail, true);
                    }
                },
                Item::Inline { name, .. } => rec.with.push(WithRec { as_name: k.clone(), name: name.clone(), kind: "inline".into() }),
            }
        }
        // A file — or a FOLDER — the sender holds: what it is comes from the HOST.
        let (name, media, described) = match &give.item {
            Item::At(at) => match hand::describe(&self.io.writer, &self.io.me, &self.me.key, at, true) {
                Ok(d) => (d.name.clone(), d.media.clone(), Some(d)),
                Err(r) => {
                    let why = if r == Reason::NotGranted { why::NOT_GRANTED } else { why::BAD_REQUEST };
                    return self.end_here(rec, State::Failed, "host", why, "that is not a file or folder this app holds".into(), true); // i18n-ignore — a refusal detail
                }
            },
            Item::Inline { name, media, .. } => (name.clone(), media.clone(), None),
        };
        rec.item_name = Some(name.clone());
        if described.as_ref().is_some_and(|d| d.kind == Kind::Folder) {
            rec.item_kind = "folder".into();
        }
        // ⭐ A HAND THE SENDER DID NOT DECLARE IS REFUSED.
        if !hand::declares(&self.me, &give.verb, &name, &media) {
            let detail = format!("{} does not declare handing \u{201c}{name}\u{201d} to {} (its manifest\u{2019}s x-hands)", self.me.name, give.verb); // i18n-ignore — a refusal detail
            return self.end_here(rec, State::Failed, "host", why::UNDECLARED, detail, true);
        }
        // Never the sender itself; and a file goes only to an app that takes
        // the person's files (ours: their broker refused it at the grant).
        let needs_files = described.is_some() || give.with.iter().any(|(_, it, _, _)| matches!(it, Item::At(_)));
        let apps = self.apps();
        let found: Vec<(String, String)> = hand::handlers_for(&apps, &give.verb, &name, &media)
            .into_iter()
            .filter(|(a, _)| a.key != self.me.key && (!needs_files || a.takes_files))
            .map(|(a, _)| (a.key.clone(), a.name.clone()))
            .collect();
        if found.is_empty() {
            let detail = format!("no app here takes \u{201c}{name}\u{201d} to {}", give.verb); // i18n-ignore — a refusal detail
            return self.end_here(rec, State::NoApp, "host", why::NO_APP, detail, true);
        }
        let rows = hand::handlers_for(&apps, &give.verb, &name, &media);
        let mem_key = hand::memory_key(&give.verb, &hand::kind_of(&rows, &name, &media));
        let remembered = crate::domain::apps::workspace::WorkStore::get(&self.io.writer, &hand::remembered_path(&self.io.me))
            .map(|e| hand::remembered_from_entity(&e))
            .unwrap_or_default()
            .get(&mem_key)
            .cloned();
        let live: Vec<Live> = LIVE.with(|l| {
            l.borrow()
                .iter()
                .filter(|(s, v)| v.listening && **s != self.session)
                .map(|(s, v)| Live { session: s.clone(), app_key: v.app_key.clone(), window: v.window })
                .collect()
        });
        let choices = hand::choices(&found, remembered.as_deref(), &live);
        let with_names: Vec<String> = rec.with.iter().map(|w| w.name.clone()).collect();
        self.show_chooser(&give.verb, &name, &with_names, &choices);
        *self.asking.borrow_mut() = Some(Asking { rec, give, described, with_described, choices, mem_key });
    }

    // ── the chooser ─────────────────────────────────────────────────────────

    fn show_chooser(&self, verb: &str, name: &str, with: &[String], choices: &[Choice]) {
        let from = self.me.name.as_str();
        let title = match verb {
            "open" => t("hand.title_open", &[("from", from), ("name", name)]),
            "run" => t("hand.title_run", &[("from", from), ("name", name)]),
            _ => t("hand.title_verb", &[("from", from), ("name", name), ("verb", verb)]),
        };
        util::set_text(&self.ui.title, &title);
        let why_line = if with.is_empty() {
            t("hand.why", &[("from", from)])
        } else {
            let mut list: Vec<String> = with.iter().take(6).map(|w| format!("\u{201c}{w}\u{201d}")).collect(); // i18n-ignore — quotes around file names
            if with.len() > 6 {
                list.push("\u{2026}".into());
            }
            t("hand.why_with", &[("from", from), ("with", &list.join(", "))]) // i18n-ignore — a list separator
        };
        util::set_text(&self.ui.why, &why_line);
        util::clear_children(&self.ui.list);
        let mut i = 0;
        while i < choices.len() {
            let key = choices[i].key.clone();
            let row = util::create_element_with_class("div", "gm-hand-row"); // i18n-ignore — CSS class name
            let windows = choices.iter().filter(|c| c.key == key && c.session.is_some()).count();
            let mut n = 0;
            while i < choices.len() && choices[i].key == key {
                let c = &choices[i];
                let label = match (&c.session, windows) {
                    (Some(_), 1) => t("hand.in_window", &[("app", &c.name)]),
                    (Some(_), _) => {
                        n += 1;
                        t("hand.in_window_n", &[("app", &c.name), ("n", &n.to_string())])
                    }
                    (None, 0) if c.remembered => t("hand.default", &[("app", &c.name)]),
                    (None, 0) => c.name.clone(),
                    (None, _) => t("hand.open_new", &[]),
                };
                let kind = if i == 0 { ButtonKind::Primary } else { ButtonKind::Secondary };
                let b = components::button_el(&label, kind);
                util::set_attr(&b, "data-field", "app-hand-choice");
                util::set_attr(&b, "data-hand-choice", &i.to_string());
                util::set_attr(&b, "data-app-key", &c.key);
                util::set_attr(&b, "data-target", if c.session.is_some() { "window" } else { "new" });
                if c.session.is_none() && windows > 0 {
                    util::set_attr(&b, "title", &t("hand.open_new_title", &[("app", &c.name)]));
                }
                util::append(&row, &b);
                i += 1;
            }
            util::append(&self.ui.list, &row);
        }
        let _ = self.ui.overlay.remove_attribute("hidden");
        let _ = self.frame.set_attribute("data-app-hand-choosing", "1");
        if let Some(first) = self.ui.list.query_selector("button").ok().flatten().and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok()) {
            util::focus_in_place(&first);
        }
    }

    fn hide_chooser(&self) {
        let _ = self.ui.overlay.set_attribute("hidden", "");
        let _ = self.frame.remove_attribute("data-app-hand-choosing");
        util::clear_children(&self.ui.list);
    }

    /// The next hand that waited for the chooser — and the one after it, when
    /// a hand is refused before anyone is asked.
    fn next_waiting(self: &Rc<Self>) {
        while self.asking.borrow().is_none() {
            let next = self.waiting.borrow_mut().pop_front();
            let Some(g) = next else { break };
            self.process(g);
        }
    }

    fn on_cancel(self: &Rc<Self>) {
        let Some(a) = self.asking.borrow_mut().take() else { return };
        self.hide_chooser();
        self.end_here(a.rec, State::Cancelled, "person", why::CANCELLED, "the person chose no app".into(), true); // i18n-ignore — a refusal detail
        self.next_waiting();
    }

    fn on_choice(self: &Rc<Self>, index: usize) {
        let Some(a) = self.asking.borrow_mut().take() else { return };
        self.hide_chooser();
        let Some(choice) = a.choices.get(index).cloned() else {
            self.asking.borrow_mut().replace(a);
            return;
        };
        // Choosing one makes it the default for this verb and kind.
        let (writer, path, key, value) = (self.io.writer.clone(), hand::remembered_path(&self.io.me), a.mem_key.clone(), choice.key.clone());
        wasm_bindgen_futures::spawn_local(async move {
            crate::adapters::entity::peers::rewrite_awaited(writer, path, move |now| {
                let mut map = now.map(hand::remembered_from_entity).unwrap_or_default();
                map.insert(key.clone(), value.clone());
                hand::remembered_entity(&map).ok()
            })
            .await;
        });
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            host.deliver(a, choice).await;
            host.next_waiting();
        });
    }

    /// The person chose: grant, mint `out`, and address the record — to the
    /// window they picked, or to a new one we open now.
    async fn deliver(self: &Rc<Self>, a: Asking, choice: Choice) {
        let Asking { mut rec, give, described, with_described, .. } = a;
        if self.closed.get() {
            // The sender closed while the person was choosing: nothing is
            // handed on its behalf (it cannot hear the answer).
            rec.end(State::Cancelled, "closed", Some(why::CLOSED), None, None, now());
            return self.io.store(&rec).await;
        }
        let Some(target) = self.installed().into_iter().find(|i| i.app.key == choice.key) else { return };
        rec.to = Some(target.app.key.clone());
        rec.to_name = Some(target.app.name.clone());
        let name = rec.item_name.clone().unwrap_or_default();
        let media = described.as_ref().map(|d| d.media.clone()).or(match &give.item {
            Item::Inline { media, .. } => Some(media.clone()),
            Item::At(_) => None,
        });
        let Some(row) = target.app.rows().into_iter().find(|r| r.verb == give.verb && (hand::ext_match(&name, &r.ext) || hand::media_match(media.as_deref().unwrap_or(""), &r.media))) else {
            return self.end_here(rec, State::NoApp, "host", why::NO_APP, "no row of the chosen app takes it".into(), true); // i18n-ignore
        };
        if let Err(bad) = hand::args_fit(&row, &give.args) {
            let detail = format!("{} takes {bad}", target.app.name); // i18n-ignore — a refusal detail
            return self.end_here(rec, State::Failed, "host", why::BAD_REQUEST, detail, true);
        }
        match self.grant(&mut rec, &give, described.as_ref(), &with_described, &target, &row).await {
            Ok(()) => {}
            Err((reason, detail)) => return self.end_here(rec, State::Failed, "host", reason, detail, true),
        }
        let live_target = choice.session.filter(|s| is_live(s));
        rec.delivered = Some(now());
        match live_target {
            Some(s) => {
                rec.to_session = Some(s);
                rec.state = State::Delivered;
                self.io.store(&rec).await;
            }
            None => {
                rec.state = State::Opening;
                // Kept BEFORE the window opens, so the new window's init reads it.
                self.io.store(&rec).await;
                self.actions.push(crate::shell::action::Action::SpawnWindow {
                    type_name: crate::shell::views::games::TYPE_NAME,
                    peer_id: None,
                    target: Some(target.launch.clone()),
                });
                (self.repaint)();
            }
        }
        tracing::info!(app = %self.me.key, to = %target.app.key, request = %rec.request, verb = %rec.verb, "app hand: handed on");
    }

    /// The receiver's own grants on what the sender held, the inline copies,
    /// and the `out` folder: the request's payload, on the record.
    async fn grant(
        &self,
        rec: &mut HandRecord,
        give: &Give,
        described: Option<&Described>,
        with_described: &BTreeMap<String, Described>,
        target: &Installed,
        row: &hand::Row,
    ) -> Result<(), (&'static str, String)> {
        let to = target.app.key.as_str();
        let no_files = || (why::UNAVAILABLE, format!("{} does not take files from {}", target.app.name, t("files.place_hub", &[]))); // i18n-ignore — a refusal detail
        let unavailable = |w: String| (why::UNAVAILABLE, w);
        let item = match (described, &give.item) {
            (Some(d), _) => {
                if !target.app.takes_files {
                    return Err(no_files());
                }
                let (path, g) = hand::receiver_grant(&self.io.writer, &self.io.me, to, d, row.mode, now());
                self.io.keep_grant(path, &g).await.map_err(unavailable)?;
                hand::granted_item(&g, d)
            }
            (None, Item::Inline { name, media, .. }) => {
                let mut it = json!({ "name": name, "kind": "inline", "media": media });
                if let Some(text) = &give.item_text {
                    it["text"] = json!(text);
                } else {
                    rec.item_bytes = give.item_bytes.clone();
                }
                it
            }
            (None, Item::At(_)) => return Err((why::NOT_GRANTED, "that is not a file this app holds".into())), // i18n-ignore
        };
        // What goes WITH it: a held file granted READ-only, whatever the row says.
        let mut along = serde_json::Map::new();
        for (k, it, text, bytes) in &give.with {
            match it {
                Item::At(_) => {
                    let d = with_described.get(k).ok_or((why::NOT_GRANTED, "the items that go with it were not all given".to_string()))?; // i18n-ignore
                    if !target.app.takes_files {
                        return Err(no_files());
                    }
                    let (path, g) = hand::receiver_grant(&self.io.writer, &self.io.me, to, d, Mode::Read, now());
                    self.io.keep_grant(path, &g).await.map_err(unavailable)?;
                    along.insert(k.clone(), hand::granted_item(&g, d));
                }
                Item::Inline { name, media, .. } => {
                    let mut w = json!({ "name": name, "kind": "inline", "media": media });
                    match (text, bytes) {
                        (Some(t), _) => w["text"] = json!(t),
                        (None, Some(b)) => {
                            rec.with_bytes.insert(k.clone(), b.clone());
                        }
                        (None, None) => {}
                    }
                    along.insert(k.clone(), w);
                }
            }
        }
        // `out`: a NEW folder beside the file — or, for an inline item, under
        // the person's files' *App output/‹sender›/* — the receiver's to write.
        let mut out_item = None;
        if row.out && target.app.takes_files {
            let o = self.mint_out(described, &rec.item_name.clone().unwrap_or_default()).await.map_err(unavailable)?;
            let (path, g) = hand::receiver_grant(&self.io.writer, &self.io.me, to, &out_described(&o), Mode::Write, now());
            self.io.keep_grant(path, &g).await.map_err(unavailable)?;
            out_item = Some(json!({ "handle": g.handle, "name": o.name, "kind": "folder", "mode": "write" }));
            rec.out = Some(OutFolder { handle: g.handle.clone(), ..o });
        }
        let mut payload = json!({
            "verb": rec.verb,
            "args": rec.args,
            "from": { "name": rec.from_name, "link": false },
            "item": item,
            "want_result": rec.want_result,
        });
        if !along.is_empty() {
            payload["with"] = Json::Object(along);
        }
        if let Some(o) = out_item {
            payload["out"] = o;
            // The receiver is told the outputs go back as bytes, so it never
            // names a folder the person will not find (their 2026-12-01 fix).
            if rec.take {
                payload["take"] = json!(true);
            }
        }
        rec.payload = Some(payload);
        Ok(())
    }

    /// Make the output folder: the first free `‹stem› — output[ n]` beside the
    /// file (or the folder), or under *App output/‹sender›* for an inline item.
    async fn mint_out(&self, described: Option<&Described>, item_name: &str) -> Result<OutFolder, String> {
        let (folder, dir, stem) = match described {
            Some(d) => {
                let near = d.path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default();
                (d.folder.clone(), near, d.name.clone())
            }
            None => {
                let root = crate::domain::files::person_files::ensure_root_folder(&self.io.dispatch, &t("files.place_hub", &[])).await?;
                (root, crate::domain::files::app_output::app_dir(&t("files.app_output", &[]), &self.me.name), item_name.to_string())
            }
        };
        let base = crate::domain::files::app_output::segment(&t("hand.output_folder", &[("name", &hand::out_stem(&stem))]), "output");
        for _ in 0..3 {
            let snap = match app_fs::folder_snapshot(&self.io.writer, &self.io.me, &folder) {
                Ok(s) => s,
                Err(Reason::NotFound) => app_fs::Snapshot::new(),
                Err(r) => return Err(r.code().into()),
            };
            let rel = hand::free_out_path(&snap, &dir, &base).ok_or("no free name for the output folder")?; // i18n-ignore — a log detail
            let change = app_fs::make_directory(&self.io.writer, &self.io.me, &folder, &rel).map_err(|r| r.code().to_string())?;
            match app_fs::apply(&self.io.writer, change).await {
                Ok(()) => {
                    let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                    return Ok(OutFolder { folder, path: rel, name, handle: String::new() });
                }
                // Somebody made that name meanwhile: never replaced — the next.
                Err(Reason::Exists) => continue,
                Err(r) => return Err(r.code().into()),
            }
        }
        Err("the output folder could not be made".into()) // i18n-ignore — a log detail
    }

    // ── the receiver's answer ───────────────────────────────────────────────

    fn on_done(self: &Rc<Self>, data: &JsValue) {
        let request = field(data, "request").and_then(|v| v.as_string()).unwrap_or_default();
        let ok = field(data, "ok").and_then(|v| v.as_bool()) == Some(true);
        let result_raw = field(data, "result").and_then(|v| from_js(&v));
        let reason = field(data, "reason").and_then(|v| v.as_string()).unwrap_or_else(|| why::FAILED.into());
        let (io, session, frame, me) = (self.io.clone(), self.session.clone(), self.frame.clone(), self.me.key.clone());
        let apps = self.apps();
        enqueue(Box::new(move || {
            Box::pin(async move {
                let rec = if request.is_empty() { None } else { io.load(&request).await };
                let drop = |why: &str| {
                    COUNTS.with(|c| c.borrow_mut().drop(why));
                    let total = COUNTS.with(|c| c.borrow().dropped_total());
                    let _ = frame.set_attribute("data-app-hand-dropped", &total.to_string());
                    tracing::info!(app = %me, %why, "app hand: a done was dropped");
                };
                // ⚠ AN ANSWER FOR A REQUEST THIS FRAME WAS NEVER HANDED IS DROPPED, AND COUNTED.
                if let Err(d) = hand::classify_done(rec.as_ref(), &session) {
                    return drop(d.as_str());
                }
                let Some(mut rec) = rec else { return };
                let result = if ok {
                    match hand::check_result(result_raw.as_ref()) {
                        Ok(r) => r,
                        Err(w) => return drop(w),
                    }
                } else {
                    None
                };
                let detail = (!ok).then(|| reason.chars().take(500).collect::<String>());
                rec.end(if ok { State::Done } else { State::Failed }, "receiver", (!ok).then_some(why::FAILED), detail, result, now());
                let _ = frame.set_attribute("data-app-hand-done", &bump(&frame, "data-app-hand-done"));
                let sender_live = is_live(&rec.from_session);
                let sender_takes_files = apps.iter().any(|a| a.key == rec.from && a.takes_files);
                let receiver = rec.to.clone();
                let out = rec.out.clone();
                if !rec.want_result || !sender_live {
                    // Heard at delivery — or nobody to hear it now: the answer is HELD.
                    if let Some(o) = &out {
                        io.settle_keep(o, receiver.as_deref(), None).await;
                    }
                    let a = rec.done_answer(None);
                    rec.set_answer(a);
                } else if rec.take && ok && out.is_some() {
                    // The sender's own host settles: it takes the bytes back.
                    rec.settle_take = true;
                    let a = rec.done_answer(None);
                    rec.set_answer(a);
                } else {
                    let got = match &out {
                        Some(o) => io.settle_keep(o, receiver.as_deref(), sender_takes_files.then_some(rec.from.as_str())).await,
                        None => None,
                    };
                    let a = rec.done_answer(got.as_ref());
                    rec.set_answer(a);
                }
                io.store(&rec).await;
            })
        }));
    }

    // ── watching the records ────────────────────────────────────────────────

    /// Called on the window's frame tick. Cheap unless the records changed
    /// (or, every two seconds, a sender has a request waiting for a window).
    pub fn poll(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        let dirty = self.watch.take_dirty();
        let t_now = now();
        let sweep = t_now.saturating_sub(self.last_sweep.get()) > 2_000;
        if !dirty && !sweep {
            return;
        }
        self.last_sweep.set(t_now);
        for rec in self.io.records() {
            // As receiver: a request handed to this window, or an Open new it may take.
            if self.offered.get() && self.mine_to_take(&rec) {
                self.take(rec.clone(), false);
            }
            if rec.from_session != self.session {
                continue;
            }
            // As sender: the one answer, once.
            if rec.answer.is_some() && !rec.answered && !self.posted.borrow().contains(&rec.request) {
                self.posted.borrow_mut().insert(rec.request.clone());
                let host = self.clone();
                wasm_bindgen_futures::spawn_local(async move { host.answer(rec).await });
                continue;
            }
            // ⏳ A new window that never took it within the deadline.
            if rec.stale(t_now) && !self.posted.borrow().contains(&rec.request) {
                let (io, request) = (self.io.clone(), rec.request.clone());
                enqueue(Box::new(move || {
                    Box::pin(async move {
                        let Some(mut r) = io.load(&request).await else { return };
                        if r.state != State::Opening {
                            return;
                        }
                        let to = r.to_name.clone().unwrap_or_default();
                        r.end(State::Failed, "host", Some(why::UNAVAILABLE), Some(format!("{to} could not be opened")), None, now()); // i18n-ignore — a refusal detail
                        if let Some(o) = r.out.clone() {
                            io.settle_keep(&o, r.to.as_deref(), None).await;
                        }
                        let a = HandRecord::refused(why::UNAVAILABLE, &format!("{to} could not be opened"), Some(&to)); // i18n-ignore
                        r.set_answer(a);
                        io.store(&r).await;
                    })
                }));
            }
        }
    }

    /// Post the record's answer to this (sending) frame — after taking the
    /// outputs back as bytes when it asked to — and mark it answered.
    async fn answer(self: &Rc<Self>, rec: HandRecord) {
        let Some(mut a) = rec.answer.clone() else { return };
        let mut taken: Option<Taken> = None;
        if rec.settle_take {
            if let Some(o) = &rec.out {
                let files = hand::out_files(&self.io.writer, &self.io.me, &o.folder, &o.path);
                if files.is_empty() {
                    self.io.remove_out(o, rec.to.as_deref()).await;
                } else if hand::takes(self.io.sizes_of(&o.folder, &files).await) {
                    let mut got = Vec::new();
                    for (p, r) in &files {
                        match crate::domain::files::person_files::read_bytes(&self.io.dispatch, &o.folder, r).await {
                            Ok(b) => got.push((p.clone(), b)),
                            Err(why) => {
                                tracing::warn!(%why, "app hand: an output could not be read; the folder is kept");
                                got.clear();
                                break;
                            }
                        }
                    }
                    if got.len() == files.len() {
                        self.io.remove_out(o, rec.to.as_deref()).await;
                        taken = Some(got);
                    } else if let Some(Json::Object(m)) = self.io.settle_keep(o, None, self.me.takes_files.then_some(self.me.key.as_str())).await {
                        for (k, v) in m {
                            a[k] = v;
                        }
                        a["kept"] = json!("unreadable");
                    }
                } else if let Some(Json::Object(m)) = self.io.settle_keep(o, None, self.me.takes_files.then_some(self.me.key.as_str())).await {
                    for (k, v) in m {
                        a[k] = v;
                    }
                    a["kept"] = json!("too-large");
                }
            }
        }
        if self.closed.get() {
            return;
        }
        self.post_result(&rec.sender_id, &a, taken);
        let (io, request) = (self.io.clone(), rec.request.clone());
        enqueue(Box::new(move || {
            Box::pin(async move {
                let Some(mut r) = io.load(&request).await else { return };
                r.answered = true;
                r.settle_take = false;
                io.store(&r).await;
                io.prune().await;
            })
        }));
    }

    // ── posting ─────────────────────────────────────────────────────────────

    fn post_result(&self, id: &str, answer: &Json, taken: Option<Taken>) {
        let msg = to_js(answer);
        set(&msg, "id", &JsValue::from_str(id));
        let transfer = js_sys::Array::new();
        if let Some(files) = taken {
            let arr = js_sys::Array::new();
            for (path, bytes) in files {
                let buf = js_sys::Uint8Array::from(bytes.as_slice()).buffer();
                let o = js_sys::Object::new();
                set(&o, "path", &JsValue::from_str(&path));
                set(&o, "bytes", &buf);
                transfer.push(&buf);
                arr.push(&o);
            }
            set(&msg, "taken", &arr);
        }
        let ok = answer.get("ok").and_then(|v| v.as_bool()) == Some(true);
        let last = if ok { "ok".to_string() } else { answer.get("reason").and_then(|v| v.as_str()).unwrap_or("failed").to_string() };
        let _ = self.frame.set_attribute("data-app-hand-last", &last);
        let _ = self.frame.set_attribute("data-app-hand-results", &bump(&self.frame, "data-app-hand-results"));
        self.post_typed(hand::MSG_RESULT, &msg, &transfer);
    }

    fn post_typed(&self, mtype: &str, msg: &JsValue, transfer: &js_sys::Array) {
        set(msg, "source", &JsValue::from_str("entity-host"));
        set(msg, "type", &JsValue::from_str(mtype));
        let Some(cw) = self.frame.content_window() else { return };
        if transfer.length() > 0 && cw.post_message_with_transfer(msg, "*", transfer).is_ok() {
            return;
        }
        let _ = cw.post_message(msg, "*");
    }

    // ── teardown ────────────────────────────────────────────────────────────

    /// The frame went: every request handed to it and not answered ends
    /// `closed` (and its sender hears so); what it sent and did not hear back
    /// stays HELD on its record.
    pub fn close(self: &Rc<Self>) {
        if self.closed.replace(true) {
            return;
        }
        LIVE.with(|l| l.borrow_mut().remove(&self.session));
        self.on_settled.borrow_mut().take();
        if let Some(a) = self.asking.borrow_mut().take() {
            self.hide_chooser();
            let mut rec = a.rec;
            rec.end(State::Cancelled, "closed", Some(why::CLOSED), None, None, now());
            let io = self.io.clone();
            enqueue(Box::new(move || Box::pin(async move { io.store(&rec).await })));
        }
        self.waiting.borrow_mut().clear();
        for rec in self.io.records() {
            let handed = rec.to_session.as_deref() == Some(self.session.as_str()) || self.taken.borrow().contains(&rec.request);
            let mine_out = rec.from_session == self.session && rec.settle_take && !rec.answered;
            if !(handed && !rec.state.ended()) && !mine_out {
                continue;
            }
            let (io, session, request, apps) = (self.io.clone(), self.session.clone(), rec.request.clone(), self.apps());
            enqueue(Box::new(move || {
                Box::pin(async move {
                    let Some(mut r) = io.load(&request).await else { return };
                    if r.from_session == session && r.settle_take && !r.answered {
                        // The sender went before it took its bytes: the folder stays.
                        if let Some(o) = r.out.clone() {
                            io.settle_keep(&o, r.to.as_deref(), None).await;
                        }
                        r.settle_take = false;
                        return io.store(&r).await;
                    }
                    if r.to_session.as_deref() != Some(session.as_str()) || r.state.ended() {
                        return;
                    }
                    let to = r.to_name.clone().unwrap_or_default();
                    let detail = format!("{to} was closed before it answered"); // i18n-ignore — a refusal detail
                    r.end(State::Closed, "closed", Some(why::CLOSED), Some(detail.clone()), None, now());
                    let sender_live = is_live(&r.from_session);
                    let sender = (sender_live && apps.iter().any(|a| a.key == r.from && a.takes_files)).then(|| r.from.clone());
                    let got = match r.out.clone() {
                        Some(o) => io.settle_keep(&o, r.to.as_deref(), sender.as_deref()).await,
                        None => None,
                    };
                    let mut a = HandRecord::refused(why::CLOSED, &detail, Some(&to));
                    if let Some(Json::Object(m)) = got {
                        for (k, v) in m {
                            a[k] = v;
                        }
                    }
                    r.set_answer(a);
                    io.store(&r).await;
                })
            }));
        }
        tracing::info!(app = %self.me.key, "app hand: closed");
    }

    fn wire(self: &Rc<Self>, ctx: &util::DomCtx) {
        let weak = Rc::downgrade(self);
        ctx.listen(&self.ui.cancel, "click", move |_| {
            if let Some(h) = weak.upgrade() {
                h.on_cancel();
            }
        });
        let weak = Rc::downgrade(self);
        ctx.listen(&self.ui.overlay, "keydown", move |ev| {
            let esc = ev.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape");
            if let (true, Some(h)) = (esc, weak.upgrade()) {
                ev.stop_propagation();
                h.on_cancel();
            }
        });
        let weak = Rc::downgrade(self);
        ctx.listen(&self.ui.list, "click", move |ev| {
            let b = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("[data-hand-choice]").ok().flatten());
            let (Some(b), Some(h)) = (b, weak.upgrade()) else { return };
            if let Some(i) = b.get_attribute("data-hand-choice").and_then(|v| v.parse::<usize>().ok()) {
                h.on_choice(i);
            }
        });
    }
}

/// Every installed app the hand can reach: release-pinned (the declarations
/// live on the release), held here, one per state key.
/// The apps the launcher lists that the hand could count, read with `peers`
/// once at mount: their release by hash, and where to fetch it from.
///
/// ⛔ **Listed is not held** (`B-269`): an app from a site is in the launcher
/// before its release record is in this tree — that arrives when somebody
/// opens it, selects it in Apps, or asks Files' *Open with*. So the record
/// read is [`installed`], again at every use, and a missing one is fetched
/// ([`HandHost::fetch_missing`]) rather than skipped in silence.
fn candidates(peers: &crate::adapters::entity::peers::Peers, me: &str) -> Vec<Candidate> {
    use crate::domain::apps::launcher::AppPin;
    let launcher = crate::shell::views::games::resolve_launcher(peers, me);
    let mut out: Vec<Candidate> = Vec::new();
    for app in &launcher.apps {
        let key = app.state_key();
        let AppPin::Release(hash) = app.pin else {
            tracing::info!(app = %key, "app hand: not counted — a deployed (catalog) app has no release to declare x-handles");
            continue;
        };
        if out.iter().any(|c| c.key == key) {
            continue;
        }
        out.push(Candidate {
            key,
            name: app.name.clone(),
            rref: crate::domain::apps::foreign::ReleaseRef { publisher: app.publisher.clone(), id: app.id.clone(), hash },
            origin: app.origin.clone(),
        });
    }
    out
}

/// The candidates whose release is readable HERE, now — what the hand counts.
/// A miss is logged with its reason; never a bare skip.
fn installed(writer: &DispatchHandle, candidates: &[Candidate]) -> Vec<Installed> {
    use crate::domain::apps::workspace::WorkStore;
    let mut out: Vec<Installed> = Vec::new();
    for c in candidates {
        let Some(entity) = WorkStore::get(writer, &c.rref.tree_path()) else {
            tracing::debug!(app = %c.key, "app hand: not counted yet — its release is not on this device");
            continue;
        };
        let release = match c.rref.verify(&entity) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(app = %c.key, why = %e, "app hand: not counted — its release is not the one the launcher names");
                continue;
            }
        };
        let r = &release.requests;
        out.push(Installed {
            app: HandApp {
                key: c.key.clone(),
                name: c.name.clone(),
                takes_files: r.folder_pick.is_some(),
                opens: r.opens.clone(),
                hands: r.hands.clone(),
                handles: r.handles.clone(),
            },
            launch: crate::base::entity_ref::EntityRef::live(&c.rref.publisher, format!("/{}", c.rref.tree_key())),
        });
    }
    out
}

fn build_chooser(stage: &web_sys::Element) -> ChooserUi {
    let overlay = util::create_element_with_class("div", "gm-hand"); // i18n-ignore — CSS class name
    util::set_attr(&overlay, "data-field", "app-hand-chooser");
    util::set_attr(&overlay, "role", "dialog");
    util::set_attr(&overlay, "aria-modal", "true");
    util::set_attr(&overlay, "hidden", "");
    let style = util::create_element("style");
    util::set_text(&style, CHOOSER_CSS);
    let card = util::create_element_with_class("div", "gm-hand-card"); // i18n-ignore — CSS class name
    let title = util::create_element_with_class("div", "gm-hand-title"); // i18n-ignore — CSS class name
    util::set_attr(&title, "data-field", "app-hand-title");
    let why = util::create_element_with_class("div", "gm-hand-why"); // i18n-ignore — CSS class name
    util::set_attr(&why, "data-field", "app-hand-why");
    let list = util::create_element_with_class("div", "gm-hand-list"); // i18n-ignore — CSS class name
    util::set_attr(&list, "data-field", "app-hand-list");
    let foot = util::create_element_with_class("div", "gm-hand-foot"); // i18n-ignore — CSS class name
    let cancel = components::button_el(&t("btn.cancel", &[]), ButtonKind::Secondary);
    util::set_attr(&cancel, "data-field", "app-hand-cancel");
    util::append(&foot, &cancel);
    for el in [&title, &why, &list, &foot] {
        util::append(&card, el);
    }
    util::append(&overlay, &style);
    util::append(&overlay, &card);
    util::append(stage, &overlay);
    ChooserUi { overlay, title, why, list, cancel }
}

/// The `x-hand-request` for `rec`, inline bytes as `ArrayBuffer`s.
fn request_js(rec: &HandRecord) -> JsValue {
    let p = to_js(&rec.request_payload());
    if let Some(b) = &rec.item_bytes {
        if let Some(item) = field(&p, "item") {
            set(&item, "bytes", &js_sys::Uint8Array::from(b.as_slice()).buffer());
        }
    }
    if let Some(with) = field(&p, "with") {
        for (k, b) in &rec.with_bytes {
            if let Some(w) = field(&with, k) {
                set(&w, "bytes", &js_sys::Uint8Array::from(b.as_slice()).buffer());
            }
        }
    }
    p
}

/// No transfer for a request: a held request may be posted later, and a
/// transferred buffer would be gone from the copy we hold.
fn transfer_of(_p: &JsValue) -> js_sys::Array {
    js_sys::Array::new()
}

fn raw_item(v: &JsValue) -> RawItem {
    RawItem {
        object: v.is_object() && !js_sys::Array::is_array(v),
        at: field(v, "at").and_then(|x| x.as_string()),
        name: field(v, "name").and_then(|x| x.as_string()),
        media: field(v, "media").and_then(|x| x.as_string()),
        text: field(v, "text").and_then(|x| x.as_string()),
        bytes_len: field(v, "bytes").and_then(|b| b.dyn_ref::<js_sys::ArrayBuffer>().map(|a| a.byte_length() as usize)),
    }
}

fn to_js(v: &Json) -> JsValue {
    serde_json::to_string(v).ok().and_then(|s| js_sys::JSON::parse(&s).ok()).unwrap_or_else(|| js_sys::Object::new().into())
}

fn from_js(v: &JsValue) -> Option<Json> {
    js_sys::JSON::stringify(v).ok()?.as_string().and_then(|s| serde_json::from_str(&s).ok())
}

fn bump(frame: &web_sys::HtmlIFrameElement, attr: &str) -> String {
    frame.get_attribute(attr).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).wrapping_add(1).to_string()
}

fn field(v: &JsValue, k: &str) -> Option<JsValue> {
    js_sys::Reflect::get(v, &JsValue::from_str(k)).ok().filter(|v| !v.is_undefined())
}

fn set(o: &JsValue, k: &str, v: &JsValue) {
    let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), v);
}
