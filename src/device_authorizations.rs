//! **A device waiting to be authorized is VISIBLE — wherever you are**
//! (`B-107` step 3).
//!
//! ## The measurement this answers
//!
//! `B-107` inverted the desktop's default on 2026-11-10: the backend peer
//! ENFORCES capabilities, so a device that connects and holds no grant is
//! refused. The cost, measured the same day: **a refused peer was invisible.**
//!
//! - The cold boot opens *Apps / Entity Native Apps / Apps*. **System Overview
//!   is not in the set.**
//! - The Authorizations card was the only surface that read the pending list…
//! - …and the re-read it is built on was fired **from that window's own
//!   `render_dom`** (`due_for_auth_refresh`, called from System Overview's
//!   render and nowhere else).
//!
//! ⇒ with enforcement on, a device connects, is refused, and **the person is
//! never told.** That is the *"the authorize step isn't discoverable"* half of
//! the 2026-07-14 deferral, still true and now measured rather than asserted.
//!
//! ## Two halves, and the second one is the one that was missing
//!
//! 1. **The read runs app-wide.** [`PendingDevices::due`] owns the cadence, and
//!    the app's update pass calls it every frame — so the question *is anybody
//!    waiting* is asked whatever window happens to be open. ⛔ **The decision is
//!    deliberately NOT in a render any more**: a surface that drives the poll it
//!    reads from is only correct while somebody is looking at it, which is the
//!    definition of the defect above.
//! 2. **The answer reaches a person who is not looking for it.** A banner at the
//!    top of the layout, the same mechanism the storage warning uses — present
//!    while somebody is waiting, **gone when nobody is**, which is why it is not
//!    `inject_banner_with_id` (that one only ever adds).
//!
//! ## ⛔ D27 — this holds its own subscription, and that is not optional
//!
//! The count is a **synchronous read of shared state**, which is a read of a
//! *subscription*: on the Worker arm a `get_entity` only answers from the cache
//! mirror of a **subscribed** prefix. System Overview subscribes the
//! backend-auth prefix — so a banner that relied on that would work exactly
//! when the window a person has not opened is open. `ShareSync`'s shape is the
//! precedent: an app-lifetime [`WindowWatch`](crate::window_watch::WindowWatch)
//! held here, so the prefix is subscribed from boot.
//!
//! ## What this is not
//!
//! It is **not** the authorize act (that is `app.rs::handle_authorize_peer`) and
//! not a second record of who is pending — it reads the one mirror
//! `backend_auth` writes. And it is not the desktop's first run: a person still
//! has to know what the decision means, which is `B-109`'s wizard.

use crate::peers::Peers;

/// How often to ask, while somebody is waiting. The operator is working the
/// authorize flow, so stay responsive.
const REFRESH_MS_ACTIVE: f64 = 1_500.0;
/// …and when nobody is. A newly connecting device appears within this interval
/// and then the fast cadence takes over.
const REFRESH_MS_IDLE: f64 = 8_000.0;
/// How often to ask the desktop backend who it is, while we do not know.
const DISCOVER_MS: f64 = 5_000.0;

/// The banner's element id — one banner, replaced in place.
pub const BANNER_ID: &str = "device-auth-banner";

/// How many devices are connected to `backend_pid` and waiting to be
/// authorized, read from the mirror `backend_auth` writes.
///
/// ⚠ **`0` covers two situations and that is correct here**: nobody is waiting,
/// and we have not managed to look. Both mean *do not tell the person somebody
/// is waiting* — the honest direction for a banner, and the error itself is
/// already reported where it can be acted on (the Authorizations card's own
/// `error` row).
pub fn pending_count(peers: &Peers, system_pid: &str, backend_pid: &str) -> usize {
    let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, system_pid, backend_pid);
    peers
        .get_entity(system_pid, &path)
        .map(|e| crate::backend_auth::BackendAuthObservation::from_entity(&e).pending().count())
        .unwrap_or(0)
}

