//! **Census — the supersession records are installed before anything reads a
//! stored peer back.**
//!
//! # What this protects, and what it cost to learn
//!
//! `AUDIT-2026-10-01-a` / `BACKLOG.md` **B-22**, a production defect on
//! `entitychurchfoundation.org`: a returning profile's site location kept a
//! **retired** publisher forever, so every fetch 404'd, and six diagnostic
//! surfaces reported health while it happened.
//!
//! The cause was ordering, and `boot_load` already states the contract in its
//! own comment (`app.rs`, *"Retired publishers, loaded BEFORE anything hydrates
//! persisted navigation state. Ordering is the whole contract"*). It was being
//! honored for the reader the comment was written against (`hydrate_durable`)
//! and silently violated by a **third** reader the comment did not know about —
//! `ContentSiteModel::initialize`, run synchronously by `SiteOverlay::new`
//! several hundred lines earlier, whose sync read ANSWERS on the Direct arm and
//! therefore decoded the stored peer against an empty map.
//!
//! `ContentSiteModel::hydration_job` now re-resolves the peer on that path
//! ([`window::Hydration::Repointed`]), which closes it — **and that repair is
//! itself ordering-dependent**: it resolves against the same thread-local map,
//! so it is only a repair if the records are in by the time it runs. Nothing in
//! the type system says so. **This is the enforcement point for that**, per
//! `AGENTS.md`'s standing fallback: *if you cannot make it structural, make the
//! census fail, and then falsify the census.*
//!
//! # What it asserts
//!
//! Inside `EntityApp::boot_load`'s body, `peer_supersession::load` appears
//! before every `hydrate_durable` call — and the counts of both are pinned, so
//! adding a reader forces a decision here rather than inheriting the ordering by
//! luck.
//!
//! # ⚠ The limit, stated rather than implied
//!
//! **This is a TEXT census over one function body, so it checks statement order
//! in source, not execution order.** Inside a single linear `async fn` body
//! those coincide, which is why the assertion is scoped to `boot_load` and
//! refuses to run if it cannot find the boundaries. It therefore cannot see:
//!
//! * a reader moved into a **helper** that `boot_load` calls (the text moves out
//!   of scope and this census goes quiet — the failure mode to know about);
//! * a reader in `boot_phase2`, which is a separate spawned future;
//! * a `spawn_local` inside the body, which detaches from the statement order.
//!
//! The first of those is the real hole. It is left open deliberately rather than
//! chased with a call-graph walk a text census cannot honestly do — and it is
//! the reason the **count** assertions exist: a reader that leaves this body has
//! to change a number here, which puts a human on it.
//!
//! Runs in `make test` (it reads `src/shell/app/boot.rs` as text), the same instrument and
//! for the same reason as `tests/window_hydration_census.rs` and
//! `tests/e2e_phase2_barrier_census.rs`.

use std::path::Path;

/// Installs the records. Exactly one call site is expected: it is a boot step,
/// not a utility. Keyed on the module and the function, not the `crate::` path:
/// plan §3b Q4 respelled it `crate::adapters::peer_supersession::load(`, and the
/// census went red on the spelling, not the order (2026-11-23).
const INSTALL: &str = "peer_supersession::load(";

/// Every corrective read of a surface's persisted state in this body. Each one
/// resolves a stored peer through the live map, so each one must come after
/// [`INSTALL`].
const READERS: &str = "hydrate_durable(";

/// Pinned counts. **A change here is the point** — it means a reader or an
/// install moved, and whoever moved it has to say the ordering still holds.
const EXPECT_INSTALLS: usize = 1;
const EXPECT_READERS: usize = 1;

fn boot_load_body(src: &str) -> &str {
    let start = src
        .find("async fn boot_load(")
        .expect("census cannot find `async fn boot_load(` in src/shell/app/boot.rs — it was renamed or \
                 moved, and this census is switched off until it is re-pointed. A census that \
                 cannot find its subject must FAIL, never pass quietly");
    // The body ends at its OWN closing brace: rustfmt puts a method's `}` alone
    // at the impl's indent. ⛔ It used to end at the first private `fn` found
    // anywhere after the start, so when P6 moved the next function out
    // (2026-11-23) the "body" silently grew to `boot_document_read` and all of
    // `boot_phase2`, and stayed green because the pinned counts did not change.
    let rest = &src[start..];
    let end = method_end(rest).expect(
        "census cannot find the end of `boot_load`'s body — refusing to assert over \
         the rest of the file, which would make this check mean something other than \
         what its name says",
    );
    &rest[..end]
}

/// Where the method starting at `rest[0]` ends: its closing `}` at four spaces.
fn method_end(rest: &str) -> Option<usize> {
    rest.find("\n    }\n").map(|i| i + "\n    }".len())
}

