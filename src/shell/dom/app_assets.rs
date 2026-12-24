//! The player's half of [`crate::domain::apps::assets`]: answer an app's `x-asset-get`.
//!
//! i18n-ignore-file — every string here is a refusal DETAIL that travels to the
//! app (which branches on the stable `reason` code, never on prose) and to the
//! log. Nothing in this file renders text a person reads.
//!
//! Every decision this makes is in `apps::assets` and gated natively (admission,
//! key validity, index decoding, what is missing, reassembly and its length
//! check). This file only sequences them against a live frame, a writer handle
//! and, when the app came from a publisher's origin, the network.
//!
//! ## One currency check per bundle, before the first answer
//!
//! A bundle's index is the only mutable thing in it (module doc over there). On
//! mount the player asks the origin once whether the held index is current,
//! **and holds requests until that settles** rather than answering from a copy
//! that may be one publish old. Two reasons, and the second decides it:
//!
//! - it is one small request, so the wait is short;
//! - an app reads *related* keys (an index file, then the files it names), and
//!   answering the first from the old index and the rest from the new one would
//!   hand a running program an inconsistent bundle. So a session reads **one**
//!   index, fixed at mount; a republish reaches the next launch.
//!
//! An origin that does not answer leaves the held copy in use (D24's corollary:
//! an outage must not turn into a missing app). No held copy and no answer is
//! `unavailable`, never `not-found` — those are different facts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use wasm_bindgen::JsValue;

use crate::domain::apps::assets::{self, AssetIndex, AssetSource, Refusal};
use crate::domain::apps::datasets::{DatasetIndex, IndexBinding};
use crate::domain::content_site::foreign_cache::{self, Currency, ForeignArtifact};
use crate::adapters::entity::peers::Peers;
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::dispatch_ext::DispatchExt;

enum BundleState {
    /// The currency check is in flight. Requests wait here.
    Settling(Vec<Pending>),
    Ready(Rc<AssetIndex>),
    Failed(Refusal),
}

struct Pending {
    id: JsValue,
    bundle: String,
    key: String,
}

/// Owns the bundle states for one running app. Held by the player's message
/// closure, so it lives exactly as long as the frame does.
pub struct AssetHost {
    source: AssetSource,
    writer: DispatchHandle,
    frame: web_sys::HtmlIFrameElement,
    bundles: RefCell<HashMap<String, BundleState>>,
    /// The window the app runs in — what the System Monitor charges its data to.
    window: crate::shell::windowing::window::WindowId,
}

