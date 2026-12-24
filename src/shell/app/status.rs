//! The always-on status bar's half of the frame: the summary, the gauges and
//! the gauge switch (`PLAN-2026-11-20-a` P6, the first owner group out of
//! `app.rs`). Its state is [`Status`], one field of [`EntityApp`], so nothing
//! here can reach the rest of the app: what the bar reads comes in as
//! arguments (plan §3b Q2).
//!
//! ⚠ Three files, three jobs, near-identical names: **this one** is the frame's
//! wiring and the bar's state; [`crate::shell::status_bar`] (`shell/status_bar.rs`) is
//! the bar itself — segments, layout, hysteresis, wording — and pure;
//! `dom/status_bar.rs` writes the cells.

#[cfg(target_arch = "wasm32")]
use super::EntityApp;
#[cfg(target_arch = "wasm32")]
use crate::adapters::entity::peers::Peers;

/// Is a settings re-read due? Once a second, and **on the very first frame**
/// (`last == 0.0`), so a profile that switched the gauges off does not spend a
/// whole second sampling before anybody asks.
///
/// Pure, so the interval is a `make test` case: its caller is a `cfg(wasm32)`
/// frame path that no native test can reach.
fn settings_recheck_due(last_ms: f64, now_ms: f64) -> bool {
    !last_ms.is_finite() || last_ms <= 0.0 || now_ms - last_ms >= 1_000.0 || now_ms < last_ms
}

/// The status bar's state: what the frame carries from one frame to the next.
#[cfg(target_arch = "wasm32")]
pub(super) struct Status {
    /// Last fingerprint written to the status bar (`#mode-display`), so the
    /// per-frame update only touches the DOM on a real change (a cheap string
    /// compare vs a DOM write every frame).
    last_text: Option<String>,
    /// **The status bar's own sampling hold** (`DESIGN-2026-09-16` §2).
    ///
    /// The sampler is dormant unless something holds it, and the bar's gauges
    /// need it held for the life of the tab. It lives here as an `Option` and
    /// **not** as an unconditional `monitor::sampler::hold()` at construction,
    /// because a hold nothing can release makes the on/off setting a lie that
    /// still costs ~377 ns a frame. Dropping this field is the whole of turning
    /// the gauges off.
    ///
    /// Consequence, stated: while this is held, closing the System Monitor no
    /// longer resets sampler history (the last-drop reset never fires). That is
    /// deliberate — the monitor now opens with history instead of a blank ring —
    /// and `a_held_status_bar_keeps_history_when_the_monitor_closes` names it.
    gauge_hold: Option<crate::shell::monitor::sampler::MonitorHold>,
    /// **The previous frame's app ranking, by window id** — the state half of
    /// the status bar's hysteresis (`status_bar::rank_apps`, which is pure and
    /// takes this as an argument rather than hiding it in a `thread_local`).
    ///
    /// The whole ranking is carried, not only the slots the bar shows, so an
    /// app sitting just outside the visible slots keeps its incumbency instead
    /// of re-entering as a newcomer every second.
    app_order: Vec<crate::shell::windowing::window::WindowId>,
    /// When the status-gauge preference was last read, in `Date::now()` ms.
    /// **Our own clock** — see [`settings_recheck_due`] and the note at the
    /// call site for why it cannot be the sampler's.
    settings_checked_ms: f64,
}

#[cfg(target_arch = "wasm32")]
impl EntityApp {
    /// Refresh the always-on status bar with a small live summary —
    /// open windows · peers · durability — so the bar carries useful
    /// at-a-glance state instead of a never-changing label. Cheap: only
    /// writes to the DOM when the computed string actually changed.
    pub(super) fn update_status_bar(&mut self) {
        // ✓ *Saved* only while saving works — never under a *saving is failing*
        // banner (AP83). Both readings in the bar take this one value.
        let saved = self.can_persist && self.save_watch.saving();
        self.status.update(&self.peer_manager, self.window_manager.open_count(), saved);
    }
}

