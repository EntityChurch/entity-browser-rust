//! **Census — a warm boot actually APPLIES the deployment's posture, and does
//! it before reporting what was withheld.**
//!
//! # What this protects, and why a unit test could not
//!
//! `BACKLOG.md` **B-21**, a production defect on `entitychurchfoundation.org`:
//! the domain declared `site_mode.show_toggle: false` and **no publish could
//! ever reach a profile that had loaded the page once.** Posture was adopted
//! only on a first contact, so a visitor who had never opened Settings held the
//! deployer's own build defaults, protected from the deployer.
//!
//! The rule is now `DESIGN-RESILIENCE…` §4.2's — *refresh every publisher-owned
//! field that is not marked overridden, on every boot* — expressed once, in
//! `DeploymentConfig::apply_posture_to`, and gated per field on
//! `session_config::PostureOverrides`.
//!
//! **That function is unit-tested in full** (`an_override_protects_only_its_own_field`,
//! `the_live_defect_a_deployer_can_now_correct_show_toggle_on_a_returning_profile`,
//! `a_pre_provenance_profile_has_no_overrides_so_posture_refreshes`). What those
//! tests cannot see is whether the **boot path still calls it.** Delete the one
//! line in `boot_phase2` and every one of them stays green while the shipped
//! product goes back to the defect: the fix becomes a function nobody invokes —
//! AP22, the security half nobody can reach. `boot_phase2` is `async` and
//! wasm-only, so there is no native test that can drive it.
//!
//! This is the enforcement point, per `AGENTS.md`'s standing fallback: *if you
//! cannot make it structural, make the census fail, and then falsify the
//! census.*
//!
//! # What it asserts
//!
//! Inside `EntityApp::boot_phase2`'s body:
//!
//! 1. `apply_posture_to(` appears **exactly once** — anti-vacuity. A count of
//!    zero is the regression; a count above one is two writers of one value,
//!    which is the C15 drift shape and wants a human.
//! 2. It appears **before** `posture_not_adopted(`. That order is what makes the
//!    report mean *"the user set this"* rather than *"you have visited before"*:
//!    reporting first would name every declared field, including the ones about
//!    to be adopted one line later, and a warning on a boot where everything
//!    worked is how an operator learns to ignore a log.
//!
//! # ⚠ The limit, stated rather than implied
//!
//! **This is a TEXT census over one function body** — statement order in source,
//! not execution order. Inside a single linear `async fn` those coincide, which
//! is why it is scoped to `boot_phase2` and **refuses to run** if it cannot find
//! the boundaries. It cannot see the call moved into a helper that `boot_phase2`
//! invokes (the text leaves scope and this goes quiet), nor one detached into a
//! `spawn_local`. Same hole, same reasoning and same mitigation as
//! `tests/boot_ordering_census.rs`: the pinned count means a call that leaves
//! this body has to change a number here, which puts a human on it.

use std::path::Path;

/// The one expression of §4.2's rule. Exactly one call site: it is a boot step.
const APPLY: &str = "apply_posture_to(";

/// The report of what the rule withheld. Must come after the apply.
const REPORT: &str = "posture_not_adopted(";

const EXPECT_APPLIES: usize = 1;
const EXPECT_REPORTS: usize = 1;

fn boot_phase2_body(src: &str) -> &str {
    let start = src.find("pub async fn boot_phase2(").expect(
        "census cannot find `pub async fn boot_phase2(` in src/shell/app/boot.rs — it was renamed or \
         moved, and this census is switched off until it is re-pointed. A census that cannot \
         find its subject must FAIL, never pass quietly",
    );
    // The body ends at its OWN closing brace (rustfmt: a method's `}` alone at the
    // impl's indent). ⛔ It used to end at the first private `fn` anywhere after
    // the start, which in `app/boot.rs` — where `boot_phase2` is the last method —
    // is nowhere, and in the old `app.rs` was only right by the order of its
    // neighbours (2026-11-23, P6).
    let rest = &src[start..];
    let end = rest.find("\n    }\n").map(|i| i + "\n    }".len()).expect(
        "census cannot find the end of `boot_phase2`'s body — refusing to assert over the \
         rest of the file, which would make this check mean something other than what its \
         name says",
    );
    &rest[..end]
}

/// The window is the method: what follows it, `pub` or not, is outside.
#[test]
fn the_body_window_ends_at_its_own_closing_brace() {
    let src = "    pub async fn boot_phase2(p) {\n        x.apply_posture_to(a);\n    }\n\n    \
               pub async fn next() {\n        posture_not_adopted(b);\n    }\n\n    fn later() {}\n";
    let body = boot_phase2_body(src);
    assert!(body.contains(APPLY), "the body holds its own apply");
    assert!(!body.contains(REPORT), "the next function's report leaked into the window: {body:?}");
}

#[test]
fn a_warm_boot_applies_the_deployments_posture_before_reporting_what_it_withheld() {
    let path = Path::new("src/shell/app/boot.rs");
    let src = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("census could not read {}: {e}", path.display()));
    let body = boot_phase2_body(&src);

    let applies: Vec<usize> = body.match_indices(APPLY).map(|(i, _)| i).collect();
    let reports: Vec<usize> = body.match_indices(REPORT).map(|(i, _)| i).collect();

    // Anti-vacuity first. With an empty list the ordering assertion below is
    // trivially true, and this census would pass forever on a boot path that no
    // longer refreshes posture at all — which is exactly B-21.
    assert_eq!(
        applies.len(),
        EXPECT_APPLIES,
        "expected exactly {EXPECT_APPLIES} `{APPLY}` call site(s) in `boot_phase2`, found {}. \
         ZERO means the deployment's posture is never refreshed on a warm boot and B-21 is \
         back: a deployer cannot correct `site_mode` on any profile that has loaded the page. \
         MORE than one means two writers of one value (C15) — say which wins.",
        applies.len()
    );
    assert_eq!(
        reports.len(),
        EXPECT_REPORTS,
        "expected exactly {EXPECT_REPORTS} `{REPORT}` call site(s) in `boot_phase2`, found {}. \
         The report is the only line that tells a deployer their declaration was read and not \
         adopted; losing it recreates the silence that made B-21 cost a session to diagnose.",
        reports.len()
    );

    assert!(
        applies[0] < reports[0],
        "ORDERING VIOLATED — `{REPORT}` at byte {} of `boot_phase2`'s body runs BEFORE \
         `{APPLY}` at {}. The report compares DECLARED against EFFECTIVE, so running it first \
         names every field the document declares, including the ones adopted immediately \
         after. That turns a precise \"the user set this field\" into a warning on a healthy \
         boot, which is how an operator learns to ignore the log.",
        reports[0],
        applies[0]
    );
}
