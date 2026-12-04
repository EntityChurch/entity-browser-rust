//! An app's identity, and the key every piece of its private state hangs off
//! (`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 **R1**, **R12**).
//!
//! `B-62` increment 4b. ⭐ **This is `APP-21`'s vector, and publishing it is
//! ours** — `entity-workbench-go` is the counterpart and has been frozen since
//! 2026-10-01, so sequencing behind them is sequencing behind a dormant seat
//! (`memory/cross-repo-routing-and-claims`). The table in
//! [`the_published_vector`](tests) is the deliverable; a second implementation
//! compares against it without asking us anything.
//!
//! ## R1 — two publishers, one id
//!
//! > **R1** An app's identity is `{publisher, id}`, and `publisher` is the
//! > release's own field. **[MUST]** Two publishers' apps with the same `id`
//! > are different apps.
//! > *Otherwise the second publisher of `calculator` overwrites the first
//! > everywhere.*
//!
//! ## R12 — the one derived value in the convention, and it is derive-to-meet
//!
//! > **R12** Wherever a host keys per-app private state (saves, workspace,
//! > adoption, grants — **including a mount's folder binding**), the key is the
//! > full identity `{publisher, id}`, never `id` alone. **The key segment is
//! > `{id}-{h}`, where `h` is the lowercase hex of the first 8 bytes of
//! > SHA-256 over the UTF-8 bytes of the release's `publisher` field.**
//!
//! ## ⭐ Why not just the content address? — the operator asked, 2026-11-04
//!
//! *"The whole bundle should be wrapped up [in a hash], so why not key off
//! that?"* Because the release hash answers a **different question**, and the
//! convention carries both on purpose:
//!
//! | | names | changes when | used for |
//! |---|---|---|---|
//! | **release hash** | one **version** of one app | every publish, by construction | fetching, pinning, verifying (R2, R13) — an adoption record pins it |
//! | **`{publisher, id}`** | **the app**, across versions | never | ⭐ per-app private state (R12) |
//!
//! ⛔ **Keying saves by the content address loses every save on every update** —
//! the new release is new bytes, so it is a new key, so the person's state is
//! somewhere nothing looks. That is R8's failure (*"the publisher's bytes can be
//! fetched again; the person's cannot"*) arriving through the update path, and
//! it is why [`AppRelease::state_key_segment`] is a function of `{publisher,
//! id}` **only** — not the version, not the release hash. The two hashes also
//! differ in kind: the release hash is a **content** hash over an entity, while
//! R12's `h` is a raw SHA-256 over the publisher's text (below).
//!
//! ⚠ **And `h` is not a shortening of the app's identity, it is a
//! disambiguator**: `id` stays readable in the key so an operator reading
//! storage can see which app's state it is, and `h` is what keeps two
//! publishers' `calc` apart (R1). A single hash over both would have been
//! opaque for no gain.
//!
//! ⚠ **Derive-to-meet, which is why the input is named to the byte** (§2.2): a
//! person's devices must compute the *same* key from the same release, so two
//! readings of the input give two keys and a person's saves land in two places.
//! The input is the canonical Base58 peer-id text **exactly as it appears in
//! the release** — `A-83`, asked by us and answered in those words — not the
//! peer id re-encoded, not its identity hash, not lowercased.
//!
//! ⛔ **`h` is a RAW SHA-256 over bytes, not a content hash**, and those are
//! different functions in this codebase on purpose. [`entity_hash::Hash`]'s own
//! doc says so and asks for a reason before a second caller exists:
//! *"`entity_wire::envelope_name` is the only caller that should exist; a second
//! one needs a reason in the spec."* **R12 is that reason**, quoted above, and
//! it is the whole justification for the one call in [`state_key_segment`].
//! ⇒ Recorded as a correction owed to `entity-core-rust`: that sentence now has
//! a second caller to name.
//!
//! ## ⛔ The half of R12 that is a rule about what NOT to do
//!
//! > **Private state a host holds that records no publisher is UNATTRIBUTED:**
//! > **[MUST NOT]** a host assigns it to a publisher by assumption, and it
//! > **keeps it** (R8). A host that knows the publisher as a fact — it only
//! > ever held one source — re-keys it; otherwise it **[MAY]** let the person
//! > assign it.
//!
//! Every save this host has ever written is keyed by **`id` alone**
//! (`apps::save_retention`, `app_paths::app_save_path`), so the entire existing
//! population is unattributed by R12's definition. [`rekey_decision`] is that
//! rule as a pure function, and it is deliberately **separate from any code
//! that moves bytes**: R8 makes losing a person's saves unacceptable, the
//! migration is its own step (`B-62`), and *deciding* is the part that can be
//! gated exhaustively without a disk.
//!
//! ⚠ **"We only ever held one source" is a fact or it is not.** A host that
//! guesses — because one publisher is the only one it has *now*, or because one
//! is "obviously" the real one — has assigned by assumption, which is the
//! [MUST NOT]. [`RekeyDecision::LeaveUnattributed`] is the answer in every
//! other case, and it is not a failure: the state is kept and the person can
//! say.

