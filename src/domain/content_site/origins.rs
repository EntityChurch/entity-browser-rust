//! The site-origin registry — `target_peer_id → static HTTP origin`.
//!
//! When a link names a site on **another** peer
//! (`entity://{peer}/sites/...`), the [`MultiResolver`] needs to
//! know *where* to fetch that peer's published artifacts. That mapping is
//! this registry: a small, reactive, reload-surviving key→value store
//! under OUR peer's app namespace
//! (`app/entity-browser/site-origins/{target}`).
//!
//! **This is a bootstrap/override cache, NOT canonical discovery.** The
//! canonical "where is peer X reachable" answer is X's *advertised
//! transport profile* (the `endpoint.url` in its signed `/manifest`); the
//! petname/registry substrate resolves *names → peer_ids*, a different
//! axis (see the registry review). The one genuinely
//! out-of-band fact is the *first* origin URL — seeded here for the demo
//! or set by the user; once a manifest is fetched the origin can flow
//! from there. Kept in the tree (not a Rust field) so a write fires the
//! window watch → re-render, and it survives reload (closure design §5).
//!
//! **Worker-arm note:** `get_origin` reads via the cache mirror, which is
//! fed only for *subscribed* prefixes — any surface that reads this must
//! also watch [`app_paths::site_origins_prefix`]
//! (`[[feedback_worker_cache_get_needs_subscription]]`).

use entity_entity::Entity;

use crate::app_paths::{self, APP_ID};
use crate::adapters::entity::peers::Peers;

/// Entity type for a registry entry (frontend app state).
const ORIGIN_TYPE: &str = "app/state/site_origin";

/// Record `target_peer_id`'s HTTP origin under `our_peer_id`'s registry.
/// The write fires the registry-prefix watch (reactive). `origin` is a
/// scheme-qualified base URL, e.g. `http://localhost:8083` (no trailing
/// slash needed — callers trim).
/// **Marked [`SOURCE_USER`]**, because this is the out-of-band setter: the
/// Registry Browser's *Open in Site Browser* (a peer the reader went and got,
/// via a signed binding that peer published about itself) and test seeding. A
/// deployment document will not overwrite one of these — it reports the
/// divergence and leaves it. The deployment's own registrations go through
/// [`adopt_deployment_origin`], which is the only writer of [`SOURCE_DEPLOYMENT`].
///
/// ⛔ **A route the deployment already gave is not re-marked** (`B-133`,
/// 2026-11-12). Resolving `media.example` — a publisher the landing domain
/// registered — used to overwrite the deployment's row with this one, same
/// address, now marked `user`. The Apps estate reads only deployment-marked
/// rows ([`crate::domain::apps::sources::sources_for`]) and the deployment never
/// overwrites a `user` row, so **looking a name up once took that publisher's
/// apps out of the person's list for good**, reachable only through *by
/// publisher* — the operator's *"I have to view apps by publisher to see their
/// apps"*. **A deployment row is never overwritten by a lookup** — not only
/// when the address matches. The first fix compared addresses, and the
/// `curated` preview walked straight past it: the landing's own row is `""`
/// (*this domain*, reached as `passim-5f06:8620`) while the registry bound
/// `http://localhost:8620` — one server, two spellings, and a person can reach
/// any site by two names. The deployer's route already fetches that publisher
/// and the live document keeps it current every boot; a lookup adds nothing
/// it needs, so it writes nothing. A lookup still writes where there is no row,
/// or where the row is already the person's.
pub fn set_origin(peers: &Peers, our_peer_id: &str, target_peer_id: &str, origin: &str) {
    let path = origin_path(our_peer_id, target_peer_id);
    // ⛔ B-161: a row still being read may be the deployment's; write nothing.
    // ⛔ B-178: over what was read. A deployed row bound while this was in
    // flight is re-read, and it is left alone. Direct is readable in the same
    // pass (sync tests and the immediate boot seed depend on it).
    let entity = origin_entity_from(origin, SOURCE_USER);
    peers.rewrite(our_peer_id, path, move |now| match now {
        Some(existing) if decode_source(existing) == SOURCE_DEPLOYMENT => None,
        _ => Some(entity.clone()),
    });
}

/// Tree path of `target_peer_id`'s origin entry under `our_peer_id`'s
/// registry. Exposed so the owned boot-load step can seed it durably via
/// [`Peers::put_if_absent`](crate::adapters::entity::peers::Peers::put_if_absent) instead of
/// the fire-and-forget [`set_origin`].
pub fn origin_path(our_peer_id: &str, target_peer_id: &str) -> String {
    app_paths::site_origin_path(APP_ID, our_peer_id, target_peer_id)
}

/// Who put an origin record here.
///
/// **This exists because `put_if_absent` cannot tell the two apart, and that
/// conflation is a live risk.** Boot used to register a deployment-config origin
/// with `put_if_absent`, rationale *"a returning user's override wins"* — but an
/// absence check cannot distinguish *"the user overrode this"* from *"we wrote
/// it ourselves last boot"*. The consequence: **a domain that moves a peer's
/// origin (new CDN, new host, same publisher identity) leaves every returning
/// profile on the old origin forever.** R1 does not catch it — R1 compares
/// *identity*, and the identity did not change. Preserving a real override needs
/// a **marked** override, not an absence check. (AP30, one layer down from the
/// record shape: the same "we already asked once" defect.)
pub const SOURCE_DEPLOYMENT: &str = "deployment";
/// A peer the **user** went and opened (the Registry Browser's *Open in Site
/// Browser*). A deployment document does not overwrite one of these; it says so
/// and leaves it.
pub const SOURCE_USER: &str = "user";

/// Build the origin registry entity for `origin` (trailing slash trimmed),
/// marked as deployment-written. See [`origin_entity_from`].
pub fn origin_entity(origin: &str) -> Entity {
    origin_entity_from(origin, SOURCE_DEPLOYMENT)
}

/// Build the origin registry entity for `origin`, marked with who wrote it.
pub fn origin_entity_from(origin: &str, source: &str) -> Entity {
    origin_entity_marked(origin, source, false)
}

/// The value of a row's `for` field when the deployment lists the publisher for
/// its **apps only** (`apps_only`, `B-257` chunk 4).
pub const FOR_APPS: &str = "apps"; // i18n-ignore — a stored token

/// [`origin_entity_from`], with the apps-only mark. ⚠ **Its own field, not a
/// third `source` value**: `source` says who wrote the row and `for` says what
/// the domain lists the publisher for — two facts, two fields (AP40). A row
/// without the mark is byte-identical to one written before it existed (AP43).
pub fn origin_entity_marked(origin: &str, source: &str, apps_only: bool) -> Entity {
    let data = if apps_only {
        entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "origin" => entity_ecf::text(origin.trim_end_matches('/')),
            "source" => entity_ecf::text(source),
            "for" => entity_ecf::text(FOR_APPS)
        })
    } else {
        entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "origin" => entity_ecf::text(origin.trim_end_matches('/')),
            "source" => entity_ecf::text(source)
        })
    };
    Entity::new(ORIGIN_TYPE, data).unwrap()
}

/// Whether a row carries the apps-only mark.
fn decode_apps_only(entity: &Entity) -> bool {
    let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
        return false;
    };
    value.as_map().is_some_and(|m| {
        m.iter().any(|(k, v)| k.as_text() == Some("for") && v.as_text() == Some(FOR_APPS))
    })
}

/// ⭐ **The publishers this profile holds routes to for their apps only** —
/// read off the rows, so it holds on a boot that read no deployment document
/// (a returning local-home profile never re-reads one, and
/// `precache_origin_sites` runs on every boot).
pub fn apps_only_peers(peers: &Peers, our_peer_id: &str) -> std::collections::BTreeSet<String> {
    let prefix = app_paths::site_origins_prefix(APP_ID, our_peer_id);
    let mut out = std::collections::BTreeSet::new();
    for entry in peers.tree_listing(our_peer_id, &prefix) {
        let Some(target) = entry.path.strip_prefix(&prefix).map(|r| r.trim_start_matches('/')) else { continue };
        if target.is_empty() || target.contains('/') {
            continue;
        }
        if peers.get_entity(our_peer_id, &entry.path).is_some_and(|e| decode_apps_only(&e)) {
            out.insert(target.to_string());
        }
    }
    out
}

/// **Which registered publishers boot fetches the sites of**: every one of
/// `targets` not listed for its apps only ([`apps_only_peers`]). The one
/// filter both boot warm paths go through, so they cannot disagree.
pub fn site_warm_targets(peers: &Peers, our_peer_id: &str, targets: Vec<(String, String)>) -> Vec<(String, String)> {
    let skip = apps_only_peers(peers, our_peer_id);
    targets.into_iter().filter(|(p, _)| !skip.contains(p)).collect()
}

/// Who wrote the record at this path — **an unmarked record reads as
/// deployment-written**, and that default is a decision, not an accident.
///
/// Every record written before this field existed came from the boot
/// registration; treating them as user overrides would freeze exactly the strand
/// this marker exists to prevent, on every profile that has ever booted. There
/// has never been a surface where a user types an origin by hand, so the
/// conservative-looking alternative protects nothing that exists.
#[cfg(test)]
pub fn origin_source(peers: &Peers, our_peer_id: &str, target_peer_id: &str) -> Option<String> {
    let path = app_paths::site_origin_path(APP_ID, our_peer_id, target_peer_id);
    let entity = peers.get_entity(our_peer_id, &path)?;
    Some(decode_source(&entity))
}

fn decode_source(entity: &Entity) -> String {
    let Ok(value) = ciborium::from_reader::<ciborium::Value, _>(entity.data.as_slice()) else {
        return SOURCE_DEPLOYMENT.to_string();
    };
    value
        .as_map()
        .and_then(|m| {
            m.iter().find_map(|(k, v)| match k.as_text() {
                Some("source") => v.as_text().map(str::to_string),
                _ => None,
            })
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SOURCE_DEPLOYMENT.to_string())
}

/// What [`adopt_deployment_origin`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Adoption {
    /// No record here before — the document's origin is now registered.
    Seeded,
    /// A deployment-written record named a different origin. **Replaced**, which
    /// is the whole point: this is the CDN move that used to strand a profile
    /// forever.
    Updated { from: String },
    /// The registered origin already matches. No write.
    Unchanged,
    /// A **user**-marked record disagrees. Kept, and the divergence reported
    /// rather than silently obeyed in either direction.
    KeptUserOverride { theirs: String },
}

