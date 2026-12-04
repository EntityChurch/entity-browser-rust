//! **Is the frontend locked out of its own backend once enforcement is the
//! default?** — `B-107` step 1, measured instead of reasoned about.
//!
//! `backend/src/manager_grant.rs` seeds the one pre-authored grant in the
//! locked-down posture, and its own header says what nobody had run:
//!
//! > *NOTE (verified under enforcement at step 7): the exact operation/resource
//! > tuples below are the intended manager scope. While `debug_open_grants` is
//! > still on, S receives a wildcard grant regardless, so this seed is **inert**
//! > until the flip — its correctness is proven when debug is retired and S
//! > connects.*
//!
//! So the grant that the whole desktop observability surface depends on has
//! **never conferred anything to anybody**: every desktop build to date handed S
//! `handlers:["*"] resources:["/*/*"] operations:["*"]` before this seed was
//! consulted. Flipping the default (`B-107` step 2) makes it load-bearing for
//! the first time, and a seed that is wrong by one glob locks the person out of
//! their own device with no road back — the "is S locked out?" risk named in
//! `DESIGN-ENFORCEMENT-CUTOVER.md`.
//!
//! ## Why this file and not `tests/authorize_gate.rs`
//!
//! That gate proves the authorize *mechanism* under enforcement, and it is the
//! reason step 2 is reachable at all. But it builds the manager grant from
//! **its own hand-written copy** of the shape (`manager_grant_policy`, with a
//! prose warning on it: *"this fixture's whole value is being the SAME grant the
//! backend seeds … if the two drift, this gate measures a manager that does not
//! exist"*). That warning is `AP89` exactly — **a doc comment is an enforcement
//! point with no compiler** — and it sits on the gate guarding the
//! highest-severity row we have. The app crate cannot import `src-tauri`, so the
//! copy cannot be deleted from there.
//!
//! ⇒ **this file lives in `src-tauri`, where the product's own
//! [`manager_grant::seed_manager_grant`] is callable.** Nothing here describes
//! the grant; it calls the function that ships. Drift is not warned about, it is
//! impossible.
//!
//! ## ⭐ The thing this actually caught: relative vs absolute resource targets
//!
//! The product reads with a **relative** resource target — `app.rs`'s
//! `backend_auth_read_futures` passes `resource: Some("system/peer/session/")`
//! and `ops::execute` wraps that string verbatim into `ExecuteOptions.resource`.
//! The seed names **absolute** resources (`/{B}/system/peer/session/*`). Whether
//! those two meet is a kernel question with a recent history on this exact axis
//! (`K-19`, where the absolute prefix form changed behaviour under us), so both
//! forms are measured here and labelled, rather than one being assumed to
//! normalize into the other.
//!
//! ## What is in scope, and what is not
//!
//! Covered: the two reads the product issues, in the product's own form, against
//! the product's own seed, with enforcement on — plus two control arms without
//! which a 200 is not evidence.
//!
//! **Not** covered: the authoring half (S writing a *device's* grant via
//! `system/capability` `configure`). That needs `build_authorize_params`, which
//! lives in the app crate, and copying it here would re-open precisely the drift
//! this file closes. It is proven over the wire by
//! `tests/authorize_gate.rs::manager_authorizes_device_end_to_end`.

use std::sync::Arc;

use entity_handler::ExecuteOptions;
use entity_peer::transport::{Connector, Listener, WebSocketConnector, WebSocketListener};
use entity_peer::PeerConfig;
use entity_sdk::{PeerContext, PeerContextBuilder};

/// Build a peer the way `start_backend_peer` builds the backend, minus the
/// listener, SQLite and the rendezvous mount — none of which affect a grant
/// check. `enforce` mirrors the one line `B-107` is about: the shipped default
/// is `debug_open_grants: !enforce`.
///
/// ⭐ **Through `PeerContextBuilder`, because that is now what the product
/// does** (`B-124` / E1b: B is an SDK peer). The builder is the only thing
/// that changed here — and it had to, or this gate would be measuring a seed
/// written on one road against a peer built on another, which is the drift the
/// header says is impossible in this file.
fn peer(seed: u8, enforce: bool) -> PeerContext {
    PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: !enforce, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("a peer builds")
}

fn empty() -> entity_entity::Entity {
    entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null))
        .expect("empty params")
}

/// One `system/tree:get` from `caller` against `backend_pid`, scoped to
/// `resource` **exactly as given** — the whole point is that the string form is
/// under test, so nothing here rewrites it.
async fn tree_get(caller: &PeerContext, backend_pid: &str, resource: &str) -> u32 {
    let opts = ExecuteOptions {
        resource: Some(entity_capability::ResourceTarget {
            targets: vec![resource.to_string()],
            exclude: vec![],
        }),
        ..Default::default()
    };
    caller
        .execute(format!("entity://{backend_pid}/system/tree"), "get", empty(), opts)
        .await
        .expect("the dispatch lands")
        .status
}

