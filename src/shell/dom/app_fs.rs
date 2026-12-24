//! The player's half of [`crate::domain::apps::app_fs`] — **the person's files, for an app**
//! (`x-fs`, entity-apps `HOST-FILES.md`): answer every verb, draw the picker
//! over the app, and tell watches what changed.
//!
//! Every rule that can be decided without a browser is in `app_fs` and gated
//! natively; this file turns messages into calls and answers. Three orderings
//! the contract measures, and where each is held:
//!
//! - **§6.1 one change at a time** — writes, mkdirs and removes go through one
//!   queue drained by one task ([`FsHost::enqueue`]); reads do not wait.
//! - **§6.2 reply before notify** — a change is answered as soon as it lands;
//!   watchers are told from [`FsHost::poll`], which runs on the window's frame
//!   tick off a subscription, so it cannot run before the reply was posted.
//! - **§6.3 the notice's version is the reply's** — both are the blob's hash.
//!
//! ⚠ **Direct arm only.** Reads are synchronous over the [`DispatchHandle`]'s
//! tree, which the Worker proxy does not have — so on `?worker=1` the host
//! offers nothing (`init` carries no `x-fs`, §1's *absent*) and the app falls
//! back to the device, rather than being offered verbs that would all fail.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use wasm_bindgen::{JsCast, JsValue};

use crate::domain::apps::app_fs::{self, Grant, Kind, Mode, Reason, Snapshot};
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::util;
use crate::i18n::t;
use crate::domain::files::person_files;

pub use crate::domain::apps::app_fs::FsSource;
use crate::adapters::entity::dispatch_ext::DispatchExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickKind {
    Folder,
    Open,
    Save,
}

struct Pick {
    id: JsValue,
    kind: PickKind,
    mode: Mode,
    accept: Vec<String>,
    /// `None` only before My files' root exists (or for an open pick on a
    /// profile that has none): the list of the person's folders.
    folder: Option<String>,
    /// The directory inside `folder` being shown.
    at: String,
    /// A save onto this path was pressed once; the second press replaces (§5).
    replace: Option<String>,
    /// The app can say a file went to the device (§5 `device: true`), so the
    /// save picker may offer *This device*.
    device: bool,
    /// An `x-request-file` (the older `x-files` contract) answered with this
    /// picker (`B-242`): the chosen file is SENT as an `x-file`, nothing is
    /// granted, and a cancel answers nothing (EMBEDDING §8).
    handoff: bool,
}

struct Watch {
    grant: Grant,
    at: String,
    last: Snapshot,
}

struct PickerUi {
    overlay: web_sys::Element,
    title: web_sys::Element,
    why: web_sys::Element,
    place: web_sys::Element,
    list: web_sys::Element,
    name: web_sys::Element,
    choose: web_sys::Element,
    save: web_sys::Element,
    newdir: web_sys::Element,
    /// The new folder's name — drawn when *New folder* is pressed, the Files
    /// window's own inline form (`dom::files` `Form::NewFolder`). Before it the
    /// picker made a folder called *New folder* and asked nothing (operator,
    /// 2026-11-12: *"new folder not letting me choose name"*).
    dirname: web_sys::Element,
    dirmake: web_sys::Element,
    up: web_sys::Element,
    /// *Download* — a save pick that carries `device: true` (§5).
    device: web_sys::Element,
}

pub struct FsHost {
    me: String,
    source: FsSource,
    writer: DispatchHandle,
    dispatch: DispatchHandle,
    /// This peer's store, for "is the change on disk" (`DESIGN-2026-11-16-b` §1b).
    disk: crate::shell::monitor::save_ack::Written,
    frame: web_sys::HtmlIFrameElement,
    ui: PickerUi,
    pick: RefCell<Option<Pick>>,
    watches: RefCell<BTreeMap<String, Watch>>,
    /// The person's whole `files/` domain, subscribed for the frame's life —
    /// what a watch is told from.
    files_watch: crate::adapters::entity::window_watch::WindowWatch,
    queue: RefCell<VecDeque<(String, JsValue)>>,
    draining: Cell<bool>,
    /// `(folder, old, new)` for the moves since the last [`Self::poll`], so a
    /// notice can name each end (§6.5).
    moves: RefCell<Vec<(String, String, String)>>,
    /// The launch offer went out — from then on an Open with is `x-fs-open`.
    offered: Cell<bool>,
    /// An open request was handed over and its remove is not answered yet
    /// (`B-184` item 2). Until it is, the request is still visible to the
    /// synchronous read, and [`Self::poll`] would hand it over again.
    taking: Cell<bool>,
    /// *This device* handles (§5): each good for ONE `x-fs-write`, which is a
    /// download under the name it holds. This session only — no grant, nothing
    /// remembered.
    device_saves: RefCell<BTreeMap<String, String>>,
    /// The player's own device file input, for a handoff's *From this
    /// device…* — the person's tap on it is the gesture a chooser needs.
    handoff_input: RefCell<Option<web_sys::Element>>,
}

thread_local! {
    /// How many mounted hosts each app (by R12's key) has right now. DOM-layer
    /// liveness, not state: it answers *is this app running*, for Open with to
    /// hand a file to the running app instead of launching a second one (§8).
    static RUNNING: RefCell<BTreeMap<String, usize>> = const { RefCell::new(BTreeMap::new()) };
}

/// Is an app with this state key running, with its files hosted, in this tab?
pub fn is_running(app_key: &str) -> bool {
    RUNNING.with(|r| r.borrow().get(app_key).is_some_and(|n| *n > 0))
}

impl Drop for FsHost {
    fn drop(&mut self) {
        RUNNING.with(|r| {
            let mut r = r.borrow_mut();
            if let Some(n) = r.get_mut(&self.source.app_key) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    r.remove(&self.source.app_key);
                }
            }
        });
    }
}

/// The picker classes, appended to the player's stylesheet.
pub const PICKER_CSS: &str = "\
.gm-stage{position:relative;}\
.gm-fs-picker{position:absolute;inset:0;z-index:5;display:flex;flex-direction:column;\
gap:8px;padding:16px;overflow:auto;background:var(--surface, #15151a);\
color:var(--text, #e2e2ea);}\
.gm-fs-picker[hidden]{display:none;}\
.gm-fs-title{font-weight:600;font-size:15px;}\
.gm-fs-why,.gm-fs-place{font-size:12px;color:var(--text-muted, #9a9ab0);}\
.gm-fs-list{display:flex;flex-direction:column;gap:4px;}\
.gm-fs-list>button{text-align:start;}\
.gm-fs-list>button[disabled]{opacity:.5;cursor:default;}\
.gm-fs-actions{display:flex;flex-wrap:wrap;gap:8px;align-items:center;}\
.gm-fs-actions [hidden]{display:none !important;}";

impl FsHost {
    /// `None` when this profile cannot host `x-fs` here (the Worker arm, or no
    /// route) — the app is then told nothing (§1 *absent*).
    pub fn mount(
        ctx: &util::DomCtx,
        peers: &crate::adapters::entity::peers::Peers,
        me: &str,
        source: FsSource,
        frame: &web_sys::HtmlIFrameElement,
        stage: &web_sys::Element,
    ) -> Option<Rc<Self>> {
        let writer = peers.dispatch_handle(me)?;
        if !matches!(writer, DispatchHandle::Direct(_)) {
            tracing::info!(app = %source.app_key, "app fs: worker arm — not offered");
            return None;
        }
        let dispatch = peers.dispatch_handle(me)?;
        let mut files_watch = crate::adapters::entity::window_watch::WindowWatch::new();
        for prefix in person_files::watch_prefixes(me) {
            peers.watch_prefix(&mut files_watch, me, prefix);
        }
        // And this app's grants: a take-back or a move made anywhere is what
        // a watch is told about too (§3, `app_fs::regrant`).
        peers.watch_prefix(&mut files_watch, me, app_fs::grants_prefix(me, &source.app_key));
        let ui = build_picker(ctx, stage);
        let disk = peers.written_so_far(me);
        let host = Rc::new(Self {
            me: me.to_string(),
            source,
            writer,
            dispatch,
            disk,
            frame: frame.clone(),
            ui,
            pick: RefCell::new(None),
            watches: RefCell::new(BTreeMap::new()),
            files_watch,
            queue: RefCell::new(VecDeque::new()),
            draining: Cell::new(false),
            moves: RefCell::new(Vec::new()),
            offered: Cell::new(false),
            taking: Cell::new(false),
            device_saves: RefCell::new(BTreeMap::new()),
            handoff_input: RefCell::new(None),
        });
        RUNNING.with(|r| *r.borrow_mut().entry(host.source.app_key.clone()).or_insert(0) += 1);
        host.wire(ctx);
        tracing::info!(app = %host.source.app_key, "app fs: mounted");
        Some(host)
    }