/// The window is the method, not the file: a following `pub async fn` (which the
/// old end-search did not recognise) and a later private `fn` are both outside it.
#[test]
fn the_body_window_ends_at_its_own_closing_brace() {
    let src = "    async fn boot_load(x) {\n        crate::peer_supersession::load(a);\n    }\n\n    \
               pub async fn next() {\n        hydrate_durable(b);\n    }\n\n    fn later() {}\n";
    let body = boot_load_body(src);
    assert!(body.contains(INSTALL), "the body holds its own install");
    assert!(!body.contains(READERS), "the next function's reader leaked into the window: {body:?}");
    assert!(!body.contains("fn next"), "the window reached the next function");
}

#[test]
fn the_supersession_records_are_installed_before_any_persisted_peer_is_read_back() {
    let path = Path::new("src/shell/app/boot.rs");
    let src = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("census could not read {}: {e}", path.display()));
    let body = boot_load_body(&src);

    let installs: Vec<usize> = body.match_indices(INSTALL).map(|(i, _)| i).collect();
    let readers: Vec<usize> = body.match_indices(READERS).map(|(i, _)| i).collect();

    // Anti-vacuity first, and it is not a formality: if either list is empty the
    // ordering assertion below is trivially true, and this census would pass
    // forever on a boot path that no longer installs the records at all.
    assert_eq!(
        installs.len(),
        EXPECT_INSTALLS,
        "expected exactly {EXPECT_INSTALLS} `{INSTALL}` call site(s) in `boot_load`, found {}. \
         If the install MOVED, this census is no longer checking anything — re-point it. If one \
         was REMOVED, `ContentSiteModel::hydration_job`'s re-point resolves against an empty map \
         and B-22 is back (AUDIT-2026-10-01-a)",
        installs.len()
    );
    assert_eq!(
        readers.len(),
        EXPECT_READERS,
        "expected exactly {EXPECT_READERS} `{READERS}` call site(s) in `boot_load`, found {}. \
         A new corrective read is fine — move this number and confirm it sits AFTER the \
         supersession install. A read that went missing is not fine: it is the only thing that \
         re-points a stored location on the shipped Direct arm",
        readers.len()
    );

    let install = installs[0];
    for reader in readers {
        assert!(
            install < reader,
            "ORDERING VIOLATED — a persisted peer is read back at byte {reader} of \
             `boot_load`'s body, BEFORE `peer_supersession::load` at {install}. That read \
             resolves the stored peer against an EMPTY supersession map, so a profile holding a \
             retired publisher keeps it for the life of the session and every site fetch 404s. \
             This is B-22 / AUDIT-2026-10-01-a, and the boot path's own comment states the \
             contract this breaks: \"Retired publishers, loaded BEFORE anything hydrates \
             persisted navigation state. Ordering is the whole contract.\""
        );
    }
}

/// Falsifier for the census itself — the half that makes the test above worth
/// having rather than worth trusting.
///
/// Two ways this instrument could be broken while staying green, both checked on
/// a synthetic body rather than by editing `app.rs`: scoping that silently
/// widens (so an unrelated later statement satisfies the ordering), and a
/// subject it cannot find.
#[test]
fn the_census_fails_on_a_body_with_the_order_reversed() {
    const REVERSED: &str = r#"
impl X {
    async fn boot_load(&mut self) {
        let outcome = overlay.hydrate_durable(&self.peer_manager).await;
        crate::peer_supersession::load(&self.peer_manager, &pid).await;
    }
    fn apply_window_surface(&mut self) {}
}
"#;
    let body = boot_load_body(REVERSED);
    let install = body.find(INSTALL).expect("fixture has the install");
    let reader = body.find(READERS).expect("fixture has the reader");
    assert!(
        reader < install,
        "the fixture is supposed to be in the BROKEN order; if this fires, the fixture stopped \
         expressing the thing the census is meant to catch"
    );

    // And the scoping must not reach past the function body: a correctly-ordered
    // install in a LATER function must not rescue a reversed body.
    const REVERSED_WITH_LATE_INSTALL: &str = r#"
impl X {
    async fn boot_load(&mut self) {
        let outcome = overlay.hydrate_durable(&self.peer_manager).await;
    }
    fn later(&mut self) {
        crate::peer_supersession::load(&self.peer_manager, &pid).await;
    }
}
"#;
    let scoped = boot_load_body(REVERSED_WITH_LATE_INSTALL);
    assert!(
        !scoped.contains(INSTALL),
        "SCOPING IS TOO WIDE — the census read past `boot_load`'s body and found an install in \
         another function. With that scoping a reversed body passes as long as SOMETHING later \
         in the file installs the records, which is exactly the false green this census exists \
         to not produce"
    );
    assert!(scoped.contains(READERS), "the scoping went too narrow and lost the reader");
}
