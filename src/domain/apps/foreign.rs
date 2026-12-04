//! Reading **somebody else's** apps — the exchange plane's §3 read model
//! (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §3, R2, R13).
//!
//! `B-62` increment 4a. Increments 1–3 built the types a release and a catalog
//! are. This is how a reader **gets** them from a publisher it is not, what it
//! must check on the way in, and the one question it may not skip before
//! adopting.
//!
//! ## Why this is the half that is unblocked
//!
//! > *"The two planes are independent, and R4 is the rule that says so."*
//! > **Exchange** — hold · verify · list · browse · adopt · serve · fork — needs
//! > content get, a signed published root, a tree read and a list surface.
//! > **Execution** needs a runtime. A host may implement either without the
//! > other. (`DESIGN-2026-11-03-a`, and the operator first: *"whether you can
//! > run the app or not is secondary to how you transfer them and share them
//! > and fork your own."*)
//!
//! So this module needs **none** of what the writer flip waits on (§2.3's
//! datasets, `AP74`), and it is the only route to the draft's own fold
//! condition — *two independent hosts exchange apps through it*.
//!
//! ## ⭐ The three fetch classes, and the reason this module exists
//!
//! `foreign_cache::ForeignArtifact` is a **closed enum on purpose**: adding a
//! kind is the moment the currency question gets asked (D24, and the question
//! that went unasked six times). Asked here, for this convention, the answer
//! splits three ways — and **two of the three classes must not go through
//! `ensure_current` at all**:
//!
//! | what | how it is named | currency |
//! |---|---|---|
//! | the **catalog** (§2.4) | a stable path, one per publisher | ⭐ **yes** — `ForeignArtifact::ApplicationCatalog`. The convention's only mutable pointer |
//! | a **release** (§2.1) | a path that **contains its own hash** (§3) | ⛔ **no** — immutable under R2. [`ReleaseRef::verify`] replaces the trigger |
//! | its **signature** (R13) | keyed by that same release hex | ⛔ **no** — same argument, one entity over |
//! | the **payload** | a content hash | ⛔ **no** — `ensure_content`, then `release::resolve_payload` (APP-3) |
//!
//! ⛔⛔ **A release has no `ForeignArtifact` variant, and that is a decision
//! rather than an omission.** Giving it one would invite `ensure_current` to
//! issue a hop-1 pointer fetch against a pointer that **cannot change** — R2:
//! *"[MUST NOT] a publisher binds different bytes at an existing
//! `releases/{id}/{release-hex}` path"* — and a currency check on an immutable
//! artifact is not merely wasted, it teaches the next reader that the path is
//! mutable. What a release needs instead is the check in the next section, and
//! it is a different check, not a cheaper one.
//!
//! ## ⛔ R2's check: verify against the hash we ASKED FOR
//!
//! > **R2** A release is immutable. *"Rebinding a release path to different
//! > bytes is detectable by any reader."*
//!
//! **Detectable by one specific comparison**, and it is easy to write the
//! useless version of it. The hash of the bytes that arrived always equals
//! itself; what makes the rebinding visible is that it does not equal **the hex
//! in the path the reader resolved** — which the reader got from a catalog
//! entry (§2.4's authoritative `release` field) or from an adoption record it
//! pinned. So [`ReleaseRef`] carries that hash as its own field and
//! [`ReleaseRef::verify`] compares against it, never against the body.
//!
//! ⚠ **And the hash is not re-derived from the path text.** §3's path segment is
//! the lowercase hex of the full hash, format byte included — but a reader that
//! parsed the path it was about to fetch would be checking the publisher's
//! bytes against the publisher's own path, which is not a check at all. The
//! hash comes from the catalog or the adoption record; the path is **built from
//! it** ([`ReleaseRef::tree_key`]).
//!
//! ## R13 — and it is `feed_read::attribute`, not a second implementation
//!
//! > **R13** A publisher publishes a detached signature over each listed release
//! > at `/{publisher}/system/signature/{hex}`. **The signature's target is the
//! > release entity's hash.** A host verifies it **before adopting**, and before
//! > presenting any held or republished release as attributed to its publisher.
//! > A host **[MAY]** list a catalog without verifying each release.
//!
//! That is `APP-CONVENTION-FEED`'s `FEED-R2`/`FEED-R4` shape with a different
//! noun — *(author, entity hash, detached signature at an invariant pointer)* —
//! and [`crate::domain::feed::feed_read::attribute`] is already the whole of it as a pure
//! function, with six named `Unattributed` reasons that each say whose defect
//! it is. **Reuse before abstraction** (`AGENTS.md`), and a second
//! implementation of signature checking is the thing most worth not having two
//! of.
//!
//! ⭐ **What R13 adds that `FEED-R4` does not have is a second question.**
//! `FEED-R4` is about what a reader may *present*; R13 governs *presenting*
//! **and** *adopting*, and explicitly permits an **unverified listing** — for a
//! stated cost reason (*"verifying at listing time costs a catalog of N apps N
//! fetches before anything renders"*). Three outcomes, not two, so
//! [`ExchangeDisposition`] names all three rather than handing a renderer a
//! flag.
//!
//! ## Not in increment 4a
//!
//! The async fetch wiring, the browse/adopt surface (`B-64`), the adoption
//! record itself (§2.5) and running a foreign payload — which inherits `B-3`'s
//! trigger and is deliberately out of phase 1. This increment is the paths, the
//! two refusals and the disposition.

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::apps::catalog::APPLICATION_SUBPATH;
use crate::domain::apps::release::{AppRelease, ReleaseError};
use crate::domain::feed::feed_read::{attribute, Attribution, Unattributed};

