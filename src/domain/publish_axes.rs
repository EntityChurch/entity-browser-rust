//! **What enters a publish's projection** — the one list, and the obligations a
//! convention takes on by joining it.
//!
//! `AGENTS.md` has recorded the defect this replaces for weeks: *"what ENTERS
//! the projection is a hardcoded enumeration of two L5 conventions, not a policy
//! over the tree"* — `emit_owned_sites(sites)` followed by
//! `for set in app_sets { emit_app_set }`, spelled out inside `run_projection`,
//! with a third convention costing an edit in five places. It also recorded when
//! to fix it: ***structurally WITH the third axis, not speculatively before***,
//! because a registration table with one implementor and two special cases is a
//! table nobody can trust. The feed is that third axis.
//!
//! ## What a row buys, and what it does not
//!
//! A row is the **`.bin` projection** — read a subgraph out of the peer's tree,
//! record it into the one [`RootProjector`] whose `finish` signs the publish.
//! That is the half all three conventions share, and it is the half a fourth
//! gets for free: implement [`PublishAxis`], add a line to [`axes`], and the
//! compiler will not let you skip an obligation.
//!
//! **It is deliberately not everything a publish does**, and the residue is
//! named here rather than left for the next reader to discover:
//!
//! | still per-convention | why |
//! |---|---|
//! | the legacy-web `.html` export | **only sites have one.** A projection to HTML is a site concern by construction — `static_export` renders pages and nav, and a feed's analogue would be a different artifact answering a different question |
//! | `--bare-root` | one site at a domain root; there is no "bare-root feed" |
//! | `--plan`'s per-unit add/remove naming | the value of the plan is naming *which site* disappears, and a uniform "N units" term would be strictly worse reporting than what sites and apps have. Every axis owes a term (see [`PublishAxis::incoming`]); only the naming is bespoke |
//! | the `http_poll` URL builders | consumer-side, and the feed's already exist ([`crate::domain::feed::feed_fetch`]) |
//!
//! ## The clean is wholesale, so [`PublishAxis::tree_prefixes`] is load-bearing
//!
//! `run_projection` removes `{base}/{peer}/` in one `remove_dir_all`. Anything
//! under a peer's prefix is therefore **in scope by construction** — a publish
//! that forgets to re-emit an axis does not leave it alone, it deletes it. That
//! is what made the apps blind spot expensive (*"plan a content fix, forget
//! `--ingest-apps`, publish"* reported *"nothing would be removed"* and then
//! deleted every app bundle on the domain), and it is why a row states its
//! prefixes: they are what the accounting is *about*.
//!
//! ## ⭐ The declaration is MEASURED, and it was a false statement until it was
//!
//! `tree_prefix` was singular, `FeedAxis` answered `app/feed/`, and
//! [`crate::domain::feed::feed_publish::publish_feed`] also writes `system/signature/{hex}` —
//! `FEED-R2`'s per-entry detached signature, at the kernel's invariant pointer.
//! So the one method whose whole job is to state what a publish touches was
//! **wrong about the axis that had most recently joined the table**, and the
//! only thing standing between that and a live defect was that nothing read it:
//! the clean is `clean.push(base.join(peer_id))`, the whole peer subtree, by a
//! mechanism that never consults the declaration.
//!
//! ⇒ ***a value that is only printed is not a guard.*** Second instance in this
//! tree after `--prune`'s `assets_named_by`, which was described in its own doc
//! as *"the whole safety argument"* and wired to nothing — and a second instance
//! of a shape in one tree is when it earns a check rather than a note.
//! [`every_key_an_axis_records_falls_under_a_prefix_it_declared`] is the check:
//! it runs each axis's [`project`](PublishAxis::project) against a real
//! projector and compares the keys it **recorded** with the prefixes it
//! **declared**, so the two can no longer drift in silence.
//!
//! **What the false declaration was one commit away from costing**, stated
//! because it is the reason this is not hygiene: the day anyone scopes the clean
//! to the declared prefixes — which is what the declaration is *for* —
//! `app/feed/` is cleaned and rebuilt while `system/signature/` is left behind,
//! unbound by the new root, and **every entry in a statically published feed
//! becomes unattributable.** `entity-workbench-go` reached exactly that
//! conclusion reading our source; it was wrong about today's code (our root
//! commits over the peer subtree, so an own-feed signature is in it — measured,
//! `a_published_feed_reaches` reads 34 of 34 attributed) and right about the
//! system the declaration described.
//!
//! **This is the emitter half of arch's `A-36` ruling** (*the publisher commits
//! to the evidence, or the subject is not attributable*): the ruling is that a
//! publish MUST commit over a scope containing both the entries and their
//! signatures, which our peer-root projection already does. Nothing on the
//! emitter moved. What moved is that the table now **says** so, and the reader
//! half is `FEED-14` —
//! `crate::domain::feed::feed_publish::a_feed_published_over_a_scope_that_excludes_the_signatures_is_read_as_unattributed`.

// Native-only: every emitter below writes a directory, which is what
// `RootProjector`, `publish_writer` and `feed_publish` are all gated on.
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use crate::domain::content_site::read::OwnedSite;
use crate::domain::content_site::signed_root::RootProjector;
use crate::domain::content_site::{paths, publish_writer};
use crate::domain::feed::feed_tree::OwnedFeed;

/// One L5 convention's `.bin` half of a publish.
///
/// Implement it, add a line to [`axes`], and the four obligations below are
/// enforced by the compiler rather than by whoever remembers to grep
/// `run_projection`.
pub trait PublishAxis {
    /// What an operator sees this called in a report or a refusal.
    fn name(&self) -> &'static str;

    /// Every **peer-relative** tree prefix this axis writes under — what the
    /// wholesale clean removes, and therefore what a publish carrying none of
    /// this axis silently deletes. See the module doc.
    ///
    /// ⚠ **Plural, because an axis does not only write its own convention's
    /// namespace.** The feed's entries and index live under `app/feed/`, and
    /// `FEED-R2`'s per-entry signature lives at `system/signature/{hex}` — the
    /// *kernel's* invariant pointer (V7 §3.5), which the convention borrows
    /// rather than owns. A singular answer forced that second prefix to go
    /// unstated, which it did for two days.
    ///
    /// **Under the publisher's own peer, always.** Foreign segments are
    /// [`carried_peers`](Self::carried_peers)' subject and are deliberately not
    /// expressible here: the clean is rooted at `{base}/{peer}/` and cannot
    /// reach them, so listing one would describe a removal that cannot happen.
    fn tree_prefixes(&self) -> Vec<&'static str>;