impl AssetHost {
    /// Build the host for `source` and start each bundle's currency check.
    /// `None` when the app declares no bundles — it then sees exactly the host
    /// it always had.
    pub fn mount(
        peers: &Peers,
        me: &str,
        source: AssetSource,
        frame: &web_sys::HtmlIFrameElement,
        window: crate::shell::windowing::window::WindowId,
    ) -> Option<Rc<Self>> {
        if source.bundles.is_empty() {
            return None;
        }
        let Some(writer) = peers.dispatch_handle(me) else {
            tracing::warn!(peer = %me, app = %source.app_id, "app assets: no writer handle — every request will be refused");
            return None;
        };
        let host = Rc::new(Self {
            source: source.clone(),
            writer,
            frame: frame.clone(),
            bundles: RefCell::new(HashMap::new()),
            window,
        });
        for binding in &source.bundles {
            let bundle = binding.name.clone();
            // ⭐⭐ **§2.3's bindings split here, and the pinned arm has no
            // currency question at all** — the release named this index by a
            // content hash, so *"I hold it"* IS *"I hold the current one"*
            // (increment 5's deletion of `ForeignArtifact::AppAssetIndex` for
            // this shape, and D24's exempt case). The legacy arm names a tree
            // path, which can move under a reader, so it keeps its one check
            // per launch.
            if let IndexBinding::Pinned(hash) = binding.index {
                mount_pinned(&host, &source, bundle.clone(), hash);
                continue;
            }
            let what = ForeignArtifact::AppAssetIndex {
                peer: source.apps_peer.clone(),
                set: source.set.clone(),
                id: source.app_id.clone(),
                bundle: bundle.clone(),
            };
            // The held index is read with an await, in the task: an asset index
            // is far over the large-body line (eterm's names 48,571 files), so it
            // is on disk, and a synchronous read of it answered "no index for
            // this bundle in this profile's tree" (`B-153`).
            let index_path = what.store_path();
            host.bundles.borrow_mut().insert(bundle.clone(), BundleState::Settling(Vec::new()));
            match &source.origin {
                None => {
                    let host = host.clone();
                    let bundle = bundle.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        let state = match held_asset_index(&host, &bundle, &index_path).await {
                            Some(i) => BundleState::Ready(i),
                            None => BundleState::Failed(Refusal::Unavailable(
                                "no index for this bundle in this profile's tree, and no origin to ask".into(),
                            )),
                        };
                        report_settled(&host.source, &bundle, "local", &state);
                        host.settle(&bundle, state);
                    });
                }
                Some(origin) => {
                    let held = foreign_cache::held_hash_at(&peers.folder_peer(me), &what);
                    let host = host.clone();
                    let origin = origin.clone();
                    let bundle = bundle.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        let held_index = held_asset_index(&host, &bundle, &index_path).await;
                        let src = crate::domain::content_site::http_poll::FetchBinSource;
                        let outcome = foreign_cache::ensure_current(&src, &host.writer, held, &origin, &what, entity_sdk::exchange::Trigger::Need).await;
                        let (state, how) = match outcome {
                            Currency::Fetched(ent) => match AssetIndex::from_entity(&ent) {
                                Ok(i) => (BundleState::Ready(Rc::new(i)), "fetched"),
                                Err(e) => (BundleState::Failed(Refusal::Unreadable(e.to_string())), "fetched-unreadable"),
                            },
                            Currency::Unchanged => match held_index {
                                Some(i) => (BundleState::Ready(i), "current"),
                                None => (
                                    BundleState::Failed(Refusal::Unreadable("the held index is current and unreadable".into())),
                                    "current-unreadable",
                                ),
                            },
                            Currency::NotKept(e) => match held_index {
                                Some(i) => (BundleState::Ready(i), "not-kept-held-copy"),
                                None => (BundleState::Failed(Refusal::Unavailable(e)), "not-kept"),
                            },
                            // Not reachable for an asset index (`ForeignArtifact::signed_key`
                            // is `None` for it); if it ever is, the root said not bound.
                            Currency::Unbound => (BundleState::Failed(Refusal::NotFound), "unbound"),
                            // A timer's answer; an app opening asks on need, so never here.
                            Currency::NotLooked => match held_index {
                                Some(i) => (BundleState::Ready(i), "not-looked-held-copy"),
                                None => (BundleState::Failed(Refusal::Unavailable("not looked".into())), "not-looked"),
                            },
                            // The held copy stands whatever the source's outcome.
                            // Without one: what the source chose (absent, or a
                            // pointer whose body it withholds, DX §20-1) is
                            // *withheld*; bytes that came and did not decode are
                            // *unreadable*; the rest is *unreachable*.
                            Currency::Unavailable(o) => match held_index {
                                Some(i) => (BundleState::Ready(i), "origin-silent-held-copy"),
                                None if o.is_terminal() => (BundleState::Failed(Refusal::NotFound), "withheld"),
                                None => {
                                    let words = crate::domain::content_site::foreign_cache::outcome_words(&o);
                                    match o {
                                        entity_sdk::exchange::AttemptOutcome::Unreadable(_) => {
                                            (BundleState::Failed(Refusal::Unreadable(words)), "unreadable")
                                        }
                                        _ => (BundleState::Failed(Refusal::Unavailable(words)), "unreachable"),
                                    }
                                }
                            },
                        };
                        report_settled(&host.source, &bundle, how, &state);
                        host.settle(&bundle, state);
                    });
                }
            }
        }
        Some(host)
    }

    /// The bundle names to advertise in `init`.
    pub fn bundle_names(&self) -> Vec<String> {
        self.source.names()
    }

    /// Handle one `x-asset-get` from the frame. Always answers.
    pub fn handle_get(self: &Rc<Self>, data: &JsValue) {
        let field = |k: &str| js_sys::Reflect::get(data, &JsValue::from_str(k)).ok();
        let id = field("id").unwrap_or(JsValue::NULL);
        let bundle = field("bundle").and_then(|v| v.as_string());
        let key = field("key").and_then(|v| v.as_string());
        if let Err(refusal) = assets::admit(&self.source.names(), bundle.as_deref(), key.as_deref()) {
            self.reply(&id, bundle.as_deref().unwrap_or(""), key.as_deref().unwrap_or(""), Err(refusal));
            return;
        }
        let (bundle, key) = (bundle.unwrap_or_default(), key.unwrap_or_default());
        let ready = {
            let mut states = self.bundles.borrow_mut();
            match states.get_mut(&bundle) {
                Some(BundleState::Ready(i)) => Ok(i.clone()),
                Some(BundleState::Failed(r)) => Err(Some(r.clone())),
                Some(BundleState::Settling(waiting)) => {
                    waiting.push(Pending { id: id.clone(), bundle: bundle.clone(), key: key.clone() });
                    Err(None)
                }
                // `admit` passed, so the bundle is declared, and `mount` made a
                // state for every declared bundle.
                None => Err(Some(Refusal::NotDeclared)),
            }
        };
        match ready {
            Ok(index) => self.serve(index, id, bundle, key),
            Err(Some(refusal)) => self.reply(&id, &bundle, &key, Err(refusal)),
            Err(None) => {}
        }
    }

    fn settle(self: &Rc<Self>, bundle: &str, state: BundleState) {
        let waiting = {
            let mut states = self.bundles.borrow_mut();
            let prev = states.insert(bundle.to_string(), state);
            match prev {
                Some(BundleState::Settling(w)) => w,
                _ => Vec::new(),
            }
        };
        for p in waiting {
            self.handle_pending(p);
        }
    }

    fn handle_pending(self: &Rc<Self>, p: Pending) {
        let state = match self.bundles.borrow().get(&p.bundle) {
            Some(BundleState::Ready(i)) => Ok(i.clone()),
            Some(BundleState::Failed(r)) => Err(r.clone()),
            _ => Err(Refusal::Unavailable("bundle did not settle".into())),
        };
        match state {
            Ok(index) => self.serve(index, p.id, p.bundle, p.key),
            Err(r) => self.reply(&p.id, &p.bundle, &p.key, Err(r)),
        }
    }

    fn serve(self: &Rc<Self>, index: Rc<AssetIndex>, id: JsValue, bundle: String, key: String) {
        let Some(entry) = index.entries.get(&key).copied() else {
            self.reply(&id, &bundle, &key, Err(Refusal::NotFound));
            return;
        };
        // Every reply is matched by `id`, so answering after an await is safe.
        let host = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let missing = host.missing_of(&entry).await;
            let out = match (missing, host.source.origin.clone()) {
                (Err(r), _) => Err(r),
                // Held: read the closure with `load` (a chunk may be on disk, not
                // in memory), then resolve it synchronously as before.
                (Ok(m), _) if m.is_empty() => host.resolve_held(&entry).await,
                (Ok(_), None) => Err(Refusal::Unavailable(
                    "the file's bytes are not held and there is no origin to ask".into(),
                )),
                (Ok(_), Some(origin)) => {
                    let src = crate::domain::content_site::http_poll::FetchBinSource;
                    match foreign_cache::ensure_content(&src, &host.writer, &origin, &entry.blob).await {
                        Ok(()) => {
                            let out = host.resolve_held(&entry).await;
                            if let Ok(bytes) = &out {
                                crate::shell::monitor::sampler::note_app_data(host.window, 0.0, bytes.len() as f64);
                            }
                            out
                        }
                        Err(e) => Err(Refusal::Unavailable(e.to_string())),
                    }
                }
            };
            host.reply(&id, &bundle, &key, out);
        });
    }

    /// What of an entry's closure this peer does not hold, **asked with an
    /// await** (`B-175`, `B-72`): the blob is read with `load` (a held blob on
    /// disk reads `None` synchronously, and on the Worker arm every synchronous
    /// read does), each chunk with `content_held`. A blob that is held and
    /// unreadable is an answer, not *missing*, which would refetch over it.
    async fn missing_of(&self, entry: &assets::AssetEntry) -> Result<Vec<entity_hash::Hash>, Refusal> {
        let blob = match self.writer.content_load(&entry.blob).await {
            Ok(Some(b)) => b,
            Ok(None) => return Ok(vec![entry.blob]),
            Err(e) => return Err(Refusal::Unreadable(format!("the file's bytes are held and could not be read: {e}"))),
        };
        let chunks = crate::adapters::storage::blob::chunk_hashes_of(&blob).map_err(Refusal::Unreadable)?;
        let mut missing = Vec::new();
        for ch in chunks {
            // No answer is not *not held*; fetching then is a verified refetch.
            if !self.writer.content_held(&ch).await.unwrap_or(false) {
                missing.push(ch);
            }
        }
        Ok(missing)
    }

    /// An entry's bytes from what this peer holds: the closure is read with
    /// `load` first, so a chunk kept on disk is served, not refused.
    async fn resolve_held(&self, entry: &assets::AssetEntry) -> Result<Vec<u8>, Refusal> {
        let closure = self.writer.load_closure(&entry.blob).await;
        assets::resolve_entry(entry, |h| closure.iter().find(|e| &e.content_hash == h).cloned())
    }

    /// Post the answer, and stamp the frame so a gate can count outcomes
    /// without reading into an opaque-origin document.
    fn reply(&self, id: &JsValue, bundle: &str, key: &str, outcome: Result<Vec<u8>, Refusal>) {
        let msg = js_sys::Object::new();
        let set = |k: &str, v: &JsValue| {
            let _ = js_sys::Reflect::set(&msg, &JsValue::from_str(k), v);
        };
        set("source", &JsValue::from_str("entity-host"));
        set("type", &JsValue::from_str(assets::MSG_ASSET));
        set("id", id);
        set("bundle", &JsValue::from_str(bundle));
        set("key", &JsValue::from_str(key));
        set("ok", &JsValue::from_bool(outcome.is_ok()));
        let transfer = js_sys::Array::new();
        let stamp = match &outcome {
            Ok(bytes) => {
                crate::shell::monitor::sampler::note_app_data(self.window, bytes.len() as f64, 0.0);
                let arr = js_sys::Uint8Array::from(bytes.as_slice());
                let buf = arr.buffer();
                set("size", &JsValue::from_f64(bytes.len() as f64));
                set("data", &buf);
                transfer.push(&buf);
                "data-app-assets-served"
            }
            Err(r) => {
                set("reason", &JsValue::from_str(r.code()));
                tracing::warn!(app = %self.source.app_id, bundle = %bundle, key = %key, reason = r.code(), detail = %r, "app asset: refused");
                let _ = self.frame.set_attribute("data-app-assets-last-refusal", r.code());
                "data-app-assets-refused"
            }
        };
        let n = self
            .frame
            .get_attribute(stamp)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
            .wrapping_add(1);
        let _ = self.frame.set_attribute(stamp, &n.to_string());
        if let Some(cw) = self.frame.content_window() {
            if cw.post_message_with_transfer(&msg, "*", &transfer).is_err() {
                let _ = cw.post_message(&msg, "*");
            }
        }
    }
}

