//! Boot-time storage-durability hooks (DAG node C5).
//!
//! Three release-scope fixes from the persistence-durability slate
//! (browser-storage-substrate research, charter D16):
//!
//! NOTE: the original C5 framing below predates the IDB-default flip
//! — the default arm is now the **durable main-thread IndexedDB** store
//! (`DurableDirectIdb`), NOT in-memory. The authoritative arm map is
//! [`BootStorageStatus`] in this file; treat it (not this header) as current.
//!
//! - **C5a — [`request_persistent_storage`]**: call `navigator.storage.persist()`
//!   at boot. The durable default tree (IDB main-thread, or Worker+OPFS under
//!   `?worker=1`) *is* durable, but storage is best-effort and evictable
//!   (Safari ~7-day ITP purge + cross-engine LRU) until the origin is granted
//!   *persistent* storage. We never asked. This asks once per boot (idempotent —
//!   checks `persisted()` first). It is an origin-scoped grant, so calling it on
//!   the main thread covers the OPFS that spawned workers use (OPFS is
//!   origin-scoped) AND the main-thread IDB store.
//!
//! - **C5b/C5c — [`show_storage_banner`]**: make the *ephemeral* arms honest.
//!   The durable arms (`DurableDirectIdb` default, `DurableWorker` under
//!   `?worker=1`) get no banner. The in-memory arms — `EphemeralDirect` (no
//!   IDB), `SecondaryTabEphemeral` (a multi-tab non-leader), and the dangerous
//!   silent `DowngradedToDirect` Worker→Direct fallback that orphans a durable
//!   OPFS tree and *looks* wiped (GAP-5 §2.4) — surface a banner (the downgrade
//!   case a stronger, warning-styled one).
//!
//! Reaches `navigator.storage` via `js_sys::Reflect` (same idiom as
//! `opfs_cleanup`) so no `StorageManager` web-sys feature is required.
//!
//! The banner is plain boot-level DOM — a sibling of the loading indicator
//! and the mode class (`main.rs` / `dom::util::set_mode_class`), *not*
//! entity-backed window state. Its dismiss button uses an inline `onclick`
//! (like index.html's "Try Again"), so there is no Rust `Closure` to leak
//! (charter D12 / AP1).

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// C5a — request persistent (non-evictable) storage for this origin.
///
/// Awaited from boot (`spawn_local`). Idempotent: if the origin is already
/// persistent we skip the request. Logs the outcome; never throws, never
/// blocks boot.
///
/// Returns the grant outcome so the caller can make a durable-but-evictable
/// mode honest (D16): `Some(true)` = persistent/eviction-protected,
/// `Some(false)` = best-effort/evictable, `None` = API unavailable (the mode
/// itself then determines durability, e.g. Tauri WebKitGTK).
pub async fn request_persistent_storage() -> Option<bool> {
    // Logged synchronously (before the first await) so the request is
    // observable even if the navigator.storage promise resolves slowly or
    // never (some headless/automation runtimes). The outcome line below
    // follows when/if the promise settles.
    tracing::info!("storage durability: requesting persistent storage (persist())");
    let outcome = try_request().await;
    match outcome {
        Some(true) => tracing::info!(
            "storage durability: origin has persistent storage (eviction-protected)"
        ),
        Some(false) => tracing::warn!(
            "storage durability: persistent storage NOT granted — OPFS/localStorage \
             remain evictable (Safari ITP / cross-engine LRU). Best-effort only."
        ),
        None => tracing::info!(
            "storage durability: navigator.storage.persist() unavailable in this \
             runtime; skipping (mode determines durability)"
        ),
    }
    outcome
}

async fn try_request() -> Option<bool> {
    let global = js_sys::global();
    let navigator = js_sys::Reflect::get(&global, &"navigator".into()).ok()?;
    let storage = js_sys::Reflect::get(&navigator, &"storage".into()).ok()?;
    if storage.is_undefined() || storage.is_null() {
        return None;
    }
    // Already persistent? Don't re-request (avoids any UA prompt).
    if let Some(true) = call_bool_method(&storage, "persisted").await {
        return Some(true);
    }
    call_bool_method(&storage, "persist").await
}

