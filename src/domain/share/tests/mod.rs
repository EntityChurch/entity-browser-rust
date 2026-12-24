use super::*;

/// ⛔⛔ `B-161`: the reconcile never authors from a partial share set. Two
/// shares, one held and not read yet (every share after a boot, since core
/// step 5 (e)): authoring then would leave the unread one's grant out of
/// the policy — a revocation nobody asked for. The pass reads by dispatch,
/// which AWAITS the cold body, so the entry it writes carries both.
///
/// Falsify: read the share set from the mirror (`read_own_shares`); the
/// entry carries one share's grants.
#[tokio::test]
async fn the_policy_is_never_authored_from_a_share_set_still_being_read() {
    let store = std::sync::Arc::new(crate::adapters::entity::dispatch_ext::tests::WaitsOnceStore::default());
    let (peers, pid) = crate::adapters::entity::peers::Peers::new_direct_over_store(store.clone());
    // A real PeerID: the pass dispatches `configure`, which refuses a key
    // that is not one.
    let reader = entity_crypto::Keypair::generate().peer_id().to_string();
    let reader = reader.as_str();
    let member = || vec![AudienceMember::direct(reader, 1)];
    let read = Share::folder(&pid, "b161-read", "Read at once", member(), 1);
    let cold = Share::folder(&pid, "b161-cold", "Still on disk", member(), 2);
    let path_of = |s: &Share| crate::app_paths::share_path(crate::app_paths::APP_ID, &pid, &s.id());
    let cold_entity = share_entity(&cold).unwrap();
    store.keep_on_medium(cold_entity.content_hash);
    peers.seed_write(&pid, path_of(&read), share_entity(&read).unwrap());
    peers.seed_write(&pid, path_of(&cold), cold_entity);
    assert_eq!(read_own_shares(&peers, &pid).len(), 1, "fixture: the mirror's read leaves the cold share out");

    let outcome = ShareSync::new(&peers, &pid).sync_awaited(&peers).await;
    assert!(outcome.settled(), "{outcome:?}");
    let key = policy_key_for(reader);
    let dispatch = peers.dispatch_handle(&pid).unwrap();
    let ledger = read_ledger_awaited(&dispatch, &pid).await.unwrap();
    let want = policy_writes_for(&[read, cold], &pid, std::slice::from_ref(&key), &[]);
    assert!(
        same_grants(&ledger[&key].grants, &want[0].1),
        "the entry was authored from a partial set: {:?}",
        ledger[&key].grants.len()
    );
}

const CREATED: u64 = 1_760_000_000_000;
const ADDED: u64 = 1_760_000_000_001;
const ME: &str = "MEPID";

/// ⭐ `B-441`: the standing floor every key the reconcile writes carries — `get` on the owner's feed
/// profile, so every admitted peer can read its name. An entry with nothing shared is this, not empty.
fn floor() -> Vec<GrantEntry> {
    entity_sdk_files::share::policy::standing_grants(ME)
}

/// `grants` less [`floor`]: what a share itself derived.
fn without_floor(grants: &[GrantEntry]) -> Vec<GrantEntry> {
    let f = floor();
    grants.iter().filter(|g| !f.contains(g)).cloned().collect()
}

fn blob_hash() -> Hash {
    Hash::compute("system/content/blob", b"some file bytes")
}

/// A public file share — so, an `app/share/publication`.
fn file_share() -> Share {
    Share {
        title: "notes.txt".to_string(),
        target: ShareTarget::Blob(blob_hash()),
        audience: Audience::Public,
        note: None,
        created_at: CREATED,
        size: Some(4096),
        from: ME.to_string(),
        unsettled: false,
        settled_at: None,
    }
}

/// A site share to one named peer — so, an `app/share/record`.
fn site_share() -> Share {
    Share {
        title: "My blog".to_string(),
        target: ShareTarget::Prefix("/MEPID/sites/blog/".to_string()),
        audience: Audience::peer("ALICE", ADDED),
        note: None,
        created_at: CREATED,
        size: None,
        from: ME.to_string(),
        unsettled: false,
        settled_at: None,
    }
}

/// Build a `{type, data}` entity from `data` field pairs, the way a
/// stranger's publisher would.
fn entity_of(ty: &str, data: Vec<(Value, Value)>) -> Entity {
    Entity::new(ty, to_ecf(&Value::Map(data))).expect("entity")
}

fn a_target() -> Value {
    Value::Map(vec![
        (text("tag"), text("prefix")),
        (text("path"), text("/P/x/")),
    ])
}

#[test]
fn the_audience_decides_the_type_not_a_field() {
    // The §2.5 split, asserted at the only place it is observable from
    // outside: the entity's own type tag.
    assert_eq!(
        share_entity(&file_share()).expect("encode").entity_type,
        SHARE_PUBLICATION_TYPE,
        "a public share is a publication"
    );
    assert_eq!(
        share_entity(&site_share()).expect("encode").entity_type,
        SHARE_RECORD_TYPE,
        "an audience-bearing share is a record"
    );

    let mut mine = file_share();
    mine.audience = Audience::self_only();
    assert_eq!(
        share_entity(&mine).expect("encode").entity_type,
        SHARE_RECORD_TYPE,
        "self-only is a record with an empty audience, NOT a publication"
    );
}

#[test]
fn a_share_round_trips_through_its_entity() {
    for share in [file_share(), site_share()] {
        let entity = share_entity(&share).expect("encode");
        let back = decode_share(&entity, ME).expect("decode");

        // Every declared field survives...
        assert_eq!(back.title, share.title);
        assert_eq!(back.target, share.target);
        assert_eq!(back.audience, share.audience);
        assert_eq!(back.note, share.note);
        assert_eq!(back.created_at, share.created_at);
        // ...and the publisher comes back, from the namespace.
        assert_eq!(back.from, ME);
    }
}

#[test]
fn a_note_survives_the_round_trip_and_an_absent_one_stays_absent() {
    // `? note` is optional, so an absent note must not come back as
    // `Some("")` — that is a different value and it would render as an
    // empty description rather than none at all.
    let mut noted = site_share();
    noted.note = Some("drafts, not the live site".to_string());
    let back = decode_share(&share_entity(&noted).expect("encode"), ME).expect("decode");
    assert_eq!(back.note.as_deref(), Some("drafts, not the live site"));

    let back = decode_share(&share_entity(&site_share()).expect("encode"), ME).expect("decode");
    assert_eq!(back.note, None);
}

#[test]
fn the_publisher_is_the_namespace_and_never_a_field_in_the_body() {
    // The old encoding carried `from` in the body, which made a stranger's
    // claim about their own identity indistinguishable from a fact. Assert
    // both halves: the field is gone from the wire, and a body that tries
    // to smuggle one back cannot override the namespace.
    let entity = share_entity(&file_share()).expect("encode");
    let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    let keys: Vec<&str> = value
        .as_map()
        .expect("map")
        .iter()
        .filter_map(|(k, _)| k.as_text())
        .collect();
    assert!(!keys.contains(&"from"), "`from` must not be on the wire: {keys:?}");

    let liar = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
            (text("from"), text("SOMEONE-ELSE")),
        ],
    );
    let decoded = decode_share(&liar, "REAL-PUBLISHER").expect("decodes");
    assert_eq!(
        decoded.from, "REAL-PUBLISHER",
        "the namespace outranks anything the body says about who wrote it"
    );
}

#[test]
fn only_the_declared_fields_reach_the_wire() {
    // SHARE-1/SHARE-2 assert the record encoding is byte-stable
    // cross-impl, which an encoder that always adds a key of its own can
    // never satisfy. This is the gate on that: the key SET, exactly.
    //
    // Spelled as literals rather than via the module's own constants — a
    // test written in the constants follows a rename and can never catch
    // one, which is the same reason the window-index schema is pinned by
    // literal.
    let publication = share_entity(&file_share()).expect("encode");
    let value: Value = ciborium::from_reader(publication.data.as_slice()).expect("cbor");
    let mut keys: Vec<&str> = value
        .as_map()
        .expect("map")
        .iter()
        .filter_map(|(k, _)| k.as_text())
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["created_at", "target", "title"],
        "a publication carries exactly §2.5's fields — no kind, no from, no size"
    );

    let record = share_entity(&site_share()).expect("encode");
    let value: Value = ciborium::from_reader(record.data.as_slice()).expect("cbor");
    let mut keys: Vec<&str> = value
        .as_map()
        .expect("map")
        .iter()
        .filter_map(|(k, _)| k.as_text())
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["audience", "created_at", "target", "title"],
        "a record is the same plus `audience` — §2.5's 'nothing else differs'"
    );
}