    /// How many units this publish carries: sites, app bundles, posts. Zero
    /// means the axis contributes nothing — which is a real answer and not an
    /// error, since most publishers use one convention.
    fn incoming(&self) -> usize;

    /// **Peers other than the publisher whose segments this axis writes into.**
    ///
    /// Three of the four rows answer with an empty list, and until the mirror
    /// they all did — a publish writes under its own peer, which is exactly what
    /// made [`tree_prefix`](Self::tree_prefix) a *complete* statement of what
    /// the wholesale clean removes. `APP-CONVENTION-FEED` §6's gatherer is the
    /// first axis whose bytes are not its publisher's: a carried entry is bound
    /// at its own **author's** address, which is precisely what lets a consumer
    /// reach it with the reader it already has.
    ///
    /// `REFERENCE-PUBLISHING-PIPELINE` §0.2a recorded that as the reason a
    /// mirror *"is not a row"* — `tree_prefix`, whose whole job is to name what
    /// the clean would remove, cannot describe this axis truthfully. **This
    /// method is what makes that false**: a row states the foreign half instead
    /// of `tree_prefix` lying about it. Two consequences it exists to carry:
    ///
    /// 1. **The wholesale clean does not reach them.** `{base}/{author}/` is not
    ///    `{base}/{peer}/`, so carried pointers survive a republish that drops
    ///    the author — the safe direction (D24), and **not free**, because the
    ///    blobs those pointers name live in the SHARED `content/` store, which
    ///    the clean *does* remove. `run_projection` suppresses that half when a
    ///    foreign tree is present, and the gate is
    ///    `a_republish_that_does_not_re_gather_leaves_no_dangling_pointer`.
    /// 2. **`--verify`'s sweep is rooted at `{base}/{peer}/`**, so it never
    ///    visits them either. That one is answered by structure rather than by
    ///    scope — a mirror record *declares* what it carries, so `run_verify`
    ///    follows the declaration instead of widening the sweep.
    ///
    /// ⚠ **Returned for reporting and for suppression, never to authorize a
    /// delete.** Enumerating to decide what *not* to remove is safe in the worst
    /// case (orphans accumulate); enumerating to decide what to remove is how a
    /// publish destroys a co-hosted publisher's tree, which this repo has
    /// already done once (AP52/AP53).
    ///
    /// **Deliberately not defaulted.** A `fn carried_peers(&self) -> Vec<String>
    /// { Vec::new() }` on the trait would be right for every axis that exists
    /// and silently wrong for the next one that is not — AP44's shape exactly,
    /// where the rule decays on the first implementor who did not have the whole
    /// set in their head. Three rows below answer it in one line; a fifth
    /// convention gets `error[E0046]` instead of an empty list it never chose.
    fn carried_peers(&self) -> Vec<String>;

    /// Record every entity into `root`. Returns a report line when there is
    /// something to say.
    ///
    /// **`out_dir` is the un-prefixed output root**, because that is what two of
    /// the three emitters take; an implementor whose emitter wants the prefixed
    /// base joins it itself ([`paths::prefixed_root`]). Getting that backwards
    /// publishes a whole axis *outside* the hosting scope it belongs to, where
    /// no consumer resolving `{origin}/{prefix}/…` will ever look — gated by
    /// `a_prefixed_publish_puts_every_axis_inside_the_prefix`.
    fn project(
        &self,
        out_dir: &Path,
        peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String>;
}

/// **The list.** A fourth convention is a line here and an `impl` above.
///
/// Order is report order, not a dependency: the root is a trie over every
/// binding and does not care which arrived first.
pub fn axes<'a>(
    peer_id: &'a str,
    sites: &'a [OwnedSite],
    app_sets: &'a crate::domain::apps::ingest::IngestedSets,
    feed: Option<&'a OwnedFeed>,
    mirrors: &'a [crate::domain::feed::feed_mirror::MirrorPlan],
    repos: Option<&'a entity_sdk_repos::publish::Publication>,
    builds: Option<&'a entity_sdk_builds_handler::publish::Publication>,
) -> Vec<Box<dyn PublishAxis + 'a>> {
    vec![
        Box::new(SiteAxis { sites }),
        Box::new(AppsAxis { peer_id, sets: app_sets }),
        Box::new(FeedAxis { feed }),
        Box::new(MirrorAxis { mirrors }),
        Box::new(ReposAxis { publication: repos }),
        Box::new(BuildsAxis { publication: builds }),
    ]
}

// ---------------------------------------------------------------------------
// sites — `APP-CONVENTION-SEMANTIC-CONTENT-SITE`
// ---------------------------------------------------------------------------

pub struct SiteAxis<'a> {
    pub sites: &'a [OwnedSite],
}

impl PublishAxis for SiteAxis<'_> {
    fn name(&self) -> &'static str {
        "sites"
    }
    fn tree_prefixes(&self) -> Vec<&'static str> {
        vec!["sites/"]
    }
    fn incoming(&self) -> usize {
        self.sites.len()
    }
    /// A site publish writes under its publisher and nowhere else.
    fn carried_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn project(
        &self,
        out_dir: &Path,
        _peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        publish_writer::emit_owned_sites(out_dir, self.sites, prefix, Some(root))
            .map_err(|e| e.to_string())?;
        // Sites are reported by `report_projection`, which names each one and
        // its page count — richer than a line here could be, and it has to run
        // on the `--html-only` path too where this axis never executes.
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// apps — `PROPOSAL-APP-CONVENTION-APPLICATION` §2/§3
// ---------------------------------------------------------------------------

/// ⭐⭐ **The writer flip** (`B-62` increment 6c). This axis emits
/// `app/application/release` + `app/application/catalog` + the payload as
/// content + §2.3 dataset indexes + R13's detached signature per release —
/// **not** `app/app-catalog` + `app/app-bundle`.
///
/// ## One shape, and the reader was built first on purpose
///
/// §8: *"no compatibility shim; both sides move once."* True of the **format**
/// and false of the **deployment** — there is a live corpus and a returning
/// profile holding the old entities in its own browser. ⇒ **our reader accepts
/// both shapes for as long as `apps::catalog::DUAL_READ_UNTIL`; our writer emits
/// one.** Increment 6b landed the reader before this, so that at no moment does
/// the published tree carry a shape our own launcher cannot read.
///
/// ## ⛔ The refusal split, and which half fails the publish
///
/// | | |
/// |---|---|
/// | **some** apps refuse | reported by name, the rest publish. `B-69`'s rule: one publisher's broken manifest costs that app, never the list |
/// | **every** app refuses | ⛔ **the publish fails.** That is the shape of *a tree read cannot mint* (`MintError::NoSourceDeclarations`), and the clean is wholesale over `{base}/{peer}/` — so emitting an empty catalog over a live corpus would delete every app on the domain and report success |
///
/// ## ⚠ `publisher_name` is `None` and that is a true answer, not a stub
///
/// §2.4's `publisher_name` is **a publisher's claim about itself** (R15), and
/// this publish has no flag that carries one. An invented value would be a
/// claim we made on their behalf; `None` reads as *the publisher asserts no
/// name*, which is what is actually the case. A `--publisher-name=` flag is the
/// follow-on, not a silent default.
pub struct AppsAxis<'a> {
    pub peer_id: &'a str,
    pub sets: &'a crate::domain::apps::ingest::IngestedSets,
}

