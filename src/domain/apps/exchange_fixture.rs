//! **`APP-EXCHANGE-1`, leg one: the committed publisher corpus, read back.**
//!
//! `tests/fixtures/app-exchange/published/` is a 2-app publication in
//! `PROPOSAL-APP-CONVENTION-APPLICATION` §2/§3's shape, cut by
//! `make app-exchange-vectors`. `entity-workbench-go` asked for exactly this
//! corpus, committed rather than live, and said why: their federation fixture
//! was a copy of our **gitignored** build artifact, no commit anywhere held
//! those bytes, and it rotted silently for six weeks and took four of their
//! tests red with it
//! (`ROUTING-2026-11-06-b-entity-browser-rust-yes-to-the-reversal-cut-the-small-fixture-first-…`
//! §1). The corpus README carries the rest of the protocol.
//!
//! ## Why this exists beside `SHA256SUMS`
//!
//! `SHA256SUMS` detects **drift** — any byte moving, for any reason. It cannot
//! say whether the bytes are **right**.
//!
//! ⇒ **this module asserts the structural invariants a consumer depends on.** It
//! is the regression gate; `SHA256SUMS` is the drift detector. Both, because
//! neither alone is honest about the other's blind spot.
//!
//! ## ✅ `K-3` is closed, and `SHA256SUMS` no longer has a hole
//!
//! It used to: the published root and its signature moved on **every run**,
//! because `PublishedRoot::publish` read `now_ms()` inside itself and the Rust
//! publish path exposed no seam for the instant (the Go kernel always had
//! `publish.Opts.At`). A reader of `SHA256SUMS` alone could not tell *"the
//! emitter changed"* from *"the clock moved"*, so the regeneration command the
//! corpus README promises a counterpart printed a standing *"expect 1 modified
//! root per run"* caveat.
//!
//! `entity-core-rust` `65a3910` added `publish_root_with_prefix_at`; our
//! `--published-at=` flag plumbs it ([`crate::domain::content_site::publish`]), and
//! `make app-exchange-vectors` pins `AX_VECTORS_AT`. ⇒ **the whole corpus is
//! byte-stable across regenerations now, and any diff is the emitter.**
//!
//! ⚠ **This module is still clock-immune by construction and that has not
//! changed** — it never reads the published root. Being independent of the
//! instant is why it survived the hole, and it is not a property to spend now
//! that the hole is closed: the pin is a *flag the regeneration passes*, and a
//! run that forgot it would be back to a moving root with these rows still green.
//!
//! ## ⚠ What a green run here does NOT claim
//!
//! Two apps cannot find paging, ordering or memory behaviour — the 55-app tree
//! is a separate one-shot run, reported separately, and their §1 adopted that
//! split in writing. And one direction proves **their reader against our
//! writer**, never the convention's own fold condition (*two independent hosts
//! exchange apps through it*), which needs both directions plus the third-peer
//! leg.
//!
//! ## It reads the corpus the way a consumer does
//!
//! Through the real two hops — [`crack_pointer`] on the tree-path `.bin` leaf,
//! then [`verify_and_decode`] on the content blob, which **re-verifies the
//! hash**. Not by deserializing a convenient side file: a gate that reads the
//! fixture through a private route is not evidence about the published surface.

use std::path::{Path, PathBuf};

use entity_entity::Entity;
use entity_hash::Hash;

use crate::domain::content_site::http_poll::{crack_pointer, verify_and_decode};

/// The publisher, minted from the Makefile's `AX_VECTORS_SEED`. The peer-id is
/// the address every release and signature path in the corpus is built from, so
/// pinning it here is what makes a seed change fail loudly instead of silently
/// relocating the whole tree.
pub const PUBLISHER: &str = "2K7sRmfmtwghK8rqjkoXTM2d3EkCPNyX5XveTqZhQfs6v6";

/// The committed corpus root.
pub fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-exchange/published")
}

/// Hop 2's on-disk form of
/// [`content_url`](crate::domain::content_site::http_poll::content_url) —
/// `content/{hex[0..2]}/{hex[2..4]}/{hex}`.
pub fn content_path(root: &Path, h: &Hash) -> PathBuf {
    let hex = h.to_hex();
    root.join("content").join(&hex[0..2]).join(&hex[2..4]).join(&hex)
}

/// Read and verify the content blob a hash names.
pub fn read_content(root: &Path, h: &Hash) -> Entity {
    let blob = content_path(root, h);
    let body = std::fs::read(&blob).unwrap_or_else(|e| panic!("{}: {e}", blob.display()));
    verify_and_decode(&body, h).expect("the content blob hashes to the hash that named it")
}

/// The two hops a consumer makes: crack the pointer at a tree path, then fetch
/// and **verify** the content blob it names.
pub fn read_through_pointer(root: &Path, tree_path: &str) -> Entity {
    let bin = root.join(PUBLISHER).join(format!("{tree_path}.bin"));
    let pointer = std::fs::read(&bin).unwrap_or_else(|e| panic!("{}: {e}", bin.display()));
    let hash = crack_pointer(&pointer).expect("the tree-path leaf is a system/hash pointer");
    read_content(root, &hash)
}