#[test]
fn a_targets_variant_is_carried_by_a_tag_not_inferred_from_which_key_is_present() {
    // §2.2's `share-target` is TAGGED — "no untagged ambiguity". The old
    // encoding put `blob` and `prefix` at the top level as siblings and
    // guessed from which one it found.
    let entity = share_entity(&site_share()).expect("encode");
    let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    let target = value
        .as_map()
        .expect("map")
        .iter()
        .find(|(k, _)| k.as_text() == Some("target"))
        .map(|(_, v)| v.clone())
        .expect("target");
    let fields: Vec<&str> = target
        .as_map()
        .expect("target is a map")
        .iter()
        .filter_map(|(k, _)| k.as_text())
        .collect();
    assert!(fields.contains(&"tag"), "the target must be tagged: {fields:?}");
    assert!(fields.contains(&"path"), "a prefix target names a path: {fields:?}");

    // And a tag we do not know is fatal, because the target is what the
    // grant is derived from — unlike `via`, which is a UI hint.
    let unknown = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![
            (text("title"), text("x")),
            (text("created_at"), uinteger(CREATED)),
            (
                text("target"),
                Value::Map(vec![
                    (text("tag"), text("hologram")),
                    (text("path"), text("/P/x/")),
                ]),
            ),
        ],
    );
    assert_eq!(
        decode_share(&unknown, ME),
        Err(ShareDecodeError::Malformed("unknown target tag"))
    );
}

#[test]
fn a_blob_targets_hash_is_self_describing_and_not_a_fixed_width() {
    // SHARE-5. `content-hash = bstr` carries the format code first and the
    // digest length follows from it; a 32-byte assumption re-locks the cage
    // the hash-agility arc removed.
    let entity = share_entity(&file_share()).expect("encode");
    let value: Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    let target = value
        .as_map()
        .expect("map")
        .iter()
        .find(|(k, _)| k.as_text() == Some("target"))
        .map(|(_, v)| v.clone())
        .expect("target");
    let hash_bytes = target
        .as_map()
        .expect("map")
        .iter()
        .find(|(k, _)| k.as_text() == Some("hash"))
        .and_then(|(_, v)| v.as_bytes())
        .expect("hash bstr")
        .to_vec();
    assert_ne!(
        hash_bytes.len(),
        32,
        "a bare 32-byte digest would mean the format code was dropped"
    );
    assert_eq!(
        Hash::from_bytes(&hash_bytes).expect("round-trips through the format code"),
        blob_hash()
    );
}

#[test]
fn a_wrong_type_or_malformed_body_is_refused_rather_than_panicking() {
    let wrong = entity_of("app/entity-browser/file-offer", vec![]);
    assert_eq!(
        decode_share(&wrong, ME),
        Err(ShareDecodeError::NotAShare {
            entity_type: "app/entity-browser/file-offer".to_string()
        }),
        "not-a-share is its own outcome, not a malformed one"
    );

    // Right type, no target at all — a share pointing at nothing is not a
    // share, and a stranger can write exactly this.
    let targetless = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![
            (text("title"), text("x")),
            (text("created_at"), uinteger(CREATED)),
        ],
    );
    assert_eq!(
        decode_share(&targetless, ME),
        Err(ShareDecodeError::Malformed("no target"))
    );

    // `created_at` is REQUIRED, so its absence is malformed rather than a
    // silent zero — a share dated 1970 is a fact nobody authored.
    let undated = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![(text("title"), text("x")), (text("target"), a_target())],
    );
    assert_eq!(
        decode_share(&undated, ME),
        Err(ShareDecodeError::Malformed("no created_at"))
    );
}

#[test]
fn a_publication_carrying_an_audience_is_refused_as_invalid_for_its_type() {
    // SHARE-8, and the reason it must be a REFUSAL: V7 §2.6 makes unknown
    // fields MUST-ignore, so the tolerant reading silently launders the one
    // shape this type exists to exclude into an ordinary-looking row.
    let smuggled = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
            (
                text("audience"),
                Value::Array(vec![audience_entry_value(&AudienceMember::direct(
                    "ALICE", ADDED,
                ))]),
            ),
        ],
    );
    assert_eq!(
        decode_share(&smuggled, ME),
        Err(ShareDecodeError::InvalidForType(
            "an app/share/publication must not carry an audience"
        )),
        "and it is INVALID-FOR-TYPE, never merged into malformed — a \
         deliberate schema violation is not a corrupt byte"
    );

    // The other half of SHARE-8: a publication of a subtree is ordinary.
    let prefix_publication = entity_of(
        SHARE_PUBLICATION_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
        ],
    );
    let decoded = decode_share(&prefix_publication, ME).expect("accepted as ordinary");
    assert_eq!(decoded.audience, Audience::Public);
    assert_eq!(decoded.target, ShareTarget::Prefix("/P/x/".to_string()));
}

#[test]
fn an_empty_audience_is_self_only_and_never_public() {
    // SHARE-7 — the state the split exists to keep distinct, and the
    // intuitive-and-wrong reading this vector is named for.
    let empty = entity_of(
        SHARE_RECORD_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
            (text("audience"), Value::Array(vec![])),
        ],
    );
    let decoded = decode_share(&empty, ME).expect("decodes");
    assert!(decoded.audience.is_self_only());
    assert_ne!(
        decoded.audience,
        Audience::Public,
        "an authored share with no members yet is NOT offered to everyone"
    );
    // And the consequence that makes it matter: nobody is authorized.
    assert!(policy_keys(&decoded.audience).is_empty());
}

#[test]
fn a_malformed_audience_member_fails_the_whole_record() {
    // A partial audience is not a smaller truth — it either under-reports
    // or over-reports who was granted access, and both author the wrong
    // policy. Same rule the window index runs on.
    let mixed = entity_of(
        SHARE_RECORD_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
            (
                text("audience"),
                Value::Array(vec![
                    audience_entry_value(&AudienceMember::direct("ALICE", ADDED)),
                    // Right shape, wrong type tag.
                    Value::Map(vec![
                        (text("type"), text("app/share/record")),
                        (
                            text("data"),
                            Value::Map(vec![(text("grantee"), text("BOB"))]),
                        ),
                    ]),
                ]),
            ),
        ],
    );
    assert!(
        matches!(decode_share(&mixed, ME), Err(ShareDecodeError::Malformed(_))),
        "one bad member must fail the record, not yield a shorter audience"
    );
}

#[test]
fn an_unknown_via_is_dropped_but_the_member_survives() {
    // The asymmetry against the target tag: `via` is informative-for-UI and
    // reaches no authority decision, so an unreadable one costs a hint.
    // An unreadable target would cost us the extent the grant is built from.
    let entry = Value::Map(vec![
        (text("type"), text(AUDIENCE_ENTRY_TYPE)),
        (
            text("data"),
            Value::Map(vec![
                (text("grantee"), text("ALICE")),
                (text("via"), text("telepathy")),
                (text("added_at"), uinteger(ADDED)),
            ]),
        ),
    ]);
    let e = entity_of(
        SHARE_RECORD_TYPE,
        vec![
            (text("title"), text("x")),
            (text("target"), a_target()),
            (text("created_at"), uinteger(CREATED)),
            (text("audience"), Value::Array(vec![entry])),
        ],
    );
    let decoded = decode_share(&e, ME).expect("decodes");
    let Audience::Direct(members) = &decoded.audience else {
        panic!("expected a record audience");
    };
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].grantee, "ALICE");
    assert_eq!(members[0].via, None, "an unreadable hint is dropped");
    assert_eq!(
        policy_keys(&decoded.audience),
        vec!["ALICE".to_string()],
        "and the member is still authorized — the hint was never the audience"
    );
}

#[test]
fn a_records_audience_authorizes_every_member_separately() {
    // §3: a group audience is materialized as one entry per member, each
    // with its own minted token. The singular `policy_key` this replaced
    // could only ever express one of them.
    let mut share = site_share();
    share.audience = Audience::Direct(vec![
        AudienceMember::direct("ALICE", ADDED),
        AudienceMember::direct("BOB", ADDED),
        AudienceMember {
            grantee: "CAROL".to_string(),
            via: Some(AudienceOrigin::Group),
            added_at: ADDED,
            versions: false,
        },
    ]);
    let back = decode_share(&share_entity(&share).expect("encode"), ME).expect("decode");
    assert_eq!(back.audience, share.audience, "all three survive the wire");

    let entries = policy_entries(&[share], ME, &[]);
    let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["ALICE", "BOB", "CAROL"], "one entry per member");
    for (_, grants) in &entries {
        // The share's own handler entries and nothing derived — there is no
        // delivery callback since deliver-token DRAFT 2 (`B-191`).
        assert_eq!(
            without_floor(grants).len(),
            3,
            "the share's tree and watch entries (a site keeps no bytes, `B-188`) and its signature `get`"
        );
        // …and the floor, in every member's own entry: an entry suppresses `default` (`B-441`).
        assert!(floor().iter().all(|g| grants.contains(g)), "a member's entry without the floor");
    }
}