impl PublishAxis for AppsAxis<'_> {
    fn name(&self) -> &'static str {
        "apps"
    }
    /// ⭐⭐ **Both prefixes moved, and the second one is SHARED with the feed.**
    ///
    /// `apps/` is gone: nothing under it is written any more. §3 puts the
    /// catalog and the releases under `app/application/`, and R13's detached
    /// signature at the **kernel's** invariant pointer `system/signature/{hex}`
    /// (V7 §3.5) — the same pointer `FEED-R2` borrows, which is why
    /// [`FeedAxis::tree_prefixes`] already declares it.
    ///
    /// ⚠⚠ **So the census now has two overlaps of two different kinds**, and
    /// the difference is load-bearing:
    ///
    /// | pair | kind |
    /// |---|---|
    /// | `mirrors` ⊂ `feed` (`app/feed/mirrors/` inside `app/feed/`) | a **nesting** — one convention's subtree inside another's, asymmetric |
    /// | `apps` ∩ `feed` at `system/signature/` | a **shared borrow** of a kernel namespace neither convention owns — symmetric, which is why it appears in the overlap list **twice** |
    ///
    /// ⛔ **And the consequence is a real bound, not bookkeeping.** A signature
    /// key is `system/signature/{hex}` with **no convention segment in it**, so
    /// *there is no way to scope a clean to one convention's signatures*: the
    /// day anyone narrows the clean to an axis's declared prefixes (which is
    /// what the declaration is for — see the module doc), cleaning `apps` takes
    /// the feed's attributions with it and cleaning `feed` takes the releases'.
    /// Whoever does that has to clean this prefix **once, for both**, and
    /// `the_only_prefix_overlaps_are_a_nesting_and_a_shared_kernel_pointer` is
    /// where that fact is pinned.
    fn tree_prefixes(&self) -> Vec<&'static str> {
        vec![
            // §3: `/{publisher}/app/application/{catalog,releases/{id}/{hex}}`.
            "app/application/",
            // R13, at the kernel's invariant pointer. See the doc above — this
            // row is why the overlap census is not a partition.
            "system/signature/",
        ]
    }
    fn incoming(&self) -> usize {
        self.sets.values().map(|i| i.catalog.entries.len()).sum()
    }
    /// A publisher's own apps, at their own §3 paths. ⭐ **R7's first structural
    /// answer is what makes this empty and keeps it empty**: `release_key` takes
    /// the *release*, so a held app's path is derived from its publisher and
    /// there is no call in this axis that could file somebody else's app under
    /// ours. Re-listing a held release is refused one layer up, by
    /// `AppCatalog::listing` (`APP-8`).
    fn carried_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn project(
        &self,
        out_dir: &Path,
        peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        let incoming = self.incoming();
        if incoming == 0 {
            return Ok(None);
        }
        // ⛔ ONE catalog over EVERY set — §2.4's catalog is per publisher, and
        // minting per set would emit the second over the first.
        let (minted, catalog, refusals) =
            crate::domain::apps::mint::mint_publication(peer_id, None, self.sets)
                .map_err(|v| format!("R7: {v}"))?;

        if minted.is_empty() {
            // The doc's second row. Named rather than counted, because the
            // reason is the fix: the message on `NoSourceDeclarations` tells
            // the operator to pass `--ingest-apps=<dist>`.
            let first = refusals
                .first()
                .map(|r| r.why.to_string())
                .unwrap_or_else(|| "no app carried bytes to publish".to_string());
            return Err(format!(
                "apps: {incoming} catalogued app(s) and NONE minted into the \
                 app/application shape — nothing would be published and the clean removes \
                 {peer_id}/app/application/** anyway, so this publish is refused rather \
                 than emitting an empty catalog over a live corpus. First reason: {first}"
            ));
        }

        let dataset_files: Vec<_> =
            self.sets.values().flat_map(|i| i.assets.iter().cloned()).collect();
        let n = publish_writer::emit_application(
            out_dir,
            peer_id,
            &minted,
            &catalog,
            &dataset_files,
            prefix,
            root,
        )?;

        let mut line = format!(
            "apps: {n} release(s) + {n} signature(s) → {peer_id}/app/application/ \
             (catalog, releases/{{id}}/{{hex}}, payloads in content)"
        );
        if !dataset_files.is_empty() {
            let files: usize = dataset_files.iter().map(|b| b.index.entries.len()).sum();
            let bytes: u64 = dataset_files.iter().map(|b| b.index.total_bytes()).sum();
            line.push_str(&format!(
                "\n  apps: {} dataset(s), {files} file(s), {:.1} MiB",
                dataset_files.len(),
                bytes as f64 / 1048576.0
            ));
        }
        // ⚠ **Notes and refusals ride the report, not a log.** A publish that
        // widened `requires` for 55 apps, or dropped one over a bundle name
        // §2.3 cannot spell, is something the operator has to see on the run
        // that did it — `MintNote`'s whole reason for existing.
        for r in &refusals {
            line.push_str(&format!("\n  apps: ⛔ REFUSED {} — {}", r.id, r.why));
        }
        let mut notes: Vec<String> = Vec::new();
        for app in &minted {
            for note in &app.notes {
                notes.push(format!("{}: {note}", app.release.id));
            }
        }
        // Collapsed by count with the first spelled out: 55 copies of
        // `RequiresWidenedByTheCutover` is the expected state of this corpus
        // and printing 55 lines of it buries the refusals above.
        if let Some(first) = notes.first() {
            line.push_str(&format!("\n  apps: ⚠ {} mint note(s), first: {first}", notes.len()));
        }
        // ⭐ `B-100`'s detector gets its own line **past the collapse above**,
        // and that is the whole point of it: the collapse prints a count and the
        // first note, so a run with four new category values and twelve affected
        // apps reads as *"12 notes, first: iptv"* — which says nothing about how
        // many arms are missing. The distinct VALUES are what a person acts on.
        //
        // ⚠ A report, not a refusal: an unmapped category costs an app its chip,
        // never its listing. And this is the only detector in the system — the
        // population lives in the publisher's repo, so no test of ours can see a
        // value they add tomorrow; a publish is where it is readable, and a
        // publisher is present to act on it.
        let unmapped = crate::domain::apps::mint::unmapped_categories(&minted);
        if !unmapped.is_empty() {
            let shown = unmapped
                .iter()
                .map(|(v, n)| format!("{v} ×{n}"))
                .collect::<Vec<_>>()
                .join(", ");
            line.push_str(&format!(
                "\n  apps: ⚠ {} category value(s) with no launcher chip: {shown} \
                 — those apps show under \"Other\"; add a coarse arm in apps::category",
                unmapped.len()
            ));
        }
        Ok(Some(line))
    }
}

