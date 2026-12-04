//! The `FRAME SKIP` wedge reporter — consuming a signal we already emitted.
//!
//! ## The failure this names, and why three detectors could not
//!
//! The rAF loop (`main.rs`) renders by taking `app.try_borrow_mut()`. When a
//! `spawn_local`'d task holds that borrow across an await that never resolves,
//! the borrow fails **every frame, for ever**: the callback logs `FRAME SKIP`,
//! returns immediately, and the next frame is already scheduled. Nothing
//! repaints and no event is handled, while native scrolling keeps working. That
//! is B-16's field report — *every input dead, scroll alive, no banner* — and
//! on 2026-09-22 it produced **no diagnosis at all**, because:
//!
//! - the **dead-instance detector** (`index.html`) requires a thrown
//!   `WebAssembly.RuntimeError`; a `try_borrow_mut()` returning `Err` throws
//!   nothing, so it is silent and correctly so;
//! - the **frozen-frame watchdog** beat *before* `frame()`, so it measured
//!   *rAF is firing* rather than *the app is rendering* — a permanently wedged
//!   app beat healthily for ever. Fixed with this (the beat moved inside the
//!   successful-borrow arm), which is what makes the watchdog see this class;
//! - and **`FRAME SKIP` itself** had one `tracing::error!` and no counter, no
//!   threshold, no escalation and no durable record. At 60 fps a wedge emitted
//!   thousands of lines and produced nothing a person could see.
//!
//! ⇒ The charter's *"a reporter that lives inside the thing that dies is not a
//! reporter"*, one step over: here the reporter lives **beside** the thing that
//! dies and reports on the wrong variable. **This module makes the variable the
//! honest one — not "is the loop alive" but "has a frame rendered".**
//!
//! ## Why counting here is sound, unlike the dead-instance case
//!
//! A `FRAME SKIP` is **evidence the rAF callback ran**. Unlike the 2026-09-15
//! trap burst — where the instance had stopped resolving its own closures and
//! anything inside the WASM was a corpse — during a wedge our Rust *is*
//! executing; it is only `frame()` that cannot borrow. So a Rust-side counter is
//! a live reporter, and that distinction is the whole licence for this file.
//!
//! **The drawing and the durable record still live in the shell**
//! (`__ENTITY_REPORT_WEDGE__` in `index.html`), for two reasons that are not the
//! liveness one: the banner must not be rendered by `frame()` — the thing that
//! is wedged — and the record belongs beside `entity_last_trap` under the same
//! rules (bounded, nothing branches on it, System Recovery renders it).
//!
//! ## One file, not a `_policy` split
//!
//! `watchdog.rs`/`watchdog_policy.rs` are split so the load-bearing decision is
//! testable without a DOM. The decision here is [`WedgeTracker`], which is plain
//! arithmetic with no `cfg` on it and is unit-tested below on the native target;
//! only [`report`] touches JS and it is wasm-gated. The property that split buys
//! is already held, so a second file would be ceremony.

// The tracker is driven only from the wasm rAF loop, but it is deliberately not
// `cfg`-gated: the whole point of keeping it pure is that `make test` gates the
// decision on the native target, where the loop does not exist to use it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

/// How long the loop must run without rendering a frame before we say so.
///
/// **The floor is a measured one, not a taste.** The deferred boot apply holds
/// `borrow_mut()` across its local tree awaits — a stated bound, documented in
/// `EntityApp::boot_phase2` — so legitimate `FRAME SKIP` runs exist on every
/// cold boot: *"normally milliseconds; the pathological ceiling is the
/// `SEED_TIMEOUT_MS` seeds"*, i.e. 5 s. 10 s clears that ceiling with the same
/// margin again, so the one legitimate producer of a long skip run cannot reach
/// this bar even in its pathological case.
///
/// It is **not** a measured constant in the other direction — nobody has timed
/// how long a person tolerates a dead UI — which is why `?framewedge=<ms>`
/// moves it and why the report says what it measured rather than asserting a
/// verdict about the cause.
pub const WEDGE_MS: f64 = 10_000.0;