    /// The offer `init` carries (§1): an object, never `true`.
    pub fn offer(self: &Rc<Self>) -> JsValue {
        let o = js_sys::Object::new();
        set(&o, "v", &JsValue::from_f64(1.0));
        set(&o, "pick", &JsValue::TRUE);
        set(&o, "watch", &JsValue::TRUE);
        set(&o, "label", &JsValue::from_str(&t("files.place_hub", &[])));
        // §1/§5: the save picker has *This device* — an app's exports then go
        // through the picker, and the person chooses their files or the disk.
        // Without it every export fell to `x-file` (`B-244`).
        set(&o, "device", &JsValue::TRUE);
        // §8: launched by Open with — the file rides in the offer.
        if let Some(item) = self.take_open() {
            set(&o, "open", &js_sys::Array::of1(&item));
        }
        self.offered.set(true);
        o.into()
    }

    /// ⭐ **Open with (§8), the app's half**: an open request the Files window
    /// wrote for THIS app, as the item an `x-fs-picked` would carry — and the
    /// request removed, so it is handed over once. `None` when there is none,
    /// or it names a grant that is gone (a half request reaches nothing).
    ///
    /// ⛔ **Once means once the remove is answered** (`B-184` item 2). Since
    /// `B-178` step 5 the remove is kept before it is seen, so the request stays
    /// readable for a commit — and `poll` runs every frame. It handed the same
    /// open to the app again, frame after frame, until the remove landed.
    fn take_open(self: &Rc<Self>) -> Option<JsValue> {
        if self.taking.get() {
            return None;
        }
        let path = app_fs::open_request_path(&self.me, &self.source.app_key);
        let handle = self.tree_get(&path).and_then(|e| app_fs::open_request_handle(&e))?;
        self.taking.set(true);
        let this = self.clone();
        crate::adapters::entity::dispatch_ext::run_local(async move {
            if let Err(why) = this.dispatch.remove(path).await {
                tracing::warn!(app = %this.source.app_key, %why, "app fs: an open request was not removed; it may be offered again");
            }
            this.taking.set(false);
        });
        let grant = self.grant(&handle).ok()?;
        let (snap, label) = self.folder(&grant.folder).ok()?;
        let node = snap.get(&grant.root).cloned();
        tracing::info!(app = %self.source.app_key, mode = grant.mode.as_str(), "app fs: open with");
        Some(self.item(&grant, &label, node.as_ref().map_or(0, |n| n.size), node.and_then(|n| n.version)).into())
    }