// ---------------------------------------------------------------------------
// feed — `APP-CONVENTION-FEED`
// ---------------------------------------------------------------------------

pub struct FeedAxis<'a> {
    pub feed: Option<&'a OwnedFeed>,
}

impl PublishAxis for FeedAxis<'_> {
    fn name(&self) -> &'static str {
        "feed"
    }
    fn tree_prefixes(&self) -> Vec<&'static str> {
        vec![
            // §4.2's pinned index and, beneath it, the pages. Our entry keys
            // (`app/feed/entries/`) sit alongside; both are under `app/feed/`.
            "app/feed/",
            // ⭐ **`FEED-R2`, and the prefix this axis does not own.** One
            // detached `system/signature` per entry, at V7 §3.5's invariant
            // pointer — the kernel's namespace, which is why it is easy to
            // forget it is written here. It is also the whole of arch's `A-36`:
            // a publish scope that excludes this prefix produces a feed whose
            // every entry reads as unattributed, and a reader cannot tell that
            // from an author who never signed.
            "system/signature/",
        ]
    }
    fn incoming(&self) -> usize {
        self.feed.map_or(0, |f| f.entries.len())
    }
    /// A peer has ONE feed and it is theirs — `FEED-R1` refuses an entry
    /// claiming any other author, on the emitting side as well as the
    /// reading one, so this axis cannot write into a stranger's namespace.
    fn carried_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn project(
        &self,
        out_dir: &Path,
        _peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        let Some(feed) = self.feed else { return Ok(None) };
        // **The prefixed base, because `publish_feed` writes `{dir}/{peer}/…`
        // directly** — unlike the two emitters above it takes no `prefix`. A
        // feed written to the un-prefixed root would sit outside the hosting
        // scope its own signed root is served from.
        let base = paths::prefixed_root(out_dir, prefix);
        let report = crate::domain::feed::feed_publish::publish_feed(
            &base,
            root,
            &feed.entries,
            &feed.content,
            crate::domain::feed::feed_publish::DEFAULT_PAGE_SIZE,
            head_clock(feed),
        )?;
        Ok(Some(format!(
            "feed: {} post(s) over {} page(s) → {}/app/feed/",
            report.entry_count, report.page_count, feed.peer_id
        )))
    }
}

// ---------------------------------------------------------------------------
// mirrors — `APP-CONVENTION-FEED` §6
// ---------------------------------------------------------------------------

/// **The fourth axis — and the one that pays for [`PublishAxis::carried_peers`].**
///
/// `REFERENCE-PUBLISHING-PIPELINE` §0.2a left three questions open before a
/// mirror could be a row. Answered here, and the answers are in the code rather
/// than only in the prose:
///
/// **1. A fourth axis, not a second subgraph of [`FeedAxis`].** The deciding
/// argument is the *plan's* per-unit term, not tidiness: `run_plan` exists to
/// name **which** thing a republish would delete, and a publisher who carries
/// posts without re-gathering would otherwise be told *"0 post(s) REMOVED"* on
/// the same run that deletes every mirror they hold. A post and a gathered view
/// are different units and [`incoming`](PublishAxis::incoming) is a count of
/// units.
///
/// **2. The prefix NESTS, and it is asserted rather than implied.**
/// `app/feed/mirrors/` is inside `app/feed/`, so the census is not a partition
/// and would be misread as one — `the_only_nesting_between_two_axes_is_the_one_
/// feed_6_puts_there` pins exactly which pair overlaps, so a fifth convention
/// that collides with an existing prefix by accident fails instead of quietly
/// sharing accounting. Both statements are true at once because the clean is
/// wholesale over `{base}/{peer}/`: every prefix here is nested inside *that*.
///
/// **3. `--verify` is answered by structure, not by scope** — see `run_verify`'s
/// mirror arm. §0.2a said *"this one is the wrong root and no extra arm fixes
/// it"*; that is true of an arm operating on the swept file set and false of one
/// that follows a **declaration**, which is the same move that closed the
/// `app/site-asset` and `app/feed/entry` instances (*a heuristic scan filters on
/// presence, so it cannot see absence — structure can*).
pub struct MirrorAxis<'a> {
    pub mirrors: &'a [crate::domain::feed::feed_mirror::MirrorPlan],
}

impl PublishAxis for MirrorAxis<'_> {
    fn name(&self) -> &'static str {
        "mirrors"
    }
    fn tree_prefixes(&self) -> Vec<&'static str> {
        // §6.0.1's derived key, under the GATHERER. The carried bodies are not
        // here and cannot be — see `carried_peers`. No `system/signature/` row:
        // a gathered entry's signature is its **author's**, so it is carried
        // under the author's segment and never minted under ours.
        vec![crate::domain::feed::mirror_prefix()]
    }
    fn incoming(&self) -> usize {
        self.mirrors.len()
    }
    /// ⭐ **The only non-empty answer in the table.** Each gathered author's
    /// entries and detached signatures are bound under *their* peer segment,
    /// which is what makes them reachable by the reader a consumer already has
    /// (`feed_mirror::Carried`).
    fn carried_peers(&self) -> Vec<String> {
        let mut peers: Vec<String> =
            self.mirrors.iter().flat_map(|m| m.carried_peers()).collect();
        peers.sort();
        peers.dedup();
        peers
    }
    fn project(
        &self,
        out_dir: &Path,
        _peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        if self.mirrors.is_empty() {
            return Ok(None);
        }
        // The prefixed base, for `FeedAxis`'s reason: `publish_mirror` writes
        // `{dir}/{peer}/…` directly and takes no prefix of its own.
        let base = paths::prefixed_root(out_dir, prefix);
        let mut entries = 0usize;
        for plan in self.mirrors {
            crate::domain::feed::feed_mirror::publish_mirror(&base, root, plan)?;
            entries += plan.entry_count();
        }
        let authors = self.carried_peers().len();
        Ok(Some(format!(
            "mirrors: {} gathered view(s), {entries} entry(ies) from {authors} author(s) \
             → {}",
            self.mirrors.len(),
            crate::domain::feed::mirror_prefix(),
        )))
    }
}

