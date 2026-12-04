//! **B16** — the static registry emitter: `entitychurchregistry.org` as files.
//!
//! `EXTENSION-REGISTRY` §7.4 says it outright — *"No live registry peer is
//! required at any step — the registry is itself a coral reef (a static
//! publisher in dormancy)."* This is that, emitted. A registry publishes
//! `name → peer-id` bindings signed by its own key; a consumer pins **only the
//! registry's peer-id**, resolves a name to a peer-id, and then walks *that*
//! peer's signed root for the content. Two hops, one pin, nothing live.
//!
//! **Naming and content are the same operation at different keys.** A registry
//! tree is an ordinary tree: the emitter below is the content emitter with
//! `system/registry/binding/…` in place of `sites/…`, and it signs a root with
//! the same [`RootProjector`]. That is why B16 needed no second mechanism.
//!
//! ## What is committed, and by what
//!
//! | artifact | key | authenticated by |
//! |---|---|---|
//! | binding body | `system/registry/binding/{hash}` | its content address |
//! | by-name index | `system/registry/binding/by-name/{norm}` | the binding's own signature |
//! | §5.2 signature | `system/signature/{binding-hash}` | the registry key |
//! | identity entity | (hash only) | its content address |
//!
//! **The association is committed by the per-binding signature, not by the
//! index.** Arch ruled this (`PROPOSAL-REGISTRY-NAME-ASSOCIATION-AND-THE-HOSTILE-HOST`
//! §4, 2026-08-18): the signature covers a body carrying `name`, so
//! `sig(R, {name, target_peer_id})` **is** the commitment. The finding we routed
//! (F1) was that resolvers *discard* it — they read the binding hash out of the
//! host-served by-name pointer and never compare `binding.name` to the name
//! asked for. Nothing an emitter can do fixes that; it is a resolver check, owed
//! by the three engines. We publish the commitment correctly and say so.
//!
//! A signed root is emitted anyway (arch ruled it **SHOULD**, not MUST): it costs
//! ~+4.7% over the leaves, and it is what makes a *withheld* revocation surface
//! as a broken walk rather than as an absence.
//!
//! ## `ttl` is not optional here
//!
//! §6a.4 permits `ttl: null`, and arch's D3 makes non-null a MUST for
//! `peer-issued` — because a null-TTL binding whose revocation a hostile origin
//! **withholds is permanently unrevokable** (our F2, and the reason the stated
//! *"bounded by ttl + revocation"* bound is void). `issued_at + ttl` is the one
//! check on this path a hostile byte-server cannot influence. This emitter
//! therefore has no way to express a null TTL — not a flag with a default, an
//! absence of the flag.

#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use entity_hash::Hash;
use entity_registry::data::{BindingData, KIND_PEER_ISSUED};
use entity_registry::{by_name_pointer_path, signature_pointer_path};

use super::paths::NAMES_LIST_PATH;
use super::signed_root::{RootProjector, SignedRootReport};

/// Default binding lifetime: 30 days, **in milliseconds**. Long enough that a
/// registry is not a weekly chore, short enough to bound a withheld revocation
/// to something an operator can state. See the module docs — this is a real
/// bound, not a formality.
///
/// **The unit is not cosmetic, and it is not documented anywhere obvious.**
/// `peer_issued::resolve_one` checks `issued_at + ttl <= now_ms()`, so
/// `issued_at` and `ttl` are milliseconds. Emitting seconds produces a binding
/// that is *always* expired — resolvable in no test that uses a real clock, and
/// silently dead in production. Found by running it, not by reading §6a.
pub const DEFAULT_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// One `name → peer-id` binding to issue.
#[derive(Debug)]
pub struct BindingSpec {
    pub name: String,
    pub target_peer_id: String,
    /// Where that peer's static publish is served — becomes the binding's
    /// `transports` entry. See [`http_poll_profile`] for why this is what turns
    /// a resolution into a fetchable thing.
    ///
    /// **Required** (arch D10): `None` is refused by [`emit_registry`] before
    /// anything is written. It stays an `Option` because the CLI parses
    /// `NAME=PEER_ID` and `NAME=PEER_ID@ORIGIN` into the same shape, and the
    /// refusal reports every missing one at once rather than the first.
    pub origin: Option<String>,
}

/// What a registry publish emitted.
#[derive(Debug)]
pub struct RegistryReport {
    pub registry_peer_id: String,
    pub bindings: Vec<IssuedBinding>,
    pub ttl_ms: u64,
    pub root: SignedRootReport,
}

/// One binding this emission issued.
///
/// Carries the **binding hash** as well as the name and target because the
/// `system/tree/listing` artifact (§6.5.3.1) names each entry's hash — the text
/// form it replaced could only carry the name, which is why this was a tuple.
#[derive(Debug, Clone)]
pub struct IssuedBinding {
    pub name: String,
    pub target_peer_id: String,
    pub binding_hash: Hash,
}

/// Emit a static registry origin into `dir`.
///
/// `issued_at_ms` and `ttl_ms` are **milliseconds** (see [`DEFAULT_TTL_MS`]),
/// taken from the caller rather than read here — so a test can pin the clock and
/// a publish cannot silently depend on the clock of whatever box ran it.
pub fn emit_registry(
    dir: &Path,
    keypair: entity_crypto::Keypair,
    bindings: &[BindingSpec],
    ttl_ms: u64,
    issued_at_ms: u64,
) -> Result<RegistryReport, String> {
    if bindings.is_empty() {
        return Err("a registry with no bindings names nothing".into());
    }
    if ttl_ms == 0 {
        return Err("ttl must be non-zero: a binding that expires on issue names nothing, and \
                    a null/zero ttl is what makes a withheld revocation permanent"
            .into());
    }
    // **arch D10** (`PROPOSAL-REGISTRY-NAME-ASSOCIATION-AND-THE-HOSTILE-HOST`,
    // 2026-08-18): a `peer-issued` binding MUST carry non-empty `transports`.
    // Our own F6, confirmed — §4.1.2 promises a §6.5 transport-resolution
    // fall-through that has no static counterpart, because §6.5.4 makes profile
    // discovery out-of-band in v1. So for a statically published target there is
    // nothing to fall through TO: the binding resolves, and the consumer holds a
    // peer-id it cannot reach.
    //
    // Refused **before anything is written**, and refused rather than warned:
    // a warning on stdout is not a bound, and the operator who can fix this is
    // the one running the emitter. The §4.1.2 pin carve-out is untouched — a pin
    // is the user's own assertion, so reaching the peer is the user's problem.
    let no_transport: Vec<&str> = bindings
        .iter()
        .filter(|b| b.origin.is_none())
        .map(|b| b.name.as_str())
        .collect();
    if !no_transport.is_empty() {
        return Err(format!(
            "every peer-issued binding must carry an origin (arch D10) — {} name(s) have none: \
             {}. Use --bind=NAME=PEER_ID@ORIGIN; a binding with no transports resolves to a \
             peer-id the consumer has no way to reach",
            no_transport.len(),
            no_transport.join(", ")
        ));
    }

    // **The target must be a peer-id (audit F9), refused in the same place and
    // the same style as D10 above.** Nothing checked this, so a typo became a
    // *signed* binding naming a target that is not a peer at all — found by
    // making one: `--bind=example.test=foundation@…` (a slug where the id
    // belonged) emitted happily, and the only symptom arrived at the far end of
    // the chain as *"the named peer-id carries no public key"* on a stranger's
    // machine. The registry operator, the one person who can fix it, saw nothing.
    //
    // `PeerId::validate` is the right line and not a stricter one: it accepts
    // BOTH Ed25519 forms, so a legacy SHA-256-form target — which our own
    // consumer cannot pin without an out-of-band key, but which is a perfectly
    // legal binding another consumer can use — is still issuable. What is
    // refused is a string that is not a peer-id in any form.
    let bad_target: Vec<String> = bindings
        .iter()
        .filter_map(|b| {
            entity_crypto::PeerId::from(b.target_peer_id.clone())
                .validate()
                .err()
                .map(|e| format!("{} → {:?} ({e})", b.name, b.target_peer_id))
        })
        .collect();
    if !bad_target.is_empty() {
        return Err(format!(
            "{} binding(s) name a target that is not a peer-id: {}. A registry signs \
             name → peer-id; signing a name → typo produces a binding whose only symptom is a \
             resolver failure on someone else's machine",
            bad_target.len(),
            bad_target.join("; ")
        ));
    }

    let mut root = RootProjector::new(keypair)?;
    let rid = root.peer_id().to_string();

    // The signer's identity entity. `verify_signed_by_registry` resolves the
    // registry's public key from it, so a projection without it publishes
    // signatures that verify nothing.
    root.publish_identity()?;

    let mut issued = Vec::new();
    for spec in bindings {
        let name = normalized(&spec.name);
        // §6.3 name-path safety, at the emitter, where a human can fix it: a
        // name carrying `/` or a control char makes the by-name key ambiguous
        // with the path structure it is written into.
        entity_registry::data::validate_name_safety(&name)
            .map_err(|e| format!("name {:?}: {e}", spec.name))?;
        let binding = BindingData {
            name: name.clone(),
            kind: KIND_PEER_ISSUED.into(),
            target_peer_id: spec.target_peer_id.clone(),
            // **D8: a bare `system/hash`, never an inline map** (`EXTENSION-REGISTRY`
            // §3, v1.21). The profile travels as a reference into our OWN
            // published namespace, which is what makes D8a's serving obligation
            // meaningful — and what we gain is not bookkeeping: the profile now
            // arrives carrying its **entity type**, so a consumer runs
            // `EXTENSION-NETWORK` §6.5.1a D5's fail-closed `transport_type` check
            // against a typed entity instead of trusting an unsigned inner field.
            transports: transports_for(dir, &rid, &mut root, spec)?,
            issued_at: issued_at_ms,
            // Non-null, always — see the module docs (arch D3).
            ttl: Some(ttl_ms),
            supersedes: None,
            issuer_attestation: None,
            metadata: None,
        };
        let entity = binding.to_entity().map_err(|e| format!("binding {name} encodes: {e:?}"))?;
        let binding_hash = entity.content_hash;

        // §6a.3: the body at its content-addressed key…
        write_entity(dir, &rid, &body_key(&binding_hash), &entity)?;
        root.record(&rid, &body_key(&binding_hash), &entity);

        // …and the by-name index pointing at it. One entity, two keys.
        let by_name = rel(&rid, &by_name_pointer_path(&rid, &name));
        write_pointer(dir, &rid, &by_name, &binding_hash)?;
        root.record_hash(&rid, &by_name, binding_hash);

        // §5.2: the authenticating signature at the invariant pointer. THIS is
        // the commitment to `name → target_peer_id` — the body it covers carries
        // both.
        let (signature, signer) = root.sign_detached(&binding_hash);
        // No `algorithm`: deleted upstream (F174) — the signature does not
        // cover it, and the signer's identity entity binds the real key type.
        let sig = entity_types::SignatureData {
            target: binding_hash,
            signer,
            signature,
        };
        let sig_entity = sig.to_entity().map_err(|e| format!("signature encodes: {e:?}"))?;
        let sig_key = rel(&rid, &signature_pointer_path(&rid, &binding_hash));
        write_entity(dir, &rid, &sig_key, &sig_entity)?;
        root.record(&rid, &sig_key, &sig_entity);

        issued.push(IssuedBinding {
            name,
            target_peer_id: spec.target_peer_id.clone(),
            binding_hash,
        });
    }

    // The registry's enumeration artifact — the sibling of a peer's
    // `sites.list`, and what a registry BROWSER reads.
    //
    // **It is a menu, not the authority** — arch D9, and our F4 was wrong about
    // why. We filed "a signed root cannot be enumerated"; it can. The HAMT leaf
    // is `[key, value_hash]` (`EXTENSION-TREE` §3.1 fixture #2), so the key set
    // is in the nodes, and `entity_tree::trie::collect_all_bindings` recovers it
    // — measured in `the_name_set_is_recoverable_from_the_signed_root_alone`.
    // What we had built was `signed_root::trie_closure`, which scavenges 33-byte
    // windows for *hashes*: it proves the closure is projected and recovers no
    // keys. Structure-agnostic by design, and that design is why we did not see
    // that the decoder next door already answered the question.
    //
    // The list stays because it is one fetch instead of O(N) and it is the right
    // first-paint artifact. Every name it offers is then resolved through the
    // signed root, so an invented name fails; a HIDDEN one is the open half —
    // see `withholding_a_trie_node_shortens_the_walk_silently`, which measures
    // that the walk does not currently catch that either. Amendment 5 names the
    // shape: `{path}{tree_listing_suffix}`, no trailing slash, so a static CDN
    // serves it.
    write_names_list(dir, &rid, &issued)?;

    let report = root.finish(dir)?;
    Ok(RegistryReport {
        registry_peer_id: rid,
        bindings: issued,
        ttl_ms,
        root: report,
    })
}