    /// The item a pick answers with (§4) — for a pick and for Open with.
    fn item(&self, grant: &Grant, folder_label: &str, size: u64, version: Option<String>) -> js_sys::Object {
        let name = if grant.root.is_empty() {
            folder_label.to_string()
        } else {
            grant.root.rsplit('/').next().unwrap_or(&grant.root).to_string()
        };
        let item = js_sys::Object::new();
        set(&item, "handle", &JsValue::from_str(&grant.handle));
        set(&item, "name", &JsValue::from_str(&name));
        set(&item, "kind", &JsValue::from_str(grant.kind.as_str()));
        set(&item, "mode", &JsValue::from_str(grant.mode.as_str()));
        set(&item, "size", &JsValue::from_f64(size as f64));
        set(&item, "version", &version.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
        item
    }

    pub fn handle(self: &Rc<Self>, mtype: &str, data: &JsValue) {
        match mtype {
            app_fs::MSG_PICK => self.start_pick(data),
            app_fs::MSG_LIST => self.answer(mtype, data, |h, d| h.list(d)),
            app_fs::MSG_STAT => self.answer(mtype, data, |h, d| h.stat(d)),
            app_fs::MSG_WATCH => self.answer(mtype, data, |h, d| h.watch(d)),
            app_fs::MSG_UNWATCH => self.answer(mtype, data, |h, d| h.unwatch(d)),
            app_fs::MSG_READ => self.read(data),
            app_fs::MSG_BLOB_GET => {
                let msg = self.reply(mtype, data);
                self.refuse(&msg, &Reason::Unavailable(format!("{mtype} is not built on this host"))); // i18n-ignore — a refusal detail for the log; the app reads only `reason`
                self.post(&msg, None);
            }
            app_fs::MSG_WRITE | app_fs::MSG_MKDIR | app_fs::MSG_REMOVE | app_fs::MSG_MOVE => self.enqueue(mtype, data),
            _ => {}
        }
    }

    // ── answering ──────────────────────────────────────────────────────────

    fn reply(&self, request: &str, data: &JsValue) -> js_sys::Object {
        let o = js_sys::Object::new();
        set(&o, "source", &JsValue::from_str("entity-host"));
        set(&o, "type", &JsValue::from_str(app_fs::reply_type(request).unwrap_or(app_fs::MSG_DONE)));
        set(&o, "id", &field(data, "id").unwrap_or(JsValue::NULL));
        o
    }

    /// A synchronous verb: fill the reply or refuse it, then post.
    fn answer(self: &Rc<Self>, mtype: &str, data: &JsValue, f: impl Fn(&Self, &JsValue) -> Result<js_sys::Object, Reason>) {
        let msg = self.reply(mtype, data);
        match f(self, data) {
            Ok(fields) => {
                set(&msg, "ok", &JsValue::TRUE);
                let _ = js_sys::Object::assign(&msg, &fields);
            }
            Err(r) => self.refuse(&msg, &r),
        }
        self.post(&msg, None);
    }

    fn refuse(&self, msg: &js_sys::Object, r: &Reason) {
        set(msg, "ok", &JsValue::FALSE);
        set(msg, "reason", &JsValue::from_str(r.code()));
        if let Reason::Conflict(now) = r {
            set(msg, "version", &now.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
        }
        if let Reason::Unavailable(why) = r {
            tracing::warn!(app = %self.source.app_key, why = %why, "app fs: unavailable");
        }
        let _ = self.frame.set_attribute("data-app-fs-last-refusal", r.code());
    }

    fn post(&self, msg: &js_sys::Object, transfer: Option<&js_sys::ArrayBuffer>) {
        let Some(cw) = self.frame.content_window() else { return };
        if let Some(buf) = transfer {
            if cw.post_message_with_transfer(msg, "*", &js_sys::Array::of1(buf)).is_ok() {
                return;
            }
        }
        let _ = cw.post_message(msg, "*");
    }

    // ── the tree, read synchronously ───────────────────────────────────────

    fn tree_get(&self, path: &str) -> Option<entity_entity::Entity> {
        crate::domain::apps::workspace::WorkStore::get(&self.writer, path)
    }

    fn tree_list(&self, prefix: &str) -> Vec<String> {
        crate::domain::apps::workspace::WorkStore::list(&self.writer, prefix)
    }

    fn grant(&self, handle: &str) -> Result<Grant, Reason> {
        let path = app_fs::grant_path(&self.me, &self.source.app_key, handle);
        self.tree_get(&path)
            .and_then(|e| Grant::from_entity(&e).ok())
            .filter(|g| g.handle == handle)
            .ok_or(Reason::NotGranted)
    }

    fn grants(&self) -> Vec<Grant> {
        let prefix = app_fs::grants_prefix(&self.me, &self.source.app_key);
        self.tree_list(&prefix)
            .into_iter()
            .filter_map(|p| self.tree_get(&p))
            .filter_map(|e| Grant::from_entity(&e).ok())
            .collect()
    }

    /// One folder, as the app sees it. A folder with nothing bound under it is
    /// gone (§3: everything under a removed folder grant is `not-found`).
    fn folder(&self, folder: &str) -> Result<(Snapshot, String), Reason> {
        let prefix = person_files::folder_prefix(&self.me, folder);
        let entries: Vec<(String, entity_entity::Entity)> = self
            .tree_list(&prefix)
            .into_iter()
            .filter_map(|p| {
                let rel = p.strip_prefix(&prefix)?.to_string();
                Some((rel, self.tree_get(&p)?))
            })
            .collect();
        if entries.is_empty() {
            return Err(Reason::NotFound);
        }
        let (listing, label) = app_fs::listing_from(entries, &|h| self.writer.content_get(h));
        Ok((app_fs::snapshot(&listing), label.unwrap_or_else(|| folder.to_string())))
    }

    fn record_at(&self, folder: &str, at: &str) -> Option<person_files::FileRecord> {
        let e = self.tree_get(&person_files::file_path(&self.me, folder, at))?;
        match person_files::read_record(&e) {
            Ok(person_files::Record::File(r)) => Some(r),
            _ => None,
        }
    }

    fn addressed(&self, data: &JsValue) -> Result<(Grant, String), Reason> {
        let at = field(data, "at").and_then(|v| v.as_string()).ok_or(Reason::BadPath)?;
        let (handle, rel) = app_fs::parse_address(&at)?;
        let grant = self.grant(&handle)?;
        let in_folder = grant.resolve(&rel)?;
        Ok((grant, in_folder))
    }

    // ── reads ──────────────────────────────────────────────────────────────

    fn list(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        let (snap, label) = self.folder(&grant.folder)?;
        let deep = field(data, "deep").and_then(|v| v.as_bool()).unwrap_or(false);
        let rel = grant.relative(&at).unwrap_or_default();
        let all = app_fs::list(&snap, &grant, &rel, deep, &label)?;
        let cursor = field(data, "cursor").and_then(|v| v.as_string());
        let limit = field(data, "limit").and_then(|v| v.as_f64()).map(|n| n as u32);
        let (items, next) = app_fs::page(all, cursor.as_deref(), limit);
        let o = js_sys::Object::new();
        let arr = js_sys::Array::new();
        for e in &items {
            arr.push(&entry_js(e));
        }
        set(&o, "items", &arr);
        set(&o, "cursor", &next.map(|c| JsValue::from_str(&c)).unwrap_or(JsValue::NULL));
        Ok(o)
    }

    fn stat(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        let (snap, label) = self.folder(&grant.folder)?;
        let rel = grant.relative(&at).unwrap_or_default();
        Ok(entry_js(&app_fs::info(&snap, &grant, &rel, &label)?))
    }

    fn read(self: &Rc<Self>, data: &JsValue) {
        let msg = self.reply(app_fs::MSG_READ, data);
        let prep = (|| {
            let (grant, at) = self.addressed(data)?;
            let (snap, _) = self.folder(&grant.folder)?;
            let node = snap.get(&at).ok_or(Reason::NotFound)?;
            if node.kind == Kind::Folder {
                return Err(Reason::IsFolder);
            }
            if let Some(pin) = field(data, "version").and_then(|v| v.as_string()) {
                if node.version.as_deref() != Some(pin.as_str()) {
                    return Err(Reason::Conflict(node.version.clone()));
                }
            }
            let offset = field(data, "offset").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let length = field(data, "length").and_then(|v| v.as_f64());
            if length.is_none() && offset == 0.0 && node.size > app_fs::MAX_WHOLE_READ {
                return Err(Reason::TooLarge);
            }
            let record = self.record_at(&grant.folder, &at).ok_or(Reason::NotFound)?;
            Ok((record, grant.folder.clone(), node.clone(), offset, length))
        })();
        let (record, folder_id, node, offset, length) = match prep {
            Ok(x) => x,
            Err(r) => {
                self.refuse(&msg, &r);
                self.post(&msg, None);
                return;
            }
        };
        // ⭐ `B-153` H8: **only the chunks the range covers are read.** The range
        // is resolved against the record's size (a negative offset counts from
        // the end, a missing length runs to it), then read as a range: it was
        // the whole file reassembled per range, O(n²) for an app reading in pieces.
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // A bundle file carries no size (A14-1), and the snapshot's `0` let
            // it past the whole-read check above: ask the manifest, then check.
            let known = match person_files::size_of(&host.dispatch, &folder_id, &record).await {
                Ok(known) => known,
                Err(why) => {
                    host.refuse(&msg, &Reason::Unavailable(why));
                    host.post(&msg, None);
                    return;
                }
            };
            if length.is_none() && offset == 0.0 && known > app_fs::MAX_WHOLE_READ {
                host.refuse(&msg, &Reason::TooLarge);
                host.post(&msg, None);
                return;
            }
            let size = known as f64;
            let start = if offset < 0.0 { (size + offset).max(0.0) } else { offset.min(size) } as u64;
            let end = length.map(|l| (start as f64 + l.max(0.0)).min(size) as u64).unwrap_or(known).max(start);
            let read = person_files::read_range(&host.dispatch, &folder_id, &record, start, end).await;
            match read {
                Ok((bytes, size)) => {
                    let buf = js_sys::Uint8Array::from(&bytes[..]).buffer();
                    set(&msg, "ok", &JsValue::TRUE);
                    set(&msg, "data", &buf);
                    set(&msg, "offset", &JsValue::from_f64(start.min(size) as f64));
                    set(&msg, "size", &JsValue::from_f64(size as f64));
                    set(&msg, "eof", &JsValue::from_bool(start.min(size) + bytes.len() as u64 >= size));
                    set(&msg, "version", &node.version.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
                    set(&msg, "media", &JsValue::from_str(&node.media));
                    host.post(&msg, Some(&buf));
                }
                Err(why) => {
                    host.refuse(&msg, &Reason::Unavailable(why));
                    host.post(&msg, None);
                }
            }
        });
    }

    // ── changes, one at a time (§6.1) ──────────────────────────────────────

    fn enqueue(self: &Rc<Self>, mtype: &str, data: &JsValue) {
        self.queue.borrow_mut().push_back((mtype.to_string(), data.clone()));
        if self.draining.replace(true) {
            return;
        }
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                let next = host.queue.borrow_mut().pop_front();
                let Some((mtype, data)) = next else { break };
                let msg = host.reply(&mtype, &data);
                let outcome = match mtype.as_str() {
                    // Dispatched: the SDK answers once it is on disk.
                    app_fs::MSG_WRITE => host.write(&data).await,
                    // ⛔ L0 writes: `x-fs-done` waits for the disk, as `x-fs-written`
                    // does (`DESIGN-2026-11-16-b` §1b). A refusal is §10's
                    // `unavailable` — no new code; the change is held and retried.
                    // The mark is taken BEFORE the change (`save_ack::Written`).
                    app_fs::MSG_MKDIR => {
                        let mark = host.disk.mark();
                        host.on_disk(mark, host.mkdir(&data).await).await
                    }
                    app_fs::MSG_MOVE => {
                        let mark = host.disk.mark();
                        host.on_disk(mark, host.move_to(&data).await).await
                    }
                    _ => host.on_disk(host.disk.mark(), host.remove(&data).await).await,
                };
                match outcome {
                    Ok(fields) => {
                        set(&msg, "ok", &JsValue::TRUE);
                        let _ = js_sys::Object::assign(&msg, &fields);
                    }
                    Err(r) => host.refuse(&msg, &r),
                }
                host.post(&msg, None);
            }
            host.draining.set(false);
        });
    }

    async fn write(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        if let Some(done) = self.write_to_device(data).await {
            return done;
        }
        let (grant, at) = self.addressed(data)?;
        grant.writable()?;
        let (snap, _) = self.folder(&grant.folder)?;
        let expect = match field(data, "expect") {
            None => None,
            Some(v) if v.is_null() => Some(None),
            Some(v) => Some(Some(v.as_string().ok_or(Reason::BadRequest)?)),
        };
        app_fs::check_write(&snap, &at, expect.as_ref().map(|e| e.as_deref()))?;
        let bytes = bytes_from(field(data, "data").ok_or(Reason::BadRequest)?).await?;
        let bound = self.record_at(&grant.folder, &at);
        let record = person_files::place_bytes(
            &self.dispatch,
            &grant.folder,
            &at,
            &bytes,
            None,
            Some(js_sys::Date::now() as u64),
            bound.as_ref(),
        )
        .await
        .map_err(|why| if bytes.len() as u64 > crate::base::bytes::MAX_OFFER_BYTES { Reason::Quota } else { Reason::Unavailable(why) })?;
        let o = js_sys::Object::new();
        set(&o, "version", &JsValue::from_str(&app_fs::version_of(&record)));
        // The writer knows the size of what it just placed, though the entry it
        // binds carries none (A14-1).
        set(&o, "size", &JsValue::from_f64(record.size.unwrap_or(0) as f64));
        let _ = self.frame.set_attribute("data-app-fs-writes", &bump(&self.frame, "data-app-fs-writes"));
        Ok(o)
    }

    /// §5 *This device*: a write to a device handle is a download, once.
    /// `None` when `at` is not one (the ordinary write runs).
    async fn write_to_device(&self, data: &JsValue) -> Option<Result<js_sys::Object, Reason>> {
        let at = field(data, "at").and_then(|v| v.as_string())?;
        let handle = app_fs::parse_address(&at).ok()?.0;
        let name = self.device_saves.borrow_mut().remove(&handle)?;
        let done = async {
            let bytes = bytes_from(field(data, "data").ok_or(Reason::BadRequest)?).await?;
            crate::adapters::entity::ops::download::save_bytes(&name, &bytes).map_err(Reason::Unavailable)?;
            tracing::info!(app = %self.source.app_key, %name, bytes = bytes.len(), "app fs: handed to this device");
            let o = js_sys::Object::new();
            set(&o, "where", &JsValue::from_str("device"));
            set(&o, "version", &JsValue::NULL);
            set(&o, "size", &JsValue::from_f64(bytes.len() as f64));
            let _ = self.frame.set_attribute("data-app-fs-device-writes", &bump(&self.frame, "data-app-fs-device-writes"));
            Ok(o)
        };
        Some(done.await)
    }

    /// `done`, once what this peer has queued since `mark` is on disk.
    async fn on_disk(&self, mark: crate::shell::monitor::save_ack::Written, done: Result<js_sys::Object, Reason>) -> Result<js_sys::Object, Reason> {
        use crate::shell::monitor::save_ack::NotSaved;
        let fields = done?;
        // The detail is for the log, never the wire (`Reason::Unavailable`).
        mark.again().durable().await.map_err(|why| match why {
            NotSaved::NotYet(why) => Reason::Unavailable(format!("not on disk yet: {why}")), // i18n-ignore
            NotSaved::Refused => Reason::Unavailable("refused: the bound on unsaved data is reached".into()), // i18n-ignore
        })?;
        Ok(fields)
    }

    async fn mkdir(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        grant.writable()?;
        app_fs::apply(&self.writer, app_fs::make_directory(&self.writer, &self.me, &grant.folder, &at)?).await?;
        Ok(js_sys::Object::new())
    }

    async fn remove(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        grant.writable()?;
        if at == grant.root {
            return Err(Reason::BadPath); // §3: a grant's own root is not the app's to remove
        }
        app_fs::apply(&self.writer, app_fs::remove_entry(&self.writer, &self.me, &grant.folder, &at)?).await?;
        Ok(js_sys::Object::new())
    }

    /// `x-fs-move {at, to}` — [`app_fs::move_entry`], the same code the person's
    /// Files window moves with: the records move, so every file keeps its
    /// version (§6.5), and every app's grant under `at` follows it (§3). Rename
    /// in place (`name`, no `to`) is a MAY and is refused `bad-path` here.
    async fn move_to(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (from_grant, at) = self.addressed(data)?;
        from_grant.writable()?;
        let to_addr = field(data, "to").and_then(|v| v.as_string()).ok_or(Reason::BadPath)?;
        let (to_handle, to_rel) = app_fs::parse_address(&to_addr)?;
        let to_grant = self.grant(&to_handle)?;
        to_grant.writable()?;
        let to = to_grant.resolve(&to_rel)?;
        if at == from_grant.root {
            return Err(Reason::BadPath); // §3: a grant's own root is not the app's to move
        }
        let (plan, change) = app_fs::move_entry(&self.writer, &self.me, &from_grant.folder, &at, &to_grant.folder, &to)?;
        app_fs::apply(&self.writer, change).await?;
        // The grants it carried followed in the same change; each watch learns
        // that on the next pass, from the tree, as for a move made anywhere.
        if from_grant.folder == to_grant.folder {
            self.moves.borrow_mut().extend(plan.into_iter().map(|(o, n)| (from_grant.folder.clone(), o, n)));
        }
        Ok(js_sys::Object::new())
    }

    // ── watches (§7) ───────────────────────────────────────────────────────

    fn watch(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        let (snap, _) = self.folder(&grant.folder)?;
        if !snap.contains_key(&at) {
            return Err(Reason::NotFound);
        }
        let id = field(data, "id").map(|v| v.as_string().unwrap_or_else(|| format!("{}", v.as_f64().unwrap_or(0.0)))).unwrap_or_default();
        self.watches.borrow_mut().insert(id.clone(), Watch { grant, at, last: snap });
        let o = js_sys::Object::new();
        set(&o, "watch", &JsValue::from_str(&id));
        Ok(o)
    }

    fn unwatch(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let id = field(data, "watch").and_then(|v| v.as_string().or_else(|| v.as_f64().map(|n| format!("{n}"))));
        if let Some(id) = id {
            self.watches.borrow_mut().remove(&id);
        }
        Ok(js_sys::Object::new())
    }

    /// Called on the window's frame tick. Cheap unless a watch is open AND the
    /// person's files changed since the last call.
    pub fn poll(self: &Rc<Self>) {
        // §8: Open with, to an app that is already running. Only after the
        // offer went out — before it, the request rides in the offer instead.
        if self.offered.get() {
            if let Some(item) = self.take_open() {
                let msg = js_sys::Object::new();
                set(&msg, "source", &JsValue::from_str("entity-host"));
                set(&msg, "type", &JsValue::from_str(app_fs::MSG_OPEN));
                set(&msg, "items", &js_sys::Array::of1(&item));
                self.post(&msg, None);
            }
        }
        if self.watches.borrow().is_empty() || !self.files_watch.take_dirty() {
            return;
        }
        let moves = std::mem::take(&mut *self.moves.borrow_mut());
        let mut cache: BTreeMap<String, Option<Snapshot>> = BTreeMap::new();
        let mut out = Vec::new();
        let mut taken_back = Vec::new();
        for (id, w) in self.watches.borrow_mut().iter_mut() {
            match app_fs::regrant(&w.grant, self.grant(&w.grant.handle).ok(), &w.at) {
                app_fs::Regrant::Same => {}
                app_fs::Regrant::TakenBack(item) => {
                    taken_back.push(id.clone());
                    out.push((id.clone(), w.grant.handle.clone(), vec![item]));
                    continue;
                }
                // What moved is told by its name, not as a diff across two
                // places: the snapshot starts again at the new root.
                app_fs::Regrant::Moved { grant, at, item } => {
                    w.grant = grant;
                    w.at = at;
                    w.last = self.folder(&w.grant.folder).map(|(s, _)| s).unwrap_or_default();
                    out.push((id.clone(), w.grant.handle.clone(), vec![item]));
                    continue;
                }
            }
            let now = cache
                .entry(w.grant.folder.clone())
                .or_insert_with(|| self.folder(&w.grant.folder).ok().map(|(s, _)| s))
                .clone()
                .unwrap_or_default();
            let pairs: Vec<(String, String)> =
                moves.iter().filter(|(f, _, _)| *f == w.grant.folder).map(|(_, o, n)| (o.clone(), n.clone())).collect();
            let changes = app_fs::changes(&w.last, &now, &w.grant, &w.at, &pairs);
            w.last = now;
            if !changes.is_empty() {
                out.push((id.clone(), w.grant.handle.clone(), changes));
            }
        }
        for id in &taken_back {
            self.watches.borrow_mut().remove(id);
        }
        // **A change is announced when it can be READ here, not when its record lands
        // (2026-11-11, `B-130`).** A synced edit arrives as two acts: the pull writes
        // the record, then the byte pass fetches its content. Posting on the record
        // told an open app *"changed"* a moment before the bytes existed; the app read,
        // got `unavailable`, said so, and nothing ever told it again. So the bytes of
        // every file that appeared or changed are waited on (bounded) first.
        for (id, handle, changes) in out {
            let pending: Vec<person_files::FileRecord> = self
                .watches
                .borrow()
                .get(&id)
                .map(|w| {
                    changes
                        .iter()
                        .filter(|c| c.kind == Kind::File && c.change != "removed")
                        .filter_map(|c| w.grant.resolve(&c.path).ok().and_then(|at| self.record_at(&w.grant.folder, &at)))
                        .collect()
                })
                .unwrap_or_default();
            if pending.is_empty() {
                self.post_changes(&id, &handle, &changes);
                continue;
            }
            let host = self.clone();
            wasm_bindgen_futures::spawn_local(async move {
                for record in &pending {
                    let mut tries = 0;
                    // A presence question, asked as one (`B-153` H8): the whole
                    // file read up to 60 times only to learn it was there.
                    while !host.writer.closure_held_awaited(&record.content).await && tries < 60 {
                        tries += 1;
                        crate::shell::dom::programs::sleep_ms(1000).await;
                    }
                    if tries == 60 {
                        tracing::info!(watch = %id, "x-fs: a changed file's bytes did not arrive in 60 s; announcing anyway");
                    }
                }
                host.post_changes(&id, &handle, &changes);
            });
        }
    }

    fn post_changes(&self, id: &str, handle: &str, changes: &[app_fs::ChangeOut]) {
        {
            let msg = js_sys::Object::new();
            set(&msg, "source", &JsValue::from_str("entity-host"));
            set(&msg, "type", &JsValue::from_str(app_fs::MSG_CHANGED));
            set(&msg, "watch", &JsValue::from_str(&id));
            set(&msg, "handle", &JsValue::from_str(&handle));
            let items = js_sys::Array::new();
            for c in changes {
                let o = js_sys::Object::new();
                set(&o, "path", &JsValue::from_str(&c.path));
                set(&o, "kind", &JsValue::from_str(c.kind.as_str()));
                set(&o, "change", &JsValue::from_str(c.change));
                set(&o, "version", &c.version.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
                if let Some(from) = &c.from {
                    set(&o, "from", &JsValue::from_str(from));
                }
                if let Some(to) = &c.to {
                    set(&o, "to", &JsValue::from_str(to));
                }
                if let Some(why) = c.why {
                    set(&o, "why", &JsValue::from_str(why));
                }
                if let Some(name) = &c.name {
                    set(&o, "name", &JsValue::from_str(name));
                }
                items.push(&o);
            }
            set(&msg, "items", &items);
            let _ = self.frame.set_attribute("data-app-fs-notices", &bump(&self.frame, "data-app-fs-notices"));
            self.post(&msg, None);
        }
    }

    // ── the picker (§5) ────────────────────────────────────────────────────

    fn start_pick(self: &Rc<Self>, data: &JsValue) {
        let kind = match field(data, "kind").and_then(|v| v.as_string()).as_deref() {
            Some("folder") => PickKind::Folder,
            Some("open") => PickKind::Open,
            Some("save") => PickKind::Save,
            _ => {
                let msg = self.reply(app_fs::MSG_PICK, data);
                self.refuse(&msg, &Reason::BadRequest);
                self.post(&msg, None);
                return;
            }
        };
        let asked = field(data, "mode").and_then(|v| v.as_string()).and_then(|m| Mode::parse(&m)).unwrap_or(Mode::Read);
        let mode = if kind == PickKind::Save { Mode::Write } else { asked };
        let accept = field(data, "accept")
            .and_then(|v| v.dyn_into::<js_sys::Array>().ok())
            .map(|a| a.iter().filter_map(|x| x.as_string()).map(|s| s.trim_start_matches('.').to_lowercase()).collect())
            .unwrap_or_default();
        // §5 one question per app: a second pick replaces the first.
        if let Some(old) = self.pick.borrow_mut().take() {
            if !old.handoff {
                self.answer_cancelled(&old.id);
            }
        }
        let name = field(data, "name").and_then(|v| v.as_string()).unwrap_or_default();
        set_input(&self.ui.name, &name);
        let why = field(data, "why").and_then(|v| v.as_string()).unwrap_or_default();
        let app = self.source.app_name.clone();
        let place = t("files.place_hub", &[]);
        util::set_text(
            &self.ui.title,
            &match kind {
                PickKind::Folder => t("appfs.pick_folder", &[("app", &app)]),
                PickKind::Open => t("appfs.pick_open", &[("app", &app)]),
                PickKind::Save => t("appfs.pick_save", &[("app", &app)]),
            },
        );
        let reach = match mode {
            Mode::Write => t("appfs.reach_write", &[("app", &app), ("place", &place)]),
            Mode::Read => t("appfs.reach_read", &[("app", &app), ("place", &place)]),
        };
        util::set_text(&self.ui.why, &if why.is_empty() { reach } else { format!("{why} \u{2014} {reach}") });
        // §5: only a save pick that says it can report `where: 'device'`.
        let device = kind == PickKind::Save && field(data, "device").and_then(|v| v.as_bool()) == Some(true);
        *self.pick.borrow_mut() = Some(Pick { id: field(data, "id").unwrap_or(JsValue::NULL), kind, mode, accept, folder: None, at: String::new(), replace: None, device, handoff: false });
        let _ = self.ui.overlay.remove_attribute("hidden");
        let _ = self.frame.set_attribute("data-app-fs-picking", "1");
        self.enter_root(kind);
    }

    /// ⭐ **`x-request-file`, answered with this picker** (`B-242`). The app asked
    /// for a file on the older `x-files` contract; it used to light up the
    /// player's *Send a file* and wait for the person to find it. Now the
    /// person's files open over the app, with *From this device…* as one
    /// choice — `input` is the player's device chooser, and the tap on that
    /// button is the gesture it needs. `accept` is the request's own hint
    /// (`.csv,.txt`).
    pub fn start_handoff(self: &Rc<Self>, accept: Option<&str>, input: Option<web_sys::Element>) {
        if let Some(old) = self.pick.borrow_mut().take() {
            if !old.handoff {
                self.answer_cancelled(&old.id);
            }
        }
        *self.handoff_input.borrow_mut() = input;
        let accept = accept
            .map(|a| a.split(',').map(|x| x.trim().trim_start_matches('.').to_lowercase()).filter(|x| !x.is_empty() && !x.contains('/')).collect())
            .unwrap_or_default();
        set_input(&self.ui.name, "");
        let app = self.source.app_name.clone();
        util::set_text(&self.ui.title, &t("appfs.pick_open", &[("app", &app)]));
        util::set_text(&self.ui.why, &t("appfs.handoff_why", &[("app", &app)]));
        *self.pick.borrow_mut() = Some(Pick {
            id: JsValue::NULL,
            kind: PickKind::Open,
            mode: Mode::Read,
            accept,
            folder: None,
            at: String::new(),
            replace: None,
            device: false,
            handoff: true,
        });
        let _ = self.ui.overlay.remove_attribute("hidden");
        let _ = self.frame.set_attribute("data-app-fs-picking", "1");
        self.enter_root(PickKind::Open);
    }

    /// A handoff's file chosen: read it and send it as `x-file` — the shape the
    /// player's own chooser sends.
    fn send_handoff(self: &Rc<Self>, folder: &str, rel: &str) {
        self.close_pick();
        let Some(record) = self.record_at(folder, rel) else { return };
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let (host, folder) = (self.clone(), folder.to_string());
        wasm_bindgen_futures::spawn_local(async move {
            let size = match person_files::size_of(&host.dispatch, &folder, &record).await {
                Ok(size) => size,
                Err(why) => {
                    tracing::warn!(app = %host.source.app_key, %name, %why, "app file: a picked file could not be read — not sent");
                    return;
                }
            };
            if size > crate::base::bytes::MAX_OFFER_BYTES {
                tracing::warn!(app = %host.source.app_key, %name, size, "app file: a picked file is over the limit — not sent");
                return;
            }
            let bytes = match person_files::read_bytes(&host.dispatch, &folder, &record).await {
                Ok(b) => b,
                Err(why) => {
                    tracing::warn!(app = %host.source.app_key, %name, %why, "app file: a picked file could not be read — not sent");
                    return;
                }
            };
            let buf = js_sys::Uint8Array::from(bytes.as_slice()).buffer();
            let msg = js_sys::Object::new();
            set(&msg, "source", &JsValue::from_str("entity-host"));
            set(&msg, "type", &JsValue::from_str(crate::domain::apps::app_files::MSG_FILE));
            set(&msg, "name", &JsValue::from_str(&name));
            set(&msg, "media_type", &JsValue::from_str(record.media_type.as_deref().unwrap_or("")));
            set(&msg, "data", &buf);
            host.post(&msg, Some(&buf));
            let _ = host.frame.set_attribute("data-app-file-sent-seq", &bump(&host.frame, "data-app-file-sent-seq"));
            tracing::info!(app = %host.source.app_key, %name, "app file: sent from the person's files");
        });
    }

    /// The root of My files, if this profile has one.
    fn root_id(&self) -> Option<String> {
        self.tree_get(&person_files::root_pointer_path(&self.me)).and_then(|e| person_files::root_from_entity(&e))
    }

    /// ⭐ **Open the picker IN My files, as the Files window does** (B-132).
    /// The picker used to open on a list of folders with the name field and
    /// Save hidden, so an app's *Save as* showed no way to save until the
    /// person guessed to click a row — and on a profile that had never
    /// uploaded there was no root to click (operator: *"the save at top level
    /// is all messed up and doesn't show save as"*). A save or folder pick
    /// makes the root if it is missing, exactly as Files' first upload does
    /// (`ensure_root_folder`); an open pick writes nothing and shows the list.
    fn enter_root(self: &Rc<Self>, kind: PickKind) {
        if let Some(root) = self.root_id() {
            if let Some(p) = self.pick.borrow_mut().as_mut() {
                p.folder = Some(root);
            }
            self.render_pick();
            return;
        }
        self.render_pick();
        if kind == PickKind::Open {
            return;
        }
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match person_files::ensure_root_folder(&host.dispatch, &t("files.place_hub", &[])).await {
                Ok(id) => {
                    if let Some(p) = host.pick.borrow_mut().as_mut() {
                        if p.folder.is_none() {
                            p.folder = Some(id);
                            p.at.clear();
                        }
                    }
                    host.render_pick();
                }
                Err(why) => tracing::warn!(%why, "app fs: no root folder for the picker"),
            }
        });
    }

    fn answer_cancelled(&self, id: &JsValue) {
        let msg = js_sys::Object::new();
        set(&msg, "source", &JsValue::from_str("entity-host"));
        set(&msg, "type", &JsValue::from_str(app_fs::MSG_PICKED));
        set(&msg, "id", id);
        self.refuse(&msg, &Reason::Cancelled);
        self.post(&msg, None);
    }

    fn close_pick(&self) {
        *self.pick.borrow_mut() = None;
        self.hide_folder_form();
        let _ = self.ui.overlay.set_attribute("hidden", "");
        let _ = self.frame.remove_attribute("data-app-fs-picking");
    }

    /// The person's folders, `(id, label)`, the root of My files first.
    fn my_folders(&self) -> Vec<(String, String)> {
        let domain = person_files::domain_prefix(&self.me);
        let mut ids: Vec<String> = self
            .tree_list(&domain)
            .into_iter()
            .filter_map(|p| p.strip_prefix(&domain)?.split('/').next().map(str::to_string))
            .filter(|id| person_files::valid_folder_id(id))
            .collect();
        ids.sort();
        ids.dedup();
        let root = self.root_id();
        let mut out: Vec<(String, String)> = ids
            .into_iter()
            .map(|id| {
                let label = if root.as_deref() == Some(id.as_str()) {
                    t("files.place_hub", &[])
                } else {
                    self.folder(&id).map(|(_, l)| l).unwrap_or_else(|_| id.clone())
                };
                (id, label)
            })
            .collect();
        out.sort_by_key(|(id, label)| (root.as_deref() != Some(id.as_str()), label.to_lowercase()));
        out
    }

    fn render_pick(&self) {
        let pick = self.pick.borrow();
        let Some(p) = pick.as_ref() else { return };
        util::clear_children(&self.ui.list);
        let show = |el: &web_sys::Element, on: bool| {
            if on {
                let _ = el.remove_attribute("hidden");
            } else {
                let _ = el.set_attribute("hidden", "");
            }
        };
        show(&self.ui.device, p.device || p.handoff);
        util::set_text(
            &self.ui.device,
            &if p.handoff { t("appfs.from_device", &[]) } else { t("filetransfer.save_to_device", &[]) },
        );
        match &p.folder {
            None => {
                util::set_text(&self.ui.place, &t("files.place_hub", &[]));
                let folders = self.my_folders();
                if folders.is_empty() {
                    util::append(&self.ui.list, &components::empty(&t("files.empty", &[])));
                }
                for (id, label) in folders {
                    let row = components::button_el(&format!("\u{1F4C1} {label}"), ButtonKind::Secondary); // i18n-ignore — a glyph beside an already-localized label
                    util::set_attr(&row, "data-fs-row", "folder");
                    util::set_attr(&row, "data-fs-value", &id);
                    util::append(&self.ui.list, &row);
                }
                show(&self.ui.up, false);
                show(&self.ui.choose, false);
                show(&self.ui.save, false);
                show(&self.ui.name, false);
            }
            Some(folder) => {
                let (snap, label) = self.folder(folder).unwrap_or_default();
                util::set_text(&self.ui.place, &if p.at.is_empty() { label } else { format!("{label} / {}", p.at) });
                let mut any = false;
                // At the top of My files the person's other folders are listed
                // inside it — `file_tree::lift_root`'s shape, so the picker and
                // the Files window show one hierarchy.
                let at_root_top = p.at.is_empty() && self.root_id().as_deref() == Some(folder.as_str());
                if at_root_top {
                    for (id, label) in self.my_folders().into_iter().filter(|(id, _)| id != folder) {
                        any = true;
                        let row = components::button_el(&format!("\u{1F4C1} {label}"), ButtonKind::Secondary); // i18n-ignore — a glyph beside an already-localized label
                        util::set_attr(&row, "data-fs-row", "folder");
                        util::set_attr(&row, "data-fs-value", &id);
                        util::append(&self.ui.list, &row);
                    }
                }
                for (path, node) in snap.iter().filter(|(path, _)| !path.is_empty()) {
                    let child = if p.at.is_empty() { Some(path.as_str()) } else { path.strip_prefix(&format!("{}/", p.at)) };
                    let Some(name) = child.filter(|c| !c.contains('/')) else { continue };
                    any = true;
                    let (glyph, kind) = match node.kind {
                        Kind::Folder => ("\u{1F4C1}", "dir"),
                        Kind::File => ("\u{1F4C4}", "file"),
                    };
                    let row = components::button_el(&format!("{glyph} {name}"), ButtonKind::Secondary);
                    util::set_attr(&row, "data-fs-row", kind);
                    util::set_attr(&row, "data-fs-value", path);
                    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
                    let refused = node.kind == Kind::File
                        && (p.kind == PickKind::Folder || (p.kind == PickKind::Open && !p.accept.is_empty() && !p.accept.contains(&ext)));
                    if refused {
                        util::set_attr(&row, "disabled", "");
                        if p.kind == PickKind::Open {
                            util::set_attr(&row, "title", &t("appfs.not_this_kind", &[("app", &self.source.app_name)]));
                        }
                    }
                    util::append(&self.ui.list, &row);
                }
                if !any {
                    util::append(&self.ui.list, &components::empty(&t("files.empty", &[])));
                }
                show(&self.ui.up, !at_root_top);
                show(&self.ui.choose, p.kind == PickKind::Folder);
                // At the top of My files, Choose grants ALL of it — say so. The
                // bare "Choose this folder" there read as "the folder the app
                // names" beside a line promising "nothing else in My files".
                util::set_text(
                    &self.ui.choose,
                    &if at_root_top { t("appfs.choose_all", &[("place", &t("files.place_hub", &[]))]) } else { t("appfs.choose_folder", &[]) },
                );
                show(&self.ui.save, p.kind == PickKind::Save);
                show(&self.ui.name, p.kind == PickKind::Save);
                let save_label = match &p.replace {
                    Some(target) => t("appfs.replace", &[("name", target.rsplit('/').next().unwrap_or(target))]),
                    None => t("appfs.save_here", &[]),
                };
                util::set_text(&self.ui.save, &save_label);
            }
        }
    }

    /// Mint (or reuse, §3) the grant and answer the pick.
    ///
    /// ⛔ **The grant is KEPT before the handle is answered** (`B-182`). This
    /// used to `writer.put` the grant fire-and-forget and post `MSG_PICKED` in
    /// the same pass. Since `B-178` step 5 a Direct write is the dispatched put
    /// — *kept before it is seen* — so [`Self::grant`]'s synchronous
    /// `location_index` read could not resolve the handle the app had just been
    /// given, and the app's first verb came back `not-granted`. The person saw
    /// their folder refused, picked it again, and the second pick worked
    /// because by then the first write had committed and
    /// [`app_fs::grant_for`]'s §3 reuse found it. Reported from a real session,
    /// 2026-11-21: *"uploaded a folder, opened Code Editor, errors about it not
    /// being shared … reopened the dir I uploaded and it worked."*
    ///
    /// So the answer waits for the write. A refused write is
    /// [`Reason::Unavailable`] — never a handle the app cannot use.
    fn finish(self: &Rc<Self>, folder: &str, root: &str, kind: Kind, size: u64, version: Option<String>) {
        let Some(p) = self.pick.borrow_mut().take() else { return };
        let grant = app_fs::grant_for(&self.grants(), folder, root, kind, p.mode, js_sys::Date::now() as u64);
        let msg = js_sys::Object::new();
        set(&msg, "source", &JsValue::from_str("entity-host"));
        set(&msg, "type", &JsValue::from_str(app_fs::MSG_PICKED));
        set(&msg, "id", &p.id);
        let entity = match grant.to_entity() {
            Ok(e) => e,
            Err(why) => {
                self.refuse(&msg, &Reason::Unavailable(why));
                self.close_pick();
                self.post(&msg, None);
                return;
            }
        };
        // Drawn now: the picker closing is the person's feedback, and it must
        // not wait on the disk. Only the app's answer does.
        let label = self.folder(folder).map(|(_, l)| l).unwrap_or_default();
        let item = self.item(&grant, &label, size, version);
        self.close_pick();
        let (this, path) = (self.clone(), app_fs::grant_path(&self.me, &self.source.app_key, &grant.handle));
        let (app_key, kind_s, mode_s) = (self.source.app_key.clone(), kind.as_str(), grant.mode.as_str());
        crate::adapters::entity::dispatch_ext::run_local(async move {
            match this.dispatch.put(path, entity).await {
                Ok(()) => {
                    set(&msg, "ok", &JsValue::TRUE);
                    set(&msg, "items", &js_sys::Array::of1(&item));
                    tracing::info!(app = %app_key, kind = kind_s, mode = mode_s, "app fs: granted");
                }
                Err(why) => {
                    tracing::warn!(app = %app_key, %why, "app fs: the grant was not kept; the pick is refused");
                    this.refuse(&msg, &Reason::Unavailable(why.to_string()));
                }
            }
            this.post(&msg, None);
        });
    }

    fn on_row(self: &Rc<Self>, kind: &str, value: &str) {
        let (pk, folder, handoff) = {
            let pick = self.pick.borrow();
            let Some(p) = pick.as_ref() else { return };
            (p.kind, p.folder.clone(), p.handoff)
        };
        match (kind, folder) {
            ("folder", _) => {
                if let Some(p) = self.pick.borrow_mut().as_mut() {
                    p.folder = Some(value.to_string());
                    p.at.clear();
                    p.replace = None;
                }
                self.render_pick();
            }
            ("dir", Some(_)) => {
                if let Some(p) = self.pick.borrow_mut().as_mut() {
                    p.at = value.to_string();
                    p.replace = None;
                }
                self.render_pick();
            }
            ("file", Some(folder)) if pk == PickKind::Open && handoff => self.send_handoff(&folder, value),
            ("file", Some(folder)) if pk == PickKind::Open => {
                let node = self.folder(&folder).ok().and_then(|(s, _)| s.get(value).cloned());
                if let Some(n) = node {
                    self.finish(&folder, value, Kind::File, n.size, n.version);
                }
            }
            ("file", Some(_)) if pk == PickKind::Save => {
                let name = value.rsplit('/').next().unwrap_or(value).to_string();
                set_input(&self.ui.name, &name);
                if let Some(p) = self.pick.borrow_mut().as_mut() {
                    p.replace = None;
                }
                self.render_pick();
            }
            _ => {}
        }
    }

    /// *Download* (§5): answer the pick with a one-write handle.
    fn on_device(self: &Rc<Self>) {
        if self.pick.borrow().as_ref().is_some_and(|p| p.handoff) {
            self.close_pick();
            let input = self.handoff_input.borrow().clone();
            if let Some(el) = input.and_then(|i| i.dyn_into::<web_sys::HtmlElement>().ok()) {
                if let Err(why) = util::show_file_picker(&el) {
                    tracing::warn!(app = %self.source.app_key, %why, "app file: the device chooser was refused");
                }
            }
            return;
        }
        let name = input_of(&self.ui.name).trim().to_string();
        if name.is_empty() || name.contains('/') || !app_fs::valid_rel(&name) {
            let _ = self.ui.name.set_attribute("aria-invalid", "true");
            return;
        }
        let _ = self.ui.name.remove_attribute("aria-invalid");
        let Some(p) = self.pick.borrow_mut().take() else { return };
        let handle = format!("device-{}", app_fs::mint_handle());
        self.device_saves.borrow_mut().insert(handle.clone(), name.clone());
        let item = js_sys::Object::new();
        set(&item, "handle", &JsValue::from_str(&handle));
        set(&item, "name", &JsValue::from_str(&name));
        set(&item, "kind", &JsValue::from_str("file"));
        set(&item, "mode", &JsValue::from_str("write"));
        set(&item, "version", &JsValue::NULL);
        set(&item, "where", &JsValue::from_str("device"));
        let msg = js_sys::Object::new();
        set(&msg, "source", &JsValue::from_str("entity-host"));
        set(&msg, "type", &JsValue::from_str(app_fs::MSG_PICKED));
        set(&msg, "id", &p.id);
        set(&msg, "ok", &JsValue::TRUE);
        set(&msg, "items", &js_sys::Array::of1(&item));
        self.close_pick();
        self.post(&msg, None);
    }

    fn on_save(self: &Rc<Self>) {
        let (folder, at, armed) = {
            let pick = self.pick.borrow();
            let Some(p) = pick.as_ref() else { return };
            let Some(folder) = p.folder.clone() else { return };
            (folder, p.at.clone(), p.replace.clone())
        };
        let name = input_of(&self.ui.name).trim().to_string();
        if name.is_empty() || name.contains('/') || !app_fs::valid_rel(&name) {
            let _ = self.ui.name.set_attribute("aria-invalid", "true");
            return;
        }
        let _ = self.ui.name.remove_attribute("aria-invalid");
        let target = if at.is_empty() { name } else { format!("{at}/{name}") };
        let existing = self.folder(&folder).ok().and_then(|(s, _)| s.get(&target).cloned());
        match existing {
            Some(n) if n.kind == Kind::Folder => {
                let _ = self.ui.name.set_attribute("aria-invalid", "true");
            }
            // §5: a save onto a name already there MUST ask the person first.
            Some(n) if armed.as_deref() != Some(target.as_str()) => {
                let _ = n;
                if let Some(p) = self.pick.borrow_mut().as_mut() {
                    p.replace = Some(target);
                }
                self.render_pick();
            }
            Some(n) => self.finish(&folder, &target, Kind::File, n.size, n.version),
            None => self.finish(&folder, &target, Kind::File, 0, None),
        }
    }

    /// *New folder*: draw the name field (or, already drawn, make the folder
    /// with what is typed). Enter in the field and *Create* make it too.
    fn on_new_folder(self: &Rc<Self>) {
        if self.ui.dirname.has_attribute("hidden") {
            set_input(&self.ui.dirname, "");
            let _ = self.ui.dirname.remove_attribute("hidden");
            let _ = self.ui.dirmake.remove_attribute("hidden");
            if let Some(i) = self.ui.dirname.dyn_ref::<web_sys::HtmlElement>() {
                util::focus_in_place(i);
            }
            return;
        }
        self.make_folder();
    }

    fn hide_folder_form(&self) {
        let _ = self.ui.dirname.set_attribute("hidden", "");
        let _ = self.ui.dirmake.set_attribute("hidden", "");
    }

    /// Make the folder the name field names — *New folder* when it is empty,
    /// numbered past one that exists. A `/` cannot be typed into a name: it
    /// would make a folder inside a folder the person never asked for.
    fn make_folder(self: &Rc<Self>) {
        let typed = input_of(&self.ui.dirname).replace('/', " ").trim().to_string();
        self.hide_folder_form();
        let (folder, at) = {
            let pick = self.pick.borrow();
            let Some(p) = pick.as_ref() else { return };
            (p.folder.clone(), p.at.clone())
        };
        let label = if typed.is_empty() { t("files.new_folder", &[]) } else { typed };
        match folder {
            None => {
                let host = self.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    match person_files::create_folder(&host.dispatch, &label).await {
                        Ok(made) => host.on_row("folder", &made.id),
                        Err(why) => tracing::warn!(%why, "app fs: new folder not made"),
                    }
                });
            }
            // ⛔ Awaited, like the arm above and for the same reason (`B-182`):
            // `on_row` navigates into the new directory and re-renders off
            // `self.folder(…)`, a synchronous `location_index` read, which since
            // `B-178` step 5 cannot see a dispatched write from this pass. Made
            // fire-and-forget, the folder the person just named rendered as
            // not there.
            Some(folder) => {
                let (snap, _) = self.folder(&folder).unwrap_or_default();
                let base = if at.is_empty() { label.clone() } else { format!("{at}/{label}") };
                let mut path = base.clone();
                let mut n = 2;
                while snap.contains_key(&path) {
                    path = format!("{base} {n}");
                    n += 1;
                }
                let Ok(dir) = person_files::directory_entity() else {
                    tracing::warn!("app fs: new folder not made — the directory entity did not encode");
                    return;
                };
                let (host, at_path) = (self.clone(), person_files::file_path(&self.me, &folder, &path));
                wasm_bindgen_futures::spawn_local(async move {
                    match host.dispatch.put(at_path, dir).await {
                        Ok(()) => host.on_row("dir", &path),
                        Err(why) => tracing::warn!(%why, "app fs: new folder not kept"),
                    }
                });
            }
        }
    }

    fn on_up(self: &Rc<Self>) {
        let root = self.root_id();
        if let Some(p) = self.pick.borrow_mut().as_mut() {
            p.replace = None;
            match p.at.rsplit_once('/') {
                Some((parent, _)) => p.at = parent.to_string(),
                None if !p.at.is_empty() => p.at.clear(),
                // A top-level folder's parent is My files, where it is listed.
                None if root.is_some() && p.folder != root => p.folder = root,
                None => p.folder = None,
            }
        }
        self.render_pick();
    }

    fn on_choose(self: &Rc<Self>) {
        let target = self.pick.borrow().as_ref().and_then(|p| p.folder.clone().map(|f| (f, p.at.clone())));
        if let Some((folder, at)) = target {
            self.finish(&folder, &at, Kind::Folder, 0, None);
        }
    }

    fn on_cancel(&self) {
        let pick = self.pick.borrow().as_ref().map(|p| (p.id.clone(), p.handoff));
        match pick {
            // EMBEDDING §8: a cancelled `x-request-file` sends nothing.
            Some((_, true)) => self.close_pick(),
            Some((id, false)) => {
                self.close_pick();
                self.answer_cancelled(&id);
            }
            None => {}
        }
    }

    fn wire(self: &Rc<Self>, ctx: &util::DomCtx) {
        let weak = Rc::downgrade(self);
        let with = move |f: fn(&Rc<FsHost>)| {
            let weak = weak.clone();
            move |_ev: web_sys::Event| {
                if let Some(h) = weak.upgrade() {
                    f(&h)
                }
            }
        };
        ctx.listen(&self.ui.choose, "click", with(|h| h.on_choose()));
        ctx.listen(&self.ui.save, "click", with(|h| h.on_save()));
        ctx.listen(&self.ui.device, "click", with(|h| h.on_device()));
        ctx.listen(&self.ui.newdir, "click", with(|h| h.on_new_folder()));
        ctx.listen(&self.ui.dirmake, "click", with(|h| h.make_folder()));
        ctx.listen(&self.ui.dirname, "keydown", {
            let weak = Rc::downgrade(self);
            move |ev| {
                let key = ev.dyn_ref::<web_sys::KeyboardEvent>().map(|k| k.key());
                let Some(h) = weak.upgrade() else { return };
                match key.as_deref() {
                    Some("Enter") => h.make_folder(),
                    // Escape closes the form, not the whole pick.
                    Some("Escape") => {
                        ev.stop_propagation();
                        h.hide_folder_form();
                    }
                    _ => {}
                }
            }
        });
        ctx.listen(&self.ui.up, "click", with(|h| h.on_up()));
        let cancel = self.ui.overlay.query_selector("[data-field=\"app-fs-cancel\"]").ok().flatten();
        if let Some(cancel) = cancel {
            ctx.listen(&cancel, "click", with(|h| h.on_cancel()));
        }
        ctx.listen(&self.ui.overlay, "keydown", {
            let weak = Rc::downgrade(self);
            move |ev| {
                let esc = ev.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape");
                if let (true, Some(h)) = (esc, weak.upgrade()) {
                    h.on_cancel();
                }
            }
        });
        ctx.listen(&self.ui.list, "click", {
            let weak = Rc::downgrade(self);
            move |ev| {
                let row = ev
                    .target()
                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                    .and_then(|el| el.closest("[data-fs-row]").ok().flatten());
                let (Some(row), Some(h)) = (row, weak.upgrade()) else { return };
                if row.has_attribute("disabled") {
                    return;
                }
                let kind = row.get_attribute("data-fs-row").unwrap_or_default();
                let value = row.get_attribute("data-fs-value").unwrap_or_default();
                h.on_row(&kind, &value);
            }
        });
    }
}