/// The peer-relative tree key of §2.4's catalog — `app/application/catalog`.
///
/// The **key**, not the qualified path: `foreign_cache` needs it to build a
/// `.bin` URL through the generic tree-key builder, and
/// [`crate::domain::apps::catalog::catalog_path`] is the qualified form for a tree read.
/// One constant so the two cannot disagree
/// ([`the_catalog_key_and_the_catalog_path_are_the_same_place`](tests)).
pub const CATALOG_KEY: &str = "app/application/catalog";

/// A reference to **one specific release** — everything needed to fetch it,
/// check it, and find its signature.
///
/// ⛔ The `hash` is the authority. It comes from a catalog entry
/// ([`crate::domain::apps::catalog::CatalogEntry::release`], which R3 makes
/// authoritative) or from an adoption record, **never from the path it is about
/// to be used to build** — see the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseRef {
    /// The publisher whose tree it lives in (R1's half of the identity).
    pub publisher: String,
    /// §2.1's `app-id` (R1's other half).
    pub id: String,
    /// The release entity's own hash — what §3's path segment spells and what
    /// [`Self::verify`] compares against.
    pub hash: Hash,
}

impl ReleaseRef {
    /// From a catalog and one of its entries. ⚠ The publisher is the
    /// **catalog's**, because §2.4's entries carry no publisher of their own —
    /// an entry's identity is `{the catalog's publisher, entry.id}` (R1), and
    /// nothing in the entry may override that.
    pub fn from_entry(publisher: &str, entry: &crate::domain::apps::catalog::CatalogEntry) -> Self {
        Self { publisher: publisher.to_string(), id: entry.id.clone(), hash: entry.release }
    }

    /// `app/application/releases/{id}/{release-hex}` — the peer-relative key.
    pub fn tree_key(&self) -> String {
        format!("{APPLICATION_SUBPATH}/releases/{}/{}", self.id, self.hash.to_hex())
    }

    /// `/{publisher}/app/application/releases/{id}/{release-hex}` (§3).
    pub fn tree_path(&self) -> String {
        format!("/{}/{}", self.publisher, self.tree_key())
    }

    /// R13's invariant pointer — `system/signature/{hex}`, peer-relative.
    ///
    /// ⚠ **The hex is the RELEASE's, not the signature entity's.** R13 says the
    /// target is the release entity's hash, and the pointer is keyed by it; a
    /// signature keyed by its own hash would be unfindable, which is the whole
    /// point of an invariant pointer (core §3.5).
    pub fn signature_key(&self) -> String {
        format!("system/signature/{}", self.hash.to_hex())
    }