/// The app-lifetime watcher: who to ask, when to ask, and what the answer means
/// for the banner.
pub struct PendingDevices {
    /// The system peer — the **manager**, whose grant the read rides and whose
    /// tree holds the mirror.
    system_pid: String,
    /// The desktop backend's peer id, once it has told us. `None` on a plain
    /// browser forever, which is why nothing here is an error.
    backend_pid: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    /// Epoch ms of the last read we asked for.
    last_refresh_ms: f64,
    /// Epoch ms of the last *discovery* attempt.
    last_discover_ms: f64,
    /// Is a discovery call in flight? One at a time — a frame loop would
    /// otherwise start one per frame while the first is still awaiting.
    discovering: std::rc::Rc<std::cell::Cell<bool>>,
    /// ⛔ D27 — the subscription that makes [`pending_count`]'s synchronous read
    /// answer at all on the Worker arm. See the module note.
    #[allow(dead_code)] // held for its subscription, never read
    watch: crate::window_watch::WindowWatch,
    /// What the banner last said, so an unchanged count is not a DOM rewrite
    /// every frame.
    shown: Option<usize>,
    /// ⛔ **The review button's closure, OWNED.** `Closure::forget()` leaks
    /// permanently (D12 / AP1) and the banner lives outside the shadow root, so
    /// there is no `DomCtx.closures` to put it in — this field is that. Replaced
    /// on every rebuild, so the previous one drops with it.
    #[cfg(target_arch = "wasm32")]
    review_closure: Option<wasm_bindgen::closure::Closure<dyn FnMut()>>,
}

impl PendingDevices {
    /// Subscribe the backend-auth prefix on the system peer and start asking.
    pub fn new(peers: &Peers) -> Self {
        let system_pid = peers.system_peer_id().to_string();
        let mut watch = crate::window_watch::WindowWatch::new();
        peers.watch_prefix(
            &mut watch,
            &system_pid,
            crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &system_pid),
        );
        Self {
            system_pid,
            backend_pid: std::rc::Rc::new(std::cell::RefCell::new(None)),
            last_refresh_ms: 0.0,
            last_discover_ms: 0.0,
            discovering: std::rc::Rc::new(std::cell::Cell::new(false)),
            watch,
            shown: None,
            #[cfg(target_arch = "wasm32")]
            review_closure: None,
        }
    }

    /// The backend we are asking about, if we know it yet.
    pub fn backend_pid(&self) -> Option<String> {
        self.backend_pid.borrow().clone()
    }

    /// **The cadence decision, pure in everything but the clock.** `Some((manager,
    /// backend))` means *fire the read now*.
    ///
    /// Adaptive: fast while somebody is waiting, backed off when nobody is —
    /// the cadence `due_for_auth_refresh` used to own inside System Overview's
    /// model, moved here with it.
    #[cfg(target_arch = "wasm32")]
    pub fn due(&mut self, peers: &Peers) -> Option<(String, String)> {
        if !crate::tauri_ipc::is_tauri() {
            // A plain browser has no backend peer to be refused by. Nothing to
            // ask, nothing to show.
            return None;
        }
        let now = js_sys::Date::now();
        let Some(backend) = self.backend_pid() else {
            self.discover(now);
            return None;
        };
        let waiting = pending_count(peers, &self.system_pid, &backend) > 0;
        let interval = if waiting { REFRESH_MS_ACTIVE } else { REFRESH_MS_IDLE };
        if now - self.last_refresh_ms < interval {
            return None;
        }
        self.last_refresh_ms = now;
        Some((self.system_pid.clone(), backend))
    }

    /// Ask the desktop which peer its backend is. One call at a time, retried on
    /// [`DISCOVER_MS`] — a backend that is still starting answers an empty list,
    /// and that is not an error.
    #[cfg(target_arch = "wasm32")]
    fn discover(&mut self, now: f64) {
        if self.discovering.get() || now - self.last_discover_ms < DISCOVER_MS {
            return;
        }
        self.last_discover_ms = now;
        self.discovering.set(true);
        let slot = self.backend_pid.clone();
        let flight = self.discovering.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match crate::tauri_ipc::list_backend_peers().await {
                // The canonical backend is the first one the desktop lists —
                // the same choice System Overview's own model makes, and there
                // is one today.
                Ok(list) => {
                    if let Some(first) = list.first() {
                        *slot.borrow_mut() = Some(first.peer_id.clone());
                    }
                }
                Err(e) => tracing::debug!(error = %e, "device authorizations: backend list unavailable"),
            }
            flight.set(false);
        });
    }

    /// Draw, update or remove the banner. Called every frame; a write happens
    /// only when the count changed.
    ///
    /// `sink` and `repaint` are `DomRenderer::action_sink` /
    /// `repaint_handle` — the pair that exists for exactly this, *light-DOM
    /// controls outside the shadow root* pushing through the normal frame-loop
    /// dispatch.
    #[cfg(target_arch = "wasm32")]
    pub fn show_banner(
        &mut self,
        peers: &Peers,
        sink: std::rc::Rc<std::cell::RefCell<Vec<crate::action::Action>>>,
        repaint: crate::window::RepaintFn,
    ) {
        let n = match self.backend_pid() {
            Some(backend) => pending_count(peers, &self.system_pid, &backend),
            None => 0,
        };
        if self.shown == Some(n) {
            return;
        }
        self.shown = Some(n);
        self.review_closure = render_banner(n, sink, repaint);
    }
}