/// Register `origin` for `target_peer_id` **from a deployment document**,
/// replacing a stale deployment-written value and never a user's.
///
/// Reads authoritatively (`get_entity_async`, not the Worker cache mirror — at
/// boot the registry prefix is not subscribed yet, so the sync read would
/// answer `None` and every boot would look like a fresh seed).
pub async fn adopt_deployment_origin(
    peers: &Peers,
    our_peer_id: &str,
    target_peer_id: &str,
    origin: &str,
    apps_only: bool,
    timeout_ms: u32,
) -> Result<Adoption, String> {
    let path = origin_path(our_peer_id, target_peer_id);
    let origin = origin.trim_end_matches('/').to_string();
    let existing = peers
        .get_entity_async(our_peer_id, &path)
        .await
        .map_err(|e| format!("origin read: {e}"))?;

    // One decision point, shared with `mirror_origins` — see
    // `adoption_decision`. Two copies of this branch is how "kept the user's"
    // and "no change" drift apart between two writers of the same registry.
    let outcome = adoption_decision(existing.as_ref(), &origin);
    // ⭐ **Heal, `B-133`:** a `user` row naming the SAME route the document
    // declares is not an override — it is what [`set_origin`] wrote over this
    // deployment's own row when the person looked the name up, before that
    // stopped. Nothing the person said is lost by marking it the deployment's
    // again, and it puts the publisher back in their Apps list.
    let reclaim = outcome == Adoption::Unchanged
        && existing.as_ref().is_some_and(|e| decode_source(e) == SOURCE_USER);
    // ⭐ `B-257` chunk 4: the document's `apps_only` is the deployment's to set
    // and to take back, so an unchanged route whose mark disagrees is written.
    let remark = outcome == Adoption::Unchanged
        && existing.as_ref().is_some_and(|e| decode_source(e) == SOURCE_DEPLOYMENT && decode_apps_only(e) != apps_only);
    if reclaim || remark || matches!(outcome, Adoption::Seeded | Adoption::Updated { .. }) {
        peers
            .put_and_wait(
                our_peer_id,
                path,
                origin_entity_marked(&origin, SOURCE_DEPLOYMENT, apps_only),
                timeout_ms,
            )
            .await
            .map_err(|e| format!("origin write: {e}"))?;
    }
    Ok(outcome)
}

/// Decide what a mirror/adopt write should do, given whatever is already at the
/// destination. **Pure** — no I/O — because this branch is the whole safety
/// argument and it should be testable without a store.
///
/// The four outcomes are [`Adoption`]'s, deliberately reused rather than given a
/// parallel vocabulary: they mean exactly the same four things here, and two
/// enums for one decision is how a "kept the user's" turns into a "no change"
/// somewhere downstream (AP40).
pub fn adoption_decision(existing: Option<&Entity>, incoming_origin: &str) -> Adoption {
    let incoming = incoming_origin.trim_end_matches('/');
    let Some(entity) = existing else {
        return Adoption::Seeded;
    };
    let current = decode_origin(entity).unwrap_or_default();
    if current == incoming {
        return Adoption::Unchanged;
    }
    if decode_source(entity) == SOURCE_USER {
        return Adoption::KeptUserOverride { theirs: current };
    }
    Adoption::Updated { from: current }
}

/// What one [`mirror_origins`] pass did.
///
/// Counts rather than a per-target list: an incident wants *how many moved and
/// did anything refuse*, and the per-target detail is already on its own log
/// line. `source_unheard` is separate from `0 seeded` for the AP30 reason — *we
/// could not read the source* and *the source had nothing* are different facts,
/// and only one of them means the destination is now knowingly incomplete.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MirrorReport {
    pub seeded: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub kept_user_override: usize,
    /// The source peer's registry could not be listed. **Nothing was written**
    /// — a read that cannot answer must never be able to change state
    /// (AP30 corollary (a)).
    pub source_unheard: bool,
    /// Targets whose record at the **destination** could not be read, and which
    /// were therefore left alone.
    ///
    /// Its own counter rather than silence, for two reasons. It is a distinct
    /// fact (AP40) — the pass ran, the source was fine, and these specific
    /// targets are unresolved — and, bluntly, **without it this arm cannot be
    /// falsified**: a destination we cannot read is usually one we cannot write
    /// either, so "skipped the read" and "tried to seed and the write failed"
    /// leave every other count at zero and look identical. Measured: the first
    /// version of `an_unreadable_destination_skips_that_target_rather_than_seeding_over_it`
    /// stayed **green** with the guard neutered.
    pub unreadable_targets: usize,
    /// Source and destination are the same peer, so there was nothing to do.
    /// This is the shipped default (a Site Browser on the system peer) and it
    /// is named rather than folded into an all-zero report, because *"nothing
    /// to do"* and *"a pass that found nothing"* are not the same fact.
    pub same_peer: bool,
}

impl MirrorReport {
    fn record(&mut self, outcome: &Adoption) {
        match outcome {
            Adoption::Seeded => self.seeded += 1,
            Adoption::Updated { .. } => self.updated += 1,
            Adoption::Unchanged => self.unchanged += 1,
            Adoption::KeptUserOverride { .. } => self.kept_user_override += 1,
        }
    }

    /// Did this pass change anything the reader will see?
    pub fn wrote_anything(&self) -> bool {
        self.seeded > 0 || self.updated > 0
    }
}

/// Copy every origin registered under `from_peer` into `to_peer`'s registry.
///
/// # Why this exists
///
/// The origin registry is **per-reader-peer by design**, and that is not an
/// accident to be flattened: the peer whose registry a Site Browser reads is the
/// same peer whose tree caches the fetched content (`site_cache_prefix`,
/// `resolve_from_my_store`, `persist_to_cache`), which is what makes a reload
/// and an offline read work at all. Widening the *read* across peers would break
/// that pairing; the registry has to be where the cache is.
///
/// But both production writers — boot's `adopt_deployment_origin` and the
/// Registry Browser's *Open in Site Browser* — write under
/// [`Peers::system_peer_id`](crate::adapters::entity::peers::Peers::system_peer_id) only. So a
/// Site Browser bound to any **other** local peer reads an empty registry: every
/// foreign site resolves `Unreachable`, and the deployment's own home origin is
/// invisible. That is reachable today — `open "Site Browser" @somepeer` in the
/// Shell binds a window to any peer the profile has — and it is *also* the
/// latent half of the coming system/user split, where `system_peer_id()` stops
/// aliasing `primary_peer_id` and **every** Site Browser lands on the empty side.
///
/// So: make the writers reach the readers. This runs at spawn, is a no-op when
/// the bound peer *is* the system peer (the shipped default), and re-runs each
/// spawn, which is what gives a later deployment change a way to propagate.
///
/// # What it will not do
///
/// **Never overwrite a `user`-marked record at the destination.** A user's
/// *Open in Site Browser* under `to_peer` outranks a copy of the deployment's
/// idea of the same peer, exactly as it does in `adopt_deployment_origin`, and
/// the divergence is reported rather than obeyed in either direction (AP30/D24).
/// **The source's own mark is preserved**, not restamped as `deployment`: a copy
/// of a user override is still a user override, and restamping it would let the
/// next boot silently replace it.
///
/// **`tree_children_async` / `get_entity_async`, not their sync twins — AP41.**
/// The sync pair answers from the per-prefix cache mirror, which at spawn is not
/// primed for a peer nobody has subscribed. This is a spawn-path pass with no
/// frame budget to protect.
pub async fn mirror_origins(
    peers: &Peers,
    from_peer: &str,
    to_peer: &str,
    timeout_ms: u32,
) -> MirrorReport {
    let mut report = MirrorReport::default();
    if from_peer == to_peer {
        report.same_peer = true;
        return report;
    }
    let source = match list_origins_async(peers, from_peer).await {
        Ok(list) => list,
        Err(e) => {
            tracing::warn!(
                from_peer = %from_peer,
                to_peer = %to_peer,
                error = %e,
                "site-origin mirror: source registry unreadable — copying nothing"
            );
            report.source_unheard = true;
            return report;
        }
    };
    for (target, origin, src_mark) in source {
        let path = origin_path(to_peer, &target);
        let existing = match peers.get_entity_async(to_peer, &path).await {
            Ok(e) => e,
            Err(e) => {
                // Same rule as the listing: an errored read is not an answer, so
                // this target is skipped rather than blindly overwritten.
                tracing::warn!(
                    to_peer = %to_peer,
                    target = %target,
                    error = %e,
                    "site-origin mirror: destination unreadable for this target — skipping it"
                );
                report.unreadable_targets += 1;
                continue;
            }
        };
        let outcome = adoption_decision(existing.as_ref(), &origin);
        if matches!(outcome, Adoption::Seeded | Adoption::Updated { .. }) {
            if let Err(e) = peers
                .put_and_wait(
                    to_peer,
                    path,
                    origin_entity_from(&origin, &src_mark),
                    timeout_ms,
                )
                .await
            {
                tracing::warn!(
                    to_peer = %to_peer, target = %target, error = %e,
                    "site-origin mirror: write failed"
                );
                continue;
            }
        }
        if let Adoption::KeptUserOverride { theirs } = &outcome {
            tracing::info!(
                to_peer = %to_peer, target = %target,
                theirs = %theirs, source_origin = %origin,
                "site-origin mirror: kept this peer's own override"
            );
        }
        report.record(&outcome);
    }
    report
}

/// How long a mirror write may take before we give up on that target. Matches
/// the boot seed's budget — same store, same op.
pub const MIRROR_TIMEOUT_MS: u32 = 5_000;

/// Mirror the system peer's registry onto **every other local peer**, and report
/// each pass. Called from `boot_load`, immediately after the deployment
/// document's own origins have been adopted — so the source is final before it
/// is copied.
///
/// # Why this is a boot step and not a window-spawn step
///
/// A spawn-time hook is where this belongs on paper, and it is not available:
/// `Peers` is a non-`Clone` router, so a task spawned from a window factory
/// cannot hold it across an await, and this pass is a *conversation* (list the
/// source, then read each destination record before deciding to write). The
/// blessed escape hatches do not fit either — `WriterHandle` is write-only and
/// `DispatchHandle` is single-peer with no read. `boot_load` is an `async fn`
/// on the app that already awaits `adopt_deployment_origin` in a loop, so it is
/// the one place the borrow lives long enough.
///
/// **The bound that costs, stated rather than discovered:** an origin registered
/// *mid-session* — the Registry Browser's *Open in Site Browser* — reaches other
/// local peers only on the next boot. For the window that click opens this is
/// immaterial, because that window is bound to the system peer by construction
/// (`RegistryBrowserModel::reader_peer`); it matters only for a Site Browser
/// already open on some other peer, which is the narrow residue of the case
/// this whole pass exists to close.
pub async fn mirror_to_all_local_peers(peers: &Peers) {
    let system = peers.system_peer_id().to_string();
    for reader in peers.peer_ids() {
        if reader == system {
            continue;
        }
        let report = mirror_origins(peers, &system, &reader, MIRROR_TIMEOUT_MS).await;
        report_mirror(&system, &reader, &report);
    }
}

/// The D13 line for one mirror pass — one per Site Browser spawn, whatever
/// happened, for the reason [`crate::shell::windowing::window_hydration::report`] exists: the
/// outcome that logs nothing is the one an incident needs.
pub fn report_mirror(from_peer: &str, to_peer: &str, r: &MirrorReport) {
    tracing::info!(
        from_peer = %from_peer,
        to_peer = %to_peer,
        outcome = %mirror_label(r),
        seeded = r.seeded,
        updated = r.updated,
        unchanged = r.unchanged,
        kept_user_override = r.kept_user_override,
        "site-origin registry mirrored onto the reader's peer"
    );
}

/// One word for what a pass did. Five outcomes, five words, and
/// `every_mirror_outcome_has_its_own_word` asserts the count so a sixth cannot
/// quietly reuse one.
pub fn mirror_label(r: &MirrorReport) -> &'static str {
    if r.same_peer {
        "not-needed"
    } else if r.source_unheard {
        "source-unheard"
    } else if r.unreadable_targets > 0 {
        // Checked before the write outcomes on purpose: a pass that moved two
        // origins and could not read a third is **partial**, and reporting it as
        // "mirrored" is the collapse AP40 is about.
        "partial"
    } else if r.wrote_anything() {
        "mirrored"
    } else if r.kept_user_override > 0 {
        "kept-override"
    } else {
        "already-current"
    }
}

