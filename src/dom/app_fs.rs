//! The player's half of [`crate::app_fs`] — **the person's files, for an app**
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
//! ⚠ **Direct arm only.** Reads are synchronous over the [`WriterHandle`]'s
//! tree, which the Worker proxy does not have — so on `?worker=1` the host
//! offers nothing (`init` carries no `x-fs`, §1's *absent*) and the app falls
//! back to the device, rather than being offered verbs that would all fail.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use wasm_bindgen::{JsCast, JsValue};

use crate::app_fs::{self, Grant, Kind, Mode, Reason, Snapshot};
use crate::dispatch_handle::DispatchHandle;
use crate::dom::components::{self, ButtonKind};
use crate::dom::util;
use crate::i18n::t;
use crate::person_files;
use crate::writer_handle::WriterHandle;

pub use crate::app_fs::FsSource;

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
    /// `None` at the top (the list of the person's folders).
    folder: Option<String>,
    /// The directory inside `folder` being shown.
    at: String,
    /// A save onto this path was pressed once; the second press replaces (§5).
    replace: Option<String>,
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
    up: web_sys::Element,
}

pub struct FsHost {
    me: String,
    source: FsSource,
    writer: WriterHandle,
    dispatch: DispatchHandle,
    frame: web_sys::HtmlIFrameElement,
    ui: PickerUi,
    pick: RefCell<Option<Pick>>,
    watches: RefCell<BTreeMap<String, Watch>>,
    /// The person's whole `files/` domain, subscribed for the frame's life —
    /// what a watch is told from.
    files_watch: crate::window_watch::WindowWatch,
    queue: RefCell<VecDeque<(String, JsValue)>>,
    draining: Cell<bool>,
    /// `(folder, old, new)` for the moves since the last [`Self::poll`], so a
    /// notice can name each end (§6.5).
    moves: RefCell<Vec<(String, String, String)>>,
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
.gm-fs-actions [hidden]{display:none;}";

impl FsHost {
    /// `None` when this profile cannot host `x-fs` here (the Worker arm, or no
    /// route) — the app is then told nothing (§1 *absent*).
    pub fn mount(
        ctx: &util::DomCtx,
        peers: &crate::peers::Peers,
        me: &str,
        source: FsSource,
        frame: &web_sys::HtmlIFrameElement,
        stage: &web_sys::Element,
    ) -> Option<Rc<Self>> {
        let writer = peers.writer_handle_for(me)?;
        if !matches!(writer, WriterHandle::Direct(_)) {
            tracing::info!(app = %source.app_key, "app fs: worker arm — not offered");
            return None;
        }
        let dispatch = peers.dispatch_handle(me)?;
        let mut files_watch = crate::window_watch::WindowWatch::new();
        for prefix in person_files::watch_prefixes(me) {
            peers.watch_prefix(&mut files_watch, me, prefix);
        }
        let ui = build_picker(ctx, stage);
        let host = Rc::new(Self {
            me: me.to_string(),
            source,
            writer,
            dispatch,
            frame: frame.clone(),
            ui,
            pick: RefCell::new(None),
            watches: RefCell::new(BTreeMap::new()),
            files_watch,
            queue: RefCell::new(VecDeque::new()),
            draining: Cell::new(false),
            moves: RefCell::new(Vec::new()),
        });
        host.wire(ctx);
        tracing::info!(app = %host.source.app_key, "app fs: mounted");
        Some(host)
    }

    /// The offer `init` carries (§1): an object, never `true`.
    pub fn offer(&self) -> JsValue {
        let o = js_sys::Object::new();
        set(&o, "v", &JsValue::from_f64(1.0));
        set(&o, "pick", &JsValue::TRUE);
        set(&o, "watch", &JsValue::TRUE);
        set(&o, "label", &JsValue::from_str(&t("files.place_my_files", &[])));
        o.into()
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
        crate::apps::workspace::WorkStore::get(&self.writer, path)
    }

