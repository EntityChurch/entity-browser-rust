//! **Does the desktop backend peer carry the same extensions as the browser
//! peer — and can anything actually ASK it?**
//!
//! `DESIGN-2026-11-06-MAKING-HISTORY-REVISION-AND-CONTINUATION-USABLE` §5 Q3
//! (`B-98`(2)) was the cheapest open item on the extension arc and had been
//! answered by nobody: *"the backend-hosted peer is a different process with its
//! own build. **Unmeasured.** §2's probe answers it per peer — nobody has run it
//! there."*
//!
//! ⛔ **§2's probe cannot answer it, and that is the first finding.**
//! `revision_probe` asks `EntitySDK::discover_handlers(peer_id)`, which is
//! `peer_or_err(peer_id).map(|pc| pc.discover_handlers())` — it needs a **local
//! `PeerContext`**, and `register_backend_peer` inserts *metadata only*. Run
//! against the desktop backend it returns `UnknownPeer`: honest (the probe
//! prints *"UNANSWERED … not the same as absent"*) and useless. The WebView
//! cannot see this process's composition that way, ever.
//!
//! So the measurement lives **here**, in the crate whose `Cargo.toml` decides
//! the answer, and it is two tests:
//!
//! 1. [`the_desktop_backend_carries_the_extensions_the_browser_does`] — the
//!    backend's own registry, read in the backend's own process. Build-time
//!    feature lists are what a surface must never infer from (§0.1); this is the
//!    runtime reading of the same question.
//! 2. ⭐ [`a_peer_with_no_local_context_can_read_this_backends_composition`] —
//!    the instrument that *does* work across the process boundary, **run
//!    enforced**: `system/tree:get` over `/{backend}/system/handler/`, which
//!    `default_connection_grants` covers for every authenticated connection and
//!    nothing else in the app had noticed.
//!
//! ## Why the duplication with `src/adapters/entity/composition.rs` is deliberate
//!
//! The decode and the walk are ~40 lines that also exist in the app crate. They
//! are **not** shared, and must not be: the whole question is whether *two
//! different feature closures in two different processes* register the same
//! handlers, and `src-tauri` cannot depend on the app crate (it is the native
//! backend the WebView talks to, not a consumer of it). A helper imported from
//! one side would make the other side's build invisible — which is the shape of
//! the bug this file was written to rule out.

use std::sync::Arc;

use entity_handler::ExecuteOptions;
use entity_peer::transport::{Connector, Listener, WebSocketConnector, WebSocketListener};
use entity_peer::{PeerBuilder, PeerConfig};

/// The three extensions the usability arc is about. Asserted present because
/// **this crate's `Cargo.toml` asks for all three** (`entity-peer` features
/// `revision`, `history`, `continuation`) — so their absence at runtime would be
/// a registration bug, not a composition choice. A peer that genuinely has not
/// installed one is a supported configuration; a build that asks for one and does
/// not get it is not.
const EXTENSIONS: &[&str] = &["system/revision", "system/history", "system/continuation"];

/// Build the backend peer the way `start_backend_peer` does, minus the listener,
/// the SQLite path and the optional rendezvous mount — none of which register a
/// handler from an *extension*. What is left is exactly what the feature closure
/// puts in the registry.
///
/// ⚠ **Still `PeerBuilder`, on purpose, after the product moved to the SDK**
/// (`B-124` / E1b). The question here is *what this crate's feature closure
/// registers*, and `PeerContextBuilder::build` delegates to this very builder —
/// so both roads produce the same registry, and this one needs no
/// `kernel-access` to read `shared.handler_registry`, which is the whole
/// instrument. If a future SDK build path ever registers something of its own,
/// this census stops being the product's and the comment is the thing to come
/// back to.
fn backend_peer(seed: u8, enforce: bool) -> entity_peer::Peer {
    PeerBuilder::new()
        .keypair(entity_crypto::Keypair::from_seed([seed; 32]))
        .config(PeerConfig { debug_open_grants: !enforce, ..PeerConfig::default() })
        .connector(Arc::new(WebSocketConnector) as Arc<dyn Connector>)
        .build()
        .expect("the backend peer builds")
}