/// §6a name normalization for the by-name key — **the resolver's own function,
/// with the resolver's own argument.**
///
/// `peer_issued::resolve_one` calls `normalize_name(name, "none")`: NFC, and
/// **no case folding** (case is a local-name-config knob, not a peer-issued
/// concern). An emitter that lowercased would publish `foundation.example` for
/// an operator who typed `Foundation.Example`, and the resolver — building the
/// by-name path from what the *user* typed — would never find it. Emitting
/// through the same call is the only thing that keeps the two ends agreeing;
/// re-deriving "what normalization probably means" is how they drift.
fn normalized(name: &str) -> String {
    entity_registry::data::normalize_name(name.trim(), "none")
}

/// Write `{dir}/{registry}/system/registry/binding/by-name.list` — the names
/// this registry carries, as the **`system/tree/listing` wire entity**.
///
/// **It was newline-delimited text, and that was a `[MUST]` violation needing no
/// ruling.** `EXTENSION-NETWORK` §6.5.3.1 says the listing route carries *"the
/// existing `system/tree/listing` entity … wire entity in ECF,
/// `Content-Type: application/cbor`"* and *"**No JSON form.**"* — and by
/// extension no text form. workbench-go raised it as *"the ask is only to know
/// which of us is wrong"*; they were right.
///
/// The typed form is also strictly more useful than the text was: an `entries`
/// map carries each name's **binding hash**, so a browse surface gets the
/// address it would otherwise have to resolve a second time. `has_children` is
/// `false` throughout — a by-name key names a binding, and nothing hangs below
/// it.
///
/// Still transport-trusted, and the call site says why that is safe: every name
/// offered here is resolved through the signed root before it means anything.
/// A listing entity does not change that — it is a menu in a better encoding.
fn write_names_list(dir: &Path, rid: &str, issued: &[IssuedBinding]) -> Result<(), String> {
    // Sorted + deduped by name so the artifact is byte-stable across emissions
    // with the same content — a fixture pinned in another repo depends on it.
    let mut rows: Vec<&IssuedBinding> = issued.iter().collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows.dedup_by(|a, b| a.name == b.name);

    let entries: Vec<(entity_ecf::Value, entity_ecf::Value)> = rows
        .iter()
        .map(|r| {
            (
                entity_ecf::Value::Text(r.name.clone()),
                entity_ecf::cbor_map! {
                    "hash" => entity_ecf::Value::Bytes(r.binding_hash.to_bytes().to_vec()),
                    "has_children" => entity_ecf::Value::Bool(false),
                },
            )
        })
        .collect();
    let count = entries.len() as i64;
    let body = entity_ecf::cbor_map! {
        "path" => entity_ecf::Value::Text(format!("/{rid}/{NAMES_LIST_PATH}")),
        "entries" => entity_ecf::Value::Map(entries),
        "count" => entity_ecf::Value::Integer(count.into()),
        "offset" => entity_ecf::Value::Integer(0.into()),
    };
    // Canonical ECF, for the same reason the profile is (above): an entity's
    // `data` must be the canonical encoding or its `content_hash` does not
    // survive a fetch-and-verify round trip.
    let entity = entity_entity::Entity::new(entity_types::TYPE_TREE_LISTING, entity_ecf::to_ecf(&body))
        .map_err(|e| format!("listing entity: {e}"))?;

    let path = dir.join(rid).join(format!("{NAMES_LIST_PATH}.list"));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, entity_wire::encode_entity(&entity))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

/// The binding's `transports` entry for a statically-published peer — an
/// **`EXTENSION-NETWORK` §6.5.3 `http-poll` profile**, which is precisely what a
/// static origin is.
///
/// **Why this field is the difference between a resolution and a fetch.**
/// `resolve(name)` hands back a *peer-id*, and a peer-id is an identity, not an
/// address. Without transports a consumer knows **who** but not **where**, and
/// every origin has to be pre-registered out of band (which is what
/// `entity-deployment.json`'s `origins` map does today). With it, one pinned
/// registry is enough to reach a domain nobody configured.
///
/// Our projection matches the profile field-for-field, which is not a
/// coincidence — both describe the same Amendment-5 pathing:
/// `content_layout: "sharded-2-4"`, `tree_leaf_suffix: ".bin"`,
/// `tree_listing_suffix: ".list"`.
///
/// **`freshness` is `static-immutable+signed-pointer`, and we are entitled to
/// say so** only because B14 emits the signed root *and* its trie closure —
/// Amendment 10 makes that closure a MUST for any publisher advertising a
/// `signed_pointer`, on the finding that a path-bound serve scope 404s on
/// interior nodes and halts the consumer's walk.
pub fn http_poll_profile(peer_id: &str, origin: &str) -> entity_ecf::Value {
    let origin = origin.trim_end_matches('/');
    entity_ecf::cbor_map! {
        "peer_id" => entity_ecf::Value::Text(peer_id.to_string()),
        "transport_type" => entity_ecf::Value::Text("http-poll".into()),
        "endpoint" => entity_ecf::cbor_map! {
            "tree_url_prefix" => entity_ecf::Value::Text(format!("{origin}/{peer_id}")),
            "content_url_prefix" => entity_ecf::Value::Text(format!("{origin}/content")),
            "content_layout" => entity_ecf::Value::Text("sharded-2-4".into()),
            "tree_leaf_suffix" => entity_ecf::Value::Text(".bin".into()),
            "tree_listing_suffix" => entity_ecf::Value::Text(".list".into()),
            "manifest_url_prefix" => entity_ecf::Value::Text(format!(
                "{origin}/{peer_id}/{}",
                crate::content_site::paths::PUBLISHED_ROOT_REL
            )),
        },
        // **What we are asserting**, as distinct from where to fetch it. The
        // profile carried `freshness: static-immutable+signed-pointer` while
        // omitting the field that names the pointer — the posture claimed in one
        // field and absent from the one that means it. §6.5.3 is explicit that
        // the two answer different questions, and that advertising the
        // `signed_pointer` obliges us to ship the trie closure (Amendment 10) —
        // which `RootProjector::finish` does, so we are entitled to say it.
        "signed_pointer" => entity_ecf::Value::Text(
            crate::content_site::paths::PUBLISHED_ROOT_REL.to_string(),
        ),
        "supported_ops" => entity_ecf::Value::Array(vec![
            entity_ecf::Value::Text("TREE_GET".into()),
            entity_ecf::Value::Text("CONTENT_GET".into()),
            entity_ecf::Value::Text("MANIFEST_GET".into()),
        ]),
        "freshness" => entity_ecf::Value::Text("static-immutable+signed-pointer".into()),
        "nonce_required" => entity_ecf::Value::Bool(false),
        "cap_flow" => entity_ecf::Value::Text("egress".into()),
    }
}