use crate::domain::apps::release::AppRelease;

/// R12's key segment: `{id}-{h}`.
///
/// `h` = the lowercase hex of the **first 8 bytes** of SHA-256 over the UTF-8
/// bytes of `publisher` — see the module doc for why each word of that is
/// load-bearing.
///
/// ⚠ **Not validated here.** A caller holding an [`AppRelease`] has already had
/// both halves checked at the decode boundary (`is_app_id`, and the publisher
/// is the release's own field); a caller holding loose strings is building a
/// lookup key for state it is about to search for, and refusing would turn
/// *"you have no saves under that key"* into an error. [`AppRelease::state_key_segment`]
/// is the checked door.
pub fn state_key_segment(publisher: &str, id: &str) -> String {
    format!("{id}-{}", publisher_digest(publisher))
}

/// The app `id` a state key was derived from — for display only (a Saves row
/// names `chess`, not `chess-1a2b…`). `None` for anything not of R12's shape.
///
/// ⚠ **Never the inverse for routing**: `-` is legal inside an id, so this
/// strips exactly the fixed-width `-{16 hex}` tail and nothing else, and a
/// caller that needs the app must carry the KEY, not this.
pub fn id_of_state_key(key: &str) -> Option<&str> {
    let (id, h) = key.rsplit_once('-')?;
    (h.len() == 16 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && !id.is_empty())
        .then_some(id)
}

/// R12's `h` on its own — the publisher half of the key.
///
/// Separate from [`state_key_segment`] because a host that wants to ask *"is
/// this state this publisher's"* about an existing segment compares `h`, and
/// re-deriving the whole segment to do it invites comparing the `id` half too
/// (which is the same for two publishers' apps, and is the bug R1 exists for).
pub fn publisher_digest(publisher: &str) -> String {
    // ⛔ The raw-bytes digest, with R12 as the reason the second caller of this
    // function exists. See the module doc.
    let full = entity_hash::Hash::sha256_over_bytes(publisher.as_bytes());
    let digest = full.digest();
    // R12 says the first 8 bytes. A shorter digest would be a different key on
    // a host that read "8 hex characters", which is why this slices BYTES and
    // the hex is produced after.
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

impl AppRelease {
    /// R12's key segment for this release's app.
    ///
    /// ⚠ **A function of `{publisher, id}` only** — never of the version or the
    /// release hash. An update must reach the same private state, or every
    /// update silently resets the person's saves, which is R8's shape with a
    /// different cause.
    #[cfg(test)]
    pub fn state_key_segment(&self) -> String {
        state_key_segment(&self.publisher, &self.id)
    }
}

/// What a host may do with per-app private state it holds under an `id`-only
/// key — R12's unattributed half.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RekeyDecision {
    /// The publisher is known **as a fact**: this host has only ever held one
    /// source for this `id`. The state is re-keyed to this segment.
    ReKey {
        /// The R12 segment the state moves to.
        segment: String,
        /// The publisher the fact is about, so a log or a prompt can name it.
        publisher: String,
    },
    /// ⛔ **The [MUST NOT] case.** The publisher is not known as a fact — none
    /// recorded, or more than one has been held for this `id`. The state is
    /// **kept** (R8) and left where it is; the person may assign it.
    LeaveUnattributed(Unattributed),
}