/// `list_origins`, but subscription-independent on both arms — AP41.
///
/// Returns `(target_peer_id, origin, source_mark)`. Errors rather than returning
/// a short list, because a partial source listing would silently under-mirror
/// and the caller's whole job is completeness.
pub async fn list_origins_async(
    peers: &Peers,
    our_peer_id: &str,
) -> Result<Vec<(String, String, String)>, String> {
    let prefix = app_paths::site_origins_prefix(APP_ID, our_peer_id);
    // Flat prefix, every child a leaf binding. The `target.contains('/')` skip
    // below was the old recursive shape's guard and is now redundant; it stays
    // as a cheap assertion that the shape has not moved under us.
    let listing = peers
        .tree_children_async(our_peer_id, &prefix)
        .await
        .map_err(|e| format!("origin listing: {e}"))?
        .entries;
    let mut out: std::collections::BTreeMap<String, (String, String)> =
        std::collections::BTreeMap::new();
    for entry in listing {
        let Some(rest) = entry.path.strip_prefix(&prefix) else {
            continue;
        };
        let target = rest.trim_start_matches('/');
        if target.is_empty() || target.contains('/') {
            continue;
        }
        let path = origin_path(our_peer_id, target);
        let entity = peers
            .get_entity_async(our_peer_id, &path)
            .await
            .map_err(|e| format!("origin read {target}: {e}"))?;
        let Some(entity) = entity else { continue };
        if let Some(origin) = decode_origin(&entity) {
            out.insert(target.to_string(), (origin, decode_source(&entity)));
        }
    }
    Ok(out
        .into_iter()
        .map(|(t, (o, s))| (t, o, s))
        .collect())
}

/// How many registry rows the supersession resolve **changed**, and to whom —
/// a boot-time D13 report, not a per-frame one.
///
/// The 2026-09-05 incident healed silently once fixed, and a silent heal is how
/// the next one gets missed: nothing anywhere said that a stored registration
/// named a publisher that no longer exists. [`list_origins`] runs every frame
/// and must stay quiet, so the report is taken **once**, by boot, through this.
///
/// Returns `(rows_before, rows_after, resolved_pairs)`. `resolved_pairs` is
/// empty on every boot but the one after a re-key, which is the point: a boot
/// that reports nothing is a boot where nothing moved.
pub fn supersession_effect(
    peers: &Peers,
    our_peer_id: &str,
) -> (usize, usize, Vec<(String, String)>) {
    let raw = list_origins_raw(peers, our_peer_id);
    let resolved: Vec<(String, String)> = raw
        .iter()
        .filter_map(|(peer, _)| {
            let live = crate::adapters::storage::peer_supersession::resolve(peer);
            (live != *peer).then(|| (peer.clone(), live))
        })
        .collect();
    let after = apply_supersession(raw.clone(), crate::adapters::storage::peer_supersession::resolve).len();
    (raw.len(), after, resolved)
}

/// Look up `target_peer_id`'s registered HTTP origin from `our_peer_id`'s
/// registry, or `None` if unregistered (→ the resolver falls back to a
/// local read). Reads L1 via the router so it works on both arms (subject
/// to the Worker-arm subscription note above).
///
/// **Defined in terms of [`list_origins`], deliberately — ONE expression of
/// "which publisher is live", not two that can drift (C15).**
///
/// The 2026-09-05 incident was a registry read that had not been resolved
/// against supersession. Fixing only `list_origins` would have left this
/// function as a second reader of the same registry answering a different
/// question, and the two disagree in *both* directions after a re-key: this one
/// would hand back the retired publisher's origin, and — the case a
/// resolve-then-lookup version still gets wrong — it would answer `None` for a
/// live successor whose origin is only reachable via the retired row that
/// carries it. Routing through the listing makes the three arms of
/// [`apply_supersession`] the single place that decision is made.
///
/// **Cost, stated:** a full listing per call rather than one keyed read. The
/// registry holds one row per publisher a deployment declares (one or two in
/// practice, `dist-federation`'s widest case is a handful) and every read is
/// in-memory on both arms, so this is a few map lookups. If that ever stops
/// being true, cache the listing per frame — do **not** reintroduce a second
/// path to the answer.
pub fn get_origin(peers: &Peers, our_peer_id: &str, target_peer_id: &str) -> Option<String> {
    let live = crate::adapters::storage::peer_supersession::resolve(target_peer_id);
    list_origins(peers, our_peer_id)
        .into_iter()
        .find(|(peer, _)| *peer == live)
        .map(|(_, origin)| origin)
}

/// List **every** registered `(target_peer_id, origin)` under `our_peer_id`'s
/// registry — the canonical "what does this peer/domain host & reach" roster
/// the design's §8 browse-all front-door reads. Reads the durable **registry**
/// (not the raw deployment config), so it reflects every source that fed it:
/// the deployment-config `origins` map, `ENTITY_HOME_ORIGIN`, the e2e fixture,
/// and any returning-user override. One level (the immediate `{target}` keys),
/// sorted by peer-id, deduped. Arm-aware via [`Peers::tree_listing`] (Worker
/// arm: the reader must watch [`app_paths::site_origins_prefix`]).
/// **Superseded registrations are resolved here, and this is the chokepoint on
/// purpose (AP44).** A re-key leaves the retired publisher's registration in the
/// registry — nothing sweeps it, because the adoption path only ever *adds* —
/// so every caller of this function would otherwise have to remember to ask
/// `peer_supersession` itself. Seven do today and none did: the resolve had
/// exactly **two** call sites, both in `views/content_site/model.rs`, so the
/// content-site surface healed after a re-key and the Apps surface never did.
/// Found in production on 2026-09-05 by devops, on a real re-keyed deployment,
/// against a build whose own health checks were diagnosing the fault correctly
/// on the same boot (`fetch-failure-by-peer: diverges`, naming the dead peer)
/// while the resolver forty lines earlier could not see it.
///
/// **Read-time resolve, never a stored sweep** — the same stance
/// `peer_supersession` documents for the content-site call sites. The registry
/// keeps what it was told; what we *act on* is derived per read. Writing the
/// resolution down would be a durable record of a fact the live document owns
/// (AP30), and revalidation already exists to drop a record the domain
/// contradicts.
pub fn list_origins(peers: &Peers, our_peer_id: &str) -> Vec<(String, String)> {
    list_origins_marked(peers, our_peer_id)
        .into_iter()
        .map(|(peer, origin, _)| (peer, origin))
        .collect()
}

/// [`list_origins`] **with each row's source mark** — `(peer, origin, source)`,
/// the same triple [`withdrawn_rows`] consumes.
///
/// ⭐ **This exists because a route is not a holding, and a surface that cannot
/// see the mark cannot tell them apart.** `source` is
/// [`SOURCE_DEPLOYMENT`] or [`SOURCE_USER`]: the first is *the deployer said
/// this peer is part of the estate*, the second is *the person went and got
/// this peer's address*, and the difference is what stops *resolve a name →
/// press one button* from enlisting a publisher's whole app catalog in
/// somebody's launcher forever (`DESIGN-2026-11-05-b` §2, F2).
///
/// ⚠⚠ **The mark is carried THROUGH the supersession resolve, and reading it
/// afterwards by peer-id would be wrong.** [`apply_supersession`]'s
/// carry-forward arm emits a row under a **successor** id that has no
/// registration of its own, so asking [`origin_source`] about that id answers
/// `None` — the identifier moved and the lookup went blind (`AP77`). The mark
/// travels as the row's payload instead, which is why `apply_supersession` is
/// generic over it rather than over `String`.
pub fn list_origins_marked(
    peers: &Peers,
    our_peer_id: &str,
) -> Vec<(String, String, String)> {
    apply_supersession(
        list_origins_raw(peers, our_peer_id),
        crate::adapters::storage::peer_supersession::resolve,
    )
    .into_iter()
    .map(|(peer, (origin, source))| (peer, origin, source))
    .collect()
}

/// [`list_origins`] **without** the supersession resolve — what is literally in
/// the registry.
///
/// **PRIVATE, and that is the enforcement point (AP44).** The incident this
/// module was changed for is a surface reading rows nobody had resolved, so the
/// fix must not be a convention that the next surface has to know about. There
/// is no way to obtain an unresolved listing from outside this module; if you
/// find yourself wanting one, you want [`list_origins`] and a reason written
/// down. Keeping [`apply_supersession`] pure is what makes the decision
/// testable without this function being reachable.
/// The payload is `(origin, source)` — see [`list_origins_marked`] for why the
/// mark rides the row instead of being looked up afterwards.
fn list_origins_raw(peers: &Peers, our_peer_id: &str) -> Vec<(String, (String, String))> {
    let prefix = app_paths::site_origins_prefix(APP_ID, our_peer_id);
    let mut out: std::collections::BTreeMap<String, (String, String)> =
        std::collections::BTreeMap::new();
    for entry in peers.tree_listing(our_peer_id, &prefix) {
        let Some(rest) = entry.path.strip_prefix(&prefix) else {
            continue;
        };
        let target = rest.trim_start_matches('/');
        // The registry is one level — `{prefix}/{target}`. Skip empties and
        // any deeper path (defensive; the registry never nests today).
        if target.is_empty() || target.contains('/') {
            continue;
        }
        // One `get_entity` for both facts. Two reads (the origin, then its
        // source) could answer about a row the first one rejected. And this must
        // never call `get_origin`: that routes through `list_origins`, which reads
        // this, and the first cut of the 2026-09-05 fix recursed until the stack
        // died (`get_origin_and_list_origins_agree_after_a_rekey`).
        let path = app_paths::site_origin_path(APP_ID, our_peer_id, target);
        let Some(entity) = peers.get_entity(our_peer_id, &path) else {
            continue;
        };
        if let Some(origin) = decode_origin(&entity) {
            out.insert(target.to_string(), (origin, decode_source(&entity)));
        }
    }
    out.into_iter().collect()
}

/// Rewrite a raw registry listing so it names **live** publishers.
///
/// Pure, and takes the resolver as an argument rather than reaching for the
/// thread-local, so the whole decision is gated by `make test` on both arms —
/// `peer_supersession`'s own map is a thread-local and the cases that matter
/// here are *hypothetical* maps, which is the same reason `resolve_in` was split
/// out from `resolve`.
///
/// Three cases, and the middle one is the one a naive version gets wrong:
///
/// - **Not superseded** → kept verbatim. A peer nothing replaced resolves to
///   itself, so this is every row on every boot but the one after a re-key.
/// - **Superseded, successor is separately registered** → the retired row is
///   **dropped**. The successor's own registration was written by
///   `adopt_deployment_origin` from the live deployment document, which is
///   authoritative over anything we inferred; carrying the old origin forward
///   could only overwrite a better answer with a worse one.
/// - **Superseded, successor NOT registered** → the origin is **carried
///   forward** under the successor's id. Dropping here would be the tempting,
///   tidy choice and it is wrong: a re-key is normally the same publisher at the
///   same origin, so dropping the only row that names that origin turns a
///   recoverable re-key into an unreachable publisher — availability lost to
///   hygiene.
///
/// Two retired peers collapsing onto one unregistered successor is resolved by
/// first-wins over the sorted raw list. Deterministic, and it cannot arise from
/// the single-publisher recovery this mechanism supports (see `AGENTS.md` on why
/// re-key recovery is single-publisher).
/// ⚠ **Generic over the row's payload, and that is load-bearing rather than
/// tidy.** The carry-forward arm emits a row under an id that has **no
/// registration**, so anything a caller wants to know about that row has to
/// travel *with* it — a second lookup keyed on the resolved id answers about a
/// peer that was never registered (`AP77`: a check keyed on an identifier goes
/// blind when the identifier moves). [`list_origins_marked`] carries
/// `(origin, source)` through here for exactly that reason.
fn apply_supersession<P: Clone>(
    raw: Vec<(String, P)>,
    resolve: impl Fn(&str) -> String,
) -> Vec<(String, P)> {
    let registered: std::collections::BTreeSet<&str> =
        raw.iter().map(|(p, _)| p.as_str()).collect();
    let mut out: std::collections::BTreeMap<String, P> = std::collections::BTreeMap::new();
    for (peer, payload) in &raw {
        let live = resolve(peer);
        if live == *peer {
            out.insert(peer.clone(), payload.clone());
        } else if !registered.contains(live.as_str()) {
            out.entry(live).or_insert_with(|| payload.clone());
        }
        // else: superseded AND the successor speaks for itself — drop.
    }
    out.into_iter().collect()
}

