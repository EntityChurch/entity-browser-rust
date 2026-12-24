//! The boot sequence's two phases (P6, the boot half of `boot/peer_hosting`):
//! `boot_load`, awaited before the frame loop arms, and `boot_phase2`, which
//! depends on the deployment document and runs after it goes live.
//! An `impl EntityApp` block in a child module (`PLAN-2026-11-20-a` P6), so the
//! fields stay private.

#[cfg(target_arch = "wasm32")]
use super::*;

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// The owned, awaited boot-load step (reframe §2.4). Runs after the
    /// synchronous builder constructs `Self` and **before** `main.rs` arms
    /// the rAF loop, so every boot seed is durable and sequenced rather than
    /// a fire-and-forget write racing the first frame — the root cause of
    /// the Phase-21 race and the clobber bug (they are the same disease:
    /// boot was unowned).
    ///
    /// Sequence:
    ///   1. Resolve the [`SessionConfig`](crate::shell::session_config) spine against
    ///      the **durable** tree: preserve the persisted config (`profile` /
    ///      `boot_surface` / `home_site` / posture — the clobber-safe part) and
    ///      derive the runtime surface (`active`) from `boot_surface`, then
    ///      write it awaited + cache-reflected. Boot lands per config,
    ///      deterministically.
    ///   2. If a remote-fixture origin is requested (e2e / showcase only),
    ///      seed it durably via `put_if_absent` and **await** it before
    ///      navigating the overlay, so the overlay's first resolve reads a
    ///      populated origin instead of racing the write.
    ///
    /// The ordering is load-bearing on the Worker arm: step 1's durable `get`
    /// runs first, and its `.await` is the executor yield that lets the
    /// overlay's already-queued `observe` tasks register their subscriptions —
    /// so the subsequent `put_and_wait`s' cache reflection is honored
    /// (`covered`) rather than silently skipped.
    ///
    /// `durable_substrate`: whether the system peer's tree persists across a
    /// reload THIS session (Worker+OPFS = always true; Direct = `idb_active`;
    /// ephemeral / multi-tab-secondary = false). This is NOT
    /// `boot_class.tree_is_durable()` — that is true only for `WarmDurable`
    /// (a *returning* durable boot), whereas a fresh durable boot is `Cold`.
    /// The roster backfill/reconcile need "is the substrate durable", which
    /// `BootClass` loses on a cold boot (durable + ephemeral first-boots both
    /// classify `Cold`), so the caller threads the real bit here.
    ///
    /// `had_persisted_keypair`: whether a Frontend keypair existed before this
    /// boot. It decides the [`BootClass`](crate::adapters::boot::BootClass) only off a
    /// durable substrate; on one, the class is decided by the session-config
    /// read below, which is why it is classified here and not by the caller.
    ///
    /// **Returns the [`BootPlan`] phase 2 needs.** The caller decides *when* to
    /// run phase 2 — spawned after the frame loop goes live (the shipped order)
    /// or inline before it (`?boot=inline`, the control and the escape hatch).
    /// See [`EntityApp::boot_phase2`].
    pub(super) async fn boot_load(
        &mut self,
        had_persisted_keypair: bool,
        durable_substrate: bool,
    ) -> BootPlan {
        // 1a durability gate (MAP §10): record whether this tab can durably
        // save, so `CreatePeerWithMode` can refuse on an ephemeral/secondary
        // primary instead of writing a peer whose tree evaporates on reload.
        // This is the same bit that gates the roster backfill below — one
        // authoritative durability signal, set before the rAF loop arms.
        self.can_persist = durable_substrate;

        // Generous: a Worker-arm seed is two round-trips (durable get, then
        // put + cache poll). Boot is one-shot, off the per-frame path.
        const SEED_TIMEOUT_MS: u32 = 5_000;
        let primary_pid = self.peer_manager.primary_peer_id().to_string();
        // The session/startup config is GLOBAL → it lives on the **system
        // peer** (handoff §4.2), reached through the single accessor so the
        // future system/primary split is a pure change. Today system == primary.
        let system_pid = self.peer_manager.system_peer_id().to_string();
        tracing::info!(
            durable_substrate,
            had_persisted_keypair,
            primary = %primary_pid,
            system = %system_pid,
            "boot_load: begin"
        );

        // (0) One-time roster backfill (Brick 3): shadow the durable spawn-list
        // (set A, localStorage `entity_peers`) into the authoritative roster on
        // the system peer, keyed on each peer's seed-DERIVED id (BUG-A
        // invariant). The ONE sanctioned bulk write of the roster (model
        // invariant 2); steady-state is per-op dual-write only.
        //
        // Gated by (a) `tree_is_durable` — shadowing an ephemeral/secondary-tab
        // roster is pointless and must not set the done-flag (so a later durable
        // boot still backfills), and (b) the localStorage `entity_roster_migrated`
        // flag, NOT a roster tree read (the Worker sync mirror would read the
        // unwatched roster prefix as silently empty → re-backfill every boot).
        // Runs after primary construction, so it captures the cold-boot fresh
        // primary already written to set A during construction (app.rs ~516).
        crate::adapters::boot::boot_progress::step("peer roster"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
        let roster_migrated_before = crate::adapters::storage::persistence::roster_migration_done(&system_pid);
        if durable_substrate && !roster_migrated_before {
            let entries = crate::adapters::storage::persistence::load_all_peer_entries();
            if let Some(handle) = self.peer_manager.primary_dispatch_handle() {
                for e in &entries {
                    let peer_id = e.persisted.keypair.peer_id().to_string();
                    crate::shell::windowing::roster::put_entry(
                        &handle,
                        &system_pid,
                        &crate::shell::windowing::roster::RosterEntry {
                            peer_id,
                            mode: e.mode,
                            label: e.persisted.label.clone(),
                        },
                    );
                }
                // Keep before marking done: the roster puts are L0 writes the
                // IDB store queues, so a crash before they land would lose the
                // backfill while the flag wrongly suppresses a retry. Worker/OPFS
                // is flush-on-write (None → treat as kept).
                let flushed = match self.peer_manager.keep_unscoped() {
                    Some(keep) => keep.await.is_ok(),
                    None => true,
                };
                if flushed {
                    crate::adapters::storage::persistence::mark_roster_migration_done(&system_pid);
                    tracing::info!(count = entries.len(), "roster backfill: shadowed set A into the roster");
                } else {
                    tracing::warn!(count = entries.len(), "roster backfill: checkpoint failed; will retry next boot");
                }
            }
        }

        // (0b) Reconcile honesty (Brick 3 gate + D13 surface): prove the roster
        // shadow-matches the durable spawn-list (set A). A drift is logged LOUD
        // (silence-is-the-enemy), and the e2e greps this after create/delete.
        // Read via the async L1 path — the sync mirror is Worker-blind for the
        // unwatched roster prefix.
        //
        // Only on a boot where the roster was DURABLY REPLAYED, never the boot
        // that just backfilled it (`roster_migrated_before`): the backfill puts
        // are fire-and-forget on the Worker arm, so an immediate same-boot L1
        // read could race them and report a false DRIFT. After a reload the
        // OPFS/IDB roster is replayed before this runs — no race.
        if durable_substrate && roster_migrated_before {
            let roster = crate::shell::windowing::roster::read_roster_async(&self.peer_manager).await;
            let spawn_list = crate::shell::windowing::roster::spawn_list_derived();
            let report = crate::shell::windowing::roster::reconcile_report(&roster, &spawn_list);
            if report.is_clean() {
                tracing::info!(
                    roster = roster.len(),
                    spawn_list = spawn_list.len(),
                    "roster reconcile: CLEAN (roster shadow-matches set A)"
                );
            } else {
                tracing::warn!(
                    missing = ?report.missing_from_roster,
                    extra = ?report.extra_in_roster,
                    mode_mismatch = ?report.mode_mismatch,
                    "roster reconcile: DRIFT (roster disagrees with set A) — repairing"
                );
                // REPAIR (audit HIGH-2 + review MEDIUM-1): set A is the
                // synchronous truth; the roster lags it across the async write path.
                // Converge the roster toward set A in BOTH directions — symmetric so
                // it works on the Worker arm too (`new_wasm_worker` has no spawn-time
                // self-heal; only the Direct `new_wasm` does):
                //   - `missing_from_roster` (in set A, absent from the roster — a
                //     dropped fire-and-forget Worker roster put, or a cross-session
                //     gap) → RE-SHADOW from set A (labels pulled from the vault).
                //     Safe because set A IS the live-peer floor: anything in it
                //     SHOULD be in the roster. (On the Direct arm these are usually
                //     already healed at spawn time; re-putting is idempotent.)
                //   - `extra_in_roster` (in the roster, gone from set A — a delete
                //     whose async roster-removal lagged) → PRUNE. This is the only
                //     destructive roster op; it is provably safe against live peers
                //     ONLY because both sides key on the seed-DERIVED id
                //     (`keypair.peer_id()`, the BUG-A invariant) — never the stored
                //     `peer_id` field. Any future write path that stores the field id
                //     instead would make this prune drop a live peer; keep them derived.
                // Idempotent; stops a transient drift from festering into permanent
                // DRIFT. Checkpoint-flush on the IDB arm (Worker = flush-on-write).
                if let Some(handle) = self.peer_manager.primary_dispatch_handle() {
                    if !report.missing_from_roster.is_empty() {
                        let entries = crate::adapters::storage::persistence::load_all_peer_entries();
                        let by_id: std::collections::HashMap<String, &crate::adapters::storage::persistence::PersistedPeerEntry> =
                            entries
                                .iter()
                                .map(|e| (e.persisted.keypair.peer_id().to_string(), e))
                                .collect();
                        for id in &report.missing_from_roster {
                            if let Some(e) = by_id.get(id) {
                                crate::shell::windowing::roster::put_entry(
                                    &handle,
                                    &system_pid,
                                    &crate::shell::windowing::roster::RosterEntry {
                                        peer_id: id.clone(),
                                        mode: e.mode,
                                        label: e.persisted.label.clone(),
                                    },
                                );
                            }
                        }
                    }
                    for id in &report.extra_in_roster {
                        crate::shell::windowing::roster::remove_entry(&handle, &system_pid, id);
                    }
                    if let Some(keep) = self.peer_manager.keep_unscoped() {
                        let _ = keep.await;
                    }
                    tracing::info!(
                        shadowed = report.missing_from_roster.len(),
                        pruned = report.extra_in_roster.len(),
                        "roster reconcile: repaired toward set A (the live-peer floor)"
                    );
                }
            }
        }

        // (0c) The window index (`window_index.rs`): which windows existed last
        // session, so a re-opened window addresses its OWN persisted state
        // rather than whatever ordinal it happens to draw.
        //
        // **Placed here, not beside its consumer, because it has to precede
        // every spawn** — and the first one (`BootSurface::Window`, step 1) is
        // several hundred lines below inside this same function. A window that
        // spawns before the claims are installed gets a fresh ordinal and reads
        // a stranger's slot, which is the defect this closes; putting the load
        // next to the code that benefits would reintroduce it silently.
        //
        // On the PRIMARY peer, not the system peer: `SpawnWindow` binds a
        // window to the primary by default and `window_state_path` is qualified
        // by the bound peer, so the index and the state it indexes live in the
        // same tree. (Session config sits on the system peer because it is
        // global; this is not.) The two are the same id today.
        //
        // ⭐ **It also feeds the RESTORE** (`restorable` below, consumed at the
        // end of this function). For four years of this module's life the index
        // was read for three things — claims, an id floor, a sweep — and *put
        // the windows back* was not one of them, so a reload came back empty
        // while the record of what had been open sat in the tree, correct and
        // unread (`AUDIT-2026-10-29-b` §4).
        let mut restorable: Vec<crate::shell::windowing::window_index::WindowIndexEntry> = Vec::new();
        let mut index_vouched = false;
        {
            crate::adapters::boot::boot_progress::step("window index"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let resolution = crate::shell::windowing::window_index::resolve_at_boot(
                &self.peer_manager,
                &primary_pid,
                crate::app_paths::APP_ID,
            )
            .await;
            if resolution.outcome.authorizes_sweep() {
                // ⚠ **Only this branch feeds the restore, and that is AP30
                // corollary (a), not caution.** The other branch could not
                // vouch for the index it read — so it claims nothing and
                // deletes nothing, and re-opening windows whose state we cannot
                // vouch for would be the one action in this function that
                // *acts* on an answer we just said we did not get.
                restorable = resolution.index.entries.clone();
                index_vouched = true;
                self.window_manager.adopt_index(&resolution.index);
            } else {
                // Claim nothing, delete nothing — but do not hand out an id a
                // persisted slot is sitting on (AP30 corollary (a): a read that
                // could not answer changes nothing, and "changes nothing" has
                // to include "does not renumber the workspace").
                self.window_manager.raise_id_floor(resolution.floor);
            }
            crate::shell::windowing::window_index::report(
                &crate::app_paths::window_index_path(crate::app_paths::APP_ID, &primary_pid),
                resolution.outcome,
                self.window_manager.peek_next_id(),
                resolution.swept,
            );
        }

        // (0c') The window LAYOUT (`window_layout.rs`): where those windows
        // were — desks, parcels, slots. Read here beside the index it refers to
        // and carried to phase 2, where it is adopted right after the restore
        // re-opens the windows (`BootPlan::window_layout`). Only behind an index
        // we could vouch for: the layout names window ids, and an index we could
        // not read re-opens nothing for it to place. (An index that vouches for
        // ZERO windows still reads it — a desk divided by hand keeps its shape
        // empty, and that shape is the person's too.)
        let window_layout = if !index_vouched {
            (None, crate::shell::windowing::window_layout::LayoutLoad::NoRecord)
        } else {
            crate::shell::windowing::window_layout::resolve_at_boot(
                &self.peer_manager,
                &primary_pid,
                crate::app_paths::APP_ID,
            )
            .await
        };

        // (0c'') The shell's own choices (`shell_choices.rs`, B-265): palette
        // groups, the spawn peer, the registry pin. Not behind the index — they
        // name no window.
        let shell_choices = crate::shell::windowing::shell_choices::resolve_at_boot(
            &self.peer_manager,
            &primary_pid,
            crate::app_paths::APP_ID,
        )
        .await;

        // (0d) Remembered window heights (`window_size.rs`). Local, one entity,
        // and before any spawn so a restored window opens at its height rather
        // than jumping to it. A read that could not answer installs nothing and
        // writes nothing (AP30 corollary (a)) — the defaults stand.
        {
            let path = crate::app_paths::settings_path(
                crate::app_paths::APP_ID,
                &primary_pid,
                crate::shell::windowing::window_size::SIZES_SUFFIX,
            );
            match self.peer_manager.get_entity_async(&primary_pid, &path).await {
                Ok(Some(e)) => match crate::shell::windowing::window_size::decode(&e) {
                    Some(map) => {
                        tracing::info!(sizes = map.len(), "window sizes: restored");
                        crate::shell::windowing::window_size::install_loaded(map);
                    }
                    None => tracing::warn!(path = %path, "window sizes: unreadable entity, using defaults"),
                },
                Ok(None) => {
                    crate::shell::windowing::window_size::install_loaded(Default::default());
                }
                Err(e) => tracing::warn!(error = %e, "window sizes: could not read, using defaults"),
            }
        }

        // (0e) The global settings entity (`settings/ui`, SYSTEM peer): take a
        // standing subscription on it.
        //
        // ⚠⚠ **This is not reactivity — it is the only thing that makes the
        // five SYNCHRONOUS readers of that entity answer on the Worker arm.**
        // `Peers::get_entity` is a real tree read on Direct and a **cache
        // mirror** read on Worker, and the mirror holds only prefixes some
        // `watch_prefix` has primed. The sole subscriber was the Settings
        // *window's* own watch, and no Settings window is open at boot — so
        // `windowing_mode()`, `tile_preset()`, `new_window_at()`,
        // `singleton_windows_enabled()` and `Status::gauges_enabled()` all read
        // their DEFAULTS on every Worker boot, and a stored windowing mode
        // reverted on every reload with nothing on screen to say so.
        //
        // **Measured, both arms, Firefox, 2026-10-29**: the `audit-worker-reads`
        // lamp named this exact path, and the product reverted on `?worker=1`
        // while holding on Direct
        // (`docs/plans/AUDIT-2026-10-29-b-WINDOWING-STATE-OWNERSHIP-…` §6).
        //
        // **Here, not beside a consumer, and before the frame loop arms** — the
        // same reason as (0c): the first read happens on the first frame, so a
        // subscription taken later would leave that frame reading a default.
        // The SYSTEM peer, matching every one of those five readers.
        {
            let sys = self.peer_manager.system_peer_id().to_string();
            let path = crate::app_paths::settings_path(
                crate::app_paths::APP_ID,
                &sys,
                crate::shell::views::settings::model::SETTINGS_PATH,
            );
            self.peer_manager
                .watch_prefix(&mut self.app_settings_watch, &sys, path.clone());
            // D13: say what was subscribed, so a boot that silently took no
            // subscription is distinguishable from one that did. Without this
            // line the failure mode above is invisible in a log.
            tracing::info!(path = %path, "app settings: standing subscription registered");
        }

        // (1) The session config spine (§4-A). Two distinct concerns, and
        // getting them apart is the clobber fix:
        //   * CONFIG (`profile` / `boot_surface` / `home_site` / posture) is
        //     durable and must be PRESERVED across a warm boot — re-seeding
        //     the default over a persisted config was the original clobber
        //     bug. We read it from the **durable** tree (L1 `get_entity_async`,
        //     not the cold cache mirror), defaulting only when truly absent.
        //   * the runtime surface (`active`, "is the overlay showing now") is
        //     DERIVED at boot from `boot_surface` — boot lands where the config
        //     says, NOT wherever a previous session's toggle last left it. A
        //     persisted runtime flag driving the next boot is exactly the kind
        //     of incidental, non-deterministic boot the reframe removes. (The
        //     *location* a user left off at persists separately; this is only
        //     the surface.)
        // The write is AWAITED + cache-reflected (`put_and_wait`, covered by
        // the overlay's session-config subscription) so the first
        // `SiteSurface::apply` reads the correct surface — no boot-write race.
        // The config block yields the four locals phase 2 needs. It was a bare
        // scope before the boot split; making it an expression keeps that
        // scoping (nothing else in phase 1 can see `durable`, `deployment` and
        // friends) while letting the `BootPlan` be built from them below.
        let (cfg_path, cfg, config_was_absent) = {
            crate::adapters::boot::boot_progress::step("session config"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let cfg_path = crate::shell::session_config::state_path(&system_pid);
            let durable = self
                .peer_manager
                .get_entity_async(&system_pid, &cfg_path)
                .await
                .ok()
                .flatten();
            // Whether a durable session config PRE-EXISTED this boot — the
            // honest "is there persisted browse state to preserve?" signal. Used
            // below to decide whether to re-point the overlay at the configured
            // home. Captured BEFORE `durable` is moved into `cfg`. It is also
            // what `BootClass` is classified from on a durable substrate (below):
            // a seed-keyed class read a fresh IDB boot as WarmDurable, because
            // the multi-tab election's `system_seed_id()` persists the seed
            // before `new_wasm` can look (fixed 2026-11-23). The config-presence
            // read is the direct, arm-proof signal — same lesson as the roster
            // backfill's `durable_substrate`.
            let config_was_absent = durable.is_none();
            // Cut 2b: when there's NO durable config, fetch the per-domain
            // deployment config (`/entity-deployment.json`) and apply it over
            // the build default — precedence: persisted > fetched > build-time.
            // A returning user's persisted config always wins, so we only fetch
            // on a fresh deployment. Best-effort: a 404 / unparseable doc
            // returns `None` and the build default stands (D16). `deployment`
            // is also threaded into the origin-registration below.
            // (B3) The read is three-state now. `deployment` stays the
            // `Option<DeploymentConfig>` every consumer below wants, but the
            // OUTCOME is kept beside it — because "no config this boot" is four
            // different situations and the lines that report on it were saying
            // one thing for all of them. `not-heard` in particular is a fact
            // about the network, never about whether the deployment has a
            // document.
            // **Two-phase boot (row 8).** The per-domain deployment document is
            // a NETWORK read, and it is the only thing on this path that can
            // block for a bounded-but-visible stretch. It, and everything that
            // depends on it, now lives in `boot_phase2` — see that function's
            // doc comment for the split and its stated bound. Phase 1 derives
            // the config from what is already durable: a returning profile's
            // persisted config (which always won anyway), or the build-time
            // default. Phase 2 applies the document over it.
            let mut cfg = match durable {
                Some(e) => crate::shell::session_config::SessionConfig::from_entity(&e),
                None => crate::shell::session_config::boot_default(),
            };
            // Retired publishers, loaded BEFORE anything hydrates persisted
            // navigation state. Ordering is the whole contract: a surface that
            // decodes its stored location before this lands would resolve
            // against an empty map and keep the dead peer for the life of that
            // session. See `peer_supersession`.
            crate::adapters::boot::boot_progress::step("publisher records"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            crate::adapters::storage::peer_supersession::load(&self.peer_manager, &system_pid).await;
            // DERIVE the runtime surface from the durable `boot_surface` — boot
            // lands where config says, not wherever a previous session's toggle
            // last left it. Everything else on the entity (boot_surface,
            // home_site, posture) is PRESERVED — re-seeding a default over a
            // persisted config was the original clobber bug.
            cfg.active = cfg.active_from_boot_surface();
            match self
                .peer_manager
                .put_and_wait(&system_pid, &cfg_path, cfg.to_entity(), SEED_TIMEOUT_MS)
                .await
            {
                Ok(()) => tracing::info!(
                    boot_surface = %cfg.boot_surface.describe(),
                    active = cfg.active,
                    home_site = %cfg.home_site.id,
                    show_toggle = cfg.site_mode.show_toggle,
                    "boot_load: session config resolved (config preserved, surface derived)"
                ),
                Err(e) => tracing::error!(error = %e, "boot_load: session config write failed"),
            }
            // ADOPT THE PERSISTED LOCATION, authoritatively.
            //
            // `SiteOverlay::new` ran ~700 lines above this, synchronously, and
            // its `ContentSiteModel::initialize` read the nav state with the
            // SYNC `get_entity`. On the Worker arm — the arm a `?worker=1`
            // browser defaults to — that answers from the per-prefix cache
            // mirror, which holds only prefixes some `watch_prefix` has primed;
            // the overlay subscribes *after* the read, and **nothing subscribes
            // the overlay's state path at all**. So that read is `None` on every
            // Worker boot, warm or cold, and the overlay opened on the build
            // default with the user's real location sitting in the tree unread.
            // Measured with the `audit-worker-reads` lamp
            // (`docs/plans/AUDIT-WORKER-ARM-NAVIGATION-2026-08-30.md` §7).
            //
            // The rule is not new — it is the one stated 300 lines up for this
            // very config (*"we read it from the durable tree (L1
            // `get_entity_async`, not the cold cache mirror)"*) and in
            // `tree_children_async`'s doc comment for listings. The nav state
            // never got it.
            //
            // Placement is load-bearing, both ends:
            //   * AFTER the `put_and_wait` above, so the config this reads is
            //     the final one and the default it derives is the deployment's
            //     home rather than the build default;
            //   * BEFORE the `config_was_absent || adopted_identity` re-point
            //     below, so that branch decides against the real location and
            //     its `navigate` — which bumps `nav_generation` — wins over
            //     anything this adopted.
            // It is unconditional on purpose: a local-home profile persists a
            // location exactly like a remote-home one (AP36 — put the guard on
            // the decision, never on the acquisition).
            if let Some(overlay) = self.site.overlay.as_ref() {
                // Five outcomes, one field — `adopted` alone would have said
                // the same thing for "we restored your location" and "you have
                // never had one", which is the conflation this whole thread has
                // been about. `unheard` in particular is the one an incident is
                // debugged from: it means the location on screen is a default
                // standing in for a value we could not read, not a default
                // because there is nothing to read.
                let outcome = overlay.hydrate_durable(&self.peer_manager).await;
                tracing::info!(
                    location = outcome.label(),
                    "boot_load: overlay location resolved against the durable tree"
                );
            }
            // Keep the pre-peer fast-paint kill switch (localStorage mirror, cut
            // 2c) in sync with the durable config. The mirror is what `start()`
            // reads BEFORE the peer exists; refreshing it here self-heals it for
            // the next boot from whatever the persisted config now says (the
            // settings toggle also writes it immediately for this-reload effect).
            crate::shell::boot_fast_paint::write_enabled_mirror(cfg.fast_paint);

            // Same move for the §6a resolver ceiling: mirror the durable value
            // where a resolution can read it. The shell's `name` verb runs in a
            // `spawn_task` holding no config, and a ceiling that applies only
            // where a handle happened to be threaded is the half-reachable-gate
            // shape. Set from the RESOLVED config, so a deployment's value and a
            // returning profile's persisted one land identically.
            crate::shell::session_config::set_active_resolver_ceiling(cfg.name_resolver_max_ttl_ms);

            // And the §7.4 registry pin, by the same mechanism and for the same
            // reason. Setting it from the RESOLVED config is the load-bearing
            // half: a warm boot never re-fetches `/entity-deployment.json`, so a
            // pin installed at fetch time would be present on a cold boot and
            // absent on every one after it — a default that works once [AP22].
            crate::shell::session_config::set_active_registry_pin(cfg.name_registry_pin.clone());

            // The USER's pin, restored from its localStorage mirror. It only
            // ever outranks the deployment's — never replaces it — so restoring
            // it here rather than in the seed above keeps the precedence in one
            // place (`session_config::pinned_registry`). A user who pinned a
            // registry and reloaded must not be silently moved back onto the
            // deployment's, which is what a pin scoped to one window did.
            #[cfg(target_arch = "wasm32")]
            crate::shell::session_config::restore_user_registry_pin();

            // **The §4-B surface spawn is NOT here, and that is a finding.** It
            // was, for one run: phase 1 looked like the right home for "what the
            // user is looking at". It is not, and
            // `rekeyed_domain_heals_on_next_boot_window_surface` reds on it —
            // because a spawned window hydrates its persisted location, and on a
            // re-key that location names the RETIRED publisher until phase 2's
            // `peer_supersession::persist` records A→B. The contract is already
            // written down seventy lines up: *"loaded BEFORE anything hydrates
            // persisted navigation state ... a surface that decodes its stored
            // location before this lands would resolve against an empty map and
            // keep the dead peer for the life of that session."* Phase 1 loads
            // the records a PREVIOUS boot wrote; the one this boot discovers is
            // phase 2's. So the spawn stays behind the adoption.
            //
            // The overlay survives the same ordering only because it has a
            // re-point (`config_was_absent || adopted_identity`) that a spawned
            // window has no equivalent of.
            (cfg_path, cfg, config_was_absent)
        };

        let boot_class = crate::adapters::boot::BootClass::classify(
            durable_substrate,
            config_was_absent,
            had_persisted_keypair,
        );
        tracing::info!(
            boot_class = boot_class.label(),
            cold = boot_class.is_cold(),
            durable_tree = boot_class.tree_is_durable(),
            config_was_absent,
            "boot_load: classified"
        );

        tracing::info!("boot_load: phase 1 complete (durable config resolved, surface applied)");
        BootPlan {
            system_pid,
            primary_pid,
            cfg_path,
            cfg,
            config_was_absent,
            restorable,
            window_layout,
            shell_choices,
        }
    }

    /// The one NETWORK read on the boot path, lifted out of [`Self::boot_phase2`]
    /// so it can be awaited **holding no borrow of the app**.
    ///
    /// This separation is the entire point of the split and it is not cosmetic:
    /// on the deferred path the frame loop is already running, and a
    /// `RefCell::borrow_mut()` held across this await is the `FRAME SKIP` blank
    /// page that `AUDIT-BOOT-PATH` §4a warns the naive fix reproduces. Awaiting
    /// here, then borrowing to apply the result, is the shape `DispatchHandle`'s
    /// module doc describes.
    ///
    /// **One read serves both branches, and that is today's behaviour, not a
    /// change.** The old inline code had two `read_document()` call sites — a
    /// cold-boot one and a warm-boot one — under conditions (`config_was_absent`
    /// / `deployment.is_none() && !config_was_absent`) that are exhaustive and
    /// mutually exclusive, so exactly one ever fired. The `!config_was_absent`
    /// guard that made that true is documented as costing a second full D23
    /// deadline when it was missing (G1: 3244 ms → 6195 ms); hoisting keeps the
    /// property structurally instead of by a guard someone has to preserve.
    pub async fn boot_document_read() -> crate::shell::deployment_config::DocumentRead {
        crate::adapters::boot::boot_progress::step("deployment document"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
        let read = crate::shell::deployment_config::read_document().await;
        // The domain's default app theme (BR-21o-2): adopted from a document, or cleared by an origin that
        // says it has none. A 5xx, a refusal or silence says nothing about either, and keeps the default the
        // last boot was given.
        if read.config().is_some() || read.declares_no_document() {
            crate::base::theme_tokens::adopt_deployment_theme(read.config().and_then(|c| c.app_theme.as_deref()));
        }
        read
    }

    /// **Phase 2 of the boot — everything that depends on the per-domain
    /// deployment document** (`/entity-deployment.json`): the routing reconcile,
    /// supersession revalidation, origin registration and the home-site
    /// provision that follows from them.
    ///
    /// # Why it is a separate phase
    ///
    /// `AUDIT-BOOT-PATH-2026-08-27` §4: an application-tier boot step must not be
    /// able to blank the page. The document read is the only NETWORK await on
    /// this path, it is the step that has actually stalled in production, and
    /// it runs **after the frame loop is live** — so a stalled origin costs a
    /// late-arriving config, not a dead app.
    ///
    /// # The cost that was priced here, and why it turned out not to exist
    ///
    /// This function shipped behind `?boot=twophase`, default off, on the belief
    /// that deferring cost a visible flicker: the first frames rendering against
    /// a not-yet-reconciled config, so on a profile with no durable config the
    /// surface changes (chrome → the deployment's site) and the overlay re-points
    /// once the home is known. **That was real, and it was an artifact of taking
    /// the boot surface down at the rAF arm — not of the ordering.** The two are
    /// separate signals now ([`crate::adapters::boot::boot_progress`]): the frame loop goes live
    /// early, which is the entire anti-brick property, and the boot surface comes
    /// down when *this* function hands the page over. The user sees the same
    /// single transition they always did. There is no trade left to price, so
    /// this is the default and `?boot=inline` is only a control.
    ///
    /// # The bound this stage does NOT yet close
    ///
    /// The deferred **network** read holds no borrow of the app. The local tree
    /// work after it does — this function takes `&mut self`, so on the deferred
    /// path the rAF loop logs `FRAME SKIP` for its duration (normally
    /// milliseconds; the pathological ceiling is the `SEED_TIMEOUT_MS` seeds).
    /// That is a stutter on a painted page, not a blank one, and it is strictly
    /// better than today's behaviour, where the same window is spent before the
    /// loop exists at all. Removing it entirely means giving the deferred helpers
    /// an owned handle (`DispatchHandle` widened with `get`/`list`) instead of
    /// `&Peers`; that is the next stage and it does not change what the operator
    /// is being asked to look at.
    pub async fn boot_phase2(
        &mut self,
        plan: BootPlan,
        read: crate::shell::deployment_config::DocumentRead,
    ) {
        const SEED_TIMEOUT_MS: u32 = 5_000;
        let BootPlan {
            system_pid,
            primary_pid,
            cfg_path,
            mut cfg,
            config_was_absent,
            restorable,
            window_layout,
            shell_choices,
        } = plan;
        {
            let doc_outcome = read.label();
            let document = read.into_config();
            // The cold-boot arm: no durable config, so the document is the
            // deployment's chance to say what this profile should be. Applied
            // over the build default exactly as it was when this stood inline.
            let mut deployment = if config_was_absent {
                document.clone()
            } else {
                None
            };
            if let Some(dc) = &deployment {
                cfg = dc.apply_to(cfg);
            }
            // (R1) WARM-BOOT ROUTING RECONCILE — **replaces the old (1.2.5)
            // origin reconcile**, which used to sit ~200 lines below this and is
            // gone. Read the whole story before changing this block:
            // `docs/plans/DESIGN-RESILIENCE-RECONCILIATION-AND-ENTITY-DOCTOR.md`
            // §1.1a. Regression gate: `rekeyed_domain_heals_on_next_boot`.
            //
            // The incident (`ecdeos.org`, 2026-08-24): a domain re-keyed onto a
            // new publisher identity. Every returning visitor had persisted the
            // OLD publisher at first contact and never re-read the deployment
            // doc, so every request went to a publisher that no longer
            // publishes — newest WASM, 404s, and it looks like a working app.
            //
            // (1.2.5) was written for exactly this class and could not reach it,
            // for a reason worth stating because it is the general lesson: it
            // re-fetched only when the home peer's origin was **unregistered**,
            // which repairs *the origin for the peer you already have* and can
            // never repair *the peer you have being wrong*. On the incident the
            // first cold boot had registered that origin, so the gate was false
            // and the re-fetch never ran — the narrow gate did not merely fail
            // to help, it PREVENTED the broad path from running. Confirmed on
            // the operator's live profile: the `1978` warn is absent from the
            // boot log while three other `WARN`s printed.
            //
            // So: no gate on origin-presence. When the home is a REMOTE peer, the
            // domain's own doc is re-read and **identity** is compared. It costs
            // one same-origin GET of a ~400-byte document served
            // `max-age=0, must-revalidate` (measured on all four production
            // apexes), and only on the deployed-content-site path — a local or
            // demo home never pays it.
            //
            // What may be adopted is bounded by the trust boundary (design §8):
            // **routing facts only** — who publishes, where their artifacts
            // live, which registry to ask. Posture (`site_mode`, `surface`,
            // `window_type`) is a user preference and is NOT touched, which is
            // the invariant (1.2.5)'s comment got right and is preserved here.
            // Nothing the user holds state in is replaced, which is why this
            // does not wait on the atomic-vs-per-item adoption decision.

            let mut adopted_identity = false;
            // `!config_was_absent` — do not re-ask an origin this boot already
            // asked. When the config was absent the cold path above has ALREADY
            // fetched, and if that yielded `None` the origin is unreachable
            // *right now*; asking again buys nothing and costs another full
            // D23 deadline. Measured: without this the black-hole gate went
            // from 3244 ms to **6195 ms** with three stalled requests instead
            // of two — the suite stayed green and only the printed margin
            // showed it, which is the entire reason that budget prints on
            // success.
            //
            // The repair still lands, one boot later: the next load has a
            // durable config, `config_was_absent` is false, and the
            // `never_established` branch below runs then. That is the same
            // "reload is the universal repair" shape the rest of this design
            // targets, rather than a retry loop inside one boot.
            if deployment.is_none() && !config_was_absent {
                let stale_peer = cfg.home_site.peer_id.clone();
                // **The whole "which home wins" question moved out of this
                // function.** `session_config::decide_home` is the single
                // expression of it, pure and exhaustively gated natively; every
                // hard-won rule that used to be spelled out here — why the
                // signal is the WHOLE build default rather than an empty field,
                // why `peer_id.is_empty()` is a sentinel and not a test, why
                // `id.is_empty()` is dead code that can never fire — lives in
                // its doc comment now, next to the code that obeys it.
                // (B2) **READ the document on every warm boot; ADOPT only what a
                // remote-home profile does not own.** The fetch used to sit
                // inside the `!home_is_local` gate, which conflated two
                // different questions — *may we adopt this profile's home?* and
                // *may we read the domain's document at all?* — and answered
                // both with the first. A profile whose home is LOCAL therefore
                // re-read `/entity-deployment.json` exactly never, which cost it
                // three things it is entitled to and does not own:
                //
                //   1. **Origins.** The registration loop below is inside
                //      `if let Some(dc) = &deployment`, so a local-home profile
                //      never adopted a moved origin — the CDN-move repair landed
                //      for the deployed content-site profiles and for nobody
                //      else. Origins are routing facts about OTHER peers; there
                //      is nothing of this profile's in them.
                //   2. **Supersession revalidation** (F2, below). It runs only
                //      when a document was read this boot, so a local-home
                //      profile's durable retirement records were never
                //      re-examined against their own premise — boot audit B-5,
                //      the same gap from the other end.
                //   3. **Reportability.** `deployment-config: applied |
                //      unreachable | not served` is emitted by `fetch()` itself.
                //      With no fetch there is no line at ANY level, which is why
                //      a devops seat could see nothing and correctly conclude
                //      nothing — the observation that made the two halves of
                //      this incident look inconsistent.
                //
                // **What does NOT change, and it is the whole reason the gate
                // was written this way:** the obvious fix — dropping the
                // `home_is_local` guard outright — is wrong and already rejected
                // on the record. An empty `peer_id` is a documented sentinel for
                // *the system peer* (`set_home_site`, `repair_for_deleted_peer`),
                // so adopting the document's home every boot would overwrite a
                // local-home user's deliberate setting, violating R1's own
                // invariant that routing may be adopted and preferences may not.
                // So the guard moves off the FETCH and onto the ADOPTION, which
                // is where it always belonged.
                //
                // Cost: one same-origin GET of a ~400-byte document, bounded by
                // D23, on warm boots that previously paid nothing. The
                // `!config_was_absent` guard above still prevents the second
                // fetch within one boot — the regression that took G1 from
                // 3244 ms to 6195 ms and that only a budget printing on success
                // caught.
                // The read itself was hoisted to `boot_document_read` (see its
                // doc comment) — it is the same single fetch this line used to
                // make, awaited before any borrow of the app is taken. The
                // branch stays exactly where it was, because *what the document
                // is allowed to do* is decided here and nowhere else.
                deployment = document.clone();
                // **The decision is not made here.** `decide_home` is pure and
                // lives beside the config it reasons about
                // (`session_config::decide_home`), so every combination of
                // provenance × declaration is gated by `make test` on both arms
                // instead of only through a browser — the same split as
                // `pinned_registry`, and for the same reason.
                //
                // What used to stand here was an inline chain over
                // `never_established` / `home_is_local` / `new_peer != stale_peer`,
                // and it carried the defect: `home_is_local` reads *"the user set
                // this"* as *"the user set this to something LOCAL"*, so a user
                // who chose a cached FOREIGN site had it overwritten on the next
                // boot and got a durable supersession record naming their own
                // choice as retired. Gate:
                // `a_home_the_user_chose_is_not_overwritten_by_the_deployments_declaration`.
                //
                // An absent/empty declared peer is a document declining to say,
                // never a statement that this profile's home is wrong — a
                // truncated file must not be able to re-home a working browser.
                let declared = deployment
                    .as_ref()
                    .and_then(|dc| dc.home_site.as_ref().map(|h| h.peer_id.as_str()))
                    .filter(|p| !p.is_empty());
                let decision = crate::shell::session_config::decide_home(&cfg, &system_pid, declared);
                match decision {
                    // **The first contact that failed, run late.** Not a re-key:
                    // nothing was ever adopted, so there is no divergence and no
                    // retired publisher to record. Routing alone is not enough
                    // — it would leave the profile reachable but permanently on
                    // the build-time surface, so a kiosk deployment would boot
                    // into windowed chrome forever. Apply the WHOLE document,
                    // which is what the cold path would have done.
                    //
                    // Applied over the CURRENT config, never over
                    // `boot_default()`: `apply_to` only sets fields the document
                    // actually declares, so anything it is silent about survives.
                    crate::shell::session_config::HomeDecision::FirstContact => {
                        if let Some(dc) = &deployment {
                            tracing::warn!(
                                new_peer = ?declared,
                                "boot_load: this profile never read the deployment \
                                 document — applying it now (a first contact that \
                                 failed, recovered on a later boot)"
                            );
                            cfg = dc.apply_to(cfg);
                            adopted_identity = dc.home_site.is_some();
                        }
                    }
                    // The home came from a deployment and the deployment now
                    // names someone else. This is incident A, and adopting is
                    // correct **because the value was theirs**.
                    crate::shell::session_config::HomeDecision::AdoptDeclared => {
                        if let (Some(dc), Some(new_peer)) = (&deployment, declared) {
                            tracing::warn!(
                                stale_peer = %stale_peer,
                                new_peer = %new_peer,
                                "boot_load: warm boot — the domain now publishes under a \
                                 DIFFERENT identity; adopting the new routing facts \
                                 (posture preserved)"
                            );
                            // The whole `SiteRef`, not just the peer: if the
                            // publisher moved, the domain's declaration of
                            // *which* site is home is the authority, and keeping
                            // a site id from the retired publisher can leave a
                            // dangling home under the new one.
                            if let Some(home) = dc.home_site.clone() {
                                cfg.home_site = home;
                                cfg.home_site_source =
                                    crate::shell::session_config::HomeSource::Deployment;
                            }
                            // NOTE: the pin used to be adopted HERE, and that was
                            // the defect. It is a routing fact, so it is
                            // refreshed by the block below on every boot that
                            // read a document — not only on the boots where the
                            // home peer also happened to move. Two writers of one
                            // value is the drift shape (C15); there is one now.
                            //
                            // Record the supersession DURABLY. This is what
                            // repairs every *other* durable reference to the
                            // retired peer — every window's nav state, the
                            // overlay's, and anything added later — without
                            // enumerating any of them.
                            //
                            // It must be durable because this branch runs
                            // exactly ONCE: the next boot's config already
                            // agrees with the domain, so there is no divergence
                            // left to detect. An in-memory-only record would
                            // repair whatever happened to be open and nothing
                            // else, ever again.
                            crate::adapters::storage::peer_supersession::persist(
                                &self.peer_manager,
                                &system_pid,
                                &stale_peer,
                                new_peer,
                            )
                            .await;
                            adopted_identity = true;
                        }
                    }
                    // **The user chose this home. Report, do not obey.**
                    //
                    // A divergence here is a fact about the world worth stating
                    // — the domain publishes as someone else and this profile is
                    // deliberately pointed elsewhere — but it is not a fault and
                    // it is not ours to reconcile. Writing a supersession record
                    // here would name the user's own choice as *retired* and
                    // rewrite every stored reference to it, which is the defect
                    // this arm exists to remove.
                    //
                    // This line is the D13 channel for the whole class, and it
                    // is what the health check reads: without it, "we kept your
                    // choice" and "there was nothing to decide" are the same
                    // silence.
                    crate::shell::session_config::HomeDecision::KeptUserChoice => {
                        tracing::info!(
                            chosen_peer = %stale_peer,
                            declared_peer = ?declared,
                            decision = decision.label(),
                            "boot_load: the domain declares a different publisher, and this \
                             profile's home was chosen by the user — keeping it. Routing \
                             facts are still adopted; the home is not"
                        );
                    }
                    // (B2) The local-home profile. The document was READ — its
                    // origins are adopted below, F2 revalidation has its input,
                    // and `fetch()` has already logged `applied` / `unreachable`
                    // / `not served`. Nothing it declares about the HOME is
                    // touched: that is this profile's own setting, and adopting
                    // it here is the rejected fix, not the fix.
                    crate::shell::session_config::HomeDecision::LocalHome => {
                        tracing::debug!(
                            home_site = %cfg.home_site.id,
                            document = doc_outcome,
                            decision = decision.label(),
                            "boot_load: local home — deployment document read for routing only \
                             (origins, supersession revalidation); the home is this profile's own \
                             and is not adopted from it"
                        );
                    }
                    crate::shell::session_config::HomeDecision::Unchanged => {
                        // The same publisher, a different home site (`B-475`): a routing fact, adopted.
                        let declared_home = deployment.as_ref().and_then(|dc| dc.home_site.as_ref());
                        if let Some(home) = crate::shell::session_config::home_site_moved(&cfg, declared_home).cloned() {
                            tracing::warn!(
                                held = %cfg.home_site.id,
                                declared = %home.id,
                                "boot_load: warm boot — the domain moved its home site on the same publisher; adopting it"
                            );
                            cfg.home_site = home;
                        }
                    }
                }
            }
            // REFRESH the remaining deployer-owned ROUTING knobs from the
            // document — every boot that read one, not only the boots where the
            // home peer moved.
            //
            // R1 established *routing facts may be adopted, preferences may not*
            // and then applied it to `home_site` and `origins`, leaving these two
            // behind in different shapes of the same defect (AP36 — the guard
            // answering one question while standing in for another):
            //
            //   * `name_registry_pin` was written inside the `AdoptDeclared` arm
            //     above, so a deployment that ADDED or MOVED its registry pin
            //     reached a returning profile only if the home peer changed in
            //     the same publish. `entitychurchfoundation.org` declares a pin
            //     whose peer differs from its home peer, so this is the deployed
            //     shape, not a hypothetical one.
            //   * `name_resolver_max_ttl_ms` was refreshed on NO warm boot at
            //     all — only by `apply_to` on a cold one — so a deployer
            //     tightening the §6a resolver ceiling reached nobody who had
            //     already booted. That is the knob that protects the consumer
            //     against the registry, which makes it the worse of the two to
            //     leave stale.
            //
            // Same reachability as the origins loop below: gated on *a document
            // was read*, never on what the home did.
            //
            // **Posture IS here now, as of B-21** — `apply_posture_to`, just
            // below. It used to be excluded on the reading that *routing is
            // adopted and preferences are not*, which is design §8's trust
            // boundary and is still right; what was wrong was taking "already
            // visited" as the test for whether a preference was the user's.
            // §4.2's provenance axis is the test, the override mark is how it is
            // recorded, and the census records which side each field is on.
            if let Some(dc) = &deployment {
                // **Say what was read and NOT adopted (B-21).** The census above
                // is deliberate — posture is not routing — but the boot log said
                // nothing about the withheld half, so the only line a deployer
                // had was `deployment-config: applied …`, emitted at FETCH time
                // and meaning *served and parsed*. A deployer who changed
                // `site_mode.show_toggle` and watched it not take had no way to
                // tell "my document is wrong" from "the document is right and
                // this profile will never take it".
                //
                // Self-guarding by construction: `posture_not_adopted` compares
                // DECLARED against EFFECTIVE, so the first-contact arm above —
                // which really does apply the whole document — leaves nothing to
                // report, and a profile that already agrees reports nothing
                // either. No warm/cold branch to keep in sync.
                //
                // WARN, not INFO: on a healthy deployment this is silent, and
                // when it fires it is the single most useful line in a "my
                // deployment setting isn't taking" report. It does **not** mean
                // anything is broken, which is why it says *by design*.
                // **REFRESH POSTURE, per field, on every boot that read a
                // document (B-21).** Posture is publisher-owned (design §4.2);
                // what protects the end user is the OVERRIDE MARK, not the fact
                // that they have visited before. Applied BEFORE the report
                // below, so `posture_not_adopted` names exactly the fields the
                // user actually set — which is what it was always computing
                // (declared vs EFFECTIVE), so it needed no change to stay
                // self-guarding.
                cfg = dc.apply_posture_to(cfg);
                let withheld = dc.posture_not_adopted(&cfg);
                if !withheld.is_empty() {
                    for (field, declared, effective) in &withheld {
                        tracing::warn!(
                            field = %field,
                            declared = %declared,
                            effective = %effective,
                            "boot_load: the document declares this posture field and this \
                             profile will NOT adopt it — the END USER set this field, so \
                             their choice outranks the declaration (every posture field they \
                             did not set has just been refreshed)"
                        );
                    }
                    tracing::warn!(
                        fields = withheld.len(),
                        "boot_load: deployment posture applied EXCEPT these fields, which \
                         carry a user override — tell the user to change them back if the \
                         deployment's value is the one they want"
                    );
                }
                use crate::shell::session_config::{decide_routing_refresh, RoutingRefresh};
                // The pin. `cfg.name_registry_pin` is only ever the DEPLOYMENT's
                // seed — a user's pin lives in the localStorage mirror and wins
                // at every read via `pinned_registry()` — so refreshing this
                // cannot overwrite a user's choice. Guarding it "for safety"
                // would instead freeze the deployment's own value, which is the
                // `put_if_absent` mistake `origins` already paid for.
                let pin_decision = decide_routing_refresh(
                    cfg.name_registry_pin.as_ref(),
                    dc.name_registry_pin.as_ref(),
                );
                if let RoutingRefresh::Adopt(pin) = &pin_decision {
                    tracing::warn!(
                        pin_peer = %pin.peer_id,
                        pin_origin = %pin.origin,
                        was = ?cfg.name_registry_pin.as_ref().map(|p| p.peer_id.clone()),
                        "boot_load: the domain declares a DIFFERENT name-registry pin; \
                         adopting it (the user's own pin, if any, still outranks it)"
                    );
                    cfg.name_registry_pin = Some(pin.clone());
                } else {
                    tracing::debug!(
                        decision = pin_decision.label(),
                        "boot_load: name-registry pin not refreshed"
                    );
                }
                // The §6a resolver ceiling. Deployer-only — there is no surface
                // where a user sets it — so the document is authoritative
                // whenever it speaks, and silence leaves the held value alone.
                let ttl_decision = decide_routing_refresh(
                    cfg.name_resolver_max_ttl_ms.as_ref(),
                    dc.name_resolver_max_ttl_ms.as_ref(),
                );
                if let RoutingRefresh::Adopt(ms) = &ttl_decision {
                    tracing::warn!(
                        max_ttl_ms = %ms,
                        was = ?cfg.name_resolver_max_ttl_ms,
                        "boot_load: the domain declares a DIFFERENT name-resolver TTL \
                         ceiling; adopting it"
                    );
                    cfg.name_resolver_max_ttl_ms = Some(*ms);
                } else {
                    tracing::debug!(
                        decision = ttl_decision.label(),
                        "boot_load: name-resolver TTL ceiling not refreshed"
                    );
                }
            }
            // (F2) REVALIDATE the durable supersession records against the live
            // deployment document, and drop the ones it contradicts.
            //
            // Audit finding F2: a supersession was written durably with no
            // delete path, no listing and no expiry, so a transient bad
            // `/entity-deployment.json` became PERMANENT client state that
            // survived the origin being fixed. Recovery was clear-site-data,
            // which with no export costs the user everything else too — brick
            // matrix cell **#6 at E5**. Re-reading the record's premise on every
            // boot that has a document moves it to **E1: a reload repairs it**.
            //
            // Three things about this block are load-bearing, and all three are
            // the difference between a repair and a new way to lose data:
            //
            // 1. **It runs AFTER the adoption above, never before.** A second
            //    re-key (`A→B` recorded, the domain now publishes `C`) arrives
            //    as a document that agrees with no existing record until
            //    adoption has written `B→C`. Checking first would delete `A→B`,
            //    the record a window still on `A` depends on.
            // 2. **The authority is the DOCUMENT, not `cfg.home_site`.** The
            //    config may hold a persisted value the document never spoke to;
            //    revalidating against ourselves would be circular and would let
            //    a local edit retire a record the domain still stands behind.
            // 3. **No document means no change.** `deployment` is `None` when we
            //    are offline, when the doc declined to name a home peer, or when
            //    D23's deadline expired — and the last of those is *more* likely
            //    since C1 bounded the fetch, not less. A truncated document must
            //    never be able to wipe a valid repair, which is the same rule
            //    the adoption path states as "says nothing" ≠ "says something
            //    different".
            // 4. **The document can now AFFIRM more than its home peer.**
            //    `origins` is a map and a domain may host several publishers
            //    (`hosted_peer_origins` above logs when it does), so judging
            //    every record against the home peer alone deleted correct
            //    records about the others — written on one boot, gone the next,
            //    forever (§1.1f). What widened is the *declared* set, NOT the
            //    routed one: an `origins` entry says "reachable here", which a
            //    retired peer deliberately stays through a re-key transition.
            if let Some(dc) = deployment.as_ref() {
                // Adoption before revalidation — the ordering in note 1, which
                // the declared set is subject to exactly as the inferred home
                // re-key is.
                crate::adapters::storage::peer_supersession::adopt_declared(
                    &self.peer_manager,
                    &system_pid,
                    &dc.superseded,
                )
                .await;
                crate::adapters::storage::peer_supersession::revalidate(
                    &self.peer_manager,
                    &system_pid,
                    dc.affirmed_home(),
                    &dc.superseded,
                )
                .await;
            } else {
                tracing::debug!(
                    "peer-supersession: no live deployment document this boot — records \
                     left untouched (absence of evidence is not evidence)"
                );
            }
            // **Report the heal, once (D13).** `list_origins` resolves retired
            // publishers on every read and is otherwise completely silent — which
            // is exactly how the 2026-09-05 Apps incident would recur unnoticed:
            // the fault heals, nobody can tell it ever existed, and the next
            // surface that forgets to consume the fact looks identical to one
            // that consumed it. Taken here rather than in `list_origins` because
            // that runs every frame; taken AFTER `revalidate` so it reports the
            // records this boot actually settled on. A boot where nothing moved
            // logs nothing (AP54).
            {
                let (before, after, resolved) = crate::domain::content_site::origins::supersession_effect(
                    &self.peer_manager,
                    &system_pid,
                );
                if !resolved.is_empty() {
                    for (retired, live) in &resolved {
                        tracing::info!(
                            retired = %retired,
                            live = %live,
                            "site-origins: a registered publisher is RETIRED — reads resolve \
                             forward to its successor (the registry row is left in place; the \
                             resolve is read-time, so a corrected document can still drop it)"
                        );
                    }
                    tracing::info!(
                        rows_before = before,
                        rows_after = after,
                        resolved = resolved.len(),
                        "site-origins: supersession applied to the origin registry"
                    );
                }
            }

            // **B-24 — re-point the live surfaces, now that the map has
            // settled.** The asymmetry this closes: the origin registry is
            // re-resolved after a phase-2 adoption (just above) and persisted
            // *navigation* state was not.
            //
            // On the boot that first reads a DECLARED succession, the record
            // does not exist when the overlay decodes its location in phase 1 —
            // `peer_supersession::load` installs what a PREVIOUS boot wrote, and
            // `adopt_declared` writes this one's here. So `hydration_job`'s
            // re-resolve ran against an empty map (correctly reporting
            // `AlreadyResolved`) and `boot_load`'s corrective re-point is gated
            // on `config_was_absent || adopted_identity`, neither of which a
            // declaration that does not move the home sets. Nothing re-pointed
            // the reader and they spent the whole load on a publisher that
            // 404s. The re-key path has no such gap: it moves the home, so
            // `adopted_identity` is true and the re-point fires on its
            // discovering boot.
            //
            // **Ordering: after `revalidate`, not between it and
            // `adopt_declared`.** `revalidate` can DROP a record this boot's
            // document no longer stands behind, so correcting in between would
            // re-point a reader onto a succession that is about to be retracted.
            // Same rule, same reason, as the origin-registry report above being
            // taken after rather than before.
            //
            // **In-memory, with a repaint, and no tree write** — the record
            // stays the single durable statement of the succession, so a later
            // `revalidate` that drops a false one un-does this too.
            {
                let overlay_moved = self
                    .site
                    .overlay
                    .as_ref()
                    .map(|o| o.repoint_if_retired())
                    .unwrap_or(crate::shell::views::content_site::model::Hydration::AlreadyResolved);
                let windows_asked = self.window_manager.repoint_after_supersession();
                // Reported only when something actually moved (AP54): a boot
                // where no publisher was retired is the overwhelming majority
                // and must stay silent, or the line is noise that teaches the
                // next reader to skip it.
                if overlay_moved == crate::shell::views::content_site::model::Hydration::Repointed {
                    tracing::info!(
                        windows_asked,
                        "peer-supersession: the overlay was parked on a publisher this boot \
                         learned was RETIRED, and has been re-pointed at its successor \
                         (declared succession — the record did not exist when the location \
                         was decoded)"
                    );
                }
            }
            // DERIVE the runtime surface from the durable `boot_surface` — boot
            // lands where config says, not wherever a previous session's toggle
            // last left it. Everything else on the entity (boot_surface,
            // home_site, posture) is PRESERVED — re-seeding a default over a
            // persisted config was the original clobber bug.
            cfg.active = cfg.active_from_boot_surface();
            match self
                .peer_manager
                .put_and_wait(&system_pid, &cfg_path, cfg.to_entity(), SEED_TIMEOUT_MS)
                .await
            {
                Ok(()) => tracing::info!(
                    boot_surface = %cfg.boot_surface.describe(),
                    active = cfg.active,
                    home_site = %cfg.home_site.id,
                    show_toggle = cfg.site_mode.show_toggle,
                    "boot_load: session config resolved (config preserved, surface derived)"
                ),
                Err(e) => tracing::error!(error = %e, "boot_load: session config write failed"),
            }
            // Mirror the routing facts where a DEAD app can still be read.
            //
            // The `ecdeos.org` re-key was undiagnosed for days not because the
            // failure was subtle but because nothing could state it: the profile
            // logged `boot_load: complete`, armed its frame loop, installed its
            // watchdog and rendered local content, while every remote path under
            // the retired publisher 404'd. Diagnosing it needs one comparison —
            // who this profile is pointed at, beside who the domain says
            // publishes it — and the second half is a plain GET the L1 recovery
            // console already makes. This is the first half, put somewhere that
            // console can reach: it cannot decode the tree, by design, because it
            // has to work when the peer does not boot.
            //
            // Placed AFTER the supersession revalidation above so the mirror
            // shows the repaired state rather than a snapshot mid-repair, and
            // after `cfg` is final so `home_site` is the adopted value. Nothing
            // branches on it — it exists to be reported, and it is rewritten
            // every boot, which is what keeps it a mirror rather than a second
            // source of truth (AP17/AP30).
            crate::adapters::boot::boot_diagnostics::write_routing_mirror(
                &cfg.home_site.peer_id,
                &cfg.home_site.id,
                &crate::adapters::storage::peer_supersession::snapshot(),
            );
            // Same move for the §6a resolver ceiling: mirror the durable value
            // where a resolution can read it. The shell's `name` verb runs in a
            // `spawn_task` holding no config, and a ceiling that applies only
            // where a handle happened to be threaded is the half-reachable-gate
            // shape. Set from the RESOLVED config, so a deployment's value and a
            // returning profile's persisted one land identically.
            crate::shell::session_config::set_active_resolver_ceiling(cfg.name_resolver_max_ttl_ms);

            // And the §7.4 registry pin, by the same mechanism and for the same
            // reason. Setting it from the RESOLVED config is the load-bearing
            // half: a warm boot never re-fetches `/entity-deployment.json`, so a
            // pin installed at fetch time would be present on a cold boot and
            // absent on every one after it — a default that works once [AP22].
            crate::shell::session_config::set_active_registry_pin(cfg.name_registry_pin.clone());

            // NOTE: the old "(1.2.5) Warm-boot origin RECONCILE" stood here. It
            // is **retired, not moved** — superseded by the (R1) routing
            // reconcile above, which subsumes it: re-reading the doc whenever the
            // home is remote covers the missing-origin case (1.2.5) was written
            // for *and* the wrong-identity case it structurally could not reach.
            // Deliberately not kept as a sibling — two reconcilers with
            // overlapping triggers is how the first one came to hide the second.

            // (1.3 cut 2b) Register every HTTP origin the per-domain deployment
            // config declares, durably and **authoritatively adopted**
            // (`adopt_deployment_origin` — see below; this used to be
            // `put_if_absent`, and that rationale is retired), under the system
            // peer. This is how a generic bundle on a CDN learns where each
            // hosting peer's published artifacts live — the resolver HTTP-polls
            // these on first browse — without a per-domain WASM rebuild. Covers
            // the home peer's origin too; the `ENTITY_HOME_ORIGIN` env fallback
            // in the home-provision branch below only fires when no deployment
            // config supplied it.
            //
            // **Reachability, stated because it bounds the fix above:** this
            // loop runs only when a document was READ this boot. A warm boot
            // whose home is LOCAL never re-reads one (the `!home_is_local` gate
            // on the R1 re-fetch), so a local-home profile never adopts a moved
            // origin. That is map-B2, and until it lands the CDN-move repair
            // covers the deployed content-site profiles and not the rest.
            if let Some(dc) = &deployment {
                // Four of these at a 5 s seed timeout each is the bulk of the
                // bounded worst case the boot audit measures (§2).
                crate::adapters::boot::boot_progress::step("content origins"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
                // Collect the resolved (peer, origin) pairs as we register them,
                // to hand to the site-discovery warm-up below — sourced here
                // rather than read back via `list_origins` because the Worker-arm
                // cache mirror isn't seeded for the freshly-written registry
                // prefix yet at boot (`feedback_worker_cache_get_needs_subscription`).
                let mut warm_targets: Vec<(String, String)> = Vec::new();
                for (target_peer, origin) in &dc.origins {
                    // Expand `""`/`self` to the SPA's own origin (the portable
                    // same-origin CDN case — the registry treats an empty origin
                    // as unregistered, so we store the concrete URL).
                    let Some(resolved) = crate::shell::deployment_config::expand_origin(origin) else {
                        tracing::warn!(
                            target_peer = %target_peer,
                            "boot_load: deployment-config origin is same-origin but \
                             window.location.origin is unavailable — skipping"
                        );
                        continue;
                    };
                    // **Adopt, do not merely seed.** This used to be
                    // `put_if_absent`, on the rationale that a returning user's
                    // override wins — but an absence check cannot tell "the user
                    // overrode this" from "we wrote it ourselves last boot", so a
                    // domain that moved a peer's origin (new CDN, same publisher
                    // identity) left every returning profile on the old one
                    // FOREVER. R1 does not catch that: it compares identity, and
                    // the identity did not change. The override is now marked,
                    // which is the only thing that can actually deliver the
                    // stated rationale (AP30 / D24, one layer down from the
                    // record shape).
                    match crate::domain::content_site::origins::adopt_deployment_origin(
                        &self.peer_manager,
                        &system_pid,
                        target_peer,
                        &resolved,
                        dc.apps_only.contains(target_peer),
                        SEED_TIMEOUT_MS,
                    )
                    .await
                    {
                        Ok(outcome) => tracing::info!(
                            target_peer = %target_peer,
                            origin = %resolved,
                            outcome = ?outcome,
                            "boot_load: registered deployment-config origin"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            target_peer = %target_peer,
                            "boot_load: deployment-config origin seed failed"
                        ),
                    }
                    warm_targets.push((target_peer.clone(), resolved));
                }
                // Roster summary — the multi-tenant signal (design §8): how many
                // hosted-peer origins this domain declares. >1 means a
                // multi-tenant umbrella (the read-side `origins::list_origins`
                // is the canonical reachable roster the browse-all front-door
                // reads; this is the boot-time, race-free declared count).
                tracing::info!(
                    hosted_peer_origins = dc.origins.len(),
                    "boot_load: domain deployment hosts {} peer origin(s)",
                    dc.origins.len()
                );
                // §1.1f **item 3** — un-name the publishers this domain has
                // stopped declaring. The paired removal for the adopt loop
                // directly above (D9): that loop only ever ADDS, so before this
                // a peer a deployment stopped hosting kept a registered origin
                // that 404s on every visit — in the browse-all roster, in the
                // retry ladder, and in Doctor's `fetch-failure-by-peer`.
                //
                // Placed here, and the position is the argument:
                //
                // - **After the adopt loop**, so the rows the document *does*
                //   declare are already written and the listing it judges is
                //   final. Judging first would withdraw a row this same boot is
                //   about to re-seed.
                // - **Inside `if let Some(dc)`**, so no document means no change
                //   — `revalidate`'s precondition one field over, and for the
                //   same reason: D23's bounded fetch makes "no document" more
                //   common, and a truncated one must never be able to empty the
                //   registry.
                // - **Before `mirror_to_all_local_peers`** below, so what gets
                //   copied to the other local peers is the swept state.
                //
                // The exemptions live in `withdrawn_rows` and are gated there;
                // the one worth knowing at this call site is that the HOME peer
                // is passed from the RESOLVED `cfg`, not from the document — a
                // home the user chose (D25) may name a peer this document does
                // not host, and taking its origin away is strictly worse than
                // leaving a row a later document can correct.
                crate::domain::content_site::origins::unname_withdrawn_origins(
                    &self.peer_manager,
                    &system_pid,
                    &dc.origins,
                    &cfg.home_site.peer_id,
                    SEED_TIMEOUT_MS,
                )
                .await;
                // Warm each registered peer's site index NOW — fetch its
                // `sites.list` + manifests and write them through into my store —
                // so a foreign published peer's sites appear in the directory rail
                // on FIRST paint instead of only after a manual navigate. The
                // origin registration above records *where* a peer is; this
                // enumerates *what* it hosts (fire-and-forget; manifest-pinned).
                //
                // ⭐ Except a publisher the document lists for its APPS only
                // (`apps_only`, `B-257` chunk 4): it is registered above and on
                // My apps, and its sites are not this domain's to show.
                crate::domain::content_site::discovery::warm_peer_sites(
                    &self.peer_manager,
                    &system_pid,
                    crate::domain::content_site::origins::site_warm_targets(
                        &self.peer_manager,
                        &system_pid,
                        warm_targets,
                    ),
                    entity_sdk::exchange::Trigger::Startup,
                );
            }
            // Make the origin writers reach every reader. Both production
            // writers — the adopt above and the Registry Browser's *Open in
            // Site Browser* — register under the SYSTEM peer, while a Site
            // Browser reads the registry of the peer it is BOUND to
            // (`resolver.rs` `get_origin(peers, &self.our_peer_id, …)`). Those
            // agree only for a window on the system peer. A window bound
            // elsewhere — `open "Site Browser" @somepeer` in the Shell binds any
            // window to any local peer — reads an empty registry and reports a
            // site that resolved perfectly as unreachable.
            //
            // The read is deliberately NOT widened: the registry has to sit on
            // the same peer as the content cache (`site_cache_prefix`,
            // `resolve_from_my_store`), which is what makes a reload and an
            // offline read work. So the writers come to the readers instead.
            // Runs after the adopt loop, so the source is final before it is
            // copied. See `origins::mirror_to_all_local_peers` for the bound.
            crate::domain::content_site::origins::mirror_to_all_local_peers(&self.peer_manager).await;
            // `B-333` (DX §20-6): once per local peer, every conversation our share
            // kept gets its own keep, so taking a share back no longer stops
            // reading. Spawned, and read awaited inside: nothing here waits on it,
            // and a cold store cannot pass for *no conversations*.
            //
            // `B-373` half 2, in the same task, after it: once per local peer, the person's
            // files stored before CONTENT v3.9 are placed again (B runs it at every start-up).
            for pid in self.peer_manager.peer_ids() {
                let Some(writer) = self.peer_manager.dispatch_handle(&pid) else { continue };
                crate::adapters::entity::dispatch_ext::fence::spawn_tracked(async move {
                    let seeded = match crate::domain::kept::seed_conversation_keeps(writer.clone(), pid.clone()).await {
                        crate::domain::kept::Seeded::Already => true,
                        crate::domain::kept::Seeded::Done(n) => {
                            tracing::info!(peer = %pid, keeps = n, "conversation keeps seeded from the shares that kept them (B-333)");
                            true
                        }
                        crate::domain::kept::Seeded::NotYet(why) => {
                            tracing::warn!(peer = %pid, why = %why, "conversation keeps not seeded yet; the next start-up tries again (B-333)");
                            false
                        }
                    };
                    crate::domain::files::person_files::rechunk_once_logged(writer, pid).await && seeded
                });
            }
            // (1.4) Provision the home site — thin-lens, not eager warehouse
            // (boot-closure reframe). The bundled demo is seeded
            // ONLY when `home_site` is the LOCAL demo (empty/system peer +
            // demo id) — the offline floor / dev default. A `home_site`
            // pointing at another peer (a real content-site deployment) seeds
            // NOTHING here; that content materializes lazily from its origin
            // via the resolver on first browse (`origins.rs` + `MultiResolver`,
            // already built + e2e-proven). This replaces the OLD unconditional
            // `ensure_demo_site` in the synchronous `SiteOverlay::new` builder,
            // which seeded the demo on EVERY boot regardless of what the
            // deployment's home site actually is (D5 — boot deps are owned and
            // sequenced, not a construction side-effect; D9 — we seed only what
            // we chose to). Idempotent (gated on the manifest), arm-aware.
            crate::adapters::boot::boot_progress::step("home site"); // i18n-ignore — the pre-app boot surface is English by construction (index.html has no i18n); see boot_progress
            let home_peer = cfg.home_site.peer_id.clone();
            let home_id = cfg.home_site.id.clone();
            let home_loc = cfg.home_site.loc.clone();
            let home_is_local = home_peer.is_empty() || home_peer == system_pid;
            if home_is_local && home_id == crate::shell::views::content_site::DEMO_SITE_ID {
                crate::shell::views::content_site::ensure_demo_site(&self.peer_manager.folder_peer(&system_pid));
                tracing::info!(
                    home_site = %home_id,
                    "boot_load: provisioned bundled demo home site (local offline floor)"
                );
            } else if !home_is_local {
                // Remote thin-lens home (cut 2a): a real content-site
                // deployment whose home lives on ANOTHER peer. We seed NO
                // content — it materializes lazily from the peer's origin via
                // the resolver's HTTP-poll arm on first browse. Two things make
                // that work:
                //   (a) the site-origin registry must know WHERE that peer's
                //       artifacts are. The per-domain deployment config (cut 2b)
                //       is the production source — if it declared the home
                //       peer's origin, it was already registered in the (1.3)
                //       loop above, so here we only need the build-time
                //       `ENTITY_HOME_ORIGIN` env FALLBACK (cut 2a), seeded via
                //       `put_if_absent` (a returning user's override wins), under
                //       the SYSTEM peer (the overlay's peer), AWAITED so the
                //       first resolve reads it.
                //   (b) the overlay was constructed + seeded to the pre-config
                //       demo default BEFORE this config resolved. When NO durable
                //       session config pre-existed (`config_was_absent` — a fresh
                //       or wiped deployment) that seed is wrong, so re-point the
                //       overlay at the configured home. A returning boot that
                //       already has a persisted config + browse location is left
                //       alone (don't clobber where the user left off). We gate on
                //       config-presence directly. A seed-keyed boot class once
                //       stood here, read a fresh IDB boot as warm (the multi-tab
                //       election persists the seed before new_wasm looks), and
                //       silently SKIPPED this re-point, stranding a content-site
                //       deployment on the bundled demo (live trace, IDB-default
                //       arm). `BootClass` is now derived from this same fact.
                let home_origin_from_deployment = deployment
                    .as_ref()
                    .map(|d| d.origins.contains_key(&home_peer))
                    .unwrap_or(false);
                if home_origin_from_deployment {
                    tracing::debug!(
                        home_peer = %home_peer,
                        "boot_load: remote home origin came from the deployment config"
                    );
                } else if let Some(origin) = crate::shell::session_config::home_origin_default() {
                    match self
                        .peer_manager
                        .put_if_absent(
                            &system_pid,
                            crate::domain::content_site::origins::origin_path(&system_pid, &home_peer),
                            crate::domain::content_site::origins::origin_entity(&origin),
                            SEED_TIMEOUT_MS,
                        )
                        .await
                    {
                        Ok(seeded) => tracing::info!(
                            home_peer = %home_peer,
                            origin = %origin,
                            seeded,
                            "boot_load: registered remote home origin (env fallback)"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            "boot_load: remote home origin seed failed"
                        ),
                    }
                } else {
                    // **Ask before diagnosing.** This used to warn unconditionally,
                    // with the warning's own text conceding it could not tell the
                    // cases apart (*"it will only resolve if the origin is
                    // persisted/registered elsewhere"*) — and that escape hatch is
                    // what applies on a HEALTHY profile whose origin was persisted
                    // on an earlier boot. So the line fired on working profiles,
                    // and a devops seat debugging the stale-bundle incident read it
                    // as the cause: two round trips spent on a red herring.
                    //
                    // AP33, one surface out from the user, and it extends that
                    // entry from user-facing strings to LOG LINES — whose audience
                    // is someone debugging an incident at their least skeptical.
                    // The read is authoritative (`get_entity_async`, not the Worker
                    // cache mirror, which is unsubscribed for this prefix at boot
                    // and would answer `None` for every profile).
                    let registered = self
                        .peer_manager
                        .get_entity_async(
                            &system_pid,
                            &crate::domain::content_site::origins::origin_path(&system_pid, &home_peer),
                        )
                        .await
                        .ok()
                        .flatten()
                        .is_some();
                    if registered {
                        tracing::debug!(
                            home_peer = %home_peer,
                            document = doc_outcome,
                            "boot_load: remote home origin is registered from an earlier boot \
                             (no deployment-config entry this boot, ENTITY_HOME_ORIGIN unset)"
                        );
                    } else {
                        // (B3) `document` carries WHY there was no entry, and
                        // the four answers are not the same problem. `unheard`
                        // means we never reached the origin — the home may well
                        // resolve on the next load — while `not-served` means
                        // the domain genuinely declares nothing and somebody has
                        // to go add it. One field, because the alternative is
                        // the next incident debugged from a sentence that
                        // cannot tell them apart, which is C1 all over again.
                        tracing::warn!(
                            home_peer = %home_peer,
                            document = doc_outcome,
                            "boot_load: remote home has NO registered origin — no \
                             deployment-config entry, ENTITY_HOME_ORIGIN unset, and none \
                             persisted from an earlier boot. This home cannot resolve."
                        );
                    }
                }
                // Re-point the overlay when there is no durable config (a fresh
                // deployment) OR when (R1) just adopted a new publisher identity.
                //
                // The second case is load-bearing and was the easy half of this
                // fix to miss. The overlay's navigation state PERSISTS — its
                // `peer` field (`views/content_site/model.rs`, `ContentSiteState`)
                // still names the retired publisher — so repairing the session
                // config alone leaves the user parked on the dead peer while the
                // config reports healthy. That is the original defect in new
                // clothes: internally consistent, completely wrong, looks fine.
                // Re-using this existing navigate path (rather than rewriting the
                // persisted entity directly) keeps one code path for "point the
                // overlay at the configured home".
                if config_was_absent || adopted_identity {
                    if let Some(overlay) = self.site.overlay.as_ref() {
                        let uri = if home_loc.is_empty() {
                            format!("entity://{home_peer}/sites/{home_id}")
                        } else {
                            format!("entity://{home_peer}/sites/{home_id}/pages/{home_loc}")
                        };
                        overlay.navigate(&uri, &self.peer_manager);
                        tracing::info!(
                            target = %uri,
                            adopted_identity,
                            "boot_load: pointed overlay at remote home"
                        );
                    }
                }
            } else {
                // Local, non-demo home: a deployment that names a local site
                // other than the bundled demo. We don't seed it (the deployment
                // owns its own content); just record it.
                tracing::info!(
                    home_site = %home_id,
                    "boot_load: home site is local non-demo — not seeding (deployment owns it)"
                );
            }

            // §4-B Surfaces seam: boot straight into a maximized window on a
            // chosen peer. **Placed here — after the adoption, the supersession
            // record and the overlay re-point — and not earlier.** See the note
            // in phase 1 for what moving it costs: a window hydrates its
            // persisted location, and on a re-key that location names the
            // retired publisher until this boot's A→B record is written above.
            //
            // The EFFECTIVE surface this session is the persisted
            // `boot_surface`, except a `?boot_window=[{peer}:]{type}` URL
            // override (e2e/showcase, never production) wins — for the *spawn
            // only*. The override is deliberately NOT folded into `cfg`, so it
            // can't clobber the durable config (a normal reload still honors the
            // real persisted surface). In production `effective_surface` IS
            // `cfg.boot_surface`, so a persisted `Window` boots identically.
            let effective_surface = boot_window_override()
                .map(|raw| {
                    // `{peer}:{type}` or bare `{type}` (peer empty → system).
                    let (peer_id, window_type) = match raw.split_once(':') {
                        Some((p, t)) => (p.to_string(), t.to_string()),
                        None => (String::new(), raw),
                    };
                    // `?window=` is a developer override for the SURFACE, not
                    // for an address — the query grammar is `{peer}:{type}` and
                    // widening it to carry a URI is a separate decision.
                    crate::shell::session_config::BootSurface::Window {
                        peer_id,
                        window_type,
                        target: None,
                    }
                })
                .unwrap_or_else(|| cfg.boot_surface.clone());
            self.apply_window_surface(&effective_surface, &system_pid);

            // ⭐⭐ **Put the previous session's windows back.**
            //
            // **Placed immediately after the surface spawn, and inside this
            // same block, for the same reason that spawn is here and not in
            // phase 1** — a window hydrates its persisted location, and on a
            // re-key that location names the retired publisher until this
            // boot's A→B supersession record is written above. See
            // `BootPlan::restorable`.
            //
            // **After, not before**, so the configured startup surface takes
            // its pair's oldest claim first: the restore then skips that one id
            // instead of opening a second copy of it behind the maximized one —
            // and still re-opens every OTHER window of that type (`B-259`).
            // A FIRST visit: no durable config and nothing to put back. Taken
            // before the restore consumes the list.
            let first_visit = config_was_absent && restorable.is_empty();
            // Awaited before the restore decides (B-171), and only when there is
            // something to restore.
            // The setting itself whenever there is a window OR a layout to put
            // back; neither ⇒ nothing to decide, and nothing is awaited (B-171).
            let restore_on = if restorable.is_empty() && window_layout.0.is_none() {
                true
            } else {
                self.restore_windows_enabled().await
            };
            let enabled = restorable.is_empty() || restore_on;
            self.restore_windows(restorable, &system_pid, enabled);
            // ⭐⭐ **And put them back WHERE they were** (B-37) — immediately,
            // before the next frame: `Desks::sync` takes a window that is not
            // open out of its slot, so the layout has to arrive after the
            // windows it names and before anything places them.
            self.adopt_window_layout(window_layout.0, window_layout.1, restore_on);
            // The shell's own choices (B-265) — not behind restore: they are
            // not about windows.
            self.adopt_shell_choices(shell_choices);

            // ⭐ **Steps — the deployment's `startup`, then a link's `?open=` /
            // `?layout=`** (`B-134`, `crate::domain::open_link`, design §4). After the
            // restore, so the window a link names is the last one opened and the
            // one in front. A link is ephemeral like `?site=`: read here, written
            // nowhere. `layouts` are the document's, read live, never stored.
            //
            // `startup` runs on a first visit only — afterwards the windows are
            // the person's, and the restore above is what a return visit does.
            let no_layouts = std::collections::BTreeMap::new();
            let layouts = document.as_ref().map_or(&no_layouts, |d| &d.layouts);
            if first_visit {
                if let Some(startup) = document.as_ref().map(|d| &d.startup).filter(|s| !s.is_empty()) {
                    let links = crate::domain::open_link::expand(startup, layouts, &system_pid);
                    self.apply_open_links(links, &system_pid, "startup");
                }
            }
            let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
            let links = crate::domain::open_link::expand(&crate::domain::open_link::steps_from_query(&search), layouts, &system_pid);
            // A link that opened a window is the visitor asking for THAT window, so the site overlay is set
            // aside for this session (`SiteSurface::set_aside_for_link`; meta `-22-e` BR-22e-1). A `?site=` in the
            // same link names the surface outright and still wins (1.5 below).
            if self.apply_open_links(links, &system_pid, "link") {
                self.site.set_aside_for_link();
            }
        }
        // (1.5) Deep-link override: `?site={peer}/{site}/{page}` boots straight
        // into the site overlay at that page — the static→live round-trip ([F3]).
        // Ephemeral like `?boot_window=`: we navigate the overlay + force it on
        // for this session (`SiteSurface::hold_deeplink`), but never write the durable
        // config, so a normal reload honors the persisted surface. `self` ⇒ the
        // system peer (the overlay's own peer, where the demo site is seeded), so
        // a same-origin deep link resolves locally regardless of the publish
        // peer's id; a real peer-id routes through the resolver (origins/HTTP-poll).
        if let Some((peer, site, page)) = site_deeplink_override() {
            let is_self =
                peer == crate::domain::content_site::paths::SELF_PEER || peer.is_empty();
            let target_peer = if is_self { system_pid.clone() } else { peer };
            // A real (non-`self`) peer-id deep link addresses content published
            // same-origin at `/{peer}/sites/…` (the static→live round-trip from a
            // real publish peer — e.g. an ingested corpus's "Open in live peer"
            // banner). The content is NOT on the system peer, so the resolver must
            // HTTP-poll `{peer}`, which needs a same-origin origin entry. Seed one
            // `put_if_absent` (a deployment-config / home origin for this peer
            // already wins) BEFORE navigating, so the first resolve hits HTTP-poll
            // rather than a local read that 404s as "No site manifest". Mirrors the
            // §1.3 deployment-config origin registration above.
            if !is_self {
                if let Some(resolved) = crate::shell::deployment_config::expand_origin("") {
                    match self
                        .peer_manager
                        .put_if_absent(
                            &system_pid,
                            crate::domain::content_site::origins::origin_path(&system_pid, &target_peer),
                            crate::domain::content_site::origins::origin_entity(&resolved),
                            SEED_TIMEOUT_MS,
                        )
                        .await
                    {
                        Ok(seeded) => tracing::info!(
                            target_peer = %target_peer,
                            origin = %resolved,
                            seeded,
                            "boot_load: ?site deep-link — same-origin origin for foreign peer"
                        ),
                        Err(e) => tracing::error!(
                            error = %e,
                            target_peer = %target_peer,
                            "boot_load: ?site deep-link origin seed failed"
                        ),
                    }
                }
            }
            let uri = if page.is_empty() {
                format!("entity://{target_peer}/sites/{site}")
            } else {
                format!("entity://{target_peer}/sites/{site}/pages/{page}")
            };
            if let Some(overlay) = self.site.overlay.as_ref() {
                overlay.navigate(&uri, &self.peer_manager);
                tracing::info!(target = %uri, "boot_load: ?site deep-link → site overlay");
            }
            // Force the overlay on for this session even if the durable surface
            // is Chrome (the deep link is an explicit "show me this site" intent).
            self.site.hold_deeplink();
        }

        // (2) Remote-fixture hook (e2e / showcase; never production). Seed
        // the origin durably and AWAIT before navigating — the Phase-21 fix.
        if remote_fixture_requested() {
            tracing::debug!(primary = %primary_pid, "boot_load: remote_fixture — seeding origin then navigating");
            match self
                .peer_manager
                .put_if_absent(
                    &primary_pid,
                    crate::domain::content_site::origins::origin_path(&primary_pid, REMOTE_FIXTURE_PEER),
                    crate::domain::content_site::origins::origin_entity("/remote-fixture"),
                    SEED_TIMEOUT_MS,
                )
                .await
            {
                Ok(seeded) => tracing::info!(seeded, "boot_load: remote-fixture origin"),
                Err(e) => {
                    tracing::error!(error = %e, "boot_load: remote-fixture origin seed failed")
                }
            }
            if let Some(overlay) = self.site.overlay.as_ref() {
                overlay.navigate(
                    &format!("entity://{REMOTE_FIXTURE_PEER}/sites/labs"),
                    &self.peer_manager,
                );
            }
        }

        // (2b) `?revision_probe` — `B-85` increment 3. Runs the auto-version
        // probe on whichever arm is routing and publishes its report on
        // `window.__ENTITY_REVISION_PROBE__` for a gate to read. E2e/diagnostic
        // only; absent from the query string this is not reached.
        //
        // ⛔ It runs HERE, on the boot path, and that is the one thing about it
        // worth checking against `D23`: it is **not** a network await — every
        // step is a local dispatch — and it is behind a query flag, so no
        // ordinary boot pays for it. A probe of the storage layer has to run
        // where the storage layer is up and nothing else is competing for it.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if crate::probes::revision_probe::requested() {
            let reports = crate::probes::revision_probe::run(&self.peer_manager, &primary_pid).await;
            crate::probes::revision_probe::publish(&reports);
        }

        // (2c) `?share_probe` — `B-105`. Does a share actually author a
        // capability **in a browser**, and does a withdrawal write the entry
        // empty? The native suite answers both for Direct over a memory
        // transport (`ShareSync::sync_awaited`, `share::withdrawal_tests`); this
        // is the same pass in a browser, on whichever arm is routing.
        //
        // ⛔ Same `D23` reading as the revision probe above: every step is a
        // **local** dispatch (our own `system/capability` and our own
        // `system/tree`), so it is not a network await on the boot path — and it
        // is behind a query flag, so no ordinary boot pays for it. ⚠ It runs
        // here because the thing it measures is the reconcile's convergence as
        // the Worker arm's cache mirror seeds, which only exists while the
        // storage layer is coming up.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if crate::probes::share_probe::requested() {
            let report = crate::probes::share_probe::run(&self.peer_manager, &primary_pid).await;
            crate::probes::share_probe::publish(&report);
        }

        // (2c') `?same_pass_probe` — `B-178` step 5's measurement. Awaited, as
        // the share probe is: it waits on IndexedDB's commit and nothing else.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        crate::probes::same_pass_probe::run_if_requested(&self.peer_manager, &primary_pid).await;

        // (2d) `?commit_probe` — core-rust `K-47`'s wire falsifier. ⛔ **Spawned,
        // unlike the two above** (`D23`): it dials a network peer and then waits
        // on the gate's signals, so awaiting it here would hold the boot path on
        // the network. See `commit_probe`'s module doc.
        #[cfg(all(target_arch = "wasm32", feature = "probes"))]
        if let Some((address, subscriber)) = crate::probes::commit_probe::requested() {
            if let Some(handle) = self.peer_manager.dispatch_handle(&primary_pid) {
                let connect = self.peer_manager.connect_peer(&primary_pid, address);
                wasm_bindgen_futures::spawn_local(crate::probes::commit_probe::run(
                    handle,
                    primary_pid.clone(),
                    connect,
                    subscriber,
                ));
            }
        }

        // (3) Cache-awareness: pre-cache the MANIFESTS of every site each
        // registered foreign origin hosts, so the directory rail lists all of a
        // peer's sites BEFORE any is visited (page bodies still fetch lazily on
        // click). Fire-and-forget — never blocks boot; the rail re-renders
        // reactively as manifests land. (The "browse a bunch of sites" path.)
        self.precache_origin_sites(&system_pid);

        tracing::info!("boot_load: complete");
    }
}