/// Call a zero-arg `StorageManager` method that resolves to a bool
/// (`persist` / `persisted`). Returns `None` if the method is missing or
/// the promise rejects.
async fn call_bool_method(storage: &wasm_bindgen::JsValue, name: &str) -> Option<bool> {
    let f = js_sys::Reflect::get(storage, &name.into()).ok()?;
    let f: js_sys::Function = f.dyn_into().ok()?;
    let promise = f.call0(storage).ok()?;
    let result = JsFuture::from(js_sys::Promise::from(promise)).await.ok()?;
    result.as_bool()
}

/// How durable is this boot's primary tree? Drives the C5b/C5c banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootStorageStatus {
    /// Worker mode bootstrapped — primary tree is OPFS-journaled (durable).
    DurableWorker,
    /// Direct mode with a **main-thread IndexedDB-backed primary** — the
    /// primary tree (settings, window state, content) is durable across
    /// reload via the write-behind IDB journal, independent of any worker.
    /// This is the durable Direct arm (plain browser `?worker=0`, Tauri
    /// WebView). Durable on a normal reload — no "not saved" banner. On an
    /// *abrupt* kill, what is still queued or in its IndexedDB transaction is
    /// lost (core's group commit; the old 250 ms debounce is gone), and
    /// whether an answered write survives an OS crash is unmeasured on every
    /// arm (`PEER-SHEET-2026-11-20-a-…`).
    DurableDirectIdb,
    /// Direct mode chosen up front (`?worker=0`, no Worker support, or
    /// Tauri) with no durable backend — tree is in-memory only.
    EphemeralDirect,
    /// Worker was wanted but bootstrap failed and we fell back to Direct —
    /// the durable OPFS tree (if any) is now orphaned this session.
    DowngradedToDirect,
    /// Another live tab already owns this peer's durable storage (Web Locks
    /// leader election, `crate::adapters::browser::multitab`). We stayed ephemeral Direct
    /// *intentionally* rather than fight for the exclusive OPFS handle. The
    /// owning tab is durable; this one is not — distinct from a storage
    /// failure, so it gets its own specific message.
    SecondaryTabEphemeral,
}

/// C5b/C5c — surface an honest "not saved" banner for the in-memory modes.
///
/// No-op for [`BootStorageStatus::DurableWorker`]. Suppressed under Tauri:
/// the WebView frontend is forced-Direct but has a separate native-backend
/// persistence story (under investigation — see
/// the release-acceptance standards §4), so a browser-storage
/// "not saved" claim would be misleading there.
pub fn show_storage_banner(status: BootStorageStatus, in_tauri: bool) {
    if in_tauri {
        return;
    }
    let (key, bg, border) = match status {
        BootStorageStatus::DurableWorker => return,
        // Durable on a normal reload (IDB journal) — no "not saved" banner,
        // same as Worker mode. The tiny abrupt-kill window is covered by
        // checkpoint-flush on identity ops.
        BootStorageStatus::DurableDirectIdb => return,
        BootStorageStatus::EphemeralDirect => ("durability.ephemeral_direct", "var(--surface-header, #1e1e3e);background:color-mix(in srgb, var(--status-warn, #d8b24a) 18%, var(--surface-header, #1e1e3e))", "var(--status-warn, #9a7d22)"),
        BootStorageStatus::DowngradedToDirect => {
            ("durability.storage_unavailable", "var(--surface-header, #1e1e3e);background:color-mix(in srgb, var(--status-err, #a23a3a) 18%, var(--surface-header, #1e1e3e))", "var(--status-err, #a23a3a)")
        }
        BootStorageStatus::SecondaryTabEphemeral => {
            ("durability.secondary_tab", "var(--surface-header, #1e1e3e);background:color-mix(in srgb, var(--status-warn, #d8b24a) 18%, var(--surface-header, #1e1e3e))", "var(--status-warn, #9a7d22)")
        }
    };
    let msg = crate::i18n::t(key, &[]);
    inject_banner(&msg, bg, border);
    // And in the centre, which holds every fact (`notice_centre::show_blocking`).
    crate::adapters::browser::notice_centre::show_blocking(
        "storage-banner",
        &crate::i18n::t("notice.not_saving_label", &[]),
        &msg,
    );
}