    /// `/{publisher}/system/signature/{release-hex}` (R13).
    pub fn signature_path(&self) -> String {
        format!("/{}/{}", self.publisher, self.signature_key())
    }

    /// ⛔ **R2's check.** Decode the entity served for this reference, and
    /// refuse it unless it is **the bytes this reference names**.
    ///
    /// Four refusals, and they are four different events to tell a person
    /// about: *someone served us a different release* · *the bytes are not a
    /// release* · *it is a release belonging to a different app* · *to a
    /// different publisher*. The last two are `R1`: `{publisher, id}` is the
    /// identity, so a release that verifies by hash and names another app is
    /// still not the one that was asked for — and nothing but this check stands
    /// between a catalog entry and a host launching the wrong app under the
    /// right name.
    #[allow(clippy::result_large_err)] // Err carries two inline 66-byte Hashes; returned once per verify, boxing would churn every match site
    pub fn verify(&self, entity: &Entity) -> Result<AppRelease, ForeignReleaseError> {
        if entity.content_hash != self.hash {
            return Err(ForeignReleaseError::NotTheBytesNamed {
                named: self.hash,
                got: entity.content_hash,
            });
        }
        let release = AppRelease::from_entity(entity).map_err(ForeignReleaseError::Unreadable)?;
        if release.id != self.id {
            return Err(ForeignReleaseError::DifferentApp {
                asked: self.id.clone(),
                carries: release.id,
            });
        }
        if release.publisher != self.publisher {
            return Err(ForeignReleaseError::DifferentPublisher {
                asked: self.publisher.clone(),
                carries: release.publisher,
            });
        }
        Ok(release)
    }
}

/// Why a release served for a [`ReleaseRef`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForeignReleaseError {
    /// ⛔ **R2.** The bytes at the path are not the bytes the reference names —
    /// the rebinding R2 forbids, or a cache or peer answering with something
    /// else. **Named separately from unreadable**, for `resolve_payload`'s
    /// reason one level down: *"someone served us a different app"* is a
    /// different thing to tell a person than *"this app is broken"*.
    NotTheBytesNamed { named: Hash, got: Hash },
    /// The bytes verify and are not a readable release — a publisher error,
    /// carried with the refusal increment 1 produced.
    Unreadable(ReleaseError),
    /// ⛔ **R1.** A release for a different `id` than the one asked for.
    DifferentApp { asked: String, carries: String },
    /// ⛔ **R1.** A release whose `publisher` is not the publisher asked.
    DifferentPublisher { asked: String, carries: String },
}

impl std::fmt::Display for ForeignReleaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotTheBytesNamed { named, got } => write!(
                f,
                "the release served for {} is {} — a release path is immutable, so this is not a \
                 stale copy, it is different bytes at a pinned path (R2)",
                named.to_hex(),
                got.to_hex()
            ),
            Self::Unreadable(e) => write!(f, "the release does not read: {e}"),
            Self::DifferentApp { asked, carries } => write!(
                f,
                "asked for {asked:?} and this release is {carries:?} — an app's identity is \
                 {{publisher, id}} (R1)"
            ),
            Self::DifferentPublisher { asked, carries } => write!(
                f,
                "asked {asked} for this release and it names {carries} as its publisher (R1)"
            ),
        }
    }
}

/// ⭐ **R13's three outcomes.** What a host may do with a release it holds,
/// given what it knows about the signature.
///
/// **Three, not two, and not a `bool`** — `feed_read::Attribution`'s rule,
/// which earned itself on a renderer handed a flag. R13 permits listing an
/// unverified release *and* forbids adopting one, so the two questions have to
/// be answerable separately or a caller will answer one with the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeDisposition {
    /// R13 satisfied: verified against the publisher's own key. May be listed,
    /// presented as the publisher's, and adopted.
    Attributed,
    /// **Listable, and nothing more.** R13's `[MAY] list a catalog without
    /// verifying each release` — this is that state, reached deliberately
    /// (nothing was fetched) or by a signature that did not check out. ⛔ It
    /// **[MUST NOT]** be adopted and **[MUST NOT]** be presented as the
    /// publisher's.
    ListableOnly(Unattributed),
}

