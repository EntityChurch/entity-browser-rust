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
//! | we hold a local `PeerContext` (Direct in-process · a Worker peer, via the proxy) | `EntitySDK::discover_handler_bindings` | the roster, **and nothing about refusal** |
//! | we do not (**the Tauri backend peer** · any WebRTC remote) | [`crate::adapters::entity::remote_read`] over [`registry_prefix`] | the roster **and** the 403/404 split |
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
//! ## ⭐⭐ `K-21`a was OURS, and `K-28` closed the half that was theirs
//!
//! For one day this module carried a warning that *"the two expressions
//! disagree on the PATTERN"* — `system/content` and `system/type/constraint`
//! registered under a bare key and advertised as `…/*` — and told callers not to
//! key an affordance on them. **Both halves of that are now resolved, and they
//! resolved differently:**
//!
//! - **The disagreement was our JOIN, not their registry.** Core §6.6 makes the
//!   `pattern` field advertisement-only glob notation that *"the dispatcher does
//!   not interpret"*; the key is the path the manifest is **bound** at. Joined
//!   on the path, the two populations agree exactly — 24 dispatchable, 25
//!   advertised, zero invisible. We had pinned our own join's artifact as a
//!   finding about their tree. `entity-core-rust` caught it in their gate first
//!   and told us ours probably had it too; it did.
//! - **But the local arm could not follow the rule**, because
//!   `EntitySDK::discover_handlers` returns `HandlerInfo` alone and throws the
//!   binding away. Routed as `K-28`; they built
//!   `discover_handler_bindings()` (`6aaae7e`), and every lookup here now takes
//!   a [`Bindings`] rather than a bare roster.
//!
//! ⇒ **a gate can pin a defect that is only its own join**, and it reads as a
//! standing finding about somebody else's tree for as long as nobody re-derives
//! it. `system/protocol/connect` is the one real asymmetry and it is specified
//! (§4.7: the session answers `connect` frames, so it has a manifest and no
//! dispatcher entry).
//!
//! **The Worker arm caught up at `K-29`** (`entity-core-rust` `beb1324`,
//! PROTOCOL_VERSION=14): `WireHandlerInfo` carries the binding, filled by the
//! host from `discover_handler_bindings()`. Until then
//! `Peers::discover_handler_bindings_async` refused on that arm rather than
//! hand back a pattern-keyed roster that would be wrong in exactly the two
//! cases this module exists to get right.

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

/// ⭐ **`K-22` LANDED, so the hand-rolled decode is gone.**
/// `entity_sdk::HandlerInfo::from_entity` is `pub` as of `entity-core-rust`
/// `d6db171` and is what `discover_handlers` itself calls — so the cross-peer
/// registry read and the local instrument now decode through **one** function
/// and can no longer drift. Our copy and its drift gate are deleted; the grep
/// that was `decode_interface` is now `HandlerInfo::from_entity`.
///
/// It was `K-17`'s shape a fourth time (content: readable by hash, not writable ·
/// `host/filesystem`: writable, not readable · revision: typed for one arm only · the
/// handler registry: decodable locally, not remotely) and all four are now
/// closed.
///
/// ⛔⛔ **But `HandlerInfo.pattern` IS NOT THE DISPATCH KEY, and that is the
/// half of `K-21`a we had backwards.** Core §6.6: a manifest *"MAY carry
/// advertisement-only glob notation in their `pattern` field … but the
/// dispatcher does not interpret this field — the registration path at which the
/// `system/handler` entity is bound is the literal prefix."* So the key a call
/// resolves through is the **binding path**, minus `/{peer}/system/handler/`,
/// and the `pattern` field is advertisement. Two handlers in a default build
/// differ between the two (`system/content`, `system/type/constraint`), and we
/// had pinned that difference as a defect.
/// ⇒ **anything asking *is X installed* must join on the PATH** — see
/// [`by_binding_path`], and the warning on [`find`].
///
/// `K-28` is open on the remaining half: `EntitySDK::discover_handlers` returns
/// only `HandlerInfo`, so the **local** arm throws the binding path away and a
/// consumer there cannot follow §6.6's rule at all.
pub fn by_binding_path(peer_id: &str, path: &str, entity: &Entity) -> Option<(String, HandlerInfo)> {
    let info = HandlerInfo::from_entity(entity)?;
    let bare = path.strip_prefix(&registry_prefix(peer_id))?;
    if bare.is_empty() {
        return None;
    }
    Some((bare.to_string(), info))
}

