//! The windows' owner group (`PLAN-2026-11-20-a` P6, slice 2): restoring the
//! previous session's windows, the startup surface and the links a boot opens,
//! the windowing preferences read per frame, and the durable window index.
//! An `impl EntityApp` block in a child module, so the fields stay private.

#[cfg(target_arch = "wasm32")]
use super::EntityApp;

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Re-open the windows the previous session had open, from the durable
    /// window index.
    ///
    /// # What was missing, because it is not what it looks like
    ///
    /// The index has been written, read and acted on since it landed — but for
    /// three things only, and *put the windows back* was never one of them:
    /// claims (so a re-opened window addresses its own state), an id floor, and
    /// an exact sweep ([`crate::shell::windowing::window_index`]). The record of what had been
    /// open sat in the tree, correct and complete, while a reload came back to
    /// an empty surface. The operator found it: *"my windows and apps and all
    /// just disappear on refreshes … I thought we had some of that persist in
    /// the tree, but apparently we just throw it away."*
    ///
    /// Nothing was thrown away. This is the walk nobody wrote.
    /// (`AUDIT-2026-10-29-b` §4.)
    ///
    /// # Why this needs no new durable shape
    ///
    /// Every piece it stands on already exists and is already gated: the entry
    /// carries `(id, type_name, peer_id)`; [`crate::shell::windowing::window::WindowManager::reopen`]
    /// makes the re-opened window **claim its own recorded id**, so `window_state_path`
    /// lands on its own state; and the view hydrates through
    /// [`crate::shell::windowing::window_hydration`], which is also what brings a mounted app back
    /// (the `selected` naming it lives on that same per-window entity). **No new
    /// entity, no new path, no new key.** A window's identity is its recorded
    /// id; `(type_name, peer_id)` is only what a *user's* open claims by, oldest
    /// first. ⛔ Treating the pair as identity lost every Apps window but one
    /// on each reload (`B-259`).
    ///
    /// This restores WHICH windows. **WHERE they were** is the window layout,
    /// adopted straight after this by [`Self::adopt_window_layout`] (B-37); a
    /// window the layout does not place is placed by the ordinary insertion
    /// rule for the mode in force.
    ///
    /// # The three things it refuses to do
    ///
    /// 1. **Nothing, when the setting is off.** *Fresh slate* is a real choice
    ///    and the index is still written, so turning it back on restores the
    ///    session you had — the preference changes what boot *does*, never what
    ///    is *recorded*.
    /// 2. **Re-open a window whose bound peer this device does not host**, and
    ///    say so where a person can see it. Same predicate and the same sink as
    ///    [`Self::apply_window_surface`]: a window's bound peer is the local
    ///    store it reads, so a peer we do not host has no store here and the
    ///    window could not render in a degraded way. B-22 is the scar — a
    ///    retired peer surviving window-state restore 404'd every site fetch.
    /// 3. **Duplicate a window that is already open.** The startup surface
    ///    spawns first and may claim a recorded id; that id is skipped. ⛔ By
    ///    id, never by `(type, peer)` — that collapsed every Apps window to one
    ///    and lost the rest on each reload (`B-259`).
    pub(super) fn restore_windows(
        &mut self,
        entries: Vec<crate::shell::windowing::window_index::WindowIndexEntry>,
        system_pid: &str,
        enabled: bool,
    ) {
        if entries.is_empty() {
            return;
        }
        if !enabled {
            // D13: a boot that deliberately restored nothing must be
            // distinguishable from one where the walk silently did nothing.
            // Fresh slate for what the person opens next too, not only for what
            // boot would have opened: with the claims left installed, the first
            // Apps window opened took the oldest one and started last session's
            // app (`B-259`, operator 12-03). The startup surface above has
            // already taken its own — a configured boot window keeps its place.
            self.window_manager.withhold_claims();
            tracing::info!(
                candidates = entries.len(),
                "window restore: skipped — 'restore windows' is off (fresh slate)"
            );
            return;
        }
        let _ = system_pid;
        let hosted = self.peer_manager.peer_ids();
        // Every window already on screen — the startup surface's, if it
        // spawned. By id: a pair is a kind of window, not a window (`B-259`).
        let already_open: Vec<crate::shell::windowing::window::WindowId> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| w.id)
            .collect();
        // ⭐ **The decision is `window_index::plan_restore`, not this function.**
        // This half is wasm-only, so anything decided here is unreachable from
        // `make test` and would report green without running (AP61). What is
        // left here is execution: spawn, log, and surface the refusal.
        let plan = crate::shell::windowing::window_index::plan_restore(crate::shell::windowing::window_index::RestoreAsk {
            entries: &entries,
            enabled,
            hosted: &hosted,
            already_open: &already_open,
        });
        let mut restored = 0usize;
        let mut skipped_open = 0usize;
        let mut refused_unhosted: Vec<String> = Vec::new();
        for action in &plan {
            match action {
                crate::shell::windowing::window_index::RestoreAction::SkipAlreadyOpen { .. } => skipped_open += 1,
                crate::shell::windowing::window_index::RestoreAction::RefuseUnhosted { type_name } => {
                    refused_unhosted.push(type_name.clone())
                }
                crate::shell::windowing::window_index::RestoreAction::Reopen {
                    recorded_id,
                    type_name,
                    peer_id,
                } => {
                    match self
                        .window_manager
                        .reopen(*recorded_id, type_name, peer_id, &self.peer_manager)
                    {
                        Some(id) => {
                            restored += 1;
                            tracing::info!(
                                window_type = %type_name,
                                peer_id = %peer_id,
                                recorded_id = recorded_id,
                                window_id = id,
                                "window restore: re-opened"
                            );
                        }
                        None => tracing::warn!(
                            window_type = %type_name,
                            "window restore: unknown window type in the index; skipping"
                        ),
                    }
                }
            }
        }
        if !refused_unhosted.is_empty() {
            // Say it where the user can see it, not only in a log — the
            // `apply_window_surface` lesson verbatim: a surface the user had
            // open was dropped, and a silent drop is indistinguishable from a
            // preference that never saved. The Event Log is this codebase's
            // in-app sink for that and is tree-backed, so the record outlives
            // the boot that produced it.
            let detail = format!(
                "{n} window(s) from your last session were not re-opened: {types}. They were \
                 bound to a peer this device does not host, so there is no local store for \
                 them to read.", // i18n-ignore — diagnostics sink, per the four `diagnostics::note` calls that share this marker
                n = refused_unhosted.len(),
                types = refused_unhosted.join(", "),
            );
            tracing::warn!(
                count = refused_unhosted.len(),
                types = ?refused_unhosted,
                "window restore: refused — bound peer not hosted on this device"
            );
            crate::adapters::browser::diagnostics::note(detail);
        }
        tracing::info!(
            restored,
            skipped_already_open = skipped_open,
            refused_unhosted = refused_unhosted.len(),
            candidates = entries.len(),
            "window restore: complete"
        );
    }

    /// Whether boot re-opens the previous session's windows (`settings/ui`,
    /// system peer). **Defaults to ON** — the operator set the default with the
    /// option: *"maybe that's a setting too, maybe defaults it's on, but if a
    /// user just wants to every time they come, they get a fresh clean slate,
    /// that's an option as well."*
    ///
    /// Read through the same entity as [`Self::windowing_mode`], which is why
    /// the standing subscription at boot step (0e) is a prerequisite rather
    /// than a nicety: without it this read answers `None` on the Worker arm and
    /// the default is what you get whatever you chose.
    ///
    /// ⛔ **Awaited** (`B-171`): since core step 5 (e) the settings body is on
    /// disk after a boot, and a synchronous read answered *loading*, which
    /// `unwrap_or(true)` took for *restore on* — windows the person chose not
    /// to restore came back about one boot in eight on Direct (measured,
    /// d3de497c). This read loads, on both arms.
    pub(super) async fn restore_windows_enabled(&self) -> bool {
        let sys = self.peer_manager.system_peer_id().to_string();
        let path = crate::app_paths::settings_path(
            crate::app_paths::APP_ID,
            &sys,
            crate::shell::views::settings::model::SETTINGS_PATH,
        );
        let read = self.peer_manager.get_entity_async(&sys, &path).await;
        tracing::info!(
            answer = match &read {
                Ok(Some(_)) => "read",
                Ok(None) => "absent",
                Err(_) => "unreadable",
            },
            "window restore: preference read"
        );
        match read {
            Ok(Some(e)) => crate::shell::views::settings::model::SettingsState::from_entity(&e).restore_windows,
            // Nothing chosen: the default, which is on.
            Ok(None) => true,
            Err(e) => {
                tracing::warn!(error = %e, "window restore: the preference could not be read; restoring, the default");
                true
            }
        }
    }

    /// Apply a [`BootSurface::Window`] surface: spawn the window on its peer and
    /// promote it to the full-viewport surface. Extracted from `boot_load` when
    /// the boot split landed, because **both phases may apply a surface** — phase
    /// 1 from the durable config, phase 2 if the deployment document declares a
    /// different one — and two copies of this branch is how the two would drift.
    ///
    /// A non-`Window` surface is a no-op here: the overlay's visibility is
    /// derived from the persisted config (`active_from_boot_surface`) and
    /// propagates through the config write, not through this call.
    pub(super) fn apply_window_surface(
        &mut self,
        effective_surface: &crate::shell::session_config::BootSurface,
        system_pid: &str,
    ) {
        if let crate::shell::session_config::BootSurface::Window { peer_id, window_type, target } =
            &effective_surface
        {
            // Resolve the bound peer: empty `peer_id` = the system peer
            // (presets/overrides can't bake a runtime id). Then VALIDATE that
            // this device HOSTS it — a config can reference a peer that was
            // since deleted (the delete path self-heals the config, but this is
            // the boot-time backstop, handoff §4 reactive self-heal). Not
            // hosted → fall back to chrome, loudly, rather than spawn into the
            // void.
            //
            // ⚠ **This message used to say "targets a peer that no longer
            // exists", and that was false in the case it actually fired on.**
            // The predicate is `peer_ids()` — peers this device HOSTS — so it is
            // also unsatisfiable for a peer that is perfectly alive somewhere
            // else, which is what `set_boot_kind` was writing into the slot
            // (B-19). The same boot logged that very peer as `home_peer` with
            // outcome `Unchanged`, so "no longer exists" was a claim about local
            // hosting dressed as a claim about the peer. Say what is checked.
            let bound_peer = if peer_id.is_empty() {
                system_pid.to_string()
            } else {
                peer_id.clone()
            };
            if !self.peer_manager.peer_ids().iter().any(|p| p == &bound_peer) {
                // A window's bound peer is the local store it READS. A peer we
                // do not host has no store here, so this is not a surface that
                // could be rendered in a degraded way — chrome is the only
                // honest outcome. What was wrong was doing it silently.
                // `i18n-ignore` matches the established convention for this
                // sink (`watchdog.rs`'s three `diagnostics::note` calls carry
                // the same marker): the Event Log is a diagnostics surface, and
                // its entries are not part of the translated chrome. If that
                // call is ever revisited, all four move together.
                let detail = format!(
                    "Startup surface not applied: the {window_type} window is bound to peer \
                     {bound_peer}, which this device does not host, so it has no local store to \
                     read. Started in the window chrome instead. Settings → Startup can re-point \
                     it at a peer on this device." // i18n-ignore — diagnostics sink
                );
                tracing::warn!(
                    window_type = %window_type,
                    bound_peer = %bound_peer,
                    "boot_load: BootSurface::Window is bound to a peer this device does not \
                     host (deleted, or never local — the slot is a local-store binding, not \
                     an address); falling back to chrome"
                );
                // **And say it where the user can see it.** The fallback was a
                // `tracing::warn!` only, so a surface the user explicitly chose
                // in Settings was discarded with nothing on screen and no way
                // to tell a refusal from a preference that never saved. The
                // Event Log is this codebase's in-app sink for exactly that
                // (`diagnostics`), and it is tree-backed, so the record
                // outlives the boot that produced it.
                crate::adapters::browser::diagnostics::note(detail);
            } else {
                // Spawn the window on its peer and promote it to the full-
                // viewport surface via the SAME maximize path used at runtime
                // (step 5) — no parallel host, no new render path. `active`
                // stayed false (a `Window` surface is non-overlay via
                // `active_from_boot_surface`), so the site overlay is off.
                // Window ids are ephemeral → the durable `(peer, type)` is
                // the stable identifier, re-spawned each boot; no extra
                // persistence needed.
                match self.window_manager.spawn_at(
                    window_type,
                    &bound_peer,
                    target.as_ref(),
                    &self.peer_manager,
                ) {
                    Some(id) => {
                        self.maximized_window = Some(id);
                        tracing::info!(
                            window_type = %window_type,
                            bound_peer = %bound_peer,
                            window_id = id,
                            // `bound_peer` is the local store; this is the
                            // publisher. Both, because a deployment that boots
                            // the Feed window at nobody and one that boots it at
                            // a publisher are the same line otherwise.
                            aimed_at = %crate::domain::open_target::write(target.as_ref()),
                            "boot_load: booted into maximized window surface"
                        );
                    }
                    None => tracing::warn!(
                        window_type = %window_type,
                        "boot_load: BootSurface::Window names an unknown window type; \
                         staying in chrome"
                    ),
                }
            }
        }
    }

    /// **Open what the steps name** — `startup`'s, a link's query, or a page link
    /// ([`Self::follow_page_link`]), already read; `carrier` says which, for the log.
    ///
    /// ⛔ **A window already open is re-aimed, not stacked on** (`SpawnWindow`'s
    /// *an aim is a navigation*): a link stays in the address bar, so a reload
    /// of `?open=app:x` must not add an Apps window per reload. One open window
    /// per `open`, so a link that opens two still gets two.
    ///
    /// ⛔ **The window a step opens is the one in front, so it releases a maximize it is not** — the rule every
    /// other road to a window keeps (`actions.rs`: `SpawnWindow`, `OpenWindow`, …). This one did not, and a
    /// `surface = window` deployment's maximized Site Browser covered the window a build link opened under it
    /// (the operator's 12-22 walk, meta `-22-e` BR-22e-1). Returns whether any step opened a window.
    pub(super) fn apply_open_links(&mut self, links: Vec<crate::domain::open_link::OpenLink>, system_pid: &str, carrier: &'static str) -> bool {
        let mut opened = false;
        let mut reusable: Vec<(&'static str, Vec<crate::shell::windowing::window::WindowId>)> = Vec::new();
        for link in links {
            match link {
                crate::domain::open_link::OpenLink::Window { window_type, target } => {
                    if !reusable.iter().any(|(t, _)| *t == window_type) {
                        reusable.push((window_type, self.window_manager.open_of(window_type, system_pid)));
                    }
                    // ⛔ Never the oldest window blindly: with several Apps
                    // windows that re-aimed one running an app and replaced it
                    // (`B-260`). A window aimed at this already, or holding
                    // nothing, is reused; with none, a new window.
                    let (wm, pm) = (&self.window_manager, &self.peer_manager);
                    let open = reusable.iter_mut().find(|(t, _)| *t == window_type).and_then(|(_, ids)| {
                        let i = ids.iter().position(|&id| wm.get(id).is_some_and(|w| !w.view.aim_would_replace(&target, pm)))?;
                        Some(ids.remove(i))
                    });
                    let (id, reused) = match open.and_then(|id| self.window_manager.get_mut(id).map(|w| (id, w))) {
                        Some((id, win)) => {
                            win.view.aim(&target, &self.peer_manager);
                            (Some(id), true)
                        }
                        None => (self.window_manager.spawn_at(window_type, system_pid, Some(&target), &self.peer_manager), false),
                    };
                    if let Some(id) = id {
                        opened = true;
                        if self.maximized_window.is_some_and(|m| m != id) {
                            self.maximized_window = None;
                        }
                        if reused {
                            if let Some(dom) = self.dom.as_ref() {
                                dom.show_window(id, false);
                            }
                        }
                    }
                    tracing::info!(
                        carrier,
                        window_type,
                        aimed_at = %crate::domain::open_target::write(Some(&target)),
                        window_id = ?id,
                        reused,
                        "boot_load: a step opened a window"
                    );
                }
                crate::domain::open_link::OpenLink::Refused { value, why } => {
                    tracing::warn!(carrier, %value, why, "boot_load: a step names nothing this build can open; skipped");
                    crate::adapters::browser::diagnostics::note(format!(
                        "A {carrier} step asked to open {value:?}, and nothing was opened for it: {why}." // i18n-ignore — diagnostics sink
                    ));
                }
            }
        }
        opened
    }

    /// **Follow a page link that names an address** (`B-472`, `Action::FollowPageLink`): decided here, where the
    /// origin registry is (`content_site::page_link::decide`), because the click that spotted it holds no peers.
    ///
    /// - **A page**: the surface that was clicked navigates, as any cross-peer page link does.
    /// - **A window**: [`Self::apply_open_links`] opens it in front, the same road a boot link takes. From the
    ///   overlay, site mode is left first, by the set-aside a boot link uses, and a toast names ⛶ as the way back
    ///   (the operator, 12-23: *"it's got to drop me out of site mode and open the window"*). A locked
    ///   deployment keeps the person on its pages and says so.
    /// - **Not ours**: handed to the browser as a link leaving the system, as before. Still inside the click's
    ///   user activation (one frame later), so it is not a blocked popup.
    /// - **Refused**: a toast quoting the link (LR-3).
    pub(super) fn follow_page_link(&mut self, window_id: Option<crate::shell::windowing::window::WindowId>, href: &str) {
        use crate::shell::views::content_site::page_link::{self, Follow};
        let sys = self.peer_manager.system_peer_id().to_string();
        let location = web_sys::window().map(|w| w.location());
        let origin = location.as_ref().and_then(|l| l.origin().ok()).unwrap_or_default();
        let path = location.as_ref().and_then(|l| l.pathname().ok()).unwrap_or_default();
        let here = page_link::Here { base: format!("{origin}{}", path.strip_suffix("index.html").unwrap_or(&path)), origin };
        let pm = &self.peer_manager;
        let base_of = |peer: &str| {
            crate::domain::content_site::origins::get_origin(pm, &sys, peer)
                .and_then(|o| crate::shell::deployment_config::expand_origin(&o))
        };
        let follow = page_link::decide(href, &here, &base_of);
        tracing::info!(%href, ?window_id, ?follow, "page link: followed");
        let toast = |key: &str| {
            crate::adapters::browser::toast::show("page-link", &crate::i18n::t(key, &[("href", href)])); // i18n-ignore — a DOM id
        };
        match follow {
            Follow::Page(link) => match window_id {
                Some(id) => {
                    if let Some(win) = self.window_manager.get_mut(id) {
                        win.view.handle_action(&crate::shell::action::Action::SiteNavigate { window_id: id, target: link }, &self.peer_manager);
                    }
                }
                None => {
                    if let Some(overlay) = self.site.overlay.as_ref() {
                        overlay.navigate(&link, &self.peer_manager);
                    }
                }
            },
            Follow::Open(links) => {
                let site_mode = crate::shell::session_config::read(&self.peer_manager, &sys).site_mode;
                if window_id.is_none() && site_mode.locked && !self.site.chrome_override() {
                    toast("contentsite.link_locked");
                    return;
                }
                if self.apply_open_links(links, &sys, "page link") && window_id.is_none() { // i18n-ignore — a log field
                    self.site.set_aside_for_link();
                    if site_mode.show_toggle {
                        toast("contentsite.link_way_back");
                    }
                }
            }
            Follow::Out => {
                if let Some(w) = web_sys::window() {
                    let _ = w.open_with_url_and_target_and_features(href, "_blank", "noopener,noreferrer");
                }
            }
            Follow::Refused(why) => toast(why.message_key()),
        }
    }

    /// Read the single-instance-windows preference from the global settings
    /// entity (system peer, `settings/ui`). Read live on each spawn so a
    /// toggle takes effect immediately. Defaults to `false` (multi-instance)
    /// when the entity is absent.
    pub(super) fn singleton_windows_enabled(&self) -> bool {
        let sys = self.peer_manager.system_peer_id();
        crate::shell::views::settings::model::read_state_for(&self.peer_manager, sys).singleton_windows
    }

    /// The window arrangement in force: the stored preference from the same
    /// settings entity as [`Self::singleton_windows_enabled`], narrowed by the
    /// viewport.
    ///
    /// Read per frame rather than cached, for the same reason the singleton
    /// preference is read per spawn — a toggle takes effect at once — and
    /// because the narrowing input (viewport width) changes with no tree write
    /// at all, so a cache keyed on the entity would miss a window resize.
    pub(super) fn windowing_mode(&self) -> crate::shell::windowing::windowing_mode::WindowingMode {
        let sys = self.peer_manager.system_peer_id();
        let stored = crate::shell::windowing::windowing_mode::WindowingMode::from_key(
            &crate::shell::views::settings::model::read_state_for(&self.peer_manager, sys).windowing_mode,
        );
        crate::shell::windowing::windowing_mode::effective_now(stored)
    }

    /// The tiled mode's named arrangement, from the same settings entity.
    ///
    /// Read per frame beside [`Self::windowing_mode`], and read **in every
    /// mode** — the renderer only applies it when tiling is in force, but
    /// reading it unconditionally keeps one code path and costs the same tree
    /// read the mode already does.
    pub(super) fn tile_preset(&self) -> crate::shell::windowing::tiling::TilePreset {
        let sys = self.peer_manager.system_peer_id();
        crate::shell::windowing::tiling::TilePreset::from_key(
            &crate::shell::views::settings::model::read_state_for(&self.peer_manager, sys).tile_preset,
        )
    }

    /// Where a new window appears, from the same settings entity
    /// (`crate::shell::windowing::window_order`).
    ///
    /// ⚠ **The SYSTEM peer, like the two above.** The settings entity is one
    /// per profile and the system peer is where it lives; reading it from the
    /// primary peer would return the default on every boot and the preference
    /// would look like it never saved.
    pub(super) fn new_window_at(&self) -> crate::shell::windowing::window_order::NewWindowAt {
        let sys = self.peer_manager.system_peer_id();
        crate::shell::windowing::window_order::NewWindowAt::from_key(
            &crate::shell::views::settings::model::read_state_for(&self.peer_manager, sys).new_window_at,
        )
    }

    /// Persist the window index when — and only when — the set of window slots
    /// actually changed.
    ///
    /// # Why this is per-frame and witness-driven
    ///
    /// AP44: *if the rule needs the word "every", the structure has to enforce
    /// it.* The alternative is a write at each spawn and each close, which is
    /// correct the day it lands and wrong the first time somebody adds a third
    /// way to create a window. Deriving the answer from
    /// [`WindowManager::durable_index`] every frame and writing on a byte
    /// difference has no call site to keep in step.
    ///
    /// # Why the byte comparison and not just a put
    ///
    /// The store is content-addressed, so an identical put fires no
    /// subscription and is close to free — but it is still an L1 dispatch per
    /// frame per profile, and on the Worker arm that is a `postMessage` at
    /// 60 Hz for a value that changes a handful of times per session. The
    /// witness is the cheap half.
    ///
    /// Note this is the *opposite* of AP43's hazard rather than an instance of
    /// it: nothing renders from this entity and nothing waits on its watch, so
    /// a suppressed duplicate write cannot fail to wake a surface.
    pub(super) fn sync_window_index(&mut self) {
        let index = self.window_manager.durable_index();
        let entity = index.to_entity();
        if self.window_index_witness.as_deref() == Some(entity.data.as_slice()) {
            return;
        }
        let pid = self.peer_manager.primary_peer_id().to_string();
        let path = crate::app_paths::window_index_path(crate::app_paths::APP_ID, &pid);
        tracing::debug!(
            path = %path,
            entries = index.entries.len(),
            "persisting window index"
        );
        self.window_index_witness = Some(entity.data.clone());
        self.peer_manager.dispatch_write(&pid, path, entity);
    }

    /// Put the previous session's **layout** back — desks, parcels, slots, the
    /// desk in view, solo's window and the maximize — and decide whether this
    /// session may write its own over it (`window_layout::writable`).
    ///
    /// Called once, at boot, **straight after [`Self::restore_windows`]** and
    /// before the next frame; the module docs give the ordering argument. A
    /// layout with restore off is not adopted (*fresh slate*) and not written
    /// over, so turning restore back on brings the layout back with the
    /// windows.
    pub(super) fn adopt_window_layout(
        &mut self,
        layout: Option<crate::shell::windowing::window_layout::WindowLayout>,
        outcome: crate::shell::windowing::window_layout::LayoutLoad,
        restore_on: bool,
    ) {
        self.window_layout_writable = crate::shell::windowing::window_layout::writable(outcome, restore_on);
        let Some(layout) = layout else { return };
        if !restore_on {
            tracing::info!("window layout: not adopted — 'restore windows' is off (fresh slate); the record is kept");
            return;
        }
        let open: Vec<crate::shell::windowing::window::WindowId> =
            self.window_manager.windows.iter().filter(|w| w.open).map(|w| w.id).collect();
        let layout = layout.adopt(&open);
        // A startup surface configured to boot maximized was applied first and
        // is the deployment's explicit choice; the record does not replace it.
        if self.maximized_window.is_none() {
            self.maximized_window = layout.maximized;
        }
        let desks = layout.desks.desks().len();
        let placed: usize = layout.desks.desks().iter().map(|d| d.windows().len()).sum();
        match self.dom.as_mut() {
            Some(dom) => {
                dom.adopt_window_layout(layout, &open);
                tracing::info!(desks, placed, open = open.len(), "window layout: adopted");
            }
            // Not a silent drop (D13): without a renderer there is nothing to
            // place into, and the first frame that has one would write a
            // default over the record — so this session does not write.
            None => {
                self.window_layout_writable = false;
                tracing::warn!("window layout: no renderer to adopt into — keeping the record, not writing this session");
            }
        }
    }

    /// Keep the durable **window layout** in step with the renderer — the
    /// window index's witness pattern, for *where* rather than *which*.
    ///
    /// Derived from [`crate::shell::dom::DomRenderer::window_layout`] every
    /// frame and written on a byte difference, so the dozen click handlers that
    /// split, resize, move, switch desks or arrange need not each remember to
    /// save (AP44) — and a thirteenth is covered the day it is added. Written to
    /// the PRIMARY peer beside the index whose ids it names.
    pub(super) fn sync_window_layout(&mut self) {
        if !self.window_layout_writable {
            return;
        }
        let Some(dom) = self.dom.as_ref() else { return };
        let entity = dom.window_layout(self.maximized_window).to_entity();
        if self.window_layout_witness.as_deref() == Some(entity.data.as_slice()) {
            return;
        }
        let pid = self.peer_manager.primary_peer_id().to_string();
        let path = crate::app_paths::window_layout_path(crate::app_paths::APP_ID, &pid);
        tracing::debug!(path = %path, bytes = entity.data.len(), "persisting window layout");
        self.window_layout_witness = Some(entity.data.clone());
        self.peer_manager.dispatch_write(&pid, path, entity);
    }

    /// Put the shell's own choices back (`B-265`) and decide whether this
    /// session may write its own. The record is the authority for the registry
    /// pin once read — a pin made on another machine arrives, an unpin there
    /// unpins here — and with no record the mirror's pin stands and the first
    /// frame writes it into the tree.
    pub(super) fn adopt_shell_choices(&mut self, read: crate::shell::windowing::shell_choices::BootRead) {
        self.shell_choices_writable = read.is_some();
        let Some(Some(choices)) = read else { return };
        if choices.registry_pin != crate::shell::session_config::user_registry_pin() {
            tracing::info!(pinned = choices.registry_pin.is_some(), "shell choices: the registry pin follows the record");
            crate::shell::session_config::set_user_registry_pin(choices.registry_pin.clone());
        }
        match self.dom.as_mut() {
            Some(dom) => dom.adopt_shell_choices(&choices),
            None => {
                self.shell_choices_writable = false;
                tracing::warn!("shell choices: no renderer to adopt into — keeping the record, not writing this session");
                return;
            }
        }
        tracing::info!(groups = choices.groups.len(), spawn_peer = %choices.spawn_peer, "shell choices: adopted");
    }

    /// Keep the shell's own choices in the tree (`B-265`) — the layout's
    /// witness: derived every frame, written on a byte change.
    pub(super) fn sync_shell_choices(&mut self) {
        if !self.shell_choices_writable {
            return;
        }
        let Some(dom) = self.dom.as_ref() else { return };
        let mut choices = dom.shell_choices();
        choices.registry_pin = crate::shell::session_config::user_registry_pin();
        let entity = choices.to_entity();
        if self.shell_choices_witness.as_deref() == Some(entity.data.as_slice()) {
            return;
        }
        let pid = self.peer_manager.primary_peer_id().to_string();
        let path = crate::app_paths::shell_choices_path(crate::app_paths::APP_ID, &pid);
        self.shell_choices_witness = Some(entity.data.clone());
        self.peer_manager.dispatch_write(&pid, path, entity);
    }

    /// **Reset window layout** (`B-44`, Settings → Windows): one home desk,
    /// undivided, nothing closed. The renderer resets; the next frame's
    /// [`Self::sync_window_layout`] records it — one writer either way.
    pub(super) fn reset_window_layout(&mut self) {
        self.maximized_window = None;
        if let Some(dom) = self.dom.as_mut() {
            dom.reset_window_layout();
        }
        tracing::info!("window layout: reset to one home desk (nothing closed)");
    }
}