/// An entity **exactly as the pre-0b build wrote it** — `app/share/manifest`
/// with a flat body, a `kind` token, an audience token, a `from` field and
/// sibling `blob`/`prefix` keys.
///
/// Hand-built from literals on purpose. The standing check the `app/site-asset`
/// arc earned is *decode something a PREVIOUS BUILD wrote before you believe
/// any gate*, and its root cause was that **every fixture in every gate had
/// been written by the new encoder**. A fixture produced by calling anything
/// in this module today would reproduce that hole exactly.
fn pre_0b_manifest() -> Entity {
    Entity::new(
        "app/share/manifest",
        to_ecf(&Value::Map(vec![
            (text("title"), text("notes.txt")),
            (text("kind"), text("file")),
            (text("audience"), text("public")),
            (text("from"), text(ME)),
            (text("blob"), ecf_bytes(blob_hash().to_bytes())),
            (text("size"), integer(4096)),
        ])),
    )
    .expect("entity")
}

#[test]
fn a_share_written_by_the_previous_build_is_refused_not_silently_emptied() {
    // THE FAILURE THIS RULES OUT is the one the asset audit found: a stale
    // shape decoding to a well-formed value carrying nothing, on the
    // SUCCESS path, indistinguishable from a real empty. Here the old tag
    // is not a share type at all, so it is a refusal — and `NotAShare` is
    // its own outcome, so a log can say which of the three happened.
    assert_eq!(
        decode_share(&pre_0b_manifest(), ME),
        Err(ShareDecodeError::NotAShare {
            entity_type: "app/share/manifest".to_string()
        })
    );

    // DELIBERATELY NO LEGACY READ, and the discriminating question is the
    // asset audit's own: WHICH ARM SERVES THE STALE COPY? Here, none.
    // Nothing in the product decodes a share entity — the read-side listing
    // is the next slice — so an old row is inert rather than stale, and the
    // live file-transfer listing reads `file_offer`'s own manifest, which
    // this change does not touch. Contrast the asset case, where a
    // cache-before-network arm meant a returning visitor could never heal.
    //
    // The cost of a legacy read would be concrete: the retired tag would
    // stay in product code, and `implemented-undeclared app/share/manifest`
    // is exactly the debt this phase exists to pay.
}

#[test]
fn an_old_row_is_skipped_by_the_reconcile_rather_than_authoring_a_wrong_union() {
    // The consequence that matters, since the policy union is the one thing
    // a share entity still drives. An undecodable row contributes NO key,
    // so it cannot widen anyone's access — the fail-closed direction.
    //
    // STATED BOUND, not a claim of cleanliness: the reconcile sweeps only
    // keys its ledger names (`B-164`), so an entry a build before the ledger
    // authored, whose last share went with no pass after it, is not swept.
    assert!(
        decode_share(&pre_0b_manifest(), ME).is_err(),
        "precondition: the old row does not decode"
    );
    assert!(
        policy_entries(&[], ME, &[]).is_empty(),
        "a share set that skipped the old row authors nothing for it"
    );
}

/// A stand-in for "what this deployment already intends to allow at
/// `request`" — deliberately unlike any grant a share produces, so a test
/// cannot pass by coincidence.
fn request_baseline() -> Vec<GrantEntry> {
    vec![GrantEntry {
        readable: true,
        handlers: PathScope::new(vec!["system/query".to_string()]),
        resources: PathScope::new(vec!["/MEPID/public/*".to_string()]),
        operations: IdScope::new(vec!["query".to_string()]),
        peers: None,
        constraints: None,
        allowances: None,
    }]
}

#[test]
fn the_fallback_entry_is_never_written_narrower_than_the_deployments_own_intent() {
    // SHARE v0.2.1 §2.5's `[SHOULD]`. The `default` entry is a UNION TERM
    // at §4.4 and a CEILING at `request`, so an entry carrying only the
    // publication's read grants silently narrows what every unlisted peer
    // may request. Both facts have to hold at once, which is why this
    // asserts the publication's grant is STILL there.
    let base = request_baseline();
    let entries = policy_entries(&[file_share()], ME, &base);
    let (key, grants) = entries.iter().find(|(k, _)| k == "default").expect("default written");
    assert_eq!(key, "default");
    assert!(
        grants.contains(&base[0]),
        "the deployment's request baseline must survive: {grants:?}"
    );
    assert!(
        grants.iter().any(|g| g.handlers.include.contains(&"system/content".to_string())),
        "and the publication is still reachable — SHARE-10 needs BOTH halves, and a run \
         asserting only the fetch reports success while the regression is live"
    );
}

#[test]
fn a_named_peers_entry_never_picks_up_the_fallback_baseline() {
    // The baseline is the FALLBACK segment's, because that is the entry
    // §6.2 resolves for a peer with no entry of its own. Unioning it into
    // ALICE's entry would hand a named peer authority the deployment
    // scoped to strangers — a widening, where the whole rule is about not
    // narrowing.
    let entries = policy_entries(&[site_share()], ME, &request_baseline());
    let (key, grants) = &entries[0];
    assert_eq!(key, "ALICE");
    assert!(
        !grants.contains(&request_baseline()[0]),
        "the fallback baseline must not reach a named peer's entry"
    );
}

#[test]
fn withdrawing_the_last_publication_leaves_the_request_path_where_it_found_it() {
    // **The withdrawal path is SHARE-10 at full strength**, and it is
    // sharper than the vector as written: `SHARE-10` is about CREATING a
    // `default` entry, and this EMPTIES one. An empty grants array is a
    // ceiling that permits nothing, so every unlisted peer's `request`
    // fails subset-validation — right for a named peer, where empty IS the
    // revocation, and wrong here.
    let key = POLICY_FALLBACK_SEGMENT.to_string();
    let base = request_baseline();

    let after = policy_writes_for(&[], ME, std::slice::from_ref(&key), &base);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].0, key);
    assert_eq!(
        after[0].1,
        [base, floor()].concat(),
        "the last publication going must revoke the publication and NOTHING ELSE"
    );

    // **The stated bound, changed by `B-441` (12-21 (r)).** With no baseline the same withdrawal
    // wrote an EMPTY `default` — a ceiling of nothing for every peer with no entry of its own. It now
    // writes the standing floor (`get` on the owner's feed profile) and nothing else: never empty, and
    // never wider than the floor. *No entry at all* is still not expressible (`configure` has no removal
    // verb); this assertion is the one to change the day it is.
    let unmitigated = policy_writes_for(&[], ME, std::slice::from_ref(&key), &[]);
    assert_eq!(unmitigated[0].1, floor(), "the floor, and nothing a publication granted");
}

#[test]
fn a_shares_size_is_not_persisted_and_the_decode_says_so() {
    // A STATED BOUND, pinned rather than hidden: `size` left the wire so
    // the encoding could be byte-stable cross-impl. A surface that needs a
    // blob's length asks the content store; the live file-transfer listing
    // reads `file_offer`'s own manifest, which is untouched.
    let share = file_share();
    assert_eq!(share.size, Some(4096), "it survives in-process");
    let back = decode_share(&share_entity(&share).expect("encode"), ME).expect("decode");
    assert_eq!(back.size, None, "and it does not survive the wire");
}

/// `advertised_served_scope`'s shape, rebuilt here: **one advertised entry
/// per registered handler pattern**, resources `/*/*`, operations `*`,
/// `peers` all.
///
/// ⚠ **Duplicated from `core/peer/src/connection.rs` on purpose** — that
/// function is private to the kernel and takes a live `PeerShared`, and the
/// property under test is a property of **our grant's shape**, which must
/// hold without standing up a peer. The two places to keep in step are
/// named in each other's comments; the end-to-end arm that would catch a
/// drift between them is `feed_peer`'s live read.
fn advertised_like_the_kernel(handlers: &[&str]) -> Vec<GrantEntry> {
    handlers
        .iter()
        .map(|h| GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![h.to_string()]),
            resources: PathScope::new(vec!["/*/*".into()]),
            operations: IdScope::new(vec!["*".into()]),
            peers: Some(IdScope::all()),
            constraints: None,
            allowances: None,
        })
        .collect()
}

