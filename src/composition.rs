//! A peer's **composition** — which extensions it has installed — asked of the
//! peer rather than inferred from our build.
//!
//! ## The constraint this exists to serve
//!
//! *"It's not like they're independent extensions. I could install continuation
//! and not history and revision… We may bundle them all together by our default
//! build 99% of the time, but it's not required to do so."* ⇒ **no surface may
//! infer an extension's presence from our `Cargo.toml`, our default, or a
//! sibling extension's presence.** It asks, per peer, at runtime, and degrades
//! with a sentence. `DESIGN-2026-11-06-MAKING-HISTORY-REVISION-AND-CONTINUATION-USABLE`
//! §0.1.
//!
//! ## ⭐⭐ There are TWO instruments and the split is not the locality axis
//!
//! The design doc's first draft said the composition question is answered by
//! `discover_handlers` and that locality (`in-process · backend-hosted ·
//! remote`) is what varies. **Both halves of that were wrong**, and the
//! correction is the reason this module exists:
//!
//! | this peer | instrument | what it can tell you |
//! |---|---|---|
//! | we hold a local `PeerContext` (Direct in-process · a Worker peer, via the proxy) | `EntitySDK::discover_handlers` | the roster, **and nothing about refusal** |
//! | we do not (**the Tauri backend peer** · any WebRTC remote) | [`crate::remote_read`] over [`registry_prefix`] | the roster **and** the 403/404 split |
//!
//! `EntitySDK::discover_handlers` is `peer_or_err(peer_id).map(|pc| …)` over an
//! L0 listing of `/{peer}/system/handler/` — so it needs a **local
//! `PeerContext`**, and `register_backend_peer` inserts *metadata only*.
//! ⛔ **On the Tauri native peer it returns `UnknownPeer`, not a composition.**
//! The probe reports that honestly (*"UNANSWERED … not the same as absent"*),
//! which is why this was a measurable claim rather than a silent zero.
//!
//! ⚠ **And the split is "do we hold a context", not the three-value locality
//! axis.** A Tauri backend peer and a WebRTC remote are *indistinguishable* to
//! every instrument here — both are "no local context, reach them over the
//! protocol" — so there is **one** cross-peer mechanism to build, not two.
//! `Peers::is_backend_hosted()` does **not** name this: it is `true` only for a
//! browser backend peer in its own Worker SDK (which *does* hold a context),
//! and **`false` for the Tauri peer**.
//!
//! ## ⭐ The cross-peer read needs no grant, and that is the specified answer
//!
//! `default_connection_grants` (`core/capability`) grants every authenticated
//! connection `system/tree:get` over `system/type/*` **and `system/handler/*`**
//! — and `matches_pattern`'s `prefix/*` is a *subtree* match, so
//! `system/handler/system/revision` is covered. ⇒ *"what have you got
//! installed"* is a question the protocol already answers to a stranger who was
//! granted nothing else. That is a better answer to the design doc's §8 Q4 than
//! *"we cannot find it specified"*, and it is where a composition surface should
//! read from.
//!
//! ⚠ **Cost: it is a recursive walk, not one call.** A `system/tree` listing
//! carries *immediate* children plus `has_children` (`parse_listing_keys`), and
//! handler patterns are multi-segment (`system/registry/local-name`,
//! `system/type/constraint/*`), so enumerating a peer's composition is
//! ~1 + depth + one `get` per handler round trips. Fine for *"tell me about this
//! peer"*; **never on a render path** — cache it against the peer id.
//!
//! ## What a surface should ask
//!
//! Not *"how many handlers"* ([`SUBSCRIPTION_PREFIX`] — a count is not a
//! composition, `AP83`) and not *"is revision there"*, but
//! [`supports`]`(…, "system/revision", "pull")` — the listing is
//! **operation-granular**, which is what makes a partial install
//! distinguishable from a whole one.
//!
//! ✅ **And the answer can be trusted, as of `entity-core-rust` `79f333b`.** It
//! could not be before: the op list was a *hand-written literal* at
//! `core/peer`'s `bootstrap_handler` call sites for extension handlers, drifted
//! from what the handlers declare on **five** of them — `K-21`. We derived the
//! population here and they derived it there, independently, and got the same
//! five; their fix reads the registered handler, and
//! [`op_drift`] over the whole registry now finds **zero**
//! (`the_registry_advertises_what_every_handler_declares`).
//!
//! ⛔ **One class is NOT fixed and a caller must know it: the two expressions
//! disagree on the PATTERN.** `system/content` and `system/type/constraint` are
//! registered for dispatch under a bare key and advertised as `…/*`, and
//! `system/protocol/connect` is advertised with nothing registered behind that
//! key. ⇒ [`find`]`(…, "system/content")` is answered **no** by a peer that has
//! it. Routed as `K-21`a; until it is ruled, **do not key an affordance on one of
//! those three patterns** without checking both spellings.