/// ⭐ **A peer's composition as the DISPATCHER sees it: binding key → manifest.**
///
/// The key is the path the manifest is bound at, minus
/// `/{peer}/system/handler/` — which is the key a call resolves through (core
/// §6.6, `GUIDE-EXTENSION-DEVELOPMENT` §4.9). Produced by
/// [`by_binding_path`] over a cross-peer registry read, or by
/// `EntitySDK::discover_handler_bindings` on a peer we hold a context for
/// (`entity-core-rust` `6aaae7e`, `K-28`).
///
/// ⛔ **Every lookup in this module takes one of these and nothing takes a
/// bare `&[HandlerInfo]` any more.** That is the type system carrying
/// `K-21`a's lesson: a roster that has lost its binding paths cannot answer
/// *is X installed* at all, and the shape that could silently try is gone.
pub type Bindings = Vec<(String, HandlerInfo)>;

/// The handlers that are part of this peer's **composition** — everything the
/// listing returned, minus the live subscription set ([`SUBSCRIPTION_PREFIX`]).
///
/// Filtered on the **binding**, not the pattern: a subscription's manifest is
/// bound at `system/sdk/subs/{nanos}` and that is what makes it recognizable.
pub fn installed(bindings: &[(String, HandlerInfo)]) -> Vec<&(String, HandlerInfo)> {
    bindings
        .iter()
        .filter(|(binding, _)| !binding.starts_with(SUBSCRIPTION_PREFIX))
        .collect()
}

/// Is `binding` installed on this peer — and nothing about whether we may call
/// it. See [`supports`] for the question a surface should actually ask.
///
/// ⭐⭐ **`K-28` LANDED, so this joins on the BINDING and the trap is closed.**
/// It used to compare against the manifest's `pattern` field, which core §6.6
/// makes advertisement-only glob notation that *"the dispatcher does not
/// interpret"* — so `find(…, "system/content")` answered **`None` on a peer
/// that has it**, as `entity-core-rust` put it closing `K-21`a. Two handlers in
/// a default build differ between the two spellings (`system/content`,
/// `system/type/constraint`), and `B-120`'s `content:try` is one of them, so
/// this was a latent trap wired to go off at the next surface.
///
/// The fix is the **type**, not the care: there is no overload taking a bare
/// roster, so a caller cannot reach the wrong join by accident
/// (`EntitySDK::discover_handler_bindings`, their `6aaae7e`).
pub fn find<'a>(bindings: &'a [(String, HandlerInfo)], binding: &str) -> Option<&'a HandlerInfo> {
    bindings.iter().find(|(b, _)| b == binding).map(|(_, info)| info)
}