/// ⛔⛔ **THE GATE FOR THE DEFECT THE `I-1` CUTOVER EXPOSED.**
///
/// A share's grants must survive the §3 advertisement filter, and the
/// filter asks whether each entry is a subset of **one** advertised entry
/// (`advertisement_covers`: `advertised.iter().any(…)`). A single entry
/// naming both `system/tree` and `system/content` is a subset of neither
/// single-handler advertisement, so it was **dropped wholesale** and every
/// share authorized nothing. See [`Share::grants`].
///
/// ⭐ **This is the assertion the old test could not make**, and the reason
/// is worth keeping: it asserted
/// `g.handlers.include.contains("system/tree")` **and**
/// `contains("system/content")` — i.e. it asserted *precisely the shape
/// that was broken*, and passed. A gate on a value's contents cannot see a
/// rule about the value's partitioning (`AP82`'s neighbourhood: the fact
/// lived in how many entries there were, and nothing looked at that).
#[test]
fn every_grant_entry_is_covered_by_a_single_handler_advertisement() {
    let advertised = advertised_like_the_kernel(&[
        "system/tree",
        "system/content",
        "system/subscription",
    ]);
    // A folder's bytes are the files handler's, which the peer advertises
    // once `crate::domain::files::person_files::handler::install` has registered it.
    let with_files = advertised_like_the_kernel(&["system/tree", crate::domain::files::person_files::handler::PATTERN, "system/subscription"]);
    let folder = Share::folder("MEPID", &crate::domain::files::person_files::mint_folder_id(), "F", Vec::new(), 1);
    for g in folder.grants("MEPID") {
        assert!(entity_capability::advertisement_covers(&with_files, &g, "MEPID"), "dropped: {g:?}");
    }
    // A long post's bytes are the feed handler's (`B-364`), advertised once it is installed.
    let with_feed = advertised_like_the_kernel(&["system/tree", entity_sdk_feed_handler::PATTERN, "system/subscription"]);
    let feed = Share::feed("MEPID", 1);
    assert!(
        feed.grants("MEPID").iter().any(|g| g.handlers.include == vec![entity_sdk_feed_handler::PATTERN.to_string()]),
        "the feed share grants its handler, or a long post reads as its title (B-364)"
    );
    for g in feed.grants("MEPID") {
        assert!(entity_capability::advertisement_covers(&with_feed, &g, "MEPID"), "dropped: {g:?}");
    }
    for share in [file_share(), site_share()] {
        let grants = share.grants("MEPID");
        assert_eq!(
            grants.len(),
            if matches!(share.target, ShareTarget::Blob(_)) { 4 } else { 3 },
            "one entry per handler — a share reads the tree, reads the content store if \
             its subject keeps bytes (a site does not, `B-188`), and is WATCHABLE (`system/subscription`, which is what lets it be kept \
             current rather than polled)"
        );
        for g in &grants {
            assert_eq!(
                g.handlers.include.len(),
                1,
                "an entry naming {} handlers is a subset of no single advertisement and \
                 is DROPPED by `assemble_inbound_grants`, silently: {:?}",
                g.handlers.include.len(),
                g.handlers.include
            );
            assert!(
                entity_capability::advertisement_covers(&advertised, g, "MEPID"),
                "the §3 advertisement filter drops this entry, so the share authorizes \
                 nothing: {:?}",
                g
            );
        }
    }
}

/// ⚠ **Read-only is asserted as an ALLOW-LIST, not as a deny-list of five
/// verbs.** The old version of this test required every entry to carry
/// `get` **and** `list`, which stopped being the right question the moment
/// a third entry carried `subscribe` instead — and a deny-list of
/// `["put", "write", "remove", "ingest", "*"]` is satisfied by any verb
/// nobody thought to list. The property that must hold is *every operation
/// in every entry is a read*, so the gate enumerates the reads and refuses
/// anything else, including a verb invented tomorrow.
#[test]
fn a_grant_is_read_only_and_the_set_names_every_handler_it_needs() {
    /// Every operation a share may carry, and why each is a read.
    const READS: &[&str] = &[
        "get",         // one entity
        "list",        // the names under a prefix
        "subscribe",   // tell me when one of those changes
        "unsubscribe", // stop telling me
        "fetch",       // a folder's versions, when the person said so (F-12)
        "fetch-entities",
        "get-request", // the bytes a record names, at a path this share lets you get (`B-189`, `B-364`)
        "get-version-request", // ...as the record at that path in a past version names them, only with F-12's versions (`B-371`, FILES A18-2)
    ];
    // ⛔ F-6's gate (`crate::domain::files::person_files::handler`'s module doc): **a folder share
    // takes no write.** The files handler trusts the record bound at a path;
    // a share that let its reader bind one could name another folder's blob.
    let folder = Share::folder("MEPID", &crate::domain::files::person_files::mint_folder_id(), "F", Vec::new(), 1);
    // *Can edit*'s grant is the widest a folder member holds.
    for g in folder.grants_for("MEPID", true) {
        for op in &g.operations.include {
            assert!(READS.contains(&op.as_str()), "a FOLDER share granted {op:?} on {:?}", g.handlers.include);
        }
    }
    // ⛔ `B-364`, `DESIGN-2026-12-12-a` D2: **a feed share takes no write either.** The feed
    // handler trusts the entry bound at a path because only the owner binds under the feed prefix;
    // a share that let its reader bind one could name any blob the owner holds.
    let feed = Share::feed("MEPID", 1);
    for g in feed.grants_for("MEPID", true) {
        for op in &g.operations.include {
            assert!(READS.contains(&op.as_str()), "the FEED share granted {op:?} on {:?}", g.handlers.include);
        }
    }
    let grants = file_share().grants("MEPID");
    let handlers: Vec<&String> = grants.iter().flat_map(|g| &g.handlers.include).collect();
    for needed in ["system/tree", "system/content", "system/subscription"] {
        assert!(
            handlers.contains(&&needed.to_string()),
            "a share must name {needed}: {handlers:?}"
        );
    }
    // The tree half still carries the read pair — the thing a puller does.
    let tree = grants
        .iter()
        .find(|g| g.handlers.include == vec!["system/tree".to_string()])
        .expect("a tree entry");
    assert!(tree.operations.include.contains(&"get".to_string()));
    assert!(tree.operations.include.contains(&"list".to_string()));

    for g in &grants {
        assert!(!g.operations.include.is_empty(), "an entry granting no operation is dead");
        for op in &g.operations.include {
            assert!(
                READS.contains(&op.as_str()),
                "a share granted {op:?} on {:?} — sharing is READING. If this is a new \
                 read verb, add it to READS with the sentence that says why it is one; \
                 if it mutates, it does not belong in a share",
                g.handlers.include
            );
        }
    }
}

/// **FILES A12-2 (`FILES-FOLLOW-ON-THE-HEAD`):** the follower's watch is on the
/// head `system/revision/{H}/head`, and only inside the versions grant. A share
/// with versions names that one path (never `system/revision/*`); a share
/// without them does not get the head watch at all.
#[test]
fn the_head_watch_is_granted_with_versions_and_only_with_them() {
    let id = crate::domain::files::person_files::mint_folder_id();
    let prefix = crate::domain::files::person_files::folder_prefix("MEPID", &id);
    let head = crate::domain::files::person_files::revision_head_path("MEPID", &prefix);
    let share = Share::folder("MEPID", &id, "F", Vec::new(), 1);
    let watched = |versions: bool| -> Vec<String> {
        share
            .grants_for("MEPID", versions)
            .into_iter()
            .filter(|g| g.handlers.include == vec!["system/subscription".to_string()])
            .flat_map(|g| g.resources.include)
            .collect()
    };
    assert!(watched(true).contains(&head), "a member who can edit must be granted the head watch {head}: {:?}", watched(true));
    assert!(!watched(false).contains(&head), "a member who can view was granted the head watch: {:?}", watched(false));
    for r in watched(true) {
        assert!(r == head || !r.contains("system/revision"), "the head watch is the one revision path, never a wildcard: {r}");
    }
}