use entity_entity::Entity;
use entity_sdk::HandlerInfo;

/// The registry subtree every composition read goes through — local listing and
/// cross-peer `system/tree:get` alike. Bare (peer-relative); [`registry_prefix`]
/// qualifies it.
pub const HANDLER_REGISTRY_SUBTREE: &str = "system/handler/";

/// ⚠ **The live subscription set registers as handlers**, under
/// `system/sdk/subs/{nanotimestamp}` — ten of them on one measured Worker arm
/// against zero on Direct, which is the whole of a 34-vs-24 difference that
/// looks like two different compositions and is not one.
///
/// A composition read filters this prefix. (`AP83`: the surface that counts and
/// the surface that shows must agree, and building the first is how you learn
/// the second was wrong.)
pub const SUBSCRIPTION_PREFIX: &str = "system/sdk/subs/";

/// `/{peer_id}/system/handler/` — the fully qualified prefix a cross-peer
/// composition read lists, and the one `default_connection_grants` covers.
///
/// Trailing slash is load-bearing twice: it is what makes `system/tree:get`
/// answer with a listing rather than the entity at that exact key, and it is
/// what makes the path match the grant's `system/handler/*` subtree pattern.
pub fn registry_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/{HANDLER_REGISTRY_SUBTREE}")
}

/// Decode one handler *interface* entity — `{name, operations: {op: {}},
/// pattern}`, written by `core/peer`'s `bootstrap_handler` — into the same
/// [`HandlerInfo`] the local instrument returns.
///
/// ⛔ **This is `entity_sdk`'s own `HandlerInfo::from_entity`, which is
/// private.** `discover_handlers` calls it; a consumer reading the registry over
/// the *cross-peer* path — the only path that answers for a backend-hosted or
/// remote peer — cannot, and has to hand-roll the decode. **That is `K-17`'s
/// shape a fourth time** (content: readable by hash, not writable · `local/files`:
/// writable, not readable · revision: typed for one arm only · the handler
/// registry: decodable locally, not remotely), and `bindings/sdk` is **ours** —
/// so it is a patch, not an ask. Delete this function when that lands; the grep
/// is `decode_interface`.
///
/// Returns `None` for anything without a `pattern`, matching the private
/// original: a malformed registry entity must read as *"not a handler"* and
/// never as a handler with no name.
pub fn decode_interface(entity: &Entity) -> Option<HandlerInfo> {
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    let map = value.as_map()?;

    let mut name = String::new();
    let mut pattern = String::new();
    let mut operations: Vec<String> = Vec::new();

    for (k, v) in map {
        match k.as_text() {
            Some("name") => name = v.as_text().unwrap_or_default().to_string(),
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
    Some(HandlerInfo { pattern, name, operations })
}

/// The handlers that are part of this peer's **composition** — everything the
/// listing returned, minus the live subscription set ([`SUBSCRIPTION_PREFIX`]).
pub fn installed(handlers: &[HandlerInfo]) -> Vec<&HandlerInfo> {
    handlers
        .iter()
        .filter(|h| !h.pattern.starts_with(SUBSCRIPTION_PREFIX))
        .collect()
}

/// Is `pattern` installed on this peer — and nothing about whether we may call
/// it. See [`supports`] for the question a surface should actually ask.
pub fn find<'a>(handlers: &'a [HandlerInfo], pattern: &str) -> Option<&'a HandlerInfo> {
    handlers.iter().find(|h| h.pattern == pattern)
}