/// ⭐ **The question a surface asks before offering an affordance:** does this
/// peer carry this *operation* of the handler bound at `binding`?
///
/// Operation-granular on purpose — a peer carrying a partial or older build of
/// an extension is distinguishable from one carrying none, which is what §0.1's
/// independence constraint requires and what a boolean *"has revision"* throws
/// away.
///
/// ⚠ **The op list is still the manifest's**, so this remains an
/// *advertisement* reading on the operation axis even though the handler axis
/// is now the dispatch key. [`op_drift`] is the instrument for that second
/// axis, and it reports **zero** across our whole feature closure
/// (`the_registry_advertises_what_every_handler_declares`) — which is what
/// makes an advertised op list trustworthy today, and a measurement that has to
/// keep being re-run rather than a property.
pub fn supports(bindings: &[(String, HandlerInfo)], binding: &str, operation: &str) -> bool {
    find(bindings, binding).is_some_and(|h| h.operations.iter().any(|op| op == operation))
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

    /// A binding whose manifest advertises the same spelling — the ordinary
    /// case, 22 of the 24 handlers in our feature closure.
    fn info(binding: &str, ops: &[&str]) -> (String, HandlerInfo) {
        advertised_as(binding, binding, ops)
    }

    /// ⭐ A binding whose manifest advertises a **different** spelling — the
    /// §6.6 case, and the one `K-21`a got backwards. `system/content` and
    /// `system/type/constraint` are both this on a default build.
    fn advertised_as(binding: &str, pattern: &str, ops: &[&str]) -> (String, HandlerInfo) {
        (
            binding.to_string(),
            HandlerInfo {
                pattern: pattern.to_string(),
                name: binding.to_string(),
                operations: ops.iter().map(|s| s.to_string()).collect(),
            },
        )
    }

    /// A count is not a composition. The ten `system/sdk/subs/{nanos}` entries
    /// an active Worker arm carries are the live subscription set, not installed
    /// extensions — and they are the whole of the 34-vs-24 difference that read
    /// as two arms disagreeing about what was installed.
    #[test]
    fn the_live_subscription_set_is_not_part_of_a_composition() {
        let bindings = vec![
            info("system/revision", &["config"]),
            info("system/sdk/subs/1762000000000000001", &["notify"]),
            info("system/sdk/subs/1762000000000000002", &["notify"]),
            info("system/tree", &["get"]),
        ];
        let composition = installed(&bindings);
        assert_eq!(composition.len(), 2, "two handlers installed, two subscriptions: {composition:?}");
        assert!(
            composition.iter().all(|(b, _)| !b.starts_with("system/sdk/subs/")),
            "a subscription leaked into the composition: {composition:?}"
        );
        // And the trap stated as the arithmetic that caused it.
        assert_eq!(bindings.len(), 4, "the raw roster still counts them — which is why a COUNT answers nothing");
    }

    /// ⭐ **Operation-granular, because a partial install is the normal case
    /// under the independence constraint.** A peer carrying an older revision
    /// build that cannot `pull` must not be offered a follow affordance, and a
    /// boolean *"has revision"* cannot express that.
    #[test]
    fn a_surface_asks_for_an_operation_and_not_for_an_extension() {
        let bindings = vec![info("system/revision", &["config", "log", "checkout"])];
        assert!(supports(&bindings, "system/revision", "log"));
        assert!(
            !supports(&bindings, "system/revision", "pull"),
            "this peer's revision cannot follow another peer, and the listing says so"
        );
        assert!(
            !supports(&bindings, "system/history", "log"),
            "history is not installed here — revision being installed must not imply it"
        );
        // The independence constraint, as an assertion rather than a paragraph:
        // nothing in this module consults our own build.
        assert!(find(&bindings, "system/continuation").is_none());
    }

    /// ⭐⭐⭐ **`K-28`'s consumer half, and the case `entity-core-rust`'s own
    /// row could not cover:** a lookup resolves a handler whose advertised
    /// `pattern` DIFFERS from the binding it is bound at — and is **not**
    /// resolved by the advertised spelling.
    ///
    /// Their `-11-a` §5 states the limit plainly: *"the SDK's test peer
    /// bootstraps neither handler whose pattern differs from its binding, so our
    /// row checks the population, uniqueness and order, not the two keys
    /// diverging. Your feature closure has both."* It does — `system/content`
    /// and `system/type/constraint` — so this is the row that owes the
    /// divergence, and it is built out of the exact two spellings a default
    /// build produces.
    ///
    /// ⛔ **Falsified** by reverting [`find`] to `h.pattern == binding`: the
    /// first two assertions swap, which is precisely the live defect
    /// `B-120`'s `content:try` would have hit.
    #[test]
    fn a_lookup_resolves_the_binding_and_refuses_the_advertised_glob() {
        let bindings = vec![
            advertised_as("system/content", "system/content/*", &["get", "put", "try"]),
            advertised_as("system/type/constraint", "system/type/constraint/*", &["check"]),
            info("system/revision", &["config", "fetch", "pull"]),
        ];

        // The question a surface actually asks, on the pattern that used to lie.
        assert!(
            supports(&bindings, "system/content", "try"),
            "`B-120`'s affordance is offered by a peer that has it — this is the assertion that \
             was false before `K-28`"
        );
        assert!(
            !supports(&bindings, "system/content/*", "try"),
            "the advertised glob must NOT resolve: it is not a key anything dispatches on, and \
             accepting it would make both spellings work and hide which one is real"
        );
        assert!(supports(&bindings, "system/type/constraint", "check"));

        // ⚠ And the advertisement is still carried, unaltered — it is the op
        // list's source and a `pattern` we silently rewrote to match the binding
        // would make `op_drift` compare a value against itself.
        assert_eq!(
            find(&bindings, "system/content").map(|h| h.pattern.as_str()),
            Some("system/content/*"),
            "the manifest's own `pattern` is kept as authored"
        );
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

    /// ⭐⭐ **The join is the PATH, and the `pattern` field is allowed to
    /// disagree with it** — core §6.6. Built the way `core/peer`'s
    /// `bootstrap_handler` builds one, with the glob notation §6.6 permits, so
    /// this is the exact entity that produced `K-21`a's false finding.
    ///
    /// **Falsified** by making [`by_binding_path`] return `info.pattern` as the
    /// key: the first assertion reds with `system/content/*`.
    #[test]
    fn the_registry_join_is_the_binding_path_and_not_the_advertised_pattern() {
        let data = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "name" => entity_ecf::text("content"),
            "operations" => entity_ecf::Value::Map(vec![
                (entity_ecf::text("put"), entity_ecf::Value::Map(vec![])),
                (entity_ecf::text("get"), entity_ecf::Value::Map(vec![])),
            ]),
            // The advertisement-only glob §6.6 permits. The dispatcher never
            // reads this field.
            "pattern" => entity_ecf::text("system/content/*")
        });
        let entity = Entity::new(entity_types::TYPE_HANDLER_INTERFACE, data).expect("interface entity");

        let (bare, info) = by_binding_path("PEERX", "/PEERX/system/handler/system/content", &entity)
            .expect("a well-formed interface at a registry path decodes");
        assert_eq!(bare, "system/content", "the dispatch key is the binding path");
        assert_eq!(info.pattern, "system/content/*", "…and the advertisement is kept as authored");
        assert_eq!(info.name, "content");
        assert_eq!(info.operations, vec!["get".to_string(), "put".to_string()], "sorted by the SDK");

        // A body with no `pattern` is not a handler — never a handler with an
        // empty name. (The SDK's own decode decides this; asserted here because
        // the registry walk relies on it to skip malformed entities.)
        let no_pattern = Entity::new(
            entity_types::TYPE_HANDLER_INTERFACE,
            entity_ecf::to_ecf(&entity_ecf::cbor_map! { "name" => entity_ecf::text("x") }),
        )
        .expect("entity");
        assert!(by_binding_path("PEERX", "/PEERX/system/handler/x", &no_pattern).is_none());

        // ⚠ And a path outside the registry subtree is not a handler either —
        // otherwise a stray entity elsewhere in the tree would join as one.
        assert!(
            by_binding_path("PEERX", "/PEERX/files/abc/.folder", &entity).is_none(),
            "a path outside `/{{peer}}/system/handler/` must not produce a composition entry"
        );
    }

    /// ⭐⭐⭐ **`K-28` END TO END on a REAL Direct peer, through the router a
    /// surface actually calls** — `Peers::discover_handler_bindings_async`, over
    /// `EntitySDK::discover_handler_bindings` (`entity-core-rust` `6aaae7e`).
    ///
    /// The row above asserts the join on a hand-built entity; this one asserts
    /// that the **product's own road** to it exists and answers, on this
    /// crate's feature closure. ⛔ **Both are needed and neither substitutes**
    /// (`AP94`: *end to end* from a gate is about the module) — the first can
    /// pass with no SDK call wired at all, and the second cannot say which key
    /// the join used if the two spellings happen to agree.
    ///
    /// ⚠ **It asserts a divergent PAIR exists and not a count**, for the same
    /// reason the drift row does: the population moves with every feature flag.
    #[tokio::test]
    async fn the_direct_arm_answers_a_binding_keyed_composition_read() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        let bindings = peers
            .discover_handler_bindings_async(&pid)
            .await
            .expect("the Direct arm holds a PeerContext, so this is answerable");

        let composition = installed(&bindings);
        assert!(
            composition.len() > 10,
            "a default peer registers the system handlers; got {composition:?}"
        );

        // ⭐ The divergence, read off a real build rather than a fixture — the
        // case their own row states it cannot cover.
        let divergent: Vec<(&str, &str)> = composition
            .iter()
            .filter(|(binding, info)| &info.pattern != binding)
            .map(|(binding, info)| (binding.as_str(), info.pattern.as_str()))
            .collect();
        assert!(
            !divergent.is_empty(),
            "no handler in this build advertises a pattern differing from its binding, so this \
             row is no longer measuring `K-28`'s point. If §6.6's glob notation has gone out of \
             use that is good news and this row should be retired deliberately — not left \
             passing vacuously"
        );
        eprintln!("[composition] binding ≠ pattern: {divergent:?}");

        // And the whole reason the key matters: the affordance question is
        // answered YES on the diverging handler.
        let (binding, pattern) = divergent[0];
        assert!(
            find(&bindings, binding).is_some(),
            "the binding `{binding}` is not resolvable by its own key"
        );
        assert!(
            find(&bindings, pattern).is_none(),
            "the advertised spelling `{pattern}` resolved — it is not a dispatch key, and a \
             lookup accepting it would make the wrong join look correct"
        );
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
    #[tokio::test(flavor = "current_thread")]
    async fn the_registry_advertises_what_every_handler_declares() {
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

        // Side 2 — ADVERTISEMENT. Read the way a consumer reads it: the
        // interface entities under the registry subtree.
        //
        // ⭐⭐ **Joined on the BINDING PATH, not on the `pattern` field** — core
        // §6.6, and the correction `entity-core-rust` sent closing `K-21`a. The
        // glob in a `pattern` field is advertisement the dispatcher never reads,
        // so joining on it reports `system/content` and `system/type/constraint`
        // as mismatches **for good**, which is exactly what this test used to
        // pin as a defect below.
        let mut advertised: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in shared.location_index.list(&registry_prefix(&pid)) {
            let Some(hash) = shared.location_index.get(&entry.path) else { continue };
            let Some(entity) = shared.content_store.load(&hash).await.expect("a registry entity reads") else {
                continue;
            };
            let Some((bare, info)) = by_binding_path(&pid, &entry.path, &entity) else { continue };
            if bare.starts_with(SUBSCRIPTION_PREFIX) {
                continue;
            }
            advertised.insert(bare, info.operations);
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

        // ⭐⭐ **`K-21`a IS WITHDRAWN, and this is where it was wrong.**
        //
        // This block used to pin `dispatch_only == ["system/content",
        // "system/type/constraint"]` and `advertised_only ==
        // ["system/content/*", "system/protocol/connect",
        // "system/type/constraint/*"]`, and called the first two *"dispatchable
        // and invisible to every composition read"*. They were never invisible:
        // we were joining on the manifest's `pattern` FIELD, which core §6.6
        // makes advertisement-only glob notation that *"the dispatcher does not
        // interpret"*, while the real key is the path the manifest is bound at
        // (`GUIDE-EXTENSION-DEVELOPMENT` §4.9). Joined on the path, the two
        // populations agree exactly.
        //
        // ⇒ **a gate can pin a defect that is only its own join**, and it reads
        // as a standing finding about somebody else's tree for as long as nobody
        // re-derives it. `entity-core-rust` caught this in their own gate first
        // and told us ours probably had it too (their `-10-e` §3); it did.
        assert!(
            dispatch_only.is_empty(),
            "a handler is dispatchable with no manifest under its binding path — this is a real \
             registry hole now that the join is on the path, not the `pattern` field: \
             {dispatch_only:?}"
        );

        // `system/protocol/connect` is the one real asymmetry and it is
        // specified: the session answers `connect` frames (§4.7), so it has a
        // manifest and no dispatcher entry. **Named, so it cannot quietly
        // outlive its reason** — if it stops being advertised this reds, which
        // is the direction that would matter.
        assert_eq!(
            advertised_only.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            vec!["system/protocol/connect"],
            "the advertised-but-unregistered set is no longer just `connect`. A new entry here \
             is a manifest bound at a path nothing dispatches, which IS a defect — and \
             `connect` going missing is also one"
        );
    }
}
