//! **Census — the shipped shell's boot-failure handling, and the BIOS's own
//! rendering.**
//!
//! `index.html` is the one shipped artifact with no compiler behind it: it is
//! plain JS, it runs before any of our Rust, and the end-to-end suite is the
//! only other thing that executes it — behind `--features e2e` and a Selenium
//! grid, i.e. not in `make test` and not in most sessions. Two defects shipped
//! in it that a single `grep` would have caught, so this is that grep, pinned.
//!
//! # B-20 — the WASM-load auto-retry had never once fired
//!
//! It was registered on `unhandledrejection` **only**. Trunk 0.21.14 emits
//! `const wasm = await init({ module_or_path: '…_bg.wasm' })` — a **top-level
//! await**, whose rejection the HTML spec reports through *report an exception*
//! → the **`error`** event, never `unhandledrejection`. Measured with a fixture
//! and a control (headless Firefox 149): the live shape is `error`=1 /
//! `unhandledrejection`=0; the same rejection without a top-level await is 0 / 1.
//!
//! Dead with it: the manual **Try Again** button (`loading-retry` is unhidden
//! only inside that handler) and, worse, the dead-instance detector — which
//! *does* see the `error`, classifies it `pre-start` and returns, deferring to
//! "the WASM-LOAD auto-retry one block up, which owns that failure and already
//! handles it." **The only handler that saw it deferred to one that could not
//! run.**
//!
//! # B-18 — the recovery console printed `registry pin [object Object]`
//!
//! `name_registry_pin` is `{ peer_id, origin }` and was rendered as
//! `esc(String(pin))`. This is the **BIOS** — the surface whose justification is
//! that it works when the WASM is the broken thing — and the routing card is
//! what a stranded visitor is told to read, so a field reading `[object Object]`
//! there makes the one diagnostic surface look broken exactly when its
//! credibility is the product.
//!
//! # ⚠ What this is and is not
//!
//! **A text census over one file.** It proves the registration exists and the
//! stringify is gone; it cannot prove the handler *works* — that needs a browser
//! and belongs in the e2e suite. It did, and it was owed from here until
//! 2026-10-01: **`a_failed_wasm_load_retries_then_offers_a_way_out`** drives a
//! real load failure (a staged SPA copy with a corrupt `_bg.wasm`) and watches
//! the retry run, so `entity_browser_wasm_retry`, `"WASM load failed"` and
//! `"Auto-retrying"` all have hits now. Falsified by restoring B-20 — the
//! probe goes silent while the dead-instance detector still reports
//! `pre-start`, which is the defect's own signature.
//!
//! This file stays the cheap half and is still worth running first: it fails in
//! milliseconds without a grid, and it catches a rename that the e2e would only
//! catch after standing a browser up.

use std::path::Path;

fn shell() -> String {
    let path = Path::new("index.html");
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("census could not read {}: {e}", path.display()))
}