/// ⛔⛔ **`B-102`, as the two halves of one finding:** a per-file offer
/// share does **not** name the prefix the live listing reads, and the offer
/// LIST share does.
///
/// `file_offer::list_offers` dispatches `system/tree:list` at
/// `offers_prefix`. A blob share's tree resources are the *share manifest*
/// and the *shares* prefix — a different subtree — so for as long as the
/// offer path published only the per-file row, an authorized reader had no
/// authorized way to discover one offer. Invisible before `I-1` (the
/// advertisement filter and the whole check are skipped under
/// `debug_open_grants`) and a flat `403` after it.
#[test]
fn a_blob_share_does_not_authorize_the_offer_listing_and_the_list_share_does() {
    let offers = crate::app_paths::offers_prefix(crate::app_paths::APP_ID, ME);

    let per_file = file_share().grants(ME);
    let per_file_tree: Vec<String> = per_file
        .iter()
        .filter(|g| g.handlers.include == vec!["system/tree".to_string()])
        .flat_map(|g| g.resources.include.clone())
        .collect();
    assert!(
        !per_file_tree.iter().any(|r| r.starts_with(&offers)),
        "⛔ the defect: a blob share names {per_file_tree:?}, none of it under {offers}"
    );

    let list = Share::offer_list(ME, CREATED);
    assert_eq!(
        list.audience,
        Audience::Public,
        "an offer list has no audience — that is what an offer has always been"
    );
    let list_tree: Vec<String> = list
        .grants(ME)
        .iter()
        .filter(|g| g.handlers.include == vec!["system/tree".to_string()])
        .flat_map(|g| g.resources.include.clone())
        .collect();
    assert!(
        list_tree.contains(&format!("{offers}*")),
        "the list share must name the listing prefix: {list_tree:?}"
    );
    // One share covers the listing AND every manifest under it, because the
    // `*` hangs off the trailing slash. That `{prefix}*` also authorizes a
    // `list` AT `{prefix}` is the kernel's scope semantics, and it is
    // measured end to end rather than asserted here — the three
    // `peers::memory_transport_tests` offer gates go through this exact
    // share via `publish_and_reconcile`.
    let one_offer = crate::app_paths::offer_path(crate::app_paths::APP_ID, ME, "deadbeef");
    assert!(
        one_offer.starts_with(&offers),
        "an offer manifest lives under the prefix the grant names"
    );
}

/// ⛔⛔ **No policy entry this product authors lets a peer dispatch
/// `receive` at us, or names a universal handler** (`B-191`).
///
/// Before deliver-token DRAFT 2 every named peer that could watch got
/// `{handlers: ["*"], operations: ["receive"]}` — the only scope that
/// delivered (`K-25`). Under DRAFT 2 a delivery presents the subscriber's
/// deliver token, so that grant was deleted. This is the gate that keeps it
/// deleted: a named peer's watch, a conversation and a publication, each
/// through `policy_entries`, and not one entry may carry either axis.
#[test]
fn no_policy_entry_grants_a_delivery_callback() {
    let shares = vec![
        site_share(),
        file_share(),
        Share::conversation(ME, "ROOM", "BOB", CREATED),
    ];
    let entries = policy_entries(&shares, ME, &[]);
    assert!(entries.len() >= 3, "named peers and the fallback key: {entries:?}");
    for (key, grants) in &entries {
        for g in grants {
            assert!(
                !g.operations.include.iter().any(|o| o == "receive"),
                "⛔ key {key} carries a `receive` grant — the delivery callback is \
                 back, and deliver-token DRAFT 2 never needs it: {g:?}"
            );
            assert!(
                !g.handlers.include.iter().any(|h| h == "*"),
                "⛔ key {key} names the universal handler: {g:?}"
            );
        }
    }
}

/// ⭐ **The split is narrower, not merely different** — the half of
/// [`Share::grants`]' doc that says the fix is also an improvement, asserted
/// so it cannot quietly be re-widened by a future edit that "simplifies"
/// the two entries back into one.
#[test]
fn the_content_entry_does_not_carry_the_trees_resources() {
    // The offer list: a prefix share whose subject keeps bytes (a site keeps
    // none and has no content entry at all, `B-188`).
    let grants = Share::offer_list("MEPID", CREATED).grants("MEPID");
    let content = grants
        .iter()
        .find(|g| g.handlers.include == vec!["system/content".to_string()])
        .expect("a content entry");
    assert_eq!(
        content.resources.include,
        vec![format!("/MEPID/system/content/{NAMESPACE}"), format!("/MEPID/system/content/{NAMESPACE}/*")],
        "the content handler is granted the namespace and its leaves and nothing else — it \
         was previously also granted the share manifest and the shared subtree, which it \
         can do nothing with"
    );
    let tree = grants
        .iter()
        .find(|g| g.handlers.include == vec!["system/tree".to_string()])
        .expect("a tree entry");
    assert!(
        !tree.resources.include.iter().any(|r| r.contains("system/content")),
        "and the tree handler is not granted the content namespace: {:?}",
        tree.resources.include
    );
}

#[test]
fn the_audience_never_reaches_the_grant_it_reaches_the_policy_key() {
    // This test previously asserted the OPPOSITE — that the audience *is*
    // the `peers` axis — and pinned a latent `403`. V7 §5.2 matches `peers`
    // against the peer the request ADDRESSES, which for a grant over our
    // own tree is always us; `peers: ["ALICE"]` therefore matches nothing
    // and denies every read it was meant to allow. Arch ruled Q6 on
    // 2026-08-17. Kept inverted rather than deleted, because a gate that
    // once asserted the defect is the one that must assert the fix.
    let public = file_share().grants("MEPID");
    for g in &public {
        assert!(
            g.peers.is_none(),
            "peers is the network dimension; absent means the local peer, which \
             is what a grant over our own resources means"
        );
    }

    let mut narrowed = file_share();
    narrowed.audience = Audience::peer("ALICE", ADDED);
    let grants = narrowed.grants("MEPID");

    // The audience changes NOTHING in the grants — not `peers`, not
    // `resources`, not `operations`, and not how many entries there are. A
    // share's grants say *what may be read*; *who may read it* is the
    // policy key below.
    assert_eq!(grants.len(), public.len(), "the audience must not change the partitioning");
    for (g, p) in grants.iter().zip(public.iter()) {
        assert!(g.peers.is_none(), "an audience must not populate `peers`");
        assert_eq!(g.handlers.include, p.handlers.include);
        assert_eq!(g.resources.include, p.resources.include);
        assert_eq!(g.operations.include, p.operations.include);
    }

    // ...and the audience is not lost — it lands on the policy key, which
    // is what the capability handler turns into a token's `grantee`.
    assert_eq!(policy_keys(&Audience::peer("ALICE", ADDED)), vec!["ALICE"]);
    assert_eq!(
        policy_keys(&Audience::Public),
        vec![POLICY_FALLBACK_SEGMENT.to_string()]
    );
    assert!(policy_keys(&Audience::self_only()).is_empty());

    // The grants must not carry ALICE anywhere at all — the encoding-level
    // statement of "the audience is not in the grant". This is what would
    // have caught the original defect. ⚠ Over the WHOLE set, not one entry:
    // formatting a single entry would stop covering the other the day a
    // third handler is added.
    let encoded = format!("{grants:?}");
    assert!(
        !encoded.contains("ALICE"),
        "audience leaked into the grant entries: {encoded}"
    );
}

#[test]
fn a_prefix_share_does_not_authorize_a_sibling_prefix() {
    let grants = site_share().grants("MEPID");
    // ⚠ Over EVERY entry, not the one that happens to carry the subtree:
    // the question is whether the sibling is reachable at all, and a loop
    // over one entry would stop covering a resource that migrated to the
    // other one (which is exactly what the per-handler split just did).
    let all: Vec<String> = grants.iter().flat_map(|g| g.resources.include.clone()).collect();
    assert!(
        all.contains(&"/MEPID/sites/blog/*".to_string()),
        "the shared subtree is granted: {all:?}"
    );
    // The trailing slash is load-bearing: `/sites/blog*` would also match
    // `/sites/blog-private/`. Assert the sibling is NOT reachable by any
    // granted resource pattern.
    for r in &all {
        assert!(
            !"/MEPID/sites/blog-private/secret".starts_with(r.trim_end_matches('*')),
            "sibling prefix reachable via {r}"
        );
    }
}

#[test]
fn a_file_offer_is_expressible_as_a_share_and_back() {
    let offer = FileOffer {
        name: "photo.jpg".to_string(),
        size: 900_000,
        blob: blob_hash(),
        from: "MEPID".to_string(),
        source: None,
    };
    let share = Share::from_file_offer(&offer, CREATED);
    assert!(
        matches!(share.target, ShareTarget::Blob(_)),
        "the target IS the kind — the separate `kind` field was a second \
         expression of one fact and left with the old encoding"
    );
    assert_eq!(
        share.audience,
        Audience::Public,
        "an open offer is pull-only with no per-member token, which is \
         what §2.5 calls a publication"
    );
    assert_eq!(share.id(), offer.id(), "same row, so a re-share overwrites");
}