    fn tree_list(&self, prefix: &str) -> Vec<String> {
        crate::apps::workspace::WorkStore::list(&self.writer, prefix)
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
        let (listing, label) = app_fs::listing_from(entries);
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
            Ok((record, node.clone(), offset, length))
        })();
        let (record, node, offset, length) = match prep {
            Ok(x) => x,
            Err(r) => {
                self.refuse(&msg, &r);
                self.post(&msg, None);
                return;
            }
        };
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match person_files::read_bytes(&host.dispatch, &record).await {
                Ok(bytes) => {
                    let size = bytes.len() as f64;
                    let start = if offset < 0.0 { (size + offset).max(0.0) } else { offset.min(size) } as usize;
                    let end = length.map(|l| (start as f64 + l.max(0.0)).min(size) as usize).unwrap_or(bytes.len());
                    let buf = js_sys::Uint8Array::from(&bytes[start..end.max(start)]).buffer();
                    set(&msg, "ok", &JsValue::TRUE);
                    set(&msg, "data", &buf);
                    set(&msg, "offset", &JsValue::from_f64(start as f64));
                    set(&msg, "size", &JsValue::from_f64(size));
                    set(&msg, "eof", &JsValue::from_bool(end >= bytes.len()));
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
                    app_fs::MSG_WRITE => host.write(&data).await,
                    app_fs::MSG_MKDIR => host.mkdir(&data),
                    app_fs::MSG_MOVE => host.move_to(&data),
                    _ => host.remove(&data),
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
        .map_err(|why| if bytes.len() as u64 > crate::file_offer::MAX_OFFER_BYTES { Reason::Quota } else { Reason::Unavailable(why) })?;
        let o = js_sys::Object::new();
        set(&o, "version", &JsValue::from_str(&app_fs::version_of(&record)));
        set(&o, "size", &JsValue::from_f64(record.size as f64));
        let _ = self.frame.set_attribute("data-app-fs-writes", &bump(&self.frame, "data-app-fs-writes"));
        Ok(o)
    }

    fn mkdir(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        grant.writable()?;
        let (snap, _) = self.folder(&grant.folder)?;
        match snap.get(&at) {
            Some(n) if n.kind == Kind::Folder => {}
            Some(_) => return Err(Reason::NotFolder),
            None => {
                let dir = person_files::directory_entity().map_err(Reason::Unavailable)?;
                self.writer.put(person_files::file_path(&self.me, &grant.folder, &at), dir);
            }
        }
        Ok(js_sys::Object::new())
    }

    fn remove(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
        let (grant, at) = self.addressed(data)?;
        grant.writable()?;
        if at == grant.root {
            return Err(Reason::BadPath); // §3: a grant's own root is not the app's to remove
        }
        let (snap, _) = self.folder(&grant.folder)?;
        let node = snap.get(&at).ok_or(Reason::NotFound)?;
        let prefix = person_files::folder_prefix(&self.me, &grant.folder);
        if node.kind == Kind::File {
            self.writer.remove(format!("{prefix}{at}"));
        } else {
            let under = format!("{prefix}{at}/");
            for p in self.tree_list(&under) {
                self.writer.remove(p);
            }
            self.writer.remove(format!("{prefix}{at}"));
        }
        Ok(js_sys::Object::new())
    }

    /// `x-fs-move {at, to}` — the records move, so every file keeps its version
    /// (§6.5), and every app's grant under `at` follows it (§3). Rename in place
    /// (`name`, no `to`) is a MAY and is refused `bad-path` here.
    fn move_to(&self, data: &JsValue) -> Result<js_sys::Object, Reason> {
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
        let same = from_grant.folder == to_grant.folder;
        let (src, _) = self.folder(&from_grant.folder)?;
        let dst = if same { src.clone() } else { self.folder(&to_grant.folder)?.0 };
        let plan = app_fs::plan_move(&src, &at, &dst, &to, same)?;
        let src_prefix = person_files::folder_prefix(&self.me, &from_grant.folder);
        let dst_prefix = person_files::folder_prefix(&self.me, &to_grant.folder);
        let mut moved = Vec::new();
        for (old, new) in &plan {
            if let Some(entity) = self.tree_get(&format!("{src_prefix}{old}")) {
                self.writer.put(format!("{dst_prefix}{new}"), entity);
                moved.push(format!("{src_prefix}{old}"));
            }
        }
        for old in moved {
            self.writer.remove(old);
        }
        // §3: every app's grant under `at` follows it, by the same handle.
        let all = format!("/{}/app/{}/apps/fs/", self.me, crate::app_paths::APP_ID);
        for path in self.tree_list(&all) {
            let Some(g) = self.tree_get(&path).and_then(|e| Grant::from_entity(&e).ok()) else { continue };
            if let Some(next) = app_fs::follow(&g, &from_grant.folder, &at, &to_grant.folder, &to) {
                if let Ok(entity) = next.to_entity() {
                    self.writer.put(path, entity);
                }
            }
        }
        for w in self.watches.borrow_mut().values_mut() {
            if let Some(next) = app_fs::follow(&w.grant, &from_grant.folder, &at, &to_grant.folder, &to) {
                w.grant = next;
            }
        }
        if same {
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
        if self.watches.borrow().is_empty() || !self.files_watch.take_dirty() {
            return;
        }
        let moves = std::mem::take(&mut *self.moves.borrow_mut());
        let mut cache: BTreeMap<String, Option<Snapshot>> = BTreeMap::new();
        let mut out = Vec::new();
        for (id, w) in self.watches.borrow_mut().iter_mut() {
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
                    while person_files::read_bytes(&host.dispatch, record).await.is_err() && tries < 60 {
                        tries += 1;
                        crate::dom::programs::sleep_ms(1000).await;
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
            self.answer_cancelled(&old.id);
        }
        let name = field(data, "name").and_then(|v| v.as_string()).unwrap_or_default();
        set_input(&self.ui.name, &name);
        let why = field(data, "why").and_then(|v| v.as_string()).unwrap_or_default();
        let app = self.source.app_name.clone();
        let place = t("files.place_my_files", &[]);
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
        *self.pick.borrow_mut() = Some(Pick { id: field(data, "id").unwrap_or(JsValue::NULL), kind, mode, accept, folder: None, at: String::new(), replace: None });
        let _ = self.ui.overlay.remove_attribute("hidden");
        let _ = self.frame.set_attribute("data-app-fs-picking", "1");
        self.render_pick();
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
        let root = self
            .tree_get(&person_files::root_pointer_path(&self.me))
            .and_then(|e| person_files::root_from_entity(&e));
        let mut out: Vec<(String, String)> = ids
            .into_iter()
            .map(|id| {
                let label = if root.as_deref() == Some(id.as_str()) {
                    t("files.place_my_files", &[])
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
        match &p.folder {
            None => {
                util::set_text(&self.ui.place, &t("files.place_my_files", &[]));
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
                show(&self.ui.up, true);
                show(&self.ui.choose, p.kind == PickKind::Folder);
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
    fn finish(&self, folder: &str, root: &str, kind: Kind, size: u64, version: Option<String>) {
        let Some(p) = self.pick.borrow_mut().take() else { return };
        let grants = self.grants();
        let grant = match app_fs::existing(&grants, folder, root, kind) {
            Some(g) if g.mode == Mode::Write || p.mode == Mode::Read => g.clone(),
            Some(g) => Grant { mode: Mode::Write, ..g.clone() },
            None => Grant {
                handle: app_fs::mint_handle(),
                folder: folder.to_string(),
                root: root.to_string(),
                kind,
                mode: p.mode,
                granted_at: js_sys::Date::now() as u64,
            },
        };
        let msg = js_sys::Object::new();
        set(&msg, "source", &JsValue::from_str("entity-host"));
        set(&msg, "type", &JsValue::from_str(app_fs::MSG_PICKED));
        set(&msg, "id", &p.id);
        match grant.to_entity() {
            Ok(entity) => {
                self.writer.put(app_fs::grant_path(&self.me, &self.source.app_key, &grant.handle), entity);
                let name = if root.is_empty() {
                    self.folder(folder).map(|(_, l)| l).unwrap_or_default()
                } else {
                    root.rsplit('/').next().unwrap_or(root).to_string()
                };
                let item = js_sys::Object::new();
                set(&item, "handle", &JsValue::from_str(&grant.handle));
                set(&item, "name", &JsValue::from_str(&name));
                set(&item, "kind", &JsValue::from_str(kind.as_str()));
                set(&item, "mode", &JsValue::from_str(grant.mode.as_str()));
                set(&item, "size", &JsValue::from_f64(size as f64));
                set(&item, "version", &version.as_deref().map(JsValue::from_str).unwrap_or(JsValue::NULL));
                set(&msg, "ok", &JsValue::TRUE);
                set(&msg, "items", &js_sys::Array::of1(&item));
                tracing::info!(app = %self.source.app_key, kind = kind.as_str(), mode = grant.mode.as_str(), "app fs: granted");
            }
            Err(why) => self.refuse(&msg, &Reason::Unavailable(why)),
        }
        self.close_pick();
        self.post(&msg, None);
    }

    fn on_row(self: &Rc<Self>, kind: &str, value: &str) {
        let (pk, folder) = {
            let pick = self.pick.borrow();
            let Some(p) = pick.as_ref() else { return };
            (p.kind, p.folder.clone())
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

    fn on_new_folder(self: &Rc<Self>) {
        let (folder, at) = {
            let pick = self.pick.borrow();
            let Some(p) = pick.as_ref() else { return };
            (p.folder.clone(), p.at.clone())
        };
        let label = t("files.new_folder", &[]);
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
            Some(folder) => {
                let (snap, _) = self.folder(&folder).unwrap_or_default();
                let base = if at.is_empty() { label.clone() } else { format!("{at}/{label}") };
                let mut path = base.clone();
                let mut n = 2;
                while snap.contains_key(&path) {
                    path = format!("{base} {n}");
                    n += 1;
                }
                if let Ok(dir) = person_files::directory_entity() {
                    self.writer.put(person_files::file_path(&self.me, &folder, &path), dir);
                }
                self.on_row("dir", &path);
            }
        }
    }

    fn on_up(self: &Rc<Self>) {
        if let Some(p) = self.pick.borrow_mut().as_mut() {
            p.replace = None;
            match p.at.rsplit_once('/') {
                Some((parent, _)) => p.at = parent.to_string(),
                None if !p.at.is_empty() => p.at.clear(),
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
        let id = self.pick.borrow().as_ref().map(|p| p.id.clone());
        if let Some(id) = id {
            self.close_pick();
            self.answer_cancelled(&id);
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
        ctx.listen(&self.ui.newdir, "click", with(|h| h.on_new_folder()));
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
    let name = components::text_input(ctx, "app-fs-name", "", &t("label.name", &[]));
    util::set_attr(&name, "data-field", "app-fs-name");
    let save = components::button_el(&t("appfs.save_here", &[]), ButtonKind::Primary);
    util::set_attr(&save, "data-field", "app-fs-save");
    let choose = components::button_el(&t("appfs.choose_folder", &[]), ButtonKind::Primary);
    util::set_attr(&choose, "data-field", "app-fs-choose");
    let cancel = components::button_el(&t("btn.cancel", &[]), ButtonKind::Secondary);
    util::set_attr(&cancel, "data-field", "app-fs-cancel");
    for el in [&up, &newdir, &name, &save, &choose, &cancel] {
        util::append(&actions, el);
    }
    for el in [&title, &why, &place, &list, &actions] {
        util::append(&overlay, el);
    }
    util::append(stage, &overlay);
    PickerUi { overlay, title, why, place, list, name, choose, save, newdir, up }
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
async fn bytes_from(v: JsValue) -> Result<Vec<u8>, Reason> {
    if let Some(blob) = v.dyn_ref::<web_sys::Blob>() {
        let buf = wasm_bindgen_futures::JsFuture::from(blob.array_buffer())
            .await
            .map_err(|_| Reason::Unavailable("the Blob could not be read".into()))?; // i18n-ignore — a refusal detail for the log
        return Ok(js_sys::Uint8Array::new(&buf).to_vec());
    }
    crate::dom::games::bytes_of(&v).map(|a| a.to_vec()).ok_or(Reason::BadRequest)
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
