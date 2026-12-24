//! **Foreign-namespace writes — the app's most important write, and the
//! ceiling that briefly forbade it.**
//!
//! This browser holds other peers' subtrees in ITS OWN store at their natural
//! universal paths (V7 §1.4 Category A):
//!
//! - a **cached foreign content site** at `/{them}/sites/{S}/…`
//!   (`src/domain/content_site/paths.rs`, written by `src/domain/content_site/discovery.rs`'s
//!   `warm_peer_sites` and by the resolver's cache-on-read),
//! - a **held chat message** at `/{them}/app/chat/{conv}/messages/…` (the conversation
//!   kind's pass, `entity_sdk_chat::current::keep_pass`, a dispatched `put` at the
//!   author's path; until 12-10 (f) the Chat window's follow and poll wrote it).
//!
//! Browsing somebody else's site and receiving somebody else's chat messages
//! *are the product*, so a regression that denies these writes is a total
//! functional failure — and until this file there was no NATIVE test of it at
//! all. The coverage lived only in the Selenium-gated `e2e` suite (Phase 21b /
//! Phase 27 in `tests/e2e_worker.rs`), which is off by default and therefore
//! silent on a `make check`.
//!
//! ## Why this file exists (entity-core-rust `db21e24`, 2026-08-23)
//!
//! core-rust `7c21d04` (2026-08-18) gave the in-process sub-dispatch path a
//! §5.2 capability ceiling where it had previously run no capability check at
//! all. That ceiling began reading the `resources` field of the §6.9 default
//! per-handler self-grant, which was encoded as a bare `*` — and bare `*`
//! canonicalizes to `/{local}/*`, i.e. OWN NAMESPACE ONLY. For five days a
//! handler-dispatched write into `/{them}/…` returned 403. `db21e24` re-encoded
//! that default in the R-5 cross-namespace form `/*/*`
//! (`entity_capability::default_handler_self_grant`).
//!
//! ## ⚠ THE DEFAULT THIS FILE IS NAMED AFTER NO LONGER EXISTS (2026-10-14)
//!
//! Re-pointed at core-rust `a4d4c2c`, where **revision 14's S-15 deleted the
//! default self-grant outright** — *"every handler, the peer's built-ins
//! included, receives exactly the scope it declares; a handler that declares
//! none is the landed pure-functional handler, and its serve bound admits
//! nothing. **A grant no one asked for is fail-open.**"* So:
//!
//! - `default_handler_self_grant` is renamed **`unrestricted_handler_scope`**.
//!   Same bytes (`/*/*`, `peers` **absent**, which is not `*`), but it is now an
//!   **explicit opt-in with two sanctioned callers** rather than what a handler
//!   gets for declaring nothing — and the kernel's own doc names this file's
//!   shape as caller 2, *"a test fixture that wants the serve bound out of the
//!   way, so a row measures the principal half of §6.8 row 1 rather than the
//!   ceiling."*
//! - ⇒ **the sentence below about "the default the builder seeds" is history,
//!   not current behaviour**, and is kept because the 2026-08-18 → 08-23 defect
//!   it records is why these rows exist. What the last test measures is
//!   unchanged: the two *encodings* still behave exactly as asserted under a
//!   Handler ceiling. What changed is that nothing is seeded with either.
//! - **The app was not hit by this one either, and for a stronger reason than
//!   before:** it registers no handler of its own in this crate (its one
//!   handler is upstream `entity_signaling::SignalingHandler`, seeded through
//!   `signaling_seed_grants`), and with the default deleted there is no implicit
//!   scope left to ride. Checked: nothing in `src/` or `src-tauri/src/`
//!   references the removed symbol — this test file was its only consumer in
//!   this repo.
//!
//! **We were not hit**, and these tests are the executed proof of both halves:
//!
//! - every foreign-namespace write this app performs runs under
//!   [`DispatchCeiling::PeerRoot`] — L0 `tree.put` on the Direct arm, and
//!   `PeerContext::put` / `Peer::execute_with_options` / the `follow(Payload)`
//!   `MirrorWriter` everywhere else — and PeerRoot does not consult the
//!   resource dimension at all (`connection.rs`: `PeerRoot => true`). The first
//!   three tests exercise those shapes;
//! - the last test reproduces the denial and its fix directly, at the ceiling
//!   the app does NOT use, so this file also fails loudly if the dependency is
//!   ever rolled back to a core-rust that lacks `db21e24`.
//!
//! The app registers exactly one handler of its own (`SignalingHandler`,
//! `src/adapters/connectivity/connectors.rs` + `src-tauri/src/lib.rs`) and it declares an explicit
//! EMPTY `internal_scope`, so it never rode the §6.9 default either.
//!
//! There is no `[lib]` target in this crate, so — as in
//! `tests/local_files_write_persistence.rs` — these reproduce the app's call
//! shapes with the same public `entity_peer` primitives the app uses, rather
//! than importing app modules.