#[test]
fn two_shares_with_the_same_audience_share_one_policy_entry_and_both_survive() {
    // The guard against the trap in `policy_entries`' doc: `configure`
    // REPLACES the entry for a peer_pattern, so authoring share B's grant
    // alone would revoke share A. Both must appear in one entry.
    let a = file_share(); // Public
    let mut b = site_share();
    b.audience = Audience::Public;

    let entries = policy_entries(&[a.clone(), b.clone()], "MEPID", &[]);
    assert_eq!(entries.len(), 1, "one audience ⇒ one policy entry");
    let (key, grants) = &entries[0];
    assert_eq!(key, "default", "public files under the fallback segment");
    assert_eq!(
        without_floor(grants).len(),
        6,
        "both shares' grants are present — the file's four and the site's three (a site \
         keeps no bytes, `B-188`), the signature `get` both derive kept ONCE"
    );

    // And concretely: the site's subtree is still reachable after the file
    // share joined the same entry.
    let all: Vec<String> = grants.iter().flat_map(|g| g.resources.include.clone()).collect();
    assert!(all.contains(&"/MEPID/sites/blog/*".to_string()));
}

#[test]
fn audiences_are_filed_under_separate_policy_keys() {
    let public = file_share();
    let alice = site_share(); // a record naming ALICE
    let entries = policy_entries(&[public, alice], "MEPID", &[]);
    let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["ALICE", "default"], "sorted, and distinct");

    // Both keys carry the same derived nothing: the share's handler
    // entries, no delivery callback (`B-191`).
    let by_key: std::collections::BTreeMap<&str, &Vec<GrantEntry>> =
        entries.iter().map(|(k, g)| (k.as_str(), g)).collect();
    assert_eq!(
        without_floor(by_key["ALICE"]).len(),
        3,
        "the site share's tree and watch entries (no bytes, `B-188`) and its signature `get`"
    );
    assert_eq!(without_floor(by_key["default"]).len(), 4, "one share: tree, bytes, watch, signature `get`");
}

#[test]
fn a_self_only_share_authors_no_policy_at_all() {
    let mut private = file_share();
    private.audience = Audience::self_only();
    assert!(policy_keys(&private.audience).is_empty());
    assert!(
        policy_entries(&[private], "MEPID", &[]).is_empty(),
        "nobody to authorize ⇒ no entry, not an entry keyed by ourselves"
    );
}

#[test]
fn the_public_policy_key_is_default_not_the_grants_star() {
    // The two vocabularies must not be conflated. They are separately
    // named in V7 §6.2 ("they collide only in the informal name 'peer
    // pattern'"), and reaching for the wrong one is what produced the Q6
    // defect: `*` is a legal `peers` scope inside a grant and an ILLEGAL
    // policy path segment, where public is spelled `default`.
    let share = file_share();
    assert_eq!(policy_keys(&share.audience), vec!["default".to_string()]);

    // And note what this says about §2.5's "no grant": the sentence is
    // about the AUDIENCE MODEL — no member to enumerate, no token to mint —
    // not an instruction to author nothing. `default` is how the promise
    // that follows it, "none required, pull-only", is delivered on a
    // substrate where a read still passes `check_permission`.
    assert!(
        policy_entries(std::slice::from_ref(&share), "MEPID", &[])
            .iter()
            .any(|(k, g)| k == "default" && !g.is_empty()),
        "a publication is still reachable — authoring nothing would leave \
         the bytes unreadable under real enforcement"
    );

    // And the resolution: we no longer populate `peers` at all, so the
    // only place a public audience is expressible is the policy key. This
    // assertion used to read `peers == ["*"]`; it is inverted for the same
    // reason as `the_audience_never_reaches_the_grant_it_reaches_the_policy_key`.
    assert!(
        share.grants("MEPID").iter().all(|g| g.peers.is_none()),
        "a public audience must reach the policy key, never the grant"
    );
}

#[test]
fn configure_params_carry_the_key_and_every_grant() {
    let entries = policy_entries(&[file_share(), site_share()], "MEPID", &[]);
    for (key, grants) in &entries {
        let params = build_configure_params(key, grants).expect("encode");
        assert_eq!(params.entity_type, entity_types::TYPE_CAP_POLICY_ENTRY);
        // Round-trip through the same decoder the backend-auth path uses,
        // so a drift between the two authoring sites shows up here.
        let value: Value = ciborium::from_reader(params.data.as_slice()).expect("cbor");
        let map = value.as_map().expect("map");
        let pattern = map
            .iter()
            .find(|(k, _)| k.as_text() == Some("peer_pattern"))
            .and_then(|(_, v)| v.as_text())
            .expect("peer_pattern");
        assert_eq!(pattern, key);
        let n = map
            .iter()
            .find(|(k, _)| k.as_text() == Some("grants"))
            .and_then(|(_, v)| v.as_array())
            .map(|a| a.len())
            .expect("grants array");
        assert_eq!(n, grants.len());
    }
}

#[test]
fn withdrawing_the_last_share_for_an_audience_still_writes_an_empty_entry() {
    // The trap: `policy_entries` drops a key with no shares, so a
    // withdrawal that relied on it would leave the OLD entry granting
    // access to the thing we just stopped sharing.
    let alice = site_share(); // a record naming ALICE
    let key = policy_keys(&alice.audience).remove(0);

    // Before: one grant for ALICE.
    let before = policy_writes_for(&[alice], "MEPID", std::slice::from_ref(&key), &[]);
    assert_eq!(before.len(), 1);
    assert_eq!(
        without_floor(&before[0].1).len(),
        3,
        "one share: tree, watch (a site has no bytes entry, `B-188`), signature `get`"
    );

    // After withdrawing it, the share set is empty — but the write must
    // still happen, and it must say "granted nothing".
    let after = policy_writes_for(&[], "MEPID", std::slice::from_ref(&key), &[]);
    assert_eq!(
        after.len(),
        1,
        "the key must still be written — a vanished key is a stale grant"
    );
    assert_eq!(after[0].0, key);
    assert_eq!(
        after[0].1,
        floor(),
        "the floor and nothing else IS the revocation (`B-441`: the peer may still read the name)"
    );
}

#[test]
fn withdrawing_one_of_two_shares_leaves_the_other_granted() {
    let a = file_share(); // Public
    let mut b = site_share();
    b.audience = Audience::Public;
    let key = "default".to_string();

    let after = policy_writes_for(std::slice::from_ref(&a), "MEPID", std::slice::from_ref(&key), &[]);
    assert_eq!(without_floor(&after[0].1).len(), 4, "b withdrawn, a survives — all its entries");
    let res: Vec<String> = after[0].1.iter().flat_map(|g| g.resources.include.clone()).collect();
    assert!(
        !res.contains(&"/MEPID/sites/blog/*".to_string()),
        "the withdrawn site must no longer be granted"
    );
}

fn ledger_of(recs: Vec<LedgerRecord>) -> std::collections::BTreeMap<String, LedgerRecord> {
    recs.into_iter().map(|r| (r.key.clone(), r)).collect()
}

fn settled(key: &str, grants: Vec<GrantEntry>) -> LedgerRecord {
    LedgerRecord { key: key.into(), grants, withdrawing: Vec::new(), settled: true, last_error: None }
}

/// The kernel's entries as the ledger last wrote them: a recorded key holds
/// its record's `grants`, every other key is unbound.
fn as_written(
    shares: &[Share],
    ledger: &std::collections::BTreeMap<String, LedgerRecord>,
) -> std::collections::BTreeMap<String, Fact<Vec<GrantEntry>>> {
    plan_keys(shares, ledger)
        .into_iter()
        .map(|k| {
            let f = ledger.get(&k).map(|r| Fact::Here(r.grants.clone())).unwrap_or(Fact::Absent);
            (k, f)
        })
        .collect()
}

#[test]
fn a_grant_in_the_entry_with_no_record_of_writing_it_is_still_revoked() {
    // SHARE-12 / BR-20d-1: the ledger records the site grant for ALICE's
    // key; the entry also carries a file grant nobody recorded (a record
    // overwritten, a grant another host wrote). Her share is withdrawn.
    // Writing the entry empty removes BOTH, so both are revoked — from the
    // ledger alone only the recorded one was.
    let site = site_share();
    let file = Share { audience: site.audience.clone(), ..file_share() };
    let key = policy_keys(&site.audience).remove(0);
    let recorded = entry_for(std::slice::from_ref(&site), &key);
    let in_entry = entry_for(&[site, file], &key);
    let ledger = ledger_of(vec![settled(&key, recorded.clone())]);
    let entries = [(key.clone(), Fact::Here(in_entry.clone()))].into_iter().collect();
    let steps = plan_steps(&[], ME, &ledger, &entries, true, &[]);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].write, floor(), "down to the floor (`B-441`)");
    assert!(same_grants(&steps[0].withdrawn, &without_floor(&in_entry)), "every grant the write removes");
    assert!(in_entry.len() > recorded.len(), "the fixture has an unrecorded grant");
}