fn body_key(h: &Hash) -> String {
    format!("system/registry/binding/{}", h.to_hex())
}

/// The trie key a target peer's transport profile is published at.
///
/// Under the **registry's** namespace, keyed by the **target** peer — the
/// registry is asserting how to reach that peer, so the profile is about the
/// target and served by us. `EXTENSION-REGISTRY` §6a.3's D8a is what obliges us
/// to serve it at all.
fn transport_key(target_peer_id: &str) -> String {
    format!(
        "system/peer/transport/{target_peer_id}/{}",
        crate::transport_profiles::PROFILE_ID_PRIMARY
    )
}

/// Publish this binding's transport profile **as an entity** and return the
/// bare `system/hash` references that go in `transports` (D8, `EXTENSION-REGISTRY`
/// v1.21 §3).
///
/// Three obligations are discharged together here, deliberately, because they
/// are the same act and splitting them is how a hash gets published that nobody
/// can resolve:
///
/// 1. **D8** — `transports` carries hashes, not inline maps.
/// 2. **D8a** — *a publishing registry MUST serve what its bindings reference.*
///    `root.record` both stores the entity and binds it at a trie key, so
///    `RootProjector::finish`'s closure walk emits its blob under `content/` —
///    i.e. it is fetchable **by hash**, which is the form a consumer resolves.
///    Arch's reason for making this a MUST is worth keeping in view: *"a missing
///    referent and a withheld one are byte-identical at the consumer"*, so an
///    unserved profile reinstates the exact gap §6a.3 exists to close, one
///    indirection later.
/// 3. **The tree key**, so the profile is also reachable by path rather than
///    only by a hash you must already hold.
///
/// A binding with no origin carries **no** transports, unchanged — arch D10's
/// non-empty requirement is enforced at the caller, against the *spec*, not
/// here.
fn transports_for(
    dir: &Path,
    rid: &str,
    root: &mut RootProjector,
    spec: &BindingSpec,
) -> Result<Vec<Hash>, String> {
    let Some(origin) = spec.origin.as_deref() else {
        return Ok(Vec::new());
    };
    let entity = http_poll_profile_entity(&spec.target_peer_id, origin)?;
    let hash = entity.content_hash;
    let key = transport_key(&spec.target_peer_id);
    write_entity(dir, rid, &key, &entity)?;
    root.record(rid, &key, &entity);
    Ok(vec![hash])
}

/// The §6.5.3 `http-poll` profile as the **entity** it is published as.
///
/// `system/peer/transport/http-poll` is **not an upstream constant** — `core/peer`
/// defines `TYPE_PEER_TRANSPORT_{TCP,HTTP}` and no `http-poll`, the same shape as
/// the missing `…/transport/websocket` type this repo already records: the
/// profile is specified and the Rust type is not. The string is pinned against
/// workbench-go's emission, read out of their artifact rather than assumed.
///
/// One builder for both emission sites — the standalone `transport-profile`
/// artifact (§6.5.4, out-of-band) and the registry's by-hash reference (D8) —
/// because a consumer that meets both must not be able to tell them apart.
pub fn http_poll_profile_entity(
    peer_id: &str,
    origin: &str,
) -> Result<entity_entity::Entity, String> {
    // **`to_ecf`, NOT `ciborium::into_writer`** — and this is now load-bearing
    // in a way it was not when the profile only ever travelled as a standalone
    // artifact. A referenced profile is fetched by hash and
    // `http_poll::verify_and_decode` canonically **re-encodes** the decoded
    // `data` before hashing it, so a body encoded any other way fails as
    // `HashMismatch` — i.e. as *the origin served bytes that do not hash to the
    // address it committed to*, which is a hostile-origin verdict about our own
    // correct emission. The old encoding was invisible because
    // `from_profile_artifact` does not hash-verify.
    let data = entity_ecf::to_ecf(&http_poll_profile(peer_id, origin));
    entity_entity::Entity::new("system/peer/transport/http-poll", data)
        .map_err(|e| format!("profile entity: {e}"))
}

/// Strip the `/{peer}/` qualification — trie keys and projected paths are both
/// relative to it, while the upstream path helpers return absolute paths.
fn rel(peer_id: &str, absolute: &str) -> String {
    absolute
        .strip_prefix(&format!("/{peer_id}/"))
        .unwrap_or(absolute)
        .to_string()
}

/// A body + its `system/hash` pointer — the same two-hop convention the content
/// emitter writes.
fn write_entity(
    dir: &Path,
    peer_id: &str,
    key: &str,
    ent: &entity_entity::Entity,
) -> Result<(), String> {
    super::publish_fixture::write_entity(dir, peer_id, key, ent, None)
        .map_err(|e| format!("write {key}: {e}"))
}