use entity_capability::{
    unrestricted_handler_scope, wildcard_handler_grant, CapabilityToken, Granter, ResourceTarget,
};
use entity_crypto::Keypair;
use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_handler::ExecuteOptions;
use entity_peer::connection::{make_execute_fn, make_execute_fn_under, DispatchCeiling};
use entity_peer::PeerBuilder;

/// A real, well-formed peer id that is not ours — the `{them}` of the mirror.
fn foreign_peer_id() -> String {
    Keypair::from_seed([7u8; 32]).peer_id().to_string()
}

fn cached_page(body: &str) -> Entity {
    Entity::new("content/page", to_ecf(&text(body))).unwrap()
}

/// `system/tree:put` params — `{entity: {type, data}}`, the shape
/// `entity_sdk`'s `build_put_params` sends (§3.2 path-as-resource, so the
/// mirror path travels in the resource target, not the params).
/// The `put-request` wire shape — **all three keys**.
///
/// It carried only `{type, data}` until 2026-09-06, which stopped being legal
/// when `ENTITY-CORE-PROTOCOL` 0.8.2.11 landed the §6.3 admission ladder:
/// `put-request.entity` is typed `core/entity`, whose three fields are all
/// required, so **`put` is a receipt path** — the peer validates the carried
/// hash and MUST NOT author one. The old two-key form was accepted only because
/// the handler's absent-arm called `Entity::new`, i.e. authored an address the
/// submitter never chose.
///
/// Mirrors `entity_sdk`'s own `build_put_params` deliberately, rather than
/// being a second expression of the wire shape: these tests exist to check
/// **authorization** of a foreign-namespace write, and a hand-rolled envelope
/// that drifts from the SDK's turns them into a test of the envelope instead.
fn put_params(entity: &Entity) -> Entity {
    let data_value: Value = ciborium::from_reader(entity.data.as_slice()).unwrap();
    let params = Value::Map(vec![(
        text("entity"),
        Value::Map(vec![
            (text("content_hash"), Value::Bytes(entity.content_hash.to_bytes())),
            (text("data"), data_value),
            (text("type"), text(&entity.entity_type)),
        ]),
    )]);
    Entity::new("system/tree/put-request", to_ecf(&params)).unwrap()
}

fn resource_opts(path: &str) -> ExecuteOptions {
    ExecuteOptions {
        resource: Some(ResourceTarget {
            targets: vec![path.to_string()],
            exclude: vec![],
        }),
        ..Default::default()
    }
}