/// `{name, operations: {op: {}}, pattern}` — `core/peer`'s `bootstrap_handler`
/// interface entity. Returns `(pattern, sorted ops)`.
///
/// Hand-rolled because `entity_sdk::HandlerInfo::from_entity` is private. (It
/// used to say *"and this crate does not even depend on `entity-sdk`"* — it
/// does now, since `B-124` / E1b put B on the SDK; only the privacy stands.)
/// See the app crate's `composition::decode_interface`, which carries the
/// finding.
fn decode_interface(entity: &entity_entity::Entity) -> Option<(String, Vec<String>)> {
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let map = value.as_map()?;
    let mut pattern = String::new();
    let mut operations: Vec<String> = Vec::new();
    for (k, v) in map {
        match k.as_text() {
            Some("pattern") => pattern = v.as_text().unwrap_or_default().to_string(),
            Some("operations") => {
                if let Some(ops) = v.as_map() {
                    operations
                        .extend(ops.iter().filter_map(|(op, _)| op.as_text().map(String::from)));
                }
            }
            _ => {}
        }
    }
    if pattern.is_empty() {
        return None;
    }
    operations.sort();
    Some((pattern, operations))
}

/// ⭐ **The answer to §5 Q3.** The backend's composition, read out of the
/// backend's own tree, in the backend's own process.
///
/// It reports the roster rather than a count: a count moves with every feature
/// flag and says nothing about *which* handlers (`AP83`). And it compares the two
/// expressions of the same fact — what dispatch registered against what the
/// registry advertises — because `K-21` says they disagree in the browser build
/// and *"a different process with its own build"* is exactly where you check
/// whether a kernel defect is a kernel defect.
#[tokio::test]
async fn the_desktop_backend_carries_the_extensions_the_browser_does() {
    let peer = backend_peer(51, false);
    let shared = peer.shared();
    let pid = shared.peer_id.to_string();
    let qualifier = format!("/{pid}/");

    // DISPATCH side, derived from whatever this build registered.
    let mut dispatchable: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for qualified in shared.handler_registry.patterns() {
        let bare = qualified.strip_prefix(&qualifier).unwrap_or(&qualified).to_string();
        // The live subscription set registers as handlers (`system/sdk/subs/…`)
        // and is not part of a composition.
        if bare.starts_with("system/sdk/subs/") {
            continue;
        }
        let handler = shared.handler_registry.get(&qualified).expect("patterns() resolves");
        let mut ops: Vec<String> = handler.operations().iter().map(|s| s.to_string()).collect();
        ops.sort();
        dispatchable.insert(bare, ops);
    }

    // ADVERTISEMENT side — what any composition read returns.
    let mut advertised: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for entry in shared.location_index.list(&format!("/{pid}/system/handler/")) {
        let Some(hash) = shared.location_index.get(&entry.path) else { continue };
        let Ok(Some(entity)) = shared.content_store.load(&hash).await else { continue };
        if let Some((pattern, ops)) = decode_interface(&entity) {
            advertised.insert(pattern, ops);
        }
    }

    eprintln!(
        "[backend-composition] dispatchable={} advertised={}",
        dispatchable.len(),
        advertised.len()
    );
    eprintln!(
        "[backend-composition] roster: {}",
        dispatchable.keys().cloned().collect::<Vec<_>>().join(" ")
    );
    for ext in EXTENSIONS {
        eprintln!(
            "[backend-composition] {ext}: dispatch={:?} · advertised={:?}",
            dispatchable.get(*ext),
            advertised.get(*ext)
        );
    }

    for ext in EXTENSIONS {
        assert!(
            dispatchable.contains_key(*ext),
            "this crate's Cargo.toml asks for {ext} and the backend peer did not register it — \
             roster: {:?}",
            dispatchable.keys().collect::<Vec<_>>()
        );
        assert!(
            advertised.contains_key(*ext),
            "{ext} is dispatchable here and advertises nothing, so it is invisible to every \
             composition read — a browser asking this peer what it has would be told it has no {ext}"
        );
    }

    // ⭐⭐ **`K-21` reproduced here first, and this is now the arm that proves the
    // fix reached this build too.**
    //
    // When this test was written (kernel `174a718`) the backend advertised 3 of
    // continuation's 4 operations and 17 of revision's 19 — `K-21`, and
    // reproducing it in **a second process with a different feature closure** is
    // what made it a kernel defect rather than an artefact of the app crate's
    // build. It is fixed at `79f333b` (`bootstrap_registered` reads the
    // registered handler), and the assertion flipped rather than being deleted:
    // a fix that lands for one feature closure and not another is exactly the
    // thing this file exists to catch.
    //
    // ⚠ `install` is the operation to name, because it is the only one that can
    // put a continuation in a tree — a consumer reading the registry to decide
    // what to offer would hide the whole feature.
    let continuation_advertised =
        advertised.get("system/continuation").expect("advertised, checked above");
    let continuation_declared =
        dispatchable.get("system/continuation").expect("dispatchable, checked above");
    assert!(
        continuation_declared.iter().any(|op| op == "install"),
        "the handler declares `install` — if this fails the extension changed, not the registry"
    );
    assert_eq!(
        continuation_advertised, continuation_declared,
        "the backend's registry disagrees with its own handler. `K-21` was fixed at \
         `entity-core-rust` `79f333b` and derived over the whole registry by both seats, so a \
         disagreement here is either a regression or a drift that reaches THIS feature closure \
         and not the kernel's default one — route it, do not exempt it"
    );

    // And the same for the other two, so the ladder's three extensions are held
    // as a set rather than through the one that happened to be broken.
    for ext in EXTENSIONS {
        assert_eq!(
            advertised.get(*ext),
            dispatchable.get(*ext),
            "{ext}: what this peer advertises and what it dispatches must be the same list"
        );
    }
}

