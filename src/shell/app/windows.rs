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
    /// carries `(id, type_name, peer_id)`; [`crate::shell::windowing::window::WindowManager::spawn_at`]
    /// makes the re-opened pair **claim its own id**, so `window_state_path`
    /// lands on its own state; and the view hydrates through
    /// [`crate::shell::windowing::window_hydration`], which is also what brings a mounted app back
    /// (the `selected` naming it lives on that same per-window entity). **No new
    /// entity, no new path, no new key.** The expensive half — keying durable
    /// identity `(type_name, peer_id)` rather than by `WindowId`, because ids
    /// restart at 1 — was the index's whole point and was already paid for.
    ///
    /// ⛔ **This restores WHICH windows, not WHERE they were.** Desks, parcels
    /// and slot occupancy are renderer-owned and die with the tab (B-37), so a
    /// restored window is placed by the ordinary insertion rule for whatever
    /// mode is in force. That is a deliberate scope line: B-37 needs a bounded
    /// durable shape *and* a visible reset (B-44) before it can ship, and
    /// *which* is coherent without *where* while the reverse cannot exist.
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
    ///    spawns first and claims its pair; `find_open` is the same identity
    ///    test singleton windows use.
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
            tracing::info!(
                candidates = entries.len(),
                "window restore: skipped — 'restore windows' is off (fresh slate)"
            );
            return;
        }
        let _ = system_pid;
        let hosted = self.peer_manager.peer_ids();
        // Every pair already on screen — the startup surface's, if it spawned.
        let already_open: Vec<(String, String)> = self
            .window_manager
            .windows
            .iter()
            .filter(|w| w.open)
            .map(|w| {
                (
                    crate::shell::windowing::window::canonical_window_type(w.view.type_name()).to_string(),
                    w.view.peer_id().to_string(),
                )
            })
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
                        .spawn_at(type_name, peer_id, None, &self.peer_manager)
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

    /// **Open what the steps name** — `startup`'s or a link's, already read
    /// by [`crate::domain::open_link::expand`]; `carrier` says which, for the log.
    ///
    /// ⛔ **A window already open is re-aimed, not stacked on** (`SpawnWindow`'s
    /// *an aim is a navigation*): a link stays in the address bar, so a reload
    /// of `?open=app:x` must not add an Apps window per reload. One open window
    /// per `open`, so a link that opens two still gets two.
    pub(super) fn apply_open_links(&mut self, links: Vec<crate::domain::open_link::OpenLink>, system_pid: &str, carrier: &'static str) {
        let mut reusable: Vec<(&'static str, Vec<crate::shell::windowing::window::WindowId>)> = Vec::new();
        for link in links {
            match link {
                crate::domain::open_link::OpenLink::Window { window_type, target } => {
                    if !reusable.iter().any(|(t, _)| *t == window_type) {
                        reusable.push((window_type, self.window_manager.open_of(window_type, system_pid)));
                    }
                    let open = reusable
                        .iter_mut()
                        .find(|(t, _)| *t == window_type)
                        .and_then(|(_, ids)| (!ids.is_empty()).then(|| ids.remove(0)));
                    let (id, reused) = match open.and_then(|id| self.window_manager.get_mut(id).map(|w| (id, w))) {
                        Some((id, win)) => {
                            win.view.aim(&target, &self.peer_manager);
                            (Some(id), true)
                        }
                        None => (self.window_manager.spawn_at(window_type, system_pid, Some(&target), &self.peer_manager), false),
                    };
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
}