#[cfg(target_arch = "wasm32")]
impl Status {
    pub(super) fn new() -> Self {
        Self {
            last_text: None,
            // Taken once, here, so the gauges have history from the first
            // second rather than from whenever somebody first looked. The
            // settings toggle drops and re-takes it (`sync_gauge_hold`); it is
            // taken at construction because the tree is not readable yet and
            // ON is the default, so a profile that switched it off spends at
            // most one second of sampling before the first read.
            gauge_hold: Some(crate::shell::monitor::sampler::hold()),
            app_order: Vec::new(),
            settings_checked_ms: 0.0,
        }
    }

    /// One frame of the bar: the summary, the gauges, the gauge switch.
    fn update(&mut self, peers: &Peers, windows: usize, saved: bool) {
        let peer_count = peers.peer_ids().len();
        let summary = crate::shell::status_bar::summary_text(windows, peer_count, saved);

        // ⚠ **Holding the sampler is not enough — something has to ROLL it.**
        // The hooks accumulate into a current-second bucket and `roll` is what
        // moves that bucket into the history rings. Until 2026-09-16 the ONLY
        // caller was the System Monitor window's own tick, so a status bar that
        // held the sampler recorded diligently into a bucket nobody ever
        // emptied: every hook fired, every accumulator grew, and `history()`
        // stayed empty forever. Found by the browser gate, not by reasoning —
        // the native tests call `roll` by hand, which is exactly why none of
        // them could see it (a test population that does the caller's job for
        // it cannot notice the caller is missing).
        //
        // It belongs on the frame path rather than in a window, for AP44's
        // reason: `roll` is per-tab state and every surface that reads history
        // needs it to have happened. The monitor keeps its own call — `roll`
        // only acts once a second and is already designed for several callers
        // ("the first to tick rolls it"), and with no holders `with_active`
        // returns before touching anything, so this is free when the gauges are
        // off.
        let now = js_sys::Date::now();
        crate::shell::monitor::sampler::roll(now);
        // ⚠ **This clock is OURS, and the first cut used the sampler's.**
        // `roll` reports whether the second turned — which looked like the one
        // cheap signal already on this path, and is not: `with_active` returns
        // early when nothing holds the sampler, so `roll` answers `false`
        // forever once the gauges are off. Gating the settings re-read on it
        // made the switch ONE-WAY — off was reachable and on was not.
        //
        // AP36, in the smallest possible form: the guard went on the
        // ACQUISITION (is the sampler running) when the question is a DECISION
        // (does the user still want it running), and the acquisition is the
        // thing the decision turns off. Found by reading `with_active` while
        // falsifying an unrelated neuter, not by a test.
        //
        // ⛔ **And not the standing `settings/ui` watch's dirty flag either**
        // (P6 audit, 2026-11-23, measured). It looks like the change signal a
        // poll should be replaced by, and it is not enough: on a warm boot the
        // first-frame read answered the DEFAULT on the Direct arm (the stored
        // entity was not readable yet), and no flag is guaranteed to follow once
        // it is. With flags dropped for 800 ms and the re-read driven only by
        // them, a stored OFF came back ON on Direct
        // (`a_stored_gauges_off_survives_a_reload_on_the_direct_arm`, red). A
        // tri-state read (`read_for_write`: here / absent / not yet) would close
        // that, but it needs a throttled retry while *not yet* (the Worker arm
        // warns per call when nothing covers the path), which is this clock again.
        if settings_recheck_due(self.settings_checked_ms, now) {
            self.settings_checked_ms = now;
            self.sync_gauge_hold(peers);
            // The top bar's two settings, on the same clock (a person flips them by hand).
            let sys = peers.system_peer_id();
            let s = crate::shell::views::settings::model::read_state_for(peers, sys);
            crate::shell::dom::top_bar_prefs::apply(s.top_banners, s.command_palette);
            crate::shell::dom::top_bar_prefs::set_bell(s.notice_bell);
            crate::shell::dom::top_bar_prefs::set_popups(s.notice_popups);
        }

        // With no hold the sampler answers an empty history, `segments` omits
        // every gauge, and the bar degrades to the three counts — which is the
        // off-switch working rather than a special case to write.
        let history = crate::shell::monitor::sampler::history();
        let metrics = crate::shell::status_bar::Metrics::from_history(
            &history,
            windows,
            peer_count,
            saved,
            &self.app_order,
        );
        // Carry the ranking forward — this is the state half of the bar's
        // hysteresis, and it is written back EVERY frame rather than only when
        // the second turns: a window closing between rolls must leave the
        // order, or a stale id keeps an incumbency nothing can spend.
        self.app_order = metrics.app_order();
        let all = crate::shell::status_bar::segments(&metrics);
        let cells = crate::shell::dom::util::status_bar_cells();
        let shown = crate::shell::status_bar::layout(&all, cells);

        // Write-on-change, per the WHOLE bar: a gauge moves once a second, so
        // keying on a cheap fingerprint keeps a still bar from touching the DOM
        // every frame (the property the old string compare had, kept).
        let fingerprint = format!("{cells}|{summary}|{shown:?}");
        if self.last_text.as_deref() != Some(fingerprint.as_str()) {
            crate::shell::dom::status_bar::render(&shown, &summary);
            self.last_text = Some(fingerprint);
        }
    }