fn build_picker(ctx: &util::DomCtx, stage: &web_sys::Element) -> PickerUi {
    let overlay = util::create_element_with_class("div", "gm-fs-picker"); // i18n-ignore — CSS class name
    util::set_attr(&overlay, "data-field", "app-fs-picker");
    util::set_attr(&overlay, "role", "dialog");
    util::set_attr(&overlay, "hidden", "");
    let title = util::create_element_with_class("div", "gm-fs-title"); // i18n-ignore — CSS class name
    let why = util::create_element_with_class("div", "gm-fs-why"); // i18n-ignore — CSS class name
    let place = util::create_element_with_class("div", "gm-fs-place"); // i18n-ignore — CSS class name
    util::set_attr(&place, "data-field", "app-fs-place");
    let list = util::create_element_with_class("div", "gm-fs-list"); // i18n-ignore — CSS class name
    util::set_attr(&list, "data-field", "app-fs-list");
    let actions = util::create_element_with_class("div", "gm-fs-actions"); // i18n-ignore — CSS class name
    let up = components::button_el(&t("entitytree.up", &[]), ButtonKind::Small);
    util::set_attr(&up, "data-field", "app-fs-up");
    let newdir = components::button_el(&t("files.new_folder", &[]), ButtonKind::Small);
    util::set_attr(&newdir, "data-field", "app-fs-new-folder");
    let dirname = components::text_input(ctx, "app-fs-new-folder-name", "", &t("files.new_folder_here", &[]));
    util::set_attr(&dirname, "data-field", "app-fs-new-folder-name");
    util::set_attr(&dirname, "hidden", "");
    let dirmake = components::button_el(&t("btn.create", &[]), ButtonKind::Small);
    util::set_attr(&dirmake, "data-field", "app-fs-new-folder-create");
    util::set_attr(&dirmake, "hidden", "");
    let name = components::text_input(ctx, "app-fs-name", "", &t("label.name", &[]));
    util::set_attr(&name, "data-field", "app-fs-name");
    let save = components::button_el(&t("appfs.save_here", &[]), ButtonKind::Primary);
    util::set_attr(&save, "data-field", "app-fs-save");
    let choose = components::button_el(&t("appfs.choose_folder", &[]), ButtonKind::Primary);
    util::set_attr(&choose, "data-field", "app-fs-choose");
    let device = components::button_el(&t("filetransfer.save_to_device", &[]), ButtonKind::Secondary);
    util::set_attr(&device, "data-field", "app-fs-device");
    util::set_attr(&device, "hidden", "");
    let cancel = components::button_el(&t("btn.cancel", &[]), ButtonKind::Secondary);
    util::set_attr(&cancel, "data-field", "app-fs-cancel");
    for el in [&up, &newdir, &dirname, &dirmake, &name, &save, &device, &choose, &cancel] {
        util::append(&actions, el);
    }
    for el in [&title, &why, &place, &list, &actions] {
        util::append(&overlay, el);
    }
    util::append(stage, &overlay);
    PickerUi { overlay, title, why, place, list, name, choose, save, newdir, dirname, dirmake, up, device }
}