/// The format a newer build saved this profile in, when this build cannot read
/// it — `None` when it can, when there is no profile yet, or when the probe
/// could not tell (then boot goes on as before, and the store's own open is the
/// judge). Asked **before** either arm opens anything (`DESIGN-2026-11-16-b` §4,
/// gate 12): a build that met a newer database booted an empty, unsaved
/// profile, silently under Tauri, and the Worker arm would have read the stale
/// journals an import leaves behind.
pub async fn newer_profile(system_peer_id: &str) -> Option<u32> {
    let reads = entity_store::idb::IDB_VERSION;
    match entity_store::idb::stored_version(&crate::adapters::entity::peers::idb_name(system_peer_id)).await {
        Ok(Some(found)) if found > reads => Some(found),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(error = %e, "boot: could not read the profile's format; opening as usual");
            None
        }
    }
}

/// Refuse to open a profile a newer build saved — **on every surface, Tauri
/// included** — instead of booting it empty. Nothing has been opened, so
/// nothing is changed; boot stops here.
pub fn refuse_newer_profile(found: u32) {
    let reads = entity_store::idb::IDB_VERSION;
    tracing::error!(found, reads, "boot: REFUSED — this profile was saved by a newer build; nothing opened");
    crate::adapters::boot::boot_progress::surface_down("refused: newer profile"); // i18n-ignore — a log reason, not copy
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(body) = doc.body() else { return };
    let Ok(page) = doc.create_element("div") else { return };
    page.set_id(NEWER_PROFILE_ID);
    let _ = page.set_attribute("role", "alert");
    let _ = page.set_attribute("data-found", &found.to_string());
    let _ = page.set_attribute(
        "style",
        "position:fixed;inset:0;display:flex;flex-direction:column;justify-content:center;\
         gap:14px;padding:32px max(32px, calc(50% - 300px));background:var(--bg, #14161a);\
         color:var(--text, #e8e8e8);font:15px/1.5 system-ui,-apple-system,sans-serif;z-index:2147483647;",
    );
    for (tag, text) in [
        ("h1", crate::i18n::t("profile.newer.title", &[])),
        ("p", crate::i18n::t("profile.newer.body", &[])),
        (
            "p",
            crate::i18n::t("profile.newer.detail", &[("found", &found.to_string()), ("reads", &reads.to_string())]),
        ),
    ] {
        if let Ok(el) = doc.create_element(tag) {
            el.set_text_content(Some(&text));
            let _ = el.set_attribute("style", "margin:0;");
            let _ = page.append_child(&el);
        }
    }
    let _ = body.append_child(&page);
}

/// The refusal page's DOM id — what gate 12 looks for.
pub const NEWER_PROFILE_ID: &str = "newer-profile-refused";

/// C5d — durable-but-evictable honesty (D16).
///
/// Worker mode IS durable on a normal reload (OPFS-journaled), so it gets no
/// "not saved" banner. But until the origin is granted *persistent* storage,
/// that durable tree is still **best-effort**: evictable under storage
/// pressure (all engines, LRU) and on iOS/Safari after ~7 days without a
/// visit (ITP). `request_persistent_storage()` told us whether the grant
/// landed; when it did NOT (`Some(false)` denied, or `None` API-absent in a
/// durable-claiming runtime), saying "saved" without qualification is the
/// lie D16 forbids. Soft amber banner — distinct from the EphemeralDirect
/// "lost on reload" warning: this data survives a reload, it's just not
/// eviction-protected.
///
/// Caller contract: only invoke in `DurableWorker` mode and only when the
/// grant was not `Some(true)`.
///
/// ⭐ **A standing fact in the notification centre, not the "not saved" banner** (toolset model §6, ruled
/// 12-17 (i)): this tab DOES save, so the one fact that keeps a top banner —
/// *this tab doesn't save* — is not this one. It holds for as long as the grant
/// is missing and blocks nothing.
pub fn show_evictable_fact() {
    crate::adapters::browser::notice_centre::show(
        "evictable-fact",
        &crate::i18n::t("notice.evictable_label", &[]),
        &crate::i18n::t("durability.evictable", &[]),
    );
}

/// The "not saved" banner: one id for the three ways a tab does not save.
fn inject_banner(msg: &str, bg: &str, border: &str) {
    inject_banner_with_id("storage-banner", msg, bg, border);
}