/// Every file in the corpus, repo-relative-ish and sorted.
pub fn walk(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display())) {
            let p = e.expect("a readable dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::app_reach::Requires;
    use crate::domain::apps::catalog::{AppCatalog, CatalogEntry};
    use crate::domain::apps::release::AppRelease;

    fn catalog(root: &Path) -> AppCatalog {
        AppCatalog::from_entity(&read_through_pointer(root, "app/application/catalog"))
            .expect("the catalog decodes")
    }

    fn release(root: &Path, entry: &CatalogEntry) -> AppRelease {
        AppRelease::from_entity(&read_content(root, &entry.release))
            .expect("the release decodes")
    }

    /// ⭐ **§2.4's catalog is per PUBLISHER, not per grouping** — and the
    /// fixture's two apps sit in two different source roots (`source/apps/` and
    /// `source/games/`) on purpose, so a reader which kept a per-grouping loop
    /// finds **one** of them and this fails.
    ///
    /// That is the warning we sent this counterpart before they read our bytes
    /// (`-11-04-h` §2: *a reader migrating from any per-grouping layout will
    /// write the loop before noticing*), and a fixture whose apps all sit in one
    /// set cannot catch it. `AP80`'s shape: the distinction is carried in data
    /// and is enforced only where it is read.
    #[test]
    fn the_corpus_has_exactly_one_catalog_and_it_lists_both_apps_across_both_sets() {
        let root = corpus();
        let c = catalog(&root);

        let ids: Vec<&str> = c.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["notepad", "tiles"], "both apps, one catalog");

        // ⚠ The count is asserted over the DIRECTORY, not over the decode: a
        // per-set writer would emit two catalogs and a reader looping over sets
        // would still pass the assertion above.
        let catalogs = walk(&root)
            .into_iter()
            .filter(|p| p.ends_with("app/application/catalog.bin"))
            .count();
        assert_eq!(catalogs, 1, "§3 has exactly one /{{publisher}}/app/application/catalog");

        // ⚠ `publisher_name` is ABSENT and that is a true answer: §2.4 makes it
        // a publisher's claim about itself (R15) and our publish carries no flag
        // for one. Pinned so a later default cannot invent a claim on a
        // publisher's behalf without this failing.
        assert_eq!(c.publisher_name, None, "R15: we assert no name rather than inventing one");
    }

    /// ⭐⭐ **The chip fold over the committed corpus — and it is where
    /// `B-100`'s detector meets `A-113`'s gap, in bytes rather than in prose.**
    ///
    /// Both arms of the detector, on the one population that is in `make test`:
    ///
    /// 1. **The publish arm is clean.** Both source manifests declare a value
    ///    the fold places (`utility` → `tools`, `puzzle` → via the games set),
    ///    so the mint emits **no** `CategoryHasNoCoarseChip` and the publish
    ///    report is quiet. That is the control arm: a detector that fires on
    ///    everything is a detector nobody reads.
    ///
    /// 2. ⛔ **The §2.4 READ arm is not, and the catalog is why.**
    ///    [`CatalogEntry`] carries `category` and **no set** — §2.4 is one
    ///    catalog per publisher — so a profile with no deployed catalog for this
    ///    publisher resolves every app to [`paths::APPS_SET`]
    ///    ([`crate::domain::apps::launcher::set_for_release`] rule 2). `tiles` is a
    ///    `canvas-game` whose `puzzle` therefore **decides** a chip for a new
    ///    visitor, and lands in `other`.
    ///
    /// ⚠ **That is a GROUPING defect, not a missing chip**, which is why the
    /// detector is deliberately not wired to the read path: the fix is for the
    /// catalog to carry the grouping (`A-113`, open at arch), not for us to mint
    /// a `puzzle` chip. Pinned here because the committed corpus is the first
    /// place this is reproducible from bytes somebody else can fetch — and when
    /// `A-113` lands, this test is where the change shows up.
    #[test]
    fn the_chip_fold_over_the_corpus_is_clean_at_publish_and_shows_a_113_on_the_read() {
        use crate::domain::apps::{category, paths};

        let root = corpus();
        let c = catalog(&root);
        // Read the publisher's own words off the committed catalog rather than
        // from the source manifests — this is what a consumer gets.
        let cats: Vec<(&str, Option<&str>)> =
            c.entries.iter().map(|e| (e.id.as_str(), e.category.as_deref())).collect();
        assert_eq!(
            cats,
            [("notepad", Some("utility")), ("tiles", Some("puzzle"))],
            "the committed catalog's own category values"
        );

        // (1) The publish arm: with the set the deployed `type` gives, every
        // value is placed, so the detector is silent.
        assert_eq!(
            category::unmapped_in([
                (paths::APPS_SET, Some("utility")),
                (paths::GAMES_SET, Some("puzzle")),
            ]),
            Vec::new(),
            "both source manifests declare a value the fold places"
        );

        // (2) The §2.4 read arm for a fresh profile — every entry resolves to
        // the apps set, so `puzzle` decides and falls to the remainder.
        assert!(c.entries.iter().all(|e| e.category.is_some()), "both entries carry a value");
        let read_as_fresh: Vec<(&str, Option<&str>)> =
            cats.iter().map(|(_, cat)| (paths::APPS_SET, *cat)).collect();
        assert_eq!(
            category::unmapped_in(read_as_fresh.iter().copied()),
            vec![("puzzle".to_string(), 1)],
            "A-113: the catalog carries no set, so a canvas game's fine label decides its chip"
        );
        assert_eq!(category::coarse_for(paths::APPS_SET, Some("puzzle")), category::OTHER);
        assert_eq!(category::coarse_for(paths::GAMES_SET, Some("puzzle")), category::GAMES);
    }

    /// Each catalog entry's `release` hash resolves to a release entity, that
    /// entity is **also** published at its §3 path, and R3's payload blob is
    /// actually there — a release naming a hash nobody published is the failure
    /// a committed corpus exists to make visible.
    #[test]
    fn every_catalog_entry_resolves_to_a_release_published_at_its_own_path() {
        let root = corpus();
        for entry in &catalog(&root).entries {
            // Route 1: by the hash the catalog pinned — R2's comparand.
            let r = release(&root, entry);
            assert_eq!(r.id, entry.id);

            // Route 2: the §3 path, `app/application/releases/{id}/{hex}`.
            let by_path = root
                .join(PUBLISHER)
                .join("app/application/releases")
                .join(&entry.id)
                .join(format!("{}.bin", entry.release.to_hex()));
            assert!(by_path.is_file(), "{} is published at its §3 path", by_path.display());

            // R3: the payload is a content blob, never inline — and it verifies.
            let payload = content_path(&root, &r.payload);
            assert!(payload.is_file(), "the payload blob {} is published", payload.display());
            read_content(&root, &r.payload);
        }
    }

    /// ⭐⭐ **The authored `requires` survives the round trip, and `[]` stays
    /// `[]`.**
    ///
    /// Before 2026-11-06 this corpus could not exist honestly:
    /// [`CatalogVocabulary`](crate::domain::apps::app_reach::CatalogVocabulary) derives *"can
    /// this catalog say `wasm`/`worker`"* from whether any entry declares one
    /// **true**, so a publisher whose apps need none could never demonstrate the
    /// vocabulary, and the dated legacy cutover widened every release to
    /// `requires: ["wasm","worker"]`. The mint's note prescribed *"a `requires`
    /// in the source manifest"* and nothing read one.
    ///
    /// ⇒ this is the gate on the **published** side of that fix. A regression
    /// puts two capabilities nobody asked for in front of a person, on every app
    /// we ship.
    #[test]
    fn both_releases_declare_no_code_capability_because_the_publisher_said_so() {
        let root = corpus();
        for entry in &catalog(&root).entries {
            let r = release(&root, entry);
            assert!(
                r.requires_words.is_empty(),
                "{}: requires is the publisher's authored [], not the cutover's pair — got {:?}",
                entry.id,
                r.requires_words
            );
            assert_eq!(r.requires(), Ok(Requires::NONE));
        }
    }

    /// **R13: every release carries a detached signature at the kernel's
    /// invariant pointer** `system/signature/{hex}`, so a consumer can attribute
    /// it to this publisher's key.
    ///
    /// ⚠ **Derived per release from the catalog, never by counting files** —
    /// `system/signature/` also holds the **published root's** signature, so a
    /// bare count is 3 for 2 releases and a test keyed on the count would assert
    /// a number nobody can explain (`AP77`: derive the population).
    #[test]
    fn every_release_has_its_r13_detached_signature_at_the_invariant_pointer() {
        let root = corpus();
        for entry in &catalog(&root).entries {
            let sig = root
                .join(PUBLISHER)
                .join("system/signature")
                .join(format!("{}.bin", entry.release.to_hex()));
            assert!(sig.is_file(), "R13: {} is attributable — {}", entry.id, sig.display());

            // The signature leaf is itself a pointer into content, like every
            // other tree path, and the entity behind it must verify.
            let hash = crack_pointer(&std::fs::read(&sig).unwrap())
                .expect("the signature leaf is a system/hash pointer");
            assert_eq!(read_content(&root, &hash).entity_type, "system/signature");
        }
    }

    /// The corpus is **small and committed**, and this notices when it stops
    /// being either.
    ///
    /// ⚠ **Not a vanity assertion.** Their whole reason for wanting it committed
    /// is that a fixture nobody can diff rots invisibly; a corpus that quietly
    /// grew to thousands of files would stop being reviewable in a diff and
    /// nobody would get a signal. The bound is deliberately loose — it catches a
    /// category change (the verb pointed at the 55-app tree), not a byte. Bytes
    /// are `SHA256SUMS`' job.
    #[test]
    fn the_corpus_stays_small_enough_to_review_in_a_diff() {
        let files = walk(&corpus());
        assert!(
            (15..=40).contains(&files.len()),
            "the committed corpus is 21 files; {} means the verb was pointed somewhere else",
            files.len()
        );
    }
}