// ---------------------------------------------------------------------------
// repositories — `APP-CONVENTION-REPOS` §13.1, §13a.2
// ---------------------------------------------------------------------------

/// **The fifth axis: the repositories a publisher named** (`B-374`). What it records is
/// `entity_sdk_repos::publish::plan`'s answer, unchanged: the keyed records at their keys, and every
/// version's closure as hash-only bodies at the content route, where a static reader walks a version
/// from its ref (§13.1 item 3). The plan reads the publisher's own store
/// (`adapters::storage::publisher_repos`); this row only writes it.
///
/// ⚠ **Three prefixes, and the third is shared**: `system/revision/{H}/branches/…` (the refs, the
/// kernel's revision namespace) and `system/signature/` (each commit record's detached signature,
/// §3.3.1), which apps and the feed also write.
pub struct ReposAxis<'a> {
    pub publication: Option<&'a entity_sdk_repos::publish::Publication>,
}

impl PublishAxis for ReposAxis<'_> {
    fn name(&self) -> &'static str {
        "repos"
    }
    fn tree_prefixes(&self) -> Vec<&'static str> {
        vec!["app/repos/", "system/revision/", "system/signature/"]
    }
    fn incoming(&self) -> usize {
        self.publication.map_or(0, |p| p.repos.len())
    }
    /// A repository's identity is its record's path under its publisher (§2), so this axis writes only
    /// the publisher's own.
    fn carried_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn project(
        &self,
        out_dir: &Path,
        peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        let Some(p) = self.publication.filter(|p| !p.repos.is_empty()) else { return Ok(None) };
        let base = paths::prefixed_root(out_dir, prefix);
        for (key, entity) in &p.keyed {
            publish_writer::write_entity(&base, peer_id, key, entity, Some(root)).map_err(|e| format!("{key}: {e}"))?;
        }
        for entity in &p.by_hash {
            root.put_only(entity);
        }
        let mut line = format!(
            "repos: {} repositor(ies), {} version(s), {} bodies by hash → {peer_id}/app/repos/",
            p.repos.len(),
            p.repos.iter().map(|r| r.versions).sum::<usize>(),
            p.by_hash.len()
        );
        for r in &p.repos {
            line.push_str(&format!(
                "\n  repos: {} on {} at {}",
                r.id.as_str(),
                r.branch.as_str(),
                &r.head.to_hex()[..12]
            ));
        }
        Ok(Some(line))
    }
}

/// ⭐ **A builder's builds** (`B-407` BR-18d-2): for each repository `--builds=` names, its kept runs and
/// inputs index under `app/builds/{H}/`, the `build-provenance` records about each output under `app/builds/provenance/`,
/// each signed at the kernel's pointer, by hash each run's log and each `[deliver]`ed output's closure, and every other
/// output by its hash alone (meta `-24-a`; `entity_sdk_builds_handler::publish::plan`). What the Builds window reads back
/// from a publication (`published`). A build's own record, which names who asked, is not carried.
pub struct BuildsAxis<'a> {
    pub publication: Option<&'a entity_sdk_builds_handler::publish::Publication>,
}

impl PublishAxis for BuildsAxis<'_> {
    fn name(&self) -> &'static str {
        "builds"
    }
    fn tree_prefixes(&self) -> Vec<&'static str> {
        vec!["app/builds/", "system/signature/"]
    }
    fn incoming(&self) -> usize {
        self.publication.map_or(0, |p| p.groups.iter().map(|g| g.runs).sum())
    }
    /// A builder publishes the runs it kept and the records it signed, under itself.
    fn carried_peers(&self) -> Vec<String> {
        Vec::new()
    }
    fn project(
        &self,
        out_dir: &Path,
        peer_id: &str,
        prefix: &str,
        root: &mut RootProjector,
    ) -> Result<Option<String>, String> {
        let Some(p) = self.publication.filter(|p| !p.keyed.is_empty()) else { return Ok(None) };
        let base = paths::prefixed_root(out_dir, prefix);
        for (key, entity) in &p.keyed {
            publish_writer::write_entity(&base, peer_id, key, entity, Some(root)).map_err(|e| format!("{key}: {e}"))?;
        }
        for entity in &p.by_hash {
            root.put_only(entity);
        }
        let mut line = format!(
            "builds: {} run(s), {} output(s) ({} not delivered, by hash only), {} record(s), {} bodies by hash → {peer_id}/app/builds/",
            p.groups.iter().map(|g| g.runs).sum::<usize>(),
            p.groups.iter().map(|g| g.outputs).sum::<usize>(),
            p.groups.iter().map(|g| g.digest_only).sum::<usize>(),
            p.groups.iter().map(|g| g.records).sum::<usize>(), p.by_hash.len()
        );
        for g in &p.groups {
            line.push_str(&format!("\n  builds: {} — {} run(s)", g.h, g.runs));
        }
        Ok(Some(line))
    }
}