/// **Settle one bundle whose index the RELEASE pinned** (§2.3) — the pinned arm
/// of [`AssetHost::mount`].
///
/// Three facts and no fourth: the index is **held** (serve it now, no network
/// at all), it is **fetchable** by hash from the publisher's origin (one
/// request, verified against the hash, no currency check — D24's exempt case),
/// or it is **neither** (`unavailable`, which is not `not-found`).
///
/// ⛔ **A CHAINED index is refused rather than half-served.**
/// `single_page_as_asset_index` is `None` when the page carries `next`, and the
/// serving edge cannot walk a chain — answering page 1's keys and *not-found*
/// for the rest would hand a running app a bundle that is missing files its
/// publisher shipped.
#[cfg(target_arch = "wasm32")]
fn mount_pinned(
    host: &Rc<AssetHost>,
    source: &AssetSource,
    bundle: String,
    hash: entity_hash::Hash,
) {
    let decode = |e: &entity_entity::Entity| -> Result<Rc<AssetIndex>, Refusal> {
        let page = DatasetIndex::from_entity(e).map_err(|err| Refusal::Unreadable(err.to_string()))?;
        page.single_page_as_asset_index()
            .map(Rc::new)
            .ok_or_else(|| Refusal::Unreadable(
                "the dataset index is chained and this host serves one page".into(),
            ))
    };
    // Read with an await (a dataset index page can be over the large-body line,
    // and then a synchronous read answered "not held", `B-153`); and on the
    // Worker arm no synchronous read can answer at all (`B-72`), so the load
    // is the question there. Not held → fetch from the origin, or say there is
    // none.
    if host.writer.answers_content_sync() && !host.writer.content_has(&hash) && source.origin.is_none() {
        let state = BundleState::Failed(Refusal::Unavailable(PINNED_ABSENT.into()));
        report_settled(source, &bundle, "pinned-absent", &state);
        host.bundles.borrow_mut().insert(bundle, state);
        return;
    }
    host.bundles.borrow_mut().insert(bundle.clone(), BundleState::Settling(Vec::new()));
    let host = host.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let (state, how) = match host.writer.content_load(&hash).await {
            Ok(Some(held)) => match decode(&held) {
                Ok(i) => (BundleState::Ready(i), "pinned-held"),
                Err(r) => (BundleState::Failed(r), "pinned-held"),
            },
            Err(e) => (
                BundleState::Failed(Refusal::Unreadable(format!("the held dataset index could not be read: {e}"))),
                "pinned-held",
            ),
            Ok(None) => match host.source.origin.clone() {
                None => (BundleState::Failed(Refusal::Unavailable(PINNED_ABSENT.into())), "pinned-absent"),
                Some(origin) => {
                    let src = crate::domain::content_site::http_poll::FetchBinSource;
                    match foreign_cache::ensure_content_entity(&src, &host.writer, &origin, &hash).await {
                        Ok(e) => match decode(&e) {
                            Ok(i) => (BundleState::Ready(i), "pinned-fetched"),
                            Err(r) => (BundleState::Failed(r), "pinned-fetched-unreadable"),
                        },
                        Err(e) if e.is_terminal() => (BundleState::Failed(Refusal::NotFound), "pinned-withheld"),
                        Err(e) => (BundleState::Failed(Refusal::Unavailable(e.to_string())), "pinned-unreachable"),
                    }
                }
            },
        };
        report_settled(&host.source, &bundle, how, &state);
        host.settle(&bundle, state);
    });
}