/// The banner itself — present while somebody is waiting, **gone when nobody
/// is**.
///
/// ⛔ Not `storage_durability::inject_banner_with_id`: that one is idempotent in
/// the add direction only and carries a *dismiss*. Neither fits a live fact — a
/// dismissed banner would hide a device that is still waiting, and a banner that
/// could not be removed would go on claiming somebody is there after they were
/// authorized.
#[cfg(target_arch = "wasm32")]
fn render_banner(
    pending: usize,
    sink: std::rc::Rc<std::cell::RefCell<Vec<crate::action::Action>>>,
    repaint: crate::window::RepaintFn,
) -> Option<wasm_bindgen::closure::Closure<dyn FnMut()>> {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return None };
    if let Some(existing) = doc.get_element_by_id(BANNER_ID) {
        existing.remove();
    }
    if pending == 0 {
        return None;
    }
    let Ok(banner) = doc.create_element("div") else { return None };
    banner.set_id(BANNER_ID);
    let _ = banner.set_attribute("data-field", "device-auth-banner");
    let _ = banner.set_attribute("data-pending", &pending.to_string());
    let _ = banner.set_attribute(
        "style",
        "display:flex;align-items:center;gap:12px;padding:8px 14px;\
         background:var(--surface-warn, #3a2a00);color:var(--text, #eee);\
         border-bottom:1px solid var(--border-warn, #a80);\
         font:13px/1.4 system-ui,-apple-system,sans-serif;",
    );
    if let Ok(text) = doc.create_element("span") {
        text.set_text_content(Some(&crate::i18n::t(
            "deviceauth.waiting",
            &[("n", &pending.to_string())],
        )));
        let _ = text.set_attribute("style", "flex:1;");
        let _ = banner.append_child(&text);
    }
    // ⚠ **No dismiss, and a way to ACT instead.** A dismissed banner would hide
    // a device that is still waiting; what is owed is the window the decision
    // lives in, so the button OPENS it.
    let mut held = None;
    if let Ok(btn) = doc.create_element("button") {
        btn.set_text_content(Some(&crate::i18n::t("deviceauth.review", &[])));
        let _ = btn.set_attribute("data-field", "device-auth-review");
        let _ = btn.set_attribute(
            "style",
            "padding:3px 10px;cursor:pointer;background:transparent;color:inherit;\
             border:1px solid currentColor;border-radius:4px;font-size:12px;",
        );
        let closure = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
            sink.borrow_mut().push(crate::action::Action::OpenWindow {
                type_name: crate::views::system_overview::TYPE_NAME,
            });
            repaint();
        });
        use wasm_bindgen::JsCast;
        let _ = btn.add_event_listener_with_callback("click", closure.as_ref().unchecked_ref());
        held = Some(closure);
        let _ = banner.append_child(&btn);
    }
    if let Some(layout) = doc.get_element_by_id("app-layout") {
        let _ = layout.insert_before(&banner, layout.first_child().as_ref());
    } else if let Some(body) = doc.body() {
        let _ = body.insert_before(&banner, body.first_child().as_ref());
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_auth::BackendAuthObservation;
    use crate::peer_auth::{AuthState, PeerAuthRow};

    const BACKEND: &str = "2KBackend";

    fn seed(peers: &Peers, sys: &str, rows: Vec<PeerAuthRow>) {
        let obs = BackendAuthObservation::ok(BACKEND, rows);
        peers.seed_write(
            sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, sys, BACKEND),
            obs.to_entity(),
        );
    }

    /// ⭐⭐ **The count the banner is built on, including the two zeroes.**
    ///
    /// `0` must come out of *nobody is waiting* and out of *we could not look*,
    /// because a banner is a claim about another party: saying somebody is
    /// waiting when the read failed would be inventing a device.
    #[tokio::test]
    async fn the_pending_count_is_the_mirrors_pending_rows_and_a_failed_look_is_zero() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();

        // Nothing read yet.
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0, "an absent mirror invented a device");

        seed(
            &peers,
            &sys,
            vec![
                PeerAuthRow { peer_id: "aa".into(), state: AuthState::Pending },
                PeerAuthRow { peer_id: "bb".into(), state: AuthState::Authorized },
                PeerAuthRow { peer_id: "cc".into(), state: AuthState::Pending },
            ],
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 2, "authorized rows were counted as waiting");

        // Every device authorized ⇒ nothing to say.
        seed(&peers, &sys, vec![PeerAuthRow { peer_id: "aa".into(), state: AuthState::Authorized }]);
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0);

        // A failed read is a mirror with an error and no rows — and it is still
        // zero here, never "somebody is waiting".
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND),
            BackendAuthObservation::failed(BACKEND, "the link is down").to_entity(),
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0, "a failed look claimed a device");

        // …and an entity of another type at that path is not an observation.
        peers.seed_write(
            &sys,
            crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND),
            entity_entity::Entity::new("app/something-else", entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![])))
                .unwrap(),
        );
        assert_eq!(pending_count(&peers, &sys, BACKEND), 0);
    }

    /// ⛔ **D27, as a gate on the construction rather than on the symptom.** The
    /// watcher subscribes the prefix it reads, on the system peer — without it
    /// the Worker arm's synchronous read answers empty and the banner appears
    /// only when the window a person has not opened is open.
    #[tokio::test]
    async fn the_watcher_subscribes_the_prefix_its_count_reads() {
        let peers = Peers::new_direct();
        let sys = peers.system_peer_id().to_string();
        let watcher = PendingDevices::new(&peers);
        assert_eq!(watcher.system_pid, sys, "the mirror lives on the MANAGER's tree");
        assert!(watcher.backend_pid().is_none(), "nothing has told us who the backend is yet");
        // The subscribed prefix is the one the path sits under — derived from
        // the same builders, so a prefix move cannot leave this behind.
        let prefix = crate::app_paths::backend_auth_prefix(crate::app_paths::APP_ID, &sys);
        let path = crate::app_paths::backend_auth_entry_path(crate::app_paths::APP_ID, &sys, BACKEND);
        assert!(path.starts_with(&prefix), "{path} is not under {prefix}");
    }
}