/// The instant the feed's §4.2 head is stamped with.
///
/// ⚠ **`SystemTime::now()` is the obvious answer and it would make every publish
/// of this tree produce a different signed root.** `plan_index` gives the head
/// the *publish* instant deliberately — it is the one small mutable pointer a
/// reader polls, and a page's stamp is a witness of its own entries so that an
/// untouched page keeps its bytes (`A-41`). But **who supplies that instant is
/// the caller's decision**, and a wall clock is what turns a projection into
/// something that is not a function of the tree it read: the head lands in the
/// trie, so the site root moves on every run, and `G-PIN-4`'s whole comparand —
/// *one fixture, two publishers, identical site root* — becomes unreachable for
/// any tree carrying a feed. It is exactly the defect
/// `system/peer/published-root`'s `published_at` already has, and which
/// `EXTENSION-TREE` §3.2's determinism rule 3 states as *"no timestamp — a
/// snapshot is pure structural data."*
///
/// So the publisher hands it the feed's own **high-water mark**: the newest
/// authored `created_at`. It still moves whenever the feed changes, which is
/// everything a poller needs, and it never moves when it has not.
fn head_clock(feed: &OwnedFeed) -> u64 {
    feed.entries.iter().map(|e| e.created_at).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// **A publish's axes are enumerated in one place, and every one of them
    /// states the tree prefixes the wholesale clean removes.** The census is the
    /// point: the clean deletes `{base}/{peer}/` entire, so an axis nobody
    /// listed is not an axis that is left alone — it is one that is silently
    /// deleted the first time somebody publishes without it.
    ///
    /// ⚠ **This census asserts what the table SAYS. It cannot tell you whether
    /// the table is true** — that is
    /// [`every_key_an_axis_records_falls_under_a_prefix_it_declared`], and for
    /// two days this test was green over a `FeedAxis` row that was wrong.
    #[test]
    fn every_axis_names_the_tree_prefixes_the_clean_would_remove() {
        let sets = crate::domain::apps::ingest::IngestedSets::new();
        let all = axes("QmPeer", &[], &sets, None, &[], None, None);
        let rows: Vec<(&str, Vec<&str>)> =
            all.iter().map(|a| (a.name(), a.tree_prefixes())).collect();
        assert_eq!(
            rows,
            vec![
                ("sites", vec!["sites/"]),
                // ⭐ `B-62` increment 6c: `apps/` is gone. §3's namespace, plus
                // R13's signature at the kernel's invariant pointer — which the
                // feed row below ALSO declares. See `AppsAxis::tree_prefixes`
                // for why that is a shared borrow and not a collision.
                ("apps", vec!["app/application/", "system/signature/"]),
                ("feed", vec!["app/feed/", "system/signature/"]),
                ("mirrors", vec!["app/feed/mirrors/"]),
                // `B-374`: the records, the refs in the kernel's revision namespace, and each commit
                // record's signature at the pointer apps and the feed also write.
                ("repos", vec!["app/repos/", "system/revision/", "system/signature/"]),
                // `B-407`: the runs, inputs and records under the builder's builds, and each record's
                // signature at the same shared pointer.
                ("builds", vec!["app/builds/", "system/signature/"]),
            ],
            "a seventh L5 convention is a row in `axes` — if this fails because you added \
             one, add it here and check `run_plan` gives it a term"
        );
        // Nothing to publish is not an error on any axis; most publishers use
        // one convention.
        assert!(all.iter().all(|a| a.incoming() == 0));
    }

    /// ⭐⭐ **THE DECLARATION, MEASURED — every key an axis records falls under a
    /// prefix that axis declared.**
    ///
    /// Each axis is handed something real to publish, projected into a temp dir
    /// through a real [`RootProjector`], and the keys it **recorded** are
    /// compared against the prefixes it **declared**. That is the difference
    /// between a table and a guard: the census above is satisfied by whatever
    /// the rows happen to say, and this one is satisfied only by their being
    /// true.
    ///
    /// **It found a live false statement the first time it was run** —
    /// `FeedAxis` declared `app/feed/` and records one `system/signature/{hex}`
    /// per entry (`FEED-R2`). See the module doc for what that was one commit
    /// away from costing.
    ///
    /// **Anti-vacuity is the load-bearing half**, because an axis handed nothing
    /// records nothing and passes trivially: every axis must contribute at least
    /// one key, and the set of axes exercised is asserted, so a fifth row cannot
    /// join the table without a fixture. *A census you have not falsified reports
    /// what you hoped.*
    ///
    /// **Foreign keys are out of scope by construction, not by filtering:**
    /// [`RootProjector::record`] early-returns for a peer that is not the
    /// projector's own, so a mirror's carried entries never reach `bindings`.
    /// That is [`PublishAxis::carried_peers`]' subject and
    /// [`only_the_mirror_axis_writes_under_a_peer_that_is_not_the_publisher`]
    /// is where it is measured.
    #[test]
    fn every_key_an_axis_records_falls_under_a_prefix_it_declared() {
        let dir = tempfile::tempdir().unwrap();
        let mut projector = RootProjector::new(fixture_identity()).unwrap();
        let peer_id = projector.peer_id().to_string();

        let sites = vec![fixture_site(&peer_id)];
        let sets = fixture_app_sets();
        let feed = fixture_feed(&peer_id);
        let mirrors = fixture_mirrors(&peer_id);
        let repos = fixture_repos(dir.path());
        let builds = fixture_builds();

        let mut exercised: Vec<&str> = Vec::new();
        let mut recorded_by_axis: Vec<(&str, Vec<String>)> = Vec::new();
        for axis in axes(&peer_id, &sites, &sets, Some(&feed), &mirrors, Some(&repos), Some(&builds)) {
            let before: BTreeSet<String> =
                projector.bindings_for_measurement().into_keys().collect();
            axis.project(dir.path(), &peer_id, "", &mut projector)
                .unwrap_or_else(|e| panic!("axis '{}' projects: {e}", axis.name()));
            let after: BTreeSet<String> =
                projector.bindings_for_measurement().into_keys().collect();

            let new_keys: Vec<String> = after.difference(&before).cloned().collect();
            assert!(
                !new_keys.is_empty(),
                "axis '{}' recorded nothing — its fixture does not exercise it, so this \
                 gate cannot see whether its declaration is true",
                axis.name()
            );

            let declared = axis.tree_prefixes();
            let undeclared: Vec<&String> = new_keys
                .iter()
                .filter(|k| !declared.iter().any(|p| k.starts_with(p)))
                .collect();
            assert!(
                undeclared.is_empty(),
                "axis '{}' declares {declared:?} and recorded {undeclared:?}. A key outside \
                 every declared prefix is a publish this table cannot account for — add the \
                 prefix to `tree_prefixes`, and check whether a clean scoped to the \
                 declaration would strand it.",
                axis.name()
            );

            exercised.push(axis.name());
            recorded_by_axis.push((axis.name(), new_keys));
        }

        assert_eq!(
            exercised,
            vec!["sites", "apps", "feed", "mirrors", "repos", "builds"],
            "a seventh axis joined the table without a fixture here, so its declaration is \
             unmeasured"
        );

        // ⭐ The row this gate exists for, named rather than left implicit: the
        // feed records under BOTH of its declared prefixes, so dropping either
        // one reds this test rather than going quietly unstated.
        let feed_keys = &recorded_by_axis
            .iter()
            .find(|(n, _)| *n == "feed")
            .expect("the feed axis ran")
            .1;
        assert!(
            feed_keys.iter().any(|k| k.starts_with("app/feed/")),
            "the feed recorded no entry or index key: {feed_keys:?}"
        );
        assert!(
            feed_keys.iter().any(|k| k.starts_with("system/signature/")),
            "the feed recorded no `FEED-R2` signature, so this gate's own subject is \
             absent from its fixture: {feed_keys:?}"
        );
        // And the repositories under each of theirs: the records, the ref, the commit's signature.
        let repo_keys = &recorded_by_axis.iter().find(|(n, _)| *n == "repos").expect("the repos axis ran").1;
        for p in ["app/repos/", "system/revision/", "system/signature/"] {
            assert!(repo_keys.iter().any(|k| k.starts_with(p)), "the repos axis recorded nothing under {p}: {repo_keys:?}");
        }
        let build_keys = &recorded_by_axis.iter().find(|(n, _)| *n == "builds").expect("the builds axis ran").1;
        for p in ["app/builds/", "system/signature/"] {
            assert!(build_keys.iter().any(|k| k.starts_with(p)), "the builds axis recorded nothing under {p}: {build_keys:?}");
        }
    }

    // -- fixtures for the measured census -----------------------------------

    /// A real publication: one directory kept by the publisher's store under the fixture identity, so
    /// the keys it records are the publisher's (a foreign one would be skipped, measuring nothing).
    fn fixture_repos(tmp: &Path) -> entity_sdk_repos::publish::Publication {
        use crate::adapters::storage::publisher_repos::{keep_and_plan, parse_flag};
        let src = tmp.join("repo-src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("README.md"), "# demo\n").unwrap();
        let flag = parse_flag(src.to_str().unwrap()).unwrap();
        keep_and_plan(&fixture_identity(), &tmp.join("data"), &[flag], &[], 1_000).unwrap().publication
    }

    /// A builds publication as `publish::plan` answers one: a kept run under its group, a record about its
    /// output with the record's signature beside it, and a body by hash. `plan` itself is measured in
    /// core-rust (`publish_the_builds.rs`) and end to end in the Builds window's read-back row.
    fn fixture_builds() -> entity_sdk_builds_handler::publish::Publication {
        let e = |t: &str| entity_entity::Entity::new("app/test/fixture", t.as_bytes().to_vec()).unwrap();
        let (run, record, sig, body) = (e("run"), e("record"), e("sig"), e("body"));
        let keyed = std::collections::BTreeMap::from([
            (format!("app/builds/00aa/runs/{}", run.content_hash.to_hex()), run),
            (format!("app/builds/provenance/{}/{}", body.content_hash.to_hex(), record.content_hash.to_hex()), record.clone()),
            (format!("system/signature/{}", record.content_hash.to_hex()), sig),
        ]);
        entity_sdk_builds_handler::publish::Publication {
            keyed,
            by_hash: vec![body],
            groups: vec![entity_sdk_builds_handler::publish::Group { h: "00aa".into(), runs: 1, outputs: 1, digest_only: 0, records: 1 }],
        }
    }

    fn fixture_identity() -> entity_crypto::Keypair {
        entity_crypto::Keypair::from_seed([23u8; 32])
    }

    fn fixture_site(peer_id: &str) -> OwnedSite {
        use crate::base::site_format::{SiteManifest, SitePage};
        OwnedSite {
            peer_id: peer_id.to_string(),
            site_id: "demo".into(),
            manifest: SiteManifest::new("demo", "Demo", "index", vec![]),
            pages: vec![("index".to_string(), SitePage::markdown("Index", "hello"))],
            assets: vec![],
            content: Default::default(),
            theme: None,
        }
    }

    /// ⚠ **`declarations` is not optional in this fixture** — without a
    /// `version` the mint refuses every app, `AppsAxis::project` refuses the
    /// publish (correctly), and the gate above would red with an error that
    /// reads like a product defect. §2.1 makes `version` required and the
    /// deployed catalog entry has nowhere to carry it; that asymmetry is the
    /// whole of `IngestedApps::declarations`.
    fn fixture_app_sets() -> crate::domain::apps::ingest::IngestedSets {
        use crate::domain::apps::format::{AppBundle, AppCatalog, AppEntry};
        use crate::domain::apps::ingest::IngestedApps;
        use crate::domain::apps::mint::SourceDeclarations;
        let mut declarations = std::collections::BTreeMap::new();
        declarations.insert(
            "demo".to_string(),
            SourceDeclarations { version: Some("1.0.0".into()), ..Default::default() },
        );
        let mut sets = crate::domain::apps::ingest::IngestedSets::new();
        sets.insert(
            "apps".to_string(),
            IngestedApps {
                catalog: AppCatalog {
                    entries: vec![AppEntry {
                        id: "demo".into(),
                        name: "Demo".into(),
                        ..Default::default()
                    }],
                },
                bundles: vec![("demo".to_string(), AppBundle::new("<html></html>"))],
                assets: vec![],
                reach: Default::default(),
                declarations,
            },
        );
        sets
    }

    fn fixture_feed(peer_id: &str) -> OwnedFeed {
        use crate::base::embed::{EmbedData, EmbedNode, EmbedPayload};
        use crate::domain::feed::FeedEntry;
        let body = EmbedNode::new(
            "text/plain",
            EmbedData::new(EmbedPayload::Inline(b"a post".to_vec()), "a post"),
        );
        OwnedFeed {
            peer_id: peer_id.to_string(),
            entries: vec![FeedEntry::new(peer_id, 1_000, body)],
            content: Vec::new(),
        }
    }

    fn fixture_mirrors(gatherer: &str) -> Vec<crate::domain::feed::feed_mirror::MirrorPlan> {
        use crate::domain::feed::{FeedMirror, MirrorSubject};
        use crate::domain::feed::feed_mirror::{Carried, MirrorPlan};
        let author = "2AuthorPeerIdForThisCensus";
        vec![MirrorPlan {
            record: FeedMirror::new(
                MirrorSubject::timeline(author).reference(),
                0,
                7,
                gatherer,
            ),
            pages: Vec::new(),
            carried: vec![Carried {
                peer: author.to_string(),
                key: "app/feed/entries/ff".into(),
                entity: entity_entity::Entity::new(
                    "app/feed/entry",
                    entity_ecf::to_ecf(&entity_ecf::Value::Map(Vec::new())),
                )
                .unwrap(),
            }],
            content: Vec::new(),
        }]
    }

    /// ⛔ **The census reads like a partition and is not one — so say which pairs
    /// overlap, by name.**
    ///
    /// Asserted as an exhaustive set rather than "the mirror nests": a check
    /// spelled that way is satisfied by a table in which everything nests. A
    /// fifth row that lands inside an existing prefix by accident would share
    /// another axis's accounting silently — the two would each report a term,
    /// and one clean would satisfy both.
    ///
    /// ## ⭐⭐ There are TWO overlaps now, of two different kinds
    ///
    /// | pair | kind | why |
    /// |---|---|---|
    /// | `mirrors` ⊂ `feed` | a **nesting** | `app/feed/mirrors/` sits inside `app/feed/` because §6 puts it there — a fact about one convention, and **asymmetric**, so it appears once |
    /// | `apps` ∩ `feed` | a **shared borrow** | both write `system/signature/{hex}`, the *kernel's* invariant pointer (V7 §3.5), which neither convention owns. **Symmetric**, so it appears **twice** |
    ///
    /// ⛔ **The test name said *nesting* and that is now narrower than its
    /// subject**, which is why it was renamed in the same change rather than
    /// having a second kind quietly added to its list. (Same move as
    /// `ScriptPosture::LegacyCatalog`, whose name went narrower than its meaning
    /// and whose rename is still waiting on `A-111`.)
    ///
    /// ⛔ **And the shared row is a real bound on a change somebody will want to
    /// make.** A signature key carries **no convention segment**, so a clean
    /// narrowed to an axis's declared prefixes — which is what the declaration
    /// is *for*, see the module doc — cannot clean one convention's signatures
    /// without the other's. It has to be cleaned **once, for both**.
    #[test]
    fn the_only_prefix_overlaps_are_a_nesting_and_a_shared_kernel_pointer() {
        let sets = crate::domain::apps::ingest::IngestedSets::new();
        let all = axes("QmPeer", &[], &sets, None, &[], None, None);

        let mut nested: Vec<(&str, &str)> = Vec::new();
        for a in &all {
            for b in &all {
                if a.name() == b.name() {
                    continue;
                }
                // Plural on both sides: a pair collides if ANY of one axis's
                // prefixes sits inside ANY of the other's. Checking only the
                // first would have stopped seeing the feed's second prefix the
                // day it was added.
                if a.tree_prefixes()
                    .iter()
                    .any(|pa| b.tree_prefixes().iter().any(|pb| pa.starts_with(pb)))
                {
                    nested.push((a.name(), b.name()));
                }
            }
        }
        assert_eq!(
            nested,
            vec![
                // The shared kernel pointer — symmetric, hence both directions, among four axes.
                ("apps", "feed"),
                ("apps", "repos"),
                ("apps", "builds"),
                ("feed", "apps"),
                ("feed", "repos"),
                ("feed", "builds"),
                // §6's nesting — asymmetric, hence one direction.
                ("mirrors", "feed"),
                ("repos", "apps"),
                ("repos", "feed"),
                ("repos", "builds"),
                ("builds", "apps"),
                ("builds", "feed"),
                ("builds", "repos"),
            ],
            "an axis prefix moved inside another one. If that is deliberate, it belongs \
             in this list with the reason and with which KIND it is (a nesting, or a \
             shared borrow of a namespace neither convention owns); if it is not, the \
             two rows now report one subgraph twice."
        );

        // ⭐ The two kinds, told apart by the SHAPE of the overlap rather than
        // by a comment: a symmetric pair is a shared prefix, an asymmetric one
        // is a nesting. Spelled out so that a future row landing in the list
        // has to say which it is.
        let symmetric: Vec<&(&str, &str)> =
            nested.iter().filter(|(a, b)| nested.contains(&(*b, *a))).collect();
        assert_eq!(
            symmetric,
            vec![
                &("apps", "feed"),
                &("apps", "repos"),
                &("apps", "builds"),
                &("feed", "apps"),
                &("feed", "repos"),
                &("feed", "builds"),
                &("repos", "apps"),
                &("repos", "feed"),
                &("repos", "builds"),
                &("builds", "apps"),
                &("builds", "feed"),
                &("builds", "repos"),
            ],
            "`system/signature/` is the one prefix two axes SHARE rather than nest. A new \
             symmetric pair means a second namespace is written by two conventions, and the \
             clean has to be scoped for both at once."
        );
    }

    /// ⭐ **Exactly one axis writes outside its publisher's namespace, and the
    /// table says which.**
    ///
    /// Until §6's gatherer this was true of all of them and nothing recorded it,
    /// which is why `tree_prefix` read as a complete statement of what a publish
    /// touches. The count is asserted so a fifth convention that carries foreign
    /// bytes cannot join the table without the clean and the verify being asked
    /// about it.
    #[test]
    fn only_the_mirror_axis_writes_under_a_peer_that_is_not_the_publisher() {
        let sets = crate::domain::apps::ingest::IngestedSets::new();
        let empty = axes("QmPeer", &[], &sets, None, &[], None, None);
        assert!(
            empty.iter().all(|a| a.carried_peers().is_empty()),
            "an axis carrying nothing still named a foreign peer"
        );

        // One mirror of one author, which is the only shape that can answer
        // non-empty — and a plan with no carried rows would make this vacuous.
        let author = "2AuthorPeerIdForThisCensus";
        let mirrors = fixture_mirrors("QmPeer");
        let all = axes("QmPeer", &[], &sets, None, &mirrors, None, None);
        let carrying: Vec<(&str, Vec<String>)> = all
            .iter()
            .map(|a| (a.name(), a.carried_peers()))
            .filter(|(_, peers)| !peers.is_empty())
            .collect();
        assert_eq!(carrying, vec![("mirrors", vec![author.to_string()])]);
    }

    /// **The head's clock is the feed's own high-water mark, not the wall
    /// clock** — so two publishes of one unchanged tree produce one root. See
    /// [`head_clock`].
    #[test]
    fn the_feeds_head_is_stamped_from_its_entries_and_not_from_the_wall_clock() {
        use crate::base::embed::{EmbedData, EmbedNode, EmbedPayload};
        use crate::domain::feed::FeedEntry;

        let node = |s: &str| {
            EmbedNode::new(
                "text/plain",
                EmbedData::new(EmbedPayload::Inline(s.as_bytes().to_vec()), s),
            )
        };
        let feed = OwnedFeed {
            peer_id: "QmPeer".into(),
            entries: vec![
                FeedEntry::new("QmPeer", 1_000, node("first")),
                // Out of order on purpose: `max`, not `last`. §4.5 makes the
                // order authored, so a backdated post at the end must not drag
                // the high-water mark backwards.
                FeedEntry::new("QmPeer", 9_000, node("newest")),
                FeedEntry::new("QmPeer", 2_000, node("backdated")),
            ],
            content: Vec::new(),
        };
        assert_eq!(head_clock(&feed), 9_000);

        let empty =
            OwnedFeed { peer_id: "QmPeer".into(), entries: Vec::new(), content: Vec::new() };
        assert_eq!(head_clock(&empty), 0, "and it never reaches for a clock it does not have");
    }
}