/// The asset index this profile holds for `bundle` at `path`, read with an await
/// (it is large, and on disk). `None` = not held, or held and unreadable (said).
async fn held_asset_index(host: &Rc<AssetHost>, bundle: &str, path: &str) -> Option<Rc<AssetIndex>> {
    let entity = match host.writer.load_at(path).await {
        Ok(Some(e)) => e,
        Ok(None) => return None,
        Err(err) => {
            tracing::warn!(app = %host.source.app_id, bundle = %bundle, error = %err, "app assets: held index could not be read");
            return None;
        }
    };
    match AssetIndex::from_entity(&entity) {
        Ok(i) => Some(Rc::new(i)),
        Err(err) => {
            tracing::warn!(app = %host.source.app_id, bundle = %bundle, error = %err, "app assets: held index unreadable");
            None
        }
    }
}

/// One line per bundle per mount, from every arm — a bundle that settled
/// successfully must be as visible as one that did not (D13).
fn report_settled(source: &AssetSource, bundle: &str, how: &str, state: &BundleState) {
    match state {
        BundleState::Ready(i) => tracing::info!(
            app = %source.app_id, bundle = %bundle, how = %how, files = i.entries.len(),
            bytes = i.total_bytes(), "app assets: bundle ready"
        ),
        BundleState::Failed(r) => tracing::warn!(
            app = %source.app_id, bundle = %bundle, how = %how, reason = r.code(), detail = %r,
            "app assets: bundle unavailable"
        ),
        BundleState::Settling(_) => {}
    }
}

/// A pinned dataset index this profile does not hold, with no origin to ask.
const PINNED_ABSENT: &str =
    "the release pins a dataset index this profile does not hold, and there is no origin to fetch it from";
