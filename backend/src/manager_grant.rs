//! Seed the **manager capability** for the system peer (S) on this backend
//! peer (B), authored as a policy entity on B's own tree
//! (`DESIGN-AUTHORIZE-GATE-INCREMENT-3 §3 Step 1`,
//! `DESIGN-SYSTEM-BACKEND-PEER §8.2`).
//!
//! Why B self-authors: B owns its tree, so it can write
//! `/{B}/system/capability/policy/{S}` locally with no grant. This is the
//! **only** pre-authored grant in the locked-down posture — it must exist
//! before `debug_open_grants` is retired (step 7) or S loses its read of B's
//! `system/*` observability paths and its ability to author per-peer grants,
//! i.e. locks itself out. Re-seeded on every backend start (idempotent on the
//! path), so a lost/corrupt grant self-heals — a robustness the connecting
//! side couldn't provide once `debug_open_grants` is off.
//!
//! The grant is a `system/capability/policy-entry` entity; the kernel unions it
//! onto S at connect (`build_authenticate_response_envelope` →
//! `lookup_capability_policy_grants`, `core/peer/src/connection.rs`). The grantee
//! path segment is S's Base58 PeerID — the pre-connect affordance the kernel
//! resolves and self-heals to the identity-hash hex form at handshake
//! (`connection.rs:3099`).
//!
//! NOTE (verified under enforcement at step 7): the exact operation/resource
//! tuples below are the intended manager scope. While `debug_open_grants` is
//! still on, S receives a wildcard grant regardless, so this seed is inert until
//! the flip — its correctness is proven when debug is retired and S connects.

use entity_capability::{GrantEntry, IdScope, PathScope};
#[cfg(test)]
use entity_ecf::Value;
#[cfg(test)]
use entity_entity::Entity;
use entity_sdk::PeerContext;
#[cfg(test)]
use entity_types::TYPE_CAP_POLICY_ENTRY;

use entity_browser_host_settings::access::{self, FullAccess};

/// Where B versions the repositories it holds: the `repo create` verb's default prefix root
/// (`entity_shell::verbs::repo::DEFAULT_PREFIX`), so a repository made on B is under it.
pub const REPOS_ROOT: &str = "src/";

/// ⭐ **The manager reads B's repositories** (`B-374`): what `entity_sdk_repos::serve::read_grants`
/// names for one repository, for every repository B versions under [`REPOS_ROOT`] — the records
/// under `app/repos/`, the files, the history (`system/revision` `fetch` + `fetch-entities`) and a
/// file's bytes (`app/repos` `get-request`). ⚠ The refs live at `system/revision/{hash of the
/// prefix}/…`, which no static scope can name per repository, so `get` covers B's revision refs
/// and signatures as a whole: the manager reads which version each of B's prefixes is at, never
/// what a prefix outside the root holds. A signature is fetched by the path a reader forms from what
/// it holds, never listed: the listing address is excluded (`entity_sdk_files::share::signature_listing`,
/// arch `-20-g`). Not delegable: no `backend_auth` profile confers it.
fn repos_entries(backend_pid: &str) -> Vec<GrantEntry> {
    let scoped = |p: &str| format!("/{backend_pid}/{p}");
    let root = scoped(&format!("{REPOS_ROOT}*"));
    let entry_in = |handler: &str, resources: PathScope, ops: &[&str]| GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![handler.to_string()]),
        resources,
        operations: IdScope::new(ops.iter().map(|o| o.to_string()).collect()),
        peers: None,
        constraints: None,
        allowances: None,
    };
    let entry = |handler: &str, resources: Vec<String>, ops: &[&str]| entry_in(handler, PathScope::new(resources), ops);
    vec![
        entry(
            "system/tree",
            vec![scoped(&format!("{}/*", entity_sdk_repos::records::repos_key())), root.clone()],
            &["get", "list"],
        ),
        entry_in(
            "system/tree",
            PathScope::with_exclude(
                vec![scoped("system/revision/*"), entity_sdk_files::share::signature_pointers(backend_pid)],
                vec![entity_sdk_files::share::signature_listing(backend_pid)],
            ),
            &["get"],
        ),
        entry("system/revision", vec![root.clone()], &["fetch", "fetch-entities"]),
        // REPOS 13f.3 (arch `-15-o` BR-15o-2): the head's bytes and any version's, so a compare reads
        // its older side at its own version.
        entry(
            entity_sdk_repos::serve::PATTERN,
            vec![root],
            &[entity_sdk_repos::serve::GET_REQUEST, entity_sdk_repos::serve::GET_VERSION_REQUEST],
        ),
    ]
}