#[test]
fn narrowing_an_entry_with_no_ledger_record_revokes_what_it_removes() {
    // Two shares to ALICE in the entry, no record at all; one share left.
    // The write keeps one and removes the other — and the removed one is
    // withdrawn, read from the entry (before the fix: withdrawn was empty,
    // and the status then said *access ended*).
    let site = site_share();
    let file = Share { audience: site.audience.clone(), ..file_share() };
    let key = policy_keys(&site.audience).remove(0);
    let both = entry_for(&[site.clone(), file.clone()], &key);
    let keep = entry_for(std::slice::from_ref(&site), &key);
    let entries = [(key.clone(), Fact::Here(both.clone()))].into_iter().collect();
    let steps = plan_steps(std::slice::from_ref(&site), ME, &Default::default(), &entries, true, &[]);
    assert_eq!(steps.len(), 1);
    assert!(same_grants(&steps[0].write, &keep));
    assert!(same_grants(&steps[0].withdrawn, &grants_minus(&both, &keep)));
    assert!(!steps[0].withdrawn.is_empty(), "the removed share's grants are withdrawn");
}

#[test]
fn an_entry_that_cannot_be_read_is_not_written_over() {
    // Writing over grants the pass cannot see removes them unrevoked, so a
    // key whose entry is not established waits — even a step that only grants.
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    for fact in [Fact::Loading, Fact::Here(Vec::new())] {
        let loading = matches!(fact, Fact::Loading);
        let entries = [(key.clone(), fact)].into_iter().collect();
        let steps = plan_steps(std::slice::from_ref(&alice), ME, &Default::default(), &entries, true, &[]);
        assert_eq!(steps.is_empty(), loading, "loading waits; a read empty entry is written");
    }
    let none = plan_steps(std::slice::from_ref(&alice), ME, &Default::default(), &Default::default(), true, &[]);
    assert!(none.is_empty(), "a key the pass did not read is not written");
}

/// The entry a set of shares implies for `key`.
fn entry_for(shares: &[Share], key: &str) -> Vec<GrantEntry> {
    policy_writes_for(shares, ME, &[key.to_string()], &[]).remove(0).1
}

#[test]
fn a_reconcile_pass_rewrites_a_key_whose_last_share_was_withdrawn() {
    // The ledger says ALICE was granted the site; the share set no longer
    // names her. The key must be written empty AND what she had withdrawn —
    // and this holds after a reload, because the ledger is in the tree.
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let had = entry_for(std::slice::from_ref(&alice), &key);
    let steps = { let l = ledger_of(vec![settled(&key, had.clone())]); plan_steps(&[], ME, &l, &as_written(&[], &l), true, &[]) };
    assert_eq!(steps, vec![KeyStep { key, write: floor(), withdrawn: without_floor(&had) }]);
}

#[test]
fn a_first_pass_authors_every_live_key_with_no_history() {
    let shares = [file_share(), site_share()];
    let steps = plan_steps(&shares, ME, &Default::default(), &as_written(&shares, &Default::default()), true, &[]);
    let keys: Vec<&str> = steps.iter().map(|s| s.key.as_str()).collect();
    let mut want: Vec<String> = shares.iter().flat_map(|s| policy_keys(&s.audience)).collect();
    want.sort();
    assert_eq!(keys, want, "losing the ledger must never lose a grant");
    assert!(steps.iter().all(|s| s.withdrawn.is_empty()), "with no history nothing is withdrawn");
}

#[test]
fn a_quiet_pass_writes_nothing() {
    assert!(plan_steps(&[], ME, &Default::default(), &Default::default(), true, &[]).is_empty(), "no shares, no ledger");
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let ledger = ledger_of(vec![settled(&key, entry_for(std::slice::from_ref(&alice), &key))]);
    assert!(
        plan_steps(std::slice::from_ref(&alice), ME, &ledger, &as_written(std::slice::from_ref(&alice), &ledger), true, &[]).is_empty(),
        "a settled record that matches the share set needs no traffic"
    );
}

#[test]
fn an_interrupted_step_is_resumed_even_when_its_grants_already_match() {
    // A crash after the ledger write and before the revokes answered: the
    // grants match, the record is not settled, and the withdrawal it
    // carries is still owed.
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let gone = entry_for(&[file_share()], POLICY_FALLBACK_SEGMENT);
    let rec = LedgerRecord { key: key.clone(), grants: Vec::new(), withdrawing: gone.clone(), settled: false, last_error: None };
    let steps = { let l = ledger_of(vec![rec]); plan_steps(&[], ME, &l, &as_written(&[], &l), true, &[]) };
    assert_eq!(steps, vec![KeyStep { key, write: floor(), withdrawn: without_floor(&gone) }]);
}

#[test]
fn a_share_set_not_established_withdraws_nothing_and_still_grants() {
    // D27: a row the pass could not read may be the share that still grants
    // ALICE, so her withdrawal waits. A brand-new key only grants, so it
    // proceeds.
    let alice = site_share();
    let alice_key = policy_keys(&alice.audience).remove(0);
    let ledger = ledger_of(vec![settled(&alice_key, entry_for(std::slice::from_ref(&alice), &alice_key))]);
    let public = file_share();
    let steps = plan_steps(std::slice::from_ref(&public), ME, &ledger, &as_written(std::slice::from_ref(&public), &ledger), false, &[]);
    let keys: Vec<&str> = steps.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, [POLICY_FALLBACK_SEGMENT], "only the step that withdraws nothing ran");
}

#[test]
fn re_sharing_a_grant_before_its_revoke_answered_takes_it_out_of_the_withdrawal() {
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let grants = entry_for(std::slice::from_ref(&alice), &key);
    let rec = LedgerRecord { key: key.clone(), grants: Vec::new(), withdrawing: grants.clone(), settled: false, last_error: None };
    let steps = { let l = ledger_of(vec![rec]); plan_steps(std::slice::from_ref(&alice), ME, &l, &as_written(std::slice::from_ref(&alice), &l), true, &[]) };
    assert_eq!(steps, vec![KeyStep { key, write: grants, withdrawn: Vec::new() }]);
}

#[test]
fn a_ledger_record_round_trips_and_a_wrong_one_is_refused() {
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let rec = LedgerRecord {
        key: key.clone(),
        grants: entry_for(std::slice::from_ref(&alice), &key),
        withdrawing: entry_for(&[file_share()], POLICY_FALLBACK_SEGMENT),
        settled: false,
        last_error: None,
    };
    assert_eq!(decode_ledger(&ledger_entity(&rec).unwrap()).unwrap(), rec);
    assert!(decode_ledger(&share_entity(&alice).unwrap()).is_err(), "a share is not a ledger record");
    let bare = Entity::new(SHARE_POLICY_LEDGER_TYPE, to_ecf(&Value::Map(vec![(text("key"), text(&key))]))).unwrap();
    assert!(decode_ledger(&bare).is_err(), "a record missing its grants is refused, never read as empty");
}

/// `B-176` item 4: a withdrawal's status, read from the three tree facts,
/// at each point of its life — and never *ended* before the revokes.
#[test]
fn a_withdrawal_is_not_changed_then_revoking_then_settled_and_never_ended_early() {
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let had = entry_for(std::slice::from_ref(&alice), &key);
    let status = |ledger: Fact<LedgerRecord>, entry: Fact<Vec<GrantEntry>>| key_status(&key, &[], ME, &ledger, &entry);

    // The row is gone; the pass has not started: the entry still grants.
    assert_eq!(
        status(Fact::Here(settled(&key, had.clone())), Fact::Here(had.clone())),
        KeyStatus::NotChangedYet { failed: None }
    );
    // The pass wrote its pending record; configure has not answered.
    let pending = LedgerRecord { key: key.clone(), grants: floor(), withdrawing: without_floor(&had), settled: false, last_error: None };
    assert_eq!(status(Fact::Here(pending.clone()), Fact::Here(had.clone())), KeyStatus::NotChangedYet { failed: None });
    // The entry is down to the floor (`B-441`), the revokes are not answered: *no new access*, not *ended*.
    assert_eq!(status(Fact::Here(pending.clone()), Fact::Here(floor())), KeyStatus::Revoking { failed: None });
    // A revoke failed, and the failure is in the record.
    let failed = LedgerRecord { last_error: Some("revoke: status 500".into()), ..pending };
    assert_eq!(
        status(Fact::Here(failed), Fact::Here(floor())),
        KeyStatus::Revoking { failed: Some("revoke: status 500".into()) }
    );
    // Done: the pass removed the record of a key that grants nothing.
    assert_eq!(status(Fact::Absent, Fact::Here(floor())), KeyStatus::Settled);
    // Any fact not read yet is *loading*, never absence.
    assert_eq!(status(Fact::Loading, Fact::Absent), KeyStatus::Loading);
    assert_eq!(status(Fact::Absent, Fact::Loading), KeyStatus::Loading);
}

