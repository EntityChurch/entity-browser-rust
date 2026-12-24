//! ⭐ **Builds on this host — `host/workload`, always served, on the runners a probe shows work**
//! (arch `-15-q` BR-15q-1; WORKLOAD §4.1, the runner draft §22; core-rust `entity-sdk-workload`).
//!
//! The supervisor, its podman driver and its records are core-rust's (G10). This module only decides
//! **on what B serves it, and to whom**:
//!
//! - ⭐ **On by default, nothing to configure** (`B-406`, the operator 12-17: *"it does the probes and
//!   then it supports the runners it can do"*). B serves rootless podman with no image of its own; the
//!   no-op probe R-11e-2 asks for runs on the image the FIRST build step names, once that image is
//!   held, and only then is the runner offered. Which images a build runs on is the repository's to
//!   say, never the host's. A machine with no working podman serves and refuses each step with the
//!   probe's reason. A `config.toml` that still names `workload_runner = "<repository>@sha256:<digest>"`
//!   (the old opt-in) probes on that image at start as well; it is no longer needed.
//! - **To the manager only**, as entries in its one policy entry ([`grant_entries`]): `apply` and
//!   `stop` for `container-stack` and ⭐ `native-stack` over B's instances, and the reads of what a build leaves — the run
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
//!   and reach, and the repository reads — answers `202` with a record at `app/builds/{H}/started/`, and
//!   applies the steps as its own act. The manager's entries for it are
//!   `entity_sdk_builds_handler::build_grants`.
//!
//! - ⭐ **The host fetches the images** (RUNNER §2; `entity_sdk_workload::images`): before each step of
//!   a build the step's image is made held. A foreign image is held, else pulled by digest. ⭐⭐ **An
//!   image the build makes is a step** (BUILD-FILE §5, D3e; `B-480`): the image step runs on B's own
//!   container engine (`native-stack`, RUNNER §3: the host as a runner, no sandbox, never hermetic),
//!   its output an OCI layout, and every step above it runs on the digest that layout holds, whatever
//!   it is. The runner itself never pulls. **A machine that holds no image of ours builds.**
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
    /// What the runner is, for a log line: the probe image a `config.toml` named, or `rootless podman`.
    pub runner: String,
    /// A `config.toml` named a probe image, so there is a probe to run at start.
    probe_at_start: bool,
    /// What one run may hold here, and the longest it may run (RUNNER 15.1/15.2): the driver's.
    ceilings: Resources,
    time_ms: Option<u64>,
}

/// Install the supervisor on B over rootless podman, and with it the host's fetch of each step's image.
/// `reference`, when a `config.toml` names one, is a probe image (`<repository>@sha256:<64 hex>`,
/// refused otherwise) probed at start; with or without it, a first apply's own image is probed when no
/// probe has passed. `scratch` holds the runs; `images` is where a version is laid out to build a step's
/// image, and each build's log.
pub async fn install(
    ctx: &Arc<PeerContext>,
    reference: Option<&str>,
    scratch: PathBuf,
    images: PathBuf,
) -> Result<Served, String> {
    let driver = match reference {
        Some(r) => entity_sdk_workload::podman::PodmanDriver::from_reference(r)
            .map_err(|e| format!("workload_runner: {e}"))?,
        None => entity_sdk_workload::podman::PodmanDriver::on_host(),
    };
    let (ceilings, time_ms) = (driver.ceilings().clone(), driver.time_ms());
    let images = Arc::new(entity_sdk_workload::podman::PodmanImages::new(images));
    let runner = reference.map_or_else(|| "rootless podman".to_string(), |r| format!("rootless podman, probe image {r}"));
    let mut served = install_with(ctx, Arc::new(driver), images, &runner, scratch, ceilings, time_ms).await?;
    served.probe_at_start = reference.is_some();
    Ok(served)
}

/// [`install`] over any driver.
async fn install_with(
    ctx: &Arc<PeerContext>,
    driver: Arc<dyn Driver>,
    images: Arc<entity_sdk_workload::podman::PodmanImages>,
    runner: &str,
    scratch: PathBuf,
    ceilings: Resources,
    time_ms: Option<u64>,
) -> Result<Served, String> {
    std::fs::create_dir_all(&scratch).map_err(|e| format!("builds: {}: {e}", scratch.display()))?;
    // ⭐ The host as a runner too (RUNNER §3): what a build's image step runs on, the engine B runs
    // every other step on. Probed on the first image step, as podman is on the first step's image.
    let native: Arc<dyn Driver> = Arc::new(entity_sdk_workload::native::NativeDriver::new());
    let supervisor = Supervisor::with_drivers(ctx, vec![driver.clone(), native], scratch);
    supervisor.probe_on_first_apply(ceilings.clone(), time_ms);
    let registered = entity_sdk_workload::install_on(ctx, supervisor.clone()).await?;
    let bytes = entity_sdk_builds_handler::install_with_images(ctx, ctx.peer_id(), images)
        .await
        .map_err(|e| e.to_string())?;
    log::info!("builds: host/workload served on {runner}; a build's first step probes it on its own image");
    Ok(Served {
        _registered: registered,
        _bytes: bytes,
        supervisor,
        runner: runner.to_string(),
        probe_at_start: false,
        ceilings,
        time_ms,
    })
}