/// 1a durability/capability gate (MAP §10): shown when `CreatePeerWithMode` is
/// refused, so the failure is never silent (D13). ⭐ **A toast, not a banner**
/// (toolset model §6.2): it answers something the person just did, so it says so
/// where they are looking and goes, and never takes the top bar. Its own id, so it
/// coexists with a secondary-tab "not saved" banner — which is precisely the
/// situation that triggers it.
pub fn show_action_refused(reason: &str) {
    crate::adapters::browser::toast::show(
        "action-refused-toast",
        &crate::i18n::t("storage.peer_not_created", &[("reason", reason)]),
    );
}

/// Inject a boot-level banner with the given DOM `id`. Idempotent per id (never
/// stacks the same banner) — distinct ids let, e.g., a secondary-tab "not saved"
/// banner and a "create refused" banner coexist.
///
/// ⭐ **Whether it carries a dismiss is the notice's CLASS, not the caller's
/// choice** (`base::notices::dismissible`): a fact is never dismissed — it
/// holds while true (toolset model §6.1); an event may be.
pub(crate) fn inject_banner_with_id(id: &str, msg: &str, bg: &str, border: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    // Idempotent — never stack the same banner.
    if doc.get_element_by_id(id).is_some() {
        return;
    }
    let Ok(banner) = doc.create_element("div") else {
        return;
    };
    banner.set_id(id);
    // A bar across the top: Settings → Appearance can hide every one (`shell::dom::top_bar_prefs`); the centre
    // still lists it.
    let _ = banner.set_attribute("data-top-bar", "");
    let _ = banner.set_attribute(
        "style",
        &format!(
            "display:flex;align-items:center;gap:12px;padding:8px 14px;background:{bg};\
             color:var(--text, #eee);border-bottom:1px solid {border};\
             font:13px/1.4 system-ui,-apple-system,sans-serif;"
        ),
    );

    if let Ok(text) = doc.create_element("span") {
        text.set_text_content(Some(msg));
        let _ = text.set_attribute("style", "flex:1;");
        let _ = banner.append_child(&text);
    }
    let dismiss = crate::base::notices::dismissible(id);
    let btn = if dismiss { doc.create_element("button").ok() } else { None };
    if let Some(btn) = btn {
        btn.set_text_content(Some(&crate::i18n::t("btn.dismiss", &[])));
        let _ = btn.set_attribute(
            "style",
            "padding:3px 10px;cursor:pointer;background:transparent;color:inherit;\
             border:1px solid currentColor;border-radius:4px;font-size:12px;",
        );
        // Inline JS — no Rust Closure to manage/leak (D12 / AP1). Walks up to
        // the banner div and removes it (works for any banner id).
        let _ = btn.set_attribute(
            "onclick",
            "this.parentNode && this.parentNode.remove()",
        );
        let _ = banner.append_child(&btn);
    }

    // Top of the layout, above the status bar (fall back to <body>).
    if let Some(layout) = doc.get_element_by_id("app-layout") {
        let _ = layout.insert_before(&banner, layout.first_child().as_ref());
    } else if let Some(body) = doc.body() {
        let _ = body.insert_before(&banner, body.first_child().as_ref());
    }
}

// ---------------------------------------------------------------------------
// Saving, while it happens (`B-153` P0.4–P0.5)
// ---------------------------------------------------------------------------

pub use super::save::{SaveHealth, SaveVerdict};

/// Asks the stores about saving on a cadence, from the app's update pass, and
/// keeps a banner up **while** saving is failing — gone when it recovers, and
/// with no dismiss: it is a live fact, and a dismissed one would hide writes
/// that are still not on disk.
#[derive(Default)]
pub struct SaveWatch {
    last_ms: f64,
    shown: Option<SaveVerdict>,
    /// A worker memory request is out; the next one waits for it, so a slow
    /// worker never has requests stacking up behind it.
    #[cfg(target_arch = "wasm32")]
    worker_asking: std::rc::Rc<std::cell::Cell<bool>>,
}

/// How often the stores are asked. Cheap (a borrow and a sum per store).
pub const SAVE_WATCH_EVERY_MS: f64 = 2_000.0;
const SAVE_BANNER_ID: &str = "save-failing-banner";