/// Stand the backend up on a real listener, enforced, with the product's seed
/// authored for `manager_pid`. Returns (the peer, pid, dialable addr, task).
///
/// ⚠ The `PeerContext` is returned and must be **held**: it owns the kernel
/// peer, so dropping it here would end the backend the caller is about to dial.
async fn enforced_backend_seeded_for(
    manager_pid: &str,
) -> (Arc<PeerContext>, String, String, tokio::task::JoinHandle<()>) {
    let backend = Arc::new(peer(61, true));
    let pid = backend.peer_id().to_string();
    backend.start_engines();

    // ⭐ THE PRODUCT'S OWN SEED. Not a fixture, not a copy — the function
    // `start_backend_peer` calls, at the same point in the sequence (after
    // `start_engines`, before the listener accepts).
    entity_browser_backend::manager_grant::seed_manager_grant(&backend, &pid, manager_pid).await;

    let listener = WebSocketListener::bind("127.0.0.1:0").await.expect("ws bind");
    // `local_addr()` already carries the scheme (`backend_composition.rs` has
    // the same note) — prefixing `ws://` yields `ws://ws://…`.
    let addr = listener.local_addr();
    let serving = backend.serve(listener);
    let task = tokio::spawn(async move {
        let _ = serving.await;
    });
    (backend, pid, addr, task)
}

/// ⭐⭐ The measurement `B-107` step 1 asks for, in the product's own form.
///
/// Four arms, and the last two are what make the first two evidence:
///
/// 1. the session listing — `backend_auth_read_futures`' first read;
/// 2. the policy listing — its second;
/// 3. an app-tier path, which the seed does **not** name ⇒ must refuse, or the
///    manager grant is wide rather than scoped and arms 1–2 prove nothing;
/// 4. a peer holding **no** grant, reading arm 1's path ⇒ must refuse, or
///    enforcement is not actually on in this harness and every 200 above is the
///    open posture answering.
#[tokio::test]
async fn the_seeded_manager_grant_confers_the_reads_the_product_issues() {
    let manager = peer(62, true);
    let manager_pid = manager.peer_id().to_string();
    manager.start_engines();

    // ⛔ Bound, not `_`: the backend dies with its context, and a dropped peer
    // answers every arm below with a transport failure rather than a status.
    let (_backend, backend_pid, addr, task) = enforced_backend_seeded_for(&manager_pid).await;

    let dialed = manager.connect_to(&addr).await.expect("the manager reaches the backend");
    assert_eq!(dialed, backend_pid, "the handshake names the peer we dialed");

    // --- arms 1 + 2: the product's reads, in the product's RELATIVE form -----
    //
    // `app.rs` passes these two strings verbatim. If either is a 403 under
    // enforcement, the desktop's whole device surface goes blank the day the
    // default flips: System Overview's Authorizations card is the only place a
    // person sees a connected-but-unauthorized device, and it is these two
    // reads that fill it.
    let session_rel = tree_get(&manager, &backend_pid, "system/peer/session/").await;
    let policy_rel = tree_get(&manager, &backend_pid, "system/capability/policy/").await;

    // The ABSOLUTE form of the same two, for the comparison the header explains.
    let session_abs =
        tree_get(&manager, &backend_pid, &format!("/{backend_pid}/system/peer/session/")).await;
    let policy_abs =
        tree_get(&manager, &backend_pid, &format!("/{backend_pid}/system/capability/policy/"))
            .await;

    eprintln!(
        "[manager-grant] enforced reads  session: rel={session_rel} abs={session_abs}  \
         policy: rel={policy_rel} abs={policy_abs}"
    );

    // --- arm 3: the seed is SCOPED, not wide --------------------------------
    let app_tier =
        tree_get(&manager, &backend_pid, &format!("/{backend_pid}/app/entity-browser/settings"))
            .await;
    eprintln!("[manager-grant] manager reading an app-tier path => {app_tier}");
    assert_eq!(
        app_tier, 403,
        "the manager grant must NOT reach app-tier state. A 200 here means the seed is \
         effectively wildcard and arms 1-2 measure nothing; it would also mean the desktop's \
         manager can read the person's app state, which no surface discloses"
    );

    // --- arm 4: enforcement is genuinely on --------------------------------
    let stranger = peer(63, true);
    stranger.start_engines();
    stranger.connect_to(&addr).await.expect("the stranger reaches the listener");
    let stranger_session = tree_get(&stranger, &backend_pid, "system/peer/session/").await;
    eprintln!("[manager-grant] a peer with NO grant reading session/ => {stranger_session}");
    assert_ne!(
        stranger_session, 200,
        "a peer holding no authored grant must not read this backend's session subtree — a 200 \
         here means the harness is running the OPEN posture and every assertion in this file is \
         vacuous (this is the `B-107` posture itself, measured: it is what every shipped \
         desktop build does today)"
    );

    // --- and now the arms that answer the question --------------------------
    assert_eq!(
        session_rel, 200,
        "⛔ THE FRONTEND IS LOCKED OUT. The product reads `system/peer/session/` (relative, \
         `app.rs::backend_auth_read_futures`) and the seed names \
         `/{{B}}/system/peer/session/*` — if this is 403 those two forms do not meet, and \
         inverting the default (`B-107` step 2) blanks the device surface on every desktop \
         install. Absolute form measured at {session_abs}: if THAT is 200, the fix is the \
         product's resource string, not the grant"
    );
    assert_eq!(
        policy_rel, 200,
        "⛔ same, for the second of the two reads — the authorized-devices half of the card"
    );

    task.abort();
}