fn entry_js(e: &app_fs::EntryOut) -> js_sys::Object {
    let o = js_sys::Object::new();
    set(&o, "name", &JsValue::from_str(&e.name));
    set(&o, "path", &JsValue::from_str(&e.path));
    set(&o, "kind", &JsValue::from_str(e.kind.as_str()));
    set(&o, "size", &JsValue::from_f64(e.size as f64));
    set(&o, "mtime", &JsValue::from_f64(e.mtime as f64));
    set(&o, "version", &e.version.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
    set(&o, "media", &JsValue::from_str(&e.media));
    o
}

/// `data` as bytes: an `ArrayBuffer` / typed array, or a `Blob` (read once).
///
/// ⛔ **The size is checked before a byte is copied into wasm** (`B-153` H8): a
/// `Blob`'s `size` and a typed array's `length` are free, and the copy of a
/// 1.5 GiB Blob was what killed the shell — the write's own limit
/// ([`crate::base::bytes::MAX_OFFER_BYTES`], refused as `quota`, as the write
/// refuses it) only ran after it.
async fn bytes_from(v: JsValue) -> Result<Vec<u8>, Reason> {
    let admit = |n: f64| if n > crate::base::bytes::MAX_OFFER_BYTES as f64 { Err(Reason::Quota) } else { Ok(()) };
    if let Some(blob) = v.dyn_ref::<web_sys::Blob>() {
        admit(blob.size())?;
        let buf = wasm_bindgen_futures::JsFuture::from(blob.array_buffer())
            .await
            .map_err(|_| Reason::Unavailable("the Blob could not be read".into()))?; // i18n-ignore — a refusal detail for the log
        let bytes = js_sys::Uint8Array::new(&buf);
        admit(bytes.length() as f64)?;
        return Ok(bytes.to_vec());
    }
    let bytes = crate::shell::dom::games::bytes_of(&v).ok_or(Reason::BadRequest)?;
    admit(bytes.length() as f64)?;
    Ok(bytes.to_vec())
}

fn set_input(el: &web_sys::Element, value: &str) {
    if let Some(input) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        input.set_value(value);
    }
}

fn input_of(el: &web_sys::Element) -> String {
    el.dyn_ref::<web_sys::HtmlInputElement>().map(|i| i.value()).unwrap_or_default()
}

fn bump(frame: &web_sys::HtmlIFrameElement, attr: &str) -> String {
    let n = frame.get_attribute(attr).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).wrapping_add(1);
    n.to_string()
}

fn field(v: &JsValue, k: &str) -> Option<JsValue> {
    js_sys::Reflect::get(v, &JsValue::from_str(k)).ok().filter(|v| !v.is_undefined())
}

fn set(o: &js_sys::Object, k: &str, v: &JsValue) {
    let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), v);
}