/// **The Direct arm's cache write** — `DispatchHandle::Direct` (`entity-sdk-dispatch`, `dispatch_handle.rs`)
/// is a raw L0 `shared.tree.put`, which is how `warm_peer_sites` caches another
/// peer's site manifest on boot. No dispatch, so no capability dimension of any
/// kind applies; the store does not validate the path's peer-segment.
#[tokio::test(flavor = "current_thread")]
async fn direct_arm_l0_write_lands_in_a_foreign_namespace() {
    let peer = PeerBuilder::new().keypair(Keypair::generate()).build().unwrap();
    let shared = peer.shared();
    let them = foreign_peer_id();
    let path = format!("/{them}/sites/blog/manifest");

    let entity = cached_page("their manifest, cached in our store");
    shared
        .tree
        .put_async(&path, entity.clone())
        .await
        .expect("L0 put of a foreign-namespace path");

    let got = shared.tree.load(&path).await.expect("the read answers").expect("present");
    assert_eq!(
        got.content_hash, entity.content_hash,
        "the Direct-arm site cache must hold the foreign peer's entity at its \
         universal path"
    );
}

/// **The dispatched write** — `Peer::execute_with_options` is what the Worker
/// arm reaches through `PeerContext::put` (`wasm-worker-host`'s `handle_put`)
/// and what `Peers::execute` reaches on either arm. It dispatches under
/// `DispatchCeiling::PeerRoot`, so §5.2's resource dimension does not bind:
/// the peer is root over its own store, whatever peer-segment the path names.
#[tokio::test]
async fn dispatched_write_lands_in_a_foreign_namespace() {
    let peer = PeerBuilder::new().keypair(Keypair::generate()).build().unwrap();
    peer.local_only();
    let shared = peer.shared();
    let them = foreign_peer_id();
    let path = format!("/{them}/app/chat/conv-1/messages/00000001");

    let entity = cached_page("a message they authored");
    let result = peer
        .execute_with_options("system/tree", "put", put_params(&entity), resource_opts(&path))
        .await
        .expect("dispatch");
    assert_eq!(
        result.status, 200,
        "a chat-delivery mirror write into /{{them}}/app/... must be authorized \
         — this is the write that 403'd between core-rust 7c21d04 and db21e24 \
         when made under a HANDLER ceiling"
    );
    assert!(
        shared.tree.load(&path).await.expect("the read answers").is_some(),
        "the mirrored message must be readable at the author's universal path \
         (ChatModel::load_messages reads the union)"
    );
}

/// **The `follow(Payload)` mirror write, exactly** — `entity_sdk`'s
/// `MirrorWriter::local_tree_put` builds its dispatch with
/// `make_execute_fn(..., DispatchCeiling::PeerRoot)` and puts at the remote's
/// qualified path. The Chat window followed each conversation participant in
/// `FollowMode::Payload` until `B-294` S3 (12-10 (f)); no product path uses it
/// now, and the row stays for the SDK's mirror write at the same seam.
///
/// (The mode that DID break upstream is `FollowMode::Continuation`, whose
/// standing leg is materialized by a continuation handler — a handler ceiling.
/// This app does not use that mode.)
#[tokio::test]
async fn follow_payload_mirror_write_shape_lands() {
    let peer = PeerBuilder::new().keypair(Keypair::generate()).build().unwrap();
    peer.local_only();
    let shared = peer.shared();
    let identity = shared.identity_hash;
    let them = foreign_peer_id();
    let path = format!("/{them}/app/chat/conv-1/messages/00000002");

    let execute = make_execute_fn(
        shared.clone(),
        Some(identity),
        Default::default(),
        None,
        None,
        DispatchCeiling::PeerRoot,
    );
    let entity = cached_page("delivered in-band by follow(Payload)");
    let result = execute(
        "system/tree".into(),
        "put".into(),
        put_params(&entity),
        resource_opts(&path),
    )
    .await
    .expect("dispatch");

    assert_eq!(result.status, 200, "the follow(Payload) mirror write must land");
    assert!(shared.tree.load(&path).await.expect("the read answers").is_some());
}