/// ⭐⭐ **The instrument that works across the process boundary — and it needs no
/// grant.**
///
/// `discover_handlers` cannot answer for this peer from the WebView (module
/// header). What can is an ordinary `system/tree:get` on
/// `/{backend}/system/handler/`, and `default_connection_grants`
/// (`core/capability`) hands every authenticated connection exactly
/// `system/tree:get` over `system/type/*` **and `system/handler/*`** — so
/// *"what have you got installed"* is a question the protocol already answers to
/// a peer that was granted nothing else.
///
/// # Why this runs ENFORCED
///
/// The desktop's opt-in open posture (`debug_open_grants`, via
/// `ENTITY_BROWSER_OPEN_GRANTS=1`; the default enforces since `B-107`)
/// authorizes everything — so this test would pass with the default grant
/// **deleted** and prove nothing about what a stranger may read. Same reasoning
/// as `tests/signaling_node.rs`'s header, and the same mutation check: the
/// reader here holds no authored grant of any kind.
///
/// ⚠ It asserts the **listing** is served and the refusal boundary is where the
/// grant says it is — not the full roster. Enumerating a composition over the
/// wire is a recursive walk (a listing carries immediate children plus
/// `has_children`, and handler patterns are multi-segment), which belongs in the
/// consumer that needs it, not in the gate that proves the door is open.
#[tokio::test]
async fn a_peer_with_no_local_context_can_read_this_backends_composition() {
    // The backend, ENFORCED, on a real listener.
    let backend = backend_peer(52, true);
    let backend_shared = backend.shared();
    let backend_pid = backend_shared.peer_id.to_string();
    backend.start_engines(&backend_shared);

    let listener = WebSocketListener::bind("127.0.0.1:0").await.expect("ws bind");
    // `local_addr()` carries the scheme already (`socket_addr()` is the bare
    // host:port) — prefixing `ws://` yields `ws://ws://…`, which fails as a DNS
    // lookup and reads like the listener never came up.
    let addr = listener.local_addr();
    let serving = backend_shared.clone();
    let task = tokio::spawn(async move {
        let _ = entity_peer::server::run(listener, serving).await;
    });

    // The reader: a peer that has never met the backend and holds no grant on
    // it. This is the WebView's position with respect to the native peer, and a
    // remote peer's position with respect to either.
    let reader = backend_peer(53, true);
    let reader_shared = reader.shared();
    reader.start_engines(&reader_shared);
    let dialed = reader.connect_to(&addr).await.expect("the reader reaches the listener");
    assert_eq!(dialed, backend_pid, "the handshake names the peer we dialed");

    let empty = entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null))
        .expect("empty params");
    let tree_uri = format!("entity://{backend_pid}/system/tree");
    let read = |path: String| {
        let opts = ExecuteOptions {
            resource: Some(entity_capability::ResourceTarget {
                targets: vec![path],
                exclude: vec![],
            }),
            ..Default::default()
        };
        reader.execute_with_options(&tree_uri, "get", empty.clone(), opts)
    };

    // 1. The composition prefix — granted by default, to a stranger.
    let listing = read(format!("/{backend_pid}/system/handler/"))
        .await
        .expect("the dispatch lands");
    eprintln!(
        "[backend-composition] cross-peer listing of system/handler/ => status {}",
        listing.status
    );
    assert_eq!(
        listing.status, 200,
        "a connected peer holding no authored grant must be able to read this peer's \
         composition — `default_connection_grants` covers `system/tree:get` at \
         `system/handler/*`, and if this is a 403 that grant has changed and every \
         composition surface loses its instrument"
    );

    // 2. ⭐ And the boundary is real: an app-tier path is NOT granted. This is
    //    the arm that makes the 200 above evidence rather than a side effect of
    //    an open posture — delete `debug_open_grants: false` and this becomes a
    //    200 too.
    let ungranted = read(format!("/{backend_pid}/app/entity-browser/settings"))
        .await
        .expect("the dispatch lands");
    eprintln!(
        "[backend-composition] cross-peer read of an app-tier path => status {}",
        ungranted.status
    );
    assert_eq!(
        ungranted.status, 403,
        "an app-tier path the backend never shared must be REFUSED, not served and not \
         reported absent — if this is 200 the test is running open and the grant above is \
         unproven; if it is 404 then `A-124`'s collision (not-installed vs not-granted) is \
         worse than we routed"
    );

    // 3. ⛔ The distinction `A-124` is about, measured: *absent* and *refused* are
    //    different statuses on this path. A handler that is genuinely not
    //    installed answers 404 inside a prefix we ARE granted; a path we are not
    //    granted answers 403. The composition read can therefore tell
    //    "they do not have it" from "they will not tell me" — which the local
    //    instrument (a filtered store listing) structurally cannot.
    let absent = read(format!("/{backend_pid}/system/handler/system/not-an-extension"))
        .await
        .expect("the dispatch lands");
    eprintln!(
        "[backend-composition] cross-peer read of an uninstalled handler => status {}",
        absent.status
    );
    assert_eq!(
        absent.status, 404,
        "an extension nobody installed is ABSENT inside a granted prefix — and absent must \
         not arrive as refused, or `not installed` and `not shared with you` merge again"
    );

    task.abort();
}