/// ⭐ **The manager has B keep another peer's repository, and reads what B keeps** (`B-408`, K-6):
/// - `app/keep` `keep`/`drop` on B's repository declarations, and `get` on every declaration, so the
///   window says which repositories B keeps;
/// - ⭐ **`system/tree` `put` where a keep's pass binds, at OTHER peers' addresses on B** (`/*` less
///   `/{B}/*`): their records under `app/repos/`, their refs under `system/revision/`, their signatures.
///   Keep §9.2 (arch `-18-m` A-18m-2): *a keep confers nothing its asker could not do once*, so `keep`
///   checks the asker covers the pass's binds. *Have B hold another's content* is the person's to give,
///   and this is where it is given;
/// - ⛔ **nothing in B's own namespace**, so no `put` on B's origin registry, though B learns where a
///   publisher is served from nothing else: the manager asks by a call (§7b,
///   `the_manager_writes_nothing_in_b_s_own_namespace_and_asks_by_a_call`). How a keeper learns a
///   source's origin is arch's (`-18-c` AR-18c-7);
/// - `system/revision` `fetch`/`fetch-entities` on **every prefix B holds at another peer's address**
///   (`/*` less `/{B}/*`): the history of a repository B keeps, which `build`'s door asks the caller
///   to read. B's own prefixes stay [`repos_entries`]' alone.
fn keep_entries(backend_pid: &str) -> Vec<GrantEntry> {
    let entry = |handler: &str, resources: PathScope, ops: &[&str]| GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![handler.to_string()]),
        resources,
        operations: IdScope::new(ops.iter().map(|o| o.to_string()).collect()),
        peers: None,
        constraints: None,
        allowances: None,
    };
    let at = |p: String| PathScope::new(vec![p]);
    let kept = entity_sdk_keep::record::kind_prefix(backend_pid, entity_sdk_repos::kept::KIND);
    vec![
        entry(entity_sdk_keep::PATTERN, at(format!("{kept}*")), &[entity_sdk_keep::OP_KEEP, entity_sdk_keep::OP_DROP]),
        entry("system/tree", at(format!("{}*", entity_sdk_keep::record::keeps_prefix(backend_pid))), &["get"]),
        entry(
            "system/revision",
            PathScope::with_exclude(vec!["/*".into()], vec![format!("/{backend_pid}/*")]),
            &["fetch", "fetch-entities"],
        ),
        entry(
            "system/tree",
            PathScope::with_exclude(
                vec!["/*/app/repos/*".into(), "/*/system/revision/*".into(), "/*/system/signature/*".into()],
                vec![format!("/{backend_pid}/*")],
            ),
            &["put"],
        ),
    ]
}

/// ⭐ **What B serves beyond its own handlers, and so what the manager is granted for it**: the shell
/// the terminal runs ([`crate::terminal`]), and builds ([`crate::builds`]). Travels together through
/// the seed, full access and its reseed, so no grant is built with one and not the other.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bridges<'a> {
    /// The program the terminal starts, when B serves one.
    pub terminal: Option<&'a str>,
    /// B serves `host/workload`.
    pub builds: bool,
}