impl ExchangeDisposition {
    /// R13, the whole of it, over the three inputs it names.
    ///
    /// `signature` is `None` when nothing was fetched or nothing is published
    /// at the invariant pointer — **not** an error a caller should have
    /// converted first (`FEED-R4`'s rule, and R13's `[MAY] list` makes the
    /// absent case ordinary rather than exceptional here).
    pub fn of(release: &AppRelease, hash: &Hash, signature: Option<&Entity>) -> Self {
        // ⭐ The signer that must match is the release's OWN `publisher` field
        // (R1: *"`publisher` is the release's own field"*), never the peer whose
        // catalog listed it and never the origin it was fetched from. A holder
        // may serve another publisher's release (R7), so those three differ in
        // the normal case.
        match attribute(&release.publisher, hash, signature) {
            Attribution::Signed => Self::Attributed,
            Attribution::Unattributed(why) => Self::ListableOnly(why),
        }
    }

    /// **[MUST]** gate on R13's adoption half. Spelled positively, so a reason
    /// added to [`Unattributed`] later cannot start adopting by default.
    pub fn may_adopt(&self) -> bool {
        matches!(self, Self::Attributed)
    }

    /// **[MUST]** gate on R13's presentation half — may a surface say *this is
    /// theirs*. Same answer as [`Self::may_adopt`] today **and a separate
    /// question**: R13 states them as two obligations, and a future rung
    /// (a release attributed by a chain rather than a direct signature) moves
    /// one without the other.
    pub fn may_present_as_the_publishers(&self) -> bool {
        matches!(self, Self::Attributed)
    }