/// A pointer at `key` naming an already-written body. No new blob.
fn write_pointer(dir: &Path, peer_id: &str, key: &str, hash: &Hash) -> Result<(), String> {
    super::publish_fixture::write_hash_pointer(dir, peer_id, key, hash)
        .map_err(|e| format!("write pointer {key}: {e}"))
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

/// `entity-browser registry OUT_DIR --bind=NAME=PEER_ID@ORIGIN [--bind=…] [--ttl-days=N]
/// [--issued-at=MS]`
///
/// Identity resolution matches `publish`: the durable publisher keypair by
/// default, `--identity-seed=hex` / `--demo-identity` to override. **A registry
/// SHOULD NOT share an identity with a content publisher** — the two answer
/// different questions and a consumer pins them separately — so the default is
/// a distinct `registry/` keypair, and sharing one takes an explicit seed.
/// What a `registry` command line asked for.
///
/// **This is a separate function from [`run`] on purpose.** The CLI's usage
/// strings and refusals *are* a surface, and until audit F2 no test read one — so
/// the printed help drifted into teaching a `--bind` spelling the parser rejected,
/// and the refusal for it claimed no binding had been passed at all. Parsing here
/// returns the operator-facing message as a value, which is the only way a gate
/// can assert on it (`AUDIT-NAMING-AND-PUBLISHING-ARC-2026-08-18` §5, AP25).
#[derive(Debug)]
pub struct RegistryArgs {
    pub out_dir: std::path::PathBuf,
    pub bindings: Vec<BindingSpec>,
    pub ttl_ms: u64,
    /// Inspect an already-emitted tree instead of writing one.
    pub verify: bool,
    /// Print the registry peer-id this identity resolves to and exit, writing
    /// nothing.
    ///
    /// It exists because **the pin has to be known before the thing it pins is
    /// emitted**: a deployment that seeds `name_registry_pin` is published by
    /// each domain, and the registry that binds those domains can only be
    /// emitted after they have peer-ids. Without this the only routes are
    /// publishing every domain twice or re-deriving the id outside the emitter —
    /// and a second derivation of an identity is exactly the kind of duplicate
    /// that drifts (it is why `--verify` builds the projector rather than
    /// recomputing the directory name).
    pub peer_id_only: bool,
}

/// Parse a `registry` command line. `Err` is the message to print, verbatim.
pub fn parse_registry_args(args: &[String]) -> Result<RegistryArgs, String> {
    // **Every flag here takes `=`** — and a bare `--bind` used to be dropped by
    // the `strip_prefix("--bind=")` filter below, which then reported *"at least
    // one --bind is required"* to someone who had just passed four. The printed
    // help taught the space form, so following it could not succeed (audit F2).
    // Checked BEFORE `out_dir`, because with a space form the *value* is the
    // first non-flag argument and would otherwise be adopted as the output
    // directory — a wrong answer instead of a refusal.
    if let Some(bare) =
        args.iter().find(|a| matches!(a.as_str(), "--bind" | "--ttl-days" | "--identity-seed" | "--issued-at"))
    {
        return Err(format!(
            "{bare} takes `=`, not a space — write {bare}=VALUE. (With a space the value becomes \
             a positional argument, which would have been read as the output directory.)"
        ));
    }

    // A pure identity question touches no directory, so demanding one would be
    // theatre — and would put a path in front of the operator asking "what is my
    // pin?" that they would then have to invent.
    let peer_id_only = args.iter().any(|a| a == "--peer-id");
    let out_dir = match args.iter().skip(1).find(|a| !a.starts_with("--")) {
        Some(d) => std::path::PathBuf::from(d),
        None if peer_id_only => std::path::PathBuf::new(),
        None => {
            return Err("an output directory is required\n  entity-browser registry OUT_DIR \
                        --bind=NAME=PEER_ID@ORIGIN [--bind=...]"
                .into())
        }
    };
    let verify = args.iter().any(|a| a == "--verify");

    let mut bindings = Vec::new();
    for a in args.iter().filter_map(|a| a.strip_prefix("--bind=")) {
        // NAME=PEER_ID, or NAME=PEER_ID@ORIGIN to publish where that peer is
        // served. `@` is unambiguous here: it appears in neither Base58 nor a
        // bare origin's scheme+host. Split on the FIRST `@`, which is the
        // correct end here: a Base58 peer-id cannot contain one, while an origin
        // can (`http://user@host`), so the first is always the separator and the
        // last would eat into the origin.
        match a.split_once('=') {
            Some((name, rest)) if !name.is_empty() && !rest.is_empty() => {
                let (target, origin) = match rest.split_once('@') {
                    Some((t, o)) if !t.is_empty() && !o.is_empty() => {
                        (t.to_string(), Some(o.to_string()))
                    }
                    Some(_) => {
                        return Err(format!(
                            "--bind=NAME=PEER_ID@ORIGIN needs both sides, got {a:?}"
                        ))
                    }
                    None => (rest.to_string(), None),
                };
                bindings
                    .push(BindingSpec { name: name.to_string(), target_peer_id: target, origin });
            }
            _ => return Err(format!("--bind expects NAME=PEER_ID@ORIGIN, got {a:?}")),
        }
    }
    // A verify reads a tree that already exists, so it needs no bindings — and
    // demanding them would make the check unreachable for the person most likely
    // to want it (someone verifying a directory they were handed).
    if bindings.is_empty() && !verify && !peer_id_only {
        return Err("at least one --bind=NAME=PEER_ID@ORIGIN is required\n  the @ORIGIN half is \
                    not optional (arch D10) — it becomes the binding's http-poll transport \
                    profile, and without it a consumer resolves WHO but not WHERE"
            .into());
    }

    let ttl_ms = match args.iter().find_map(|a| a.strip_prefix("--ttl-days=")) {
        Some(d) => match d.parse::<u64>() {
            Ok(n) if n > 0 => n * 24 * 60 * 60 * 1000,
            _ => return Err(format!("--ttl-days expects a positive integer, got {d:?}")),
        },
        None => DEFAULT_TTL_MS,
    };

    Ok(RegistryArgs { out_dir, bindings, ttl_ms, verify, peer_id_only })
}

pub fn run(args: &[String]) -> std::process::ExitCode {
    use std::process::ExitCode;

    let parsed = match parse_registry_args(args) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("registry: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let RegistryArgs { out_dir, bindings, ttl_ms, verify, peer_id_only } = parsed;

    let keypair = match super::publish::resolve_registry_keypair(args) {
        Ok(kp) => kp,
        Err(e) => {
            eprintln!("registry: {e}");
            return ExitCode::FAILURE;
        }
    };

    // **`--verify` belongs on THIS verb, not on `publish`** — and that is a
    // correctness point, not ergonomics. The two verbs resolve *different*
    // durable identities (`persistence::publisher_keypair` vs
    // `registry_keypair`), so `publish <registry-dir> --verify` with no
    // `--identity-seed=` looks for `{out}/{publisher-peer}/` — a directory the
    // registry emit never wrote — and would report a clean tree as unverifiable.
    // Whoever owns the identity owns the verification (audit F1/F3).
    // Answer the identity question and stop — before the verify branch, because
    // a `--peer-id` run has nothing to verify and before any emit, because it
    // writes nothing. The id comes from the SAME derivation the emit uses
    // (`RootProjector` → `PeerBuilder`), so the printed pin and the directory a
    // publish lands in cannot disagree.
    if peer_id_only {
        return match RootProjector::new(keypair) {
            Ok(p) => {
                println!("{}", p.peer_id());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("registry --peer-id: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if verify {
        // `Keypair` is not `Clone`, and the peer-id must come from the SAME
        // derivation the emit used (`RootProjector` → `PeerBuilder`), not from a
        // second one that merely looks equivalent — the directory name is that
        // id. So build the projector to derive it, then resolve a fresh keypair
        // for the verify; both resolutions read the same seed or the same durable
        // file, so they cannot disagree.
        let peer_id = match RootProjector::new(keypair) {
            Ok(p) => p.peer_id().to_string(),
            Err(e) => {
                eprintln!("registry --verify: {e}");
                return ExitCode::FAILURE;
            }
        };
        let key = match super::publish::resolve_registry_keypair(args) {
            Ok(kp) => kp,
            Err(e) => {
                eprintln!("registry --verify: {e}");
                return ExitCode::FAILURE;
            }
        };
        // No prefix: a registry publishes at the root of its own origin.
        return super::publish::run_verify(&out_dir, &peer_id, "", &key);
    }

    // `--issued-at=MS` pins the clock, which is what makes an emission
    // **reproducible**. `issued_at` goes into every binding body, so it goes
    // into every binding hash, so it decides the trie shape — two runs of the
    // same command otherwise produce different bytes for the same content, and
    // a cross-impl fixture cut from one of them cannot be regenerated or
    // checked against. Same reason the tests pin `ISSUED_AT_MS`; this exposes
    // it to the operator emitting the corpus other repos consume.
    let issued_at_ms = match args.iter().find_map(|a| a.strip_prefix("--issued-at=")) {
        Some(raw) => match raw.trim().parse::<u64>() {
            Ok(ms) => ms,
            Err(_) => {
                eprintln!("--issued-at must be milliseconds since the epoch, got {raw:?}");
                return std::process::ExitCode::FAILURE;
            }
        },
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    };

    match emit_registry(&out_dir, keypair, &bindings, ttl_ms, issued_at_ms) {
        Ok(r) => {
            println!(
                "registry published → {} ({} binding(s), ttl {} day(s))",
                out_dir.display(),
                r.bindings.len(),
                r.ttl_ms / (24 * 60 * 60 * 1000)
            );
            for IssuedBinding { name, target_peer_id: target, .. } in &r.bindings {
                println!("  {name} → {target}");
            }
            println!("  registry peer: {}", r.registry_peer_id);
            println!(
                "  signed root: {} (seq {}, {} keys, {} trie nodes)",
                &r.root.head_hex[..16.min(r.root.head_hex.len())],
                r.root.seq,
                r.root.keys,
                r.root.trie_nodes
            );
            println!();
            println!(
                "  A consumer pins ONLY this peer-id. It is not an authority — it is one \
                 entry in a resolver chain, and a name it does not carry falls through."
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("registry: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_site::format::{NavItem, SiteManifest, SitePage};
    use crate::content_site::publish_fixture::emit_owned_sites;
    use crate::content_site::read::OwnedSite;
    use crate::content_site::signed_root::{DirFetcher, RootProjector};
    use entity_peer::published_root::PublishedRootClient;
    use entity_registry::data::ResolverChainEntry;
    use entity_registry::{peer_issued, BACKEND_KIND_PEER_ISSUED};
    use entity_store::{ContentStore, LocationIndex, MemoryContentStore, MemoryLocationIndex};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::sync::Arc;

    /// `peer_issued::resolve_one` waits and can fail since core-rust's step 3 (`74022b1`). These stores are in
    /// memory, so a read error is a broken test, never "does not resolve": it panics rather than reading as `None`.
    fn resolve_one(
        cs: &Arc<dyn ContentStore>,
        li: &Arc<dyn LocationIndex>,
        entry: &ResolverChainEntry,
        name: &str,
    ) -> Option<entity_registry::ResolutionResult> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a test runtime")
            .block_on(peer_issued::resolve_one(cs, li, entry, name))
            .expect("an in-memory store reads")
    }

    /// A pinned past issue time, for the tests that only decode a body or that
    /// want expiry. **Not usable for a resolve**: `resolve_one` enforces
    /// `issued_at + ttl > now()`, so a live binding has to be issued against a
    /// real clock — the same thing the CLI does.
    const ISSUED_AT_MS: u64 = 1_760_000_000_000;
    const NAME: &str = "entitychurch.example";
    /// Every emitted binding carries an origin now (arch D10), so the fixtures
    /// that are not *about* transports still have to supply one.
    const TEST_ORIGIN: &str = "https://origin.example";

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    /// A **real** target peer-id for the fixtures.
    ///
    /// These used to say `"2PEERTARGET"`, which is not a peer-id in any form —
    /// and nothing noticed until the emitter started checking (audit F9). Worth
    /// keeping the lesson attached: a fixture that could not exist in production
    /// proves less than it appears to, and here it was hiding the fact that the
    /// emitter would sign a binding naming a string that is not a peer.
    fn target_pid() -> String {
        entity_crypto::Keypair::from_seed([0x7A; 32]).peer_id().as_str().to_string()
    }

    /// Publish a content domain into `dir`, returning `(peer_id, pubkey, key_type)`.
    fn domain(dir: &Path, seed: u8) -> (String, Vec<u8>, entity_crypto::KeyType) {
        let kp = entity_crypto::Keypair::from_seed([seed; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let kt = kp.key_type();
        let mut root = RootProjector::new(kp).unwrap();
        let peer_id = root.peer_id().to_string();
        let site = OwnedSite {
            peer_id: peer_id.clone(),
            site_id: "home".into(),
            manifest: SiteManifest::new("home", "Home", "index", vec![NavItem::new("Home", "/index")]),
            pages: vec![("index".into(), SitePage::markdown("Home", "# named bytes"))],
            assets: vec![],
            content: Vec::new(),
        };
        emit_owned_sites(dir, std::slice::from_ref(&site), "", Some(&mut root)).unwrap();
        root.finish(dir).unwrap();
        (peer_id, pubkey, kt)
    }

    /// The consumer's local store, warmed from an **emitted registry directory**.
    ///
    /// Faithful to `peer_issued::warm_cache`'s split, which is the whole point:
    /// `read_path` is **host-trusted** (pointers land as served) while
    /// `read_content` is **hash-verified**. Weakening either half here would
    /// make the gate prove something the deployment does not have.
    fn warm_from_dir(dir: &Path, peer_id: &str) -> (Arc<dyn ContentStore>, Arc<dyn LocationIndex>) {
        let cs: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let li: Arc<dyn LocationIndex> = Arc::new(MemoryLocationIndex::new());

        for blob in walk(&dir.join("content")) {
            let name = blob.file_name().unwrap().to_string_lossy().to_string();
            let Some(want) = hash_from_hex(&name) else { continue };
            let Ok(bytes) = fs::read(&blob) else { continue };
            if let Ok(entity) = entity_peer::published_root::verify_content(&bytes, &want) {
                cs.put(entity).expect("content put");
            }
        }
        for ptr in walk(&dir.join(peer_id)) {
            if ptr.extension().and_then(|s| s.to_str()) != Some("bin") {
                continue;
            }
            let Ok(bytes) = fs::read(&ptr) else { continue };
            let Ok(hash) = crate::content_site::http_poll::crack_pointer(&bytes) else { continue };
            let rel = ptr.strip_prefix(dir).unwrap().to_string_lossy().replace(".bin", "");
            li.set(&format!("/{rel}"), hash);
        }
        (cs, li)
    }

    /// `Hash` has `to_hex` but no inverse; a blob's filename IS its hex address,
    /// and `verify_content` needs the expected hash to check against — so the
    /// name is parsed as a *claim* and the re-hash is what settles it.
    fn hash_from_hex(hex: &str) -> Option<Hash> {
        if !hex.len().is_multiple_of(2) {
            return None;
        }
        let bytes: Option<Vec<u8>> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
            .collect();
        Hash::from_bytes(&bytes?).ok()
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let Ok(rd) = fs::read_dir(dir) else { return out };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    fn chain_entry(registry_id: &str) -> ResolverChainEntry {
        ResolverChainEntry {
            backend_kind: BACKEND_KIND_PEER_ISSUED.into(),
            backend_id: registry_id.into(),
            priority: 0,
            accepted_trust_anchors: vec![format!("peer_issued:{registry_id}")],
            hints: None,
        }
    }

    /// Emit one live binding — issued now, so it is inside its TTL.
    fn emit(dir: &Path, name: &str, target: &str, ttl: u64) -> RegistryReport {
        emit_at(dir, name, target, ttl, now_ms())
    }

    fn emit_at(dir: &Path, name: &str, target: &str, ttl: u64, issued_at: u64) -> RegistryReport {
        emit_registry(
            dir,
            entity_crypto::Keypair::from_seed([0xE5; 32]),
            &[BindingSpec { name: name.into(), target_peer_id: target.into(), origin: Some(TEST_ORIGIN.into()) }],
            ttl,
            issued_at,
        )
        .expect("registry emits")
    }

    /// **The B16 gate.** A name typed by a consumer that holds only the
    /// registry's peer-id comes back as a domain peer-id, and that peer-id walks
    /// its own signed root to the authored page. Three static directories,
    /// nothing live.
    #[test]
    fn a_published_registry_resolves_a_name_to_a_domain_that_serves_the_page() {
        let reg_dir = tempfile::tempdir().unwrap();
        let dom_dir = tempfile::tempdir().unwrap();
        let (domain_id, pubkey, kt) = domain(dom_dir.path(), 0xA1);

        let report = emit(reg_dir.path(), NAME, &domain_id, DEFAULT_TTL_MS);
        let rid = report.registry_peer_id.clone();

        // Hop 1 — the name.
        let (cs, li) = warm_from_dir(reg_dir.path(), &rid);
        let result = resolve_one(&cs, &li, &chain_entry(&rid), NAME)
            .expect("the backend answers");
        assert!(result.is_resolved(), "status was {}", result.status);
        assert_eq!(
            result.trust_anchor.as_deref(),
            Some(format!("peer_issued:{rid}").as_str()),
            "a resolved binding must carry the registry's own trust anchor"
        );
        assert_eq!(result.peer_id.as_deref(), Some(domain_id.as_str()));

        // Hop 2 — the content, off the DOMAIN's root. Nothing here consults the
        // registry again: the pin for the tree is the peer-id we just learned.
        let client = PublishedRootClient::new(
            DirFetcher::new(dom_dir.path(), &domain_id),
            pubkey,
            kt,
            Some(domain_id.clone()),
        );
        let page = client
            .resolve("sites/home/pages/index")
            .expect("walk")
            .expect("the named domain serves the page");
        assert!(
            String::from_utf8_lossy(&entity_ecf::ecf_for_hash(&page.entity_type, &page.data))
                .contains("named bytes"),
            "the page the name resolved to must be the authored one"
        );
    }

    /// **`ttl: null` is not expressible, and that is the point.** Arch's D3: a
    /// null-TTL peer-issued binding whose revocation a hostile origin withholds
    /// is *permanently* unrevokable, which is why the *"bounded by ttl +
    /// revocation"* argument is void. `issued_at + ttl` is the one check on this
    /// path a byte-server cannot influence, so the emitter must always set it.
    #[tokio::test(flavor = "current_thread")]
    async fn every_issued_binding_carries_a_non_null_ttl() {
        let dir = tempfile::tempdir().unwrap();
        let report = emit_at(dir.path(), NAME, &target_pid(), DEFAULT_TTL_MS, ISSUED_AT_MS);
        let (cs, li) = warm_from_dir(dir.path(), &report.registry_peer_id);

        let path = entity_registry::by_name_pointer_path(&report.registry_peer_id, NAME);
        let hash = li.get(&path).expect("the by-name pointer is projected");
        let entity = cs.load(&hash).await.expect("the binding body reads").expect("the binding body is projected");
        let binding = entity_registry::data::BindingData::from_entity(&entity)
            .expect("the body decodes as a binding");

        assert_eq!(binding.ttl, Some(DEFAULT_TTL_MS), "ttl must be set, and to what we asked");
        assert_eq!(binding.issued_at, ISSUED_AT_MS);
        assert_eq!(binding.name, NAME, "the signed body carries the name — this IS the association");
    }

    /// A zero TTL is refused at the emitter rather than published. A binding
    /// that expires on issue names nothing, and there is no reason to let a
    /// registry emit one.
    #[test]
    fn a_zero_ttl_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let err = emit_registry(
            dir.path(),
            entity_crypto::Keypair::from_seed([0xB2; 32]),
            &[BindingSpec { name: NAME.into(), target_peer_id: target_pid(), origin: Some(TEST_ORIGIN.into()) }],
            0,
            ISSUED_AT_MS,
        )
        .expect_err("a zero ttl must be refused");
        assert!(err.contains("ttl"), "{err}");
        assert!(
            !dir.path().join("content").exists(),
            "a refused registry must write nothing"
        );
    }

    /// **The mutation check.** Expiry is enforced against the emitted `ttl`, so
    /// a binding published with a short life stops resolving once
    /// `issued_at + ttl` is behind the clock. This is what makes the TTL a real
    /// bound on a withheld revocation rather than a field nobody reads.
    #[test]
    fn an_expired_binding_does_not_resolve() {
        let dir = tempfile::tempdir().unwrap();
        // Issued far enough in the past that any real clock is past issued_at+ttl.
        let report = emit_registry(
            dir.path(),
            entity_crypto::Keypair::from_seed([0xC3; 32]),
            &[BindingSpec { name: NAME.into(), target_peer_id: target_pid(), origin: Some(TEST_ORIGIN.into()) }],
            60_000,
            1_000_000_000,
        )
        .expect("emits");
        let (cs, li) = warm_from_dir(dir.path(), &report.registry_peer_id);
        let result = resolve_one(&cs, &li, &chain_entry(&report.registry_peer_id), NAME);
        assert!(
            !matches!(&result, Some(r) if r.is_resolved()),
            "a binding whose issued_at+ttl has passed must not resolve: {:?}",
            result.map(|r| r.status)
        );
    }

    /// The registry's own tree is **just a tree** — walkable from its signed
    /// root like any other publish. This is the §7.4 property that makes
    /// "naming and content are the same operation at different keys" concrete,
    /// and it is what a *committed* by-name association would rest on.
    #[test]
    fn the_registrys_own_tree_walks_from_its_signed_root() {
        let dir = tempfile::tempdir().unwrap();
        let kp = entity_crypto::Keypair::from_seed([0xD4; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let kt = kp.key_type();
        let report = emit_registry(
            dir.path(),
            kp,
            &[BindingSpec { name: NAME.into(), target_peer_id: target_pid(), origin: Some(TEST_ORIGIN.into()) }],
            DEFAULT_TTL_MS,
            ISSUED_AT_MS,
        )
        .expect("emits");

        let client = PublishedRootClient::new(
            DirFetcher::new(dir.path(), &report.registry_peer_id),
            pubkey,
            kt,
            Some(report.registry_peer_id.clone()),
        );
        assert!(client.fetch_root().is_ok(), "the registry's root must verify against its key");

        let key = rel(
            &report.registry_peer_id,
            &entity_registry::by_name_pointer_path(&report.registry_peer_id, NAME),
        );
        let got = client.resolve(&key).expect("walk").expect("by-name key is in the signed tree");
        let binding = entity_registry::data::BindingData::from_entity(&got)
            .expect("the by-name key yields the binding itself");
        assert_eq!(binding.name, NAME);
    }

    /// **F4, measured.** Arch ruled (`ROUTING-2026-08-18-b` §2) that a signed
    /// root *is* enumerable — `EXTENSION-TREE` §3.1's leaf is `[key, value_hash]`,
    /// so the key is in the node — and asked to hear it before the fold if the
    /// walk does not recover the key set in practice. It does.
    ///
    /// `entity_tree::trie::collect_all_bindings` is §3.5's
    /// `walk_entry_collect_bindings` analog, and over a store holding only what
    /// the origin serves it returns every emitted name. **This is not what our
    /// `--verify` walk was**: that one is `signed_root::trie_closure`, which
    /// scavenges 33-byte windows for *hashes* and is deliberately
    /// structure-agnostic. It proves the closure is projected; it recovers no
    /// keys. The enumeration needed the decoder, and the decoder was already
    /// upstream — so arch's conclusion holds and its premise about our code
    /// does not.
    #[test]
    fn the_name_set_is_recoverable_from_the_signed_root_alone() {
        let dir = tempfile::tempdir().unwrap();
        let kp = entity_crypto::Keypair::from_seed([0xF4; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let kt = kp.key_type();
        let names = ["a.example", "b.example", "c.example", "d.example", "e.example"];
        let specs: Vec<BindingSpec> = names
            .iter()
            .map(|n| BindingSpec {
                name: (*n).into(),
                target_peer_id: target_pid(),
                origin: Some("https://origin.example".into()),
            })
            .collect();
        let report = emit_registry(dir.path(), kp, &specs, DEFAULT_TTL_MS, now_ms()).expect("emits");

        let (cs, _li) = warm_from_dir(dir.path(), &report.registry_peer_id);
        let client = PublishedRootClient::new(
            DirFetcher::new(dir.path(), &report.registry_peer_id),
            pubkey,
            kt,
            Some(report.registry_peer_id.clone()),
        );
        let root = client.fetch_root().expect("the registry root verifies");

        // A warmed memory store: the awaited walk answers at once.
        let recovered =
            crate::writer_handle::poll_now(recovered_names(cs.as_ref(), root.root_hash, &report.registry_peer_id))
                .expect("a memory store answers at once");
        let want: BTreeSet<String> = names.iter().map(|n| (*n).to_string()).collect();
        assert_eq!(
            recovered, want,
            "the trie walk must recover exactly the emitted name set — D9's premise"
        );
    }

    /// **The half of D9 that does NOT hold, and it is the load-bearing half.**
    ///
    /// Arch's argument for preferring the walk over the served `.list` is that
    /// *"hiding a name requires withholding a node, so the walk fails visibly
    /// rather than returning a short list."* Measured against the primitive arch
    /// cites, it does not: `collect_bindings_into` skips a missing `Entry::Link`
    /// with a bare `if let Some(..)`, recording nothing. A hostile origin drops
    /// one interior node and the enumeration returns a **short list, silently** —
    /// the exact property the `.list` was faulted for.
    ///
    /// The name is not merely hidden from the listing: it is still *resolvable*
    /// by a consumer that already knows it, because its by-name key may live in
    /// a different branch. So the two surfaces disagree with no error anywhere.
    ///
    /// Note what this is NOT: it is not a claim that enumeration is impossible.
    /// The signed root commits to the complete key set, and a walk that treats a
    /// missing link as a **failure** recovers the property arch describes. The
    /// defect is in the collector's error handling, one layer down — same shape
    /// as B14 (`Ok(None)` for an unwalkable tree) and as our own `--verify`
    /// incomplete-closure hole, which is the third time this seam has produced
    /// "absent" where it meant "withheld".
    #[tokio::test(flavor = "current_thread")]
    async fn withholding_a_trie_node_shortens_the_walk_silently() {
        let dir = tempfile::tempdir().unwrap();
        let kp = entity_crypto::Keypair::from_seed([0xF5; 32]);
        let pubkey = kp.public_key_bytes().to_vec();
        let kt = kp.key_type();
        let names: Vec<String> = (0..24).map(|i| format!("n{i:02}.example")).collect();
        let specs: Vec<BindingSpec> = names
            .iter()
            .map(|n| BindingSpec {
                name: n.clone(),
                target_peer_id: target_pid(),
                origin: Some("https://origin.example".into()),
            })
            .collect();
        // **A PINNED clock.** `issued_at` goes into every binding body, so a real
        // clock gives every run different binding hashes — different trie keys,
        // a different HAMT shape, and a different set of names under any given
        // link. The first version of this test used `now_ms()` and failed on
        // roughly the runs where the chosen link happened to hold no by-name key.
        let report =
            emit_registry(dir.path(), kp, &specs, DEFAULT_TTL_MS, ISSUED_AT_MS).expect("emits");

        let (cs, _li) = warm_from_dir(dir.path(), &report.registry_peer_id);
        let client = PublishedRootClient::new(
            DirFetcher::new(dir.path(), &report.registry_peer_id),
            pubkey,
            kt,
            Some(report.registry_peer_id.clone()),
        );
        let root = client.fetch_root().expect("the registry root verifies");
        let full = recovered_names(cs.as_ref(), root.root_hash, &report.registry_peer_id).await;
        assert_eq!(full.len(), names.len(), "precondition: the full walk sees every name");

        // Withhold exactly one interior node that is NOT the root — the move a
        // hostile origin has, since it serves the bytes and the root's own hash
        // is pinned by the signature. Chosen by *effect* rather than by position:
        // a link is only a witness if hiding it actually hides a name, and which
        // link that is depends on the HAMT shape.
        let victim = hiding_link_below_root(cs.as_ref(), root.root_hash, &report.registry_peer_id)
            .await
            .expect("a 24-name registry must have a link whose subtree holds a name");

        let starved: Arc<dyn ContentStore> = Arc::new(MemoryContentStore::new());
        let all = entity_tree::trie::collect_all_hashes_async(cs.as_ref(), root.root_hash)
            .await
            .expect("the projected trie reads");
        for h in all {
            if h == victim {
                continue;
            }
            if let Some(e) = cs.load(&h).await.expect("a projected node reads") {
                starved.put(e).expect("put");
            }
        }
        if let Some(e) = cs.load(&root.root_hash).await.expect("the projected root reads") {
            let _ = starved.put(e);
        }

        let short = recovered_names(starved.as_ref(), root.root_hash, &report.registry_peer_id).await;
        assert!(
            short.len() < full.len(),
            "withholding a node must actually hide names (hid {} of {})",
            full.len() - short.len(),
            full.len()
        );

        // THE FINDING: no error, no signal, no gap marker. Just fewer names.
        // The skipping walk (`collect_all_bindings_with`) returns a `BTreeMap`,
        // not a `Result`, so there is nowhere for the miss to be reported even
        // if it were noticed.
        println!(
            "F4/D9 measured: withholding 1 interior node hid {} of {} names \
             with NO error from collect_all_bindings_with",
            full.len() - short.len(),
            full.len()
        );

        // ...and the awaited walk production reads through REFUSES the same
        // starved store (K-58, entity-core-rust step 4): a node not held is
        // `NotHeld`, never a shorter map. The seam this test pins is closed
        // upstream for every caller that takes the awaited form.
        match entity_tree::trie::collect_all_bindings_async(starved.as_ref(), root.root_hash).await {
            Err(entity_tree::trie::TrieWalkError::NotHeld(h)) => assert_eq!(h, victim),
            other => panic!("the awaited walk must refuse a withheld node, got {other:?}"),
        }
    }

    /// The by-name keys under a registry's signed root, as names.
    ///
    /// Through the SKIPPING walk on purpose: the test measures what it hides.
    async fn recovered_names(store: &dyn ContentStore, root_hash: Hash, rid: &str) -> BTreeSet<String> {
        let prefix = rel(rid, &by_name_pointer_path(rid, ""));
        bindings_skipping(store, root_hash)
            .await
            .into_keys()
            .filter_map(|k| k.strip_prefix(&prefix).map(|n| n.to_string()))
            .filter(|n| !n.is_empty())
            .collect()
    }

    /// A link directly under the root **whose subtree actually carries a name** —
    /// the interior node a withholding origin would drop.
    ///
    /// Selected by effect, not position: with hash-keyed routing the by-name keys
    /// scatter, so some links under the root hold only binding bodies and
    /// signatures. Withholding one of those hides nothing and would make this
    /// test assert on a no-op.
    async fn hiding_link_below_root(
        store: &dyn ContentStore,
        root_hash: Hash,
        rid: &str,
    ) -> Option<Hash> {
        let node = entity_tree::trie::load_trie_node_async(store, root_hash).await.ok()??;
        let before = recovered_names(store, root_hash, rid).await;
        let prefix = rel(rid, &by_name_pointer_path(rid, ""));
        for e in &node.data {
            if let entity_tree::trie::Entry::Link(h) = e {
                let sub = bindings_skipping(store, *h).await;
                let hides = sub.keys().any(|k| {
                    k.strip_prefix(&prefix).is_some_and(|n| !n.is_empty() && before.contains(n))
                });
                if hides {
                    return Some(*h);
                }
            }
        }
        None
    }

    /// `collect_all_bindings_with` over every node `store` holds, read ahead:
    /// a node not held ends its branch, silently — the property measured above.
    async fn bindings_skipping(store: &dyn ContentStore, root_hash: Hash) -> BTreeMap<String, Hash> {
        entity_store::load_for_sync_walk(store, &Default::default(), |read| {
            entity_tree::trie::collect_all_bindings_with(read, root_hash)
        })
        .await
        .expect("the store reads")
    }

    // ===================================================================
    // The CLI surface. Everything below asserts on what an OPERATOR sees —
    // the class of defect no test in this module could previously reach,
    // because every one of them constructs `BindingSpec` directly and never
    // parses a command line (audit F2 / AP25).
    // ===================================================================

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    /// **F2, the worst message in the audit's telemetry-gap map.** The printed
    /// help taught `--bind NAME=…` (a space); the parser matched only
    /// `--bind=`, so the flag was dropped and the refusal claimed *"at least
    /// one --bind is required"* — of someone who had just passed one.
    ///
    /// Mutation check: delete the bare-flag guard and this fails on the message
    /// assertion, because parsing then falls through to the empty-bindings
    /// refusal. An exit-code-only assertion would NOT have caught it — both
    /// paths fail — which is exactly why the parse returns its message as a
    /// value.
    #[test]
    fn a_space_separated_flag_is_refused_by_name_not_reported_as_absent() {
        let err = parse_registry_args(&argv(&[
            "registry",
            "out",
            "--bind",
            "a.example=2PEER@https://a.example",
        ]))
        .expect_err("a space-separated --bind must be refused");
        assert!(err.contains("--bind takes `=`"), "must name the actual mistake, got: {err}");
        assert!(
            !err.contains("at least one"),
            "must NOT claim the flag was absent — it was passed, just spelled wrong: {err}"
        );
    }

    /// The same guard's second job: with a space form, the *value* is the first
    /// non-flag argument, so without the guard it would have been adopted as the
    /// output directory — a wrong answer rather than a refusal.
    #[test]
    fn a_space_separated_value_is_never_adopted_as_the_output_directory() {
        let err = parse_registry_args(&argv(&["registry", "--bind", "a.example=2PEER@o"]))
            .expect_err("refused before out_dir is chosen");
        assert!(err.contains("output directory"), "must say what it would have become: {err}");
    }

    /// D10 in the *usage* text, not just in the emitter. The refusal has to name
    /// the `@ORIGIN` half, because a reader who omitted it has no other way to
    /// learn it is mandatory.
    #[test]
    fn the_no_bindings_refusal_states_that_origin_is_mandatory() {
        let err = parse_registry_args(&argv(&["registry", "out"])).expect_err("no bindings");
        assert!(err.contains("@ORIGIN"), "the required form must appear: {err}");
        assert!(err.contains("D10"), "and where the requirement comes from: {err}");
    }

    /// `--verify` reads a tree that already exists, so it must NOT demand
    /// bindings — otherwise the check is unreachable for the person most likely
    /// to want it: someone verifying a directory they were handed.
    #[test]
    fn verify_needs_no_bindings() {
        let parsed = parse_registry_args(&argv(&["registry", "out", "--verify"]))
            .expect("a verify with no bindings must parse");
        assert!(parsed.verify);
        assert!(parsed.bindings.is_empty());
        assert_eq!(parsed.out_dir, std::path::PathBuf::from("out"));
    }

    /// **`--peer-id` answers the identity question with no directory and no
    /// bindings** — because the question comes up *before* there is a tree.
    ///
    /// A deployment that seeds `name_registry_pin` needs the registry's peer-id
    /// at the moment each domain publishes, and the registry cannot be emitted
    /// until those domains have peer-ids. Demanding an output directory here
    /// would make the operator invent a path for a command that writes nothing,
    /// and demanding `--bind` would make it unreachable exactly when it is
    /// wanted.
    ///
    /// The id is the one the emit uses, not a second derivation: `run` builds a
    /// `RootProjector` for both, which is what keeps the printed pin and the
    /// directory a publish lands in from drifting apart.
    #[test]
    fn peer_id_needs_neither_an_output_directory_nor_bindings() {
        let parsed = parse_registry_args(&argv(&["registry", "--peer-id"]))
            .expect("a bare --peer-id must parse");
        assert!(parsed.peer_id_only);
        assert!(parsed.bindings.is_empty());
        assert_eq!(parsed.out_dir, std::path::PathBuf::new());

        // And it is the identity the emit would use. Same seed, same derivation
        // — a mismatch here would mean a deployment seeding a pin at a registry
        // that publishes under a different id, which resolves nothing and looks
        // like a withholding origin.
        let printed = RootProjector::new(entity_crypto::Keypair::from_seed([0xB0; 32]))
            .unwrap()
            .peer_id()
            .to_string();
        let dir = tempfile::tempdir().unwrap();
        let emitted = emit_registry(
            dir.path(),
            entity_crypto::Keypair::from_seed([0xB0; 32]),
            &[BindingSpec {
                name: NAME.into(),
                target_peer_id: target_pid(),
                origin: Some(TEST_ORIGIN.into()),
            }],
            DEFAULT_TTL_MS,
            now_ms(),
        )
        .expect("emits")
        .registry_peer_id;
        assert_eq!(printed, emitted, "the printed pin must be the id the emit publishes under");
    }

    /// An origin may legitimately contain `@` (`http://user@host`); a Base58
    /// peer-id may not. So the separator is the FIRST `@`, and this pins it —
    /// `rsplit_once` here would silently truncate the origin.
    #[test]
    fn the_bind_separator_is_the_first_at_so_an_origin_may_contain_one() {
        let parsed = parse_registry_args(&argv(&[
            "registry",
            "out",
            "--bind=a.example=2PEERTARGET@http://user@host/path",
        ]))
        .expect("parses");
        assert_eq!(parsed.bindings[0].target_peer_id, "2PEERTARGET");
        assert_eq!(parsed.bindings[0].origin.as_deref(), Some("http://user@host/path"));
    }

    /// **F1 — the check that existed and nothing called.** `make federation`
    /// verified four domains and skipped the registry, which is the one tree the
    /// whole chain hangs from: a consumer pins this key and nothing else, so an
    /// unwalkable registry root means every name resolves to nothing while every
    /// domain below it verifies clean.
    ///
    /// It also pins **why the check lives on this verb**: `publish --verify`
    /// resolves a different durable identity, so it would look for
    /// `{out}/{publisher-peer}/` — a directory a registry emit never wrote.
    ///
    /// Mutation-checked in both directions: the clean tree must pass, and
    /// withholding one interior node — which leaves every pointer resolving and
    /// every body hashing correctly — must fail with
    /// [`super::super::publish::VERIFY_DEFECT_EXIT`].
    #[test]
    fn registry_verify_passes_a_clean_tree_and_fails_a_withheld_interior_node() {
        use std::process::ExitCode;
        let dir = tempfile::tempdir().unwrap();
        let seed_hex = "c1".repeat(32);
        let kp = entity_crypto::Keypair::from_seed([0xC1; 32]);
        let specs: Vec<BindingSpec> = (0..24)
            .map(|i| BindingSpec {
                name: format!("v{i:02}.example"),
                target_peer_id: target_pid(),
                origin: Some(TEST_ORIGIN.into()),
            })
            .collect();
        let report =
            emit_registry(dir.path(), kp, &specs, DEFAULT_TTL_MS, ISSUED_AT_MS).expect("emits");

        let verify = || {
            run(&argv(&[
                "registry",
                dir.path().to_str().unwrap(),
                &format!("--identity-seed={seed_hex}"),
                "--verify",
            ]))
        };
        assert_eq!(verify(), ExitCode::SUCCESS, "the tree we just emitted must verify");

        // Withhold one interior node, chosen by EFFECT (a link whose subtree
        // actually carries a name) — position is not a stable referent under
        // hash-keyed routing.
        let (cs, _li) = warm_from_dir(dir.path(), &report.registry_peer_id);
        let client = PublishedRootClient::new(
            DirFetcher::new(dir.path(), &report.registry_peer_id),
            entity_crypto::Keypair::from_seed([0xC1; 32]).public_key_bytes().to_vec(),
            entity_crypto::Keypair::from_seed([0xC1; 32]).key_type(),
            Some(report.registry_peer_id.clone()),
        );
        let root = client.fetch_root().expect("root verifies");
        let victim =
            crate::writer_handle::poll_now(hiding_link_below_root(cs.as_ref(), root.root_hash, &report.registry_peer_id))
                .expect("a memory store answers at once")
                .expect("a 24-name registry has such a link");
        let removed = remove_blob(dir.path(), &victim);
        assert!(removed, "the victim node must exist on disk as a content blob");

        assert_eq!(
            verify(),
            ExitCode::from(crate::content_site::publish::VERIFY_DEFECT_EXIT),
            "an incomplete closure must FAIL — every pointer still resolves and every body \
             still hashes, so this is the only check that can see it"
        );
    }

    /// **F9 — a registry signs `name → peer-id`, so the target has to BE one.**
    ///
    /// Found by typing the wrong thing: a `--bind=example.test=foundation@…` that
    /// put a directory slug where the peer-id belonged emitted a fully signed
    /// binding, and the only symptom appeared at the far end of the chain, on a
    /// consumer's machine, as *"the named peer-id carries no public key"*. The
    /// operator who could fix it saw a success message.
    ///
    /// Refused at the emitter, like D10, and **before anything is written** —
    /// with every offender named, not the first.
    #[test]
    fn a_target_that_is_not_a_peer_id_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let err = emit_registry(
            dir.path(),
            entity_crypto::Keypair::from_seed([0xE9; 32]),
            &[
                BindingSpec {
                    name: "ok.example".into(),
                    target_peer_id: target_pid(),
                    origin: Some(TEST_ORIGIN.into()),
                },
                BindingSpec {
                    name: "slug.example".into(),
                    target_peer_id: "foundation".into(),
                    origin: Some(TEST_ORIGIN.into()),
                },
                BindingSpec {
                    name: "empty.example".into(),
                    target_peer_id: String::new(),
                    origin: Some(TEST_ORIGIN.into()),
                },
            ],
            DEFAULT_TTL_MS,
            ISSUED_AT_MS,
        )
        .expect_err("a non-peer-id target must be refused");

        assert!(err.contains("slug.example"), "must name the offender: {err}");
        assert!(err.contains("empty.example"), "must name EVERY offender, not the first: {err}");
        assert!(!err.contains("ok.example"), "must not blame the valid one: {err}");
        assert!(
            std::fs::read_dir(dir.path()).unwrap().next().is_none(),
            "a refusal that leaves a half-registry behind is worse than the emit it prevented"
        );
    }

    /// The other half of F9's line, and the reason it is `validate` rather than
    /// `from_peer_id`: a **legacy SHA-256-form** peer-id is a legal target that
    /// our own consumer cannot pin without an out-of-band key. Refusing it would
    /// be this emitter deciding what other consumers may resolve, which is not
    /// its call. Well-formed is the bar; pinnable-by-us is not.
    #[test]
    fn a_legacy_form_target_is_still_issuable_because_it_is_still_a_peer_id() {
        let legacy = entity_crypto::Keypair::from_seed([0x7B; 32])
            .peer_id_with_hash_type(entity_crypto::HASH_TYPE_SHA256);
        let Ok(legacy) = legacy else {
            // Upstream refuses to CONSTRUCT this form for Ed25519 now
            // ("SHA-256-form is legacy-decode-only", Amendment 3). If it cannot
            // be built, it cannot be issued, and there is nothing to assert —
            // recorded rather than silently skipped.
            println!("legacy SHA-256-form is no longer constructible upstream — nothing to test");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let out = emit_registry(
            dir.path(),
            entity_crypto::Keypair::from_seed([0xEA; 32]),
            &[BindingSpec {
                name: "legacy.example".into(),
                target_peer_id: legacy.as_str().to_string(),
                origin: Some(TEST_ORIGIN.into()),
            }],
            DEFAULT_TTL_MS,
            ISSUED_AT_MS,
        );
        assert!(out.is_ok(), "a well-formed legacy-form target must still issue: {out:?}");
    }

    /// Delete the content blob for `hash`, wherever the sharded layout put it.
    /// Located by file NAME rather than by recomputing the shard path, so this
    /// keeps working if the layout changes.
    fn remove_blob(dir: &Path, hash: &Hash) -> bool {
        let want = hash.to_hex();
        fn walk(at: &Path, want: &str) -> bool {
            let Ok(rd) = fs::read_dir(at) else { return false };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if walk(&p, want) {
                        return true;
                    }
                } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == want) {
                    return fs::remove_file(&p).is_ok();
                }
            }
            false
        }
        walk(&dir.join("content"), &want)
    }

    /// The publisher this rig's name resolves to. Its own seed rather than a
    /// sibling fixture's: two scenarios sharing a publisher identity makes a
    /// failure in one ambiguous about which rig produced the tree on disk.
    const REGISTRY_WALK_AUTHOR_SEED: [u8; 32] = *b"the-author-a-registry-names\0\0\0\0\0";

    /// The registry that binds the NAME. Its own identity, because a registry
    /// is a separate peer — and the pin a consumer holds is this peer's id,
    /// never the publisher's.
    const REGISTRY_WALK_SEED: [u8; 32] = *b"the-registry-that-names-a-peer\0\0";

    /// The name the registry carries. A domain-shaped string because that is
    /// what a real binding holds, and one nobody else's fixture emits.
    const REGISTRY_WALK_NAME: &str = "author.example";

    /// ⭐⭐ **THE SAME-ORIGIN DEPLOYMENT: one domain serving a registry, a
    /// publisher's sites, and that publisher's feed — the shape that had no
    /// browser rig anywhere, and the shape a production incident came out of.**
    ///
    /// This is [`emit_published_feed_fixture`]'s tree plus two things: a
    /// `name_registry_pin` in the deployment document, and the registry's own
    /// signed tree layered into the same out-dir (the registry emit is additive,
    /// so it adds its peer's subtree and leaves the publisher's alone).
    ///
    /// **`@/` on the bind is the whole point.** It is what a single-domain
    /// registry publish emits, and it is stored trimmed, so the origin the
    /// binding carries is the empty string — this codebase's spelling of
    /// *same-origin*. On 2026-09-17 that value made
    /// `RegistryBrowserModel::open_in_site_browser` write an origin row that
    /// `origins::decode_origin` read as **no row at all**, which un-named the
    /// publisher for the whole profile, permanently, at `SOURCE_USER` priority
    /// where boot deliberately refuses to repair it.
    ///
    /// ⇒ ***the one e2e gate that resolves a registry name is deliberately
    /// CROSS-origin*** — `a_name_resolves_cross_origin_to_a_verified_page_in_a_browser`
    /// carries a control specifically to stop its rig degrading into same-host,
    /// which is the right design for what it measures and means its population
    /// structurally excludes the ordinary deployment. A same-origin arm needed
    /// its own rig; this is it.
    #[test]
    #[ignore = "e2e fixture generator; run by the e2e harness via --ignored"]
    fn emit_registry_walk_fixture() {
        let out = std::env::var("ENTITY_REGISTRY_WALK_OUT").unwrap_or_else(|_| "dist".to_string());
        let tmp = std::env::temp_dir()
            .join(format!("entity-registry-walk-fixture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let posts = tmp.join("posts");
        std::fs::create_dir_all(&posts).unwrap();
        // Three posts, and the newest is the one the gate reads back by body.
        // This rig's subject is the JOURNEY, not the walk — paging is
        // `a_published_feed_reaches_…`'s job and duplicating 34 posts here would
        // buy a slower gate and no new property.
        for (i, body) in ["the oldest thing here", "a middle post", "THE-NEWEST-POST-MARKER"]
            .iter()
            .enumerate()
        {
            std::fs::write(
                posts.join(format!("post-{i:02}.md")),
                format!(
                    "+++\ncreated_at = 2026-09-{:02}T09:00:00Z\ntitle = \"Post {i:02}\"\n+++\n{body}\n",
                    10 + i
                ),
            )
            .unwrap();
        }

        let author_hex = crate::vault_codec::seed_to_hex(&REGISTRY_WALK_AUTHOR_SEED);
        let registry_peer =
            entity_crypto::Keypair::from_seed(REGISTRY_WALK_SEED).peer_id().to_string();
        let author_peer =
            entity_crypto::Keypair::from_seed(REGISTRY_WALK_AUTHOR_SEED).peer_id().to_string();

        // 1. The publisher: sites + feed + a deployment document that pins the
        //    registry. The pin's origin half is omitted, which is same-origin —
        //    the registry lives on this domain too.
        assert_eq!(
            crate::content_site::publish::run(&[
                "publish".into(),
                "--demo-sites".into(),
                out.clone(),
                format!("--identity-seed={author_hex}"),
                format!("--ingest-feed={}", posts.display()),
                "--deployment-config".into(),
                "--set-home".into(),
                "--surface=chrome".into(),
                format!("--registry-pin={registry_peer}"),
            ]),
            std::process::ExitCode::SUCCESS,
            "the publisher's publish failed, so there is nothing for a name to resolve to"
        );

        // 2. The registry, into the SAME out-dir. `@/` is the same-origin bind,
        //    and it is the value this whole rig exists to put through the
        //    product. `--issued-at` pins the clock so two cuts of this fixture
        //    are byte-identical.
        // **The registry verb is `run` here; the publish verb is named in
        // full.** The two resolve different durable identities and parse
        // different positionals, and handing one's argv to the other silently
        // runs the wrong verb — caught the first time by publish's sites-axis
        // refusal firing, which is that refusal earning its keep somewhere
        // nobody designed it for.
        //
        // ⭐ **It lives HERE rather than beside the publish fixtures because
        // `tools/publish-doc-check.py` scans `publish.rs` for every `"--flag`
        // literal and holds it to the PUBLISH verb's documented flag table.**
        // `--bind` and `--issued-at` are the registry's, so a registry fixture
        // in that file reds the gate — correctly. The gate's subject is the
        // publish verb's flag surface, so the fix is the factoring and not a
        // row in somebody else's table.
        let registry_hex = crate::vault_codec::seed_to_hex(&REGISTRY_WALK_SEED);
        // ⛔ **THIS FIXTURE MUST NOT PIN THE CLOCK, AND THE REASON IS `B-28`.**
        //
        // It used to pass `--issued-at=1789000000000` — 2026-09-10 — for the
        // reason the flag exists: a pinned clock makes an emission
        // byte-reproducible. **That reasoning does not apply here and the cost
        // was a month-long fuse.** `DEFAULT_TTL_MS` is 30 days and
        // `peer_issued::resolve_one` checks the binding against the *real*
        // clock, so on **2026-10-10 00:26:40Z** this fixture began emitting a
        // binding that was already expired. The browser gate downstream went
        // red one day later, correctly refused the name, and reported it as a
        // product defect in the publication probe — two hypotheses, a kernel
        // bump as a suspect, and a whole session's budget pointed away from a
        // rig that had simply gone out of date.
        //
        // **Byte-identity buys this rig nothing**: `stage_registry_walk_spa`
        // re-cuts the fixture from scratch on every run and the browser
        // consumes it in the same run. Nothing compares two cuts. The pin was
        // load-bearing for *corpus* emission (see `--issued-at`'s own doc) and
        // decorative here.
        //
        // ⇒ **issue at the real clock, so the binding is live by construction
        // whenever the gate runs.** The note at `DEFAULT_TTL_MS` already warned
        // that a wrong-unit `issued_at` is "resolvable in no test that uses a
        // real clock"; this is the same hazard on the other axis — not the
        // wrong unit, the wrong *age* — and it arrived in a fixture rather than
        // in the product.
        let issued_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .expect("the host clock is after the epoch");
        assert_eq!(
            run(&[
                "registry".into(),
                out.clone(),
                format!("--bind={REGISTRY_WALK_NAME}={author_peer}@/"),
                format!("--identity-seed={registry_hex}"),
                format!("--issued-at={issued_at_ms}"),
            ]),
            std::process::ExitCode::SUCCESS,
            "the registry publish failed, so the name cannot resolve"
        );
        // ⭐ **The enforcement point, so a re-pin cannot be silent.** A future
        // session with a byte-reproducibility problem will reach for
        // `--issued-at=<constant>` again; this makes that choice fail HERE, at
        // the fixture, with its own reason — instead of three weeks later as a
        // red in a browser gate about something else. A rig may not hand the
        // product a premise that expired.
        let expires_at_ms = issued_at_ms + DEFAULT_TTL_MS;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .expect("the host clock is after the epoch");
        assert!(
            expires_at_ms > now_ms,
            "this fixture emitted an ALREADY-EXPIRED binding (issued {issued_at_ms}, \
             ttl {DEFAULT_TTL_MS} ms, expires {expires_at_ms}, now {now_ms}). The \
             product will refuse the name and every gate downstream will red for a \
             reason that has nothing to do with the product — that is B-28. If a \
             pinned clock is genuinely needed here, the TTL has to be pinned with it."
        );

        // Every id comes out of the ARTIFACT side, not re-derived in the
        // harness: the browser's belief comes from these bytes, so the gate's
        // notion of who it is reading must come from the same place.
        std::fs::write(
            std::path::Path::new(&out).join("registry-walk-fixture.json"),
            format!(
                "{{\n  \"author\": \"{author_peer}\",\n  \
                 \"registry\": \"{registry_peer}\",\n  \
                 \"name\": \"{REGISTRY_WALK_NAME}\",\n  \
                 \"newest_body\": \"THE-NEWEST-POST-MARKER\"\n}}\n"
            ),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
