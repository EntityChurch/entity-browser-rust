//! File Transfer window — move files between this device and a paired peer.
//!
//! Slice 0 of DESIGN-CROSS-DEVICE-FILE-TRANSFER: list + pull a file from a
//! connected peer's exposed `host/filesystem/shared/` root over `entity://`.
//! Purpose-built (not the generic Execute Console) so it can grow into a
//! real file-management surface — but it reuses the same proven dispatch
//! path (`Action::Execute`) and event-log result plumbing.

pub mod browse;
pub mod model;
pub mod output;

#[allow(unused_imports)]
use crate::shell::action::Action;
#[allow(unused_imports)]
use crate::adapters::entity::peers::Peers;
#[allow(unused_imports)]
use crate::shell::windowing::window::{WindowId, WindowType, WindowView};

use model::FileTransferModel;

use crate::adapters::entity::window_watch::WindowWatch;

pub struct FileTransferWindow {
    window_id: WindowId,
    peer_id: String,
    model: FileTransferModel,
    watch: WindowWatch,
}

impl FileTransferWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let model = FileTransferModel::new(peer_id.clone());
        Self {
            window_id,
            peer_id,
            model,
            watch: WindowWatch::new(),
        }
    }

    /// Fetch a directory's listing from the remote share and fold it into the
    /// browse cache, then repaint via the window's [`DirtyFlag`]. `relpath` is
    /// the share-relative path (`""` = root); `force` re-lists an already-cached
    /// directory (Refresh). Idempotent — `begin_load` suppresses duplicate /
    /// in-flight fetches. The list op is exactly what the window already drives
    /// (`entity://{target}/host/filesystem` `list`), just consumed structurally
    /// (the directory entity) instead of as an event-log string.
    #[cfg(target_arch = "wasm32")]
    fn load_dir(&self, peers: &Peers, target: &str, relpath: &str, force: bool) {
        if target.is_empty() {
            return;
        }
        let cache = self.model.browse().clone();
        let Some(ticket) = cache.begin_load_at(relpath, force, js_sys::Date::now()) else {
            return; // already listed (and not forced) or in flight
        };
        let resource = if relpath.is_empty() {
            model::SHARE_PREFIX.to_string()
        } else {
            format!("{}{}/", model::SHARE_PREFIX, relpath)
        };
        let fut = crate::adapters::entity::ops::execute(
            peers,
            crate::adapters::entity::ops::ExecuteRequest {
                peer_id: self.peer_id.clone(),
                handler_uri: crate::domain::files::local_files::handler_uri(target),
                operation: "list".into(),
                params: None,
                resource: Some(resource),
            },
        );
        let dirty = self.watch.flag();
        // The deadline needs its own wake: a stuck load changes no tree state,
        // so nothing else would repaint the window to notice it expired.
        {
            let (cache, dirty) = (cache.clone(), dirty.clone());
            wasm_bindgen_futures::spawn_local(async move {
                crate::shell::dom::programs::sleep_ms(browse::LOAD_DEADLINE_MS as i32 + 50).await;
                if cache.expire_stale(js_sys::Date::now()) {
                    dirty.mark();
                }
            });
        }
        wasm_bindgen_futures::spawn_local(async move {
            // Every arm goes through the ticket: an answer for a target the
            // window has left, or for an attempt a Refresh replaced, lands
            // nowhere (field report 2026-09-15 — a late listing showed up on the
            // peer selected since).
            match fut.await {
                Ok(resp) if resp.result.status == entity_handler::STATUS_OK => {
                    let children = model::decode_listing(&resp.result.result.data);
                    cache.apply_listing_for(&ticket, children);
                }
                // A peer that serves no share answers 404 `handler_not_found`,
                // which is an ANSWER and not a fault — every browser peer gives
                // it, and rendering it as an error put a red banner beside
                // working transfers. `classify_share_failure` decides; this
                // site only decodes.
                Ok(resp) => {
                    let code = entity_handler::decode_error_entity(&resp.result.result)
                        .and_then(|(code, _msg)| code);
                    cache.fail_load_for(
                        &ticket,
                        browse::classify_share_failure(
                            resp.result.status,
                            code.as_deref(),
                            &resp.summary,
                        ),
                    );
                }
                // A transport failure is never "this peer has no share" — we
                // never heard an answer at all. Nor is it a failure the device
                // reported: the kernel's string here ("no transport profile for
                // peer") is the reach ladder's fall-through, so the pane says the
                // device could not be reached and reloads when it can be.
                Err(e) => {
                    cache.fail_load_for(&ticket, browse::ShareState::Unreachable(e));
                }
            }
            dirty.mark();
        });
    }

    /// Fetch what `target` is **offering** and fold it into the same root
    /// listing the share fills — the other half of "one window, two kinds of
    /// serving peer".
    ///
    /// Runs beside `load_dir`, never instead of it: a peer may have a mounted
    /// share *and* offered files, and neither answer is authoritative about the
    /// other. A failure is kept but shown only where nothing else explains an
    /// empty pane — a peer with no share (every browser peer), where the offers
    /// are the whole listing. A native peer that offers nothing returns an empty
    /// list, and a peer that cannot answer at all has the share half's
    /// unreachable note; loudness there would put a permanent banner on the
    /// ordinary desktop case.
    #[cfg(target_arch = "wasm32")]
    fn load_offers(&self, peers: &Peers, target: &str) {
        if target.is_empty() {
            return;
        }
        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            return;
        };
        // Being shown a peer's files is intent to reach that peer — and the
        // serving side has to be attempting too, or nothing establishes
        // (`reach_keeper`). Registering here covers the case the Shell verbs
        // do not: a window opened on a peer we merely remember.
        crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, target);
        let cache = self.model.browse().clone();
        let ticket = cache.begin_offers();
        let dirty = self.watch.flag();
        let target = target.to_string();
        let renew = peers.renew_peer(&self.peer_id, &target);
        wasm_bindgen_futures::spawn_local(async move {
            match crate::domain::files::file_offer::list_offers_renewing(&dispatch, &target, renew).await {
                // An EMPTY answer is applied too, and that is the point: a peer
                // that withdrew an offer answers with a shorter list, and a
                // cache that only merges would keep showing the file it just
                // took down. Repaint only on an actual change — this runs on
                // every Refresh and every target switch.
                Ok(offers) => {
                    if cache.apply_offers_for(&ticket, offers) {
                        dirty.mark();
                    }
                }
                // Kept rather than only logged: against a peer with no share
                // (every browser peer) the offers ARE the listing, and a failure
                // here used to leave an empty pane with nothing saying why.
                Err(e) => {
                    tracing::debug!("file transfer: no offers from {target}: {e}");
                    if cache.fail_offers_for(&ticket, e.to_string()) {
                        dirty.mark();
                    }
                }
            }
        });
    }

    /// Native builds have no async runtime for this WASM-only UI path.
    #[cfg(not(target_arch = "wasm32"))]
    fn load_dir(&self, _peers: &Peers, _target: &str, _relpath: &str, _force: bool) {}

    #[cfg(not(target_arch = "wasm32"))]
    fn load_offers(&self, _peers: &Peers, _target: &str) {}

    pub fn window_type() -> WindowType {
        WindowType {
            name: "File Transfer", // i18n-ignore — identity key; display via window.file_transfer
            scope: crate::shell::windowing::window::WindowScope::System,
            create: |id, peer_id, pm| {
                let mut window = FileTransferWindow::new(id, peer_id.to_string());
                let sys_pid = pm.system_peer_id().to_string();
                // Results surface via the shared event log — subscribe the
                // model's cache to it (same pattern as Execute Console).
                let event_log_inner = window.model.event_log_cache().inner_arc();
                pm.observe_with_events(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::event_log_prefix(crate::app_paths::APP_ID, &sys_pid),
                    move |op| crate::shell::event_log_cache::apply_change(&event_log_inner, op),
                );
                // Wake the target selector when connections change.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::connections_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // `read_connections` resolves each peer's address from the
                // KERNEL's route entity — the single durable home of an address
                // (`MODEL-REMOTE-PEER-FACTS` §1). On the Worker arm a tree read
                // hits a cache mirror populated only for subscribed prefixes, so
                // without this watch every address reads empty for peers that
                // are perfectly reachable.
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::adapters::connectivity::transport_profiles::routes_prefix(&sys_pid),
                );
                // read_connections joins the sibling authz mirror; watch it too
                // so the Worker-arm get_entity cache is seeded for the join and
                // the affordance repaints when authorization changes
                // (`[[feedback_worker_cache_get_needs_subscription]]`).
                pm.watch_prefix(
                    &mut window.watch,
                    &sys_pid,
                    crate::app_paths::authz_prefix(crate::app_paths::APP_ID, &sys_pid),
                );
                // What WE are offering, on the peer that would serve it. Read
                // and watch must name the same peer — the offer is published by
                // the window's bound peer (`Action::OfferFile`), so a watch on
                // the system peer would be right only by coincidence. Without
                // this the Worker arm's read hits an unseeded cache mirror and
                // the list stays empty forever, with the offer perfectly
                // pullable by anyone else: the write works, only *our* view of
                // it is missing.
                //
                // Proven by `a_lone_file_transfer_window_lists_what_it_offers`,
                // which boots with ONLY this window open — and needs to. The
                // e2e monolith opens every window, two of which subscribe the
                // whole peer tree, and the Worker proxy's cache is a union over
                // every subscription's mirror; with those open, dropping this
                // line changes nothing observable. Reading through another
                // subscriber's mirror is exactly the theme-dropdown bug (AP20).
                let own_pid = window.peer_id.clone();
                pm.watch_prefix(
                    &mut window.watch,
                    &own_pid,
                    crate::app_paths::offers_prefix(crate::app_paths::APP_ID, &own_pid),
                );
                // Files apps kept privately, one prefix per app set.
                for set in crate::domain::apps::paths::APP_SETS {
                    pm.watch_prefix(
                        &mut window.watch,
                        &own_pid,
                        crate::app_paths::app_files_prefix(crate::app_paths::APP_ID, &own_pid, set),
                    );
                }
                // Reachability of the target — the axis this window lacked. The
                // registry above answers "do we know this peer"; only the kernel
                // liveness surface answers "can we reach it right now", and the
                // two are independent.
                crate::adapters::connectivity::peer_liveness::watch_all_vantages(pm, &mut window.watch);
                Box::new(window)
            },
        }
    }
}