/// ⭐⭐ **`system/handler/*` is a FLOOR, not a default — a policy entry can only
/// widen it, so a deployer cannot withhold composition disclosure this way.**
///
/// `assemble_inbound_grants` (`core/peer/src/connection.rs`) takes the static
/// floor — `default_connection_grants()` under enforcement — and **unions** any
/// matching `system/capability/policy/{peer}` entry onto it. Only a
/// `grant_resolver` (EXTENSION-ROLE §4.7) replaces the floor outright.
///
/// Two consequences, and they point in opposite directions. Both are findings:
///
/// 1. ✅ **A composition surface can RELY on the instrument.** *"Ask the peer
///    what it has installed"* is not merely the default answer, it is the
///    guaranteed one for any peer that completed a handshake. That is a better
///    answer to the design doc's §8 Q4 than *"we cannot find it specified"*.
/// 2. ⚠ **A peer's composition is therefore NOT private.** Anything that can
///    complete a handshake learns the full installed-extension roster **with op
///    lists** — a precise fingerprint of the build and the deployment. Nothing in
///    this app's disclosure surfaces says so, and a deployer told *"the floor
///    grants reads of `system/type` and `system/handler`"* would not read that as
///    *"every peer who reaches me can enumerate my extensions"*.
///
/// It also **narrows `A-124`**, which we routed to arch as a general gap
/// (*"not installed and not granted to me look identical"*). On the floor they do
/// not: every handler is inside the granted subtree, so a 404 there means
/// genuinely absent — measured in the test above. The collision needs a resolver
/// that narrows the handler subtree, which is a question about what §4.7 may
/// withhold, not about the listing.
#[tokio::test]
async fn an_authored_policy_entry_cannot_narrow_the_composition_floor() {
    use entity_capability::{encode_grant_entry, GrantEntry, IdScope, PathScope};

    let backend = backend_peer(54, true);
    let backend_shared = backend.shared();
    let backend_pid = backend_shared.peer_id.to_string();
    backend.start_engines(&backend_shared);

    let reader = backend_peer(55, true);
    let reader_shared = reader.shared();
    let reader_pid = reader_shared.peer_id.to_string();
    reader.start_engines(&reader_shared);

    // Author a policy entry for the reader that says nothing about
    // `system/handler` at all — the narrowest useful grant there is, and the one
    // a deployer would write if they believed an entry *defined* a peer's
    // authority rather than added to it.
    let narrow = [GrantEntry {
        readable: true,
        handlers: PathScope::new(vec!["host/filesystem".into()]),
        resources: PathScope::new(vec![format!("/{backend_pid}/host/filesystem/shared/*")]),
        operations: IdScope::new(vec!["list".into()]),
        peers: None,
        constraints: None,
        allowances: None,
    }];
    let arr: Vec<entity_ecf::Value> = narrow
        .iter()
        .map(encode_grant_entry)
        .collect::<Result<_, _>>()
        .expect("the entry encodes");
    let body = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
        (entity_ecf::text("grants"), entity_ecf::Value::Array(arr)),
        (entity_ecf::text("peer_pattern"), entity_ecf::text(&reader_pid)),
    ]));
    backend_shared
        .tree
        .put_async(
            &format!("/{backend_pid}/system/capability/policy/{reader_pid}"),
            entity_entity::Entity::new(entity_types::TYPE_CAP_POLICY_ENTRY, body)
                .expect("policy entity"),
        )
        .await
        .expect("the backend authors on its own tree with no grant");

    let listener = WebSocketListener::bind("127.0.0.1:0").await.expect("ws bind");
    let addr = listener.local_addr();
    let serving = backend_shared.clone();
    let task = tokio::spawn(async move {
        let _ = entity_peer::server::run(listener, serving).await;
    });

    reader.connect_to(&addr).await.expect("the reader reaches the listener");

    let empty =
        entity_entity::Entity::new("system/empty", entity_ecf::to_ecf(&entity_ecf::Value::Null))
            .expect("empty params");
    let listing = reader
        .execute_with_options(
            &format!("entity://{backend_pid}/system/tree"),
            "get",
            empty,
            ExecuteOptions {
                resource: Some(entity_capability::ResourceTarget {
                    targets: vec![format!("/{backend_pid}/system/handler/")],
                    exclude: vec![],
                }),
                ..Default::default()
            },
        )
        .await
        .expect("the dispatch lands");

    eprintln!(
        "[backend-composition] narrow policy entry in force, composition read => status {}",
        listing.status
    );
    assert_eq!(
        listing.status, 200,
        "the authored entry grants `host/filesystem:list` and nothing else, and the composition \
         read still succeeded — because the entry is UNIONED onto the floor. If this is a 403 \
         the kernel now treats a policy entry as a replacement, which would make the floor \
         withholdable and every composition surface conditional: re-measure and re-route"
    );

    task.abort();
}