/// The second condition, and it exists to kill one specific false positive.
///
/// Duration alone is not enough: a skip run that starts, is interrupted by the
/// tab being backgrounded for a minute (rAF paused), and resumes on a skip would
/// show a 60 s "wedge" after **two** frames. Requiring that the loop actually
/// *ran* this many times makes the claim structurally true — *the loop is alive
/// and has rendered nothing* — rather than merely consistent with the clock.
///
/// Derived from the threshold (one frame per 100 ms — ~6× slower than a 60 fps
/// loop, so it is a floor on liveness and not a frame-rate assumption) so the
/// test affordance moves one knob and keeps both conditions meaningful.
#[must_use]
pub fn min_frames_for(threshold_ms: f64) -> u32 {
    ((threshold_ms / 100.0) as u32).max(3)
}

/// What this frame means for the wedge question. **Four outcomes, kept apart
/// (AP40)** — in particular [`Wedged`](WedgeVerdict::Wedged) and
/// [`StillWedged`](WedgeVerdict::StillWedged) are not one "it is wedged" state:
/// the first is a fact arriving, the second is the same fact already delivered,
/// and collapsing them is how a wedge posts a banner every frame at 60 fps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WedgeVerdict {
    /// A skip, but the bar is not met. Logged (as it already was), nothing more.
    /// The ordinary case: every cold boot produces some of these.
    Watching,
    /// The bar is met and this is the first frame that met it. Escalate, once.
    Wedged { ms: f64, frames: u32 },
    /// Still wedged, already escalated. Say nothing.
    StillWedged,
}

/// The app recovered: a frame rendered after a skip run. Carries what the run
/// cost, because *"it wedged for 14 s and came back"* is a different report from
/// *"it is wedged"* and only one of them is survivable — and a recovery we
/// escalated on must be able to say so.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recovery {
    pub ms: f64,
    pub frames: u32,
    /// Whether this run had already been reported to the user.
    pub was_reported: bool,
}

/// Tracks the current unbroken run of skipped frames.
///
/// Pure and clock-injected: every method takes `now_ms`, so the whole decision
/// is exercised natively below without a DOM, a worker or a real clock.
#[derive(Debug)]
pub struct WedgeTracker {
    threshold_ms: f64,
    min_frames: u32,
    /// Wall-clock ms of the first skip in the current run; `None` between runs.
    first_skip_ms: Option<f64>,
    /// Frames skipped in the current run.
    frames: u32,
    /// Whether the current run has already been escalated.
    reported: bool,
}

impl WedgeTracker {
    #[must_use]
    pub fn new(threshold_ms: f64) -> Self {
        Self {
            threshold_ms,
            min_frames: min_frames_for(threshold_ms),
            first_skip_ms: None,
            frames: 0,
            reported: false,
        }
    }

    /// A frame rendered. Ends any run in progress.
    ///
    /// `reported` is cleared with the run: a **second** wedge in one page life is
    /// a second fact and must be able to reach the user. The anti-nag policy
    /// lives in the shell (one banner, a Dismiss that stays dismissed) rather
    /// than here, so this module never has to model what a person has seen.
    pub fn on_frame_rendered(&mut self, now_ms: f64) -> Option<Recovery> {
        let first = self.first_skip_ms.take()?;
        let recovery = Recovery {
            ms: now_ms - first,
            frames: self.frames,
            was_reported: self.reported,
        };
        self.frames = 0;
        self.reported = false;
        Some(recovery)
    }

    /// A frame was skipped — `try_borrow_mut()` failed.
    pub fn on_frame_skipped(&mut self, now_ms: f64) -> WedgeVerdict {
        let first = *self.first_skip_ms.get_or_insert(now_ms);
        self.frames = self.frames.saturating_add(1);

        if self.reported {
            return WedgeVerdict::StillWedged;
        }
        let ms = now_ms - first;
        if ms >= self.threshold_ms && self.frames >= self.min_frames {
            self.reported = true;
            return WedgeVerdict::Wedged { ms, frames: self.frames };
        }
        WedgeVerdict::Watching
    }
}