/// ⭐ **The question a surface asks before offering an affordance:** does this
/// peer advertise this *operation* of this handler?
///
/// Operation-granular on purpose — a peer carrying a partial or older build of
/// an extension is distinguishable from one carrying none, which is what §0.1's
/// independence constraint requires and what a boolean *"has revision"* throws
/// away.
pub fn supports(handlers: &[HandlerInfo], pattern: &str, operation: &str) -> bool {
    find(handlers, pattern).is_some_and(|h| h.operations.iter().any(|op| op == operation))
}

/// A disagreement between what the registry **advertises** for a handler and
/// what that handler **declares** in `operations()`.
///
/// Two directions, and they are not the same defect:
/// - `unadvertised` — the handler has it, the registry does not say so. A
///   consumer reading the registry to decide what it may offer will hide a
///   working operation. `system/continuation:install` is here today, and it is
///   the only way to put a continuation in a tree.
/// - `phantom` — the registry says so, the handler does not have it. A consumer
///   offers an affordance that 404s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpDrift {
    pub pattern: String,
    pub unadvertised: Vec<String>,
    pub phantom: Vec<String>,
}

/// Compare one handler's advertised op list against its declared one.
/// `None` when they agree.
///
/// ⭐ **This is the derivation, and the derivation is the fix** (`AP77`/`AP82`):
/// `core/peer` already derives the op list correctly for *custom* handlers
/// (`h.operations()`) thirty lines above the hand-written literals it passes for
/// *extension* handlers. Nothing here needs a list of which handlers to check —
/// the caller walks the registered population.
pub fn op_drift(pattern: &str, advertised: &[String], declared: &[&str]) -> Option<OpDrift> {
    let unadvertised: Vec<String> = declared
        .iter()
        .filter(|d| !advertised.iter().any(|a| a == *d))
        .map(|d| (*d).to_string())
        .collect();
    let phantom: Vec<String> = advertised
        .iter()
        .filter(|a| !declared.iter().any(|d| d == a))
        .cloned()
        .collect();
    if unadvertised.is_empty() && phantom.is_empty() {
        return None;
    }
    Some(OpDrift { pattern: pattern.to_string(), unadvertised, phantom })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(pattern: &str, ops: &[&str]) -> HandlerInfo {
        HandlerInfo {
            pattern: pattern.to_string(),
            name: pattern.to_string(),
            operations: ops.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// A count is not a composition. The ten `system/sdk/subs/{nanos}` entries
    /// an active Worker arm carries are the live subscription set, not installed
    /// extensions — and they are the whole of the 34-vs-24 difference that read
    /// as two arms disagreeing about what was installed.
    #[test]
    fn the_live_subscription_set_is_not_part_of_a_composition() {
        let handlers = vec![
            info("system/revision", &["config"]),
            info("system/sdk/subs/1762000000000000001", &["notify"]),
            info("system/sdk/subs/1762000000000000002", &["notify"]),
            info("system/tree", &["get"]),
        ];
        let composition = installed(&handlers);
        assert_eq!(composition.len(), 2, "two handlers installed, two subscriptions: {composition:?}");
        assert!(
            composition.iter().all(|h| !h.pattern.starts_with("system/sdk/subs/")),
            "a subscription leaked into the composition: {composition:?}"
        );
        // And the trap stated as the arithmetic that caused it.
        assert_eq!(handlers.len(), 4, "the raw roster still counts them — which is why a COUNT answers nothing");
    }

    /// ⭐ **Operation-granular, because a partial install is the normal case
    /// under the independence constraint.** A peer carrying an older revision
    /// build that cannot `pull` must not be offered a follow affordance, and a
    /// boolean *"has revision"* cannot express that.
    #[test]
    fn a_surface_asks_for_an_operation_and_not_for_an_extension() {
        let handlers = vec![info("system/revision", &["config", "log", "checkout"])];
        assert!(supports(&handlers, "system/revision", "log"));
        assert!(
            !supports(&handlers, "system/revision", "pull"),
            "this peer's revision cannot follow another peer, and the listing says so"
        );
        assert!(
            !supports(&handlers, "system/history", "log"),
            "history is not installed here — revision being installed must not imply it"
        );
        // The independence constraint, as an assertion rather than a paragraph:
        // nothing in this module consults our own build.
        assert!(find(&handlers, "system/continuation").is_none());
    }

    /// The two directions of drift are different defects and must not merge: one
    /// hides a working operation, the other offers one that will 404.
    #[test]
    fn drift_names_which_direction_it_found() {
        assert_eq!(op_drift("system/tree", &["get".into(), "put".into()], &["get", "put"]), None);

        let d = op_drift(
            "system/continuation",
            &["abandon".into(), "advance".into(), "resume".into()],
            &["abandon", "advance", "install", "resume"],
        )
        .expect("a missing op is a drift");
        assert_eq!(d.unadvertised, vec!["install".to_string()]);
        assert!(d.phantom.is_empty(), "nothing was advertised that the handler lacks: {d:?}");

        let d = op_drift("system/x", &["ghost".into()], &[]).expect("an extra op is also a drift");
        assert_eq!(d.phantom, vec!["ghost".to_string()]);
        assert!(d.unadvertised.is_empty());
    }

    /// ⛔ **`decode_interface` must agree with the instrument it is standing in
    /// for.** It is a hand-rolled copy of a private `entity_sdk` function
    /// (`HandlerInfo::from_entity`), so the risk is not that it fails — it is
    /// that it drifts. This gates it against a registry entity built the way
    /// `core/peer`'s `bootstrap_handler` builds one.
    #[test]
    fn the_hand_rolled_registry_decode_reads_what_bootstrap_writes() {
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "name" => entity_ecf::text("revisions"),
            "operations" => entity_ecf::Value::Map(vec![
                (entity_ecf::text("log"), entity_ecf::Value::Map(vec![])),
                (entity_ecf::text("config"), entity_ecf::Value::Map(vec![])),
            ]),
            "pattern" => entity_ecf::text("system/revision")
        });
        let entity = Entity::new(entity_types::TYPE_HANDLER_INTERFACE, data).expect("interface entity");

        let decoded = decode_interface(&entity).expect("a well-formed interface decodes");
        assert_eq!(decoded.pattern, "system/revision");
        assert_eq!(decoded.name, "revisions");
        assert_eq!(decoded.operations, vec!["config".to_string(), "log".to_string()], "sorted, like the original");

        // A body with no `pattern` is not a handler — never a handler with an
        // empty name.
        let no_pattern = Entity::new(
            entity_types::TYPE_HANDLER_INTERFACE,
            entity_ecf::to_ecf(&entity_ecf::cbor_map! { "name" => entity_ecf::text("x") }),
        )
        .expect("entity");
        assert!(decode_interface(&no_pattern).is_none());
    }

    /// The cross-peer prefix is the one the default connection grant covers, and
    /// the trailing slash is what makes both halves of that true.
    #[test]
    fn the_cross_peer_prefix_is_the_one_the_default_grant_covers() {
        let prefix = registry_prefix("PEERX");
        assert_eq!(prefix, "/PEERX/system/handler/");
        assert!(prefix.ends_with('/'), "without this `system/tree:get` answers with an entity, not a listing");
        // `default_connection_grants` grants `system/tree:get` at
        // `system/handler/*`, and `matches_pattern`'s `prefix/*` is a SUBTREE
        // match — so the listing prefix and every multi-segment handler under it
        // are both inside the grant.
        assert!(entity_capability::matches_pattern(
            "/PEERX/system/handler/",
            "/PEERX/system/handler/*"
        ));
        assert!(entity_capability::matches_pattern(
            "/PEERX/system/handler/system/revision",
            "/PEERX/system/handler/*"
        ));
    }

    /// ⭐⭐ **The whole population, derived from BOTH sides — not the six we
    /// could read by hand.**
    ///
    /// Builds a real peer with this crate's feature set and compares the two
    /// independent expressions of *"what handlers does this peer have"*:
    ///
    /// 1. **dispatch** — `HandlerRegistry::patterns()`, each handler's own
    ///    `operations()`. What a call will actually reach.
    /// 2. **advertisement** — the interface entities under
    ///    `/{peer}/system/handler/`. What every composition read returns, local
    ///    or cross-peer, and the ONLY thing a stranger can see.
    ///
    /// This is the gate we told `entity-core-rust` to write (`K-21`,
    /// `ROUTING-2026-11-06-a`): running it ourselves is how *"we verified 6 of
    /// 24"* becomes a complete table, and it was a correction we owed them
    /// either way.
    ///
    /// ⛔ **Keyed on neither side's list and populated from both**, because a
    /// join is where this measurement goes wrong: the first draft built the
    /// lookup path out of `patterns()` — which returns **peer-qualified** keys
    /// (`/{pid}/system/revision`) — missed all 24 interface entities, found zero
    /// drift and **passed**. `AP85` in our own instrument, caught only because
    /// it printed the population it read. Both sides are therefore reduced to a
    /// bare pattern and the disagreement is reported in three directions.
    ///
    /// ⚠ **It asserts the SHAPE of the answer, not a count.** A handler count
    /// moves with every feature flag and with the live subscription set; pinning
    /// one here would make this a tripwire for build knobs instead of for drift.
    #[test]
    fn the_registry_advertises_what_every_handler_declares() {
        use entity_peer::{PeerBuilder, PeerConfig};
        use std::collections::BTreeMap;

        let peer = PeerBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([7u8; 32]))
            .config(PeerConfig::default())
            .build()
            .expect("a default peer builds");
        let shared = peer.shared();
        let pid = shared.peer_id.to_string();
        let qualifier = format!("/{pid}/");

        // Side 1 — DISPATCH. The population is whatever this build registered;
        // no list is kept here, because a list here goes blind the day a feature
        // is enabled (`AP77`).
        let mut dispatchable: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for qualified in shared.handler_registry.patterns() {
            let bare = qualified.strip_prefix(&qualifier).unwrap_or(&qualified).to_string();
            if bare.starts_with(SUBSCRIPTION_PREFIX) {
                continue;
            }
            let handler = shared
                .handler_registry
                .get(&qualified)
                .expect("a pattern from patterns() resolves");
            let mut ops: Vec<String> = handler.operations().iter().map(|s| s.to_string()).collect();
            ops.sort();
            dispatchable.insert(bare, ops);
        }
        assert!(
            dispatchable.len() > 10,
            "a default peer should register the system handlers; got {dispatchable:?}"
        );

        // Side 2 — ADVERTISEMENT. Read exactly the way a consumer reads it: the
        // interface entities under the registry subtree, decoded by `pattern`.
        let mut advertised: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in shared.location_index.list(&registry_prefix(&pid)) {
            let Some(hash) = shared.location_index.get(&entry.path) else { continue };
            let Some(entity) = shared.content_store.get(&hash) else { continue };
            let Some(info) = decode_interface(&entity) else { continue };
            advertised.insert(info.pattern, info.operations);
        }
        assert!(
            !advertised.is_empty(),
            "the registry subtree decoded to nothing — the join is broken again, not the kernel"
        );

        let mut drifts: Vec<OpDrift> = Vec::new();
        let mut dispatch_only: Vec<&String> = Vec::new();
        let mut advertised_only: Vec<&String> = Vec::new();
        for (pattern, declared) in &dispatchable {
            match advertised.get(pattern) {
                None => dispatch_only.push(pattern),
                Some(adv) => {
                    let declared_refs: Vec<&str> = declared.iter().map(String::as_str).collect();
                    if let Some(d) = op_drift(pattern, adv, &declared_refs) {
                        drifts.push(d);
                    }
                }
            }
        }
        for pattern in advertised.keys() {
            if !dispatchable.contains_key(pattern) {
                advertised_only.push(pattern);
            }
        }

        // The measurement, printed whether or not it asserts — a later session
        // reading a green run should still be able to see the population.
        eprintln!(
            "[composition] dispatchable={} advertised={}",
            dispatchable.len(),
            advertised.len()
        );
        eprintln!("[composition] registered but NOT advertised: {dispatch_only:?}");
        eprintln!("[composition] advertised but NOT registered: {advertised_only:?}");
        for d in &drifts {
            eprintln!(
                "[composition] DRIFT {} — unadvertised: {:?} · phantom: {:?}",
                d.pattern, d.unadvertised, d.phantom
            );
        }

        // ⭐⭐ **ZERO, and the list below is empty because `K-21` IS FIXED** —
        // `entity-core-rust` `79f333b`, re-measured here against their `35a098b`.
        //
        // The history is worth four lines, because it is the whole argument for
        // deriving a population instead of checking the handlers you cared about:
        //
        // | reading | drifted handlers |
        // |---|---|
        // | by hand, 6 of 24, routed as `K-21` | **2** |
        // | derived, 24 of 24 — this test, at `174a718` | **5** |
        // | their own derivation, 26 of 26 | ⭐ **5 — the same five** |
        // | after their fix (`bootstrap_registered` reads the registered handler) | ✅ **0** |
        //
        // Two seats derived the population independently and agreed exactly:
        // `continuation:install` · `revision:{fetch-diff,pull}` ·
        // `capability:configure` · `network:check-reachability` ·
        // `registry/peer-issued:{approve-request,deny-request}`. Their gate is
        // `core/peer/tests/handler_manifests_advertise_what_dispatches.rs`.
        //
        // ⛔ **This test is NOT redundant with theirs, and the difference is why
        // it stays.** Theirs holds the kernel's own default build; this one holds
        // **our** feature closure — a different set of 24 handlers, and the one a
        // consumer surface here will actually read. ⇒ **a pattern appearing here
        // is a fresh `AP82` and needs routing, not an exemption.**
        assert!(
            drifts.is_empty(),
            "a handler advertises an op list that disagrees with its own `operations()`. \
             `K-21` was fixed at `entity-core-rust` `79f333b` and this has been empty since, \
             so this is a NEW instance of `AP82` — in our feature closure, which their gate \
             does not cover — and it needs routing rather than an exemption: {drifts:?}"
        );

        // ⛔⛔ **And the third direction, which is worse than a drifted op list:
        // the two expressions do not even agree on the PATTERN.** `system/content`
        // and `system/type/constraint` are registered for dispatch under a bare
        // key and advertised with a `/*` suffix, so a consumer that reads the
        // composition and then dispatches what it found gets a 404 — and one that
        // asks *"is `system/content` installed"* is told no by a peer that has it.
        // `system/protocol/connect` is advertised with nothing registered behind
        // that key at all.
        //
        // Recorded with the same "delete, do not widen" rule. ⚠ Not asserted as a
        // defect of the kernel's *dispatch* — resolution may well be
        // suffix-tolerant; what is measured here is that **the advertisement a
        // stranger reads and the key a call needs are different strings.**
        assert_eq!(
            dispatch_only.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            vec!["system/content", "system/type/constraint"],
            "the set of handlers that are dispatchable and invisible to every composition \
             read has changed — re-route `K-21`b with the new table"
        );
        assert_eq!(
            advertised_only.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            vec!["system/content/*", "system/protocol/connect", "system/type/constraint/*"],
            "the set of advertised-but-unregistered patterns has changed — same packet"
        );
    }
}