/// **Seed a DEPLOYMENT-marked origin row, synchronously** — the test-side
/// counterpart to [`adopt_deployment_origin`].
///
/// ⭐ **This exists because three tests had been using [`set_origin`] to mean
/// *"the deployment registered this publisher"*, and it does not mean that** —
/// it writes [`SOURCE_USER`], the out-of-band setter. While nothing read the
/// mark the two were interchangeable; the moment
/// `apps::sources::sources_for` started honouring it, those fixtures were
/// asserting the opposite of what their names said. A gate whose fixture
/// expresses the wrong party is a gate that passes for the wrong reason.
///
/// Synchronous (and therefore not the boot path): `adopt_deployment_origin`
/// reads `get_entity_async` because at boot the registry prefix is not
/// subscribed yet, which is a constraint of boot and not of a fixture.
#[cfg(test)]
pub fn seed_deployment_origin(
    peers: &Peers,
    our_peer_id: &str,
    target_peer_id: &str,
    origin: &str,
) {
    let path = origin_path(our_peer_id, target_peer_id);
    let origin = origin.trim_end_matches('/');
    peers.seed_write(our_peer_id, path, origin_entity_from(origin, SOURCE_DEPLOYMENT));
}

/// **The host (and port) out of an origin** — `https://billslab.com/x` →
/// `billslab.com`. `None` for anything that does not look like one, because **a
/// string we could not read is not a host** and showing a mangled one beside a
/// publisher's name is worse than showing nothing.
///
/// ⭐ **One expression, because there were three.** `views::feed::output`,
/// `dom::site_directory` and now the apps grid all needed *"name the host this
/// came from"* for a compact provenance label, and each had hand-rolled it:
/// the first split on `/?#`, the second only on `/`, and they disagreed on an
/// origin carrying a query. Three callers of one semantic is the bar for
/// extracting it (C15), and it lives here because this module is where an
/// origin is normalized in the first place.
///
/// ⚠ **`crossimpl_go_live::host_of` is deliberately NOT a fourth caller** — it
/// strips the **port** as well, because it is naming a container's IP for a
/// signaling dial rather than labelling a source. Same-shaped code, different
/// question; merging them would quietly relabel `localhost:8456` as
/// `localhost`, which is the one distinction that matters on this box.
///
/// Hand-written rather than through a URL parser because this crate's origins
/// are `{scheme}://{host}[:{port}]` by construction (`deploy_origin` builds
/// them) and a dependency for a `split_once` would be the larger cost.
pub fn origin_host(origin: &str) -> Option<String> {
    let rest = origin.split_once("://").map(|(_, r)| r).unwrap_or(origin);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!host.is_empty()).then(|| host.to_string())
}

/// One registry row the live deployment document has stopped naming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawn {
    pub peer_id: String,
    pub origin: String,
}

/// Which deployment-written registry rows the live document has **withdrawn** —
/// `DESIGN-RESILIENCE…` §1.1f **item 3**, the *un-name before you remove* rule
/// run in the other direction.
///
/// The adoption path only ever *adds*: `adopt_deployment_origin` writes a row per
/// declared origin and nothing has ever removed one, so a peer a domain stops
/// hosting keeps a registered origin that 404s forever. It shows up in the
/// browse-all roster [`list_origins`] feeds, it burns the retry ladder on every
/// visit, and Doctor's check 2 reports it as `fetch-failure-by-peer`.
///
/// **Pure, and it takes the whole listing rather than one row**, for the same
/// reason `apply_supersession` and `decide_home` are pure: this decides what to
/// *delete*, so every combination has to be gated by `make test` on both arms
/// instead of only through a boot that happens to produce it.
///
/// Four rules, and three of them are refusals:
///
/// - **An empty `declared` withdraws NOTHING.** `DeploymentConfig` parses
///   `origins` into a `BTreeMap`, so an **absent** `origins` key and an explicit
///   `origins: {}` arrive identically — the AP40 collapse, one field over from
///   the one `superseded` avoids by never emitting an empty key. Until the parse
///   can tell them apart, the only safe reading is the weaker one: a document
///   that names no origins is declining to say which peers it hosts, not
///   withdrawing every one of them. **Stated bound: a deployer cannot express
///   "I host nobody"**, and that is the direction we can afford to be wrong in.
/// - **A `user`-marked row is never withdrawn.** The Registry Browser's *Open in
///   Site Browser* registers peers the reader went and got, which no deployment
///   document has any claim over — the same line `adopt_deployment_origin` draws
///   with [`Adoption::KeptUserOverride`], drawn again here because a delete path
///   that honoured the mark only on writes would silently undo every override.
/// - **The home peer's row is never withdrawn**, even undeclared. A home the
///   *user* chose (D25) may name a peer this document does not host, and taking
///   its origin away turns "your home is a bit stale" into "your home cannot be
///   fetched at all". Pass the **resolved** home, not the document's.
/// - Everything else deployment-written and undeclared is **un-named**.
///
/// **A superseded row needs no special case, and the reason is worth keeping.**
/// Where a retired peer's entry is deliberately preserved through a re-key
/// transition it is still *in* `declared` (`HomeClaim::Takes` keeps sibling
/// origins), so it is kept by rule 3 and the carry-forward arm of
/// [`apply_supersession`] still has its row. Once the deployer drops it, the
/// successor has a declared row of its own and the retired one is already inert
/// at read time. That is the one distinction from `apply_supersession`'s
/// "availability lost to hygiene" warning: **that** function is acting on an
/// inference with no document in hand, and this one is acting on the live
/// document explicitly not naming the peer.
///
/// Un-naming is **reversible by the next publish** — a document that declares
/// the origin again re-seeds it as [`Adoption::Seeded`] on the next boot (E1) —
/// and it does **not** touch the peer's cached content under `/{foreign}/…`,
/// which stays readable exactly as a retired publisher's catalogs do (D24: a
/// cache that drops what it cannot re-verify turns an outage into a missing app).
/// We remove the *name*, never the bytes.
pub fn withdrawn_rows(
    rows: &[(String, String, String)],
    declared: &std::collections::BTreeMap<String, String>,
    home_peer: &str,
) -> Vec<Withdrawn> {
    if declared.is_empty() {
        return Vec::new();
    }
    rows.iter()
        .filter(|(peer, _, source)| {
            source != SOURCE_USER && peer != home_peer && !declared.contains_key(peer.as_str())
        })
        .map(|(peer, origin, _)| Withdrawn { peer_id: peer.clone(), origin: origin.clone() })
        .collect()
}

/// What one [`unname_withdrawn_origins`] pass did.
///
/// `unreadable` is its own fact rather than an empty `unnamed`: *we could not
/// list the registry* and *the registry holds nothing withdrawn* decide
/// different things, and only the first means the next boot still owes the sweep
/// (AP40 / AP30 corollary (a) — a read that cannot answer never changes state).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct UnnameReport {
    pub examined: usize,
    pub unnamed: Vec<Withdrawn>,
    /// Removals the store refused. The row is still registered and will be
    /// re-offered next boot; counted so a persistent refusal is nameable.
    pub failed: usize,
    pub unreadable: bool,
}

/// Un-name every row [`withdrawn_rows`] identifies, durably.
///
/// **Call only with a document actually read this boot** — the same precondition
/// `peer_supersession::revalidate` carries, and for the same reason: no document
/// means no change, and D23's bounded fetch makes "no document" *more* common,
/// not less. A truncated document must never be able to empty the registry.
///
/// Runs **after** the adopt loop, so the rows the document does declare are
/// already written and the listing it judges is final.
pub async fn unname_withdrawn_origins(
    peers: &Peers,
    our_peer_id: &str,
    declared: &std::collections::BTreeMap<String, String>,
    home_peer: &str,
    timeout_ms: u32,
) -> UnnameReport {
    // NOTE: no `declared.is_empty()` short-circuit here, deliberately. The rule
    // lives in `withdrawn_rows` and nowhere else (C15) — a second copy would be
    // the cheaper code and an untestable guard, since the pure one already
    // returns nothing and the duplicate could be deleted with every test still
    // green. The cost is one listing read on a document that declares no
    // origins, which is a boot-path map walk.
    let mut report = UnnameReport::default();
    let rows = match list_origins_async(peers, our_peer_id).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "site-origins: could not list the registry — nothing un-named this boot"
            );
            report.unreadable = true;
            return report;
        }
    };
    report.examined = rows.len();
    for row in withdrawn_rows(&rows, declared, home_peer) {
        let path = origin_path(our_peer_id, &row.peer_id);
        match peers.remove_and_wait(our_peer_id, &path, timeout_ms).await {
            Ok(_) => {
                tracing::info!(
                    target_peer = %row.peer_id,
                    origin = %row.origin,
                    "site-origins: the deployment no longer declares this publisher — \
                     UN-NAMED its origin (its cached content is untouched, and a document \
                     that declares it again re-registers it on the next boot)"
                );
                report.unnamed.push(row);
            }
            Err(e) => {
                tracing::error!(
                    error = %e,
                    target_peer = %row.peer_id,
                    "site-origins: could not un-name a withdrawn origin — it stays registered \
                     and will 404 until the next boot retries"
                );
                report.failed += 1;
            }
        }
    }
    if !report.unnamed.is_empty() || report.failed > 0 {
        tracing::info!(
            examined = report.examined,
            unnamed = report.unnamed.len(),
            failed = report.failed,
            declared = declared.len(),
            "site-origins: un-named the publishers the deployment stopped declaring"
        );
    }
    report
}