/// [`probe`] on a task of its own, when a `config.toml` named a probe image: B serves meanwhile, and the
/// outcome is logged. With none, there is nothing to probe until a build's first step.
pub fn spawn_probe(served: &Served) {
    if !served.probe_at_start {
        return;
    }
    let (supervisor, ceilings, time_ms, runner) =
        (served.supervisor.clone(), served.ceilings.clone(), served.time_ms, served.runner.clone());
    tokio::spawn(async move {
        match supervisor.probe(ceilings, time_ms).await {
            Ok(_) => log::info!("builds: {runner} passed its probe; builds are admitted"),
            Err(e) => log::warn!("builds: {runner} failed its probe at start; a build's first step probes again on its own image: {e}"),
        }
    });
}

/// R-11e-2: the no-op run on the probe image a `config.toml` named. Awaited by the caller that wants
/// to know (a test, or B's start task), never on the path that opens the listener.
pub async fn probe(served: &Served) -> Result<(), String> {
    match served.supervisor.probe(served.ceilings.clone(), served.time_ms).await {
        Ok(_) => {
            log::info!("builds: {} passed its probe; builds are admitted", served.runner);
            Ok(())
        }
        Err(e) => {
            log::warn!("builds: {} failed its probe; a build's first step probes again on its own image: {e}", served.runner);
            Err(e)
        }
    }
}

/// **The manager's entries for builds.** One per handler (K-24: a handshake mint drops an entry no
/// single advertised entry covers): `apply` and `stop` naming `container-stack` and `native-stack`
/// (a build's image step runs as the host, RUNNER §3: the manager already governs B), with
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
        Value::Array(vec![
            Value::Text(entity_sdk_workload::records::KIND_CONTAINER_STACK.to_string()),
            Value::Text(entity_sdk_workload::records::KIND_NATIVE_STACK.to_string()),
        ]),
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
    .chain(entity_sdk_builds_handler::build_grants(backend_pid, None))
    .collect()
}

/// ⭐ **Hold what a build input hands its step** (BUILD-FILE §3): the version's files over its `paths`,
/// read back from B's own store and checked against the name the build hands
/// (`entity_sdk_repos::build::source_files`). Idempotent.
pub async fn hold_source(ctx: &Arc<PeerContext>, source: &entity_sdk_repos::build::Source) -> Result<(), String> {
    let dispatch = entity_sdk_dispatch::dispatch_handle::DispatchHandle::Direct(ctx.clone());
    let entries = entity_sdk_repos::build::source_files(&dispatch, source)
        .await
        .map_err(|e| format!("builds: input {}: {e}", source.repo.as_str()))?;
    let bundle = entity_sdk_workload::bundle::Bundle { name: source.bundle, entries, report: Vec::new() };
    entity_sdk_workload::bundle::hold(ctx, &bundle).await
}

/// ⭐ **The tree a build input over `paths` of `dir` is handed** (BUILD-FILE §3, `B-480`): `dir` staged as B
/// versions it (`entity_sdk_repos::dir::stage`: as its git sees it, else every file), lifted on a
/// throwaway peer, narrowed to `paths` and named. The number a build file's `tree` pin writes, so a pin
/// is computed by the reading B does, never by a second rule. `scratch` holds the staged copy, removed after.
pub async fn tree_of_dir(dir: &std::path::Path, paths: Option<&[String]>, scratch: &std::path::Path) -> Result<Hash, String> {
    let staged = scratch.join("tree-stage");
    let (from, to) = (dir.to_path_buf(), staged.clone());
    tokio::task::spawn_blocking(move || entity_sdk_repos::dir::stage(&from, &to))
        .await
        .map_err(|e| format!("staging {}: {e}", dir.display()))?
        .map_err(|e| format!("staging {}: {e}", dir.display()))?;
    let ctx = entity_sdk::PeerContextBuilder::new()
        .keypair(entity_crypto::Keypair::generate())
        .build()
        .map_err(|e| format!("a peer to lift on: {e}"))?;
    let lifted = entity_sdk_workload::bundle::lift_dir(&ctx, &staged).await;
    let _ = std::fs::remove_dir_all(&staged);
    entity_sdk_repos::build::tree_name(&lifted?.entries, paths)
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