/// `index.html` with **whole-line `//` comments removed**.
///
/// ⭐ **Earned immediately, by this census failing on its own documentation.**
/// The B-18 assertion is *"`esc(String(pin))` must not appear"*, and the comment
/// written beside the fix to explain the defect quotes that exact string — so
/// the first run went red on a file that was correct, pointing at prose. A text
/// census that cannot tell code from the comment describing it will eventually
/// accuse the explanation of being the bug.
///
/// Only lines whose first non-whitespace is `//` are dropped. Deliberately not a
/// JS comment stripper: `//` occurs inside URL literals, and a naive strip would
/// eat real code on those lines. A trailing comment on a code line therefore
/// still counts — which is the right call anyway, since a commented-out
/// `esc(String(pin))` sitting next to live code is worth a human look.
fn shell_code() -> String {
    shell()
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The one decision path both events must reach. Named rather than matched
/// loosely, so splitting it back into two copies of the rule fails here.
const DECISION: &str = "function onBootFailure(";

#[test]
fn the_wasm_load_retry_is_registered_for_both_failure_events() {
    let src = shell_code();

    assert!(
        src.contains(DECISION),
        "the shared boot-failure decision `{DECISION}` is gone. Two copies of this rule is how \
         the next change fixes the retry for one event and not the other — which is B-20 with \
         the events swapped"
    );

    // ⚠ **`src.contains("window.addEventListener('error'")` IS NOT THE CHECK**,
    // and writing it that way first is the whole reason this comment exists: the
    // dead-instance detector further down registers its own `error` listener, so
    // that assertion is satisfied by a handler with nothing to do with the
    // retry. Falsified by disabling the retry's `error` arm — **it stayed
    // green**, i.e. it would have passed on the pre-fix file that shipped the
    // defect. AP31, in the gate written to catch AP31's cousin.
    //
    // What has to hold is that a listener **for each event reaches the shared
    // decision**. So: slice the file at each registration and look inside that
    // handler's own body, bounded by the next registration.
    for event in ["unhandledrejection", "error"] {
        let marker = format!("window.addEventListener('{event}'");
        let mut reaches_decision = false;
        let mut registrations = 0;
        for (idx, _) in src.match_indices(&marker) {
            registrations += 1;
            let after = &src[idx + marker.len()..];
            // This handler's body ends where the next listener registration
            // begins (or at end of file for the last one).
            let body = match after.find("window.addEventListener(") {
                Some(end) => &after[..end],
                None => after,
            };
            if body.contains("onBootFailure(") {
                reaches_decision = true;
            }
        }
        assert!(
            registrations > 0,
            "no `{marker}` in index.html at all — the retry cannot fire for this event (B-20)"
        );
        assert!(
            reaches_decision,
            "index.html registers {registrations} `{event}` listener(s) and NONE of them reaches \
             `onBootFailure`. The shipped bundle's load failure arrives as an `error` (trunk \
             emits a TOP-LEVEL AWAIT, whose rejection the HTML spec reports via *report an \
             exception*, not as `unhandledrejection`), and an ordinary rejection arrives as \
             `unhandledrejection`. Both must reach the decision: with only the latter wired, the \
             auto-retry, the manual Try Again button and the dead-instance detector's deferral \
             were ALL dead, and nothing reported a failed WASM load to anyone (B-20). \
             NOTE: a bare `contains(\"addEventListener('{event}'\")` passes here even when the \
             retry is unwired, because other handlers use the same event name"
        );
    }

    // The `error` arm MUST stay narrowed to script errors. `error` on `window`
    // is also the resource-load failure event; treating a decorative 404 as a
    // boot failure means a reload loop to MAX_RETRIES on a page that works.
    assert!(
        src.contains("isScriptError"),
        "the `error` arm is no longer narrowed to script errors. Resource-load failures use the \
         same event name, and acting on one would reload the page up to MAX_RETRIES because an \
         image 404'd"
    );
}

#[test]
fn the_recovery_console_does_not_stringify_the_registry_pin_object() {
    let src = shell_code();

    assert!(
        !src.contains("esc(String(pin))"),
        "`esc(String(pin))` is back in index.html. `name_registry_pin` is an OBJECT \
         (`{{ peer_id, origin }}`, the same shape as `session_config::RegistryPin`), so \
         `String(pin)` is the literal text \"[object Object]\" — printed on the BIOS routing \
         card, which is the one field a stranded reader cannot sanity-check against anything \
         else (B-18)"
    );

    // And the repair has to still be there: a pin that renders as nothing is a
    // quieter version of the same bug, so pin the destructure.
    assert!(
        src.contains("pinDoc.peer_id"),
        "the registry-pin render no longer reads `peer_id` off the document object — if the \
         card has stopped showing the pin at all, that is B-18 again with an empty string \
         instead of a stringified object"
    );
}

/// The crash card must not claim a narrower scope than its record has.
///
/// It said *"since this build's shell was loaded"*. The record is
/// `entity_last_trap` in **localStorage**, never cleared on reload, on a new
/// build, or at session end — so an empty one means more than that sentence
/// claimed, and a clean result was being understated. Bundled with B-18: a
/// diagnostic that misstates its own scope cannot be acted on.
#[test]
fn the_crash_card_does_not_understate_its_own_scope() {
    let src = shell_code();
    assert!(
        !src.contains("since this build's shell was loaded"),
        "the crash card is back to claiming its record only covers this build's shell. \
         `entity_last_trap` is localStorage and survives builds, so that understates a clean \
         verdict"
    );
}

/// **B-20's service-worker half — `reg.update()` must not run while the bundle
/// is in flight.**
///
/// # The defect this pins
///
/// `sw.js` calls `skipWaiting()` unconditionally and `clients.claim()` on
/// activate, so any worker this check discovers is adopted **immediately**. Run
/// at `load`, that terminates the old worker *while it is still serving the
/// 9.3 MB bundle through its own `cacheFirst`* — Firefox's *"A ServiceWorker
/// intercepted the request and encountered an unexpected error."* The tell that
/// it is the handler dying rather than the network: `cacheFirst` catches every
/// fetch rejection and returns `offline503()`, a Response, so a plain network
/// failure **cannot** produce that message.
///
/// `load` is not "the bundle arrived" — trunk fetches the wasm from a module
/// with a top-level await, the same fact B-20's other half turned on.
///
/// # What is asserted, and why it is shaped this way
///
/// **Every** `reg.update(` must sit inside a `whenBundleSettled(` callback. Not
/// *"a `whenBundleSettled` exists"* — that is the false-green this very file
/// already paid for once, where `window.addEventListener('error'` was satisfied
/// by an unrelated listener and the assertion would have passed on the file that
/// shipped the defect. **When the thing you are checking is a placement, assert
/// the placement.**
///
/// Both ends of the window are pinned too: a queue drained by only one of them
/// would hang the check forever in the other case, and a timeout fallback would
/// fire in exactly the case the deferral exists to prevent (a slow download
/// still in flight).
#[test]
fn the_service_worker_update_check_waits_for_the_bundle_to_settle() {
    let src = shell_code();

    let updates: Vec<usize> = src.match_indices("reg.update(").map(|(i, _)| i).collect();
    assert_eq!(
        updates.len(),
        1,
        "expected exactly ONE `reg.update(` in index.html, found {}. More than one means two \
         expressions of when it is safe to adopt a worker, which is how the next change fixes \
         the window for one of them; zero means the proactive check was removed rather than \
         deferred, and this census no longer describes the file",
        updates.len()
    );

    // The deferral's body. Sliced, so the assertion is about THIS call site.
    let gate = "whenBundleSettled(function() {";
    let gate_at = src.find(gate).unwrap_or_else(|| {
        panic!(
            "census cannot find `{gate}` in index.html. If the deferral was renamed, re-point \
             this census; if it was REMOVED, B-20's service-worker half has regressed and the \
             old worker is being terminated mid-bundle again"
        )
    });
    let body_start = gate_at + gate.len();
    let body_end = src[body_start..]
        .find("});")
        .map(|o| body_start + o)
        .expect("census cannot find the end of the whenBundleSettled callback — refusing to \
                 assert over the rest of the file");
    assert!(
        updates[0] > body_start && updates[0] < body_end,
        "`reg.update(` at byte {} is OUTSIDE the `whenBundleSettled` callback ({body_start}..\
         {body_end}). That is the B-20 defect exactly: a worker found before the bundle has \
         arrived is adopted immediately (`skipWaiting` + `clients.claim`) and kills the old \
         worker mid-fetch.",
        updates[0]
    );

    // BOTH ends of the window drain the queue. One alone strands the other case.
    for signal in ["TrunkApplicationStarted", "EntityBootSettled"] {
        assert!(
            src.contains(&format!("addEventListener('{signal}', markBundleSettled)")),
            "`{signal}` must drain the bundle-settled queue. Missing it means the deferred \
             update check never runs in that case: without TrunkApplicationStarted a healthy \
             boot never checks for a new worker; without EntityBootSettled a browser sitting on \
             a BROKEN build never does — and that is the case where a fixed deploy most needs to \
             reach it."
        );
    }

    // And the failure path must actually raise its signal. A listener with no
    // dispatcher is the same dead-handler shape B-20 was in the first place.
    assert!(
        src.contains("new Event('EntityBootSettled')"),
        "nothing dispatches `EntityBootSettled`, so the listener above is dead and a browser \
         stuck on a broken bundle never re-checks for a worker. A listener with no dispatcher is \
         B-20's own shape: the handler that would have helped could not run."
    );

    // No timeout fallback. Stated as a rule because it is the obvious
    // belt-and-braces addition and it is wrong: it fires precisely when a slow
    // 9.3 MB download is still in flight.
    let window_src = &src[gate_at.saturating_sub(2_000)..body_end];
    assert!(
        !window_src.contains("setTimeout") || !window_src.contains("reg.update"),
        "a timeout fallback around the deferred update check reintroduces the defect: it fires \
         in exactly the case the deferral exists for — a slow bundle still downloading through \
         the old worker. If neither signal arrives, the page is stuck mid-download and a \
         changeover is the last thing it needs."
    );
}

// ─── B-16: the wedge reporter ───────────────────────────────────────────────

/// **The shell half of the wedge reporter, and the contract it has with Rust.**
///
/// B-16, field-reported 2026-09-22: a tab where every input was dead, scrolling
/// still worked, and **no detector fired**. The mechanism is a `spawn_local`'d
/// task holding the `EntityApp` borrow across an await that never resolves, so
/// the rAF loop takes its `Err` arm for ever — `FRAME SKIP`, thousands of times,
/// into a log with no counter, no threshold and no durable record.
///
/// The fix spans two artifacts with **no compiler between them**: `frame_wedge`
/// counts and decides, then calls a hook by *name* on `window` that `index.html`
/// defines. That is the same unchecked seam `boot_diagnostics.rs` has with the
/// recovery console — which `AGENTS.md` says to *"grep both together"* — so this
/// greps both together. A renamed hook on either side is a reporter that reports
/// nothing, and nothing else in the build would say so.
#[test]
fn the_wedge_reporter_is_wired_across_the_rust_shell_seam() {
    let src = shell_code();
    let rust = std::fs::read_to_string("src/adapters/browser/frame_wedge.rs")
        .unwrap_or_else(|e| panic!("census could not read src/adapters/browser/frame_wedge.rs: {e}"));

    for hook in ["__ENTITY_REPORT_WEDGE__", "__ENTITY_WEDGE_RECOVERED__"] {
        assert!(
            src.contains(hook),
            "`{hook}` is not defined in index.html. The Rust side calls it by name through \
             `Reflect::get`, which fails silently — so a wedge would be counted, decided, and \
             reported to nobody (B-16)"
        );
        assert!(
            rust.contains(hook),
            "`src/adapters/browser/frame_wedge.rs` no longer names `{hook}`, so the shell's reporter has no \
             caller. index.html still defines it, which is the shape that reads as wired"
        );
    }

    // ⚠ Not `src.contains("__ENTITY_REPORT_WEDGE__")` — that is satisfied by the
    // Rust-side name check above plus a stub. What has to hold is that the
    // hook's OWN BODY reaches both of the two things it exists to do, so slice
    // the file at the definition and look inside it. Same rule, same reason, as
    // the `error`-listener check at the top of this file: when a name can be
    // satisfied by something else, assert the wiring.
    let marker = "window.__ENTITY_REPORT_WEDGE__ = function";
    let at = src
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is gone — the wedge reporter is not a hook any more"));
    let body = &src[at..];
    let body = match body.find("window.__ENTITY_WEDGE_RECOVERED__") {
        Some(end) => &body[..end],
        None => body,
    };

    assert!(
        body.contains("setItem(LAST_WEDGE_KEY") || body.contains("setItem(\"entity_last_wedge\""),
        "the wedge reporter no longer writes a DURABLE record. Without it the only trace of a \
         wedge is a console line in a tab the person has already closed — which is precisely \
         why B-16 was reported three times and diagnosed none of them"
    );
    assert!(
        body.contains("showWedgeBanner("),
        "the wedge reporter no longer draws anything. A record nobody is told about is the \
         watchdog's failure mode, not a fix for it: that detector logged every freeze to the \
         Event Log, a window rendered by `frame()` — unreadable during the event it reports"
    );
}

/// **A wedge is not a crash, and the two records must not merge (AP40).**
///
/// The crash card's *"no crash recorded on this profile"* is a strong, measured
/// negative — it is what ruled out the entire WASM-trap class for B-16 and left
/// the wedge class as the only candidate. Writing a wedge into `entity_last_trap`
/// would destroy that: the next investigation would find a "crash" record with
/// no trap and no stack, and the one honest instrument in the area would start
/// lying about which failure happened.
#[test]
fn the_wedge_record_is_separate_from_the_crash_record() {
    let src = shell_code();

    // ⚠ **`src.contains("entity_last_wedge")` IS NOT THE CHECK, and the first
    // version of this test was exactly that plus the body slice below — it was
    // falsified by re-pointing `LAST_WEDGE_KEY` at `'entity_last_trap'` and
    // **stayed green**.** Twice over: the string `entity_last_wedge` still
    // occurred (the BIOS card reads it), and the body writes
    // `setItem(LAST_WEDGE_KEY, …)`, so the substituted literal was in the
    // *declaration* — outside the slice. **The decision is which key the name is
    // bound to, so that is what has to be asserted.** AP31 again, in the file
    // whose opening comment is about AP31.
    assert!(
        src.contains("var LAST_WEDGE_KEY = 'entity_last_wedge'"),
        "`LAST_WEDGE_KEY` is no longer bound to `entity_last_wedge`. If it points at the crash \
         record the wedge reporter writes a crash that never happened — and the crash card's \
         clean verdict, the measurement that ruled out the whole trap class for B-16, stops \
         being evidence of anything"
    );

    // And the body must not reach the trap key by a literal either.
    let at = src
        .find("window.__ENTITY_REPORT_WEDGE__ = function")
        .expect("the wedge reporter is gone");
    let body = &src[at..];
    let body = match body.find("window.__ENTITY_WEDGE_RECOVERED__") {
        Some(end) => &body[..end],
        None => body,
    };
    assert!(
        !body.contains("entity_last_trap") && !body.contains("LAST_TRAP_KEY"),
        "the wedge reporter writes into the CRASH record. A wedge has no trap and no stack, so \
         the crash card would render a crash that never happened — and its clean verdict, the \
         measurement that ruled out the trap class for B-16, would stop being trustworthy"
    );

    // Two banners, two ids. One id means the wedge banner is suppressed by the
    // crash banner's never-stack guard and never appears at all.
    //
    // ⚠ Pinned on the ASSIGNMENT, not on the string. `src.contains("'entity-wedged'")`
    // was the first spelling and it **stayed green** when the id was changed to
    // `entity-dead-instance`, because the recovery hook also looks the element
    // up by that name — a reader of the id satisfied a check about the writer of
    // it. Third time in this file: when a name occurs more than once, assert the
    // one occurrence that decides.
    assert!(
        src.contains("bar.id = 'entity-wedged'"),
        "the wedge banner no longer takes its own element id. Sharing `entity-dead-instance` \
         means the crash banner's never-stack guard silently swallows every wedge report — and \
         the two banners carry different claims and license different actions"
    );
}

/// The BIOS must render the wedge record, with the same three outcomes the crash
/// card has — *no record* and *could not read it* license opposite conclusions
/// and a tidy version merges them.
#[test]
fn the_recovery_console_renders_the_wedge_record_with_all_three_outcomes() {
    let src = shell_code();

    let at = src.find("$(\"lastwedge\")").unwrap_or_else(|| {
        panic!(
            "the recovery console does not read the wedge record. The record exists and only a \
             devtools console can see it — which is the founding argument of this whole console, \
             one screen over: a stuck person on a phone cannot open devtools"
        )
    });
    let body = &src[at..];
    let body = &body[..body.len().min(4_000)];

    assert!(
        body.contains("getItem(\"entity_last_wedge\")"),
        "the wedge card does not read `entity_last_wedge`"
    );
    for (needle, outcome) in [
        ("setErr(", "a record that could not be read, and storage that could not be read"),
        ("setEmpty(", "no record at all — a finding, and the strongest one this card has"),
        ("card(", "a record, rendered"),
    ] {
        assert!(
            body.contains(needle),
            "the wedge card has lost the `{needle}` outcome ({outcome}). Three outcomes, kept \
             apart: \"nothing has wedged here\" is a finding and \"we could not tell\" is not, \
             and they license opposite things"
        );
    }

    // The scope lesson the crash card above was corrected for, applied here
    // before it can be got wrong: `entity_last_wedge` is localStorage and
    // survives builds, so a session-scoped claim would understate a clean
    // verdict — the sneaky direction, because nobody reports a diagnostic that
    // is too pessimistic.
    assert!(
        body.contains("across builds"),
        "the wedge card's empty state no longer states its real scope. The record is \
         localStorage and is never cleared, so an empty one is a negative across builds — \
         claiming less than that understates a clean result, which is the direction nobody \
         reports (see `the_crash_card_does_not_understate_its_own_scope`)"
    );
}