/// Read the origin out of a registry record.
///
/// ⭐⭐ **A RECORDED EMPTY ORIGIN IS SAME-ORIGIN. It is not an absent record,
/// and reading it as one made one click un-name a publisher permanently
/// (found in production on 2026-09-17, by the operator, on the first real
/// registry walk).**
///
/// `""` is this codebase's spelling of *"this SPA's own origin"* and says so in
/// four places: [`PinnedPublisher::origin`](super::signed_fetch::PinnedPublisher)
/// (*"`\"\"` = same-origin"*), `RegistryBrowserModel::pin` (*"an empty origin is
/// legitimate — it means same-origin"*), the `registry_pin` handler (*"that is
/// same-origin, a legitimate and common answer, not a missing one"*), and
/// `deployment_config::expand_origin`, whose whole first arm it is. Every URL
/// builder downstream already handles it — [`PublishLayout::conventional`] trims
/// the origin and emits root-relative URLs, which is exactly right for a
/// publisher hosted where the app is.
///
/// This function was the one place that read it as *nothing*, silently. The
/// consequence, measured end to end against a live review deployment:
///
/// - `open_in_site_browser` is the only product caller of [`set_origin`] and it
///   stores the binding's origin **verbatim**. A single-domain deployment binds
///   its publisher same-origin, so the stored value is `""`.
/// - So the write succeeded and the row was **invisible to its own reader**:
///   [`list_origins`] dropped it, [`get_origin`] answered `None`.
/// - And it **overwrote** the concrete origin boot had adopted — at
///   [`SOURCE_USER`], which D25 deliberately refuses to overwrite. The product's
///   own boot line said so every reload afterwards:
///   `outcome = KeptUserOverride { theirs: "" }`. **Nothing in the product could
///   repair it**: boot refuses by design, and `unname_withdrawn_origins` skips
///   `user` rows by design.
/// - Both surfaces that enumerate publishers went dark. The Feed window rendered
///   *"this deployment does not know where they are hosted"* about a publisher
///   one relative URL away, and the Site Browser rail rendered **"No sites
///   yet"** on the same boot that logged
///   `warm_peer_sites: cached 7 foreign site manifest(s)` — the bytes were in
///   the store, the name was gone.
///
/// ⇒ ***the fix belongs at the reader, not at the writer.*** Expanding `""` in
/// `open_in_site_browser` (which is what boot does, and boot's comment states
/// the rule — *"the registry treats an empty origin as unregistered, so we store
/// the concrete URL"*) would have repaired this one caller and left the rule as
/// a thing the next writer has to know: AP44, *if the rule needs the word
/// "every", the structure has to enforce it*. It would also have pinned a
/// concrete host into a `user`-marked row that is never refreshed again, which
/// is AP50's shape one field over — where storing `""` relocates itself if the
/// domain moves.
///
/// **Three facts stay three facts (AP40).** No row at all → `None` (the
/// resolver falls back to a local read, and `feed_gatherers`' *a gatherer we
/// have no route to contributes no leg* still holds). An `origin` key that is
/// absent or not text → `None`, because a record we cannot read is not a
/// registration. A **recorded** `""` → `Some("")`, same-origin, because
/// somebody wrote it down.
fn decode_origin(entity: &Entity) -> Option<String> {
    let value: ciborium::Value = ciborium::from_reader(entity.data.as_slice()).ok()?;
    value.as_map()?.iter().find_map(|(k, v)| match k.as_text() {
        Some("origin") => v.as_text().map(str::to_string),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐ `B-257` chunk 4: the document's `apps_only` lands on the row, both
    /// warm paths read it off the row, and taking it out of the document takes
    /// it off the row — while a row without the mark keeps its old bytes.
    #[test]
    fn an_apps_only_mark_is_written_by_the_adopt_read_by_the_warm_filter_and_taken_back() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        block_on(adopt_deployment_origin(&peers, &me, "2KSites", "https://s.example", false, 5_000)).unwrap();
        block_on(adopt_deployment_origin(&peers, &me, "2KApps", "https://a.example", true, 5_000)).unwrap();
        assert_eq!(apps_only_peers(&peers, &me).into_iter().collect::<Vec<_>>(), vec!["2KApps".to_string()]);
        let targets = vec![("2KSites".to_string(), "s".to_string()), ("2KApps".to_string(), "a".to_string())];
        assert_eq!(site_warm_targets(&peers, &me, targets.clone()), vec![("2KSites".to_string(), "s".to_string())]);
        assert_eq!(list_origins(&peers, &me).len(), 2, "both are routes");
        // Unchanged origin, the mark taken back: the row is rewritten.
        block_on(adopt_deployment_origin(&peers, &me, "2KApps", "https://a.example", false, 5_000)).unwrap();
        assert!(apps_only_peers(&peers, &me).is_empty());
        assert_eq!(site_warm_targets(&peers, &me, targets.clone()).len(), 2);
        // A row without the mark is the bytes it always was (AP43).
        assert_eq!(
            origin_entity_marked("https://s.example", SOURCE_DEPLOYMENT, false),
            origin_entity_from("https://s.example", SOURCE_DEPLOYMENT)
        );
    }

    /// ⭐ **One expression of *"name the host this came from"*, where there
    /// were three** — and the two it replaced disagreed, which is why this
    /// pins the stricter reading rather than either original.
    ///
    /// `views::feed::output` split on `/?#`; `dom::site_directory` split on `/`
    /// alone and stripped only `http(s)://`. So an origin carrying a query
    /// labelled one surface `acme.example` and the other
    /// `acme.example?x=1` — a provenance label that is **wrong and
    /// plausible**, which is the worst kind. The shared one takes the first.
    #[test]
    fn a_host_is_read_out_of_an_origin_and_nothing_else_is() {
        assert_eq!(origin_host("https://billslab.com/x"), Some("billslab.com".into()));
        assert_eq!(origin_host("http://localhost:8456/"), Some("localhost:8456".into()));
        // ⚠ The PORT is kept. `localhost:8456` and `localhost:8081` are two
        // different deployments on this box, and a label that called them both
        // `localhost` would be useless on the one machine this is developed on.
        assert_ne!(origin_host("http://localhost:8456"), origin_host("http://localhost:8081"));
        // The disagreement that earned the extraction.
        assert_eq!(origin_host("https://acme.example?x=1"), Some("acme.example".into()));
        assert_eq!(origin_host("https://acme.example#frag"), Some("acme.example".into()));
        // A scheme-less value is still read — `deploy_origin` always builds one,
        // but a stored row is somebody else's bytes.
        assert_eq!(origin_host("acme.example/p"), Some("acme.example".into()));
        // ⛔ **A string we could not read is not a host.** Same-origin is the
        // empty string in this codebase, and labelling it as a host would print
        // an empty chip beside a publisher's name.
        assert_eq!(origin_host(""), None);
        assert_eq!(origin_host("https://"), None);
        assert_eq!(origin_host("/relative"), None);
    }

    /// ⭐⭐ **The source mark survives the supersession resolve — including
    /// through the carry-forward arm, where a lookup by peer-id would answer
    /// about a peer that was never registered (`AP77`).**
    ///
    /// That arm emits a row under the **successor's** id out of the retired
    /// peer's registration, so `origin_source(successor)` is `None`. Any
    /// consumer that resolved first and then asked for the mark would read
    /// *"unmarked"* — which `decode_source` renders as `deployment` — and a
    /// `user` row would silently become part of the estate on the one boot
    /// after a re-key. Carrying the mark as the row's payload is what makes
    /// that unrepresentable.
    #[test]
    fn the_source_mark_rides_the_row_through_a_rekey() {
        let map: std::collections::BTreeMap<&str, &str> = [("old", "new")].into_iter().collect();
        let resolve = |p: &str| map.get(p).map(|s| s.to_string()).unwrap_or_else(|| p.to_string());

        let got = apply_supersession(
            vec![(
                "old".to_string(),
                ("http://old.example".to_string(), SOURCE_USER.to_string()),
            )],
            resolve,
        );
        assert_eq!(
            got,
            vec![(
                "new".to_string(),
                ("http://old.example".to_string(), SOURCE_USER.to_string())
            )],
            "the retired row's origin AND its mark are carried to the successor"
        );
    }

    /// ⛔ **Looking up a name the deployment already registered does not take
    /// that publisher out of the person's estate** (`B-133`): the row stays
    /// deployment-marked whatever address the lookup carried; only a publisher
    /// with no row, or the person's own row, takes the lookup's.
    #[test]
    fn a_lookup_of_a_deployed_route_leaves_it_the_deployments() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_deployment_origin(&peers, &me, "PUBA", "https://a.example");
        seed_deployment_origin(&peers, &me, "PUBB", "https://b.example");

        set_origin(&peers, &me, "PUBA", "https://a.example/");
        assert_eq!(origin_source(&peers, &me, "PUBA").as_deref(), Some(SOURCE_DEPLOYMENT), "same route: nothing new was learned");

        // One server, two spellings — the `curated` preview's `""` vs
        // `http://localhost:8620`. Still the deployment's, still its route.
        set_origin(&peers, &me, "PUBB", "https://elsewhere.example");
        assert_eq!(origin_source(&peers, &me, "PUBB").as_deref(), Some(SOURCE_DEPLOYMENT), "a lookup never takes a deployed row");
        assert_eq!(get_origin(&peers, &me, "PUBB").as_deref(), Some("https://b.example"));

        set_origin(&peers, &me, "PUBC", "https://c.example");
        assert_eq!(origin_source(&peers, &me, "PUBC").as_deref(), Some(SOURCE_USER), "no row: the person's, as before");

        let estate = crate::domain::apps::sources::sources_for(&list_origins_marked(&peers, &me), &me, &crate::domain::apps::sources::AppScope::Estate);
        assert!(estate.iter().any(|(p, _)| p == "PUBA"), "the looked-up deployed publisher is still in the list: {estate:?}");
    }

    /// ⛔ **B-178, red first**: the deployment binds its row for a publisher
    /// while a lookup of that publisher is in flight. A lookup never takes a
    /// deployed row; the blind write took this one, because it had read none.
    #[test]
    fn a_deployed_row_bound_while_a_lookup_is_in_flight_stays_the_deployments() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        let other = peers.writer_handle_for(&me).unwrap();
        let raced = crate::adapters::entity::peers::race::between_read_and_write(move |path| {
            other.put(path.to_string(), origin_entity("https://deployed.example"));
        });
        set_origin(&peers, &me, "PUBD", "https://looked-up.example");
        assert!(raced.fired(), "the lookup's write is not bound to what it read");
        assert_eq!(origin_source(&peers, &me, "PUBD").as_deref(), Some(SOURCE_DEPLOYMENT), "a lookup took a deployed row");
        assert_eq!(get_origin(&peers, &me, "PUBD").as_deref(), Some("https://deployed.example"));
    }

    /// The marked listing and the plain one agree about every row, and the
    /// plain one is defined in terms of the marked one — so there is no second
    /// path to *"which publishers are registered"* that could drift (C15, which
    /// is the rule `get_origin` next door exists to obey).
    #[test]
    fn the_marked_listing_and_the_plain_one_cannot_disagree() {
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        seed_deployment_origin(&peers, &me, "PUBA", "https://a.example");
        set_origin(&peers, &me, "PUBB", "https://b.example");

        let marked = list_origins_marked(&peers, &me);
        assert_eq!(
            marked,
            vec![
                ("PUBA".into(), "https://a.example".into(), SOURCE_DEPLOYMENT.into()),
                ("PUBB".into(), "https://b.example".into(), SOURCE_USER.into()),
            ]
        );
        assert_eq!(
            list_origins(&peers, &me),
            marked.iter().map(|(p, o, _)| (p.clone(), o.clone())).collect::<Vec<_>>()
        );
        // …and the per-row reader agrees with the listing, for the rows that
        // have one.
        for (peer, _, source) in &marked {
            assert_eq!(origin_source(&peers, &me, peer).as_deref(), Some(source.as_str()));
        }
    }

    /// `apply_supersession`'s three cases, as a pure function so every
    /// combination is gated by `make test` rather than only through a browser.
    /// The map is passed in, which is the same reason `resolve_in` exists.
    #[test]
    fn a_superseded_registration_resolves_to_the_live_publisher() {
        let map: std::collections::BTreeMap<&str, &str> = [("old", "new")].into_iter().collect();
        let resolve = |p: &str| map.get(p).map(|s| s.to_string()).unwrap_or_else(|| p.to_string());

        // 1. Successor separately registered → the retired row is DROPPED and
        //    the successor's own origin (from the live document) survives.
        assert_eq!(
            apply_supersession(
                vec![
                    ("old".into(), "http://old.example".into()),
                    ("new".into(), "http://new.example".into()),
                ],
                resolve
            ),
            vec![("new".to_string(), "http://new.example".to_string())],
        );

        // 2. Successor NOT registered → the origin is CARRIED FORWARD. Dropping
        //    here is the tidy-looking answer and it loses the only row naming
        //    the origin the new publisher is actually served from.
        assert_eq!(
            apply_supersession(vec![("old".into(), "http://shared.example".into())], resolve),
            vec![("new".to_string(), "http://shared.example".to_string())],
            "a re-key at the same origin must stay reachable, not be tidied away"
        );

        // 3. Nothing superseded → verbatim, which is every boot but one.
        assert_eq!(
            apply_supersession(vec![("other".into(), "http://other.example".into())], resolve),
            vec![("other".to_string(), "http://other.example".to_string())],
        );
    }

    /// A carried-forward row must never overwrite a real registration, whichever
    /// order the raw list arrives in — the successor's own row was written from
    /// the live deployment document and outranks anything we inferred.
    #[test]
    fn a_carried_forward_origin_never_outranks_the_successors_own() {
        let map: std::collections::BTreeMap<&str, &str> = [("zzz", "aaa")].into_iter().collect();
        let resolve = |p: &str| map.get(p).map(|s| s.to_string()).unwrap_or_else(|| p.to_string());
        // `zzz` (retired) sorts AFTER `aaa` (its successor), so the successor is
        // inserted first and the retired row is reached second.
        assert_eq!(
            apply_supersession(
                vec![
                    ("aaa".into(), "http://authoritative.example".into()),
                    ("zzz".into(), "http://stale.example".into()),
                ],
                resolve
            ),
            vec![("aaa".to_string(), "http://authoritative.example".to_string())],
        );
    }

    /// The other half of the 2026-09-05 fault: nothing swept the retired
    /// registration, so it survived every boot. Asserts the resolve happens at
    /// the chokepoint — a surface added tomorrow inherits it without knowing.
    #[test]
    fn a_retired_publishers_registration_does_not_survive_the_listing() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        set_origin(&peers, &me, "AAAold", "http://old.example");
        set_origin(&peers, &me, "ZZZnew", "http://new.example");

        assert_eq!(
            list_origins_raw(&peers, &me).len(),
            2,
            "the registry itself still holds both rows — the resolve is read-time, \
             not a stored sweep, so revalidation can still drop a false record"
        );

        crate::adapters::storage::peer_supersession::set_all(
            [("AAAold".to_string(), "ZZZnew".to_string())].into_iter().collect(),
        );
        let live = list_origins(&peers, &me);
        crate::adapters::storage::peer_supersession::set_all(Default::default());

        assert_eq!(
            live,
            vec![("ZZZnew".to_string(), "http://new.example".to_string())],
            "a retired publisher is still listed as reachable"
        );
    }

    /// `get_origin` and `list_origins` must never disagree about who is live —
    /// they are one expression now (C15), and this pins it in **both**
    /// directions, because a resolve-then-keyed-read version passes the first
    /// and fails the second.
    #[test]
    fn get_origin_and_list_origins_agree_after_a_rekey() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();

        // Only the RETIRED peer is registered — the successor has no row of its
        // own, so its origin is reachable only via the carried-forward one.
        set_origin(&peers, &me, "OLD", "http://shared.example");
        crate::adapters::storage::peer_supersession::set_all(
            [("OLD".to_string(), "NEW".to_string())].into_iter().collect(),
        );

        let listed = list_origins(&peers, &me);
        let asked_new = get_origin(&peers, &me, "NEW");
        let asked_old = get_origin(&peers, &me, "OLD");
        crate::adapters::storage::peer_supersession::set_all(Default::default());

        assert_eq!(listed, vec![("NEW".to_string(), "http://shared.example".to_string())]);
        assert_eq!(
            asked_new.as_deref(),
            Some("http://shared.example"),
            "the listing says NEW is reachable at this origin; asking about NEW directly \
             must not answer 'nowhere'"
        );
        assert_eq!(
            asked_old.as_deref(),
            Some("http://shared.example"),
            "a caller still holding the retired id is resolved forward, not refused"
        );
    }

    /// The boot report must be SILENT on an ordinary boot and specific on the
    /// one that matters — a report that fires every time is one nobody reads.
    #[test]
    fn the_supersession_report_is_silent_until_something_moves() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        set_origin(&peers, &me, "OLD", "http://old.example");
        set_origin(&peers, &me, "LIVE", "http://live.example");

        let (before, after, resolved) = supersession_effect(&peers, &me);
        assert_eq!((before, after), (2, 2));
        assert!(resolved.is_empty(), "nothing is superseded — this boot must log nothing");

        crate::adapters::storage::peer_supersession::set_all(
            [("OLD".to_string(), "LIVE".to_string())].into_iter().collect(),
        );
        let (before, after, resolved) = supersession_effect(&peers, &me);
        crate::adapters::storage::peer_supersession::set_all(Default::default());

        assert_eq!(before, 2, "the registry itself is untouched — read-time resolve");
        assert_eq!(after, 1, "the retired row collapses onto its successor");
        assert_eq!(
            resolved,
            vec![("OLD".to_string(), "LIVE".to_string())],
            "the report must name WHICH publisher was retired and WHO replaced it — \
             a count alone cannot be acted on"
        );
    }

    // ── §1.1f item 3 — un-naming a withdrawn publisher ────────────────────
    //
    // `withdrawn_rows` decides what to DELETE, so every arm gets a test here
    // rather than only the one a boot happens to produce. The shape is
    // `apply_supersession`'s: pure, whole-listing, no store.

    fn row(peer: &str, origin: &str, source: &str) -> (String, String, String) {
        (peer.to_string(), origin.to_string(), source.to_string())
    }

    fn declares(peers: &[&str]) -> std::collections::BTreeMap<String, String> {
        peers.iter().map(|p| (p.to_string(), format!("https://{p}.example"))).collect()
    }

    /// The plain case the item exists for: the domain stopped hosting a peer,
    /// so its registration stops naming one.
    #[test]
    fn a_publisher_the_document_stopped_declaring_is_un_named() {
        let rows = [
            row("kept", "https://kept.example", SOURCE_DEPLOYMENT),
            row("gone", "https://gone.example", SOURCE_DEPLOYMENT),
        ];
        let out = withdrawn_rows(&rows, &declares(&["kept"]), "kept");
        assert_eq!(
            out,
            vec![Withdrawn {
                peer_id: "gone".into(),
                origin: "https://gone.example".into()
            }],
            "only the undeclared row is withdrawn, and the report names its origin"
        );
    }

    /// **The guard that decides whether this feature is safe to ship.**
    /// `DeploymentConfig` parses `origins` into a `BTreeMap`, so an absent
    /// `origins` key and an explicit `origins: {}` are indistinguishable by the
    /// time they reach here — and `dist/` has no deployment document at all
    /// while a minimal one (`{"surface":"site"}`) names no origins. Sweeping on
    /// an empty declared set would empty the registry of every profile that
    /// booted against either.
    #[test]
    fn a_document_that_names_no_origins_withdraws_nothing() {
        let rows = [row("a", "https://a.example", SOURCE_DEPLOYMENT)];
        assert!(
            withdrawn_rows(&rows, &Default::default(), "").is_empty(),
            "declaring nothing is declining to say which peers are hosted — never a \
             withdrawal of all of them"
        );
    }

    /// A deployment document has no claim over a peer the reader went and got.
    /// The same line `adopt_deployment_origin` draws on the write path, drawn
    /// again on the delete path — honouring the mark only on writes would let a
    /// sweep silently undo every override.
    #[test]
    fn a_user_registered_origin_is_never_withdrawn_by_a_document() {
        let rows = [
            row("mine", "https://mine.example", SOURCE_USER),
            row("theirs", "https://theirs.example", SOURCE_DEPLOYMENT),
        ];
        let out = withdrawn_rows(&rows, &declares(&["other"]), "other");
        assert_eq!(
            out.iter().map(|w| w.peer_id.as_str()).collect::<Vec<_>>(),
            vec!["theirs"],
            "the user's row survives a document that declares neither"
        );
    }

    /// A home the **user** chose (D25) may name a peer this document does not
    /// host. Un-naming its origin turns "your home is stale" into "your home
    /// cannot be fetched", which is strictly worse than leaving a row that a
    /// later document can correct.
    #[test]
    fn the_resolved_home_peers_origin_survives_a_document_that_does_not_declare_it() {
        let rows = [row("myhome", "https://myhome.example", SOURCE_DEPLOYMENT)];
        assert!(
            withdrawn_rows(&rows, &declares(&["theirhome"]), "myhome").is_empty(),
            "the home peer is exempt even when the document declares someone else"
        );
        assert_eq!(
            withdrawn_rows(&rows, &declares(&["theirhome"]), "theirhome").len(),
            1,
            "and the exemption is the HOME, not a blanket pass — one bit apart"
        );
    }

    /// **The re-key transition, which is where a tidy version of this does
    /// damage.** After a re-key the document names the new peer as home and
    /// deliberately keeps the retired one's `origins` entry so old URLs resolve
    /// while visitors roll over. That entry is still *declared*, so the sweep
    /// must not touch it — `apply_supersession`'s carry-forward arm still needs
    /// the row it carries.
    #[test]
    fn a_retired_peer_the_document_still_routes_to_keeps_its_registration() {
        let rows = [
            row("2KOld", "https://cdn.example", SOURCE_DEPLOYMENT),
            row("2KNew", "https://cdn.example", SOURCE_DEPLOYMENT),
        ];
        assert!(
            withdrawn_rows(&rows, &declares(&["2KOld", "2KNew"]), "2KNew").is_empty(),
            "a routed retired peer is not a withdrawn one — this is the case the \
             affirmation rule exists for, one layer down"
        );
        // …and once the deployer tidies it away, it goes — the successor has a
        // declared row of its own, so nothing loses reachability.
        let out = withdrawn_rows(&rows, &declares(&["2KNew"]), "2KNew");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].peer_id, "2KOld");
    }

    /// The report separates *nothing to do* from *could not tell* (AP40). The
    /// pure half cannot produce `unreadable`, so this pins the default it is
    /// distinguished from.
    #[test]
    fn an_empty_pass_is_not_an_unreadable_one() {
        let report = UnnameReport::default();
        assert!(report.unnamed.is_empty());
        assert!(!report.unreadable, "a pass that found nothing has READ the registry");
    }

    /// The wiring, through a real store: the decision above is worth nothing if
    /// the row is still readable afterwards. Asserts the **listing**, not the
    /// return value — the removal is the subject, and `remove_and_wait` reporting
    /// success is not evidence that a reader stopped seeing the row (the
    /// recovery console's witness rule, one subsystem over).
    #[test]
    fn an_un_named_origin_is_gone_from_the_registry_and_its_neighbours_are_not() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        // `set_origin` marks USER, so write the two deployment rows the way boot
        // does — through the adopt path, which is the only writer of the
        // deployment mark.
        assert_eq!(adopt(&peers, &me, "kept", "https://kept.example"), Adoption::Seeded);
        assert_eq!(adopt(&peers, &me, "gone", "https://gone.example"), Adoption::Seeded);
        set_origin(&peers, &me, "mine", "https://mine.example");
        assert_eq!(list_origins(&peers, &me).len(), 3, "all three registered");

        let report = block_on(unname_withdrawn_origins(
            &peers,
            &me,
            &declares(&["kept"]),
            "kept",
            5_000,
        ));

        assert_eq!(report.examined, 3);
        assert_eq!(report.failed, 0);
        assert!(!report.unreadable);
        assert_eq!(
            report.unnamed.iter().map(|w| w.peer_id.as_str()).collect::<Vec<_>>(),
            vec!["gone"]
        );
        let after: Vec<String> =
            list_origins(&peers, &me).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            after,
            vec!["kept".to_string(), "mine".to_string()],
            "the withdrawn row is gone from what a reader sees; the declared one and \
             the user's own are untouched"
        );
    }

    /// **The consequence, not the bookkeeping — the sibling of AP54's Apps
    /// gate, with withdrawal as the trigger instead of a re-key.**
    ///
    /// Registry rows are not rendered anywhere (measured: `list_origins` has
    /// seven consumers and every one of them either subscribes a prefix or picks
    /// a fetch target — **there is no surface that displays the registry**, which
    /// is most of why the 2026-09-05 incident was invisible). So the honest
    /// question is not *is the row gone* but *does a surface stop acting on it*,
    /// and `app_sources` is where that is observable.
    ///
    /// ⚠⚠ **What this gate covered, and what it covers now** — the same note the
    /// re-key twin carries (`views::games`), for the same reason. It was built
    /// around `app_source`'s *"prefer the origin whose catalog we already
    /// hold"* arm, which the warmed catalog is what made pick the withdrawn
    /// peer; `B-76` deleted that arm, so **the mechanism it was cut against is
    /// no longer expressible.** What survives is the property that actually
    /// failed: a withdrawn publisher must leave the list `app_sources` returns,
    /// and the assertion now reads the whole list rather than one winner — so a
    /// sweep that left the row in place can no longer pass by sort order.
    /// The warming and the sort-first choice are kept: together they assert
    /// that *holding a withdrawn publisher's catalog does not keep it listed*.
    ///
    /// **Registered through the ADOPT path, not `set_origin`**, because
    /// `set_origin` marks `user` and a user-marked row is exempt by design. Using
    /// it here would make the sweep a no-op and the test vacuous.
    ///
    /// Falsified: neuter the removal in `unname_withdrawn_origins` and this reds
    /// with `apps_peer == the withdrawn publisher`.
    #[test]
    fn a_withdrawn_publisher_stops_serving_apps_to_a_returning_profile() {
        use crate::domain::apps::format::AppCatalog;
        use crate::domain::apps::paths;
        use crate::shell::views::games::app_sources;
        // ⚠ `skip(1)`: `app_sources`' first row is this profile's OWN tree,
        // which is always present and is not a declared publisher
        // (`apps::sources::sources_for`'s `Estate` arm). This gate is about
        // the FOREIGN rows — the ones a withdrawn declaration must remove.
        let publishers = |peers: &Peers, me: &str| -> Vec<String> {
            app_sources(peers, me).into_iter().skip(1).map(|(p, _)| p).collect()
        };
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();

        // Real generated peer ids — `catalog_path` is peer-qualified, so a
        // placeholder string makes the warming `put` a silent no-op and the
        // precondition unreachable.
        let a = Peers::new_direct().primary_peer_id().to_string();
        let b = Peers::new_direct().primary_peer_id().to_string();
        let (withdrawn, kept) = if a < b { (a, b) } else { (b, a) };
        let (withdrawn, kept) = (withdrawn.as_str(), kept.as_str());

        assert_eq!(adopt(&peers, &me, withdrawn, "http://old.example"), Adoption::Seeded);
        assert_eq!(adopt(&peers, &me, kept, "http://new.example"), Adoption::Seeded);
        peers
            .writer_handle_for(&me)
            .expect("direct arm always has a writer")
            .put(
                paths::catalog_path(withdrawn, paths::APPS_SET),
                AppCatalog::default().to_entity(),
            );
        assert!(
            publishers(&peers, &me).contains(&withdrawn.to_string()),
            "PRECONDITION: the profile must be sourcing apps from the peer about to be \
             withdrawn, or this test cannot tell the fix from the defect"
        );

        // The deployer republishes declaring only the surviving peer.
        let declared: std::collections::BTreeMap<String, String> =
            [(kept.to_string(), "http://new.example".to_string())].into_iter().collect();
        let report =
            block_on(unname_withdrawn_origins(&peers, &me, &declared, kept, 5_000));
        assert_eq!(report.unnamed.len(), 1, "report: {report:?}");

        // ⚠ **The assertion got STRONGER with `B-76` and the test is the same
        // test.** It used to read "the single source moved off the withdrawn
        // peer onto the kept one", which a fan-out cannot express — the
        // launcher now lists every declared publisher. So it reads the list:
        // the withdrawn peer must be GONE from it, not merely out-ranked.
        // ⇒ a sweep that left the row in place used to be invisible here the
        // moment the kept peer happened to sort first; now it cannot be.
        assert_eq!(
            publishers(&peers, &me),
            vec![kept.to_string()],
            "the Apps surface is still sourcing from a publisher the deployment has \
             STOPPED DECLARING. Its catalogs 404, so every window-open spends a request \
             on it and files the result as a withheld artifact (AP54, one trigger over)"
        );
        assert!(
            peers
                .get_entity(&me, &paths::catalog_path(withdrawn, paths::APPS_SET))
                .is_some(),
            "the withdrawn peer's CACHED CONTENT must be untouched — we un-name, we do \
             not sweep bytes (D24: a cache that drops what it cannot re-verify turns an \
             outage into a missing app, and there is still no export path)"
        );
    }

    /// The precondition, exercised rather than commented: with nothing declared
    /// the pass must not read as "everyone was withdrawn". Neutering the guard
    /// in [`withdrawn_rows`] empties this registry.
    #[test]
    fn a_pass_with_nothing_declared_leaves_the_registry_whole() {
        let peers = Peers::new_direct();
        let me = peers.primary_peer_id().to_string();
        assert_eq!(adopt(&peers, &me, "a", "https://a.example"), Adoption::Seeded);
        assert_eq!(adopt(&peers, &me, "b", "https://b.example"), Adoption::Seeded);

        let report =
            block_on(unname_withdrawn_origins(&peers, &me, &Default::default(), "a", 5_000));

        assert!(report.unnamed.is_empty());
        assert_eq!(list_origins(&peers, &me).len(), 2, "both rows survive");
    }

    #[test]
    fn round_trips_an_origin_through_the_tree() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        assert_eq!(get_origin(&peers, &pid, "PEERB"), None, "unregistered → None");

        set_origin(&peers, &pid, "PEERB", "http://localhost:8083/");
        assert_eq!(
            get_origin(&peers, &pid, "PEERB").as_deref(),
            Some("http://localhost:8083"),
            "trailing slash trimmed on store"
        );

        // A different target is independent.
        assert_eq!(get_origin(&peers, &pid, "PEERC"), None);
        set_origin(&peers, &pid, "PEERC", "https://labs.example");
        assert_eq!(get_origin(&peers, &pid, "PEERC").as_deref(), Some("https://labs.example"));
    }

    /// ⭐⭐ **WHATEVER A WRITER STORES, THE READER READS BACK — and this is the
    /// enforcement point the empty-origin defect got past.**
    ///
    /// `set_origin` is the origin registry's only product writer of
    /// [`SOURCE_USER`] ( `RegistryBrowserModel::open_in_site_browser`, which
    /// hands it the origin a signed binding named, **verbatim**). Before
    /// 2026-09-17 a same-origin binding — `""`, which is what a single-domain
    /// deployment publishes — made that write land and be **invisible to
    /// `get_origin`**: the row existed, nothing could see it, and because it is
    /// marked `user` D25's adoption then refused to repair it on every
    /// subsequent boot. One click, permanently un-named publisher, on both the
    /// Feed and the Site Browser surfaces.
    ///
    /// **A write that succeeds and cannot be read is the silent shape**, so the
    /// property is asserted as a round trip over *every value a writer can
    /// hand us*, not as a claim about one of them. A new spelling of "where a
    /// peer is" is a row here, and it fails until somebody has checked that the
    /// reader agrees.
    ///
    /// The three facts stay three (AP40), which is the half a bare round trip
    /// would not measure: **no row** is still `None` — `feed_gatherers`' *a
    /// gatherer we have no route to contributes no leg* rests on it — while a
    /// **recorded** empty origin is `Some("")`, same-origin.
    #[test]
    fn every_origin_a_writer_can_store_is_one_the_reader_reads_back() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        // What a binding or a deployment document can legitimately name, and
        // what each is for. `expand_origin`'s three arms plus a hosting prefix.
        let writable = [
            ("", "same-origin — a single-domain deployment binds its own publisher this way"),
            ("/", "root-relative same-origin, which is what `--bind=name=peer@/` emits"),
            ("/prefix", "same-origin under a hosting prefix"),
            ("https://cdn.example", "a concrete cross-origin host"),
            ("https://cdn.example/prefix", "a concrete host under a hosting prefix"),
        ];

        for (i, (origin, why)) in writable.iter().enumerate() {
            let target = format!("PEER{i}");
            assert_eq!(
                get_origin(&peers, &pid, &target),
                None,
                "no row at all must stay absent — {why}"
            );
            set_origin(&peers, &pid, &target, origin);
            let read = get_origin(&peers, &pid, &target);
            assert_eq!(
                read.as_deref(),
                Some(origin.trim_end_matches('/')),
                "stored `{origin}` and the reader could not read it back ({why}) — \
                 a write that lands and is invisible is the shape that un-named a \
                 publisher in production"
            );
            assert!(
                list_origins(&peers, &pid).iter().any(|(p, _)| p == &target),
                "`{origin}` round-tripped through `get_origin` and is missing from \
                 the roster — the two readers of one registry disagree ({why})"
            );
        }

        // …and the count, so a row added above without a target of its own
        // cannot quietly stop being measured.
        assert_eq!(
            list_origins(&peers, &pid).len(),
            writable.len(),
            "every writable origin should have produced exactly one visible row"
        );
    }

    #[test]
    fn list_origins_returns_the_whole_registered_roster() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        // Empty registry → empty roster.
        assert!(list_origins(&peers, &pid).is_empty());

        // Register a few hosted peers from "different sources".
        set_origin(&peers, &pid, "PEERB", "http://b.example/");
        set_origin(&peers, &pid, "PEERA", "https://a.example");
        set_origin(&peers, &pid, "PEERC", "http://localhost:9/alice");

        // The roster is the full set, sorted by peer-id, trailing slash trimmed.
        let roster = list_origins(&peers, &pid);
        assert_eq!(
            roster,
            vec![
                ("PEERA".to_string(), "https://a.example".to_string()),
                ("PEERB".to_string(), "http://b.example".to_string()),
                ("PEERC".to_string(), "http://localhost:9/alice".to_string()),
            ]
        );
    }

    // ── A moved origin, which used to be permanent ────────────────────────
    //
    // These are native and synchronous only because the Direct arm resolves
    // `get_entity_async` / `put_and_wait` immediately. The behaviour they pin is
    // the one that matters on a real deploy: a domain moving a peer to a new CDN
    // under a stable publisher identity.

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn raw() -> RawWaker {
            fn noop(_: *const ()) {}
            fn clone(_: *const ()) -> RawWaker {
                raw()
            }
            RawWaker::new(std::ptr::null(), &RawWakerVTable::new(clone, noop, noop, noop))
        }
        let waker = unsafe { Waker::from_raw(raw()) };
        let mut cx = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        loop {
            if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn adopt(peers: &Peers, pid: &str, target: &str, origin: &str) -> Adoption {
        block_on(adopt_deployment_origin(peers, pid, target, origin, false, 5_000))
            .expect("the Direct arm always resolves")
    }

    /// **P** — the CDN move. This is the scenario that used to strand every
    /// returning visitor on all six domains, with no client-side recovery and no
    /// signal, presenting exactly like a re-key.
    #[test]
    fn a_deployment_that_moves_an_origin_updates_a_returning_profile() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        assert_eq!(adopt(&peers, &pid, "PUB", "https://old-cdn.example"), Adoption::Seeded);
        assert_eq!(get_origin(&peers, &pid, "PUB").as_deref(), Some("https://old-cdn.example"));

        // Same publisher identity, new host — the case R1 cannot see, because it
        // compares identity and the identity did not change.
        assert_eq!(
            adopt(&peers, &pid, "PUB", "https://new-cdn.example"),
            Adoption::Updated { from: "https://old-cdn.example".into() }
        );
        assert_eq!(get_origin(&peers, &pid, "PUB").as_deref(), Some("https://new-cdn.example"));
    }

    /// **N1** — a document that repeats itself writes nothing. Every boot
    /// re-registers every origin; if that were a write, it would be a durable
    /// write per hosted peer per boot for the life of the profile.
    #[test]
    fn a_repeated_origin_is_unchanged_not_rewritten() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        assert_eq!(adopt(&peers, &pid, "PUB", "https://cdn.example/"), Adoption::Seeded);
        assert_eq!(adopt(&peers, &pid, "PUB", "https://cdn.example"), Adoption::Unchanged);
        // …and the trailing slash is not a difference, or every boot would
        // "move" an origin that never moved.
        assert_eq!(adopt(&peers, &pid, "PUB", "https://cdn.example/"), Adoption::Unchanged);
    }

    /// **The override the old rationale claimed to protect, now actually
    /// protected** — and reported rather than silently obeyed either way.
    #[test]
    fn a_user_marked_origin_is_kept_and_the_divergence_reported() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        set_origin(&peers, &pid, "PUB", "https://mine.example");
        assert_eq!(
            adopt(&peers, &pid, "PUB", "https://theirs.example"),
            Adoption::KeptUserOverride { theirs: "https://mine.example".into() }
        );
        assert_eq!(
            get_origin(&peers, &pid, "PUB").as_deref(),
            Some("https://mine.example"),
            "a deployment document must not overwrite a peer the reader went and got"
        );
    }

    /// ⭐ **`B-133`'s heal**: a `user` row naming the route the document
    /// declares — what a lookup wrote over the deployment's row before
    /// [`set_origin`] stopped doing that — is the deployment's again on the next
    /// boot, so the publisher is back in the Apps estate.
    #[test]
    fn a_user_row_on_the_documents_own_route_is_the_deployments_again() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        set_origin(&peers, &pid, "PUB", "https://cdn.example");
        assert_eq!(origin_source(&peers, &pid, "PUB").as_deref(), Some(SOURCE_USER));
        assert_eq!(adopt(&peers, &pid, "PUB", "https://cdn.example/"), Adoption::Unchanged);
        assert_eq!(origin_source(&peers, &pid, "PUB").as_deref(), Some(SOURCE_DEPLOYMENT));
        assert_eq!(get_origin(&peers, &pid, "PUB").as_deref(), Some("https://cdn.example"));
    }

    /// **The legacy default, stated as a test because it is a decision.** A
    /// record written before the marker existed reads as deployment-written and
    /// is therefore updatable. Treating it as an override would freeze exactly
    /// the strand this change exists to prevent, on every profile that has ever
    /// booted.
    #[test]
    fn an_unmarked_legacy_record_is_treated_as_deployment_written() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // Exactly what the old `origin_entity` wrote: an `origin` key, no source.
        let legacy = entity_ecf::to_ecf(&entity_ecf::cbor_map! {
            "origin" => entity_ecf::text("https://old-cdn.example")
        });
        peers.seed_write(
            &pid,
            origin_path(&pid, "PUB"),
            Entity::new(ORIGIN_TYPE, legacy).unwrap(),
        );
        assert_eq!(origin_source(&peers, &pid, "PUB").as_deref(), Some(SOURCE_DEPLOYMENT));
        assert_eq!(
            adopt(&peers, &pid, "PUB", "https://new-cdn.example"),
            Adoption::Updated { from: "https://old-cdn.example".into() }
        );
    }

    // ---------------------------------------------------------------------
    // The mirror — making the origin writers reach a reader bound to another
    // local peer. See `mirror_origins` for why this cannot be a wider read.
    // ---------------------------------------------------------------------

    fn origin_record(origin: &str, source: &str) -> Entity {
        origin_entity_from(origin, source)
    }

    /// The safety branch, exhaustively, with no store in the way. Every arm of
    /// the mirror and of `adopt_deployment_origin` routes through this one
    /// function, so this is where the decision is pinned.
    #[test]
    fn the_adoption_decision_covers_all_four_outcomes() {
        assert_eq!(adoption_decision(None, "https://a.example"), Adoption::Seeded);

        let same = origin_record("https://a.example", SOURCE_DEPLOYMENT);
        assert_eq!(adoption_decision(Some(&same), "https://a.example"), Adoption::Unchanged);
        assert_eq!(
            adoption_decision(Some(&same), "https://a.example/"),
            Adoption::Unchanged,
            "a trailing slash is not a different origin — otherwise every boot rewrites"
        );

        let moved = origin_record("https://old.example", SOURCE_DEPLOYMENT);
        assert_eq!(
            adoption_decision(Some(&moved), "https://new.example"),
            Adoption::Updated { from: "https://old.example".into() }
        );

        let mine = origin_record("https://mine.example", SOURCE_USER);
        assert_eq!(
            adoption_decision(Some(&mine), "https://theirs.example"),
            Adoption::KeptUserOverride { theirs: "https://mine.example".into() },
            "a user's own Open in Site Browser outranks a copy of the deployment's idea"
        );
    }

    /// The shipped default: every Site Browser today is bound to the system
    /// peer, so the pass must do nothing at all — and say so in its own word
    /// rather than as an all-zero report that reads like a pass that ran and
    /// found nothing.
    #[test]
    fn mirroring_a_peer_onto_itself_is_named_not_needed_and_writes_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        set_origin(&peers, &pid, "PUB", "https://pub.example");

        let r = block_on(mirror_origins(&peers, &pid, &pid, 5_000));
        assert!(r.same_peer);
        assert_eq!(mirror_label(&r), "not-needed");
        assert!(!r.wrote_anything());
        assert_eq!(r.seeded + r.updated + r.unchanged + r.kept_user_override, 0);
    }

    /// AP30 corollary (a): a source we cannot read changes nothing, and says
    /// which of the two silences it is. `source-unheard` must never collapse
    /// into "the source had nothing", because only one of them means the
    /// destination is now knowingly incomplete.
    #[test]
    fn an_unreadable_source_registry_mirrors_nothing_and_says_so() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        let r = block_on(mirror_origins(&peers, "PEER-NOBODY-HOSTS", &pid, 5_000));
        assert!(r.source_unheard, "an unknown peer is not an empty registry");
        assert_eq!(mirror_label(&r), "source-unheard");
        assert!(!r.wrote_anything());
        assert!(
            list_origins(&peers, &pid).is_empty(),
            "a read that could not answer must not be able to write"
        );
    }

    /// A source that genuinely holds nothing is `already-current`, not
    /// `source-unheard` — the other half of the pair above.
    #[test]
    fn an_empty_source_registry_is_not_reported_as_unheard() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let r = block_on(mirror_origins(&peers, &pid, "OTHER", 5_000));
        assert!(!r.source_unheard);
        assert_eq!(mirror_label(&r), "already-current");
    }

    /// `list_origins_async` is the AP41-correct twin of `list_origins` and the
    /// mirror's only source of truth — it must see exactly what the sync one
    /// sees on the arm where both work, and carry the source mark the sync one
    /// throws away.
    #[test]
    fn the_async_listing_agrees_with_the_sync_one_and_carries_the_source_mark() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        set_origin(&peers, &pid, "PEERB", "http://b.example/");
        block_on(adopt_deployment_origin(&peers, &pid, "PEERA", "https://a.example", false, 5_000))
            .expect("seeds");

        let sync: Vec<(String, String)> = list_origins(&peers, &pid);
        let asy = block_on(list_origins_async(&peers, &pid)).expect("lists");

        assert_eq!(
            sync,
            asy.iter().map(|(t, o, _)| (t.clone(), o.clone())).collect::<Vec<_>>(),
            "the two listings must not disagree about the roster"
        );
        let marks: std::collections::BTreeMap<&str, &str> =
            asy.iter().map(|(t, _, s)| (t.as_str(), s.as_str())).collect();
        assert_eq!(marks["PEERB"], SOURCE_USER, "set_origin marks user");
        assert_eq!(marks["PEERA"], SOURCE_DEPLOYMENT, "the boot adopt marks deployment");
    }

    /// An unreadable **destination** skips that target rather than overwriting
    /// it blind — the same rule as the source listing, one level in. Pinned
    /// because the tempting shortcut (treat an errored read as "absent, so
    /// seed") is precisely how a user override gets destroyed by a network
    /// hiccup.
    #[test]
    fn an_unreadable_destination_skips_that_target_rather_than_seeding_over_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        set_origin(&peers, &pid, "PUB", "https://pub.example");

        let r = block_on(mirror_origins(&peers, &pid, "PEER-NOBODY-HOSTS", 5_000));
        assert!(!r.source_unheard, "the source was fine; the destination was not");
        assert_eq!(
            r.seeded + r.updated + r.unchanged + r.kept_user_override,
            0,
            "every target was skipped, none was written blind"
        );
        // **This is the assertion that makes the test falsifiable**, and the
        // three above are not. A destination we cannot read is one we cannot
        // write either, so removing the guard makes the code try to seed, fail
        // the write, and leave every count above at zero — identical. Only a
        // positive record of *why* the target was skipped tells the two apart.
        assert_eq!(
            r.unreadable_targets, 1,
            "the target must be recorded as skipped-because-unreadable, not merely absent"
        );
        assert_eq!(mirror_label(&r), "partial");
    }

    /// Five outcomes, five words, and the **count** asserted so a sixth cannot
    /// quietly reuse one — the `Hydration` / `IndexLoad` gate, third instance.
    #[test]
    fn every_mirror_outcome_has_its_own_word() {
        let all = [
            MirrorReport { same_peer: true, ..Default::default() },
            MirrorReport { source_unheard: true, ..Default::default() },
            MirrorReport { unreadable_targets: 1, ..Default::default() },
            MirrorReport { seeded: 1, ..Default::default() },
            MirrorReport { kept_user_override: 1, ..Default::default() },
            MirrorReport { unchanged: 1, ..Default::default() },
        ];
        let labels: std::collections::BTreeSet<&str> =
            all.iter().map(mirror_label).collect();
        assert_eq!(labels.len(), all.len(), "two mirror outcomes share a label");
        assert_eq!(all.len(), 6, "a new outcome needs its own word and this count");

        // A partial pass that ALSO wrote is still partial — the ordering in
        // `mirror_label` is the claim, so pin it rather than trusting it.
        assert_eq!(
            mirror_label(&MirrorReport { seeded: 2, unreadable_targets: 1, ..Default::default() }),
            "partial",
            "two moved and one unreadable is not `mirrored`"
        );
    }
}

