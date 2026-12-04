//! Consumer-side validation of the inspectability substrate work
//! that landed in `entity-core-rust` — commits 8bb3c63
//! (A4+A5), fd68143 (B1), e75f572 (R2), 52f204e (A1), aec6ccb (A2),
//! 8e490f6 (B2), e089380 (A3), 1e4ecdf (review pass).
//!
//! **Purpose.** Prove the substrate-level changes behave correctly
//! when exercised through Dom's consumer SDK surface. Not a re-test
//! of Core Rust's own per-commit tests; this validates the *consumer
//! pipeline* — that what the substrate enforces is observable from
//! our SDK-facing surface.
//!
//! Pattern mirrors `tests/sdk_consumer_validation.rs`.
//!
//! **Coverage today (SDK-surface checks):**
//! - **B2 (withdrawn 2026-11-22)** — the operator-class refusal is gone;
//!   a grant that covers a path subscribes to it, the three formerly
//!   sensitive families and the whole tree included.
//! - **R2** — execute against a dispatcher path with no registered
//!   handler returns the 404 sync response per INBOX §3.6 option (A);
//!   no silent-drop class.
//!
//! **B1 + Chain Trace pipeline (cache observation of substrate-
//! written markers)** is validated in-binary at
//! `src/shell/chain_trace_cache.rs` — integration tests can't reach our
//! crate's modules because we ship a binary, not a library. See the
//! tests there for the end-to-end marker → cache → window snapshot
//! check.
//!
//! **Not covered here** (waits on SDK boundary work):
//! - A1 dispatch event consumption (no SDK pass-through yet).
//! - A2 subscription emit/deliver hook consumption.
//! - A3 wire hook consumption.

use entity_ecf::{text, to_ecf};
use entity_entity::Entity;
use entity_handler::ExecuteOptions;
use entity_sdk::{PeerContext, PeerContextBuilder};

fn make_ctx() -> PeerContext {
    PeerContextBuilder::new()
        .generate_keypair()
        .build()
        .expect("PeerContext build should succeed")
}

// =====================================================================
// B2 — WITHDRAWN: a grant that covers a path subscribes to it
// =====================================================================

/// B2 refused a wildcard subscribe to `system/{capability,runtime,
/// continuation}/` unless the caller was "operator-class". Arch
/// withdrew that rule (`ROUTING-2026-11-22-b-entity-browser-rust-A-169-
/// IS-FOLDED-A-GRANT-IS-READ-ONE-WAY-IT-WAS-NEVER-A-HOLE-AND-RUST-TAKES-
/// THE-GATE-OUT-BEFORE-THE-TAG`) and core-rust removed it (`b114f22`):
/// a subscription is authorized by its grant alone, and a grant that is
/// too wide is narrowed by an exclude in the grant. The default
/// PeerContextBuilder scope is the owner's `*`, so all three families
/// MUST subscribe — the property our Entity Tree, Storage, Chain Trace
/// and share-status watches stand on (`B-186`).
async fn assert_covering_grant_subscribes(pattern: &str) {
    let ctx = make_ctx();
    let result = ctx.subscribe(pattern, |_event| {}).await;
    assert!(
        result.is_ok(),
        "the owner's `*` grant covers {pattern}; a covering grant \
         subscribes (operator-class is withdrawn). Got: {:?}",
        result.err(),
    );
}

#[tokio::test(flavor = "current_thread")]
async fn b2_covering_grant_subscribes_to_capability_prefix() {
    assert_covering_grant_subscribes("system/capability/grants/*").await;
}

#[tokio::test(flavor = "current_thread")]
async fn b2_covering_grant_subscribes_to_runtime_prefix() {
    assert_covering_grant_subscribes("system/runtime/chain-errors/*").await;
}

#[tokio::test(flavor = "current_thread")]
async fn b2_covering_grant_subscribes_to_continuation_prefix() {
    assert_covering_grant_subscribes("system/continuation/*").await;
}

#[tokio::test(flavor = "current_thread")]
async fn b2_covering_grant_subscribes_to_the_whole_tree() {
    assert_covering_grant_subscribes("*").await;
}

#[tokio::test(flavor = "current_thread")]
async fn b2_subscribe_to_app_prefix_is_permitted() {
    // App-tier subscribes work, as they always did.
    let ctx = make_ctx();
    let result = ctx
        .subscribe("app/entity-browser/event-log/*", |_event| {})
        .await;
    assert!(
        result.is_ok(),
        "non-sensitive prefix subscription should succeed; got err={:?}",
        result.err(),
    );
}

// =====================================================================
// R2 — dispatcher 404 on handler-not-found (INBOX §3.6 option A)
// =====================================================================

/// Execute to a path with no handler ever registered.
///
/// **Substrate-correct contract** (per Core Rust's Ask (d) follow-up):
/// the SDK's `execute()` returns `Ok(HandlerResult { status: 404,
/// code: Some("handler_not_found"), .. })` — substrate-level 404
/// reaches the consumer with both status and code preserved. The
/// caller decides whether to treat it as an error; the dispatcher's
/// job is to surface it, not coerce it into `Err(_)`.
///
/// What R2 actually ruled out is **silent drop** (option C of §3.6):
/// the caller must see a sync response, never nothing. This test
/// asserts that. It also asserts the substrate `code: "handler_not_found"`
/// reaches the consumer — the Ask (d) fix verified.
#[tokio::test(flavor = "current_thread")]
async fn r2_execute_to_missing_handler_returns_sync_404_with_code() {
    let ctx = make_ctx();
    let target = "definitely/no/handler/here";
    let params = Entity::new("system/protocol/request", to_ecf(&text("ignored"))).unwrap();
    let result = ctx
        .execute(target, "any-op", params, ExecuteOptions::default())
        .await
        .expect("R2 forbids silent drop — execute must return a sync response");

    assert_eq!(
        result.status, 404,
        "expected 404 sync response per INBOX §3.6 option (A); status was: {}",
        result.status,
    );

    // Ask (d) — substrate code must reach the consumer through the
    // SDK error envelope, not be stringified away.
    let decoded = entity_handler::decode_error_entity(&result.result);
    let (code, message) = decoded.expect(
        "404 response body must be a `system/protocol/error` entity \
         decodable by entity_handler::decode_error_entity",
    );
    assert_eq!(
        code.as_deref(),
        Some("handler_not_found"),
        "substrate `code` field must reach the consumer; got: {code:?}",
    );
    assert!(
        message
            .as_deref()
            .map(|m| m.contains("definitely/no/handler/here") || m.contains("no handler"))
            .unwrap_or(false),
        "error message should identify the missing path; got: {message:?}",
    );
}
