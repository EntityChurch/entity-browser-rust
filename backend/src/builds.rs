//! ⭐ **Builds on this host — `host/workload`, served only when the person names a runner**
//! (arch `-15-q` BR-15q-1; WORKLOAD §4.1, the runner draft §22; core-rust `entity-sdk-workload`).
//!
//! The supervisor, its podman driver and its records are core-rust's (G10). This module only decides
//! **whether B serves it, on what, and to whom**, as `terminal` does for `host/process`:
//!
//! - **Off by default.** On when B's `config.toml` names a runner, `workload_runner =
//!   "<repository>@sha256:<digest>"`: the image podman holds locally (`--pull=never`) that the no-op
//!   probe runs on (RUNNER 15.2, R-11e-2). Until that probe passes every `apply` is refused, and the
//!   log says so at start rather than the first caller finding out. Read at start, like the terminal.
//! - **To the manager only**, as entries in its one policy entry ([`grant_entries`]): `apply` and
//!   `stop` for `container-stack` over B's instances, and the reads of what a build leaves — the run
//!   records under `host/workload/`, the kept runs and build records under `app/builds/`, and the
//!   bundles B holds as inputs (§4.2's row 1: a caller binds only a bundle it could already `get`).
//! - ⭐ **A build's bytes, through its run** (`B-381`): `app/builds` is served beside
//!   `host/workload` (`entity_sdk_builds_handler`), so a run's log and its outputs' files reach
//!   whoever may read the run, and nothing B holds for itself or was handed does. The tree carries
//!   the permission; nothing in `system/content` is granted.
//! - ⭐ **An input is a bundle B HOLDS** (`app/file-bundle/held/`, FILE-BUNDLE §2.3), and a
//!   repository version is bound under its own prefix, never held. So B holds the head of each
//!   repository it versions from a directory ([`hold_version`], `repos_at_start`), as its own act:
//!   the manager holds no tree write on B (`manager_grant` §7b), so *the caller's own write* of
//!   arch's ladder is not a road here.
//!
//! - ⭐ **A build is started with one `build` on `app/builds`, and B walks it** (`AUDIT-2026-12-17-h`
//!   §3): B checks the caller's own grant at the door — these `apply` entries for each step's kind
//!   and reach, and the repository reads — answers `202` with a record at `app/builds/started/`, and
//!   applies the steps as its own act. The manager's entries for it are
//!   `entity_sdk_builds_handler::build_grants`.
//!
//! ⚠ **Which machine it acts on** (`memory/containers-and-the-host`): under `make tauri-run` B runs
//! inside the build image, which has no podman, so the probe fails and B serves and refuses;
//! `make host-run` runs B on the host, whose podman it uses.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use entity_capability::{GrantEntry, IdScope, PathScope};
use entity_ecf::Value;
use entity_hash::Hash;
use entity_sdk::register_handler::RegisteredHandler;
use entity_sdk::PeerContext;
use entity_sdk_workload::records::Resources;
use entity_sdk_workload::{Driver, Supervisor};

/// What a running B holds while it serves `host/workload`. **Hold it for the peer's lifetime**:
/// dropping the registration unregisters the handler.
pub struct Served {
    _registered: RegisteredHandler,
    /// `app/builds`: what a kept run printed and made, served through the run.
    _bytes: RegisteredHandler,
    pub supervisor: Arc<Supervisor>,
    /// The runner the probe runs on, as the person named it.
    pub runner: String,
    /// What one run may hold here, and the longest it may run (RUNNER 15.1/15.2): the driver's.
    ceilings: Resources,
    time_ms: Option<u64>,
}

/// Install the supervisor on B over rootless podman, the runner `reference` names, and probe it in
/// the background. Refused when the reference is not `<repository>@sha256:<64 hex>`.
pub async fn install(ctx: &Arc<PeerContext>, reference: &str, scratch: PathBuf) -> Result<Served, String> {
    let driver = entity_sdk_workload::podman::PodmanDriver::from_reference(reference)
        .map_err(|e| format!("workload_runner: {e}"))?;
    let (ceilings, time_ms) = (driver.ceilings().clone(), driver.time_ms());
    install_with(ctx, Arc::new(driver), reference, scratch, ceilings, time_ms).await
}

/// [`install`] over any driver.
async fn install_with(
    ctx: &Arc<PeerContext>,
    driver: Arc<dyn Driver>,
    runner: &str,
    scratch: PathBuf,
    ceilings: Resources,
    time_ms: Option<u64>,
) -> Result<Served, String> {
    std::fs::create_dir_all(&scratch).map_err(|e| format!("builds: {}: {e}", scratch.display()))?;
    let supervisor = Supervisor::new(ctx, driver.clone(), scratch);
    let registered = entity_sdk_workload::install_on(ctx, supervisor.clone()).await?;
    let bytes = entity_sdk_builds_handler::install_on(ctx, ctx.peer_id()).await.map_err(|e| e.to_string())?;
    log::info!("builds: host/workload served on {runner}; probing it");
    Ok(Served { _registered: registered, _bytes: bytes, supervisor, runner: runner.to_string(), ceilings, time_ms })
}