/// **The regression itself, reproduced — and the fix pinned.**
///
/// Same dispatch as above, but under a HANDLER ceiling, which is what a
/// sub-dispatch made *by a handler* gets (`connection.rs` builds
/// `DispatchCeiling::Handler(handler_grant)` for every handler invocation).
///
/// - the pre-fix encoding of §6.9's "all resources" — `wildcard_handler_grant`,
///   a bare `*` that canonicalizes to `/{local}/*` — DENIES the foreign path;
/// - the post-fix encoding — `unrestricted_handler_scope` (was
///   `default_handler_self_grant`), the R-5 `/*/*` form `db21e24` made the
///   builder seed — ALLOWS it. ⚠ **As of core-rust `a4d4c2c` the builder seeds
///   NOTHING**: revision 14 deleted the default and this is now an explicit
///   opt-in a caller must ask for by name. The behavioural contrast asserted
///   here is unaffected; only who gets this scope by default changed, and the
///   answer is nobody.
///
/// This app takes neither branch today (it registers one handler, with an
/// explicit empty `internal_scope`), but the day a browser handler mirrors a
/// foreign subtree it will, and this test is the tripwire. It also fails if the
/// path dependency is ever pointed back at a core-rust without `db21e24`.
#[tokio::test]
async fn handler_ceiling_denies_the_old_encoding_and_allows_the_fixed_one() {
    let peer = PeerBuilder::new().keypair(Keypair::generate()).build().unwrap();
    peer.local_only();
    let shared = peer.shared();
    let identity = shared.identity_hash;
    let them = foreign_peer_id();

    let token = |grants| CapabilityToken {
        grants,
        granter: Granter::Single(identity),
        grantee: identity,
        parent: None,
        // ⛔ `None`, and not incidentally: this token is a dispatch CEILING, not
        // a grant this peer minted because a caller asked, so S-15 rule 3's link
        // has no value to carry (core-rust B C-10, ruled 2026-10-15). A token
        // carrying it is additionally refused at every link of a PRESENTED chain
        // — so `Some(..)` here would not be a different ceiling, it would be a
        // `403` that makes both halves of the assertion below meaningless.
        minted_under: None,
        created_at: 0,
        expires_at: None,
        not_before: None,
        delegation_caveats: None,
        // A ceiling is never signed, so it carries no nonce (core-rust
        // `CapabilityToken::nonce`: `None` on a probe that is never signed).
        nonce: None,
    };
    // ⚠ Under core-rust `A-466-2` (arch `-09-d` §3) the tree judges a
    // no-principal access on the DISPATCHING grant, which reaches it only with
    // its hash — `make_execute_fn_under`, as the dispatcher builds every
    // handler's sub-dispatch. Without the hash the callee holds no authority and
    // even the `/*/*` ceiling is refused (their `e4ba4ebe` re-took their copy of
    // this row the same way).
    let dispatch = |grants| {
        let grant = token(grants);
        let grant_hash = grant.to_entity().expect("ceiling entity").content_hash;
        make_execute_fn_under(
            shared.clone(),
            Some(identity),
            Default::default(),
            None,
            None,
            DispatchCeiling::Handler(Some(Box::new(grant))),
            Some(grant_hash),
        )
    };
    let entity = cached_page("mirrored by a handler");

    let denied = dispatch(wildcard_handler_grant())(
        "system/tree".into(),
        "put".into(),
        put_params(&entity),
        resource_opts(&format!("/{them}/sites/blog/pages/index")),
    )
    .await
    .expect("dispatch");
    assert_eq!(
        denied.status, 403,
        "bare `*` canonicalizes to /{{local}}/* — under it a handler cannot \
         write the foreign subtrees this store legitimately holds. This is the \
         2026-08-18 → 2026-08-23 defect (core-rust 7c21d04)."
    );

    let allowed = dispatch(unrestricted_handler_scope())(
        "system/tree".into(),
        "put".into(),
        put_params(&entity),
        resource_opts(&format!("/{them}/sites/blog/pages/index")),
    )
    .await
    .expect("dispatch");
    assert_eq!(
        allowed.status, 200,
        "the /*/* form is what §6.9's \"all resources\" means, and what the \
         peer builder seeds since core-rust db21e24"
    );
}