    /// R13's `[MAY]`: a catalog lists what it lists. Always true, and it is a
    /// function so the rule has a name at the call site rather than being an
    /// absent check.
    #[cfg(test)]
    pub fn may_list(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::catalog::{catalog_path, AppCatalog};
    use crate::domain::apps::release::{is_app_id, PayloadKind};
    use crate::domain::content_site::foreign_cache::ForeignArtifact;

    fn release(publisher: &str, id: &str) -> AppRelease {
        AppRelease {
            publisher: publisher.to_string(),
            id: id.to_string(),
            version: "1".into(),
            replaces: None,
            name: format!("App {id}"),
            description: None,
            category: None,
            tags: Vec::new(),
            glyph: None,
            icon: None,
            preferred_size: None,
            payload_kind: PayloadKind::WebDocument,
            requires_words: Vec::new(),
            payload: Hash::compute("system/content/blob", b"payload"),
            datasets: Vec::new(),
            requests: crate::domain::apps::requests::AppRequests::NOTHING,
            saves_format: None,
        }
    }

    /// One place, two spellings, and they must be the same place: the key the
    /// `.bin` URL is built from and the qualified path a tree read uses.
    #[test]
    fn the_catalog_key_and_the_catalog_path_are_the_same_place() {
        assert_eq!(catalog_path("2KPub"), format!("/2KPub/{CATALOG_KEY}"));
        let art = ForeignArtifact::ApplicationCatalog { peer: "2KPub".into() };
        assert_eq!(art.store_path(), catalog_path("2KPub"));
        assert_eq!(
            art.bin_url("https://pub.example"),
            format!("https://pub.example/2KPub/{CATALOG_KEY}.bin")
        );
        // The ledger joins on the publisher, so the name carries no set segment
        // (§2.4's catalog is per publisher, unlike the deployed one).
        assert_eq!(art.peer(), "2KPub");
        assert!(!art.ledger_name().contains("games"), "{}", art.ledger_name());
    }

    /// §3's paths, and R13's invariant pointer keyed by the **release's** hex.
    #[test]
    fn a_release_reference_builds_the_section_3_path_and_its_signature_pointer() {
        let h = Hash::compute("app/application/release", b"r");
        let r = ReleaseRef { publisher: "2KPub".into(), id: "chess".into(), hash: h };
        assert_eq!(
            r.tree_path(),
            format!("/2KPub/app/application/releases/chess/{}", h.to_hex())
        );
        assert_eq!(r.tree_key(), format!("app/application/releases/chess/{}", h.to_hex()));
        assert_eq!(r.signature_path(), format!("/2KPub/system/signature/{}", h.to_hex()));
        // ⚠ The path is BUILT from the hash; the hash is never parsed back out
        // of it. The gate for that is that the hex appears in the path and the
        // reference still carries the hash as a field of its own.
        assert!(r.tree_path().contains(&h.to_hex()));
        assert_eq!(r.hash, h);
    }

    /// A reference comes off a catalog entry, and the publisher is the
    /// **catalog's** — §2.4's entries carry none of their own (R1).
    #[test]
    fn a_reference_takes_its_publisher_from_the_catalog_and_not_from_the_entry() {
        let mine = release("2KPub", "chess");
        let hash = Hash::compute("app/application/release", b"x");
        let cat =
            AppCatalog::listing("2KPub", "/2KPub/system/content", None, vec![(&mine, hash)])
                .unwrap();
        let entry = cat.entry("chess").expect("listed");
        let r = ReleaseRef::from_entry("2KPub", entry);
        assert_eq!(r.publisher, "2KPub");
        assert_eq!(r.id, "chess");
        assert_eq!(r.hash, hash, "the entry's `release` field is authoritative (R3)");
    }

    /// ⛔ **R2's check, and the three ways it is not merely a hash comparison.**
    #[test]
    fn a_rebound_release_path_is_refused_and_so_is_one_for_another_app() {
        let real = release("2KPub", "chess");
        let ent = real.to_entity();
        let r = ReleaseRef {
            publisher: "2KPub".into(),
            id: "chess".into(),
            hash: ent.content_hash,
        };
        assert_eq!(r.verify(&ent).unwrap(), real, "the release it names reads back");

        // 1. Different bytes at the pinned path — R2's rebinding.
        let other = release("2KPub", "chess");
        let other = AppRelease { version: "2".into(), ..other };
        let err = r.verify(&other.to_entity()).expect_err("R2");
        assert!(matches!(err, ForeignReleaseError::NotTheBytesNamed { .. }), "{err:?}");
        // The message must not read as staleness: a release path cannot go
        // stale, so this is a different event.
        assert!(err.to_string().contains("immutable"), "{err}");

        // 2. A release for another app, verifying by hash because the reference
        //    was built with that hash. R1 is what catches it.
        let chess_elsewhere = release("2KPub", "checkers");
        let ce = chess_elsewhere.to_entity();
        let mislabelled =
            ReleaseRef { publisher: "2KPub".into(), id: "chess".into(), hash: ce.content_hash };
        assert_eq!(
            mislabelled.verify(&ce),
            Err(ForeignReleaseError::DifferentApp {
                asked: "chess".into(),
                carries: "checkers".into()
            })
        );

        // 3. …and another publisher's, which is the shape a holder serving its
        //    own catalog would produce if R7's refusal were ever removed.
        let theirs = release("2KOther", "chess");
        let te = theirs.to_entity();
        let wrong_pub =
            ReleaseRef { publisher: "2KPub".into(), id: "chess".into(), hash: te.content_hash };
        assert_eq!(
            wrong_pub.verify(&te),
            Err(ForeignReleaseError::DifferentPublisher {
                asked: "2KPub".into(),
                carries: "2KOther".into()
            })
        );

        // 4. Bytes that verify and are not a release carry increment 1's own
        //    refusal rather than a new one.
        let alien = Entity::new("app/application/release", b"\x40".to_vec()).unwrap();
        let alien_ref =
            ReleaseRef { publisher: "2KPub".into(), id: "chess".into(), hash: alien.content_hash };
        assert!(matches!(
            alien_ref.verify(&alien),
            Err(ForeignReleaseError::Unreadable(_))
        ));
    }

    /// ⭐ **R13's three outcomes.** An unsigned release is **listable and not
    /// adoptable**, which is the state R13 explicitly permits — and the gate is
    /// that the two questions have different answers from one value.
    #[test]
    fn an_unverified_release_lists_and_does_not_adopt() {
        let r = release("2KPub", "chess");
        let h = r.to_entity().content_hash;

        // Nothing fetched at the invariant pointer — R13's `[MAY] list`.
        let d = ExchangeDisposition::of(&r, &h, None);
        assert_eq!(d, ExchangeDisposition::ListableOnly(Unattributed::NoSignature));
        assert!(d.may_list(), "R13 permits listing without verifying");
        assert!(!d.may_adopt(), "⛔ R13 [MUST] verify before adopting");
        assert!(!d.may_present_as_the_publishers(), "⛔ nor present it as theirs");

        // A signature that does not decode is theirs and still only listable —
        // the reason differs, the permission does not.
        let junk = Entity::new("system/signature", b"\x40".to_vec()).unwrap();
        match ExchangeDisposition::of(&r, &h, Some(&junk)) {
            ExchangeDisposition::ListableOnly(why) => {
                assert!(
                    matches!(why, Unattributed::SignatureUnreadable { .. }),
                    "{why:?}"
                );
            }
            other => panic!("a junk signature must not attribute: {other:?}"),
        }
    }

    /// ⭐⭐ **R13's happy path, with a REAL signature** — and the three ways it
    /// fails that a mock could not have told apart.
    ///
    /// The signer R13 names is the **release's own `publisher` field** (R1),
    /// not the peer whose catalog listed it and not the origin it came from.
    /// Under R7 a holder may serve another publisher's release, so those three
    /// differ in the ordinary case, and checking the wrong one attributes a
    /// held copy to whoever handed it over.
    #[test]
    fn a_really_signed_release_is_adoptable_and_a_signature_by_anyone_else_is_not() {
        use crate::domain::content_site::signed_root::RootProjector;

        let publisher = RootProjector::new(entity_crypto::Keypair::from_seed([7u8; 32])).unwrap();
        let other = RootProjector::new(entity_crypto::Keypair::from_seed([9u8; 32])).unwrap();
        let pub_id = publisher.peer_id().to_string();

        // The release names its publisher, which is the identity that will sign.
        let r = release(&pub_id, "chess");
        let ent = r.to_entity();
        let h = ent.content_hash;

        // 1. The publisher signs the RELEASE ENTITY's hash — R13's target.
        let sig = crate::domain::feed::feed_publish::signature_entity(&publisher, &h).unwrap();
        let d = ExchangeDisposition::of(&r, &h, Some(&sig));
        assert_eq!(d, ExchangeDisposition::Attributed, "R13 satisfied");
        assert!(d.may_adopt());
        assert!(d.may_present_as_the_publishers());
        assert!(d.may_list());

        // 2. ⛔ Somebody else's signature over the same release. Not a forgery
        //    to test — a different claim, so verification is not attempted.
        let theirs = crate::domain::feed::feed_publish::signature_entity(&other, &h).unwrap();
        assert_eq!(
            ExchangeDisposition::of(&r, &h, Some(&theirs)),
            ExchangeDisposition::ListableOnly(Unattributed::SignerIsNotTheAuthor),
            "a signature by a peer who is not the release's publisher attributes nothing"
        );

        // 3. ⛔ The publisher's own signature over a DIFFERENT release — the
        //    shape a signature copied between releases takes. R13 pins the
        //    target to the release entity's hash, so this is visible.
        let other_release = AppRelease { version: "2".into(), ..release(&pub_id, "chess") };
        let other_hash = other_release.to_entity().content_hash;
        assert_ne!(other_hash, h);
        let misapplied = crate::domain::feed::feed_publish::signature_entity(&publisher, &other_hash).unwrap();
        match ExchangeDisposition::of(&r, &h, Some(&misapplied)) {
            ExchangeDisposition::ListableOnly(Unattributed::WrongTarget { target, entry }) => {
                assert_eq!(target, other_hash);
                assert_eq!(entry, h);
            }
            other => panic!("a signature over another release must not attribute: {other:?}"),
        }

        // 4. ⛔ And the hash the caller passes is the one that must be checked:
        //    a valid signature over `other_hash`, presented as if it were this
        //    release's, is `WrongTarget` and not `Signed`. Same assertion from
        //    the other side, because this is the mistake a caller makes.
        assert!(!ExchangeDisposition::of(&r, &other_hash, Some(&sig)).may_adopt());

        // A peer id with no key in it cannot be checked at all — *we could not
        // check* is never *this is not theirs* (`feed_read`'s rule, reused).
        // ⚠ The signature has to target this release, or the cheaper
        // target check answers first — which is the right order and is why this
        // case needs its own signature rather than reusing the one above.
        let keyless = release("2KNotAPeerId", "chess");
        let kh = keyless.to_entity().content_hash;
        let over_kh = crate::domain::feed::feed_publish::signature_entity(&publisher, &kh).unwrap();
        match ExchangeDisposition::of(&keyless, &kh, Some(&over_kh)) {
            ExchangeDisposition::ListableOnly(Unattributed::KeyNotInPeerId { peer_id }) => {
                assert_eq!(peer_id, "2KNotAPeerId")
            }
            other => panic!("a keyless publisher is unverifiable, not refuted: {other:?}"),
        }
    }

    /// ⛔⛔ **A release is NOT a `ForeignArtifact`, and this is the gate that
    /// says so on purpose.** Adding a variant for it would put an immutable,
    /// hash-named path on the currency path — see the module doc. The check is
    /// structural: `ForeignArtifact`'s store paths are all *mutable pointers*,
    /// and a release path contains its own hash, so no `ForeignArtifact` may
    /// ever produce one.
    #[test]
    fn no_foreign_artifact_resolves_to_a_release_path() {
        let h = Hash::compute("app/application/release", b"r");
        let r = ReleaseRef { publisher: "2KPub".into(), id: "chess".into(), hash: h };
        let artifacts = [
            ForeignArtifact::ApplicationCatalog { peer: "2KPub".into() },
            ForeignArtifact::AppCatalog { peer: "2KPub".into(), set: "apps".into() },
            ForeignArtifact::AppBundle {
                peer: "2KPub".into(),
                set: "apps".into(),
                id: "chess".into(),
            },
            ForeignArtifact::Manifest { peer: "2KPub".into(), site: "s".into() },
            ForeignArtifact::AppAssetIndex {
                peer: "2KPub".into(),
                set: "apps".into(),
                id: "chess".into(),
                bundle: "b".into(),
            },
        ];
        for a in &artifacts {
            assert_ne!(a.store_path(), r.tree_path(), "{a:?}");
            assert!(
                !a.store_path().contains(&h.to_hex()),
                "a currency-checked artifact must not be named by a hash: {a:?}"
            );
        }
        // …and the one that IS on the currency path is the catalog, which is
        // the convention's only mutable pointer.
        assert_eq!(
            ForeignArtifact::ApplicationCatalog { peer: "2KPub".into() }.store_path(),
            catalog_path("2KPub")
        );
    }

    /// An `app-id` in a reference is the convention's spelling — the same
    /// predicate the release and the catalog entry use, so a path cannot be
    /// built for an id neither of them would accept.
    #[test]
    fn a_reference_uses_the_conventions_app_id() {
        assert!(is_app_id("world-radio"));
        assert!(!is_app_id("World Radio"));
        // The guard lives at the decode boundaries (release + catalog entry),
        // so a `ReleaseRef` built from either is already checked. This asserts
        // the predicate is shared rather than restated.
        assert_eq!(
            is_app_id("chess"),
            crate::domain::apps::requests::is_slot_name("chess"),
            "one regexp, two uses (§2.1's app-id is §6.2's slot-name)"
        );
    }
}