    /// Take or drop the status bar's sampling hold to match the user's
    /// `status_gauges` setting.
    ///
    /// **Called once a second, not every frame** — the caller gates on
    /// [`settings_recheck_due`], our own clock. ⛔ Not on `sampler::roll`
    /// reporting that the second turned: `roll` answers `false` forever once
    /// nothing holds the sampler, which made the switch one-way (the note at
    /// the call site; the e2e gate `the_gauge_switch_turns_them_off_and_back_on`). A settings read is a
    /// tree read plus a CBOR decode, which is nothing at 1 Hz and is not
    /// nothing at 60; a preference a person flips by hand does not need frame
    /// resolution.
    ///
    /// Read per call and never retained, which is the [`SettingsModel`] shape
    /// the charter names as the safe one (AP41 is about *retaining* a
    /// construction read, not about taking one). A read that cannot see the
    /// stored entity yet answers the default — **on** — and self-heals on the
    /// next second: measured on a warm boot on the **Direct** arm (not readable
    /// at the first frame), while the Worker arm's mirror was already seeded
    /// (2026-11-23). The failure direction is "the feature you asked for is
    /// visible", never "your setting was silently discarded".
    ///
    /// Dropping the hold is a real off: the sampler goes dormant, `history()`
    /// answers empty and `segments` omits every gauge. There is no `enabled`
    /// branch anywhere in the bar.
    fn sync_gauge_hold(&mut self, peers: &Peers) {
        let want = Self::gauges_enabled(peers);
        match (want, self.gauge_hold.is_some()) {
            (true, false) => {
                self.gauge_hold = Some(crate::shell::monitor::sampler::hold());
            }
            (false, true) => {
                self.gauge_hold = None;
                // The carried ranking is about a history that no longer exists.
                self.app_order.clear();
            }
            _ => {}
        }
    }

    /// Read the status-bar gauge preference from the global settings entity
    /// (system peer, `settings/ui`). Defaults to **on** when the entity is
    /// absent — the same shape as `EntityApp::singleton_windows_enabled`,
    /// which defaults to its own historical behaviour.
    pub(super) fn gauges_enabled(peers: &Peers) -> bool {
        let sys = peers.system_peer_id();
        crate::shell::views::settings::model::read_state_for(peers, sys).status_gauges
    }
}

#[cfg(test)]
mod settings_recheck_tests {
    use super::settings_recheck_due;

    /// Once a second, and immediately on the first frame.
    #[test]
    fn a_settings_recheck_is_due_once_a_second_and_on_the_first_frame() {
        assert!(settings_recheck_due(0.0, 1.0), "the first frame must not wait a second");
        assert!(!settings_recheck_due(1_000.0, 1_500.0), "half a second is not due");
        assert!(settings_recheck_due(1_000.0, 2_000.0), "exactly a second is");
        assert!(settings_recheck_due(1_000.0, 9_000.0));
    }

    /// ⚠ **A clock that went backwards must not wedge the switch.** This is the
    /// same class as the defect this function exists to fix: the whole point is
    /// that the re-read cannot be stopped by anything the setting controls, and
    /// `Date::now()` is a wall clock that an NTP step or a suspend can move
    /// backwards. Never-due is the failure mode with no way out of it.
    #[test]
    fn a_clock_that_went_backwards_is_due_rather_than_never_due() {
        assert!(settings_recheck_due(9_000.0, 1_000.0));
        assert!(settings_recheck_due(f64::NAN, 1_000.0));
    }
}