impl WindowView for FileTransferWindow {
    fn title(&self) -> String {
        crate::i18n::window_title("File Transfer") // i18n-ignore — lookup key, resolves via catalog
    }

    fn type_name(&self) -> &'static str {
        "File Transfer" // i18n-ignore — stable type identifier, not UI text
    }

    fn peer_id(&self) -> &str {
        &self.peer_id
    }

    fn watch(&self) -> &WindowWatch {
        &self.watch
    }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        let Action::WindowEvent { window_id, event, value } = action else { return };
        if *window_id != self.window_id {
            return;
        }
        match event.as_str() {
            "select_target" => {
                self.model.select_target(value);
                // Load the newly-selected target's share root (a user action).
                let target = self.model.effective_target(peers);
                self.model.browse().set_expanded("");
                self.load_dir(peers, &target, "", false);
                // A person chose this: two minutes of trying (`reach_window`, B-272).
                // The auto-load in `render_dom` does not arm — it tries nothing.
                crate::adapters::connectivity::reach_window::arm(&target);
                self.load_offers(peers, &target);
            }
            // Re-list the share root (Browse / Refresh button).
            "ft_refresh" => {
                let target = self.model.effective_target(peers);
                self.model.browse().set_expanded("");
                self.load_dir(peers, &target, "", true);
                // A person chose this: two minutes of trying (`reach_window`, B-272).
                // The auto-load in `render_dom` does not arm — it tries nothing.
                crate::adapters::connectivity::reach_window::arm(&target);
                self.load_offers(peers, &target);
            }
            // Expand/collapse a directory; fetch its listing on first open.
            "ft_toggle" => {
                if self.model.browse().toggle_expand(value) {
                    let target = self.model.effective_target(peers);
                    self.load_dir(peers, &target, value, false);
                }
            }
            // Highlight a file (the Pull target).
            "ft_select" => self.model.browse().select(value),
            // A wake with no state change of its own. The file picker writes
            // the offer's progress into `offer_attempt`, which is in-memory by
            // design — so no tree write fires, no subscription fires, and a
            // bare repaint would schedule a frame that rebuilds nothing. This
            // event exists so that surface can reach the same `mark_dirty`
            // below that every other event here relies on.
            "ft_wake" => {}
            _ => {}
        }
        // Selection/expand toggles change only in-memory state (no tree write),
        // so nothing else would repaint — mark dirty to force the rebuild.
        self.watch.mark_dirty();
    }

    /// `B-270`: audited 12-05 (d). The picker reads its input from the event; the
    /// tree rows, the offer rows and every card are keyed.
    fn redraws_in_place(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::shell::dom::DomCtx,
    ) {
        // Auto-load the share root the first time a target resolves (ROADMAP
        // 3d / S5) — no manual "Browse" click. Settle the cache's target first
        // (so a switch resets the one-shot guard), claim the load, then build
        // the output — which reports `root_loading` so the window shows
        // "Loading…" rather than the Browse button this frame.
        let target = self.model.effective_target(peers);
        if !target.is_empty() {
            let browse = self.model.browse();
            browse.sync_target(&target);
            browse.expire_stale(js_sys::Date::now());
            let reachable = crate::adapters::connectivity::peer_liveness::liveness_of(peers, &target).is_connected();
            if browse.note_reachable(reachable) {
                // Back after a drop: what was listed (or the error) is from
                // before. This window used to load a peer once and never again.
                browse.set_expanded("");
                self.load_dir(peers, &target, "", true);
                self.load_offers(peers, &target);
            } else if browse.claim_auto_load() {
                self.load_dir(peers, &target, "", false);
                self.load_offers(peers, &target);
            }
        }
        let output = self.model.render_output(peers, &ctx.dial_markers);
        crate::shell::dom::file_transfer::render(container, &output, ctx);
    }
}