// ─── The runtime half: handing the fact to the shell ────────────────────────

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{JsCast, JsValue};

/// Hand a confirmed wedge to the shell's reporter (`__ENTITY_REPORT_WEDGE__` in
/// `index.html`), which owns the durable record and the banner.
///
/// **Absence is not an error.** The hook is defined inside the dead-instance
/// detector's IIFE, which returns early under `__ENTITY_RECOVERY__` — so on the
/// recovery console there is deliberately no hook and nothing to draw, the same
/// exemption the build-slot pin and the WASM-load retry take. A missing hook
/// therefore means *we are somewhere a banner would be wrong*, and the console
/// line below is the whole fallback.
#[cfg(target_arch = "wasm32")]
pub fn report(ms: f64, frames: u32) {
    // The console line happens regardless of the hook, and deliberately does NOT
    // go through `crate::adapters::browser::diagnostics::note`: that sink is the Event Log, a window
    // rendered by `frame()`, which during a wedge is unreadable by construction.
    // A reporter whose only sink is the thing that died is the defect this file
    // exists to close.
    tracing::error!(
        wedge_ms = ms,
        frames,
        "THE APP HAS STOPPED RENDERING — the frame loop is alive and has not been \
         able to render for this long, which means something is holding the app \
         borrow across an await that has not resolved. Nothing you click will \
         respond until it does. Reload is safe; your data is untouched."
    );

    call_shell_hook("__ENTITY_REPORT_WEDGE__", ms, frames);
}

/// Tell the shell the app is rendering again, so a banner that says it has
/// stopped responding stops saying so.
///
/// Called **only** for a run we actually escalated. A wedge that cleared below
/// the bar was never announced and needs no correction, and reporting it anyway
/// would turn every cold boot's deferred apply into a notification.
#[cfg(target_arch = "wasm32")]
pub fn report_recovered(ms: f64, frames: u32) {
    call_shell_hook("__ENTITY_WEDGE_RECOVERED__", ms, frames);
}