impl SaveWatch {
    #[cfg(target_arch = "wasm32")]
    pub fn due(&mut self, now_ms: f64, peers: &crate::adapters::entity::peers::Peers) {
        if now_ms - self.last_ms < SAVE_WATCH_EVERY_MS {
            return;
        }
        self.last_ms = now_ms;
        let mut health = SaveHealth::default();
        for pid in peers.peer_ids() {
            if let Some(cp) = peers.idb_checkpoint_for(&pid) {
                health.add(&cp.health().into());
            }
        }
        self.ask_workers(peers);
        let verdict = health.verdict();
        super::save::publish(health);
        if self.shown.as_ref() == Some(&verdict) {
            return;
        }
        if verdict != SaveVerdict::Ok || self.shown.is_some() {
            tracing::warn!(?verdict, "saving: the verdict changed");
        }
        render_save_banner(&verdict);
        self.shown = Some(verdict);
    }

    /// Is saving working, by the verdict the banner shows — what the status
    /// bar's *Saved* must agree with (AP83): a bar that read *Saved* under a
    /// *saving is failing* banner said two things at once (`DESIGN-2026-11-16-b` §13).
    pub fn saving(&self) -> bool {
        matches!(self.shown, None | Some(SaveVerdict::Ok))
    }

    /// The Worker arm's half: each distinct worker is asked what it holds
    /// (`WorkerProxy::memory_stats`), and the sum is published for the Monitor.
    /// A worker that does not answer is left out of the sum, not counted as 0.
    #[cfg(target_arch = "wasm32")]
    fn ask_workers(&self, peers: &crate::adapters::entity::peers::Peers) {
        if self.worker_asking.get() {
            return;
        }
        let mut proxies: Vec<std::rc::Rc<_>> = Vec::new();
        for pid in peers.peer_ids() {
            if let Some(p) = peers.worker_proxy_handle_for(&pid) {
                if !proxies.iter().any(|q| std::rc::Rc::ptr_eq(q, &p)) {
                    proxies.push(p);
                }
            }
        }
        if proxies.is_empty() {
            return;
        }
        self.worker_asking.set(true);
        let asking = self.worker_asking.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut memory = super::save::WorkerMemory::default();
            for proxy in proxies {
                match proxy.memory_stats().await {
                    Ok(stats) => memory.add(&stats.into()),
                    Err(e) => tracing::debug!(error = %e, "worker memory: no answer"),
                }
            }
            if memory.workers > 0 {
                super::save::publish_worker_memory(memory);
            }
            asking.set(false);
        });
    }
}

#[cfg(target_arch = "wasm32")]
fn render_save_banner(verdict: &SaveVerdict) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(existing) = doc.get_element_by_id(SAVE_BANNER_ID) {
        existing.remove();
    }
    let msg = match verdict {
        SaveVerdict::Ok => {
            crate::adapters::browser::notice_centre::remove_blocking(SAVE_BANNER_ID);
            return;
        }
        SaveVerdict::Full => crate::i18n::t("durability.save_full", &[]),
        SaveVerdict::Failing { reason, .. } => crate::i18n::t("durability.save_failing", &[("reason", reason)]),
    };
    let Ok(banner) = doc.create_element("div") else { return };
    banner.set_id(SAVE_BANNER_ID);
    // A bar across the top: Settings → Appearance can hide every one (`shell::dom::top_bar_prefs`); the centre
    // still lists it.
    let _ = banner.set_attribute("data-top-bar", "");
    let _ = banner.set_attribute("data-field", "save-failing-banner");
    let _ = banner.set_attribute(
        "data-verdict",
        if matches!(verdict, SaveVerdict::Full) { "full" } else { "failing" },
    );
    let _ = banner.set_attribute(
        "style",
        "display:flex;align-items:center;gap:12px;padding:8px 14px;\
         background:var(--surface-header, #1e1e3e);\
         background:color-mix(in srgb, var(--status-err, #a23a3a) 18%, var(--surface-header, #1e1e3e));\
         color:var(--text, #eee);border-bottom:1px solid var(--status-err, #a23a3a);\
         font:13px/1.4 system-ui,-apple-system,sans-serif;",
    );
    banner.set_text_content(Some(&msg));
    crate::adapters::browser::notice_centre::show_blocking(
        SAVE_BANNER_ID,
        &crate::i18n::t("notice.save_failing_label", &[]),
        &msg,
    );
    if let Some(layout) = doc.get_element_by_id("app-layout") {
        let _ = layout.insert_before(&banner, layout.first_child().as_ref());
    } else if let Some(body) = doc.body() {
        let _ = body.insert_before(&banner, body.first_child().as_ref());
    }
}