/// Build the manager-capability policy entity granting `manager_pid` (S) the
/// scope it needs over `backend_pid` (B): read + subscribe on B's observability
/// paths, and author per-peer grants via the capability handler.
///
/// Grants (four dimensions must all match per grant, `core/capability` §5.4):
/// - **read** — handler `system/tree`, op `get`, over B's session, liveness and
///   capability subtrees (the `prefix/*` glob is subtree-recursive, so
///   `capability/*` covers both `policy/*` and `pending/*`). ⭐ **`status/*` is
///   who is connected NOW**; `session/*` is everyone who ever was, and the
///   desktop's Requests read the second as the first until 11-30 (i).
/// - **subscribe** — handler `system/subscription`, ops `subscribe`/`unsubscribe`
///   over the same subtrees (for the live surface; today's UI reads on refresh,
///   but the manager role owns this scope).
/// - **author** — handler `system/capability`, op `configure`, over
///   `system/capability/policy/*` (the validated grant-authoring API).
/// - **delegable** — handler `host/filesystem`, ops `list`/`read`/`write`/`delete`
///   over B's `host/filesystem/shared/*`. ⭐ **Not scope S uses itself: scope S must
///   HOLD in order to CONFER.** `entity-core-rust` revision 14's **S-15 rule 1**
///   refuses an entry broader than the configurer's presented capability, so the
///   authoring right above is inert without this (`B-33` — every authorize
///   returned `403 scope_exceeds_authority`). Keep it the union of the profiles
///   `src/adapters/desktop/backend_auth.rs::grants` can author; see the entry's own comment for
///   why `Trusted` is excluded.
/// - **ask B to join a folder** — handler `app/folder-sync`, op `join`, over B's
///   member records (B's own body writes them), plus `system/tree` `get` over the
///   same records and over its folder-sync status (`DESIGN-2026-11-27-s` §4): the
///   window asks, B joins and reports back.
/// - **a terminal**, only when B serves one (`terminal`, `B-375`): the program it names, and the
///   reads of its processes ([`crate::terminal::grant_entries`]). Not delegable on purpose — no
///   profile `backend_auth` offers confers it.
/// - **builds**, only when B serves `host/workload` (`builds`, arch `-15-q`): `apply` and `stop` for
///   `container-stack` and `native-stack` (a build's image step, on B's engine), and the reads of what a build leaves ([`crate::builds::grant_entries`]). Not
///   delegable, as the terminal is not.
pub(crate) fn manager_grants(backend_pid: &str, bridges: Bridges<'_>) -> Vec<GrantEntry> {
    let scoped = |p: &str| format!("/{}/{}", backend_pid, p);
    let observe = vec![
        scoped("system/peer/session/*"),
        scoped("system/peer/status/*"),
        scoped("system/capability/*"),
        // B's settings and what runs because of them (`host_settings`, `B-376`).
        crate::host_settings::record_path(backend_pid),
        // Who B gave full access (`entity_browser_host_settings::access`).
        format!("{}*", access::full_access_prefix(backend_pid)),
    ];

    let mut grants = vec![
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/tree".into()]),
            resources: PathScope::new(observe.clone()),
            operations: IdScope::new(vec!["get".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/subscription".into()]),
            resources: PathScope::new(observe),
            operations: IdScope::new(vec!["subscribe".into(), "unsubscribe".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/capability".into()]),
            resources: PathScope::new(vec![scoped("system/capability/policy/*")]),
            operations: IdScope::new(vec!["configure".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        // ⭐ **Change B's settings** (`host_settings`, `B-376`): `set` on the record's path and
        // nothing else. Held so the WebView peer can change them over the connection, as any
        // peer it gives this grant to can (arch `-13-e` §3: administering B is a caller with
        // grants), and so it holds what it would give (S-15).
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![crate::host_settings::PATTERN.into()]),
            resources: PathScope::new(vec![crate::host_settings::record_path(backend_pid)]),
            operations: IdScope::new(vec![crate::host_settings::SET.into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        // ⭐ **Give a peer full access** (`B-380`): B writes that peer the grant this function
        // builds for it, and keeps it current ([`reseed_full_access`]). Held by whoever B gave
        // full access too: *full* means what the manager holds.
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![crate::host_settings::PATTERN.into()]),
            resources: PathScope::new(vec![format!("{}*", access::full_access_prefix(backend_pid))]),
            operations: IdScope::new(vec![access::GIVE_FULL_ACCESS.into(), access::TAKE_FULL_ACCESS.into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
                // ⭐ **DELEGABLE — the scope S hands to devices, which S must therefore
        // HOLD.** Added 2026-10-15 for `B-33`; without it the manager's whole
        // reason to exist fails closed under enforcement.
        //
        // `entity-core-rust` revision 14, **S-15 rule 1**, refuses a
        // `configure` whose entry exceeds the configurer's presented
        // capability, in its own words:
        //
        // > *"a policy entry may not grant more than the configurer's presented
        // > capability. An entry is the ceiling every later mint for that peer
        // > is bounded by, so this one outlives the request that wrote it"*
        //
        // (`code = scope_exceeds_authority`.) The three entries above let S
        // *author* grants but gave it no `host/filesystem` scope at all, while
        // `handle_authorize_peer` authors exactly that — so every authorize
        // returned **403**. The right fix is not to widen `configure`: it is to
        // make the manager's presented scope **cover what it confers**, which is
        // what the rule is asking for and the only shape that keeps the entry a
        // real ceiling.
        //
        // **This is the UNION of the two profiles the UI offers** —
        // `GrantProfile::FileTransfer` (`list`+`read`) and `FileTransferRw`
        // (+`write`+`delete`), both over `host/filesystem` on B's `shared` subtree
        // (`src/adapters/desktop/backend_auth.rs::grants`). It is deliberately **not** wider:
        // the same subtree, the same handler, and `peers` absent.
        //
        // ⚠ **`GrantProfile::Trusted` is NOT covered, on purpose.** It confers
        // handlers `*` / resources `/*/*` / ops `*` / peers `*`, so under S-15
        // rule 1 a manager could only author it by holding the whole space —
        // i.e. by being `debug_open_grants` itself. No surface offers it (the
        // picker in `dom/system_overview.rs` lists the two profiles above and
        // nothing else; `Trusted` is reachable only via `from_token("trusted")`,
        // which nothing calls), and §2.2 already describes it as build-gated out
        // of production. ⇒ under enforcement a `trusted` authorize now refuses
        // with `scope_exceeds_authority`, **which is the rule working**, not a
        // regression to fix by widening this entry.
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![entity_peer::local_files::HANDLER_PATTERN.into()]),
            // ⭐ DERIVED from the mount, not restated (`B-89`). This is the
            // grant that AUTHORIZES the read, so a mount that moved without it
            // leaves the backend serving a subtree nobody is granted — and the
            // literal was spelled out here, in a different module, which is the
            // shape that lets one move and the other not. Same crate as
            // `lib.rs`, so this needs no gate between them: the compiler is the
            // gate. (The browser's own copy is a different crate and genuinely
            // cannot import it — that pair is what
            // `tools/share-prefix-check.py` is for.)
            // ⛔ HOST-FILESYSTEM §7.1 + core §5.4: the root and what is under it, both named —
            // `r/*` does not cover `r`, and a wildcard reaches no root.
            resources: PathScope::new(vec![
                scoped(crate::SHARE_PREFIX.trim_end_matches('/')),
                scoped(&format!("{}*", crate::SHARE_PREFIX)),
            ]),
            operations: IdScope::new(vec![
                "list".into(),
                "read".into(),
                "write".into(),
                "delete".into(),
            ]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        // ⭐ **ASK B TO JOIN A FOLDER: a call, and B writes its own records**
        // (`DESIGN-2026-11-27-s` §4, `entity_sdk_files::join_handler`; it
        // replaces S4.3's `system/tree` `put` here). `join` names B's member
        // records and nothing beside them, so the window can ask for a pairing
        // and cannot write anything in B's tree itself. `get` on the same
        // records and on the status B writes after each sync is the read-back.
        // Whose folder B may then pull is still the other member's grant to B:
        // this confers no reach into anyone else's tree.
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![entity_sdk_files::join_handler::PATTERN.into()]),
            resources: PathScope::new(vec![format!(
                "{}*",
                entity_sdk_convention::app_paths::folder_members_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, backend_pid)
            )]),
            operations: IdScope::new(vec![entity_sdk_files::join_handler::JOIN.into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/tree".into()]),
            resources: PathScope::new(vec![format!(
                "{}*",
                entity_sdk_convention::app_paths::folder_members_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, backend_pid)
            )]),
            operations: IdScope::new(vec!["get".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/tree".into()]),
            resources: PathScope::new(vec![format!(
                "{}*",
                entity_sdk_convention::app_paths::folder_sync_status_prefix(entity_sdk_convention::app_paths::CONVENTION_NS, backend_pid)
            )]),
            operations: IdScope::new(vec!["get".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
    ];

    grants.extend(repos_entries(backend_pid));
    grants.extend(keep_entries(backend_pid));
    if let Some(program) = bridges.terminal {
        grants.extend(crate::terminal::grant_entries(backend_pid, program));
    }
    if bridges.builds {
        grants.extend(crate::builds::grant_entries(backend_pid));
    }
    grants
}

/// The manager grant as the policy entity [`crate::policy`] writes, for the tests that decode it the
/// way the kernel does.
#[cfg(test)]
fn build_manager_grant_entity(backend_pid: &str, manager_pid: &str, bridges: Bridges<'_>) -> Result<Entity, String> {
    crate::policy::entry_entity(manager_pid, &manager_grants(backend_pid, bridges))
}

/// Author the manager grant onto B's tree at
/// `/{backend_pid}/system/capability/policy/{manager_pid}`. Fire-and-forget:
/// a failure is logged, not fatal (the backend still runs; observability just
/// won't work once debug grants are retired). No-op when `manager_pid` is empty
/// (no designated manager — e.g. a headless spawn with no frontend).
///
/// ⭐ **The write is L0 and stays L0** (`B-124` / E1b, when B moved from
/// `PeerBuilder` onto the SDK): `ctx.store().put_async` is the SAME road
/// `shared.tree.put_async` was — *"no dispatch and no capability check, like
/// every method on this handle"* — so the posture this function is responsible
/// for did not change when its argument did. ⛔ It must not become `ctx.put`:
/// that dispatches `system/tree:put`, and a peer authoring the policy entity
/// that decides who may read it is the one write that may not depend on a
/// capability check passing first. Visible-boundary rule: the `store()` here is
/// a deliberate security opt-out, and this is the place for one.
/// `bridges`: what B serves beyond its own handlers ([`Bridges`]).
pub async fn seed_manager_grant(ctx: &PeerContext, backend_pid: &str, manager_pid: &str, bridges: Bridges<'_>) {
    if manager_pid.is_empty() {
        log::warn!("no manager peer designated for backend {}; skipping manager-grant seed", short(backend_pid));
        return;
    }
    // ⛔ **Under the HEX key, never the Base58 id** (11-30 (j)). The handshake
    // looks the hex key up first and MOVES a Base58 entry there (V7 §3.6 v7.65,
    // `lookup_capability_policy`), so a Base58 seed takes effect once — at the
    // manager's first connection — and every later re-seed lands where the
    // lookup never reaches. The operator's B held a pre-`B-33` grant under hex
    // for weeks while every start logged *seeded*. Gate:
    // `a_re_seed_replaces_the_grant_a_first_connection_canonicalized`.
    let key = match identity_hex(manager_pid) {
        Some(hex) => hex,
        None => {
            log::warn!(
                "manager id {} has no recoverable identity hex; seeding under the Base58 id, which a re-seed cannot replace",
                short(manager_pid)
            );
            manager_pid.to_string()
        }
    };
    // Through the one road (`crate::policy`): written, what it withdrew revoked, the doorbell rung.
    match crate::policy::write(ctx, backend_pid, &key, &manager_grants(backend_pid, bridges)).await {
        Ok(_hash) => log::info!(
            "seeded manager grant for {} on backend {}",
            short(manager_pid),
            short(backend_pid)
        ),
        Err(e) => {
            log::warn!("{e}");
            return;
        }
    }
    // A Base58 entry left by an earlier build is never read while the hex one
    // exists; removing it keeps one entry per manager in the policy listing.
    if key != manager_pid && ctx.store().has(&crate::policy::entry_path(backend_pid, manager_pid)) {
        if let Err(e) = crate::policy::remove(ctx, backend_pid, manager_pid).await {
            log::warn!("could not remove the superseded manager grant under {}: {e}", short(manager_pid));
        }
    }
    reseed_full_access(ctx, backend_pid, bridges).await;
}

/// ⭐ **Give `peer` full access on this B** (`app/host-settings:give-full-access`, `B-380`): its
/// policy entry is the manager grant built for it, and a marker says B wrote it, with the entry's
/// hash. ⭐ **L0, like the manager's seed**: B states who may do what on its own tree. The kernel
/// checked the caller holds `give-full-access`, which only the manager grant confers, and that grant
/// is what is written, so nobody gains more than the caller holds (the bound S-15 rule 1 keeps on
/// `configure`).
pub async fn give_full_access(ctx: &PeerContext, backend_pid: &str, peer: &str, bridges: Bridges<'_>) -> Result<(), String> {
    let entry = crate::policy::write(ctx, backend_pid, &access::policy_key(peer), &manager_grants(backend_pid, bridges))
        .await
        .map_err(|e| format!("full access not written: {e}"))?;
    let marker = FullAccess { peer: peer.to_string(), entry: Some(entry.to_hex()) }.to_entity()?;
    ctx.store()
        .put_async(&access::full_access_path(backend_pid, peer), marker)
        .await
        .map(|_| ())
        .map_err(|e| format!("full access written, its marker not: {e}"))
}

/// ⭐ **Take full access back from `peer`** (`app/host-settings:take-full-access`): the entry B wrote
/// is removed through [`crate::policy::remove`] — so every token it gave is revoked and the doorbell
/// rings — and then the marker. An entry something else wrote since (a share) is left alone; only the
/// marker goes. `true` when an entry of B's was removed. A crash between the two leaves a marker
/// naming no entry, which the next start's re-seed drops.
pub async fn take_full_access(ctx: &PeerContext, backend_pid: &str, peer: &str) -> Result<bool, String> {
    let marker_at = access::full_access_path(backend_pid, peer);
    let Some(marker) = ctx.store().get(&marker_at) else {
        return Ok(false);
    };
    let given = FullAccess::from_entity(&marker)?;
    let key = access::policy_key(peer);
    let now = ctx.store().bound_hash(&crate::policy::entry_path(backend_pid, &key)).map(|h| h.to_hex());
    let ours = now.is_some() && now == given.entry;
    if ours {
        crate::policy::remove(ctx, backend_pid, &key).await?;
    }
    ctx.store()
        .remove_async(&marker_at)
        .await
        .map_err(|e| format!("full access taken back, its marker not removed: {e}"))?;
    log::info!("took full access back from {} on backend {}", short(peer), short(backend_pid));
    Ok(ours)
}

/// ⭐ **Full access stays what the manager holds**: every marked peer's entry is rebuilt with the
/// manager grant of this start. ⛔ The copy this replaced went stale the first time the manager
/// grant widened (`QUESTIONS-2026-12-15-d` T-1). An entry that is no longer the one B wrote (a
/// folder shared with that peer rewrote it, or it was removed) is left alone and its marker dropped:
/// full access was replaced, and restoring it would undo a later act.
async fn reseed_full_access(ctx: &PeerContext, backend_pid: &str, bridges: Bridges<'_>) {
    for (at, marker) in ctx.store().list_entities(&access::full_access_prefix(backend_pid)) {
        let Ok(m) = FullAccess::from_entity(&marker) else {
            log::warn!("an unreadable full-access marker at {at}; left as it is");
            continue;
        };
        let now = ctx.store().bound_hash(&access::policy_path(backend_pid, &m.peer)).map(|h| h.to_hex());
        if now.is_none() || now != m.entry {
            log::info!("full access for {} was replaced since it was given; not restored", short(&m.peer));
            if let Err(e) = ctx.store().remove_async(&at).await {
                log::warn!("could not drop the full-access marker at {at}: {e}");
            }
            continue;
        }
        match give_full_access(ctx, backend_pid, &m.peer, bridges).await {
            Ok(()) => log::info!("re-seeded full access for {} on backend {}", short(&m.peer), short(backend_pid)),
            Err(e) => log::warn!("full access for {} not re-seeded: {e}", short(&m.peer)),
        }
    }
}

/// The kernel's policy key for a peer: `hex(peer_identity_hash(public key))`,
/// recovered from a canonical Ed25519 Base58 id (the app's
/// `peer_auth::identity_hash_hex`; this crate cannot depend on the app).
fn identity_hex(peer_id_base58: &str) -> Option<String> {
    let decoded = entity_crypto::PeerId::from(peer_id_base58).decode().ok()?;
    if decoded.hash_type != entity_crypto::HASH_TYPE_IDENTITY {
        return None;
    }
    let public_key: [u8; 32] = decoded.digest.try_into().ok()?;
    Some(entity_crypto::peer_identity_hash(&public_key).ok()?.to_hex())
}

fn short(pid: &str) -> &str {
    &pid[..12.min(pid.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    // Decode the built entity back the way the kernel does
    // (`decode_policy_grants_at`): read the `grants` array, decode each element
    // via the capability crate's own decoder. This asserts our authored shape
    // is exactly what the connect-time union will accept.
    fn decode_grants(entity: &Entity) -> Vec<GrantEntry> {
        let val: ciborium::Value =
            ciborium::de::from_reader(entity.data.as_slice()).expect("entity body is CBOR");
        let map = val.as_map().expect("body is a map");
        let grants = map
            .iter()
            .find(|(k, _)| k.as_text() == Some("grants"))
            .map(|(_, v)| v)
            .expect("grants key present");
        grants
            .as_array()
            .expect("grants is an array")
            .iter()
            .map(|e| entity_capability::decode_grant_entry(e).expect("grant decodes"))
            .collect()
    }

    #[test]
    fn entity_has_policy_type() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        assert_eq!(e.entity_type, TYPE_CAP_POLICY_ENTRY);
    }

    #[test]
    fn peer_pattern_is_the_manager_id() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let val: ciborium::Value = ciborium::de::from_reader(e.data.as_slice()).unwrap();
        let map = val.as_map().unwrap();
        let pat = map
            .iter()
            .find(|(k, _)| k.as_text() == Some("peer_pattern"))
            .and_then(|(_, v)| v.as_text())
            .unwrap();
        assert_eq!(pat, "SPID", "grantee key must be the manager (S) peer id");
    }

    #[test]
    fn grants_round_trip_through_kernel_decoder() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        assert_eq!(
            grants.len(),
            17,
            "read, subscribe, author, B's settings, full access, delegable, ask-to-join, members read-back, \
             join status, the four repository reads, and the four of keeping (`B-408`)"
        );
    }

    /// ⭐ `B-408`: the manager asks B to keep a repository by a call, reads which B keeps, and reads the
    /// history of what B keeps at another peer's address, never B's own beyond `repos_entries`.
    #[test]
    fn the_manager_asks_b_to_keep_by_a_call_and_reads_only_what_b_keeps() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        let of = |h: &str| grants.iter().filter(|g| g.handlers.include.contains(&h.to_string())).collect::<Vec<_>>();
        let keep = of(entity_sdk_keep::PATTERN);
        assert_eq!(keep.len(), 1);
        assert_eq!(keep[0].resources.include, vec!["/BPID/keeps/repository/*".to_string()]);
        assert_eq!(keep[0].operations.include, vec!["keep".to_string(), "drop".to_string()]);
        let history: Vec<_> = of("system/revision")
            .into_iter()
            .filter(|g| g.resources.include == vec!["/*".to_string()])
            .collect();
        assert_eq!(history.len(), 1, "one read of the history B holds at other peers' addresses");
        assert_eq!(history[0].resources.exclude, vec!["/BPID/*".to_string()], "never B's own");
    }

    /// `B-374`: the manager reads B's repositories under [`REPOS_ROOT`], and only there: the files,
    /// the history and the bytes name the root, and nothing it reads is delegable.
    #[test]
    fn the_repository_reads_name_the_root_and_nothing_beside_it() {
        let grants = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap());
        let root = format!("/BPID/{REPOS_ROOT}*");
        for handler in ["system/revision", entity_sdk_repos::serve::PATTERN] {
            let g = grants
                .iter()
                .find(|g| g.handlers.include.contains(&handler.to_string()))
                .unwrap_or_else(|| panic!("no {handler} entry"));
            assert_eq!(g.resources.include, vec![root.clone()], "{handler}");
        }
        let bytes = grants
            .iter()
            .find(|g| g.handlers.include.contains(&entity_sdk_repos::serve::PATTERN.to_string()))
            .expect("the bytes");
        for op in [entity_sdk_repos::serve::GET_REQUEST, entity_sdk_repos::serve::GET_VERSION_REQUEST] {
            assert!(bytes.operations.include.contains(&op.to_string()), "13f.3: {op}");
        }
    }

    /// BR-15q-1: no build is granted unless B serves `host/workload`; when it does, ONE entry starts and
    /// stops `container-stack` and `native-stack` jobs (WL-1: the kinds on the entry that authorizes), and the reads are
    /// what a build leaves and the bundles held as inputs (§4.2 row 1), never anything wider.
    #[test]
    fn builds_are_granted_only_when_served_and_name_their_kinds() {
        let off = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap());
        let workload = entity_sdk_workload::PATTERN.to_string();
        assert!(!off.iter().any(|g| g.handlers.include.contains(&workload)), "a B serving no builds grants none");
        let on = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges { terminal: None, builds: true }).unwrap());
        assert_eq!(on.len(), off.len() + 7, "apply and stop, the reads, the subscription, the bytes, and `build` with its record's two reads");
        let apply: Vec<_> = on.iter().filter(|g| g.handlers.include.contains(&workload)).collect();
        assert_eq!(apply.len(), 1);
        assert_eq!(apply[0].resources.include, vec!["/BPID/host/workload/*".to_string()]);
        let kinds = apply[0].allowances.as_ref().and_then(|a| a.get("payload_kinds")).cloned();
        assert_eq!(
            kinds,
            Some(Value::Array(vec![Value::Text("container-stack".into()), Value::Text("native-stack".into())])),
            "a container step, and a build's image step on B's own engine (RUNNER §3, BUILD-FILE D3e)"
        );
        let reach = apply[0].allowances.as_ref().and_then(|a| a.get("reach")).cloned();
        assert_eq!(
            reach,
            Some(Value::Map(vec![(Value::Text("connect".into()), Value::Text("any".into()))])),
            "a build step that asks is given the network (WORKLOAD §20)"
        );
        let reads = on.iter().find(|g| g.resources.include.contains(&"/BPID/app/builds/*".to_string())).expect("the reads");
        assert_eq!(reads.handlers.include, vec!["system/tree".to_string()]);
        assert_eq!(reads.operations.include, vec!["get".to_string()]);
        assert!(reads.resources.include.contains(&"/BPID/app/file-bundle/held/*".to_string()));
        // B-381: a run's log and output files, through the kept runs alone — no content namespace.
        let bytes = on
            .iter()
            .find(|g| g.handlers.include.contains(&entity_sdk_builds_handler::PATTERN.to_string()))
            .expect("the bytes, through the run");
        assert_eq!(bytes.resources.include, vec!["/BPID/app/builds/*".to_string()], "every kept run, in any repository's group (BUILD-FILE §15.1)");
        assert_eq!(bytes.operations.include, vec![entity_sdk_builds_handler::GET_REQUEST.to_string()]);
        // AUDIT-2026-12-17-h §3: `build` over the records it writes, and nothing else. What the steps
        // need is the apply entry above, read by B at the door.
        let build = on
            .iter()
            .find(|g| g.operations.include.contains(&entity_sdk_builds_handler::OP_BUILD.to_string()))
            .expect("build");
        assert_eq!(build.handlers.include, vec![entity_sdk_builds_handler::PATTERN.to_string()]);
        assert_eq!(build.resources.include, vec![format!("/BPID/{}*", entity_sdk_builds_handler::BUILDS)]);
        assert!(build.allowances.is_none(), "the grant that admits `build` carries no allowances");
    }

    /// `B-375`: no terminal is granted unless B serves one; when it does, ONE `host/process` entry
    /// names the shell literally and allows a terminal (§4.1, 13.3: allowances on another entry do
    /// not combine), and the manager reads its processes' records and output.
    #[test]
    fn a_terminal_is_granted_only_when_served_and_names_its_one_program() {
        let off = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap());
        assert!(
            !off.iter().any(|g| g.handlers.include.contains(&entity_sdk_process::PATTERN.to_string())),
            "a B serving no terminal grants none"
        );
        let on = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges { terminal: Some("/bin/bash"), builds: false }).unwrap());
        assert_eq!(on.len(), off.len() + 3, "spawn and the rest, the reads, the subscription");
        let proc: Vec<_> =
            on.iter().filter(|g| g.handlers.include.contains(&entity_sdk_process::PATTERN.to_string())).collect();
        assert_eq!(proc.len(), 1, "one entry carries the program and the terminal together");
        assert_eq!(proc[0].resources.include, vec!["/BPID/host/process/*".to_string()]);
        assert!(!proc[0].operations.include.contains(&"run".to_string()), "a pane runs nothing to completion");
        let allowances = proc[0].allowances.as_ref().expect("allowances survive the policy encoding");
        assert_eq!(
            allowances.get("programs"),
            Some(&ciborium::Value::Array(vec![ciborium::Value::Text("/bin/bash".into())]))
        );
        assert_eq!(allowances.get("terminal"), Some(&ciborium::Value::Bool(true)));
        assert!(on.iter().any(|g| g.handlers.include.contains(&"system/subscription".to_string())
            && g.resources.include.contains(&"/BPID/host/process/*".to_string())));
    }

    /// `B-376`: the manager changes B's settings by a call, `set` on exactly B's settings record,
    /// and reads that record with the rest of what it observes.
    #[test]
    fn the_manager_changes_b_s_settings_by_a_call_on_the_record_alone() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        let record = crate::host_settings::record_path("BPID");
        let sets: Vec<_> = grants
            .iter()
            .filter(|g| g.handlers.include.contains(&crate::host_settings::PATTERN.to_string()))
            .filter(|g| g.operations.include.contains(&crate::host_settings::SET.to_string()))
            .collect();
        assert_eq!(sets.len(), 1, "one entry carries the settings call");
        assert_eq!(sets[0].operations.include, vec![crate::host_settings::SET.to_string()]);
        assert_eq!(sets[0].resources.include, vec![record.clone()]);
        assert!(
            grants.iter().any(|g| g.handlers.include.contains(&"system/tree".to_string())
                && g.operations.include.contains(&"get".to_string())
                && g.resources.include.contains(&record)),
            "the manager cannot read the record it changes"
        );
    }

    /// `B-380`: the manager gives full access by a call on B's markers alone, and the entry is its own.
    #[test]
    fn full_access_is_a_call_on_the_markers_alone() {
        let grants = decode_grants(&build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap());
        let give: Vec<_> = grants
            .iter()
            .filter(|g| g.operations.include.contains(&access::GIVE_FULL_ACCESS.to_string()))
            .collect();
        assert_eq!(give.len(), 1);
        assert_eq!(give[0].handlers.include, vec![crate::host_settings::PATTERN.to_string()]);
        assert_eq!(give[0].resources.include, vec![format!("{}*", access::full_access_prefix("BPID"))]);
    }

    /// §7b: the manager holds NO `system/tree` write in B's own namespace. It
    /// asks B to join a folder by calling `app/folder-sync:join`, scoped to B's
    /// member records, and B's own body writes them. Its one `put` is at other
    /// peers' addresses, where a keep's pass binds (keep §9.2, `B-408`).
    #[test]
    fn the_manager_writes_nothing_in_b_s_own_namespace_and_asks_by_a_call() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        let tree_puts: Vec<_> = grants
            .iter()
            .filter(|g| g.handlers.include.contains(&"system/tree".to_string()) && g.operations.include.contains(&"put".to_string()))
            .collect();
        assert_eq!(tree_puts.len(), 1, "one put, a keep's");
        assert!(tree_puts[0].resources.include.iter().all(|p| p.starts_with("/*/")), "only at other peers' addresses");
        assert_eq!(tree_puts[0].resources.exclude, vec!["/BPID/*".to_string()], "never B's own");
        let joins: Vec<_> = grants
            .iter()
            .filter(|g| g.handlers.include.contains(&entity_sdk_files::join_handler::PATTERN.to_string()))
            .collect();
        assert_eq!(joins.len(), 1, "one entry carries the join call");
        assert_eq!(joins[0].operations.include, vec![entity_sdk_files::join_handler::JOIN.to_string()]);
        assert_eq!(joins[0].resources.include, vec!["/BPID/app/entity-browser/folder-members/*".to_string()]);
    }

    /// ⭐ **S-15 rule 1, as a native test: the manager must HOLD everything it
    /// can CONFER.** `B-33` — the seed carried the right to author grants and
    /// none of the scope it authors, so `configure` returned
    /// `403 scope_exceeds_authority` and the manager role was inert under
    /// enforcement.
    ///
    /// ⚠ **This is HALF of a two-sided census, and it has to be.** The profile
    /// definitions live in `src/adapters/desktop/backend_auth.rs::GrantProfile::grants`, in the
    /// **other crate** — `entity-browser-rust` has no `[lib]` target and
    /// `entity-browser-tauri` does not depend on it, so this test cannot read
    /// them and must restate the tuples. The other half is
    /// `the_offered_profiles_confer_nothing_the_manager_does_not_hold` in
    /// `src/adapters/desktop/backend_auth.rs`, which reds if a profile grows past this list.
    /// **Change a profile and both sides must move**; each test names the other.
    #[test]
    fn the_manager_holds_every_scope_the_authorize_profiles_confer() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let held = decode_grants(&e);

        // The union of `GrantProfile::FileTransfer` and `FileTransferRw` — the
        // two tokens `dom/system_overview.rs`'s picker offers. `Trusted` is
        // excluded by design (see the delegable entry's comment).
        let required_handler = "host/filesystem";
        for (op, required_resource) in ["list", "read", "write", "delete"]
            .into_iter()
            .flat_map(|op| ["/BPID/host/filesystem/shared", "/BPID/host/filesystem/shared/*"].map(|r| (op, r)))
        {
            assert!(
                held.iter().any(|g| {
                    g.handlers.include.contains(&required_handler.to_string())
                        && g.operations.include.contains(&op.to_string())
                        && g.resources.include.contains(&required_resource.to_string())
                }),
                "the authorize profiles confer ({required_handler}, {op}, \
                 {required_resource}) and the manager seed does not hold it — S-15 rule 1 \
                 refuses such an authorize with `scope_exceeds_authority` (B-33). Add it to \
                 the delegable entry in `build_manager_grant_entity`."
            );
        }
    }

    #[test]
    fn read_grant_covers_session_and_capability_subtrees() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        let read = grants
            .iter()
            .find(|g| g.handlers.include.contains(&"system/tree".to_string()))
            .expect("a system/tree read grant");
        assert!(read.operations.include.contains(&"get".to_string()));
        assert!(read
            .resources
            .include
            .contains(&"/BPID/system/peer/session/*".to_string()));
        assert!(read
            .resources
            .include
            .contains(&"/BPID/system/capability/*".to_string()));
    }

    #[test]
    fn author_grant_targets_policy_prefix_via_configure() {
        let e = build_manager_grant_entity("BPID", "SPID", Bridges::default()).unwrap();
        let grants = decode_grants(&e);
        let author = grants
            .iter()
            .find(|g| g.handlers.include.contains(&"system/capability".to_string()))
            .expect("a system/capability author grant");
        assert!(author.operations.include.contains(&"configure".to_string()));
        assert!(author
            .resources
            .include
            .contains(&"/BPID/system/capability/policy/*".to_string()));
    }
}