/// [`probe`] on a task of its own: B serves meanwhile, and the outcome is logged.
pub fn spawn_probe(served: &Served) {
    let (supervisor, ceilings, time_ms, runner) =
        (served.supervisor.clone(), served.ceilings.clone(), served.time_ms, served.runner.clone());
    tokio::spawn(async move {
        match supervisor.probe(ceilings, time_ms).await {
            Ok(_) => log::info!("builds: the runner {runner} passed its probe; builds are admitted"),
            Err(e) => log::warn!("builds: the runner {runner} failed its probe, and every apply is refused until it passes: {e}"),
        }
    });
}

/// R-11e-2: the no-op run that must pass before any `apply` is admitted. Awaited by the caller that
/// wants to know (a test, or B's start task), never on the path that opens the listener.
pub async fn probe(served: &Served) -> Result<(), String> {
    match served.supervisor.probe(served.ceilings.clone(), served.time_ms).await {
        Ok(_) => {
            log::info!("builds: the runner {} passed its probe; builds are admitted", served.runner);
            Ok(())
        }
        Err(e) => {
            log::warn!("builds: the runner {} failed its probe, and every apply is refused until it passes: {e}", served.runner);
            Err(e)
        }
    }
}

/// **The manager's entries for builds.** One per handler (K-24: a handshake mint drops an entry no
/// single advertised entry covers): `apply` and `stop` naming `container-stack`, with
/// `allowances.reach` so a step that asks for the network is given it; `get` over what a
/// build leaves and the bundles held as inputs; `subscribe` over the run records, so a window
/// watches a run rather than polling it; `get-request` on `app/builds` over the kept runs, for
/// their logs and output files; and `build`, with the reads of the records it writes.
pub fn grant_entries(backend_pid: &str) -> Vec<GrantEntry> {
    let at = |p: &str| format!("/{backend_pid}/{p}");
    let instances = at(&format!("{}/*", entity_sdk_workload::PATTERN));
    let mut allowances = BTreeMap::new();
    allowances.insert(
        "payload_kinds".to_string(),
        Value::Array(vec![Value::Text(entity_sdk_workload::records::KIND_CONTAINER_STACK.to_string())]),
    );
    // A build step that says `network = true` is given the network (B-381; WORKLOAD Am. 12 §20:
    // `allowances.reach` is APPLICATION §7's map, and the runner serves `connect: "any"`).
    allowances.insert(
        "reach".to_string(),
        Value::Map(vec![(Value::Text("connect".to_string()), Value::Text("any".to_string()))]),
    );
    let entry = |handler: &str, resources: Vec<String>, ops: &[&str], allowances| GrantEntry {
        readable: true,
        handlers: PathScope::new(vec![handler.to_string()]),
        resources: PathScope::new(resources),
        operations: IdScope::new(ops.iter().map(|o| o.to_string()).collect()),
        peers: None,
        constraints: None,
        allowances,
    };
    vec![
        entry(
            entity_sdk_workload::PATTERN,
            vec![instances.clone()],
            &[entity_sdk_workload::OP_APPLY, entity_sdk_workload::OP_STOP],
            Some(allowances),
        ),
        entry(
            "system/tree",
            vec![instances.clone(), at("app/builds/*"), at("app/file-bundle/held/*")],
            &["get"],
            None,
        ),
        entry("system/subscription", vec![instances], &["subscribe", "unsubscribe"], None),
        entity_sdk_builds_handler::read_grant(backend_pid),
    ]
    .into_iter()
    .chain(entity_sdk_builds_handler::build_grants(backend_pid))
    .collect()
}

/// ⭐ **Hold `version`'s files as a bundle on this peer** (FILE-BUNDLE §2.3), so a build may name it
/// as an input: read the version back from B's own store, then `hold` it under its name, which the
/// read recomputes and never takes on trust. Idempotent. Answers the bundle name.
pub async fn hold_version(ctx: &Arc<PeerContext>, version: &Hash) -> Result<Hash, String> {
    let dispatch = entity_sdk_dispatch::dispatch_handle::DispatchHandle::Direct(ctx.clone());
    let files = entity_sdk_repos::bundle::version_files(&dispatch, version)
        .await
        .map_err(|e| format!("builds: version {}: {e}", version.to_hex()))?;
    let bundle = entity_sdk_workload::bundle::Bundle { name: files.bundle, entries: files.entries, report: Vec::new() };
    entity_sdk_workload::bundle::hold(ctx, &bundle).await?;
    Ok(bundle.name)
}