#[cfg(target_arch = "wasm32")]
fn call_shell_hook(name: &str, ms: f64, frames: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(hook) = js_sys::Reflect::get(&window, &name.into()) else {
        return;
    };
    let Some(hook) = hook.dyn_ref::<js_sys::Function>() else {
        return;
    };
    let detail = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&detail, &"ms".into(), &JsValue::from_f64(ms));
    let _ = js_sys::Reflect::set(&detail, &"frames".into(), &JsValue::from_f64(f64::from(frames)));
    let _ = hook.call1(&window, &detail);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ordinary case, and the one that must stay silent: the deferred boot
    /// apply skips frames for milliseconds on every single cold boot.
    #[test]
    fn a_short_skip_run_is_not_a_wedge() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        let mut now = 1000.0;
        for _ in 0..30 {
            assert_eq!(t.on_frame_skipped(now), WedgeVerdict::Watching);
            now += 16.0;
        }
        assert_eq!(
            t.on_frame_rendered(now),
            Some(Recovery { ms: 480.0, frames: 30, was_reported: false })
        );
    }

    /// The stated bound's own pathological ceiling — the `SEED_TIMEOUT_MS` seeds,
    /// 5 s — must not reach the bar. This is the assertion that makes the
    /// threshold a claim about a measured producer rather than a round number.
    #[test]
    fn the_boot_paths_pathological_ceiling_does_not_reach_the_bar() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        let start = 1000.0;
        let mut now = start;
        // 5 s of continuous 60 fps skipping — the worst legitimate run there is.
        while now - start < 5_000.0 {
            assert_eq!(
                t.on_frame_skipped(now),
                WedgeVerdict::Watching,
                "a {}ms boot-apply skip run must not be called a wedge",
                now - start
            );
            now += 16.0;
        }
    }

    #[test]
    fn a_sustained_wedge_is_reported_exactly_once() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        let start = 1000.0;
        let mut now = start;
        let mut reports = Vec::new();
        // 30 s at 60 fps — well past the bar, and it must speak once.
        while now - start < 30_000.0 {
            if let WedgeVerdict::Wedged { ms, frames } = t.on_frame_skipped(now) {
                reports.push((ms, frames));
            }
            now += 16.0;
        }
        assert_eq!(reports.len(), 1, "a wedge must escalate once, not every frame");
        let (ms, frames) = reports[0];
        assert!(ms >= WEDGE_MS, "reported at {ms}ms, before the bar");
        assert!(
            frames >= min_frames_for(WEDGE_MS),
            "reported after {frames} frames, below the liveness floor"
        );
    }

    /// The false positive the frame floor exists for: a run interrupted by a
    /// backgrounded tab has the clock of a wedge and the frame count of a hitch.
    /// **Duration alone would call this a 60-second wedge after two frames.**
    #[test]
    fn a_suspend_across_a_skip_run_is_not_a_wedge() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        assert_eq!(t.on_frame_skipped(1000.0), WedgeVerdict::Watching);
        // rAF paused for a minute (tab hidden / window blurred), then one more
        // skipped frame on the way back.
        assert_eq!(
            t.on_frame_skipped(61_000.0),
            WedgeVerdict::Watching,
            "60s of elapsed time with 2 rendered-nothing frames is a suspend, not \
             a wedge — the loop was not running to be wedged"
        );
    }

    /// …and the same profile genuinely wedging afterwards must still be caught.
    /// The suppression above must not be a way to launder a real wedge.
    #[test]
    fn a_real_wedge_after_a_suspend_is_still_reported() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        t.on_frame_skipped(1000.0);
        let mut now = 61_000.0;
        let mut reported = false;
        while now < 61_000.0 + 15_000.0 {
            if matches!(t.on_frame_skipped(now), WedgeVerdict::Wedged { .. }) {
                reported = true;
            }
            now += 16.0;
        }
        assert!(reported, "a 15s 60fps wedge following a suspend must still report");
    }

    /// A second wedge in one page life is a second fact. The shell owns whether
    /// a person is shown it twice; this layer must not decide that by forgetting.
    #[test]
    fn recovery_re_arms_the_reporter() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        let mut now = 1000.0;
        let mut wedges = 0;
        for _ in 0..2 {
            let start = now;
            while now - start < 12_000.0 {
                if matches!(t.on_frame_skipped(now), WedgeVerdict::Wedged { .. }) {
                    wedges += 1;
                }
                now += 16.0;
            }
            let recovery = t.on_frame_rendered(now).expect("the run ended");
            assert!(recovery.was_reported, "that run was escalated and must say so");
            now += 16.0;
        }
        assert_eq!(wedges, 2, "two separate wedges are two reports");
    }

    #[test]
    fn a_rendering_app_reports_no_recovery() {
        let mut t = WedgeTracker::new(WEDGE_MS);
        assert_eq!(t.on_frame_rendered(1000.0), None, "nothing to recover from");
    }

    /// The test affordance must leave both conditions load-bearing — a lowered
    /// threshold that dropped the frame floor to zero would let a gate pass
    /// against a mechanism the product does not have.
    #[test]
    fn the_frame_floor_scales_with_the_threshold_and_never_vanishes() {
        assert_eq!(min_frames_for(WEDGE_MS), 100);
        assert_eq!(min_frames_for(1_000.0), 10);
        assert_eq!(min_frames_for(0.0), 3, "the floor never reaches zero");
        assert_eq!(min_frames_for(50.0), 3);
        // A lowered bar still requires the loop to have run.
        let mut t = WedgeTracker::new(500.0);
        assert_eq!(t.on_frame_skipped(0.0), WedgeVerdict::Watching);
        assert_eq!(
            t.on_frame_skipped(600.0),
            WedgeVerdict::Watching,
            "past the lowered threshold but only 2 frames — the floor still holds"
        );
    }
}