#[test]
fn a_grant_is_shared_once_the_entry_carries_it() {
    let alice = site_share();
    let key = policy_keys(&alice.audience).remove(0);
    let want = entry_for(std::slice::from_ref(&alice), &key);
    let shares = std::slice::from_ref(&alice);
    assert_eq!(
        key_status(&key, shares, ME, &Fact::Absent, &Fact::Absent),
        KeyStatus::NotChangedYet { failed: None },
        "the row alone is the person's intent, not the share"
    );
    let pending = LedgerRecord { key: key.clone(), grants: want.clone(), withdrawing: Vec::new(), settled: false, last_error: None };
    assert_eq!(key_status(&key, shares, ME, &Fact::Here(pending), &Fact::Here(want)), KeyStatus::Settled);
}

#[test]
fn a_withdrawal_says_access_ended_only_when_every_key_has_settled() {
    let revoking = KeyStatus::Revoking { failed: None };
    let n = |s: &[KeyStatus]| WithdrawalNotice::of(s, false).unwrap();
    let words = |c: &Claim| crate::domain::share_words::claim_words(c, "x");
    assert!(WithdrawalNotice::of(&[KeyStatus::Settled, KeyStatus::Loading], false).is_none());
    assert_eq!(words(&n(&[KeyStatus::Settled, revoking.clone()]).claim()), crate::i18n::t("share.no_new_access", &[("name", "x")]));
    assert_eq!(words(&n(&[KeyStatus::Settled, KeyStatus::Settled]).claim()), crate::i18n::t("share.access_ended", &[("name", "x")]));
    assert!(!n(&[revoking]).request_minted_outstanding, "under -K every token is named, so none is outstanding");
    assert_eq!(
        words(&WithdrawalNotice::of(&[KeyStatus::Settled], true).unwrap().claim()),
        crate::i18n::t("share.unlisted", &[("name", "x")]),
        "a publication is unlisted, never *access ended* (§2.5)"
    );
    assert_eq!(
        words(&n(&[KeyStatus::NotChangedYet { failed: Some("e".into()) }]).claim()),
        crate::i18n::t("share.not_applied", &[("name", "x"), ("why", "e")])
    );
}

#[test]
fn a_ledger_record_written_before_last_error_still_decodes() {
    let rec = settled("k", Vec::new());
    let old = Entity::new(
        SHARE_POLICY_LEDGER_TYPE,
        to_ecf(&Value::Map(vec![
            (text("grants"), Value::Array(vec![])),
            (text("key"), text("k")),
            (text("settled"), Value::Bool(true)),
            (text("withdrawing"), Value::Array(vec![])),
        ])),
    )
    .unwrap();
    assert_eq!(decode_ledger(&old).unwrap(), rec, "a returning profile's record is read, not refused");
    let with = LedgerRecord { last_error: Some("why".into()), settled: false, ..rec };
    assert_eq!(decode_ledger(&ledger_entity(&with).unwrap()).unwrap(), with);
}

#[test]
fn a_prefix_share_keys_by_a_stable_slug() {
    let a = site_share().id();
    let b = site_share().id();
    assert_eq!(a, b, "re-sharing the same prefix must land on the same row");
    assert!(!a.contains('/'), "the id must be one safe path segment: {a}");
    assert_eq!(a, "mepid-sites-blog");
}

/// ⭐⭐ **The role is each member's, on the wire** (11-29 (b)): an entry carries
/// `versions: true` for *Can edit* and nothing for *Can view*, and the record
/// carries no `versions` of its own, however many members can edit (arch
/// `-12-03-b` A-29c-2).
#[test]
fn a_role_is_each_members_and_round_trips() {
    let id = crate::domain::files::person_files::mint_folder_id();
    let mixed = Share::folder(
        ME,
        &id,
        "Notes",
        vec![AudienceMember::direct("ALICE", ADDED), AudienceMember::direct("BOB", ADDED).with_versions(true)],
        CREATED,
    );
    let entity = share_entity(&mixed).expect("encode");
    let body: entity_ecf::Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    let top = |k: &str| body.as_map().unwrap().iter().any(|(key, _)| key.as_text() == Some(k));
    assert!(!top("versions"), "a mixed share must not claim every member can edit");
    let back = decode_share(&entity, ME).expect("decode");
    assert_eq!(back.audience, mixed.audience, "each member's role survives the wire");
    assert!(back.versions_for("BOB") && !back.versions_for("ALICE"));

    let all = mixed.with_versions(true);
    let entity = share_entity(&all).expect("encode");
    let body: entity_ecf::Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    assert!(!body.as_map().unwrap().iter().any(|(k, _)| k.as_text() == Some("versions")), "all can edit: still only the members say so");
    assert_eq!(decode_share(&entity, ME).expect("decode").audience, all.audience);

    // A view-only share's bytes are what they were before roles existed.
    let viewing = mixed.with_versions(false);
    let plain = Share::folder(ME, &id, "Notes", vec![AudienceMember::direct("ALICE", ADDED), AudienceMember::direct("BOB", ADDED)], CREATED);
    assert_eq!(share_entity(&viewing).unwrap().data, share_entity(&plain).unwrap().data);
}

/// ⛔ A record-level `versions: true` with no entry carrying one grants
/// **nobody** the versions (arch `-12-03-b` A-29c-2): the grant is read off the
/// member, and a wider spelling of it is ignored — the fail-closed direction.
#[test]
fn a_record_level_versions_grants_nobody() {
    let id = crate::domain::files::person_files::mint_folder_id();
    let both = Share::folder(ME, &id, "Notes", vec![AudienceMember::direct("ALICE", ADDED), AudienceMember::direct("BOB", ADDED)], CREATED);
    let entity = share_entity(&both).expect("encode");
    let mut body: entity_ecf::Value = ciborium::from_reader(entity.data.as_slice()).expect("cbor");
    if let entity_ecf::Value::Map(m) = &mut body {
        m.push((entity_ecf::text("versions"), entity_ecf::Value::Bool(true)));
    }
    let legacy = entity_entity::Entity::new(&entity.entity_type, entity_ecf::to_ecf(&body)).expect("entity");
    let back = decode_share(&legacy, ME).expect("decode");
    assert!(!back.versions_for("ALICE") && !back.versions_for("BOB"), "{back:?}");
}

/// The grant each member holds follows **their** role, and nobody else's.
#[test]
fn each_member_is_granted_their_own_role() {
    let id = crate::domain::files::person_files::mint_folder_id();
    let mixed = Share::folder(
        ME,
        &id,
        "Notes",
        vec![AudienceMember::direct("ALICE", ADDED), AudienceMember::direct("BOB", ADDED).with_versions(true)],
        CREATED,
    );
    let entries = policy_entries(&[mixed], ME, &[]);
    let revision = |key: &str| {
        entries.iter().find(|(k, _)| k == key).is_some_and(|(_, g)| g.iter().any(|g| g.handlers.include == ["system/revision"]))
    };
    assert!(revision("BOB"), "Bob can edit: {entries:?}");
    assert!(!revision("ALICE"), "⛔ Alice can view and was granted the versions: {entries:?}");
}

/// ⭐ **`settled_at` travels only with a settled share, and only as a hash** (`B-371`'s leg).
/// Raised, the flag clears the stamp; a stamp that is not a hash decodes as none, so the carry
/// it gates does not happen.
#[test]
fn a_settlement_stamp_round_trips_only_beside_a_settled_flag() {
    let head = entity_hash::Hash::sha256_over_bytes(b"the merge");
    let settled = file_share().with_unsettled(false).with_settled_at(Some(head));
    let back = decode_share(&share_entity(&settled).expect("encode"), ME).expect("decode");
    assert_eq!(back.settled_at, Some(head));
    let raised = settled.with_unsettled(true);
    let back = decode_share(&share_entity(&raised).expect("encode"), ME).expect("decode");
    assert_eq!((back.unsettled, back.settled_at), (true, None), "a stamp beside an open conflict");
    let plain = decode_share(&share_entity(&file_share()).expect("encode"), ME).expect("decode");
    assert_eq!(plain.settled_at, None);
}