/// Why state could not be attributed to a publisher. **Neither is an error and
/// neither licenses a guess** — `feed_read::Unattributed`'s rule, which this
/// deliberately mirrors: the reason exists so a surface can say the true thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unattributed {
    /// No publisher has ever been recorded for this `id` on this host.
    NoPublisherRecorded,
    /// ⛔ More than one publisher has been held for this `id`, which is exactly
    /// R1's case — and so the state could belong to either. **The ambiguity is
    /// the reason the rule exists**, not an edge case.
    SeveralPublishersHeld(Vec<String>),
}

impl std::fmt::Display for Unattributed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPublisherRecorded => {
                write!(f, "nothing recorded which publisher's app wrote this, so it is kept as it is")
            }
            Self::SeveralPublishersHeld(who) => write!(
                f,
                "{} publishers' apps have shared this id here ({}), so which one wrote this is \
                 not ours to decide",
                who.len(),
                who.join(", ")
            ),
        }
    }
}

/// R12's unattributed rule, as a pure decision.
///
/// `publishers_ever_held` is **every** publisher this host has ever held a
/// source for under this `id` — not the ones it holds now. ⚠ That distinction
/// is the whole rule: a host that has dropped one of two sources still must not
/// attribute the state to the survivor, because the bytes may be the other
/// one's. A caller that passes the *current* set has turned the [MUST NOT] into
/// a guess, which is why the parameter is named for the question it answers.
pub fn rekey_decision(id: &str, publishers_ever_held: &[String]) -> RekeyDecision {
    match publishers_ever_held {
        [] => RekeyDecision::LeaveUnattributed(Unattributed::NoPublisherRecorded),
        [only] => RekeyDecision::ReKey {
            segment: state_key_segment(only, id),
            publisher: only.clone(),
        },
        several => RekeyDecision::LeaveUnattributed(Unattributed::SeveralPublishersHeld(
            several.to_vec(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐⭐ **`APP-21`'s vector — the deliverable, and it is ours to publish.**
    ///
    /// A second implementation re-derives these from `{publisher, id}` and
    /// compares the strings. Every value here is `{id}-{first 8 bytes of
    /// SHA-256(utf8(publisher)) as lowercase hex}`.
    ///
    /// ⭐ **These values were computed INDEPENDENTLY, in Python**
    /// (`hashlib.sha256(pub.encode('utf-8')).digest()[:8].hex()`), and then
    /// asserted against this implementation — not read out of our own output
    /// and pasted back, which is a test that cannot fail. Second
    /// implementation, same construction, same strings.
    ///
    /// ⛔ **Rows 3 and 4 are the point of the vector, not padding:** the same
    /// `id` under two publishers must give two different segments (R1), and the
    /// same publisher under two ids must share the publisher half. A host that
    /// hashed `{publisher}{id}` together, or hashed the id, passes neither.
    #[test]
    fn the_published_vector() {
        // (publisher, id, expected segment)
        let vector: &[(&str, &str, &str)] = &[
            ("zPeerPublisher", "weather", "weather-7134ddd70ee835ee"),
            ("zPeerPublisher", "chess", "chess-7134ddd70ee835ee"),
            ("2KOurs", "calc", "calc-03866f60d91aff7c"),
            ("2KTheirs", "calc", "calc-adcededfab5970f2"),
            // An empty publisher is not a valid release, and the function is
            // still total — a lookup key for state that cannot exist.
            ("", "x", "x-e3b0c44298fc1c14"),
        ];
        for (publisher, id, expect) in vector {
            assert_eq!(
                &state_key_segment(publisher, id),
                expect,
                "R12 vector: publisher={publisher:?} id={id:?}"
            );
        }

        // R1, asserted as the inequality it is: one id, two publishers, two
        // keys — and the id half alone would have collided.
        assert_ne!(state_key_segment("2KOurs", "calc"), state_key_segment("2KTheirs", "calc"));
        // …and the publisher half is shared across that publisher's apps, so a
        // host can group by it.
        assert_eq!(publisher_digest("zPeerPublisher"), "7134ddd70ee835ee");
        assert!(state_key_segment("zPeerPublisher", "chess").ends_with(&publisher_digest("zPeerPublisher")));
    }

    /// ⚠ **`h` is 8 BYTES rendered as 16 hex characters**, not 8 hex
    /// characters. A host that read it the other way produces a key that is
    /// stable, plausible and different from everyone else's — the failure
    /// `A-110` was asked to prevent, and the reason the vector above exists at
    /// all.
    #[test]
    fn the_digest_is_eight_bytes_and_not_eight_hex_characters() {
        let h = publisher_digest("zPeerPublisher");
        assert_eq!(h.len(), 16, "8 bytes = 16 hex chars: {h}");
        assert!(h.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()), "{h}");
        assert_eq!(h, h.to_lowercase(), "R12 says lowercase hex");

        // And it is the raw-bytes digest, not the entity content hash — the two
        // are different functions and this asserts we called the one R12 names.
        let raw = entity_hash::Hash::sha256_over_bytes("zPeerPublisher".as_bytes());
        let content = entity_hash::Hash::compute("system/peer", "zPeerPublisher".as_bytes());
        assert_ne!(raw, content, "a content hash wraps the bytes in ECF; R12 does not");
        assert!(raw.to_hex().contains(&h), "the segment's h is the raw digest's first 8 bytes");
    }

    /// The key is a function of `{publisher, id}` and **not** of the version or
    /// the release hash — an update must reach the same saves.
    #[test]
    fn two_versions_of_one_app_key_to_the_same_state() {
        use crate::domain::apps::release::PayloadKind;
        use entity_hash::Hash;
        let base = AppRelease {
            publisher: "zPeerPublisher".into(),
            id: "weather".into(),
            version: "1.0.0".into(),
            replaces: None,
            name: "Weather".into(),
            description: None,
            category: None,
            tags: Vec::new(),
            glyph: None,
            icon: None,
            preferred_size: None,
            payload_kind: PayloadKind::WebDocument,
            requires_words: Vec::new(),
            payload: Hash::compute("system/content/blob", b"v1"),
            datasets: Vec::new(),
            requests: crate::domain::apps::requests::AppRequests::NOTHING,
            saves_format: None,
        };
        let updated = AppRelease {
            version: "2.0.0".into(),
            payload: Hash::compute("system/content/blob", b"v2"),
            replaces: Some(base.to_entity().content_hash),
            ..base.clone()
        };
        assert_ne!(base.to_entity().content_hash, updated.to_entity().content_hash);
        assert_eq!(
            base.state_key_segment(),
            updated.state_key_segment(),
            "an update that moved a person's saves would be R8's shape with a different cause"
        );
        assert_eq!(base.state_key_segment(), "weather-7134ddd70ee835ee");
    }

    /// ⛔ **R12's [MUST NOT], and the two cases where the answer is "keep it and
    /// do not decide".**
    #[test]
    fn state_with_no_recorded_publisher_is_kept_and_never_assigned_by_assumption() {
        // Known as a fact: one source, ever.
        assert_eq!(
            rekey_decision("calc", &["2KOurs".to_string()]),
            RekeyDecision::ReKey {
                segment: "calc-03866f60d91aff7c".into(),
                publisher: "2KOurs".into()
            }
        );

        // ⛔ Nothing recorded — the state of every save this host has ever
        // written, since they are all keyed by `id` alone.
        assert_eq!(
            rekey_decision("calc", &[]),
            RekeyDecision::LeaveUnattributed(Unattributed::NoPublisherRecorded)
        );

        // ⛔ Two publishers have shared this id here. **This is R1's own case**,
        // so the ambiguity is the reason for the rule rather than an edge of
        // it — and a host that picked the first, the newest or the only one it
        // still holds would be assigning by assumption.
        let several = vec!["2KOurs".to_string(), "2KTheirs".to_string()];
        match rekey_decision("calc", &several) {
            RekeyDecision::LeaveUnattributed(Unattributed::SeveralPublishersHeld(who)) => {
                assert_eq!(who, several);
                // The message says whose decision it is not.
                let why = Unattributed::SeveralPublishersHeld(who);
                assert!(why.to_string().contains("not ours to decide"), "{why}");
            }
            other => panic!("⛔ R12 [MUST NOT] assign by assumption: {other:?}"),
        }

        // And nothing in either unattributed answer names a segment — a caller
        // cannot accidentally move bytes to a key this module declined to
        // produce.
        for d in [rekey_decision("calc", &[]), rekey_decision("calc", &several)] {
            assert!(!matches!(d, RekeyDecision::ReKey { .. }));
        }
    }
}
